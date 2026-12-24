//! Messages between businesses on AnnexOne, as Instagram's direct messages: text with emoji, photos, posts and reels
//! sent on, replies, a reaction from each side and unsending. A business writes to any business whose profile it may
//! see (follows.rs); an existing conversation stays open to both. Everyone of the company reads its messages; anyone
//! but a viewer writes, under their own name.
//!
//! Text is kept sealed with AES-256-GCM under a key derived from the server's key (MPIN_KEY), bound to its message,
//! so a database copy alone does not read it. Sending stores the message; the fan-out (both companies' pages, the
//! other's notice) goes through an event (events.rs), as do reads, reactions and unsends.
//!
//! A conversation joins two companies by design: each reads the messages both wrote, and the other's card.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use bson::{doc, Document};
use futures::{StreamExt, TryStreamExt};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha256;

use super::events::{emit, notice, Event};
use super::files::{room_for, serve_content, upload_path, write_file};
use super::follows::{audience_of, blocked_either, can_see, Audience};
use super::posts::{card_or, company_cards, find_posts, is_video, store_media, with_card, Post, PostMedia, MAX_THUMB_BYTES};
use super::record_more::{pdf_file_name, read_pdf};
use super::util::{new_id, now};
use super::web::{db_error, done, fail, ok, Ctx, Res};
use super::{audit, live, A};
use crate::db::{DbError, FindOpts};
use crate::kv::Op;
use crate::m::{json as api_json, parse_time, to_doc, Time};
use crate::mdl::{Notice, NOTICE_MESSAGE};
use crate::model;
use crate::ops::{upload_rel, valid_upload};

const MAX_CHAT_TEXT: usize = 4000;
const PAGE_OF_MESSAGES: usize = 40;
const MAX_CHATS: i64 = 200;

pub const CHAT_REACTIONS: [&str; 10] = ["❤️", "😂", "😮", "😢", "🙏", "👍", "🔥", "🎉", "💎", "👏"];

model! {
    /// Chat is one conversation between two businesses: _id "<a>|<b>", the two IDs sorted.
    pub struct Chat {
        id: String => "_id", "id";
        members: Vec<String> => "m", "members";
        /// The last message.
        last: String => "last" o, "last";
        /// When it was sent.
        at: Time => "at", "at";
        /// Each business: read up to.
        read: HashMap<String, Time> => "read" o, "read";
        /// The business that wrote first.
        by: String => "by", "by";
        created: Time => "c_at", "createdAt";
    }
}

fn chat_id(x: &str, y: &str) -> String {
    if x > y {
        return format!("{y}|{x}");
    }
    format!("{x}|{y}")
}

/// SharedPost is a post or reel as a message shows it, when the reader may see it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SharedPost {
    id: String,
    kind: String,
    tid: String,
    company: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    logo: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    caption: String,
    thumb: bool,
    video: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    gone: bool,
    #[serde(rename = "private", skip_serializing_if = "std::ops::Not::not")]
    unseen: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    expired: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplyCard {
    id: String,
    mine: bool,
    text: String,
}

model! {
    /// ChatMessage is one message. Sealed holds its text (seal); media a photo, post a post or reel sent on.
    pub struct ChatMessage {
        id: String => "_id", "id";
        chat: String => "cid", "-";
        from: String => "from", "from";
        by: String => "uid", "-";
        by_name: String => "by_n" o, "byName" o;
        /// text, photo, post or file (a PDF, send_chat_file).
        kind: String => "kind", "kind";
        file_name: String => "fname" o, "fileName" o;
        sealed: Option<bson::Binary> => "enc" o, "-";
        media: Option<PostMedia> => "media" o, "-";
        post: String => "post" o, "-";
        reply: String => "reply" o, "replyTo" o;
        /// Business → emoji.
        react: HashMap<String, String> => "react" o, "reactions" o;
        at: Time => "at", "at";
        unsent: bool => "del" o, "unsent" o;
        text: String => "-", "text";
        photo: bool => "-", "photo" o;
        mine: bool => "-", "mine";
        shared: Option<SharedPost> => "-", "shared" o;
        replying: Option<ReplyCard> => "-", "reply" o;
    }
}

/// chat_cipher is AES-256-GCM under HMAC-SHA256(MPIN_KEY, purpose), made once: the server's key does not change
/// while it runs.
fn chat_cipher(a: &A) -> &'static Aes256Gcm {
    static CIPHER: OnceLock<Aes256Gcm> = OnceLock::new();
    CIPHER.get_or_init(|| {
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(&a.pin_secret).expect("HMAC takes a key of any length");
        mac.update(b"annexprime chat messages v1");
        Aes256Gcm::new_from_slice(&mac.finalize().into_bytes()).expect("HMAC-SHA256 gives a 32-byte key")
    })
}

const NONCE_LEN: usize = 12;

/// seal encrypts a message's text, bound to its ID, as nonce‖ciphertext.
fn seal(a: &A, id: &str, text: &str) -> Result<Option<bson::Binary>, aes_gcm::Error> {
    if text.is_empty() {
        return Ok(None);
    }
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::fill(&mut nonce).expect("the system has random numbers");
    let sealed = chat_cipher(a).encrypt(&Nonce::from(nonce), Payload { msg: text.as_bytes(), aad: id.as_bytes() })?;
    let mut bytes = nonce.to_vec();
    bytes.extend_from_slice(&sealed);
    Ok(Some(bson::Binary { subtype: bson::spec::BinarySubtype::Generic, bytes }))
}

fn unseal(a: &A, id: &str, sealed: &Option<bson::Binary>) -> String {
    let Some(sealed) = sealed.as_ref().map(|b| b.bytes.as_slice()).filter(|b| !b.is_empty()) else { return String::new() };
    let Some(nonce) = sealed.first_chunk::<NONCE_LEN>() else { return String::new() };
    match chat_cipher(a).decrypt(&Nonce::from(*nonce), Payload { msg: &sealed[NONCE_LEN..], aad: id.as_bytes() }) {
        Ok(plain) => String::from_utf8_lossy(&plain).into_owned(),
        Err(e) => {
            tracing::warn!("chat: message {id} does not open: {e}");
            String::new()
        }
    }
}

pub fn can_chat(role: &str) -> bool {
    role != "viewer" && super::roles::level(role, "posts").is_none_or(|n| n > 1)
}

fn has_sealed(sealed: &Option<bson::Binary>) -> bool {
    sealed.as_ref().is_some_and(|b| !b.bytes.is_empty())
}

/// cut keeps the first most characters of a text, marking what was cut.
fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

/// chat_with reads the conversation with a business, or makes it when the company may write to it (start). A
/// conversation that does not exist and may not start is not found.
async fn chat_with(a: &A, c: &Ctx, start: bool) -> Result<(Chat, String), Response> {
    let (me, other) = (c.tenant().to_string(), c.param("tid").to_string());
    if uuid::Uuid::parse_str(&other).is_err() || other == me {
        return Err(fail(404, "Conversation not found"));
    }
    // A business blocked, or that blocked this one, gets no new message (follows.rs).
    if start && blocked_either(a, &me, &other).await {
        return Err(fail(403, "You cannot message this business"));
    }
    let id = chat_id(&me, &other);
    match a.mart.collection("chats").find_one_as::<Chat>(doc! {"_id": &id}, FindOpts::new()).await {
        Ok(Some(ch)) => return Ok((ch, other)),
        Ok(None) => {}
        Err(e) => return Err(db_error(&e)),
    }
    let mut see = can_see(a, &me, &other).await.map_err(|e| db_error(&e))?;
    if company_cards(a, std::slice::from_ref(&other)).await.is_ok_and(|cards| !cards.contains_key(&other)) {
        see = false;
    }
    if !see {
        return Err(fail(404, "You can message a business whose profile you can see"));
    }
    if !start {
        return Ok((Chat { id, members: vec![me, other.clone()], ..Default::default() }, other));
    }
    let t = now();
    let ch = Chat { id, members: vec![me.clone(), other.clone()], at: t, by: me, created: t, ..Default::default() };
    let set = doc! {"$setOnInsert": {"m": ch.members.clone(), "at": t.bson(), "by": &ch.by, "c_at": t.bson()}};
    a.mart.collection("chats").upsert_one(doc! {"_id": &ch.id}, set).await.map_err(|e| db_error(&e))?;
    Ok((ch, other))
}

/// shown_messages fills messages for the reader: text opened, whose they are, the posts sent on and the replies quoted.
async fn shown_messages(a: &A, me: &str, mut msgs: Vec<ChatMessage>) -> Result<Vec<ChatMessage>, DbError> {
    let post_ids: Vec<String> = msgs.iter().filter(|m| !m.post.is_empty()).map(|m| m.post.clone()).collect();
    let reply_ids: Vec<String> = msgs.iter().filter(|m| !m.reply.is_empty()).map(|m| m.reply.clone()).collect();
    let mut posts: HashMap<String, Post> = HashMap::new();
    if !post_ids.is_empty() {
        let found = find_posts(a, doc! {"_id": {"$in": post_ids}}, FindOpts::new().projection(doc! {"hot": 0})).await?;
        posts.extend(found.into_iter().map(|p| (p.id.clone(), p)));
    }
    let mut replies: HashMap<String, ChatMessage> = HashMap::new();
    if !reply_ids.is_empty() {
        let found: Vec<ChatMessage> = a.mart.collection("chat_messages").find_as(doc! {"_id": {"$in": reply_ids}}, FindOpts::new()).await?;
        replies.extend(found.into_iter().map(|r| (r.id.clone(), r)));
    }
    let owners: Vec<String> = posts.values().map(|p| p.tenant_id.clone()).collect();
    let cards = company_cards(a, &owners).await?;
    let mut x: Option<Audience> = None;
    let t = now();
    for m in msgs.iter_mut() {
        m.mine = m.from == me;
        if m.unsent {
            (m.sealed, m.media, m.post, m.reply, m.file_name) = (None, None, String::new(), String::new(), String::new());
            continue;
        }
        m.text = unseal(a, &m.id, &m.sealed);
        // A text that no longer opens (sealed under another server key) says so, instead of an empty bubble.
        if m.text.is_empty() && m.kind == "text" && has_sealed(&m.sealed) {
            m.text = "This message can no longer be read".into();
        }
        m.photo = m.media.is_some() && m.kind != "file";
        if !m.post.is_empty() {
            let mut sp = SharedPost { id: m.post.clone(), ..Default::default() };
            match posts.get(&m.post) {
                None => sp.gone = true,
                Some(p) => {
                    if x.is_none() {
                        x = Some(audience_of(a, me).await?);
                    }
                    let card = cards.get(&p.tenant_id).cloned().unwrap_or_default();
                    (sp.kind, sp.tid, sp.company, sp.logo) = (p.kind.clone(), p.tenant_id.clone(), card.name, card.logo);
                    if !x.as_ref().is_some_and(|x| x.sees(&p.tenant_id)) {
                        sp.unseen = true;
                    } else if p.expires.is_some_and(|e| t.ms() > e.ms()) {
                        sp.expired = true;
                    } else {
                        sp.caption = cut(&p.caption, 140);
                        if let Some(f) = p.media.first() {
                            (sp.thumb, sp.video) = (!f.thumb.is_empty(), is_video(&f.kind));
                        }
                    }
                }
            }
            m.shared = Some(sp);
        }
        if let Some(r) = replies.get(&m.reply).filter(|r| r.chat == m.chat) {
            let mut text = "Message unsent".to_string();
            if !r.unsent {
                text = unseal(a, &r.id, &r.sealed);
                if text.is_empty() {
                    text = match r.kind.as_str() {
                        "photo" => "Photo",
                        "post" => "Post",
                        _ => "",
                    }
                    .to_string();
                }
            }
            m.replying = Some(ReplyCard { id: r.id.clone(), mine: r.from == me, text: cut(&text, 120) });
        }
        m.sealed = None;
    }
    Ok(msgs)
}

/// unread_in counts the other business's messages after me's read mark.
async fn unread_in(a: &A, ch: &Chat, me: &str) -> Result<i64, DbError> {
    let mut filter = doc! {"cid": &ch.id, "from": {"$ne": me}, "del": {"$ne": true}};
    if let Some(at) = ch.read.get(me) {
        filter.insert("at", doc! {"$gt": at.bson()});
    }
    a.mart.collection("chat_messages").count_limit(filter, 99).await
}

/// unread_or_none counts a conversation's unread messages, when it may have some (a message after the read mark).
async fn unread_or_none(a: &A, ch: &Chat, me: &str) -> Result<i64, DbError> {
    match ch.read.get(me) {
        Some(read) if ch.at.ms() <= read.ms() => Ok(0),
        _ => unread_in(a, ch, me).await,
    }
}

/// unread_of counts the unread messages of each conversation, sixteen conversations at a time.
async fn unread_of(a: &A, chats: &[Chat], me: &str) -> Result<Vec<i64>, DbError> {
    let counts: Vec<_> = chats.iter().map(|ch| unread_or_none(a, ch, me)).collect();
    futures::stream::iter(counts).buffered(16).try_collect().await
}

fn other_of(ch: &Chat, me: &str) -> String {
    ch.members.iter().find(|m| *m != me).cloned().unwrap_or_else(|| me.to_string())
}

/// list_chats: GET /chat, the company's conversations, latest first, each with its last message and unread count.
pub async fn list_chats(a: A, c: Ctx) -> Res {
    let me = c.tenant().to_string();
    let chats: Vec<Chat> = a.mart.collection("chats").find_as(doc! {"m": &me, "last": {"$gt": ""}}, FindOpts::new().sort(doc! {"at": -1}).limit(MAX_CHATS)).await?;
    let others: Vec<String> = chats.iter().map(|ch| other_of(ch, &me)).collect();
    let last_ids: Vec<String> = chats.iter().map(|ch| ch.last.clone()).collect();
    let x = audience_of(&a, &me).await?;
    let cards = company_cards(&a, &others).await?;
    let lasts: Vec<ChatMessage> = a.mart.collection("chat_messages").find_as(doc! {"_id": {"$in": last_ids}}, FindOpts::new()).await?;
    let lasts = shown_messages(&a, &me, lasts).await?;
    let mut by_id: HashMap<String, ChatMessage> = lasts.into_iter().map(|m| (m.id.clone(), m)).collect();
    let unread = unread_of(&a, &chats, &me).await?;
    let out: Vec<Value> = chats
        .iter()
        .zip(unread)
        .map(|(ch, unread)| {
            let other = other_of(ch, &me);
            let mut s = json!({"with": with_card(&card_or(&cards, &other), json!(x.relation(&other))), "at": api_json(&ch.at), "unread": unread});
            if let Some(m) = by_id.remove(&ch.last) {
                s["last"] = api_json(&m);
            }
            s
        })
        .collect();
    ok(200, "Messages", &out)
}

/// unread_chats: GET /chat/unread, how many conversations have messages the company has not read. The read mark is
/// a field of each conversation's read map, so the conversations with a message after it are picked here, newest
/// first, the 100 the database was asked for before.
pub async fn unread_chats(a: A, c: Ctx) -> Res {
    let me = c.tenant().to_string();
    let opts = FindOpts::new().sort(doc! {"at": -1}).projection(doc! {"m": 1, "at": 1, "read": 1, "last": 1});
    let chats: Vec<Chat> = a.mart.collection("chats").find_as(doc! {"m": &me, "last": {"$gt": ""}}, opts).await?;
    let chats: Vec<Chat> = chats.into_iter().filter(|ch| ch.read.get(&me).is_none_or(|r| ch.at.ms() > r.ms())).take(100).collect();
    let counts: Vec<_> = chats.iter().map(|ch| unread_in(&a, ch, &me)).collect();
    let counts: Vec<Result<i64, DbError>> = futures::stream::iter(counts).buffered(16).collect().await;
    let n = counts.into_iter().filter(|u| u.as_ref().is_ok_and(|u| *u > 0)).count();
    ok(200, "Unread", &json!({"chats": n}))
}

/// chat_messages: GET /chat/with/:tid?before=, the conversation's messages, a page at a time, oldest first on the page.
pub async fn chat_messages(a: A, c: Ctx) -> Res {
    let (ch, other) = chat_with(&a, &c, false).await?;
    let me = c.tenant().to_string();
    let mut filter = doc! {"cid": &ch.id};
    if let Some(before) = parse_time(c.query("before")) {
        filter.insert("at", doc! {"$lt": before.bson()});
    }
    let opts = FindOpts::new().sort(doc! {"at": -1, "_id": -1}).limit(PAGE_OF_MESSAGES as i64 + 1);
    let mut msgs: Vec<ChatMessage> = a.mart.collection("chat_messages").find_as(filter, opts).await?;
    let mut next = String::new();
    if msgs.len() > PAGE_OF_MESSAGES {
        msgs.truncate(PAGE_OF_MESSAGES);
        next = msgs.last().map(|m| m.at.rfc3339()).unwrap_or_default();
    }
    msgs.reverse();
    let msgs = shown_messages(&a, &me, msgs).await?;
    let x = audience_of(&a, &me).await?;
    let cards = company_cards(&a, std::slice::from_ref(&other)).await?;
    let card = card_or(&cards, &other);
    let seen = ch.read.get(&other).map(api_json).unwrap_or(Value::Null);
    let body = json!({"with": with_card(&card, json!(x.relation(&other))), "messages": api_json(&msgs), "next": next, "seenAt": seen,
        "canWrite": can_chat(&c.actor().role), "reactions": CHAT_REACTIONS});
    ok(200, &card.name, &body)
}

/// new_message stores a message in a conversation, moves the conversation on, and sends chat.message.
async fn new_message(a: &A, ch: &Chat, other: &str, m: &ChatMessage) -> Result<(), Response> {
    let first = ch.last.is_empty();
    let (ar, mr, cid) = (a, m, &ch.id);
    audit::tx(a, || async move {
        ar.mart.collection("chat_messages").insert_one(to_doc(mr)).await?;
        let mut set = doc! {"last": &mr.id, "at": mr.at.bson()};
        set.insert(format!("read.{}", mr.from), mr.at.bson());
        ar.mart.collection("chats").update_one(doc! {"_id": cid}, doc! {"$set": set}).await?;
        Ok::<(), DbError>(())
    })
    .await
    .map_err(|e| db_error(&e))?;
    emit(a, Event { kind: "chat.message".into(), tid: m.from.clone(), uid: m.by.clone(), id: m.id.clone(), to: other.to_string(), chat: ch.id.clone(), what: m.kind.clone(), first, ..Default::default() });
    if !m.post.is_empty() {
        let found = a.mart.collection("posts").find_one_as::<Post>(doc! {"_id": &m.post}, FindOpts::new().projection(doc! {"tid": 1, "kind": 1, "tags": 1})).await;
        if let Ok(Some(p)) = found {
            if p.kind == "reel" && p.tenant_id != m.from {
                emit(a, Event { kind: "reel.shared".into(), event_id: format!("share/{}/{}", p.id, m.from), tid: p.tenant_id, id: p.id, tags: p.tags, viewer_tid: m.from.clone(), viewer_uid: m.by.clone(), ..Default::default() });
            }
        }
    }
    Ok(())
}

fn may_write(c: &Ctx) -> Result<(), Response> {
    if can_chat(&c.actor().role) {
        return Ok(());
    }
    Err(fail(403, "Your role does not allow this action"))
}

/// send_message: POST /chat/with/:tid {text, replyTo, post}: text (emoji are text), a post or reel sent on, or both.
pub async fn send_message(a: A, c: Ctx) -> Res {
    may_write(&c)?;
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct In {
        text: String,
        #[serde(rename = "replyTo")]
        reply: String,
        post: String,
    }
    let mut i: In = c.bind("Invalid message")?;
    i.text = i.text.trim().to_string();
    if i.text.is_empty() && i.post.is_empty() {
        return Err(fail(400, "Write a message"));
    }
    if i.text.chars().count() > MAX_CHAT_TEXT {
        return Err(fail(400, "A message is at most 4,000 characters"));
    }
    let (ch, other) = chat_with(&a, &c, true).await?;
    let (me, u) = (c.tenant().to_string(), c.actor());
    let mut m = ChatMessage { id: new_id(), chat: ch.id.clone(), from: me.clone(), by: u.id.clone(), by_name: u.name.clone(), kind: "text".into(), at: now(), ..Default::default() };
    if !i.post.is_empty() {
        let Ok(Some(p)) = a.mart.collection("posts").find_one_as::<Post>(doc! {"_id": &i.post}, FindOpts::new()).await else {
            return Err(fail(404, "Post not found"));
        };
        if !can_see(&a, &me, &p.tenant_id).await.unwrap_or(false) {
            return Err(fail(404, "Post not found"));
        }
        (m.kind, m.post) = ("post".into(), p.id);
    }
    reply_ok(&a, &ch, &i.reply).await?;
    m.reply = i.reply;
    m.sealed = seal(&a, &m.id, &i.text).map_err(|e| {
        tracing::error!("chat: sealing failed: {e}");
        fail(500, "The message could not be sent")
    })?;
    new_message(&a, &ch, &other, &m).await?;
    let out = shown_messages(&a, &me, vec![m]).await?;
    ok(201, "Sent", &out[0])
}

/// reply_ok checks a quoted message is of the same conversation.
async fn reply_ok(a: &A, ch: &Chat, id: &str) -> Result<(), Response> {
    if id.is_empty() {
        return Ok(());
    }
    let n = a.mart.collection("chat_messages").count(doc! {"_id": id, "cid": &ch.id}).await.map_err(|e| db_error(&e))?;
    if n == 0 {
        return Err(fail(400, "The message replied to is not in this conversation"));
    }
    Ok(())
}

/// send_photo: POST /chat/with/:tid/photo, a form with file (a photo, shrunk by the app), thumb (its small copy), text
/// (a caption) and replyTo.
pub async fn send_photo(a: A, c: Ctx) -> Res {
    may_write(&c)?;
    let form = c.form().await;
    let Some(file) = form.file("file") else { return Err(fail(400, "Choose a photo")) };
    let text = form.value("text").trim().to_string();
    if text.chars().count() > MAX_CHAT_TEXT {
        return Err(fail(400, "A message is at most 4,000 characters"));
    }
    let (ch, other) = chat_with(&a, &c, true).await?;
    let reply = form.value("replyTo").to_string();
    reply_ok(&a, &ch, &reply).await?;
    let (me, u, t, id) = (c.tenant().to_string(), c.actor(), now(), new_id());
    let rel = |ext: &str| upload_rel(&me, "chat", &id, ext, t.chrono());
    room_for(&a, &me, file.data.len() as i64).await?;
    let mut media = match store_media(&a, file, &rel, false, true).await {
        Ok((m, "")) => m,
        Ok((_, problem)) => return Err(fail(400, problem)),
        Err(e) => {
            tracing::error!("chat: storing a photo failed: {e}");
            return Err(fail(500, "The photo could not be sent"));
        }
    };
    if let Some(thumb) = form.file("thumb").filter(|f| f.data.len() <= MAX_THUMB_BYTES) {
        let small_rel = |ext: &str| upload_rel(&me, "chat", &format!("{id}.thumb"), ext, t.chrono());
        if let Ok((small, "")) = store_media(&a, thumb, &small_rel, false, true).await {
            (media.thumb, media.thumb_type) = (small.path, small.kind);
        }
    }
    let mut m = ChatMessage { id, chat: ch.id.clone(), from: me.clone(), by: u.id.clone(), by_name: u.name.clone(), kind: "photo".into(), at: t, reply, media: Some(media), ..Default::default() };
    m.sealed = match seal(&a, &m.id, &text) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("chat: sealing failed: {e}");
            drop_chat_files(&a, &m);
            return Err(fail(500, "The message could not be sent"));
        }
    };
    if let Err(r) = new_message(&a, &ch, &other, &m).await {
        drop_chat_files(&a, &m);
        return Err(r);
    }
    let out = shown_messages(&a, &me, vec![m]).await?;
    ok(201, "Sent", &out[0])
}

/// send_chat_file: POST /chat/with/:tid/file (multipart: file, text, replyTo): a PDF in a conversation.
pub async fn send_chat_file(a: A, c: Ctx) -> Res {
    may_write(&c)?;
    let form = c.form().await;
    let text = form.value("text").trim().to_string();
    if text.chars().count() > MAX_CHAT_TEXT {
        return Err(fail(400, "A message is at most 4,000 characters"));
    }
    let (data, name) = read_pdf(&form, "file").map_err(|problem| fail(400, problem))?;
    let (ch, other) = chat_with(&a, &c, true).await?;
    let reply = form.value("replyTo").to_string();
    reply_ok(&a, &ch, &reply).await?;
    let (me, u, t, id) = (c.tenant().to_string(), c.actor(), now(), new_id());
    let rel = upload_rel(&me, "chat", &id, ".pdf", t.chrono());
    room_for(&a, &me, data.len() as i64).await?;
    if let Err(e) = write_file(&upload_path(&a, &rel), &data).await {
        tracing::error!("chat: storing a file failed: {e}");
        return Err(fail(500, "The file could not be sent"));
    }
    let media = PostMedia { kind: "application/pdf".into(), path: rel.clone(), size: data.len() as i64, ..Default::default() };
    let mut m = ChatMessage { id, chat: ch.id.clone(), from: me.clone(), by: u.id.clone(), by_name: u.name.clone(), kind: "file".into(), at: t, reply, file_name: name.clone(), media: Some(media), ..Default::default() };
    m.sealed = match seal(&a, &m.id, &text) {
        Ok(s) => s,
        Err(_) => {
            let _ = std::fs::remove_file(upload_path(&a, &rel));
            return Err(fail(500, "The message could not be sent"));
        }
    };
    if let Err(r) = new_message(&a, &ch, &other, &m).await {
        drop_chat_files(&a, &m);
        return Err(r);
    }
    let out = shown_messages(&a, &me, vec![m]).await?;
    ok(201, &format!("Sent {name}"), &out[0])
}

fn drop_chat_files(a: &A, m: &ChatMessage) {
    let Some(media) = &m.media else { return };
    for f in [&media.path, &media.thumb] {
        if !f.is_empty() && valid_upload(&m.from, f) {
            if let Err(e) = std::fs::remove_file(upload_path(a, f)) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!("chat: removing {f} failed: {e}");
                }
            }
        }
    }
}

fn no_content() -> Res {
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// read_chat: POST /chat/with/:tid/read, the company has read the conversation up to now. With nothing unread it
/// changes nothing and sends no event, so the pages that reload on a read do not read again in a loop.
pub async fn read_chat(a: A, c: Ctx) -> Res {
    let (ch, other) = chat_with(&a, &c, false).await?;
    let me = c.tenant().to_string();
    if ch.last.is_empty() || unread_in(&a, &ch, &me).await? == 0 {
        return no_content();
    }
    let mut mark = Document::new();
    mark.insert(format!("read.{me}"), now().bson());
    a.mart.collection("chats").update_one(doc! {"_id": &ch.id}, doc! {"$max": mark}).await?;
    emit(&a, Event { kind: "chat.read".into(), tid: me, to: other, chat: ch.id, ..Default::default() });
    no_content()
}

/// chat_message reads a message of a conversation the company is in, and the other business of it.
async fn chat_message(a: &A, c: &Ctx) -> Result<(ChatMessage, String), Response> {
    let me = c.tenant();
    let m = match a.mart.collection("chat_messages").find_one_as::<ChatMessage>(doc! {"_id": c.param("id")}, FindOpts::new()).await {
        Ok(Some(m)) if m.chat.split('|').any(|x| x == me) => m,
        Ok(_) => return Err(fail(404, "Message not found")),
        Err(e) => return Err(db_error(&e)),
    };
    let (x, y) = m.chat.split_once('|').unwrap_or((m.chat.as_str(), ""));
    let other = if x == me { y } else { x }.to_string();
    Ok((m, other))
}

/// react_message: POST /chat/messages/:id/react {emoji}; blank takes the company's reaction off.
pub async fn react_message(a: A, c: Ctx) -> Res {
    may_write(&c)?;
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct In {
        emoji: String,
    }
    let Some(i) = c.json::<In>().ok().filter(|i| i.emoji.is_empty() || CHAT_REACTIONS.contains(&i.emoji.as_str())) else {
        return Err(fail(400, "React with one of the offered emoji"));
    };
    let (m, other) = chat_message(&a, &c).await?;
    if m.unsent {
        return Err(fail(400, "This message was unsent"));
    }
    let me = c.tenant().to_string();
    if !i.emoji.is_empty() && blocked_either(&a, &me, &other).await {
        return Err(fail(403, "You cannot message this business"));
    }
    let mut change = Document::new();
    let update = if i.emoji.is_empty() {
        change.insert(format!("react.{me}"), "");
        doc! {"$unset": change}
    } else {
        change.insert(format!("react.{me}"), &i.emoji);
        doc! {"$set": change}
    };
    a.mart.collection("chat_messages").update_one(doc! {"_id": &m.id}, update).await?;
    emit(&a, Event { kind: "chat.reacted".into(), tid: me, to: other, chat: m.chat, id: m.id, ..Default::default() });
    no_content()
}

/// unsend_message: DELETE /chat/messages/:id, the company's own message gone for both; its photo is removed.
pub async fn unsend_message(a: A, c: Ctx) -> Res {
    may_write(&c)?;
    let (m, other) = chat_message(&a, &c).await?;
    if m.from != c.tenant() {
        return Err(fail(403, "Only your own messages can be unsent"));
    }
    let gone = doc! {"$set": {"del": true}, "$unset": {"enc": "", "media": "", "post": "", "react": "", "fname": ""}};
    a.mart.collection("chat_messages").update_one(doc! {"_id": &m.id}, gone).await?;
    drop_chat_files(&a, &m);
    let _ = audit::change(&a, &c, "unsent message", "chat", &m.id, &format!("{} message", m.kind), None, None).await;
    emit(&a, Event { kind: "chat.unsent".into(), tid: m.from.clone(), to: other, chat: m.chat.clone(), id: m.id.clone(), ..Default::default() });
    done(200, "Unsent")
}

/// chat_media: GET /chat/messages/:id/media?size=thumb, a photo of a conversation the company is in; a PDF sent in it
/// opens in the browser under its name.
pub async fn chat_media(a: A, c: Ctx) -> Res {
    let (m, _) = chat_message(&a, &c).await?;
    let Some(media) = m.media.as_ref().filter(|_| !m.unsent) else { return Err(fail(404, "Not found")) };
    let (mut file, mut kind) = (&media.path, media.kind.as_str());
    if c.query("size") == "thumb" && !media.thumb.is_empty() {
        (file, kind) = (&media.thumb, media.thumb_type.as_str());
    }
    if !valid_upload(&m.from, file) {
        return Err(fail(404, "Not found"));
    }
    let mut headers = vec![(header::CACHE_CONTROL, "private, max-age=86400".to_string())];
    if m.kind == "file" {
        kind = "application/pdf";
        headers.push((header::CONTENT_DISPOSITION, format!("inline; filename=\"{}\"", pdf_file_name(&m.file_name))));
    }
    serve_content(&c, &upload_path(&a, file), kind, Some(m.at), &headers).await.map_err(|_| fail(404, "The file is missing from storage"))
}

/// chat_event handles chat.message, chat.read, chat.reacted and chat.unsent: both companies' open pages reload the
/// conversation. A message also rings the other business's bell, at most once an hour a conversation, so a long
/// exchange does not flood it.
pub async fn chat_event(a: &A, e: &Event) -> anyhow::Result<()> {
    live::changed(a, &e.tid, "chat", "");
    live::changed(a, &e.to, "chat", "");
    if e.kind != "chat.message" {
        return Ok(());
    }
    let key = format!("annexprime:{}:chat-notice:{}:{}", a.cfg.database, e.chat, e.to);
    if !a.kv.one(Op::SetNx(key, b"1".to_vec(), Some(Duration::from_secs(3600)))).await.is_ok_and(|v| v.int() == 1) {
        return Ok(());
    }
    let cards = company_cards(a, std::slice::from_ref(&e.tid)).await?;
    let from = cards.get(&e.tid).map(|c| c.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "A business".into());
    let text = if e.first { format!("{from} started a conversation with you") } else { format!("{from} sent you a message") };
    notice(a, &e.to, Notice { kind: NOTICE_MESSAGE.into(), text, link: format!("/chat/{}", e.tid), from, ..Default::default() }, false).await;
    Ok(())
}
