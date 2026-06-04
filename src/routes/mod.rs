use crate::AppState;
use axum::{Router, routing::{get, post}};
use std::sync::Arc;

mod events;
mod images;
mod health;
mod users;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/health", get(health::health))
        // User resolution — literal segment must come before :user_id routes
        .route("/users/resolve", post(users::resolve))
        // Event log — core sync endpoints
        .route("/users/:user_id/events", post(events::push))
        .route("/users/:user_id/events", get(events::pull))
        // Cover image asset sync
        .route("/users/:user_id/images/check", post(images::check))
        .route("/users/:user_id/images/:hash", post(images::upload))
        .route("/users/:user_id/images/:hash", get(images::download))
}
