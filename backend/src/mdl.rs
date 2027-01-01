//! The app's records (and the types other files declare). Stored field names are short (cus_id,
//! inv_id, s_rate); JSON names stay descriptive for the browser. Nearly every stored field is left out while empty
//! (omitempty), so a document holds only the fields that have a value (see store.rs).

use std::collections::BTreeMap;

use bson::Bson;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub use crate::commodities::models::{metal_bson, metal_name, Metal, MetalSetting, RangeGroup, Stock, StockGroup, WeightRange};
use crate::m::{bson_to_json, json_mode, json_to_bson, Time, Zero};
use crate::model;

/// Any is a field of any shape: stored as it is, sent as bson_to_json writes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Any(pub Bson);

impl Default for Any {
    fn default() -> Self {
        Any(Bson::Null)
    }
}

impl Zero for Any {
    fn is_zero(&self) -> bool {
        match &self.0 {
            Bson::Null => true,
            Bson::Document(d) => d.is_empty(),
            Bson::Array(a) => a.is_empty(),
            Bson::String(s) => s.is_empty(),
            _ => false,
        }
    }
}

impl Serialize for Any {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if json_mode() {
            bson_to_json(&self.0).serialize(s)
        } else {
            self.0.serialize(s)
        }
    }
}

impl<'de> Deserialize<'de> for Any {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        if json_mode() {
            let v = serde_json::Value::deserialize(d)?;
            Ok(Any(json_to_bson(&v)))
        } else {
            Ok(Any(Bson::deserialize(d)?))
        }
    }
}

pub type Mg = BTreeMap<String, i64>;

model! {
    /// Company holds the business details given at registration and the metal stock balances, which move only with
    /// metal stock entries (manual ones and fine payments).
    pub struct Company {
        id: String => "_id" o, "id";
        name: String => "name" o, "name";
        slug: String => "slug" o, "slug";
        username: String => "uname" o, "username" o;
        currency: String => "cur" o, "currency";
        business_type: String => "b_type" o, "businessType";
        /// what the business deals in, chosen on registering: "gold", "silver" or "general"
        works_in: String => "works_in" o, "worksIn" o;
        /// what kind of business it is (industry.rs); blank before v1.23: read from works_in
        industry: String => "ind" o, "industry" o;
        email: String => "email" o, "email";
        phone: String => "phone" o, "phone";
        address: String => "addr" o, "address";
        city: String => "city" o, "city";
        state: String => "state" o, "state";
        pincode: String => "pin" o, "pincode";
        gstin: String => "gstin" o, "gstin";
        /// AnnexOne checked that this GSTIN is theirs (root.rs, verify_gstin). Only such a one is held by one company alone;
        /// a GSTIN that changes loses the mark.
        gstin_verified: bool => "gstin_ok" o, "gstinVerified" o;
        pan: String => "pan" o, "pan";
        bank: Option<BankDetails> => "bank" o, "bank" o;
        upi: String => "upi" o, "upi";
        logo: String => "logo_img" o, "logo";
        logo_fit: Option<LogoFit> => "logo_fit" o, "logoFit" o;
        gold_mg: i64 => "fg" o, "goldMg";
        silver_mg: i64 => "fs" o, "silverMg";
        metals_mg: Mg => "fx" o, "metalsMg" o;
        created_at: Time => "c_at" o, "-";
        print: Option<PrintSettings> => "print" o, "print" o;
        print_routes: Option<PrintRoutes> => "p_rt" o, "printRoutes" o;
        settings: Option<Settings> => "set" o, "settings" o;
        work_templates: Vec<WorkTemplate> => "w_tpl" o, "workTemplates";
        process_types: Vec<ProcessType> => "prc_t" o, "processTypes";
        range_groups: Vec<RangeGroup> => "r_grp" o, "rangeGroups";
        range_moved: bool => "r_mv" o, "-";
        range_mins: bool => "r_pm" o, "-";
        product_groups_moved: bool => "r_pg" o, "-";
        range_nested: bool => "r_nest" o, "-";
        delete_at: Option<Time> => "del_at" o, "-";
        owner: String => "own" o, "-";
        firm_password: String => "fpw_h" o, "-";
        private: bool => "priv" o, "private" o;
        only_device: String => "only_dev" o, "-";
        priv_devices: Vec<PrivDevice> => "priv_dev" o, "-";
        dev_mode: String => "dev_mode" o, "-";
        allow_devices: Vec<String> => "allow_dev" o, "-";
        blocked_devices: Vec<String> => "block_dev" o, "-";
        categories: Vec<String> => "cats" o, "-";
        category_colors: BTreeMap<String, String> => "cat_clr" o, "categoryColors" o;
        /// What a gram (or a piece) of a category costs, in paise, for its products with no purchase rate of their own.
        /// It goes out with the categories (GET /api/categories) to who reads products, never with the company.
        category_prices: BTreeMap<String, i64> => "cat_px" o, "-";
        trending_categories: BTreeMap<String, BTreeMap<String, f64>> => "cat_trend" o, "trendingCategories" o;
        categories_set: bool => "cats_set" o, "-";
        categories_at: Option<Time> => "cats_at" o, "-";
    }
}

model! {
    /// WorkTemplate is a name the company gives a type of work, such as "Polish" on net weight × rate.
    pub struct WorkTemplate {
        id: String => "id" o, "id";
        name: String => "name" o, "name";
        kind: String => "type" o, "type";
        days: i64 => "days" o, "days" o;
    }
}

model! {
    /// ProcessType is one step of making a product the company does (Wax, Diamond Sitting…).
    pub struct ProcessType {
        id: String => "id" o, "id";
        name: String => "name" o, "name";
        template_id: String => "tpl" o, "templateId";
        rate_paise: i64 => "rate" o, "ratePaise";
        rate_milli: i64 => "rate_m" o, "rateMilli" o;
        employee_rate_paise: i64 => "e_rate" o, "employeeRatePaise";
        employee_rate_milli: i64 => "e_rate_m" o, "employeeRateMilli" o;
        piece_rate_paise: i64 => "p_rate" o, "pieceRatePaise" o;
        piece_rate_milli: i64 => "p_rate_m" o, "pieceRateMilli" o;
        employee_piece_rate_paise: i64 => "e_p_rate" o, "employeePieceRatePaise" o;
        employee_piece_rate_milli: i64 => "e_p_rate_m" o, "employeePieceRateMilli" o;
    }
}

model! {
    /// Process is one step on a product's making, in order: pending, in process or done.
    pub struct Process {
        id: String => "id" o, "id";
        code: String => "code" o, "code";
        process_name: String => "prc_name" o, "processName" o;
        name: String => "name" o, "name";
        template_id: String => "tpl" o, "templateId" o;
        customer_id: String => "cus_id" o, "customerId" o;
        rate_paise: i64 => "rate" o, "ratePaise" o;
        rate_milli: i64 => "rate_m" o, "rateMilli" o;
        piece_rate: i64 => "p_rate" o, "pieceRatePaise" o;
        piece_rate_milli: i64 => "p_rate_m" o, "pieceRateMilli" o;
        status: String => "status" o, "status";
        employee_id: String => "emp_id" o, "employeeId" o;
        employee_ids: Vec<String> => "emp_ids" o, "employeeIds" o;
        emp_rate: i64 => "e_rate" o, "employeeRatePaise" o;
        emp_rate_milli: i64 => "e_rate_m" o, "employeeRateMilli" o;
        emp_piece_rate: i64 => "e_p_rate" o, "employeePieceRatePaise" o;
        emp_piece_rate_milli: i64 => "e_p_rate_m" o, "employeePieceRateMilli" o;
        work_id: String => "w_id" o, "workId" o;
        created_at: Time => "c_at" o, "createdAt" o;
        completed_at: Option<Time> => "done_at" o, "completedAt" o;
    }
}

model! {
    /// Settings: how the company works (metal, weights, low stock and rack mails, rack clearing, AES, metals, dues…).
    pub struct Settings {
        metal: Metal => "c" o, "metal";
        one_metal: bool => "one_c" o, "oneMetal";
        weight_decimals: i64 => "w_dec" o, "weightDecimals";
        low_stock_mail: bool => "low_ml" o, "lowStockMail";
        mail_to: Vec<String> => "ml_to" o, "mailTo";
        rack_clear: bool => "rc_on" o, "rackClear";
        rack_clear_mg: i64 => "rc_wt" o, "rackClearMg";
        rack_clear_after: i64 => "rc_n" o, "rackClearAfter";
        rack_clear_unit: String => "rc_u" o, "rackClearUnit";
        /// product auto-remove (productclear.rs runs it hourly): its switch, the weight a stock line must be at or
        /// under, and how long it is unused
        product_clear: bool => "pc_on" o, "productClear";
        product_clear_mg: i64 => "pc_wt" o, "productClearMg";
        product_clear_after: i64 => "pc_n" o, "productClearAfter";
        product_clear_unit: String => "pc_u" o, "productClearUnit";
        rack_low_mg: i64 => "rl_wt" o, "rackLowMg";
        rack_refill_range_bps: i64 => "rf_bps" o, "rackRefillRangeBps";
        aes_send_off: bool => "aes_s_off" o, "aesSendOff";
        aes_receive_off: bool => "aes_r_off" o, "aesReceiveOff";
        metals: Vec<MetalSetting> => "metals" o, "metals";
        work_days: i64 => "e_days" o, "workDays";
        work_minutes: i64 => "e_mins" o, "workMinutes";
        due_alert: bool => "due_on" o, "dueAlert";
        due_days: i64 => "due_d" o, "dueDays";
        due_min_paise: i64 => "due_amt" o, "dueMinPaise";
        due_min_fine_mg: i64 => "due_fine" o, "dueMinFineMg";
        due_mail: bool => "due_ml" o, "dueMail";
        retail_no_tax: bool => "rt_ntx" o, "retailNoTax";
        aes_accept: String => "aes_acc" o, "aesAccept";
        gst: Option<GstSetup> => "gst" o, "gst" o;
    }
}

model! {
    /// GSTSetup is how the business charges GST.
    pub struct GstSetup {
        scheme: String => "scheme" o, "scheme";
        tax_bps: i64 => "tax" o, "taxBps";
        hsn: String => "hsn" o, "hsn";
        price_slab: Option<PriceSlab> => "slab" o, "priceSlab" o;
        itc: bool => "itc" o, "itc" o;
    }
}

model! {
    /// PriceSlab: a piece worth up to limit_paise (before tax) is taxed low_bps, above it high_bps.
    pub struct PriceSlab {
        limit_paise: i64 => "lim", "limitPaise";
        low_bps: i64 => "low", "lowBps";
        high_bps: i64 => "high", "highBps";
    }
}

model! {
    /// PrintSettings: page, copies, what shows, logo, signature and how printouts look.
    pub struct PrintSettings {
        page_size: String => "size" o, "pageSize";
        orientation: String => "orient" o, "orientation";
        per_page: i64 => "per_pg" o, "perPage";
        copies: Vec<String> => "copies" o, "copies";
        /// stored even when empty: nothing ticked is a choice, unlike no choice yet
        show: Vec<String> => "show", "show";
        sign_image: String => "sign_img" o, "signImage";
        sign_label: String => "sign_l" o, "signLabel";
        logo_image: String => "logo" o, "logoImage" o;
        accent: String => "accent" o, "accent";
        text_size: String => "txt" o, "textSize";
        margin: String => "mrg" o, "margin";
        terms: String => "terms" o, "terms";
        footer: String => "foot" o, "footer";
        statement: Option<StatementPrint> => "stmt" o, "statement" o;
        pages: BTreeMap<String, Option<PagePrint>> => "pages" o, "pages" o;
        codes: Option<CodeLook> => "codes" o, "codes" o;
        fine: Option<PrintFine> => "fine" o, "fine" o;
        pdf: Option<PdfPrint> => "pdf" o, "pdf" o;
    }
}

model! {
    /// PdfPrint is how PDFs look when they have settings of their own (own): the printouts' settings over again, for a file
    /// that is downloaded or sent instead of printed.
    pub struct PdfPrint {
        own: bool => "own" o, "own" o;
        page_size: String => "size" o, "pageSize" o;
        orientation: String => "orient" o, "orientation" o;
        per_page: i64 => "per_pg" o, "perPage" o;
        copies: Vec<String> => "copies" o, "copies" o;
        show: Vec<String> => "show" o, "show" o;
        sign_image: String => "sign_img" o, "signImage" o;
        sign_label: String => "sign_l" o, "signLabel" o;
        accent: String => "accent" o, "accent" o;
        text_size: String => "txt" o, "textSize" o;
        margin: String => "mrg" o, "margin" o;
        terms: String => "terms" o, "terms" o;
        footer: String => "foot" o, "footer" o;
        fine: Option<PrintFine> => "fine" o, "fine" o;
        statement: Option<StatementPrint> => "stmt" o, "statement" o;
        pages: BTreeMap<String, Option<PagePrint>> => "pages" o, "pages" o;
        codes: Option<CodeLook> => "codes" o, "codes" o;
    }
}

model! {
    /// PrintFine are a printout's small settings (settings.rs FINE and FINE_PICKS say what each takes); none follows the rest.
    pub struct PrintFine {
        width_mm: Option<f64> => "w" o, "widthMm" o;
        height_mm: Option<f64> => "h" o, "heightMm" o;
        top_mm: Option<f64> => "t" o, "topMm" o;
        right_mm: Option<f64> => "r" o, "rightMm" o;
        bottom_mm: Option<f64> => "b" o, "bottomMm" o;
        left_mm: Option<f64> => "l" o, "leftMm" o;
        text_pct: Option<f64> => "txt" o, "textPct" o;
        row_pct: Option<f64> => "row" o, "rowPct" o;
        letterhead_mm: Option<f64> => "lh" o, "letterheadMm" o;
        sign_mm: Option<f64> => "sign" o, "signMm" o;
        qr_mm: Option<f64> => "qr" o, "qrMm" o;
        lines: String => "ln" o, "lines" o;
        stamp: String => "st" o, "stamp" o;
        page_no: String => "pn" o, "pageNo" o;
        colour: String => "clr" o, "colour" o;
    }
}

model! {
    /// CodeLook is how the company's barcodes and QR codes print (settings.rs CODE_LOOK says what each takes; "" is the
    /// app's own choice).
    pub struct CodeLook {
        bar_format: String => "bar" o, "barFormat" o;
        bar_text: String => "bar_t" o, "barText" o;
        bar_height: String => "bar_h" o, "barHeight" o;
        bar_width: String => "bar_w" o, "barWidth" o;
        qr_level: String => "qr_l" o, "qrLevel" o;
        qr_style: String => "qr_s" o, "qrStyle" o;
        qr_text: String => "qr_t" o, "qrText" o;
        quiet: String => "quiet" o, "quiet" o;
        dark: String => "dark" o, "dark" o;
        light: String => "light" o, "light" o;
    }
}

model! {
    /// StatementPrint is how statements lie on the page.
    pub struct StatementPrint {
        page_size: String => "size" o, "pageSize";
        orientation: String => "orient" o, "orientation";
        margin: String => "mrg" o, "margin";
        per_page: i64 => "per_pg" o, "perPage";
        text_size: String => "txt" o, "textSize" o;
    }
}

model! {
    /// PrintRoutes says where Instant Print sends each kind of document.
    pub struct PrintRoutes {
        invoice: PrintRoute => "inv" o, "invoice";
        payment: PrintRoute => "pay" o, "payment";
        statement: PrintRoute => "stm" o, "statement";
        label: PrintRoute => "lbl" o, "label";
    }
}

model! {
    /// PrintRoute is one kind of document's computer and its printer.
    pub struct PrintRoute {
        device_id: String => "dev" o, "deviceId";
        printer: String => "printer" o, "printer";
    }
}

model! {
    /// LogoFit frames the logo on printouts.
    pub struct LogoFit {
        size: f64 => "size" o, "size" o;
        shape: String => "shape" o, "shape" o;
        zoom: f64 => "zoom" o, "zoom" o;
        x: f64 => "x", "x";
        y: f64 => "y", "y";
    }
}

model! {
    /// BankDetails is the account a business is paid into, as printed on its bills.
    pub struct BankDetails {
        name: String => "name" o, "name";
        holder: String => "holder" o, "holder";
        account: String => "account" o, "account";
        ifsc: String => "ifsc" o, "ifsc";
        branch: String => "branch" o, "branch";
    }
}

model! {
    /// User is a person who signs in.
    pub struct User {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        name: String => "name" o, "name";
        email: String => "email" o, "email";
        username: String => "uname" o, "username";
        signature: String => "sign" o, "signature" o;
        password_hash: String => "pwd_h" o, "-";
        /// One of the built-in roles, or a custom one written out: name{area:r,area:w} (general/roles.rs), with role_id the
        /// role it came from.
        role: String => "role" o, "role";
        role_id: String => "role_id" o, "roleId" o;
        active: bool => "active" o, "active";
        created_at: Time => "c_at" o, "-";
        main_device: String => "main_dev" o, "-";
        root: bool => "root" o, "root" o;
        ai_full: bool => "ai_full" o, "aiFull" o;
        live_rate: bool => "live_rate" o, "liveRate" o;
        storage_mb: i64 => "st_mb" o, "storageMb" o;
        /// How many MB of files a team member may keep in Storage, set on the Team page; 0: no limit of their own.
        upload_mb: i64 => "up_mb" o, "uploadMb" o;
        firms: Vec<String> => "firms" o, "-";
        last_firm: String => "last_tid" o, "-";
        delete_at: Option<Time> => "del_at" o, "-";
        suspended: Option<Suspension> => "susp" o, "-";
        /// When the person was last signed out everywhere (a new password does that too), and the one session kept then:
        /// every other session from before is over, also one the list in Redis no longer names.
        out_at: Option<Time> => "out_at" o, "-";
        out_keep: String => "out_keep" o, "-";
    }
}

model! {
    /// Session is one sign-in, kept in Redis as JSON (both names are its JSON names).
    pub struct Session {
        user_id: String => "userId", "userId";
        tenant_id: String => "tenantId", "tenantId";
        csrf: String => "csrf", "csrf";
        device: String => "device" o, "device" o;
        agent: String => "agent" o, "agent" o;
        ip: String => "ip" o, "ip" o;
        at: Time => "at", "at";
        seen: Time => "seen", "seen";
        /// used is when the person last worked in the app (auth.rs keep): 15 minutes without it ends the session.
        /// seen moves with every request, the ones an open tab sends by itself too.
        used: Option<Time> => "used" o, "used" o;
        home: bool => "home" o, "home" o;
        master: bool => "master" o, "master" o;
    }
}

model! {
    /// Bag is a number of bags of one bag (packing) weight on a line.
    pub struct Bag {
        count: i64 => "cnt" o, "count";
        bag_weight_mg: i64 => "bag_wt" o, "bagWeightMg";
    }
}

model! {
    /// TouchTest is a sample of an invoice's line given to a purity place, and what the place answered (commodities/touch.rs).
    /// done is the day the answer came: a test without it waits, and one with it and no touch was closed without an answer.
    pub struct TouchTest {
        id: String => "id" o, "id";
        place_id: String => "plc" o, "placeId";
        /// what the sample itself is called, where that is not its product's name: the words on the place's slip
        name: String => "name" o, "name" o;
        /// the weight taken off for the sample; 0 when the piece itself was tested and came back whole
        weight_mg: i64 => "wt" o, "weightMg";
        /// before: the sample comes off the bill's weight and off stock; without it the bill keeps its weight and stock
        /// alone gives the sample
        before: bool => "bef" o, "before";
        given: String => "giv" o, "given";
        note: String => "note" o, "note" o;
        images: Vec<String> => "imgs" o, "images" o;
        touch_bps: i64 => "touch" o, "touchBps" o;
        done: String => "done" o, "done" o;
        /// the touch the line had before its tests changed it, −1 when it had none; blank while they have not
        was_bps: i64 => "was" o, "wasBps" o;
        /// what else the line had then: the touch stock kept its goods at, when that was another, and its points for stock
        was_stock_bps: i64 => "was_s" o, "wasStockBps" o;
        was_plus_bps: i64 => "was_p" o, "wasPlusBps" o;
        /// what it finds is for stock alone: the invoice keeps the purity it is billed at, the one the customer gave. It is said
        /// when the sample is given, and may be said otherwise until its purity is entered.
        stock_only: bool => "s_only" o, "stockOnly" o;
    }
}

model! {
    /// Line is a weight-based line of a bill, estimate or order.
    pub struct Line {
        product_id: String => "pro_id" o, "productId";
        description: String => "desc" o, "description";
        hsn: String => "hsn" o, "hsn";
        metal: Metal => "c" o, "metal";
        touch_bps: i64 => "touch" o, "touchBps";
        weight_mg: i64 => "wt" o, "weightMg";
        bags: Vec<Bag> => "bags" o, "bags";
        bag_count: i64 => "bag_c" o, "bagCount";
        bag_weight_mg: i64 => "bag_wt" o, "bagWeightMg";
        net_weight_mg: i64 => "net" o, "netWeightMg";
        wastage_bps: i64 => "wst" o, "wastageBps";
        fine_mg: i64 => "fine" o, "fineMg";
        rate_type: String => "rate_t" o, "rateType";
        pieces: i64 => "pcs" o, "pieces";
        rate_paise: i64 => "rate" o, "ratePaise";
        rate_milli: i64 => "rate_m" o, "rateMilli" o;
        tax_bps: i64 => "tax" o, "taxBps";
        amount_paise: i64 => "amt" o, "amountPaise";
        tax_paise: i64 => "tax_amt" o, "taxPaise";
        rack_id: String => "rac_id" o, "rackId";
        rack_name: String => "-", "rackName";
        stock_touch_bps: i64 => "s_touch" o, "stockTouchBps" o;
        fine_rate_paise: i64 => "f_rate" o, "fineRatePaise" o;
        fine_rate_milli: i64 => "f_rate_m" o, "fineRateMilli" o;
        retail_unit: String => "r_u" o, "retailUnit" o;
        discount_paise: i64 => "disc" o, "discountPaise" o;
        label: String => "lbl" o, "label" o;
        note: String => "note" o, "note" o;
        touch_to_bps: i64 => "t_to" o, "touchToBps" o;
        low_for: Vec<String> => "low" o, "lowFor" o;
        tag: String => "tag" o, "tag" o;
        tags: Vec<String> => "tags" o, "tags" o;
        range_id: String => "rng_id" o, "rangeId" o;
        range_remove_count: i64 => "rng_rm" o, "rangeRemoveCount" o;
        /// invoices of a metal with touch: the samples of the line given for a touch test
        tests: Vec<TouchTest> => "tests" o, "tests" o;
        /// goods that come in with samples: how far above (or below, minus) their touch stock keeps them
        stock_plus_bps: i64 => "s_plus" o, "stockPlusBps" o;
    }
}

impl Line {
    /// samples is the weight taken off the line for its touch tests: before is what the bill leaves out too, otherwise
    /// what stock alone gave.
    pub fn samples(&self, before: bool) -> i64 {
        self.tests.iter().filter(|t| t.before == before).map(|t| t.weight_mg).sum()
    }

    /// waits says a purity place has not answered for the line yet.
    pub fn waits(&self) -> bool {
        self.tests.iter().any(|t| t.done.is_empty())
    }

    /// in_stock is the weight the line moves in stock when net is what it bills. A sample is gone from stock either way:
    /// goods that came in arrive without it, and goods that went out took it with them.
    pub fn in_stock(&self, net: i64, out: bool) -> i64 {
        if out {
            net + self.samples(true) + self.samples(false)
        } else {
            (net - self.samples(false)).max(0)
        }
    }

    /// stock_touch is the touch a line moves stock at.
    pub fn stock_touch(&self) -> i64 {
        if self.stock_touch_bps > 0 {
            self.stock_touch_bps
        } else {
            self.touch_bps
        }
    }
}

model! {
    /// MergedWork is one work that was merged into another (v2.20), as it was then, so the merged work can say what it is made of.
    pub struct MergedWork {
        id: String => "id" o, "id";
        code: String => "code" o, "code";
        date: String => "date" o, "date";
        weight_mg: i64 => "wt" o, "weightMg";
        return_mg: i64 => "ret" o, "returnMg" o;
        net_mg: i64 => "net" o, "netMg" o;
        pieces: i64 => "pcs" o, "pieces" o;
        amount_paise: i64 => "amt" o, "amountPaise";
    }
}

model! {
    /// PayPart is one row of a payment: cash, fine metal, or a fine cut.
    pub struct PayPart {
        mode: String => "mode" o, "mode";
        amount_paise: i64 => "amt" o, "amountPaise";
        method: String => "method" o, "method";
        fine_mg: i64 => "fine" o, "fineMg";
        rate_paise: i64 => "rate" o, "ratePaise";
        rate_milli: i64 => "rate_m" o, "rateMilli" o;
        rate_kg_paise: i64 => "rate_kg" o, "rateKgPaise" o;
        weight_mg: i64 => "wt" o, "weightMg" o;
        touch_bps: i64 => "touch" o, "touchBps" o;
    }
}

model! {
    /// NoteCount is how many notes or coins of one value the cash counter holds.
    pub struct NoteCount {
        value_paise: i64 => "v" o, "valuePaise";
        count: i64 => "n" o, "count";
    }
}

model! {
    /// PartyBalance is the party's closing amount and fine just before and after a document.
    pub struct PartyBalance {
        before_paise: i64 => "b_amt" o, "beforePaise";
        before_fine_mg: i64 => "b_fine" o, "beforeFineMg";
        after_paise: i64 => "a_amt" o, "afterPaise";
        after_fine_mg: i64 => "a_fine" o, "afterFineMg";
        at: Time => "at" o, "at" o;
    }
}

model! {
    pub struct Comment {
        id: String => "id" o, "id";
        text: String => "text" o, "text";
        by: String => "by" o, "by";
        at: Time => "at" o, "at";
    }
}

model! {
    /// OrderFile is a photo or a document kept with an order; the file itself is the Image of the same ID (orderfiles.rs).
    pub struct OrderFile {
        id: String => "id" o, "id";
        name: String => "name" o, "name";
        mime: String => "type" o, "type";
        size: i64 => "size" o, "size";
        by: String => "by" o, "by";
        at: Time => "at" o, "at";
    }
}

model! {
    /// RackItem is product weight at one touch kept on a rack.
    pub struct RackItem {
        product_id: String => "pro_id" o, "productId";
        product_name: String => "-", "productName";
        touch_bps: i64 => "touch", "touchBps";
        weight_mg: i64 => "wt" o, "weightMg";
        pieces: i64 => "pcs" o, "pieces" o;
        added_at: Time => "at" o, "-";
        used_at: Time => "u_at" o, "-";
    }
}

model! {
    /// Record is every kind of record: customers, products, racks, invoices, estimates, payments, orders, expenses,
    /// commodities, employees, works, wages and settlements, each in its own collection.
    pub struct Record {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        kind: String => "-", "kind";
        code: String => "code" o, "code" o;
        name: String => "name" o, "name" o;
        business_name: String => "bus_n" o, "businessName" o;
        email: String => "email" o, "email" o;
        phones: Vec<String> => "phones" o, "phones" o;
        phone_keys: Vec<String> => "phk" o, "-";
        address: String => "addr" o, "address" o;
        city: String => "city" o, "city" o;
        state: String => "state" o, "state" o;
        gstin: String => "gstin" o, "gstin" o;
        username: String => "uname" o, "username" o;
        aes_ok: String => "aes_ok" o, "aesOk" o;
        party_type: String => "p_type" o, "partyType" o;
        aes_no: String => "aes_no" o, "aesNo" o;
        opening_fine_gold_mg: i64 => "op_fg" o, "openingFineGoldMg" o;
        opening_fine_silver_mg: i64 => "op_fs" o, "openingFineSilverMg" o;
        opening_paise: i64 => "op_amt" o, "openingPaise" o;
        credit_limit_paise: i64 => "cr_lim" o, "creditLimitPaise" o;
        debit_limit_paise: i64 => "dr_lim" o, "debitLimitPaise" o;
        credit_fine_mg: Mg => "cr_fine" o, "creditFineMg" o;
        debit_fine_mg: Mg => "dr_fine" o, "debitFineMg" o;
        closing_paise: i64 => "cl_amt" o, "closingPaise" o;
        closing_fine_gold_mg: i64 => "cl_fg" o, "closingFineGoldMg" o;
        closing_fine_silver_mg: i64 => "cl_fs" o, "closingFineSilverMg" o;
        category: String => "cat" o, "category" o;
        group: String => "grp" o, "group" o;
        metal: Metal => "c" o, "metal" o;
        metals: Vec<Metal> => "cs" o, "metals" o;
        purity: String => "purity" o, "purity" o;
        hsn: String => "hsn" o, "hsn" o;
        qr_code: String => "qr" o, "qrCode" o;
        images: Vec<String> => "imgs" o, "images" o;
        sale_rate_paise: i64 => "s_rate" o, "saleRatePaise" o;
        purchase_rate_paise: i64 => "p_rate" o, "purchaseRatePaise" o;
        sale_wastage_bps: i64 => "s_wst" o, "saleWastageBps" o;
        purchase_wastage_bps: i64 => "p_wst" o, "purchaseWastageBps" o;
        profit_sale_rate_paise: i64 => "pf_s_rate" o, "profitSaleRatePaise" o;
        profit_purchase_rate_paise: i64 => "pf_p_rate" o, "profitPurchaseRatePaise" o;
        profit_sale_wastage_bps: i64 => "pf_s_wst" o, "profitSaleWastageBps" o;
        profit_purchase_wastage_bps: i64 => "pf_p_wst" o, "profitPurchaseWastageBps" o;
        min_stock_mg: i64 => "min_wt" o, "minStockMg" o;
        stocks: Vec<Stock> => "stk" o, "stocks" o;
        stock_groups: Vec<StockGroup> => "st_grp" o, "-";
        rack_items: Vec<RackItem> => "r_items" o, "rackItems" o;
        sell: Option<ProductSell> => "sell" o, "sell" o;
        retail: Option<RetailPrice> => "rtl" o, "retail" o;
        rack_qty: String => "r_qty" o, "rackQty" o;
        is_box: bool => "box" o, "box" o;
        /// racks (v1.66): a temporary rack holds overflow stock that refills the others; fills are a normal rack's
        /// refill marks, the most it held of each product line since it was last full, so a sale leaves the rack
        /// short by mark − now (records_ext.rs)
        temp: bool => "tmp" o, "temp" o;
        fills: Vec<RackItem> => "fill" o, "fills" o;
        /// products (v1.67): the product's own auto-remove weight; a stock line of it or less that nothing used for
        /// Settings' time comes off the product (productclear.rs); 0 uses Settings' default weight
        clear_mg: i64 => "clr_wt" o, "clearMg" o;
        /// orders (v1.66): the invoices that took the order's lines, a part at a time or all at once (records_ext.rs
        /// convert_order_to_invoice); declared here so a save of the order keeps them
        invoice_ids: Vec<String> => "invs" o, "invoiceIds" o;
        box_weight_mg: i64 => "box_wt" o, "boxWeightMg" o;
        sold_in: String => "sold" o, "soldIn" o;
        min_touch_bps: i64 => "min_t" o, "minTouchBps" o;
        max_touch_bps: i64 => "max_t" o, "maxTouchBps" o;
        weight_mg: i64 => "wt" o, "weightMg" o;
        book_mg: i64 => "book_wt" o, "bookMg" o;
        return_mg: i64 => "ret_wt" o, "returnMg" o;
        net_mg: i64 => "net" o, "netMg" o;
        template_id: String => "tpl_id" o, "templateId" o;
        template_ids: Vec<String> => "tpl_ids" o, "templateIds" o;
        employee_type: String => "e_type" o, "employeeType" o;
        aff_invoice_bps: i64 => "a_inv" o, "affInvoiceBps" o;
        aff_works: Vec<AffRule> => "a_wks" o, "affWorks" o;
        affiliate_id: String => "aff_id" o, "affiliateId" o;
        affiliate_bps: i64 => "aff_bps" o, "affiliateBps" o;
        affiliate_paise: i64 => "aff_amt" o, "affiliatePaise" o;
        aff_source: String => "aff_src" o, "affiliateSource" o;
        reminder_id: String => "rem_id" o, "reminderId" o;
        melt_id: String => "melt_id" o, "meltId" o;
        piece_rows: Vec<WorkPiece> => "w_pcs" o, "pieceRows" o;
        work_items: Vec<WorkItem> => "w_items" o, "workItems" o;
        remove_stock: bool => "rm_stk" o, "removeStock" o;
        // Works saved since v1.83: stock gave each product's whole given weight, whatever return weight its row has.
        // Without it, a row with a return weight took only given − returned, so that is what goes back when it is undone.
        stock_full: bool => "stk_full" o, "stockFull" o;
        /// works (v2.20): the works merged into this one, itself as it was among them (workforce.rs merge_works)
        merged: Vec<MergedWork> => "mrg" o, "merged" o;
        open: bool => "open" o, "open" o;
        done_date: String => "dn_d" o, "doneDate" o;
        due_sent: String => "due_ntf" o, "-";
        process_id: String => "prc_id" o, "processId" o;
        process_product: String => "prc_pro" o, "processProductId" o;
        process_customer_id: String => "prc_cus" o, "processCustomerId" o;
        process_customer_amount_paise: i64 => "prc_c_amt" o, "processCustomerAmountPaise" o;
        charge_settle: String => "prc_c_stl" o, "processChargeSettled" o;
        mark_done: Option<bool> => "-", "markDone" o;
        process_own: bool => "prc_own" o, "processOwn" o;
        process_gram_rate: i64 => "prc_g_rate" o, "processGramRatePaise" o;
        process_gram_rate_milli: i64 => "prc_g_rate_m" o, "processGramRateMilli" o;
        process_pieces: i64 => "prc_pcs" o, "processPieces" o;
        process_piece_rate: i64 => "prc_p_rate" o, "processPieceRatePaise" o;
        process_piece_rate_milli: i64 => "prc_p_rate_m" o, "processPieceRateMilli" o;
        processes: Vec<Process> => "prc" o, "processes" o;
        range_type: String => "rng_t" o, "rangeType" o;
        weight_ranges: Vec<WeightRange> => "w_rng" o, "weightRanges" o;
        opening_fine: Mg => "op_fx" o, "openingFine" o;
        closing_fine: Mg => "cl_fx" o, "closingFine" o;
        opening_amounts: Mg => "op_ax" o, "openingAmounts" o;
        closing_amounts: Mg => "cl_ax" o, "closingAmounts" o;
        marginers: Vec<Marginer> => "mgn" o, "marginers" o;
        employee_costs: Vec<EmployeeCost> => "e_cst" o, "employeeCosts" o;
        rate_paise: i64 => "rate" o, "ratePaise" o;
        rate_milli: i64 => "rate_m" o, "rateMilli" o;
        amount_paise: i64 => "amt" o, "amountPaise" o;
        paid_paise: i64 => "paid" o, "paidPaise" o;
        tax_bps: i64 => "tax" o, "taxBps" o;
        tax_by_price: bool => "tax_bp" o, "taxByPrice" o;
        no_tax: bool => "no_tax" o, "noTax" o;
        igst: bool => "igst" o, "igst" o;
        discount_paise: i64 => "disc" o, "discountPaise" o;
        customer_id: String => "cus_id" o, "customerId" o;
        customer_name: String => "-", "customerName" o;
        invoice_id: String => "inv_id" o, "invoiceId" o;
        payment_id: String => "pay_id" o, "paymentId" o;
        kind_type: String => "type" o, "type" o;
        direction: String => "dir" o, "direction" o;
        parts: Vec<PayPart> => "parts" o, "parts" o;
        cash: Vec<NoteCount> => "cash" o, "cash" o;
        return_paise: i64 => "ret" o, "returnPaise" o;
        fine_mg: i64 => "fine" o, "fineMg" o;
        cut_fine_mg: i64 => "cut_fine" o, "cutFineMg" o;
        cut_paise: i64 => "cut_amt" o, "cutPaise" o;
        comments: Vec<Comment> => "cmts" o, "comments" o;
        files: Vec<OrderFile> => "files" o, "files" o;
        pays: Vec<RetailPay> => "pays" o, "pays" o;
        converted_id: String => "conv_id" o, "convertedId" o;
        web_order_id: String => "web_ord" o, "webOrderId" o;
        method: String => "method" o, "method" o;
        status: String => "status" o, "status" o;
        date: String => "date" o, "date" o;
        due_date: String => "due" o, "dueDate" o;
        remind: bool => "remind" o, "remind" o;
        notes: String => "notes" o, "notes" o;
        lines: Vec<Line> => "lines" o, "lines" o;
        /// invoices given for touch: how many of their tests wait for an answer and how many there are, for the Pending
        /// Purity Counter's indexes; after_touch holds a Pending invoice until the last answer, which confirms it by itself
        touch_wait: i64 => "t_wait" o, "touchWait" o;
        touch_tests: i64 => "t_n" o, "touchTests" o;
        after_touch: bool => "aft_t" o, "afterTouch" o;
        balance: Option<PartyBalance> => "bal" o, "balance" o;
        aes_to: String => "aes_to" o, "aesTo" o;
        aes_name: String => "-", "aesName" o;
        aes_at: Time => "aes_at" o, "-";
        aes_added: Option<Time> => "aes_add" o, "aesAdded" o;
        aes_accept: Option<AesAcceptance> => "aes_accept" o, "aesAccept" o;
        aes_remind: Option<Time> => "aes_rem" o, "-";
        aes_conv: String => "aes_cv" o, "aesConverted" o;
        aes_from: String => "aes_from" o, "aesFrom" o;
        from_order: String => "-", "fromOrder" o;
        from_order_lines: Vec<i64> => "-", "fromOrderLines" o;
        created_at: Time => "c_at" o, "-";
        updated_at: Time => "u_at" o, "-";
        rev: String => "-", "rev" o;
        is_delete: bool => "is_delete" o, "-";
        deleted_at: Option<Time> => "d_at" o, "-";
        deleted_by: String => "d_by" o, "-";
        is_settle: bool => "is_settle" o, "-";
        settle_id: String => "stl_id" o, "-";
        settled_docs: i64 => "stl_n" o, "settledDocs" o;
        stock_moves: Vec<Stock> => "-", "stockMoves" o;
        stock_reason: String => "-", "stockReason" o;
        keep_stock: bool => "-", "keepStock" o;
    }
}

impl Record {
    /// closing_fine_of reads a party's closing fine in one metal.
    pub fn closing_fine_of(&self, m: &str) -> i64 {
        match m {
            "Gold" => self.closing_fine_gold_mg,
            "Silver" => self.closing_fine_silver_mg,
            o => self.closing_fine.get(o).copied().unwrap_or(0),
        }
    }
    /// closing_amount_of is a customer's amount in one metal.
    pub fn closing_amount_of(&self, m: &str) -> i64 {
        self.closing_amounts.get(m).copied().unwrap_or(0)
    }
    pub fn add_closing_amount(&mut self, m: &str, paise: i64) {
        *self.closing_amounts.entry(m.to_string()).or_insert(0) += paise;
    }
    pub fn add_closing_fine(&mut self, m: &str, mg: i64) {
        match m {
            "Gold" => self.closing_fine_gold_mg += mg,
            "Silver" => self.closing_fine_silver_mg += mg,
            o => *self.closing_fine.entry(o.to_string()).or_insert(0) += mg,
        }
    }
}

/// non_zero drops a map's zero entries, so a metal nothing is owed in holds no key.
pub fn non_zero(by: &Mg) -> Mg {
    by.iter().filter(|(_, v)| **v != 0).map(|(k, v)| (k.clone(), *v)).collect()
}

/// sum_amounts is every metal's amount together.
pub fn sum_amounts(by: &Mg) -> i64 {
    by.values().sum()
}

/// fine_field is where a fine balance of one metal is stored: prefix "cl_" or "op_" on parties, "" on the company.
pub fn fine_field(prefix: &str, m: &str) -> String {
    match m {
        "Gold" => format!("{prefix}fg"),
        "Silver" => format!("{prefix}fs"),
        o => format!("{prefix}fx.{o}"),
    }
}

model! {
    /// AffRule is an affiliate partner's commission on the works of one template.
    pub struct AffRule {
        template_id: String => "tpl" o, "templateId";
        mode: String => "mode" o, "mode";
        value: i64 => "v" o, "value";
    }
}

model! {
    /// WorkPiece is one row of a pieces work: pieces × rate per piece.
    pub struct WorkPiece {
        name: String => "name" o, "name";
        pieces: i64 => "pcs" o, "pieces";
        rate_paise: i64 => "rate" o, "ratePaise";
        rate_milli: i64 => "rate_m" o, "rateMilli" o;
        amount_paise: i64 => "amt" o, "amountPaise";
        customer_rate: i64 => "c_rate" o, "customerRatePaise" o;
        customer_rate_milli: i64 => "c_rate_m" o, "customerRateMilli" o;
    }
}

model! {
    /// WorkItem is one product given out on a work.
    pub struct WorkItem {
        product_id: String => "pro_id" o, "productId" o;
        name: String => "name" o, "name";
        weight_mg: i64 => "wt" o, "weightMg";
        return_mg: i64 => "ret" o, "returnMg" o;
        has_return: bool => "hret" o, "hasReturn" o;
        reason: String => "rsn" o, "reason" o;
        touch_bps: i64 => "touch" o, "touchBps";
    }
}

model! {
    /// Marginer is one cost estimate of a product (a version).
    pub struct Marginer {
        id: String => "id" o, "id";
        name: String => "name" o, "name";
        primary: bool => "main" o, "primary";
        groups: Vec<MarginGroup> => "grps" o, "groups";
        material_paise: i64 => "mat" o, "materialPaise";
        other_paise: i64 => "oth" o, "otherPaise";
        cash_bps: i64 => "cash" o, "cashMarginBps";
        debit_bps: i64 => "debit" o, "debitMarginBps";
        gst_bps: i64 => "gst" o, "gstBps";
        pieces_per_kg: i64 => "pcs_kg" o, "piecesPerKg";
        notes: String => "notes" o, "notes";
        updated_at: Time => "u_at" o, "updatedAt";
    }
}

model! {
    /// MarginGroup is a heading of cost lines, such as Melting, Wax or Other.
    pub struct MarginGroup {
        id: String => "id" o, "id";
        name: String => "name" o, "name";
        lines: Vec<MarginLine> => "lines" o, "lines";
    }
}

model! {
    /// MarginLine is one cost of a marginer.
    pub struct MarginLine {
        id: String => "id" o, "id";
        kind: String => "kind" o, "kind";
        name: String => "name" o, "name";
        pieces: i64 => "pcs" o, "pieces";
        qty: i64 => "qty" o, "qty";
        unit: String => "unit" o, "unit";
        rate_paise: i64 => "rate" o, "ratePaise";
        rate_milli: i64 => "rate_m" o, "rateMilli" o;
        credit_paise: i64 => "cr_rate" o, "creditPaise";
        credit_milli: i64 => "cr_rate_m" o, "creditMilli" o;
        days: i64 => "days" o, "days";
    }
}

model! {
    /// EmployeeCost is one cost estimate of an employee (a version).
    pub struct EmployeeCost {
        id: String => "id" o, "id";
        name: String => "name" o, "name";
        primary: bool => "main" o, "primary";
        days: i64 => "days" o, "daysPerMonth";
        minutes: i64 => "mins" o, "minutesPerDay";
        costs: Vec<CostLine> => "costs" o, "costs";
        outputs: Vec<EmpOutput> => "outs" o, "outputs";
        notes: String => "notes" o, "notes";
        updated_at: Time => "u_at" o, "updatedAt";
    }
}

model! {
    /// CostLine is one thing an employee costs: an amount a month, a year or a day.
    pub struct CostLine {
        id: String => "id" o, "id";
        name: String => "name" o, "name";
        amount_paise: i64 => "amt" o, "amountPaise";
        per: String => "per" o, "per";
    }
}

model! {
    /// EmpOutput is one work an employee gives.
    pub struct EmpOutput {
        id: String => "id" o, "id";
        name: String => "name" o, "name";
        template_id: String => "tpl" o, "templateId";
        unit: String => "unit" o, "unit";
        qty: i64 => "qty" o, "qty";
        share_bps: i64 => "share" o, "shareBps";
        pay_paise: i64 => "pay" o, "payPaise";
        pay_milli: i64 => "pay_m" o, "payMilli" o;
        charge_paise: i64 => "chg" o, "chargePaise";
        charge_milli: i64 => "chg_m" o, "chargeMilli" o;
    }
}

model! {
    /// Image is a product photo or a signature; its bytes live on disk at UPLOAD_DIR/<path>.
    pub struct Image {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        used_for: String => "use" o, "use";
        name: String => "name" o, "name";
        mime: String => "type" o, "type";
        size: i64 => "size" o, "size";
        path: String => "path" o, "-";
        thumb: String => "thumb" o, "-";
        thumb_type: String => "thumb_t" o, "-";
        created_at: Time => "c_at" o, "-";
        created_by: String => "c_by" o, "-";
    }
}

model! {
    /// Notice is one entry in a company's notifications.
    pub struct Notice {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        kind: String => "kind" o, "kind" o;
        text: String => "text" o, "text";
        link: String => "link" o, "link";
        from: String => "from" o, "from" o;
        reference: String => "ref" o, "ref" o;
        read: bool => "read" o, "read";
        archived: bool => "arch" o, "archived" o;
        at: Time => "at" o, "at";
    }
}

/// The kinds of notification. The app gives each its name, icon and filter; it still knows "payment", "plan" and
/// "payout", the kinds of the online payments AnnexOne took until v1.75, so those older notices show as they did.
pub const NOTICE_AES: &str = "aes";
pub const NOTICE_MATCH: &str = "match";
pub const NOTICE_PROCESS: &str = "process";
pub const NOTICE_PROBLEM: &str = "problem";
pub const NOTICE_DUE: &str = "due";
pub const NOTICE_WORK_DUE: &str = "work-due";
pub const NOTICE_ACCOUNT: &str = "account";

model! {
    /// Link is a page shared outside the company and opened by its token: a shopping link or a customer's account.
    pub struct Link {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        kind_type: String => "type" o, "type";
        token: String => "tok" o, "token";
        name: String => "name" o, "name";
        active: bool => "on" o, "active";
        expires_at: Option<Time> => "exp" o, "expiresAt" o;
        banner_image: String => "b_img" o, "bannerImage";
        banner_title: String => "b_t" o, "bannerTitle";
        banner_text: String => "b_s" o, "bannerText";
        about: String => "abt" o, "about";
        show_address: bool => "s_addr" o, "showAddress";
        description: String => "desc" o, "description";
        keywords: Vec<String> => "kw" o, "keywords";
        no_index: bool => "no_idx" o, "noIndex";
        slug: String => "site" o, "slug";
        kind: String => "kind" o, "kind";
        pay: String => "pay" o, "pay";
        no_comments: bool => "no_cmt" o, "noComments";
        metal: Metal => "c" o, "metal";
        group: String => "grp" o, "group";
        product_ids: Vec<String> => "pro_ids" o, "productIds";
        categories: Vec<String> => "cats" o, "categories";
        show: Vec<String> => "show", "show";
        customer_id: String => "cus_id" o, "customerId";
        customer_name: String => "-", "customerName";
        login: String => "login" o, "login";
        password_hash: String => "pwd_h" o, "-";
        stamp: String => "stamp" o, "-";
        views: i64 => "views" o, "views";
        orders: i64 => "orders" o, "orders";
        created_at: Time => "c_at" o, "createdAt";
        updated_at: Time => "u_at" o, "-";
        created_by: String => "c_by" o, "-";
    }
}

model! {
    /// WebBuyer is who placed a web order, as they gave it.
    pub struct WebBuyer {
        name: String => "name" o, "name";
        business: String => "bus_n" o, "business";
        phone: String => "phone" o, "phone";
        email: String => "email" o, "email";
        address: String => "addr" o, "address";
        city: String => "city" o, "city";
        state: String => "state" o, "state";
        gstin: String => "gstin" o, "gstin";
    }
}

model! {
    /// WebLine is one product of a web order.
    pub struct WebLine {
        product_id: String => "pro_id" o, "productId";
        name: String => "name" o, "name";
        code: String => "code" o, "code";
        variant_id: String => "var_id" o, "variantId" o;
        variant: String => "var" o, "variant" o;
        touch_bps: i64 => "touch" o, "touchBps";
        weight_mg: i64 => "wt" o, "weightMg";
        pieces: i64 => "pcs" o, "pieces";
        price_paise: i64 => "price" o, "pricePaise" o;
        amount_paise: i64 => "amt" o, "amountPaise" o;
        note: String => "note" o, "note";
    }
}

model! {
    /// WebPay is how a web order was paid online through AnnexOne's PhonePe gateway, which v1.75 removed. Orders paid
    /// so before keep it, so it is still read and written with them.
    pub struct WebPay {
        amount_paise: i64 => "amt", "amountPaise";
        orders: Vec<String> => "ords" o, "-";
        url: String => "url" o, "-";
        tried_at: Time => "t_at" o, "-";
        state: String => "st", "state";
        paid: Option<PaidBy> => "paid" o, "paid" o;
        order: String => "ord" o, "-";
        checked_at: Time => "chk" o, "-";
        refund_id: String => "rf" o, "-";
        gateway: String => "gw" o, "gateway" o;
    }
}

model! {
    /// WebOrder is an order placed on a shopping link, waiting outside the books until the team accepts it.
    pub struct WebOrder {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        code: String => "code" o, "code";
        track: String => "trk" o, "track";
        link_id: String => "lnk_id" o, "linkId";
        link_name: String => "lnk_n" o, "linkName";
        metal: Metal => "c" o, "metal";
        status: String => "status" o, "status";
        kind: String => "kind" o, "kind";
        total_paise: i64 => "total" o, "totalPaise" o;
        pay: Option<WebPay> => "pay" o, "pay" o;
        buyer: WebBuyer => "buyer" o, "buyer";
        note: String => "note" o, "note";
        lines: Vec<WebLine> => "lines" o, "lines";
        matched: String => "match" o, "match";
        customer_id: String => "cus_id" o, "customerId";
        customer_name: String => "-", "customerName";
        annex_name: String => "aes_n" o, "annexName";
        order_id: String => "ord_id" o, "orderId";
        order_code: String => "-", "orderCode";
        reason: String => "why" o, "reason";
        created_at: Time => "c_at" o, "createdAt";
        updated_at: Time => "u_at" o, "-";
        order_status: String => "-", "orderStatus" o;
        shopper_id: String => "shp" o, "shopperId" o;
        buyer_tid: String => "by_tid" o, "-";
    }
}

model! {
    /// TicketMessage is one message of a care ticket: from is customer or team.
    pub struct TicketMessage {
        id: String => "id" o, "id";
        from: String => "from" o, "from";
        by: String => "by" o, "by";
        text: String => "text" o, "text";
        at: Time => "at" o, "at";
    }
}

model! {
    /// Ticket is a customer's report to a business; track opens it without an account.
    pub struct Ticket {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        code: String => "code" o, "code";
        track: String => "trk" o, "track";
        topic: String => "topic" o, "topic";
        status: String => "status" o, "status";
        name: String => "name" o, "name";
        phone: String => "phone" o, "phone";
        email: String => "email" o, "email";
        link_id: String => "lnk_id" o, "linkId" o;
        link_name: String => "lnk_n" o, "linkName";
        messages: Vec<TicketMessage> => "msgs" o, "messages";
        created_at: Time => "c_at" o, "createdAt";
        updated_at: Time => "u_at" o, "-";
    }
}

model! {
    pub struct AuditChange {
        field: String => "field" o, "field";
        before: Any => "before" o, "before";
        after: Any => "after" o, "after";
    }
}

model! {
    /// Audit is one entry of the activity log.
    pub struct Audit {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        actor: String => "actor" o, "actor";
        actor_id: String => "act_id" o, "actorId";
        actor_email: String => "act_em" o, "actorEmail";
        actor_role: String => "act_role" o, "actorRole";
        action: String => "action" o, "action";
        entity: String => "entity" o, "entity";
        record_id: String => "rec_id" o, "recordId";
        detail: String => "detail" o, "detail";
        at: Time => "at" o, "at";
        request_id: String => "req_id" o, "-";
        ip: String => "ip" o, "ip";
        user_agent: String => "ua" o, "-";
        method: String => "method" o, "-";
        path: String => "path" o, "-";
        before: Any => "before" o, "-";
        after: Any => "after" o, "-";
        changes: Vec<AuditChange> => "changes" o, "changes";
        master: bool => "mst" o, "master" o;
        company: String => "-", "company" o;
        /// ms is how long the request had taken, in milliseconds, when the change was saved (its latency so far).
        ms: i64 => "ms" o, "ms" o;
        /// wait_ms is the part of ms that passed before the whole request was here: the sender's own line, not the server.
        wait_ms: i64 => "w_ms" o, "waitMs" o;
    }
}

model! {
    /// ReqLog is one request to the API: who sent it, for which company, what it asked, how it ended and how long it
    /// took (ms). Every request is logged, reads too, so a company can see each moment of its use with its latency;
    /// the activity log (Audit) keeps what changed. Kept 90 days in the database (requests' TTL index) and for good
    /// in LOG_DIR/requests/<day>.jsonl.
    pub struct ReqLog {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        at: Time => "at" o, "at";
        actor: String => "actor" o, "actor" o;
        actor_id: String => "act_id" o, "actorId" o;
        actor_role: String => "act_role" o, "actorRole" o;
        method: String => "method" o, "method";
        path: String => "path" o, "path";
        route: String => "route" o, "route" o;
        status: i64 => "st" o, "status";
        ms: i64 => "ms" o, "ms";
        /// wait_ms is the part of ms that passed before the whole request was here: the sender's own line, not the server.
        wait_ms: i64 => "w_ms" o, "waitMs" o;
        ip: String => "ip" o, "ip" o;
        user_agent: String => "ua" o, "userAgent" o;
        request_id: String => "req_id" o, "requestId" o;
        master: bool => "mst" o, "-";
    }
}

model! {
    /// Backup is a zip of the database or of the uploaded files, or (made before) of one company's data and files.
    pub struct Backup {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        whole: bool => "all" o, "whole";
        /// part is files for the uploaded files alone; blank is the database.
        part: String => "part" o, "part" o;
        /// s3 is the backup's key in the S3 bucket; blank is a file on this server.
        s3: String => "s3" o, "s3" o;
        company: String => "co_n" o, "company" o;
        status: String => "status" o, "status";
        auto: bool => "auto" o, "auto";
        size: i64 => "size" o, "size";
        counts: Any => "counts" o, "counts";
        error: String => "err" o, "error" o;
        created_at: Time => "c_at" o, "createdAt";
        /// made_at is the day an uploaded one was made, which its zip says: created_at is when it was uploaded.
        made_at: Option<Time> => "made" o, "madeAt" o;
        /// back_at is when it was last put back on this server. The page offers an uploaded one only until then (Backups.svelte).
        back_at: Option<Time> => "back" o, "backAt" o;
        created_by: String => "c_by" o, "-";
        by_name: String => "by_n" o, "createdByName";
    }
}

model! {
    /// Suspension: the root account stopped this owner's account, every company and the whole team.
    pub struct Suspension {
        at: Time => "at", "At";
        why: String => "why", "Why";
        by: String => "by", "By";
    }
}

model! {
    /// PrivDevice is a device that signed in to a private company lately.
    pub struct PrivDevice {
        id: String => "id", "-";
        name: String => "name", "name";
        at: Time => "at", "at";
    }
}

model! {
    /// AESAcceptance: the receiving business accepted this invoice, payment or order on AES.
    pub struct AesAcceptance {
        at: Time => "at", "at";
        by: String => "by", "-";
        by_name: String => "by_n" o, "byName";
        sign: String => "sign" o, "sign" o;
        undo_by: String => "undo_by" o, "undoBy" o;
        undo_by_name: String => "undo_n" o, "undoByName" o;
        undo_at: Option<Time> => "undo_at" o, "undoAt" o;
    }
}

model! {
    /// RetailPay is a payment taken on a retail bill itself, at the counter or later.
    pub struct RetailPay {
        id: String => "id", "id";
        date: String => "date", "date";
        parts: Vec<PayPart> => "parts" o, "parts";
        amount_paise: i64 => "amt", "amountPaise";
        cash: Vec<NoteCount> => "cash" o, "cash" o;
        return_paise: i64 => "ret" o, "returnPaise" o;
        by: String => "by" o, "by" o;
        at: Time => "at", "at";
    }
}

model! {
    /// RetailPrice is how a product sells on retail bills.
    pub struct RetailPrice {
        wastage_bps: i64 => "wst" o, "wastageBps";
        rate_paise: i64 => "rate" o, "ratePaise";
        rate_milli: i64 => "rate_m" o, "rateMilli" o;
        unit: String => "u" o, "unit";
        variants: Vec<RetailVariant> => "vars" o, "variants";
    }
}

model! {
    pub struct RetailVariant {
        id: String => "id", "id";
        name: String => "n", "name";
        wastage_bps: i64 => "wst" o, "wastageBps";
        rate_paise: i64 => "rate" o, "ratePaise";
        rate_milli: i64 => "rate_m" o, "rateMilli" o;
        unit: String => "u" o, "unit";
        weight_mg: i64 => "wt" o, "weightMg";
    }
}

model! {
    /// ProductSell is how a product shows on shopping links and on the AnnexOne Shop.
    pub struct ProductSell {
        no_links: bool => "nol" o, "noLinks" o;
        piece_paise: i64 => "pc_p" o, "piecePaise" o;
        blocks: Vec<SellBlock> => "blks" o, "blocks" o;
        variants: Vec<SellVariant> => "vars" o, "variants" o;
        photos: BTreeMap<String, String> => "photos" o, "photos" o;
    }
}

model! {
    pub struct SellBlock {
        text: String => "text" o, "text";
        image: String => "img" o, "image" o;
    }
}

model! {
    pub struct SellTier {
        min_qty: i64 => "min", "minQty";
        wastage_bps: i64 => "wst" o, "wastageBps";
        rate_paise: i64 => "rate" o, "ratePaise";
    }
}

model! {
    pub struct SellVariant {
        id: String => "id", "id";
        name: String => "name", "name";
        touch_bps: i64 => "touch" o, "touchBps";
        wastage_bps: i64 => "wst" o, "wastageBps";
        rate_paise: i64 => "rate" o, "ratePaise";
        rate_unit: String => "unit" o, "rateUnit";
        tiers: Vec<SellTier> => "tiers" o, "tiers";
        weight_mg: i64 => "wt" o, "weightMg";
        price_paise: i64 => "price" o, "pricePaise";
        min_qty: i64 => "min" o, "minQty";
        in_stock: bool => "stk" o, "inStock";
    }
}

model! {
    /// PagePrint is one print page's own settings, over the company's.
    pub struct PagePrint {
        own: bool => "own" o, "own" o;
        page_size: String => "size" o, "pageSize" o;
        orientation: String => "orient" o, "orientation" o;
        per_page: i64 => "per_pg" o, "perPage" o;
        copies: Vec<String> => "copies" o, "copies" o;
        show: Vec<String> => "show" o, "show" o;
        sign_image: String => "sign_img" o, "signImage" o;
        sign_label: String => "sign_l" o, "signLabel" o;
        logo_image: String => "logo" o, "logoImage" o;
        accent: String => "accent" o, "accent" o;
        text_size: String => "txt" o, "textSize" o;
        margin: String => "mrg" o, "margin" o;
        terms: String => "terms" o, "terms" o;
        footer: String => "foot" o, "footer" o;
        layout_id: String => "layout" o, "layoutId" o;
        device_id: String => "dev" o, "deviceId" o;
        printer: String => "printer" o, "printer" o;
        prints: i64 => "n" o, "prints" o;
        fine: Option<PrintFine> => "fine" o, "fine" o;
    }
}

model! {
    /// PaidBy is how and when a payment was made.
    pub struct PaidBy {
        at: Time => "at", "at";
        method: String => "m", "method";
        reference: String => "ref" o, "ref" o;
        mode: String => "mode" o, "mode" o;
        by: String => "by" o, "by" o;
    }
}

model! {
    /// Plan is what an account may use, and for how long one subscription runs.
    pub struct Plan {
        id: String => "_id" o, "id";
        name: String => "name" o, "name";
        about: String => "about" o, "about";
        price_paise: i64 => "price" o, "pricePaise";
        days: i64 => "days" o, "days";
        features: Vec<String> => "feat", "features";
        max_users: i64 => "m_usr" o, "maxUsers";
        max_firms: i64 => "m_firm" o, "maxCompanies";
        storage_mb: i64 => "st_mb" o, "storageMb";
        default: bool => "dflt" o, "default";
        active: bool => "on" o, "active";
        created_at: Time => "c_at" o, "createdAt";
        updated_at: Time => "u_at" o, "updatedAt";
    }
}

model! {
    /// Subscription is an account's plan, by the account owner's user ID.
    pub struct Subscription {
        id: String => "_id" o, "accountId";
        plan: String => "plan" o, "planId";
        full: bool => "full" o, "full";
        free: bool => "free" o, "free";
        from: Time => "from" o, "startsAt";
        ends_at: Option<Time> => "to" o, "endsAt" o;
        note: String => "note" o, "note";
        by: String => "by" o, "by";
        at: Time => "at" o, "updatedAt";
    }
}

model! {
    /// Block is one blocked browser or client (app/block.rs).
    pub struct Block {
        id: String => "_id" o, "id";
        kind: String => "kind" o, "kind";
        key: String => "key" o, "-";
        ip: String => "ip" o, "ip";
        device: String => "dev_n" o, "device";
        user_id: String => "uid" o, "-";
        user: String => "user" o, "user";
        tenant_id: String => "tid" o, "-";
        company: String => "co" o, "company";
        reasons: Vec<String> => "why" o, "reasons";
        points: i64 => "pts" o, "points";
        at: Time => "at" o, "at";
        until: Option<Time> => "until" o, "until" o;
        lifted_at: Option<Time> => "lift_at" o, "liftedAt" o;
        lifted_by: String => "lift_by" o, "liftedBy" o;
    }
}
