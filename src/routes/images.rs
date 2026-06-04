use crate::{auth::AuthUser, error::AppError, models::{ImageCheckRequest, ImageCheckResponse}, sync::ImageStore, AppState};
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{header, StatusCode},
    response::IntoResponse,
    Json,
};
use std::sync::Arc;

fn validate_user_id(user_id: &str) -> Result<(), AppError> {
    uuid::Uuid::parse_str(user_id)
        .map(|_| ())
        .map_err(|_| AppError::BadRequest("user_id must be a valid UUID".into()))
}

fn validate_hash(hash: &str) -> Result<(), AppError> {
    if hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        Ok(())
    } else {
        Err(AppError::BadRequest(
            "hash must be exactly 64 lowercase hex characters".into(),
        ))
    }
}

/// POST /api/v1/users/:user_id/images/check
pub async fn check(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(user_id): Path<String>,
    Json(req): Json<ImageCheckRequest>,
) -> Result<Json<ImageCheckResponse>, AppError> {
    validate_user_id(&user_id)?;
    if auth.user_id != user_id {
        return Err(AppError::Forbidden);
    }
    let store = ImageStore::new(&state.db);
    let missing = store.missing_hashes(&user_id, &req.hashes).await?;
    Ok(Json(ImageCheckResponse { missing }))
}

/// POST /api/v1/users/:user_id/images/:hash
pub async fn upload(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path((user_id, hash)): Path<(String, String)>,
    body: Bytes,
) -> Result<StatusCode, AppError> {
    validate_user_id(&user_id)?;
    validate_hash(&hash)?;
    if auth.user_id != user_id {
        return Err(AppError::Forbidden);
    }
    if body.len() > state.config.image_max_bytes {
        return Err(AppError::PayloadTooLarge);
    }

    // Quota check: reject if this upload would push user over their storage limit.
    let store = ImageStore::new(&state.db);
    let current_bytes = store.total_bytes(&user_id).await?;
    if current_bytes + body.len() as i64 > state.config.user_image_quota_bytes {
        return Err(AppError::QuotaExceeded);
    }

    let user_dir = state.config.images_dir.join(&user_id);
    tokio::fs::create_dir_all(&user_dir)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    // Write file before recording in DB. If the DB insert fails, the orphaned
    // file is harmless: content-addressed bytes are immutable, and missing_hashes()
    // will return the hash as "missing" next check, so the client re-uploads and
    // the DB row gets created. Reversing this order (DB-first) would leave a DB
    // row pointing to a missing file that check() considers present — not self-healing.
    tokio::fs::write(user_dir.join(&hash), &body)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    store.record_image(&user_id, &hash, body.len() as i64).await?;

    Ok(StatusCode::CREATED)
}

/// GET /api/v1/users/:user_id/images/:hash
pub async fn download(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path((user_id, hash)): Path<(String, String)>,
) -> Result<impl IntoResponse, AppError> {
    validate_user_id(&user_id)?;
    validate_hash(&hash)?;
    if auth.user_id != user_id {
        return Err(AppError::Forbidden);
    }
    let path = state.config.images_dir.join(&user_id).join(&hash);
    match tokio::fs::read(&path).await {
        Ok(bytes) => Ok((
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/octet-stream")],
            bytes,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(AppError::NotFound),
        Err(e) => Err(AppError::Internal(e.into())),
    }
}
