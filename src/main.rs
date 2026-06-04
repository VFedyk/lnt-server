mod auth;
mod config;
mod db;
mod error;
mod models;
mod routes;
mod sync;

use anyhow::Result;
use axum::{
    extract::{ConnectInfo, Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::Response,
    Router,
    extract::DefaultBodyLimit,
};
use error::AppError;
use governor::{Quota, RateLimiter};
use std::{
    net::{IpAddr, SocketAddr},
    num::NonZeroU32,
    sync::Arc,
    time::Duration,
};
use tower_http::trace::TraceLayer;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

pub struct AppState {
    pub db: db::Database,
    pub config: config::Config,
}

type IpRateLimiter = RateLimiter<
    IpAddr,
    governor::state::keyed::DefaultKeyedStateStore<IpAddr>,
    governor::clock::DefaultClock,
>;

/// Axum middleware that enforces a per-IP rate limit using the governor crate.
async fn rate_limit_middleware(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(limiter): State<Arc<IpRateLimiter>>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    match limiter.check_key(&addr.ip()) {
        Ok(_) => Ok(next.run(req).await),
        Err(_) => Err(StatusCode::TOO_MANY_REQUESTS),
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();

    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::try_from_default_env()
            .unwrap_or_else(|_| "lnt-server=debug,tower_http=debug".into()))
        .with(tracing_subscriber::fmt::layer())
        .init();

    let config = config::Config::from_env();

    let db = db::Database::connect(&config.database_url, config.db_max_connections).await?;
    db.migrate().await?;

    tokio::fs::create_dir_all(&config.images_dir).await?;

    let quota = Quota::per_second(
        NonZeroU32::new(config.rate_limit_per_second as u32)
            .expect("rate_limit_per_second must be > 0"),
    )
    .allow_burst(
        NonZeroU32::new(config.rate_limit_burst).expect("rate_limit_burst must be > 0"),
    );
    let rate_limiter: Arc<IpRateLimiter> = Arc::new(RateLimiter::keyed(quota));

    let body_max_bytes = config.body_max_bytes;
    let bind_addr = config.bind_addr.clone();
    let state = Arc::new(AppState { db, config });

    // Hourly GC: remove image files with no corresponding cover_images DB row.
    let gc_state = Arc::clone(&state);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(3600)).await;
            let store = sync::ImageStore::new(&gc_state.db);
            match store.gc_orphaned_files(&gc_state.config.images_dir).await {
                Ok(n) if n > 0 => tracing::info!("GC: removed {n} orphaned image file(s)"),
                Ok(_) => {}
                Err(e) => tracing::warn!("GC error: {e}"),
            }
        }
    });

    let app = Router::new()
        .nest("/api/v1", routes::router())
        .layer(middleware::from_fn_with_state(
            Arc::clone(&rate_limiter),
            rate_limit_middleware,
        ))
        .layer(DefaultBodyLimit::max(body_max_bytes))
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    tracing::info!("Listening on {}", bind_addr);

    // ConnectInfo is needed for the rate-limiting middleware to extract client IPs.
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}
