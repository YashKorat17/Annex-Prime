//! The API's routes and the guards each passes (guard.rs), in the order they run. The older modules (settings,
//! records_ext, workforce, desktop, labels…) put up their own routes in main.rs; these are the rest of the API, and
//! all of them pass the outer guards (guard::global).

use axum::http::Method;

use super::guard::{G, OWN_CAD, OWN_PAYLINK, OWN_RECORD, OWN_SETTLE};
use crate::commodities::market;
use super::web::{by_part, h, part, Routes};
use super::{aes_pages, ai, apis, auth, backup, block, cad, chat, follows, payments, posts, root, site, files, ledger, live, mail, pins, process, record_more, record_ops, records, reqlog, roles, search, statics, A};

/// auth_limit is the sign-in page's limit: every call that tries a password, code or M-Pin counts on it.
fn auth_limit() -> G {
    G::Rate("auth", 15, 60)
}

/// root_open: the root console's routes, for the root account alone, with the password confirmed lately.
fn root_open() -> Vec<G> {
    vec![G::RootOnly, G::Rate("root", 120, 60), G::RootUnlocked]
}

/// router puts up every route of this file's modules.
pub fn router(a: &A) -> axum::Router {
    let mut r = Routes::new(a.clone());
    let (get, post, put, delete, patch) = (Method::GET, Method::POST, Method::PUT, Method::DELETE, Method::PATCH);

    r.add(get.clone(), "/api/status", vec![], h(statics::status));
    r.add(get.clone(), "/robots.txt", vec![], h(statics::robots));
    r.add(get.clone(), "/sitemap.xml", vec![], h(statics::sitemap));

    // Signing in, registering, codes and M-Pins. Every call that tries a password, code or M-Pin is scored first
    // (risk.rs): low risk goes through, medium risk solves a quick check, high risk is dropped, and five wrong tries
    // lock the client, before any password is hashed. The M-Pin challenge is asked for before every M-Pin sign-in and
    // switch, so it has a limit of its own; each one is used once and lasts 90 seconds.
    r.add(post.clone(), "/api/auth/mpin/challenge", vec![G::Rate("mpin-challenge", 60, 60)], h(pins::pin_challenge));
    r.add(post.clone(), "/api/auth/login-approval", vec![G::Rate("login-approval", 60, 60)], h(auth::login_approval));
    r.add(post.clone(), "/api/auth/otp", vec![auth_limit(), G::Risk("code")], h(mail::send_otp));
    r.add(post.clone(), "/api/auth/register", vec![auth_limit(), G::Risk("register")], h(auth::register));
    r.add(post.clone(), "/api/auth/login", vec![auth_limit(), G::Risk("sign-in")], h(auth::login));
    r.add(post.clone(), "/api/auth/reset", vec![auth_limit(), G::Risk("reset")], h(auth::reset_password));
    r.add(get.clone(), "/api/auth/mpin", vec![auth_limit()], h(pins::pin_status));
    r.add(post.clone(), "/api/auth/mpin", vec![auth_limit(), G::Risk("M-Pin sign-in")], h(pins::pin_login));
    r.add(delete.clone(), "/api/auth/mpin", vec![auth_limit()], h(pins::forget_pin));

    // The signed-in app.
    r.api(post.clone(), "/api/auth/logout", vec![], h(auth::logout));
    r.api(get.clone(), "/api/live", vec![], h(live::live_events));

    // The company's own roles and a member's new password (roles.rs): for the owner and administrators.
    r.api(get.clone(), "/api/roles", vec![], h(roles::list_roles));
    r.api(post.clone(), "/api/roles", vec![], h(roles::save_role));
    r.api(patch.clone(), "/api/roles/:id", vec![], h(roles::save_role));
    r.api(delete.clone(), "/api/roles/:id", vec![], h(roles::delete_role));
    r.api(post.clone(), "/api/team/:id/password", vec![G::Rate("member-password", 20, 3600)], h(roles::reset_member_password));

    // CAD designs and the Wax Department (cad.rs). A file goes up as it arrives, never whole in memory.
    let design = || vec![G::Permit("cad"), G::Own(OWN_CAD)];
    let wax = || vec![G::Permit("wax"), G::Own(OWN_CAD)];
    r.api(get.clone(), "/api/cad", vec![G::Permit("cad")], h(cad::list_cad));
    r.api_stream(post.clone(), "/api/cad", vec![G::Permit("cad"), G::Rate("cad-upload", 120, 3600)], h(cad::add_cad));
    r.api(patch.clone(), "/api/cad/:id", design(), h(cad::edit_cad));
    r.api(delete.clone(), "/api/cad/:id", design(), h(cad::delete_cad));
    r.api(get.clone(), "/api/cad/:id/file", design(), h(cad::cad_file));
    r.api_stream(put.clone(), "/api/cad/:id/file", design(), h(cad::replace_file));
    r.api(get.clone(), "/api/wax", vec![G::Permit("wax")], h(cad::list_wax));
    r.api(get.clone(), "/api/wax/:id/file", wax(), h(cad::wax_file));
    r.api(post.clone(), "/api/wax/:id/new", wax(), h(cad::wax_again));

    // Label APIs (apis.rs): what AnnexOne Desktop's layouts can print besides the built-in types.
    let portal = || vec![G::Permit("printing")];
    r.api(get.clone(), "/api/apis", portal(), h(apis::list_apis));
    r.api(get.clone(), "/api/apis/records", portal(), h(apis::api_records));
    r.api(post.clone(), "/api/apis", portal(), h(apis::save_api));
    r.api(post.clone(), "/api/apis/test", portal(), h(apis::test_api));
    r.api(patch.clone(), "/api/apis/:id", portal(), h(apis::save_api));
    r.api(delete.clone(), "/api/apis/:id", portal(), h(apis::delete_api));

    // Records: every kind of record (/records/:kind). The role must be allowed the kind (Permit), and a record by ID
    // must be the company's (Own), before any handler runs. The older modules put up works, employees, orders, racks,
    // expenses and metal stock entries by their own paths; a path or method they lack comes here. Of those lists only
    // PATCH (a bulk edit) is missing there, and none of those kinds takes one.
    let one = || vec![G::Permit(""), G::Own(OWN_RECORD)];
    r.api(get.clone(), "/api/records/:kind", vec![G::Permit("")], h(records::list_records));
    r.api(post.clone(), "/api/records/:kind", vec![G::Permit("")], h(record_ops::create_record));
    r.api(patch.clone(), "/api/records/:kind", vec![G::Permit("")], h(record_ops::bulk_update));
    r.api(patch.clone(), "/api/records/employees", vec![G::Permit("employees")], h(record_ops::no_bulk));
    r.api(patch.clone(), "/api/records/works", vec![G::Permit("works")], h(record_ops::no_bulk));
    r.api(patch.clone(), "/api/records/expenses", vec![G::Permit("expenses")], h(record_ops::no_bulk));
    r.api(patch.clone(), "/api/records/commodities", vec![G::Permit("commodities")], h(record_ops::no_bulk));
    r.api(patch.clone(), "/api/records/orders", vec![G::Permit("orders")], h(record_ops::no_bulk));
    r.api(patch.clone(), "/api/records/:kind/:id", one(), h(record_ops::update_record));
    r.api(delete.clone(), "/api/records/:kind/:id", one(), h(record_ops::archive_record));
    r.api(post.clone(), "/api/records/:kind/:id/issue", one(), h(record_ops::issue_invoice));
    r.api(post.clone(), "/api/records/:kind/:id/convert", one(), h(record_ops::convert_to_invoice));
    r.api(post.clone(), "/api/records/:kind/:id/stock", one(), h(record_ops::adjust_stock));
    r.api(post.clone(), "/api/records/:kind/:id/pay", one(), h(record_ops::pay_retail));
    r.api(delete.clone(), "/api/records/:kind/:id/pay/:pid", one(), h(record_ops::unpay_retail));
    r.api(post.clone(), "/api/records/:kind/:id/comments", one(), h(ledger::add_comment));
    r.api(get.clone(), "/api/records/:kind/:id/history", one(), h(record_more::record_history));
    r.api(put.clone(), "/api/records/:kind/:id/marginers", one(), h(record_more::save_marginers));
    r.api(post.clone(), "/api/records/:kind/:id/processes", one(), h(process::add_process));
    r.api(put.clone(), "/api/records/:kind/:id/processes", one(), h(process::save_job));
    r.api(patch.clone(), "/api/records/:kind/:id/processes/:pid", one(), h(process::update_process));
    r.api(delete.clone(), "/api/records/:kind/:id/processes/:pid", one(), h(process::delete_process));
    r.api(post.clone(), "/api/records/:kind/:id/settle", one(), h(record_more::settle_party));
    r.api(post.clone(), "/api/records/:kind/:id/shift", one(), h(record_ops::unsupported));
    r.api(put.clone(), "/api/records/:kind/:id/costs", one(), h(record_ops::unknown_module));
    let mut email = one();
    email.push(G::Rate("record-email", 60, 3600));
    r.api(post.clone(), "/api/records/:kind/:id/email", email, h(record_more::email_record));
    r.api(get.clone(), "/api/settlements", vec![], h(record_more::list_settlements));
    r.api(get.clone(), "/api/settlements/:id", vec![G::Own(OWN_SETTLE)], h(record_more::get_settlement));
    r.api(delete.clone(), "/api/settlements/:id", vec![G::Own(OWN_SETTLE)], h(record_more::undo_settlement));

    // The request log: every request of the company, with who sent it and its latency (reqlog.rs); owners and
    // administrators read it, as the activity log.
    r.api(get.clone(), "/api/requests", vec![], h(reqlog::list));

    // Search: exact codes first, then RediSearch, then a scan of the text; a few searches run at once (SearchSeated).
    r.api(get.clone(), "/api/search", vec![G::SearchSeated], h(search::search_records));

    // The Annex Ecosystem, records between companies. These look across companies by design, so their handlers check
    // each match themselves. Find hands over a business's contact details, so scraping them stays slow: a person adds a
    // few at a time. Accepting what arrived; taking it back takes both businesses.
    r.api(get.clone(), "/api/aes", vec![], h(aes_pages::list_aes));
    r.api(get.clone(), "/api/aes/find", vec![G::Rate("aes-find", 60, 3600)], h(aes_pages::find_aes));
    r.api(get.clone(), "/api/aes/matches", vec![], h(aes_pages::list_matches));
    r.api(post.clone(), "/api/aes/added/:id", vec![], h(aes_pages::mark_added));
    r.api(post.clone(), "/api/aes/accept/:id", vec![G::Rate("aes-accept", 120, 60)], h(aes_pages::accept_aes));
    r.api(post.clone(), "/api/aes/unaccept/:id", vec![G::Rate("aes-accept", 120, 60)], h(aes_pages::unaccept_aes));
    r.api(delete.clone(), "/api/aes/unaccept/:id", vec![], h(aes_pages::keep_accepted));
    r.api(post.clone(), "/api/aes/matches", vec![], h(aes_pages::decide_match));
    r.api(get.clone(), "/api/notices", vec![], h(aes_pages::list_notices));
    r.api(post.clone(), "/api/notices/read", vec![], h(aes_pages::read_notices));
    r.api(post.clone(), "/api/notices/archive", vec![], h(aes_pages::archive_notices));

    // Images: product photos, signatures, logos and link banners. An image's own query names the company, so photos,
    // of which a page loads many, cost one read each.
    r.api(post.clone(), "/api/images", vec![], h(files::upload_image));
    r.api(get.clone(), "/api/images/:id", vec![], h(files::get_image));

    // MCX Silver and Gold live quotes of the default contract and the stored expiry dates, read only: the dates are the
    // same for every company and only root changes them (/api/root/mcx). Prices are rupees a kilogram for both metals;
    // history is what the hourly store keeps.
    r.api(get.clone(), "/api/mcx/prices", vec![], h(market::mcx_prices));
    r.api(get.clone(), "/api/mcx/history", vec![], h(market::mcx_history));
    r.api(get.clone(), "/api/mcx/expiries", vec![], h(market::mcx_expiries));
    r.api(get.clone(), "/api/root/mcx", root_open(), h(market::root_mcx));
    let mut refresh = root_open();
    refresh.push(G::Rate("mcx-refresh", 6, 600));
    r.api(post.clone(), "/api/root/mcx/refresh", refresh, h(market::root_mcx_refresh));
    r.api(post.clone(), "/api/root/mcx/expiries", root_open(), h(market::root_mcx_add));
    r.api(delete.clone(), "/api/root/mcx/expiries/:commodity/:date", root_open(), h(market::root_mcx_remove));
    r.api(put.clone(), "/api/root/mcx/default", root_open(), h(market::root_mcx_default));

    // The public site: plans, its switches and the installers, for anyone (the public limit, no session).
    let public = || vec![G::LocalRate("public", 600, 60)];
    r.add(get.clone(), "/api/public/plans", public(), h(site::site_plans));
    r.add(get.clone(), "/api/public/site", public(), h(site::site_info));
    r.add(get.clone(), "/api/public/downloads", public(), h(site::site_downloads));
    r.add(get.clone(), "/api/public/downloads/:file", public(), h(site::site_download));
    r.api(put.clone(), "/api/root/site", root_open(), h(site::save_site_flags));
    r.api_stream(post.clone(), "/api/root/downloads", root_open(), h(site::upload_download));
    r.api(delete.clone(), "/api/root/downloads/:file", root_open(), h(site::delete_download));

    // Payment links and the company's online payments (feature payments), and paying for plans (every plan). The page a
    // payment link opens, and PhonePe telling of an order, need no session.
    r.api(get.clone(), "/api/paylinks", vec![G::Permit("payments")], h(payments::list_pay_links));
    r.api(post.clone(), "/api/paylinks", vec![G::Permit("payments"), G::Rate("paylink-new", 60, 3600)], h(payments::create_pay_link));
    let link = |more: Vec<G>| [vec![G::Permit("payments"), G::Own(OWN_PAYLINK)], more].concat();
    r.api(post.clone(), "/api/paylinks/:id/check", link(vec![G::Rate("paylink-check", 30, 60)]), h(payments::check_pay_link));
    r.api(post.clone(), "/api/paylinks/:id/cancel", link(vec![]), h(payments::cancel_pay_link));
    r.api(post.clone(), "/api/paylinks/:id/paid", link(vec![]), h(payments::mark_pay_link));
    r.api(get.clone(), "/api/payouts", vec![G::Permit("payments")], h(payments::payouts));
    r.api(get.clone(), "/api/plans/pay", vec![], h(payments::plan_pay_info));
    r.api(post.clone(), "/api/plans/:id/buy", vec![G::Rate("plan-buy", 10, 3600)], h(payments::buy_plan));
    r.api(get.clone(), "/api/plans/orders/:id", vec![G::Rate("plan-order", 60, 60)], h(payments::plan_order));
    r.add(get.clone(), "/api/public/pay/:token", public(), h(payments::public_pay_link));
    r.add(post.clone(), "/api/public/pay/:token/claim", public(), h(payments::claim_pay_link));
    r.add(post.clone(), "/api/public/pay/:token/phonepe", public(), h(payments::pay_link_checkout));
    r.add(post.clone(), "/api/public/phonepe/:scope", public(), h(payments::phonepe_webhook));
    r.api(get.clone(), "/api/root/payments", root_open(), h(payments::root_payments));
    r.api(put.clone(), "/api/root/payments", root_open(), h(payments::save_root_payments));
    r.api(post.clone(), "/api/root/plan-orders/:id", root_open(), h(payments::decide_plan_order));
    r.api(get.clone(), "/api/root/settlements", root_open(), h(payments::root_settlements));
    r.api(post.clone(), "/api/root/settlements/:tid", root_open(), h(payments::settle));

    // Backups of the whole database, for the root account alone. Installers the public site offers are put up and
    // taken down only through the root console (/api/root/downloads), behind master's emailed code and password.
    r.api(get.clone(), "/api/backups", vec![], h(backup::list_backups));
    r.api_stream(post.clone(), "/api/backups", vec![], h(backup::add_backup));
    r.api(get.clone(), "/api/backups/:id", vec![], h(backup::download_backup));
    r.api(post.clone(), "/api/backups/:id/restore", vec![], h(backup::restore_backup));
    r.api(delete.clone(), "/api/backups/:id", vec![], h(backup::delete_backup));

    // The root console's blocked devices: {forGood: true} keeps a block until it is lifted; DELETE lifts it.
    r.api(get.clone(), "/api/root/blocks", root_open(), h(block::list_blocks));
    r.api(patch.clone(), "/api/root/blocks/:id", root_open(), h(block::keep_block));
    r.api(delete.clone(), "/api/root/blocks/:id", root_open(), h(block::lift_block));

    // AnnexOne AI's reorders become purchase orders, one per supplier (ai.rs); the insights are the analytics modules'.
    r.api(post.clone(), "/api/ai/reorder", vec![G::Rate("ai", 30, 60), G::Seated, G::Rate("ai-send", 20, 600)], h(ai::ai_send_reorder));

    // The root console (root.rs). RootOnly lets in the root account alone, signed in on master (password and emailed
    // code), in its registered company (anyone else hears Not found and gets suspicious points); every route but the
    // lock itself also needs the password confirmed on this session lately (RootUnlocked; signing in counts).
    let gate = || vec![G::RootOnly, G::Rate("root", 120, 60)];
    r.api(get.clone(), "/api/root/unlock", gate(), h(root::root_lock_state));
    r.api(post.clone(), "/api/root/unlock", [gate(), vec![G::Rate("root-unlock", 5, 900)]].concat(), h(root::unlock_root));
    r.api(delete.clone(), "/api/root/unlock", gate(), h(root::lock_root));
    r.api(get.clone(), "/api/root/overview", root_open(), h(root::root_overview));
    r.api(get.clone(), "/api/root/accounts", root_open(), h(root::root_accounts));
    r.api(put.clone(), "/api/root/accounts/:id/subscription", root_open(), h(root::give_subscription));
    r.api(delete.clone(), "/api/root/accounts/:id/subscription", root_open(), h(root::end_subscription));
    r.api(post.clone(), "/api/root/accounts/:id/suspend", root_open(), h(root::suspend_account));
    r.api(post.clone(), "/api/root/people/:id/ai", root_open(), h(root::ai_access));
    r.api(post.clone(), "/api/root/people/:id/live-rate", root_open(), h(root::live_rate_access));
    r.api(patch.clone(), "/api/root/accounts/:id/storage", root_open(), h(root::set_storage_limit));
    // Subscription plans (root.rs), not the companies' own Planner.
    r.api(get.clone(), "/api/root/plans", root_open(), h(root::list_plans));
    r.api(post.clone(), "/api/root/plans", root_open(), h(root::save_plan));
    r.api(patch.clone(), "/api/root/plans/:id", root_open(), h(root::save_plan));
    r.api(delete.clone(), "/api/root/plans/:id", root_open(), h(root::delete_plan));
    r.api(get.clone(), "/api/root/problems", root_open(), h(root::root_problems));
    // {status} sets where a report stands, {text} answers it.
    r.api(patch.clone(), "/api/root/problems/:id", root_open(), by_part(Some(h(root::set_problem_status)), vec![part("text", false, h(root::answer_problem))]));
    r.api(get.clone(), "/api/root/usage", root_open(), h(root::root_usage));
    r.api(get.clone(), "/api/root/logs", root_open(), h(root::root_logs));
    r.api(get.clone(), "/api/root/logs/:day", root_open(), h(root::root_log_file));
    r.api(get.clone(), "/api/root/activity", root_open(), h(root::root_activity_all));
    // Every company's own data, read only, and the AnnexMart badge.
    r.api(get.clone(), "/api/root/companies/:tid/data", root_open(), h(root::root_company_data));
    r.api(get.clone(), "/api/root/companies/:tid/data/:kind", root_open(), h(root::root_company_records));
    r.api(put.clone(), "/api/root/companies/:tid/verified", root_open(), h(root::set_verified));

    // Business profiles (posts.rs): photo posts, reels and stories with captions and hashtags. A post is read by its
    // company and the businesses of its network, which the handlers check themselves (can_see), as AES does; only the
    // company's own are changed. Every AnnexMart route answers Not found while AnnexMart is off (MartOn).
    let mart = |mut more: Vec<G>| {
        more.insert(0, G::MartOn);
        more
    };
    r.api(get.clone(), "/api/posts/stories", mart(vec![]), h(posts::story_rings));
    r.api(get.clone(), "/api/posts/profile/:tid", mart(vec![]), h(posts::post_profile));
    r.api(get.clone(), "/api/posts/tags/:tag", mart(vec![]), h(posts::tag_posts));
    r.api(get.clone(), "/api/posts/reels", mart(vec![]), h(posts::reel_feed));
    r.api(post.clone(), "/api/posts", mart(vec![G::Rate("post-new", 60, 3600)]), h(posts::create_post));
    // Uploads in parts (posts.rs): a 2 GB video is 256 parts, so the parts have a limit of their own, and each part
    // streams to its file as it arrives.
    r.api(post.clone(), "/api/posts/uploads", mart(vec![G::Rate("upload-new", 120, 3600)]), h(posts::start_upload));
    r.api_stream(put.clone(), "/api/posts/uploads/:id", mart(vec![G::Rate("upload-part", 1000, 60)]), h(posts::put_chunk));
    r.api(delete.clone(), "/api/posts/uploads/:id", mart(vec![]), h(posts::cancel_upload));
    // Following (follows.rs) and the profile's own settings.
    r.api(put.clone(), "/api/posts/profile", mart(vec![]), h(follows::save_profile_settings));
    r.api(get.clone(), "/api/posts/profile/:tid/follows", mart(vec![]), h(follows::follow_list));
    r.api(get.clone(), "/api/posts/discover", mart(vec![G::Rate("discover", 120, 60)]), h(follows::discover));
    r.api(post.clone(), "/api/posts/follow/:tid", mart(vec![G::Rate("follow", 200, 3600)]), h(follows::follow));
    r.api(delete.clone(), "/api/posts/follow/:tid", mart(vec![]), h(follows::unfollow));
    r.api(delete.clone(), "/api/posts/followers/:tid", mart(vec![]), h(follows::remove_follower));
    // AnnexMart (follows.rs): blocks, products and contact on a profile, trending hashtags.
    r.api(get.clone(), "/api/posts/blocked", mart(vec![]), h(follows::blocked_list));
    r.api(post.clone(), "/api/posts/block/:tid", mart(vec![]), h(follows::block_business));
    r.api(delete.clone(), "/api/posts/block/:tid", mart(vec![]), h(follows::unblock_business));
    r.api(get.clone(), "/api/posts/profile/:tid/products", mart(vec![]), h(follows::profile_products));
    r.api(get.clone(), "/api/posts/profile/:tid/contact", mart(vec![G::Rate("aes-find", 60, 3600)]), h(follows::profile_contact));
    r.api(get.clone(), "/api/posts/trending", mart(vec![]), h(follows::trending_tags));
    r.api(patch.clone(), "/api/posts/:id", mart(vec![]), h(posts::edit_post));
    r.api(delete.clone(), "/api/posts/:id", mart(vec![]), h(posts::delete_post));
    r.api(get.clone(), "/api/posts/:id/media/:n", mart(vec![]), h(posts::post_media));
    r.api(post.clone(), "/api/posts/:id/seen", mart(vec![G::Rate("post-seen", 600, 60)]), h(posts::see_post));
    r.api(post.clone(), "/api/posts/:id/watch", mart(vec![G::Rate("post-watch", 600, 60)]), h(posts::watch_reel));
    r.api(get.clone(), "/api/posts/:id/views", mart(vec![]), h(posts::post_views));
    r.api(post.clone(), "/api/posts/:id/like", mart(vec![G::Rate("post-like", 300, 60)]), h(follows::like_post));
    r.api(delete.clone(), "/api/posts/:id/like", mart(vec![]), h(follows::like_post));

    // Messages between businesses (chat.rs). A conversation is the signed-in company's with the business in the path;
    // the handlers check a message belongs to one of the company's conversations.
    r.api(get.clone(), "/api/chat", mart(vec![]), h(chat::list_chats));
    r.api(get.clone(), "/api/chat/unread", mart(vec![]), h(chat::unread_chats));
    r.api(get.clone(), "/api/chat/with/:tid", mart(vec![]), h(chat::chat_messages));
    r.api(post.clone(), "/api/chat/with/:tid", mart(vec![G::Rate("chat-send", 120, 60)]), h(chat::send_message));
    r.api(post.clone(), "/api/chat/with/:tid/photo", mart(vec![G::Rate("chat-photo", 60, 60)]), h(chat::send_photo));
    r.api(post.clone(), "/api/chat/with/:tid/file", mart(vec![G::Rate("chat-photo", 60, 60)]), h(chat::send_chat_file));
    r.api(post.clone(), "/api/chat/with/:tid/read", mart(vec![G::Rate("chat-read", 300, 60)]), h(chat::read_chat));
    r.api(post.clone(), "/api/chat/messages/:id/react", mart(vec![G::Rate("chat-react", 120, 60)]), h(chat::react_message));
    r.api(delete.clone(), "/api/chat/messages/:id", mart(vec![]), h(chat::unsend_message));
    r.api(get.clone(), "/api/chat/messages/:id/media", mart(vec![]), h(chat::chat_media));
    r.r
}
