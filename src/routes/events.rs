use crate::{
    auth::AuthUser,
    error::AppError,
    models::{PullQuery, PullResponse, PushRequest, PushResponse},
    sync::EventStore,
    AppState,
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use std::sync::Arc;

/// POST /api/v1/users/:user_id/events
pub async fn push(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(user_id): Path<String>,
    Json(req): Json<PushRequest>,
) -> Result<Json<PushResponse>, AppError> {
    if auth.user_id != user_id {
        return Err(AppError::Forbidden);
    }
    if req.events.is_empty() {
        return Ok(Json(PushResponse { last_seq: 0, accepted: 0 }));
    }
    let store = EventStore::new(&state.db);
    let (last_seq, accepted) = store
        .push_events(&user_id, &req.device_id, req.events)
        .await?;
    Ok(Json(PushResponse { last_seq, accepted }))
}

/// GET /api/v1/users/:user_id/events?since=<seq>&domain=<optional>&limit=<optional>
pub async fn pull(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(user_id): Path<String>,
    Query(params): Query<PullQuery>,
) -> Result<Json<PullResponse>, AppError> {
    if auth.user_id != user_id {
        return Err(AppError::Forbidden);
    }
    let store = EventStore::new(&state.db);
    let limit = params.limit.clamp(1, 1000);
    let (events, latest_seq) = store
        .pull_events(&user_id, params.since, params.domain.as_deref(), limit)
        .await?;
    Ok(Json(PullResponse { events, latest_seq }))
}
