use std::path::PathBuf;

/// All runtime configuration read from environment variables at startup.
/// Every field has a sensible default so the server runs out-of-the-box.
pub struct Config {
    pub database_url: String,
    pub images_dir: PathBuf,
    pub bind_addr: String,
    /// SQLite connection pool size. Configurable via DB_MAX_CONNECTIONS.
    pub db_max_connections: u32,
    /// Per-image upload size cap in bytes. Configurable via IMAGE_MAX_BYTES.
    pub image_max_bytes: usize,
    /// Global HTTP body size cap in bytes. Configurable via BODY_MAX_BYTES.
    pub body_max_bytes: usize,
    /// Max total image bytes per user. Configurable via USER_IMAGE_QUOTA_BYTES.
    pub user_image_quota_bytes: i64,
    /// Rate limit: sustained requests per second per IP. Configurable via RATE_LIMIT_PER_SECOND.
    pub rate_limit_per_second: u64,
    /// Rate limit: maximum burst size per IP. Configurable via RATE_LIMIT_BURST.
    pub rate_limit_burst: u32,
}

impl Config {
    pub fn from_env() -> Self {
        Self {
            database_url: std::env::var("DATABASE_URL")
                .unwrap_or_else(|_| "sqlite://lnt-server.db".to_string()),
            images_dir: PathBuf::from(
                std::env::var("IMAGES_DIR").unwrap_or_else(|_| "./data/images".to_string()),
            ),
            bind_addr: std::env::var("BIND_ADDR")
                .unwrap_or_else(|_| "0.0.0.0:3000".to_string()),
            db_max_connections: std::env::var("DB_MAX_CONNECTIONS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(5),
            image_max_bytes: std::env::var("IMAGE_MAX_BYTES")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(10 * 1024 * 1024),
            body_max_bytes: std::env::var("BODY_MAX_BYTES")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(100 * 1024 * 1024),
            user_image_quota_bytes: std::env::var("USER_IMAGE_QUOTA_BYTES")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(500 * 1024 * 1024),
            rate_limit_per_second: std::env::var("RATE_LIMIT_PER_SECOND")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(10),
            rate_limit_burst: std::env::var("RATE_LIMIT_BURST")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(30),
        }
    }
}
