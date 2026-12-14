use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Multipart, Path as AxPath, Query, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::Response;
use bson::doc;
use chrono::Utc;
use futures::future::join_all;
use serde::Deserialize;
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;

use crate::auth::{
    authenticate_actor, enforce_csrf, enforce_plan, enforce_rate_limit_named, fail_resp,
    require_write,
};
use crate::docdb::encode_str_key;
use crate::handlers::AppState;
use crate::ops::{
    bson_now_ms, clean_file_name, new_uuid, ok_val, spawn_audit, upload_path, upload_rel,
    valid_upload, AppErr,
};
use crate::records_ext::{bson_dt_rfc, gstr};

const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
const MAX_THUMB_BYTES: usize = 512 * 1024;
const AES_KINDS: &[&str] = &["invoices", "orders", "payments"];

fn detect_image_type(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some(("image/jpeg", ".jpg"));
    }
    if bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        return Some(("image/png", ".png"));
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(("image/webp", ".webp"));
    }
    None
}

fn image_module(use_kind: &str) -> Option<&'static str> {
    match use_kind {
        "products" => Some("products"),
        "signatures" | "logos" => Some("team"),
        "banners" => Some("links"),
        _ => None,
    }
}

async fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let tmp_name = format!(".upload-{}", new_uuid());
    let tmp = path.with_file_name(tmp_name);
    let mut f = tokio::fs::File::create(&tmp).await?;
    f.write_all(data).await?;
    f.flush().await?;
    drop(f);
    if let Err(e) = tokio::fs::rename(&tmp, path).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(e);
    }
    Ok(())
}

/// POST /api/images
pub async fn upload_image(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) {
        return r;
    }
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await {
        return r;
    }
    if let Err(r) = enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await {
        return r;
    }

    let mut use_kind = "products".to_string();
    let mut file_name = String::new();
    let mut file_bytes: Option<Vec<u8>> = None;
    let mut thumb_bytes: Option<Vec<u8>> = None;

    loop {
        let field = match multipart.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(_) => return fail_resp(400, "Could not read image upload"),
        };
        let name = field.name().unwrap_or("").to_string();
        match name.as_str() {
            "use" => {
                if let Ok(t) = field.text().await {
                    if !t.trim().is_empty() {
                        use_kind = t.trim().to_string();
                    }
                }
            }
            "file" => {
                file_name = field.file_name().unwrap_or("").to_string();
                let Ok(b) = field.bytes().await else {
                    return fail_resp(400, "Upload a JPEG, PNG or WebP image under 5 MB");
                };
                if b.is_empty() || b.len() > MAX_IMAGE_BYTES {
                    return fail_resp(400, "Upload a JPEG, PNG or WebP image under 5 MB");
                }
                file_bytes = Some(b.to_vec());
            }
            "thumb" => {
                let Ok(b) = field.bytes().await else {
                    return fail_resp(400, "The small copy must be a JPEG, PNG or WebP under 512 KB");
                };
                if b.is_empty() || b.len() > MAX_THUMB_BYTES {
                    return fail_resp(400, "The small copy must be a JPEG, PNG or WebP under 512 KB");
                }
                thumb_bytes = Some(b.to_vec());
            }
            _ => {}
        }
    }

    let Some(module) = image_module(&use_kind) else {
        return fail_resp(400, "Images are for products, signatures, logos or link banners");
    };
    if let Err(r) = require_write(&actor, module) {
        return r;
    }
    let Some(data) = file_bytes else {
        return fail_resp(400, "Upload a JPEG, PNG or WebP image under 5 MB");
    };
    let Some((mime, ext)) = detect_image_type(&data) else {
        return fail_resp(400, "Upload a JPEG, PNG or WebP image under 5 MB");
    };

    let thumb_info = if let Some(ref tb) = thumb_bytes {
        match detect_image_type(tb) {
            Some(pair) => Some(pair),
            None => return fail_resp(400, "The small copy must be a JPEG, PNG or WebP under 512 KB"),
        }
    } else {
        None
    };

    let id = new_uuid();
    let now_utc = Utc::now();
    let rel = upload_rel(&actor.tenant_id, &use_kind, &id, ext, now_utc);
    let abs = upload_path(&state.cfg, &rel);
    if let Err(e) = write_atomic(&abs, &data).await {
        tracing::error!("storing image failed: {e}");
        return fail_resp(500, "The image could not be stored");
    }

    let mut thumb_rel = String::new();
    let mut thumb_mime = String::new();
    if let (Some(tb), Some((tm, te))) = (&thumb_bytes, thumb_info) {
        thumb_rel = upload_rel(&actor.tenant_id, &use_kind, &format!("{id}.thumb"), te, now_utc);
        thumb_mime = tm.to_string();
        if let Err(e) = write_atomic(&upload_path(&state.cfg, &thumb_rel), tb).await {
            let _ = tokio::fs::remove_file(&abs).await;
            tracing::error!("storing image thumb failed: {e}");
            return fail_resp(500, "The image could not be stored");
        }
    }

    let clean_name = clean_file_name(&file_name);
    let now_bson = bson_now_ms();
    let mut doc_obj = doc! {
        "_id": &id,
        "tid": &actor.tenant_id,
        "use": &use_kind,
        "name": &clean_name,
        "type": mime,
        "size": data.len() as i64,
        "path": &rel,
        "c_at": now_bson,
        "c_by": &actor.user_id,
    };
    if !thumb_rel.is_empty() {
        doc_obj.insert("thumb", &thumb_rel);
        doc_obj.insert("thumb_t", &thumb_mime);
    }

    if let Err(e) = state
        .db
        .insert_doc(&state.db.files_ks, "images", &id, &doc_obj)
        .await
    {
        let _ = tokio::fs::remove_file(&abs).await;
        if !thumb_rel.is_empty() {
            let _ = tokio::fs::remove_file(upload_path(&state.cfg, &thumb_rel)).await;
        }
        return AppErr::from(e).into_response("upload_image");
    }

    let resp_json = json!({
        "id": id,
        "use": use_kind,
        "name": clean_name,
        "type": mime,
        "size": data.len() as i64,
        "createdAt": bson_dt_rfc(&doc_obj, "c_at"),
    });
    spawn_audit(
        &state.db,
        &actor,
        "uploaded image",
        "images",
        &id,
        &format!("{use_kind} · {mime} · {} KB", data.len() / 1024),
        "POST",
        "/api/images",
        None::<&serde_json::Value>,
        Some(&resp_json),
    );
    ok_val(StatusCode::CREATED, "Image uploaded", resp_json)
}

#[derive(Deserialize)]
pub struct ImageQuery {
    pub size: Option<String>,
}

/// GET /api/images/{id}?size=thumb
pub async fn get_image(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
    Query(q): Query<ImageQuery>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await {
        return r;
    }
    if let Err(r) = enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await {
        return r;
    }
    let tid = &actor.tenant_id;

    let mut img_doc = state
        .db
        .get_doc(&state.db.files_ks, "images", &id)
        .await
        .ok()
        .flatten()
        .map(|(d, _)| d);

    let mut allowed = img_doc
        .as_ref()
        .is_some_and(|d| gstr(d, "tid") == *tid);

    if img_doc.is_some() && !allowed {
        // Any signed-in business may read another company's logo (shown on AES invoices).
        let logo_hits = state
            .db
            .query_idx_docs(
                &state.db.main_ks,
                "companies",
                "logo_img_1",
                encode_str_key(&id),
                None,
                None,
                false,
                false,
                Some(1),
            )
            .await
            .unwrap_or_default();
        if !logo_hits.is_empty() {
            allowed = true;
        }
    }

    if img_doc.is_some() && !allowed {
        // AES acceptance signature is visible to both sender and recipient (check concurrently, no 10-doc limit).
        let id_k = encode_str_key(&id);
        let aes_futs = AES_KINDS.iter().map(|&k| {
            state.db.query_idx_docs(
                &state.db.main_ks,
                k,
                "aes_accept.sign_1",
                id_k.clone(),
                None,
                None,
                false,
                false,
                None,
            )
        });
        for res in join_all(aes_futs).await {
            if let Ok(hits) = res {
                if hits
                    .iter()
                    .any(|(d, _)| gstr(d, "tid") == *tid || gstr(d, "aes_to") == *tid)
                {
                    allowed = true;
                    break;
                }
            }
        }
    }

    let Some(img) = img_doc.take().filter(|_| allowed) else {
        return fail_resp(404, "Image not found");
    };

    let img_tid = gstr(&img, "tid");
    let want_thumb = q.size.as_deref() == Some("thumb");
    let thumb_rel = gstr(&img, "thumb");
    let main_rel = gstr(&img, "path");
    let main_type = gstr(&img, "type");

    let (file, chosen_rel, mime) = if want_thumb && !thumb_rel.is_empty() && valid_upload(&img_tid, &thumb_rel) {
        match tokio::fs::File::open(upload_path(&state.cfg, &thumb_rel)).await {
            Ok(f) => (f, thumb_rel, gstr(&img, "thumb_t")),
            Err(_) => {
                if !valid_upload(&img_tid, &main_rel) {
                    return fail_resp(404, "The image is missing from storage; restore it from a backup");
                }
                let Ok(f) = tokio::fs::File::open(upload_path(&state.cfg, &main_rel)).await else {
                    return fail_resp(404, "The image is missing from storage; restore it from a backup");
                };
                (f, main_rel, main_type)
            }
        }
    } else {
        if !valid_upload(&img_tid, &main_rel) {
            return fail_resp(404, "The image is missing from storage; restore it from a backup");
        }
        let Ok(f) = tokio::fs::File::open(upload_path(&state.cfg, &main_rel)).await else {
            return fail_resp(404, "The image is missing from storage; restore it from a backup");
        };
        (f, main_rel, main_type)
    };
    let _ = &chosen_rel;

    let meta = file.metadata().await.ok();
    let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime_ns = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tag_val = format!("\"{id}-{}-{len}-{mtime_ns}\"", if want_thumb { "t" } else { "f" });
    if let Some(inm) = headers.get(IF_NONE_MATCH).and_then(|v| v.to_str().ok()) {
        if inm.split(',').any(|p| p.trim() == tag_val) {
            let mut r304 = Response::new(Body::empty());
            *r304.status_mut() = StatusCode::NOT_MODIFIED;
            if let Ok(hv) = HeaderValue::from_str(&tag_val) {
                r304.headers_mut().insert(ETAG, hv);
            }
            r304.headers_mut().insert(
                CACHE_CONTROL,
                HeaderValue::from_static("private, max-age=31536000, immutable"),
            );
            return r304;
        }
    }

    let mut resp = Response::new(Body::from_stream(ReaderStream::new(file)));
    if let Ok(hv) = HeaderValue::from_str(if mime.is_empty() { "application/octet-stream" } else { &mime }) {
        resp.headers_mut().insert(CONTENT_TYPE, hv);
    }
    if len > 0 {
        if let Ok(hv) = HeaderValue::from_str(&len.to_string()) {
            resp.headers_mut().insert(CONTENT_LENGTH, hv);
        }
    }
    if let Ok(hv) = HeaderValue::from_str(&tag_val) {
        resp.headers_mut().insert(ETAG, hv);
    }
    resp.headers_mut().insert(
        CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=31536000, immutable"),
    );
    resp
}
