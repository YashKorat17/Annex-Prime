mod algorithms;
mod auth;
mod cache;
mod commodities;
mod config;
mod db;
mod docdb;
mod docidx;
mod general;
mod kv;
mod m;
mod mdl;
mod models;
mod ops;

use std::sync::Arc;
use std::time::Duration;

use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderValue, Request};
use axum::middleware;
use axum::routing::{delete, get, patch, post, put};
use axum::Router;
use tower_http::compression::predicate::{NotForContentType, Predicate, SizeAbove};
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::compression::CompressionLayer;
use tower_http::CompressionLevel;

use crate::auth::AuthState;
use crate::cache::RedisCache;
use crate::config::Config;
use crate::docdb::DocDb;
use crate::commodities::{melting, metalrates};
use crate::general::{board, care, desktop, labels, pages, planner, productclear, records_ext, related, reminders, scanner, settings, storage, workforce};
use crate::general::handlers::{
    get_ai_forecast, get_ai_insights, get_ai_models, get_ai_reorder, get_ai_statistics,
    get_ai_statistics_summary, get_ai_works, AppState,
};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

// .env is read before the runtime starts its threads: setting the environment is only safe while one thread runs.
fn main() -> anyhow::Result<()> {
    config::load_dotenv_if_present();
    serve()
}

#[tokio::main]
async fn serve() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "annexprime=info".into()),
        )
        .init();

    let cfg = Config::load()?;
    tracing::info!(
        "starting annex_stats (axum) on {} (db={}, statistics={}_*, files_db={})",
        cfg.addr,
        cfg.database,
        cfg.stats_database,
        cfg.files_database
    );

    let db = Arc::new(DocDb::connect(&cfg).await?);
    let redis = RedisCache::connect(&cfg).await?;
    let auth = AuthState::new();
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        // A server that takes no connection at all is given up sooner than one that is slow to answer.
        .connect_timeout(Duration::from_secs(5))
        .tcp_nodelay(true)
        .pool_max_idle_per_host(8)
        .build()?;

    let version_hdr = (!cfg.version.is_empty())
        .then(|| HeaderValue::from_str(&cfg.version).ok())
        .flatten();
    let state = Arc::new(AppState {
        cfg: cfg.clone(),
        db,
        redis,
        auth,
        http,
        version_hdr,
    });

    // Background cleaners and reminder schedulers.
    storage::spawn_upload_cleaner(state.clone());
    reminders::spawn_reminder_loops(state.clone());
    productclear::spawn_product_clear_loop(state.clone());

    let upload_routes = Router::new()
        .route("/api/storage/files", post(storage::upload_storage_file))
        .route("/api/storage/uploads/{id}", put(storage::put_upload_chunk).delete(storage::cancel_upload))
        .route("/api/storage/uploads/{id}/finish", post(storage::finish_upload))
        .layer(DefaultBodyLimit::disable());

    // Print jobs carry up to 10 MB base64 PDFs; layout saves may carry embedded fonts.
    let print_large_routes = Router::new()
        .route("/api/printing/jobs", post(desktop::submit_print_job))
        .route("/api/desktop/layouts", post(desktop::printer_create_layout))
        .route("/api/desktop/layouts/{id}", put(desktop::printer_update_layout))
        .route("/api/printer/layouts", post(desktop::printer_create_layout))
        .route("/api/printer/layouts/{id}", put(desktop::printer_update_layout))
        .layer(DefaultBodyLimit::max(16 * 1024 * 1024));

    let app = Router::new()
        // AI & analytics
        .route("/api/ai", get(get_ai_insights))
        .route("/api/ai/reorder", get(get_ai_reorder))
        .route("/api/ai/statistics", get(get_ai_statistics))
        .route("/api/ai/statistics/summary", get(get_ai_statistics_summary))
        .route("/api/ai/forecast", get(get_ai_forecast))
        .route("/api/ai/models", get(get_ai_models))
        .route("/api/ai/works", get(get_ai_works))
        // AI insights v1.66: one live board for every tab, and the metal rates of every minute.
        .route("/api/ai/board", get(board::get_board))
        .route("/api/page/{kind}", get(pages::get_page))
        .route("/api/page/{kind}/{what}", get(related::get_hints))
        .route("/api/overview", get(pages::get_overview))
        // A record's page in parts, and what it opens on a click (v2.09).
        .route("/api/related/{kind}/{id}", get(related::get_related))
        .route("/api/related/{kind}/{id}/{what}", get(related::get_opened))
        .route("/api/ai/rates", get(metalrates::get_rates))
        // Melting Process
        .route("/api/melting", get(melting::list_melting).post(melting::create_melting))
        .route("/api/melting/suggestions", get(melting::melting_suggestions))
        .route("/api/melting/calc", post(melting::calc_melting))
        .route("/api/melting/{id}", get(melting::get_melting).patch(melting::update_melting).delete(melting::delete_melting))
        .route("/api/melting/{id}/add-fine", post(melting::add_melting_fine))
        // Storage (non-streaming routes keep default body limit)
        .route("/api/storage", get(storage::list_storage))
        .route("/api/storage/folders", post(storage::create_folder))
        .route("/api/storage/uploads", post(storage::start_upload))
        .route("/api/storage/cad", get(storage::cad_home))
        .route("/api/storage/cad/categories", put(storage::cad_category))
        .route("/api/storage/access", put(storage::storage_access_many))
        .route("/api/storage/{id}", get(storage::get_storage_item).patch(storage::update_storage_item).delete(storage::delete_storage_item))
        .route("/api/storage/{id}/file", get(storage::download_storage_file))
        .route("/api/storage/{id}/share", post(storage::share_storage_item))
        .route("/api/storage/{id}/links", post(storage::storage_links))
        .route("/api/storage/{id}/access", put(storage::storage_access))
        .route("/api/public/storage/{token}", get(storage::public_storage))
        .route("/api/public/storage/{token}/file", get(storage::public_storage_file))
        // Planner
        .route("/api/planner", get(planner::list_planners).post(planner::create_planner))
        .route("/api/planner/{id}", patch(planner::update_planner).delete(planner::delete_planner))
        .route("/api/planner/{id}/milestones/{mid}", post(planner::done_milestone))
        // Reminders
        .route("/api/reminders", get(reminders::list_reminders).post(reminders::create_reminder))
        .route("/api/reminders/{id}", patch(reminders::update_reminder).delete(reminders::delete_reminder))
        .route("/api/reminders/{id}/paid", post(reminders::pay_reminder))
        .route("/api/reminders/{id}/email", post(reminders::email_reminder))
        // Employees & Works
        .route("/api/records/employees", get(workforce::list_employees).post(workforce::create_employee))
        .route("/api/records/employees/{id}", get(workforce::get_employee).patch(workforce::update_employee).delete(workforce::delete_employee))
        .route("/api/records/employees/{id}/costs", put(workforce::save_employee_costs))
        .route("/api/records/works", get(workforce::list_works).post(workforce::create_work))
        .route("/api/records/works/{id}", get(workforce::get_work).patch(workforce::update_work).delete(workforce::delete_work))
        // Scanner
        .route("/api/scan/{channel}/events", get(scanner::scan_events))
        .route("/api/scan/{channel}", post(scanner::send_scan))
        // Customer Care & Problem reports
        .route("/api/public/care", post(care::open_ticket))
        .route("/api/public/care/{track}", get(care::show_ticket).post(care::answer_ticket))
        .route("/api/care", get(care::list_tickets))
        .route("/api/care/safety", get(care::safety_report))
        .route("/api/care/{id}", patch(care::patch_ticket))
        .route("/api/problems", get(care::list_problems).post(care::report_problem))
        .route("/api/problems/{id}", post(care::add_problem_message))
        // Expenses
        .route("/api/records/expenses", get(records_ext::list_expenses).post(records_ext::create_expense))
        .route("/api/records/expenses/{id}", get(records_ext::get_expense).patch(records_ext::update_expense).delete(records_ext::delete_expense))
        // Metal Stocks (commodities)
        .route("/api/records/commodities", get(records_ext::list_commodities).post(records_ext::create_commodity))
        .route("/api/records/commodities/{id}", get(records_ext::get_commodity).patch(records_ext::update_commodity).delete(records_ext::delete_commodity))
        .route("/api/company/fine-decimals", post(records_ext::round_open_fine))
        // Racks & Barcode Labels
        .route("/api/records/racks", get(records_ext::list_racks).post(records_ext::create_rack).patch(records_ext::bulk_update_racks))
        .route("/api/records/racks/{id}", get(records_ext::get_rack).patch(records_ext::update_rack).delete(records_ext::delete_rack))
        .route("/api/records/racks/{id}/stock", post(records_ext::rack_stock))
        .route("/api/records/racks/{id}/shift", post(records_ext::shift_rack))
        .route("/api/records/racks/{id}/history", get(records_ext::rack_history))
        .route("/api/records/racks/refill", get(records_ext::rack_refills))
        .route("/api/records/racks/unracked", get(records_ext::rack_unracked))
        .route("/api/records/racks/{id}/refill", get(records_ext::rack_refill_options).post(records_ext::refill_rack))
        .route("/api/labels", get(labels::list_product_labels).post(labels::create_product_label))
        .route("/api/labels/summary", get(labels::get_product_label_summary))
        .route("/api/labels/bulk", post(labels::create_product_labels_bulk))
        .route("/api/labels/remove", post(labels::remove_product_labels))
        .route("/api/labels/weight-range", post(labels::add_product_weight_range))
        .route("/api/labels/weight-range/{rid}", delete(labels::delete_product_weight_range))
        .route("/api/labels/batches", get(labels::list_label_batches).post(labels::create_label_batch))
        .route("/api/labels/batches/{id}", get(labels::get_label_batch).patch(labels::update_label_batch).delete(labels::delete_label_batch))
        .route("/api/labels/batches/{id}/labels", post(labels::add_labels_to_batch))
        .route("/api/labels/{id}", patch(labels::update_product_label).delete(labels::delete_product_label))
        // Orders
        .route("/api/records/orders", get(records_ext::list_orders).post(records_ext::create_order))
        .route("/api/records/orders/{id}", get(records_ext::get_order).patch(records_ext::update_order).delete(records_ext::delete_order))
        .route("/api/records/orders/{id}/convert", post(records_ext::convert_order_to_invoice))
        // Settings, Account, Firms, Devices, Team, Audit
        .route("/api/auth/me", get(settings::me))
        .route("/api/auth/signature", put(settings::save_signature))
        .route("/api/company", patch(settings::patch_company))
        .route("/api/company/metals", get(settings::company_metals))
        .route("/api/categories", get(settings::list_categories).put(settings::save_categories))
        .route("/api/account", patch(settings::update_account))
        .route("/api/account/safety", get(settings::sign_in_safety))
        .route("/api/account/password", post(settings::account_password))
        .route("/api/account/delete", post(settings::account_delete))
        .route("/api/firms", get(settings::list_firms).post(settings::create_firm))
        .route("/api/firms/{id}/switch", post(settings::switch_firm))
        .route("/api/firms/{id}/privacy", get(settings::firm_privacy_get).post(settings::firm_privacy_post))
        .route("/api/firms/{id}/password", post(settings::firm_password))
        .route("/api/firms/{id}/unblock", post(settings::firm_unblock_device))
        .route("/api/firms/{id}/delete", post(settings::delete_firm))
        .route("/api/privacy/requests", get(settings::list_privacy_requests))
        .route("/api/privacy/requests/{id}/decide", post(settings::decide_privacy_request))
        .route("/api/devices", get(settings::list_devices))
        .route("/api/devices/{id}", delete(settings::remove_device))
        .route("/api/devices/sign-out-all", post(settings::sign_out_all))
        .route("/api/devices/main", post(settings::set_main_device))
        .route("/api/devices/mpin", post(settings::set_pin))
        .route("/api/devices/pins/{id}", delete(settings::remove_pin))
        .route("/api/team", get(settings::list_team).post(settings::create_team_user))
        .route("/api/team/{id}", patch(settings::update_team_user))
        .route("/api/audit", get(settings::list_audit))
        .route("/api/audit/{id}", get(settings::get_audit))
        // Desktop & Legacy Printer APIs
        .route("/api/desktop/login", post(desktop::printer_login))
        .route("/api/desktop/me", get(desktop::printer_me))
        .route("/api/desktop/switch-company", post(desktop::printer_switch_company))
        .route("/api/desktop/heartbeat", post(desktop::printer_heartbeat))
        .route("/api/desktop/logout", post(desktop::printer_logout))
        .route("/api/desktop/events", get(desktop::printer_events))
        .route("/api/desktop/jobs/{id}/file", get(desktop::printer_job_file))
        .route("/api/desktop/jobs/{id}/status", post(desktop::printer_job_status))
        .route("/api/desktop/layout-types", get(desktop::printer_layout_types))
        .route("/api/desktop/layouts", get(desktop::printer_list_layouts))
        .route("/api/desktop/layouts/{id}", delete(desktop::printer_delete_layout))
        .route("/api/desktop/data", get(desktop::desktop_sources))
        .route("/api/desktop/data/{kind}", get(desktop::desktop_records))
        .route("/api/desktop/data/{kind}/{id}", get(desktop::desktop_record_data))
        .route("/api/desktop/input", post(desktop::printer_device_input))
        .route("/api/desktop/ports", post(desktop::printer_update_ports))
        .route("/api/desktop/notices", get(desktop::printer_notices))
        .route("/api/printer/login", post(desktop::printer_login))
        .route("/api/printer/me", get(desktop::printer_me))
        .route("/api/printer/switch-company", post(desktop::printer_switch_company))
        .route("/api/printer/heartbeat", post(desktop::printer_heartbeat))
        .route("/api/printer/logout", post(desktop::printer_logout))
        .route("/api/printer/events", get(desktop::printer_events))
        .route("/api/printer/jobs/{id}/file", get(desktop::printer_job_file))
        .route("/api/printer/jobs/{id}/status", post(desktop::printer_job_status))
        .route("/api/printer/layout-types", get(desktop::printer_layout_types))
        .route("/api/printer/layouts", get(desktop::printer_list_layouts))
        .route("/api/printer/layouts/{id}", delete(desktop::printer_delete_layout))
        .route("/api/printer/data", get(desktop::desktop_sources))
        .route("/api/printer/data/{kind}", get(desktop::desktop_records))
        .route("/api/printer/data/{kind}/{id}", get(desktop::desktop_record_data))
        .route("/api/printer/input", post(desktop::printer_device_input))
        .route("/api/printer/ports", post(desktop::printer_update_ports))
        .route("/api/printer/notices", get(desktop::printer_notices))
        .route("/api/printer/print-settings", get(desktop::legacy_get_print_settings).put(desktop::legacy_save_print_settings))
        // Web Printing APIs
        .route("/api/printing/devices", get(desktop::list_printing_devices))
        .route("/api/printing/devices/{id}", delete(desktop::delete_printing_device))
        .route("/api/printing/devices/{id}/default", post(desktop::set_default_printing_device))
        .route("/api/printing/devices/{id}/port", post(desktop::control_device_port))
        .route("/api/printing/input/stream", get(desktop::device_input_stream))
        .route("/api/printing/input", post(desktop::send_device_input))
        .route("/api/printing/layouts", get(desktop::list_web_layouts))
        .route("/api/printing/labels", get(desktop::list_api_labels))
        .merge(upload_routes)
        .merge(print_large_routes)
        .with_state(state.clone());

    // The new server's parts share the older modules' databases and caches; its routes join theirs, and every
    // request passes the same outer guards. A path no route has is the web app's (its files, or index.html).
    let a = general::App::new(state).await?;
    general::start(&a).await?;
    let fa = a.clone();
    let fallback = move |req: Request<axum::body::Body>| {
        let a = fa.clone();
        async move {
            let (p, _) = req.into_parts();
            general::statics::serve(a, p.method, p.uri.path().to_string(), p.headers).await
        }
    };
    let app = app
        .merge(general::routes::router(&a))
        .method_not_allowed_fallback(fallback.clone())
        .fallback(fallback)
        .layer(middleware::from_fn_with_state(a.clone(), general::guard::global))
        .layer(CompressionLayer::new().gzip(true).quality(CompressionLevel::Fastest).compress_when(
            // Replies under 1 KB go out as they are: gzip makes them no smaller and costs a compressor's start each time.
            SizeAbove::new(1024).and(NotForContentType::GRPC).and(NotForContentType::IMAGES).and(NotForContentType::SSE).and(general::guard::compress_when),
        ))
        // A handler that panics answers 500 for its own request alone; the server and everybody else's requests go on.
        .layer(CatchPanicLayer::new());

    let listener = tokio::net::TcpListener::bind(&cfg.addr).await?;
    axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>())
        .with_graceful_shutdown(shutdown_signal(a.clone()))
        .await?;
    general::stop(&a).await;
    Ok(())
}

async fn shutdown_signal(a: general::A) {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    // Background loops stop with the server.
    a.quit.cancel();
}
