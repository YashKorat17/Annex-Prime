//! The API's routes and the guards each passes (guard.rs), in the order they run. The older modules (settings,
//! records_ext, workforce, desktop, labels…) put up their own routes in main.rs; these are the rest of the API, and
//! all of them pass the outer guards (guard::global).

use axum::http::Method;

use super::guard::{G, OWN_RECORD, OWN_SETTLE};
use crate::commodities::{market, meltestimates, touch};
use super::web::{by_part, h, part, Routes};
use super::{aes_pages, ai, apis, auth, backup, block, brochures, contact_list, contact_tags, contacts, deepdive, dies, layers, root, site, files, ledger, live, mail, orderfiles, pins, plain, process, record_more, record_ops, records, reqlog, roles, search, statics, A};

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
    r.add(get.clone(), "/api/auth/first", vec![G::LocalRate("public", 600, 60)], h(auth::first));
    r.add(post.clone(), "/api/auth/reset", vec![auth_limit(), G::Risk("reset")], h(auth::reset_password));
    r.add(get.clone(), "/api/auth/mpin", vec![auth_limit()], h(pins::pin_status));
    r.add(post.clone(), "/api/auth/mpin", vec![auth_limit(), G::Risk("M-Pin sign-in")], h(pins::pin_login));
    r.add(delete.clone(), "/api/auth/mpin", vec![auth_limit()], h(pins::forget_pin));

    // The signed-in app.
    r.api(post.clone(), "/api/auth/logout", vec![], h(auth::logout));
    r.api(post.clone(), "/api/auth/keep", vec![], h(auth::keep));
    r.api(get.clone(), "/api/live", vec![], h(live::live_events));

    // The company's own roles and a member's new password (roles.rs): for the owner and administrators.
    r.api(get.clone(), "/api/roles", vec![], h(roles::list_roles));
    r.api(post.clone(), "/api/roles", vec![], h(roles::save_role));
    r.api(patch.clone(), "/api/roles/:id", vec![], h(roles::save_role));
    r.api(delete.clone(), "/api/roles/:id", vec![], h(roles::delete_role));
    r.api(post.clone(), "/api/team/:id/password", vec![G::Rate("member-password", 20, 3600)], h(roles::reset_member_password));

    // Label APIs (apis.rs): what AnnexOne Desktop's layouts can print besides the built-in types.
    let portal = || vec![G::Permit("printing")];
    r.api(get.clone(), "/api/apis", portal(), h(apis::list_apis));
    r.api(get.clone(), "/api/apis/records", portal(), h(apis::api_records));
    r.api(post.clone(), "/api/apis", portal(), h(apis::save_api));
    r.api(post.clone(), "/api/apis/test", portal().into_iter().chain([G::Seated]).collect(), h(apis::test_api));
    r.api(patch.clone(), "/api/apis/:id", portal(), h(apis::save_api));
    r.api(delete.clone(), "/api/apis/:id", portal(), h(apis::delete_api));

    // Records: every kind of record (/records/:kind). The role must be allowed the kind (Permit), and a record by ID
    // must be the company's (Own), before any handler runs. The older modules put up works, employees, orders, racks,
    // expenses and metal stock entries by their own paths; a path or method they lack comes here. Of those lists only
    // PATCH (a bulk edit) is missing there, and none of those kinds takes one.
    let one = || vec![G::Permit(""), G::Own(OWN_RECORD)];
    r.api(get.clone(), "/api/records/:kind", vec![G::Permit("")], h(records::list_records));
    // Whole rows by ID, for a form that searches the server instead of holding the whole list (RecordForm's product pool).
    r.api(get.clone(), "/api/records/:kind/by-ids", vec![G::Permit("")], h(records::records_by_ids));
    r.api(post.clone(), "/api/records/:kind", vec![G::Permit("")], h(record_ops::create_record));
    r.api(patch.clone(), "/api/records/:kind", vec![G::Permit("")], h(record_ops::bulk_update));
    r.api(patch.clone(), "/api/records/:kind/:id", one(), h(record_ops::update_record));
    r.api(delete.clone(), "/api/records/:kind/:id", one(), h(record_ops::archive_record));
    r.api(post.clone(), "/api/records/:kind/:id/issue", one(), h(record_ops::issue_invoice));
    r.api(post.clone(), "/api/records/:kind/:id/rack", one(), h(record_ops::store_on_rack));
    r.api(post.clone(), "/api/records/:kind/:id/convert", one(), h(record_ops::convert_to_invoice));
    r.api(post.clone(), "/api/records/:kind/:id/stock", one(), h(record_ops::adjust_stock));
    r.api(post.clone(), "/api/records/:kind/:id/finish", one(), h(record_ops::finish_stock));
    r.api(post.clone(), "/api/records/:kind/:id/pay", one(), h(record_ops::pay_retail));
    r.api(delete.clone(), "/api/records/:kind/:id/pay/:pid", one(), h(record_ops::unpay_retail));
    r.api(post.clone(), "/api/records/:kind/:id/comments", one(), h(ledger::add_comment));
    // An order's photos and documents (orderfiles.rs): read by whoever reads orders, changed by whoever changes them.
    r.api(post.clone(), "/api/records/:kind/:id/files", vec![G::Permit(""), G::Own(OWN_RECORD), G::Rate("order-file", 600, 3600)], h(orderfiles::add_order_file));
    r.api(get.clone(), "/api/records/:kind/:id/files/:fid", one(), h(orderfiles::get_order_file));
    r.api(delete.clone(), "/api/records/:kind/:id/files/:fid", one(), h(orderfiles::remove_order_file));
    r.api(get.clone(), "/api/records/:kind/:id/history", one(), h(record_more::record_history));
    r.api(put.clone(), "/api/records/:kind/:id/marginers", one(), h(record_more::save_marginers));
    r.api(post.clone(), "/api/records/:kind/:id/processes", one(), h(process::add_process));
    r.api(put.clone(), "/api/records/:kind/:id/processes", one(), h(process::save_job));
    r.api(patch.clone(), "/api/records/:kind/:id/processes/:pid", one(), h(process::update_process));
    r.api(delete.clone(), "/api/records/:kind/:id/processes/:pid", one(), h(process::delete_process));
    r.api(post.clone(), "/api/records/:kind/:id/settle", one(), h(record_more::settle_party));
    let mut email = one();
    email.push(G::Rate("record-email", 60, 3600));
    r.api(post.clone(), "/api/records/:kind/:id/email", email, h(record_more::email_record));
    r.api(get.clone(), "/api/settlements", vec![], h(record_more::list_settlements));
    r.api(get.clone(), "/api/settlements/:id", vec![G::Own(OWN_SETTLE)], h(record_more::get_settlement));
    r.api(delete.clone(), "/api/settlements/:id", vec![G::Own(OWN_SETTLE)], h(record_more::undo_settlement));

    // Contacts: everyone the company has a number for, 15 at a time (contact_list.rs), and the people it added who are none of
    // its records (contacts.rs). The customers' right opens them.
    r.api(get.clone(), "/api/contacts/list", vec![G::Permit("customers")], h(contact_list::list_people));
    r.api(post.clone(), "/api/contacts", vec![G::Permit("customers")], h(contacts::save_contact));
    // The people of a phone's .vcf file, joined to those the company has.
    r.api(post.clone(), "/api/contacts/import", vec![G::Permit("customers"), G::Rate("contacts-import", 20, 600)], h(contacts::import_contacts));
    // Each number written one way, and nobody in the list twice.
    r.api(post.clone(), "/api/contacts/tidy", vec![G::Permit("customers"), G::Rate("contacts-import", 20, 600)], h(contacts::tidy_contacts));
    r.api(patch.clone(), "/api/contacts/:id", vec![G::Permit("customers")], h(contacts::save_contact));
    r.api(delete.clone(), "/api/contacts/:id", vec![G::Permit("customers")], h(contacts::delete_contact));
    // The tags on the people the Contacts page lists (contact_tags.rs).
    r.api(get.clone(), "/api/contacts/tags", vec![G::Permit("customers")], h(contact_tags::list_tags));
    r.api(post.clone(), "/api/contacts/tags", vec![G::Permit("customers")], h(contact_tags::save_tag));
    r.api(patch.clone(), "/api/contacts/tags/:id", vec![G::Permit("customers")], h(contact_tags::save_tag));
    r.api(delete.clone(), "/api/contacts/tags/:id", vec![G::Permit("customers")], h(contact_tags::delete_tag));
    r.api(put.clone(), "/api/contacts/tagged", vec![G::Permit("customers")], h(contact_tags::save_tagged));

    // Dies (dies.rs): a right of its own opens them. A die is read by its code, as its sticker has it, and changed by its ID.
    r.api(get.clone(), "/api/dies", vec![G::Permit("dies")], h(dies::list_dies));
    r.api(post.clone(), "/api/dies", vec![G::Permit("dies")], h(dies::save_die));
    r.api(get.clone(), "/api/dies/:id", vec![G::Permit("dies")], h(dies::open_die));
    r.api(patch.clone(), "/api/dies/:id", vec![G::Permit("dies")], h(dies::save_die));
    r.api(delete.clone(), "/api/dies/:id", vec![G::Permit("dies")], h(dies::delete_die));

    // Purity estimates (commodities/meltestimates.rs), beside the melting batches, whose routes are in main.rs.
    r.api(get.clone(), "/api/melting/estimates", vec![G::Permit("commodities")], h(meltestimates::list_estimates));
    r.api(post.clone(), "/api/melting/estimates", vec![G::Permit("commodities")], h(meltestimates::save_estimate));
    r.api(get.clone(), "/api/melting/estimates/:id", vec![G::Permit("commodities")], h(meltestimates::open_estimate));
    r.api(patch.clone(), "/api/melting/estimates/:id", vec![G::Permit("commodities")], h(meltestimates::save_estimate));
    r.api(delete.clone(), "/api/melting/estimates/:id", vec![G::Permit("commodities")], h(meltestimates::delete_estimate));
    // Purity (commodities/touch.rs): samples of invoices' lines, and pieces on no invoice, out at purity places, and what these
    // answered. It is part of the invoices, so their right opens it.
    r.api(get.clone(), "/api/touch", vec![G::Permit("invoices")], h(touch::list_tests));
    r.api(post.clone(), "/api/touch/results", vec![G::Permit("invoices")], h(touch::save_answers));
    r.api(post.clone(), "/api/touch/check", vec![G::Permit("invoices")], h(touch::check_answers));
    r.api(post.clone(), "/api/touch/pieces", vec![G::Permit("invoices")], h(touch::add_piece));
    r.api(patch.clone(), "/api/touch/pieces/:id", vec![G::Permit("invoices")], h(touch::edit_piece));
    r.api(delete.clone(), "/api/touch/pieces/:id", vec![G::Permit("invoices")], h(touch::drop_piece));
    r.api(get.clone(), "/api/touch/places", vec![G::Permit("invoices")], h(touch::list_places));
    r.api(post.clone(), "/api/touch/places", vec![G::Permit("invoices")], h(touch::save_place));
    r.api(patch.clone(), "/api/touch/places/:id", vec![G::Permit("invoices")], h(touch::save_place));
    r.api(delete.clone(), "/api/touch/places/:id", vec![G::Permit("invoices")], h(touch::delete_place));

    // Links (brochures.rs): pages of products anyone with the address opens, made on the Links page or of a brochure of the
    // PDF Maker. The visitors' own routes have a limit and places of their own (guard.rs visit).
    r.api(get.clone(), "/api/brochures", vec![G::Permit("products")], h(brochures::list_brochures));
    r.api(post.clone(), "/api/brochures", vec![G::Permit("products")], h(brochures::save_brochure));
    r.api(get.clone(), "/api/brochures/:id", vec![G::Permit("products")], h(brochures::one_brochure));
    r.api(patch.clone(), "/api/brochures/:id", vec![G::Permit("products")], h(brochures::save_brochure));
    r.api(delete.clone(), "/api/brochures/:id", vec![G::Permit("products")], h(brochures::delete_brochure));
    r.api(post.clone(), "/api/brochures/:id/state", vec![G::Permit("products")], h(brochures::brochure_state));
    r.add(get.clone(), "/api/public/brochures/:token", vec![G::Visit("links", brochures::VISITS, 60)], h(brochures::open_brochure));
    // Up to a thousand items with their photos, which load as the page is scrolled.
    r.add(get.clone(), "/api/public/brochures/:token/media/:id", vec![G::Visit("link-photos", 2400, 60)], h(brochures::brochure_photo));
    r.add(get.clone(), "/catalog/:token", vec![], h(brochures::link_page));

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

    // Images: product photos, signatures and logos. An image's own query names the company, so photos,
    // of which a page loads many, cost one read each.
    r.api(post.clone(), "/api/images", vec![G::Rate("image-upload", 3000, 3600)], h(files::upload_image));
    r.api(get.clone(), "/api/images/:id", vec![], h(files::get_image));

    // MCX Silver and Gold live quotes of the default contract and the stored expiry dates, read only: the dates are the
    // same for every company and only root changes them (/api/root/mcx). Prices are rupees a kilogram for both metals;
    // history is what the hourly store keeps.
    r.api(get.clone(), "/api/mcx/prices", vec![], h(market::mcx_prices));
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

    // Backups of the whole database, for the root account alone. Installers the public site offers are put up and
    // taken down only through the root console (/api/root/downloads), behind master's emailed code and password.
    // They hold everybody's data, so they too open only with root's password confirmed lately, as the console does.
    r.api(get.clone(), "/api/backups", root_open(), h(backup::list_backups));
    r.api(post.clone(), "/api/backups", root_open(), h(backup::create_backup));
    // A downloaded one comes back in parts, many a minute, so they have a limit of their own.
    r.api(post.clone(), "/api/backups/uploads", root_open(), h(backup::send_backup));
    r.api(put.clone(), "/api/backups/uploads/:id", vec![G::RootOnly, G::Rate("backup-part", 2000, 60), G::RootUnlocked], h(backup::put_backup_part));
    r.api(get.clone(), "/api/backups/:id", root_open(), h(backup::download_backup));
    r.api(post.clone(), "/api/backups/:id/restore", root_open(), h(backup::restore_backup));
    r.add(get.clone(), "/api/backups/restoring/:key", vec![G::LocalRate("restoring", 240, 60)], h(backup::restoring));
    r.api(delete.clone(), "/api/backups/:id", root_open(), h(backup::delete_backup));

    // The root console's blocked devices: {forGood: true} keeps a block until it is lifted; DELETE lifts it.
    r.api(get.clone(), "/api/root/blocks", root_open(), h(block::list_blocks));
    r.api(patch.clone(), "/api/root/blocks/:id", root_open(), h(block::keep_block));
    r.api(delete.clone(), "/api/root/blocks/:id", root_open(), h(block::lift_block));

    // AnnexOne AI's reorders become purchase orders, one per supplier (ai.rs); the insights are the analytics modules'.
    r.api(post.clone(), "/api/ai/reorder", vec![G::Rate("ai", 30, 60), G::Seated, G::Rate("ai-send", 20, 600)], h(ai::ai_send_reorder));
    // The Statistics page (plain.rs): what was earned and who bought, then what to expect and refill.
    r.api(get.clone(), "/api/ai/plain", vec![G::Rate("ai-plain", 60, 60), G::Seated], h(plain::get_plain));
    r.api(get.clone(), "/api/ai/plain/ahead", vec![G::Rate("ai", 30, 60), G::Seated], h(plain::get_ahead));
    // For the root account alone, the mathematics behind it. Deep Dive (deepdive.rs): repeat orders, MCX price and demand,
    // festivals, trending categories and the market news, as stored by the background rounds; the product list marks the
    // trending categories.
    r.api(get.clone(), "/api/ai/deepdive", vec![G::Rate("ai", 30, 60), G::Seated], h(deepdive::get_deep_dive));
    // Layers (layers/mod.rs): gathered data, relations and predictions, each method with a sheet of its own.
    r.api(get.clone(), "/api/ai/layers", vec![G::Rate("ai-layers", 90, 60), G::Seated], h(layers::get_layers));
    r.api(get.clone(), "/api/ai/layers/:id", vec![G::Rate("ai-layers", 90, 60), G::Seated], h(layers::get_layer));
    r.api(get.clone(), "/api/page/products/trending", vec![G::Permit("products")], h(deepdive::get_trending));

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
    // Every company's own data, read only.
    r.api(get.clone(), "/api/root/companies/:tid/data", root_open(), h(root::root_company_data));
    r.api(get.clone(), "/api/root/companies/:tid/data/:kind", root_open(), h(root::root_company_records));
    // Files any company keeps in Storage: root lists them by name and size, and deletes those that must go.
    r.api(get.clone(), "/api/root/companies/:tid/files", root_open(), h(root::root_files));
    r.api(post.clone(), "/api/root/companies/:tid/files/delete", root_open(), h(root::root_delete_files));
    r.api(post.clone(), "/api/root/companies/:tid/gstin", root_open(), h(root::verify_gstin));
    r.api(delete.clone(), "/api/root/companies/:tid/gstin", root_open(), h(root::release_gstin));
    r.r
}
