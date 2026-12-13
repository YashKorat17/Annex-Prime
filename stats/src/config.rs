use std::{env, fs, path::Path};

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
        let prod = env_str("APP_ENV", "") == "production";
        let use_redis = (prod && env_yes("USE_REDIS")) || !env_str("REDIS_ADDR", "").is_empty();
        let (database, stats_database) = if prod {
            (env_str("SCYLLA_KEYSPACE", "annexprime"), env_str("SCYLLA_STATS_KEYSPACE", "statistics"))
        } else {
            (env_str("DEV_SCYLLA_KEYSPACE", "annexprime_dev"), env_str("DEV_SCYLLA_STATS_KEYSPACE", "statistics_dev"))
        };
        let scylla_hosts = env_str("SCYLLA_HOSTS", "127.0.0.1")
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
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
