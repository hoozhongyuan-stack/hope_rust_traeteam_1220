use std::fmt;

/// 运行配置。密钥与连接串仅从环境加载，不写入数据库、不硬编码、不打印。
pub struct Config {
    pub app_env: String,
    pub database_url: String,
    pub api_bind: String,
    pub worker_interval_secs: u64,
    pub session_ttl_minutes: i64,
    pub lock_limit: i32,
    pub lock_minutes: i64,
    pub probe_token: Option<String>,
    pub log_level: String,
    pub log_json: bool,
}

impl Config {
    /// API 与 Worker 仅读取运行账号 `DATABASE_URL`；不读取迁移账号变量。
    pub fn from_env() -> Result<Self, String> {
        let database_url = env_required("DATABASE_URL")?;
        Ok(Self {
            app_env: env_or("APP_ENV", "development"),
            database_url,
            api_bind: env_or("API_BIND", "127.0.0.1:8080"),
            worker_interval_secs: env_parse("WORKER_INTERVAL_SECS", 30)?,
            session_ttl_minutes: env_parse("SESSION_TTL_MINUTES", 480)?,
            lock_limit: env_parse("LOGIN_LOCK_LIMIT", 5)?,
            lock_minutes: env_parse("LOGIN_LOCK_MINUTES", 15)?,
            probe_token: std::env::var("PROBE_TOKEN").ok().filter(|v| !v.is_empty()),
            log_level: env_or("LOG_LEVEL", "info"),
            log_json: env_or("LOG_FORMAT", "json") != "text",
        })
    }

    pub fn is_production(&self) -> bool {
        self.app_env == "production"
    }
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("app_env", &self.app_env)
            .field("database_url", &"<redacted>")
            .field("api_bind", &self.api_bind)
            .field("worker_interval_secs", &self.worker_interval_secs)
            .field("session_ttl_minutes", &self.session_ttl_minutes)
            .field("lock_limit", &self.lock_limit)
            .field("lock_minutes", &self.lock_minutes)
            .field(
                "probe_token",
                &self.probe_token.as_ref().map(|_| "<redacted>"),
            )
            .field("log_level", &self.log_level)
            .field("log_json", &self.log_json)
            .finish()
    }
}

/// 迁移配置仅由独立迁移任务读取；API/Worker 不持有迁移凭据。
pub struct MigrateConfig {
    pub migrate_database_url: String,
}

impl MigrateConfig {
    pub fn from_env() -> Result<Self, String> {
        Ok(Self {
            migrate_database_url: env_required("MIGRATE_DATABASE_URL")?,
        })
    }
}

impl fmt::Debug for MigrateConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MigrateConfig")
            .field("migrate_database_url", &"<redacted>")
            .finish()
    }
}

fn env_required(key: &str) -> Result<String, String> {
    std::env::var(key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| format!("缺少必需环境变量 {key}"))
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn env_parse<T: std::str::FromStr>(key: &str, default: T) -> Result<T, String> {
    match std::env::var(key).ok().filter(|v| !v.trim().is_empty()) {
        Some(raw) => raw.parse().map_err(|_| format!("环境变量 {key} 格式非法")),
        None => Ok(default),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_leaks_secrets() {
        let cfg = Config {
            app_env: "test".into(),
            database_url: "postgres://user:super-secret@localhost/db".into(),
            api_bind: "127.0.0.1:0".into(),
            worker_interval_secs: 5,
            session_ttl_minutes: 60,
            lock_limit: 5,
            lock_minutes: 15,
            probe_token: Some("probe-secret".into()),
            log_level: "info".into(),
            log_json: true,
        };
        let text = format!("{cfg:?}");
        assert!(!text.contains("super-secret"));
        assert!(!text.contains("probe-secret"));
        assert!(text.contains("<redacted>"));
    }
}
