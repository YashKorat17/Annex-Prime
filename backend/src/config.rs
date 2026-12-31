use std::{env, fs, path::Path};

/// Config is every setting of the server, read once at start from the environment (the project's .env fills in what the
/// host does not set). Development works on its own copy of the data, so trying things never touches the business's.
#[derive(Clone, Debug)]
pub struct Config {
    pub addr: String,
    pub database: String,
    pub files_database: String,
    /// stats_database is the name the statistics' three databases begin with (stats_db below). It was itself the one
    /// database of them all before v1.85; store.rs moves what it still holds at start.
    pub stats_database: String,
    pub upload_dir: String,
    /// download_dir holds the installers the Downloads page offers.
    pub download_dir: String,
    /// mongodb_uri reaches MongoDB (a replica set, as transactions need one); its databases are named above.
    pub mongodb_uri: String,
    pub redis_addr: String,
    pub redis_password: String,
    /// redis_bulk_addr is the Redis that keeps what a company can make as large as it likes (App.bulk): the search copy, the
    /// answers kept for changes sent twice, worked-out statistics. Blank: all of it is in the one at redis_addr.
    pub redis_bulk_addr: String,
    /// use_redis: production with USE_REDIS=yes keeps sessions, codes and limits in Redis; otherwise they live in
    /// this process (kv.rs) and end with each start.
    pub use_redis: bool,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_user: String,
    pub smtp_password: String,
    pub smtp_from: String,
    pub origins: Vec<String>,
    pub trusted_proxies: Vec<String>,
    pub care_email: String,
    /// root_email picks the root account of the whole server: the first company owner signed up with it.
    pub root_email: String,
    /// root_reset lets the root account's password be reset by email on a device it never signed in on, for when all of
    /// its devices are lost. Set for that one reset, then taken out again.
    pub root_reset: bool,
    pub domain: String,
    /// master_host is the root console's address (general/settings.rs on_master, master_host()). It defaults to
    /// master.<DOMAIN>, but MASTER_HOST may set a first-level name such as master.anxme.in so Cloudflare's wildcard
    /// certificate covers it and the console can sit behind the proxy.
    pub master_host: String,
    pub backup_dir: String,
    /// The S3 bucket the database backups go to (general/s3.rs), in production with both keys; a blank bucket name
    /// makes one of this account's own, and s3_endpoint is for a store other than Amazon's.
    pub aws_key: String,
    pub aws_secret: String,
    pub aws_region: String,
    pub s3_bucket: String,
    pub s3_endpoint: String,
    /// s3_owner is the AWS account number the bucket must belong to; blank: not checked.
    pub s3_owner: String,
    /// log_dir keeps a copy of every activity-log entry of every company, a file per day.
    pub log_dir: String,
    /// static_dir is the built frontend the server hands out in production.
    pub static_dir: String,
    pub mpin_key: String,
    pub version: String,
    pub secure_cookies: bool,
    pub production: bool,
}

impl Config {
    /// stats_db names one of the statistics' three databases by its layer (general/layers): "data" is what is gathered
    /// (prices, news, holidays, each company's figures), "relations" how it hangs together, "predictions" what comes
    /// next and how wrong that was.
    pub fn stats_db(&self, layer: &str) -> String {
        format!("{}_{layer}", self.stats_database)
    }

    /// load reads the settings, or says what is wrong with them.
    pub fn load() -> anyhow::Result<Self> {
        let prod = env_str("APP_ENV", "") == "production";
        let (database, files_database, stats_database, backup_dir, log_dir) = if prod {
            (
                env_str("MONGODB_DATABASE", "annexprime"),
                env_str("FILES_DATABASE", "annexfiles"),
                env_str("STATS_DATABASE", "statistics"),
                env_str("BACKUP_DIR", "data/backups"),
                env_str("LOG_DIR", "data/logs"),
            )
        } else {
            (
                env_str("DEV_MONGODB_DATABASE", "annexprime_dev"),
                env_str("DEV_FILES_DATABASE", "annexfiles_dev"),
                env_str("DEV_STATS_DATABASE", "statistics_dev"),
                env_str("DEV_BACKUP_DIR", "data/backups-dev"),
                env_str("DEV_LOG_DIR", "data/logs-dev"),
            )
        };
        let list = |v: String| -> Vec<String> { v.split(',').map(str::trim).filter(|s| !s.is_empty()).map(ToString::to_string).collect() };
        let smtp_host = env_str("SMTP_HOST", "");
        let mut smtp_user = env_str("SMTP_USER", "");
        // Gmail signs in with the whole address, not only the part before the @.
        if smtp_host == "smtp.gmail.com" && !smtp_user.is_empty() && !smtp_user.contains('@') {
            smtp_user.push_str("@gmail.com");
        }
        let smtp_password = {
            let p = env_str("SMTP_PASSWORD", "");
            if p.is_empty() { env_str("SMTP_PASS", "") } else { p }
        };
        let smtp_from = {
            let f = env_str("SMTP_FROM", "");
            if f.is_empty() { smtp_user.clone() } else { f }
        };
        let mut c = Self {
            addr: env_str("API_ADDR", "127.0.0.1:8080"),
            database,
            files_database,
            stats_database,
            upload_dir: env_str("UPLOAD_DIR", "../uploads"),
            download_dir: env_str("DOWNLOAD_DIR", "../downloads"),
            // Development reaches a one-node replica set on this machine directly.
            mongodb_uri: env_str("MONGODB_URI", "mongodb://127.0.0.1:27017/?replicaSet=rs0&directConnection=true"),
            redis_addr: env_str("REDIS_ADDR", "127.0.0.1:6379"),
            redis_password: env_str("REDIS_PASSWORD", ""),
            redis_bulk_addr: env_str("REDIS_BULK_ADDR", ""),
            use_redis: prod && env_yes("USE_REDIS"),
            smtp_host,
            smtp_port: env_str("SMTP_PORT", "587").parse().unwrap_or(587),
            smtp_user,
            smtp_password,
            smtp_from,
            origins: Vec::new(),
            trusted_proxies: list(env_str("TRUSTED_PROXIES", "")),
            care_email: env_str("CARE_EMAIL", "").trim().to_string(),
            root_email: env_str("ROOT_EMAIL", "").trim().to_lowercase(),
            root_reset: env_yes("ROOT_RESET"),
            domain: env_str("DOMAIN", "").trim().trim_matches('.').to_lowercase(),
            // MASTER_HOST overrides the console's address; empty keeps the default master.<DOMAIN> (master.localhost
            // when no DOMAIN is set, as in development).
            master_host: {
                let m = env_str("MASTER_HOST", "").trim().trim_matches('.').to_lowercase();
                let d = env_str("DOMAIN", "").trim().trim_matches('.').to_lowercase();
                if !m.is_empty() { m } else if d.is_empty() { "master.localhost".into() } else { format!("master.{d}") }
            },
            backup_dir,
            // Development never reads the keys: its backups would push the business's own out of the newest five.
            aws_key: if prod { env_str("AWS_ACCESS_KEY_ID", "") } else { String::new() },
            aws_secret: if prod { env_str("AWS_SECRET_ACCESS_KEY", "") } else { String::new() },
            aws_region: env_str("AWS_REGION", "ap-south-1"),
            s3_bucket: env_str("S3_BUCKET", ""),
            s3_endpoint: env_str("S3_ENDPOINT", ""),
            s3_owner: env_str("S3_BUCKET_OWNER", ""),
            log_dir,
            static_dir: env_str("STATIC_DIR", ""),
            mpin_key: env_str("MPIN_KEY", ""),
            version: read_version(),
            secure_cookies: env_str("COOKIE_SECURE", "") == "true",
            production: prod,
        };
        // HTTPS ends at Caddy in front of the server; a certificate of its own is refused rather than half used.
        if !env_str("TLS_CERT", "").is_empty() || !env_str("TLS_KEY", "").is_empty() {
            anyhow::bail!("TLS_CERT and TLS_KEY are not supported: put Caddy (compose.production.yaml) in front for HTTPS");
        }
        // APP_ORIGIN is a comma-separated list. localhost also admits its loopback IP, which Vite prints.
        for origin in env_str("APP_ORIGIN", "http://localhost:5173").split(',').map(str::trim) {
            let (scheme, rest) = origin.split_once("://").unwrap_or(("", ""));
            let host = rest.split('/').next().unwrap_or("");
            if host.is_empty() || (scheme != "http" && scheme != "https") || rest.len() != host.len() {
                anyhow::bail!("APP_ORIGIN must be a comma-separated list of origins without paths");
            }
            if prod && scheme != "https" {
                anyhow::bail!("production requires HTTPS origins");
            }
            c.origins.push(origin.to_string());
            if host.split(':').next() == Some("localhost") {
                c.origins.push(origin.replacen("//localhost", "//127.0.0.1", 1));
            }
        }
        if prod && (!c.secure_cookies || c.mongodb_uri.trim().is_empty() || (c.use_redis && c.redis_password.is_empty())) {
            anyhow::bail!("production requires HTTPS, secure cookies, MONGODB_URI and a Redis password");
        }
        // Without SMTP, development prints sign-up and reset codes in the server's log; production must email them.
        if prod && (c.smtp_host.is_empty() || c.smtp_from.is_empty()) {
            anyhow::bail!("production requires SMTP_HOST and SMTP_FROM to email verification codes");
        }
        if prod && !c.smtp_user.is_empty() && c.smtp_password.is_empty() {
            anyhow::bail!("production requires SMTP_PASSWORD with SMTP_USER; a blank one fails every email");
        }
        // The bucket's name is part of its address; one with dots has no valid certificate there.
        let plain = |s: &str| s.chars().all(|r| r == '-' || r.is_ascii_lowercase() || r.is_ascii_digit());
        if !c.s3_bucket.is_empty() && !(plain(&c.s3_bucket) && (3..=63).contains(&c.s3_bucket.len())) {
            anyhow::bail!("S3_BUCKET must be 3 to 63 small letters, digits and -");
        }
        if !plain(&c.aws_region) {
            anyhow::bail!("AWS_REGION must be a region such as ap-south-1");
        }
        Ok(c)
    }
}

fn env_str(key: &str, fallback: &str) -> String {
    env::var(key).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| fallback.to_string())
}

/// env_yes reads a yes/no setting; anything but yes (or true) is no.
fn env_yes(key: &str) -> bool {
    matches!(env::var(key).unwrap_or_default().trim().to_ascii_lowercase().as_str(), "yes" | "true")
}

/// read_version is the app's version from the VERSION file at the project's root (or beside the server); "dev" without one.
fn read_version() -> String {
    ["../VERSION", "VERSION"]
        .into_iter()
        .find_map(|p| fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "dev".to_string())
}

/// Local configuration never overrides values supplied by the deployment environment.
pub fn load_dotenv_if_present() {
    for path in ["../.env", ".env"] {
        if !Path::new(path).exists() {
            continue;
        }
        if let Ok(content) = fs::read_to_string(path) {
            for line in content.lines().map(|l| l.trim_start_matches('\u{feff}').trim()).filter(|l| !l.is_empty() && !l.starts_with('#')) {
                if let Some((k, v)) = line.split_once('=') {
                    let k = k.trim();
                    let mut v = v.trim();
                    if v.len() >= 2 && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\''))) {
                        v = &v[1..v.len() - 1];
                    }
                    if !k.is_empty() && !k.contains(char::is_whitespace) && env::var_os(k).is_none() {
                        // SAFETY: main calls this before the runtime starts, while there is only one thread.
                        unsafe { env::set_var(k, v) };
                    }
                }
            }
        }
    }
}
