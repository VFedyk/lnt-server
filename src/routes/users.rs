use crate::{error::AppError, models::{ResolveRequest, ResolveResponse}, sync::UserStore, AppState};
use axum::{extract::State, Json};
use std::sync::Arc;

/// POST /api/v1/users/resolve  (unauthenticated — this is how clients obtain a token)
///
/// Returns the UUID and bearer token for a nickname, creating both if needed.
/// Idempotent: the same nickname always yields the same user_id and token.
pub async fn resolve(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ResolveRequest>,
) -> Result<Json<ResolveResponse>, AppError> {
    if req.nickname.trim().is_empty() {
        return Err(AppError::BadRequest("nickname cannot be empty".into()));
    }
    let store = UserStore::new(&state.db);
    let (user_id, token) = store.resolve_user_and_token(req.nickname.trim()).await?;
    Ok(Json(ResolveResponse { user_id, token }))
}
