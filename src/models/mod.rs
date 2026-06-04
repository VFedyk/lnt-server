use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// A device registered with the sync server.
/// Each install of LNT gets a stable device_id (UUID stored in app settings).
#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct Device {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
}

/// A single sync event. The server is the source of truth for `seq` —
/// clients never set it. `device_id` identifies the originating device.
///
/// `domain` maps to an LNT table:
///   "review_log"      — one entry per FSRS review (append-only, never mutated)
///   "term_status_log" — one entry per status change  (append-only)
///   "term"            — upsert of a term's current scalar fields
///   "text"            — upsert of text metadata (title, position, status, etc.)
///   "collection"      — upsert of a collection record
///   "language"        — upsert of a language record
///   "cover_image_ref" — announces that a cover image hash is needed
///
/// `payload` is opaque JSON — the server stores it verbatim and forwards it.
/// This keeps the server schema-agnostic: LNT can evolve its payload shape
/// without requiring a server migration.
#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct SyncEvent {
    /// Server-assigned monotonic sequence number (global AUTOINCREMENT, not per-user).
    /// Queries always filter by user_id, so each user's cursor only advances over their own events.
    pub seq: i64,
    pub user_id: String,
    pub device_id: String,
    pub domain: String,
    /// UUID of the entity being created/updated (matches LNT's UUID PKs).
    pub entity_id: String,
    /// JSON payload — stored verbatim.
    pub payload: String,
    /// Client-supplied wall-clock time (informational only; don't trust for ordering).
    pub client_ts: DateTime<Utc>,
    /// Server ingestion time.
    pub server_ts: DateTime<Utc>,
}

// ── Request / Response types ──────────────────────────────────────────────

/// Body for POST /events  (batch push from a device)
#[derive(Debug, Deserialize)]
pub struct PushRequest {
    pub device_id: String,
    pub events: Vec<EventInput>,
}

#[derive(Debug, Deserialize)]
pub struct EventInput {
    pub domain: String,
    pub entity_id: String,
    pub payload: serde_json::Value,
    pub client_ts: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct PushResponse {
    /// The highest seq assigned by this push.
    pub last_seq: i64,
    pub accepted: usize,
}

fn default_pull_limit() -> i64 { 1000 }

/// Query params for GET /events?since=<seq>
#[derive(Debug, Deserialize)]
pub struct PullQuery {
    /// Return events with seq > since. Use 0 for a full cold sync.
    pub since: i64,
    /// Optional: filter to a specific domain.
    pub domain: Option<String>,
    /// Max events to return (default 1000, server caps at 1000).
    /// Clients loop with since=last_returned_seq until events is empty.
    #[serde(default = "default_pull_limit")]
    pub limit: i64,
}

#[derive(Debug, Serialize)]
pub struct PullResponse {
    pub events: Vec<SyncEvent>,
    pub latest_seq: i64,
}

// ── User resolution ──────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct ResolveRequest {
    pub nickname: String,
}

#[derive(Debug, Serialize)]
pub struct ResolveResponse {
    pub user_id: String,
    /// Bearer token — include as `Authorization: Bearer <token>` on all subsequent requests.
    pub token: String,
}

// ── Cover image types ─────────────────────────────────────────────────────

/// Check which hashes the server already has (avoids redundant uploads).
#[derive(Debug, Deserialize)]
pub struct ImageCheckRequest {
    pub hashes: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ImageCheckResponse {
    /// Hashes the server does NOT have yet — client should upload these.
    pub missing: Vec<String>,
}
