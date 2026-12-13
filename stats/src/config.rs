use std::env;
use std::fs;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Config {
    pub addr: String,
    pub database: String,
    pub stats_database: String,
    pub scylla_hosts: Vec<String>,
    pub scylla_port: u16,
    pub scylla_user: String,
    pub scylla_password: String,
    pub scylla_rf: i32,
    pub redis_addr: String,
    pub redis_password: String,
    pub use_redis: bool,
    pub version: String,
}

impl Config {
    pub fn load() -> Self {
        load_dotenv_if_present();
        let production = env_str("APP_ENV", "") == "production";
        let use_redis = production && env_yes("USE_REDIS") || !env_str("REDIS_ADDR", "").is_empty();
        let mut database = env_str("SCYLLA_KEYSPACE", "annexprime");
        let mut stats_database = env_str("SCYLLA_STATS_KEYSPACE", "statistics");
        if !production {
            database = env_str("DEV_SCYLLA_KEYSPACE", "annexprime_dev");
            stats_database = env_str("DEV_SCYLLA_STATS_KEYSPACE", "statistics_dev");
        }
        let scylla_hosts = env_str("SCYLLA_HOSTS", "127.0.0.1")
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        Self {
            addr: env_str("STATS_ADDR", "0.0.0.0:8081"),
            database,
            stats_database,
            scylla_hosts,
            scylla_port: env_str("SCYLLA_PORT", "9042").parse().unwrap_or(9042),
            scylla_user: env_str("SCYLLA_USER", ""),
            scylla_password: env_str("SCYLLA_PASSWORD", ""),
            scylla_rf: env_str("SCYLLA_RF", "1").parse().unwrap_or(1).max(1),
            redis_addr: env_str("REDIS_ADDR", "127.0.0.1:6379"),
            redis_password: env_str("REDIS_PASSWORD", ""),
            use_redis,
            version: read_version(),
        }
    }
}

fn env_str(key: &str, fallback: &str) -> String {
    match env::var(key) {
        Ok(v) if !v.is_empty() => v,
        _ => fallback.to_string(),
    }
}

fn env_yes(key: &str) -> bool {
    let v = env::var(key).unwrap_or_default().trim().to_ascii_lowercase();
    v == "yes" || v == "true"
}

fn read_version() -> String {
    for path in ["VERSION", "../VERSION"] {
        if let Ok(s) = fs::read_to_string(path) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    "dev".to_string()
}

fn load_dotenv_if_present() {
    for path in ["../.env", ".env"] {
        if !Path::new(path).exists() {
            continue;
        }
        if let Ok(content) = fs::read_to_string(path) {
            for line in content.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    let k = k.trim();
                    let mut v = v.trim();
                    if (v.starts_with('"') && v.ends_with('"') && v.len() >= 2)
                        || (v.starts_with('\'') && v.ends_with('\'') && v.len() >= 2)
                    {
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
