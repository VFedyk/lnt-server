use crate::{error::AppError, AppState};
use axum::{extract::State, Json};
use serde_json::{json, Value};
use std::sync::Arc;

/// GET /api/v1/health — confirms the server is up AND the database is reachable.
pub async fn health(State(state): State<Arc<AppState>>) -> Result<Json<Value>, AppError> {
    sqlx::query("SELECT 1")
        .execute(&state.db.pool)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(json!({ "status": "ok" })))
}
