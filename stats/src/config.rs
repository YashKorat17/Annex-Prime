use std::{env, fs, path::Path};

#[derive(Clone, Debug)]
pub struct Config {
    pub addr: String,
    pub database: String,
    pub files_database: String,
    pub stats_database: String,
    pub upload_dir: String,
    pub download_dir: String,
    pub static_dir: String,
    pub log_dir: String,
    pub annex_mart: bool,
    pub root_email: String,
    pub scylla_hosts: Vec<String>,
    pub scylla_port: u16,
    pub scylla_user: String,
    pub scylla_password: String,
    pub scylla_rf: i32,
    pub redis_addr: String,
    pub redis_password: String,
    pub use_redis: bool,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_user: String,
    pub smtp_password: String,
    pub smtp_from: String,
    pub origins: Vec<String>,
    pub care_email: String,
    pub domain: String,
    pub backup_dir: String,
    pub mpin_key: String,
    pub version: String,
}

impl Config {
    pub fn load() -> Self {
        load_dotenv_if_present();
        let prod = env_str("APP_ENV", "") == "production";
        let use_redis = (prod && env_yes("USE_REDIS")) || !env_str("REDIS_ADDR", "").is_empty();
        let (database, files_database, stats_database) = if prod {
            (
                env_str("SCYLLA_KEYSPACE", "annexprime"),
                env_str("SCYLLA_FILES_KEYSPACE", "annexfiles"),
                env_str("SCYLLA_STATS_KEYSPACE", "statistics"),
            )
        } else {
            (
                env_str("DEV_SCYLLA_KEYSPACE", "annexprime_dev"),
                env_str("DEV_SCYLLA_FILES_KEYSPACE", "annexfiles_dev"),
                env_str("DEV_SCYLLA_STATS_KEYSPACE", "statistics_dev"),
            )
        };
        let scylla_hosts = env_str("SCYLLA_HOSTS", "127.0.0.1")
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        let smtp_host = env_str("SMTP_HOST", "");
        let mut smtp_user = env_str("SMTP_USER", "");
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
        Self {
            addr: env_str("STATS_ADDR", "0.0.0.0:8081"),
            database,
            files_database,
            stats_database,
            upload_dir: env_str("UPLOAD_DIR", "../uploads"),
            download_dir: env_str("DOWNLOAD_DIR", "data/downloads"),
            static_dir: env_str("STATIC_DIR", "../frontend/dist"),
            log_dir: env_str("LOG_DIR", "data/logs"),
            annex_mart: env_yes("ANNEXMART_ENABLED"),
            root_email: env_str("ROOT_EMAIL", "yashkorat17@gmail.com").to_ascii_lowercase(),
            scylla_hosts,
            scylla_port: env_str("SCYLLA_PORT", "9042").parse().unwrap_or(9042),
            scylla_user: env_str("SCYLLA_USER", ""),
            scylla_password: env_str("SCYLLA_PASSWORD", ""),
            scylla_rf: env_str("SCYLLA_RF", "1").parse().unwrap_or(1).max(1),
            redis_addr: env_str("REDIS_ADDR", "127.0.0.1:6379"),
            redis_password: env_str("REDIS_PASSWORD", ""),
            use_redis,
            smtp_host,
            smtp_port: env_str("SMTP_PORT", "587").parse().unwrap_or(587),
            smtp_user,
            smtp_password,
            smtp_from,
            origins: env_str("APP_ORIGIN", "http://localhost:5173")
                .split(',')
                .map(|s| s.trim().trim_end_matches('/').to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            care_email: env_str("CARE_EMAIL", ""),
            domain: env_str("DOMAIN", "").to_ascii_lowercase(),
            backup_dir: env_str("BACKUP_DIR", "data/backups"),
            mpin_key: env_str("MPIN_KEY", ""),
            version: read_version(),
        }
    }
}

fn env_str(key: &str, fallback: &str) -> String {
    env::var(key).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| fallback.to_string())
}

fn env_yes(key: &str) -> bool {
    matches!(env::var(key).unwrap_or_default().trim().to_ascii_lowercase().as_str(), "yes" | "true")
}

fn read_version() -> String {
    ["VERSION", "../VERSION"]
        .into_iter()
        .find_map(|p| fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "dev".to_string())
}

fn load_dotenv_if_present() {
    for path in ["../.env", ".env"] {
        if !Path::new(path).exists() {
            continue;
        }
        if let Ok(content) = fs::read_to_string(path) {
            for line in content.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
                if let Some((k, v)) = line.split_once('=') {
                    let k = k.trim();
                    let mut v = v.trim();
                    if v.len() >= 2 && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\''))) {
                        v = &v[1..v.len() - 1];
                    }
                    if env::var_os(k).is_none() {
                        env::set_var(k, v);
                    }
                }
            }
        }
    }
}
