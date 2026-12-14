mod aes;
mod algorithms;
mod auth;
mod auth_api;
mod backups;
mod bg_jobs;
mod book;
mod cache;
mod care;
mod config;
mod core_records;
mod desktop;
mod docdb;
mod docidx;
mod forecast;
mod handlers;
mod images;
mod insights;
mod intel;
mod labels;
mod live;
mod mart;
mod mcx;
mod mcx_api;
mod melting;
mod models;
mod ops;
mod patterns;
mod payments;
mod planner;
mod records_ext;
mod reminders;
mod root_console;
mod scanner;
mod search;
mod settings;
mod site;
mod stats;
mod storage;
mod summary;
mod workdue;
mod workforce;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{ConnectInfo, DefaultBodyLimit, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, HeaderName, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS};
use axum::http::{HeaderValue, Request};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{delete, get, patch, post, put};
use axum::Router;
use tower_http::compression::CompressionLayer;
use tower_http::CompressionLevel;

use crate::auth::{init_auth_hook, AuthState};
use crate::cache::RedisCache;
use crate::config::Config;
use crate::docdb::DocDb;
use crate::handlers::{
    get_ai_forecast, get_ai_insights, get_ai_models, get_ai_reorder, get_ai_statistics,
    get_ai_statistics_summary, get_ai_works, health, internal_count, internal_evaluate,
    internal_persist_insights, internal_persist_reorder, internal_works_due, AppState,
};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const SEC_HEADERS: [(HeaderName, HeaderValue); 6] = [
    (X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
    (X_FRAME_OPTIONS, HeaderValue::from_static("DENY")),
    (HeaderName::from_static("referrer-policy"), HeaderValue::from_static("no-referrer")),
    (CACHE_CONTROL, HeaderValue::from_static("no-store")),
    (CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'")),
    (HeaderName::from_static("cross-origin-resource-policy"), HeaderValue::from_static("same-site")),
];
const X_APP_VERSION: HeaderName = HeaderName::from_static("x-app-version");

async fn security_headers(
    State(state): State<Arc<AppState>>,
    req: Request<axum::body::Body>,
    next: Next,
) -> Response {
    let path = req.uri().path();
    let is_api = path == "/health" || path.starts_with("/api/") || path.starts_with("/internal/");
    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();
    for (k, v) in &SEC_HEADERS {
        if !is_api && (*k == CONTENT_SECURITY_POLICY || *k == CACHE_CONTROL) {
            continue;
        }
        if *k == CACHE_CONTROL {
            headers.entry(k).or_insert_with(|| v.clone());
        } else {
            headers.insert(k, v.clone());
        }
    }
    if let Some(ref hv) = state.version_hdr {
        headers.insert(X_APP_VERSION, hv.clone());
    }
    resp
}

fn ip_in_cidr(ip: std::net::IpAddr, cidr: &str) -> bool {
    let s = cidr.trim();
    if let Some((net_s, bits_s)) = s.split_once('/') {
        let Ok(net_ip) = net_s.parse::<std::net::IpAddr>() else { return false };
        let Ok(bits) = bits_s.parse::<u32>() else { return false };
        return match (ip, net_ip) {
            (std::net::IpAddr::V4(a), std::net::IpAddr::V4(b)) if bits <= 32 => {
                let mask = if bits == 0 { 0u32 } else { !0u32 << (32 - bits) };
                (u32::from(a) & mask) == (u32::from(b) & mask)
            }
            (std::net::IpAddr::V6(a), std::net::IpAddr::V6(b)) if bits <= 128 => {
                let mask = if bits == 0 { 0u128 } else { !0u128 << (128 - bits) };
                (u128::from(a) & mask) == (u128::from(b) & mask)
            }
            _ => false,
        };
    }
    s.parse::<std::net::IpAddr>().is_ok_and(|p| p == ip)
}

fn is_trusted_proxy(ip: std::net::IpAddr, cfg: &Config) -> bool {
    ip.is_loopback() || cfg.trusted_proxies.iter().any(|c| ip_in_cidr(ip, c))
}

async fn resolve_client_ip(
    State(state): State<Arc<AppState>>,
    mut req: Request<axum::body::Body>,
    next: Next,
) -> Response {
    let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
    req.headers_mut().remove("x-annex-real-ip");
    let resolved = match peer {
        Some(p) if is_trusted_proxy(p, &state.cfg) => {
            let mut chosen: Option<String> = None;
            if let Some(xff) = req.headers().get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
                for raw in xff.split(',').rev() {
                    let s = raw.trim();
                    if let Ok(ip) = s.parse::<std::net::IpAddr>() {
                        if !is_trusted_proxy(ip, &state.cfg) {
                            chosen = Some(ip.to_string());
                            break;
                        }
                    }
                }
                if chosen.is_none() {
                    chosen = xff
                        .split(',')
                        .map(str::trim)
                        .find(|s| s.parse::<std::net::IpAddr>().is_ok())
                        .map(ToString::to_string);
                }
            }
            chosen.unwrap_or_else(|| p.to_string())
        }
        Some(p) => p.to_string(),
        None => req
            .headers()
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(',').next())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("127.0.0.1")
            .to_string(),
    };
    if let Ok(hv) = HeaderValue::from_str(&resolved) {
        req.headers_mut().insert("x-annex-real-ip", hv);
    }
    next.run(req).await
}

fn run_healthcheck() -> ! {
    use std::io::{Read, Write};
    let port = std::env::var("STATS_ADDR")
        .ok()
        .and_then(|a| a.rsplit_once(':').map(|(_, p)| p.to_string()))
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(8080);
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(2)) else {
        std::process::exit(1);
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    if stream.write_all(b"GET /api/status HTTP/1.0\r\nHost: localhost\r\n\r\n").is_err() {
        std::process::exit(1);
    }
    let mut buf = [0u8; 64];
    let Ok(n) = stream.read(&mut buf) else {
        std::process::exit(1);
    };
    let head = String::from_utf8_lossy(&buf[..n]);
    if head.starts_with("HTTP/1.") && head.contains(" 200 ") {
        std::process::exit(0);
    }
    std::process::exit(1);
}

fn main() -> anyhow::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--healthcheck") {
        run_healthcheck();
    }
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(async_main())
}

async fn async_main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "annexprime_stats=info".into()),
        )
        .init();

    let cfg = Config::load();
    tracing::info!(
        "starting annex_stats (axum) on {} (db={}, stats_db={}, files_db={})",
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
    ops::init_runtime(&state.cfg, &state.redis);
    init_auth_hook(Arc::downgrade(&state));

    // Background cleaners, schedulers, RediSearch sync, MCX poller, and auto-backups.
    storage::spawn_upload_cleaner(state.clone());
    reminders::spawn_reminder_loops(state.clone());
    search::spawn_search_sync(state.clone());
    backups::spawn_auto_backups(state.clone());
    bg_jobs::spawn_all_bg_jobs(state.clone());
    mcx_api::spawn_mcx_poller(state.clone());

    let upload_routes = Router::new()
        .route("/api/storage/files", post(storage::upload_storage_file))
        .route("/api/storage/uploads/{id}", put(storage::put_upload_chunk).delete(storage::cancel_upload))
        .route("/api/storage/uploads/{id}/finish", post(storage::finish_upload))
        .route("/api/backups", post(backups::add_backup))
        .route("/api/root/downloads", post(root_console::upload_download))
        .route("/api/images", post(images::upload_image))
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
        .route("/health", get(health))
        .route("/api/status", get(live::status))
        .route("/robots.txt", get(live::robots))
        .route("/sitemap.xml", get(live::sitemap))
        .route("/api/live", get(live::live_events))
        // Auth & M-Pin
        .route("/api/auth/otp", post(auth_api::send_otp))
        .route("/api/auth/register", post(auth_api::register))
        .route("/api/auth/login", post(auth_api::login))
        .route("/api/auth/reset", post(auth_api::reset_password))
        .route("/api/auth/logout", post(auth_api::logout))
        .route("/api/auth/mpin/challenge", post(auth_api::pin_challenge))
        .route("/api/auth/mpin", get(auth_api::pin_status).post(auth_api::pin_login).delete(auth_api::forget_pin))
        .route("/api/auth/login-approval", post(auth_api::login_approval))
        // Public site, downloads, care, storage, payment links
        .route("/api/public/plans", get(site::site_plans))
        .route("/api/public/site", get(site::site_info))
        .route("/api/public/downloads", get(site::site_downloads))
        .route("/api/public/downloads/{file}", get(site::site_download))
        .route("/api/public/pay/{token}", get(payments::public_pay_link))
        .route("/api/public/pay/{token}/claim", post(payments::claim_pay_link))
        .route("/api/public/pay/{token}/phonepe", post(payments::pay_link_checkout))
        .route("/api/public/phonepe/{scope}", post(payments::phonepe_webhook))
        // AI & analytics
        .route("/api/ai", get(get_ai_insights))
        .route("/api/ai/reorder", get(get_ai_reorder).post(core_records::ai_send_reorder))
        .route("/api/ai/statistics", get(get_ai_statistics))
        .route("/api/ai/statistics/summary", get(get_ai_statistics_summary))
        .route("/api/ai/forecast", get(get_ai_forecast))
        .route("/api/ai/models", get(get_ai_models))
        .route("/api/ai/works", get(get_ai_works))
        // Search, Images, MCX
        .route("/api/search", get(search::search_records))
        .route("/api/images/{id}", get(images::get_image))
        .route("/api/mcx/prices", get(mcx_api::mcx_prices))
        .route("/api/mcx/history", get(mcx_api::mcx_history))
        .route("/api/mcx/expiries", get(mcx_api::mcx_expiries))
        // Payments, paylinks, payouts, plans
        .route("/api/paylinks", get(payments::list_pay_links).post(payments::create_pay_link))
        .route("/api/paylinks/{id}/check", post(payments::check_pay_link))
        .route("/api/paylinks/{id}/cancel", post(payments::cancel_pay_link))
        .route("/api/paylinks/{id}/paid", post(payments::mark_pay_link))
        .route("/api/payouts", get(payments::payouts))
        .route("/api/plans/pay", get(payments::plan_pay_info))
        .route("/api/plans/{id}/buy", post(payments::buy_plan))
        .route("/api/plans/orders/{id}", get(payments::plan_order))
        // AES & Notices
        .route("/api/aes", get(aes::list_aes))
        .route("/api/aes/find", get(aes::find_aes))
        .route("/api/aes/matches", get(aes::list_matches).post(aes::decide_match))
        .route("/api/aes/added/{id}", post(aes::mark_added))
        .route("/api/aes/accept/{id}", post(aes::accept_aes))
        .route("/api/aes/unaccept/{id}", post(aes::unaccept_aes).delete(aes::keep_accepted))
        .route("/api/notices", get(aes::list_notices))
        .route("/api/notices/read", post(aes::read_notices))
        .route("/api/notices/archive", post(aes::archive_notices))
        // Backups (master + root only)
        .route("/api/backups", get(backups::list_backups))
        .route("/api/backups/{id}", get(backups::download_backup).delete(backups::delete_backup))
        .route("/api/backups/{id}/restore", post(backups::restore_backup))
        // Root Console (master + root + unlock only)
        .route("/api/root/unlock", get(root_console::root_lock_state).post(root_console::unlock_root).delete(root_console::lock_root))
        .route("/api/root/overview", get(root_console::root_overview))
        .route("/api/root/accounts", get(root_console::root_accounts))
        .route("/api/root/accounts/{id}/subscription", put(root_console::give_subscription).delete(root_console::end_subscription))
        .route("/api/root/accounts/{id}/suspend", post(root_console::suspend_account))
        .route("/api/root/accounts/{id}/storage", patch(root_console::set_storage_limit))
        .route("/api/root/people/{id}/ai", post(root_console::ai_access))
        .route("/api/root/people/{id}/live-rate", post(root_console::live_rate_access))
        .route("/api/root/plans", get(root_console::list_plans).post(root_console::create_plan))
        .route("/api/root/plans/{id}", patch(root_console::update_plan).delete(root_console::delete_plan))
        .route("/api/root/payments", get(root_console::root_payments).put(root_console::save_root_payments))
        .route("/api/root/plan-orders/{id}", post(root_console::decide_plan_order))
        .route("/api/root/settlements", get(root_console::root_settlements))
        .route("/api/root/settlements/{tid}", post(root_console::settle))
        .route("/api/root/site", put(root_console::save_site_flags))
        .route("/api/root/problems", get(root_console::root_problems))
        .route("/api/root/problems/{id}", patch(root_console::patch_problem))
        .route("/api/root/usage", get(root_console::root_usage))
        .route("/api/root/logs", get(root_console::root_logs))
        .route("/api/root/logs/{day}", get(root_console::root_log_file))
        .route("/api/root/activity", get(root_console::root_activity_all))
        .route("/api/root/blocks", get(root_console::list_blocks))
        .route("/api/root/blocks/{id}", patch(root_console::keep_block).delete(root_console::lift_block))
        .route("/api/root/downloads/{file}", delete(root_console::delete_download))
        .route("/api/root/companies/{tid}/data", get(root_console::root_company_data))
        .route("/api/root/companies/{tid}/data/{kind}", get(root_console::root_company_records))
        .route("/api/root/companies/{tid}/verified", put(root_console::set_verified))
        .route("/api/root/mcx", get(root_console::root_mcx))
        .route("/api/root/mcx/refresh", post(root_console::root_mcx_refresh))
        .route("/api/root/mcx/expiries", post(root_console::root_mcx_add))
        .route("/api/root/mcx/expiries/{commodity}/{date}", delete(root_console::root_mcx_remove))
        .route("/api/root/mcx/default", put(root_console::root_mcx_default))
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
        .route("/api/storage/{id}", get(storage::get_storage_item).patch(storage::update_storage_item).delete(storage::delete_storage_item))
        .route("/api/storage/{id}/file", get(storage::download_storage_file))
        .route("/api/storage/{id}/share", post(storage::share_storage_item))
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
        .route("/api/public/care/check", post(care::check_link))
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
        // Core records (customers, products, invoices, retail, estimates, payments, wages) + sub-routes
        .route("/api/records/{kind}", get(core_records::list_core_record).post(core_records::create_core_record).patch(core_records::bulk_update_core))
        .route("/api/records/{kind}/{id}", get(core_records::get_core_record).patch(core_records::update_core_record).delete(core_records::delete_core_record))
        .route("/api/records/{kind}/{id}/issue", post(core_records::issue_invoice))
        .route("/api/records/{kind}/{id}/convert", post(core_records::convert_estimate))
        .route("/api/records/{kind}/{id}/stock", post(core_records::adjust_stock))
        .route("/api/records/{kind}/{id}/history", get(core_records::core_history))
        .route("/api/records/{kind}/{id}/marginers", put(core_records::save_marginers))
        .route("/api/records/{kind}/{id}/processes", post(core_records::add_process).put(core_records::save_job))
        .route("/api/records/{kind}/{id}/processes/{pid}", patch(core_records::update_process).delete(core_records::delete_process))
        .route("/api/records/{kind}/{id}/settle", post(core_records::settle_party))
        .route("/api/records/{kind}/{id}/pay", post(core_records::pay_retail))
        .route("/api/records/{kind}/{id}/pay/{pid}", delete(core_records::unpay_retail))
        .route("/api/records/{kind}/{id}/comments", post(core_records::add_comment))
        .route("/api/records/{kind}/{id}/email", post(core_records::email_record))
        .route("/api/settlements", get(core_records::list_settlements))
        .route("/api/settlements/{id}", get(core_records::get_settlement).delete(core_records::undo_settlement))
        // Settings, Account, Firms, Devices, Team, Audit
        .route("/api/auth/me", get(settings::me))
        .route("/api/auth/signature", put(settings::save_signature))
        .route("/api/company", patch(settings::patch_company))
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
        // AnnexMart (disabled unless ANNEXMART_ENABLED=yes)
        .route("/api/posts", axum::routing::any(mart::mart_disabled))
        .route("/api/posts/{*rest}", axum::routing::any(mart::mart_disabled))
        .route("/api/chat", axum::routing::any(mart::mart_disabled))
        .route("/api/chat/{*rest}", axum::routing::any(mart::mart_disabled))
        // Internal hooks (kept for compatibility, blocked externally by Caddy)
        .route("/internal/works/due", get(internal_works_due))
        .route("/internal/stats/evaluate", post(internal_evaluate))
        .route("/internal/stats/persist-insights", post(internal_persist_insights))
        .route("/internal/stats/persist-reorder", post(internal_persist_reorder))
        .route("/internal/stats/count", get(internal_count))
        .merge(upload_routes)
        .merge(print_large_routes)
        .fallback(live::serve_static)
        .layer(middleware::from_fn_with_state(state.clone(), auth_api::blocked_device))
        .layer(middleware::from_fn_with_state(state.clone(), resolve_client_ip))
        .layer(middleware::from_fn_with_state(state.clone(), auth_api::host_gate))
        .layer(CompressionLayer::new().gzip(true).quality(CompressionLevel::Fastest))
        .layer(middleware::from_fn_with_state(state.clone(), security_headers))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&cfg.addr).await?;
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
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
}
