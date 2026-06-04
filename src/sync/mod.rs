use crate::{db::Database, models::{EventInput, SyncEvent}};
use anyhow::Result;
use chrono::Utc;
use uuid::Uuid;

pub struct EventStore<'a> {
    db: &'a Database,
}

impl<'a> EventStore<'a> {
    pub fn new(db: &'a Database) -> Self {
        Self { db }
    }

    /// Inserts a batch of events, assigning server-side seq numbers.
    /// Returns (last_seq_assigned, count_accepted).
    pub async fn push_events(
        &self,
        user_id: &str,
        device_id: &str,
        events: Vec<EventInput>,
    ) -> Result<(i64, usize)> {
        let mut last_seq = 0i64;
        let count = events.len();
        let now = Utc::now();

        // Single transaction: all events in a push land atomically.
        let mut tx = self.db.pool.begin().await?;

        for event in events {
            let payload_str = event.payload.to_string();
            let row = sqlx::query!(
                r#"
                INSERT INTO sync_events
                    (user_id, device_id, domain, entity_id, payload, client_ts, server_ts)
                VALUES (?, ?, ?, ?, ?, ?, ?)
                RETURNING seq
                "#,
                user_id,
                device_id,
                event.domain,
                event.entity_id,
                payload_str,
                event.client_ts,
                now,
            )
            .fetch_one(&mut *tx)
            .await?;

            last_seq = row.seq;
        }

        tx.commit().await?;
        Ok((last_seq, count))
    }

    /// Returns up to `limit` events with seq > since for this user, in seq order.
    /// Also returns the current highest seq so the client can detect remaining pages.
    /// Clients loop with since=last_returned_seq until events is empty.
    pub async fn pull_events(
        &self,
        user_id: &str,
        since: i64,
        domain: Option<&str>,
        limit: i64,
    ) -> Result<(Vec<SyncEvent>, i64)> {
        // Highest seq for this user (client records this as its eventual cursor).
        let latest_seq: i64 = sqlx::query_scalar!(
            "SELECT COALESCE(MAX(seq), 0) FROM sync_events WHERE user_id = ?",
            user_id,
        )
        .fetch_one(&self.db.pool)
        .await? as i64;

        let events = if let Some(dom) = domain {
            sqlx::query_as!(
                SyncEvent,
                r#"
                SELECT seq as "seq!: i64", user_id, device_id, domain, entity_id, payload,
                       client_ts as "client_ts: _", server_ts as "server_ts: _"
                FROM sync_events
                WHERE user_id = ? AND seq > ? AND domain = ?
                ORDER BY seq ASC
                LIMIT ?
                "#,
                user_id, since, dom, limit,
            )
            .fetch_all(&self.db.pool)
            .await?
        } else {
            sqlx::query_as!(
                SyncEvent,
                r#"
                SELECT seq as "seq!: i64", user_id, device_id, domain, entity_id, payload,
                       client_ts as "client_ts: _", server_ts as "server_ts: _"
                FROM sync_events
                WHERE user_id = ? AND seq > ?
                ORDER BY seq ASC
                LIMIT ?
                "#,
                user_id, since, limit,
            )
            .fetch_all(&self.db.pool)
            .await?
        };

        Ok((events, latest_seq))
    }
}

pub struct ImageStore<'a> {
    db: &'a Database,
}

impl<'a> ImageStore<'a> {
    pub fn new(db: &'a Database) -> Self {
        Self { db }
    }

    /// Returns which of the given hashes are not stored for this user.
    /// Caps the input at 500 hashes and uses a single query + in-memory diff
    /// instead of one query per hash.
    pub async fn missing_hashes(&self, user_id: &str, hashes: &[String]) -> Result<Vec<String>> {
        const MAX_HASHES: usize = 500;
        if hashes.is_empty() {
            return Ok(Vec::new());
        }
        let hashes = &hashes[..hashes.len().min(MAX_HASHES)];

        let existing: std::collections::HashSet<String> = sqlx::query_scalar!(
            "SELECT hash FROM cover_images WHERE user_id = ?",
            user_id,
        )
        .fetch_all(&self.db.pool)
        .await?
        .into_iter()
        .collect();

        Ok(hashes.iter().filter(|h| !existing.contains(*h)).cloned().collect())
    }

    /// Records that an image has been stored, including its byte size for quota tracking.
    pub async fn record_image(&self, user_id: &str, hash: &str, size_bytes: i64) -> Result<()> {
        let now = Utc::now();
        sqlx::query!(
            "INSERT OR IGNORE INTO cover_images (user_id, hash, size_bytes, created_at) VALUES (?, ?, ?, ?)",
            user_id, hash, size_bytes, now,
        )
        .execute(&self.db.pool)
        .await?;
        Ok(())
    }

    /// Returns the total stored bytes for this user (for quota enforcement).
    pub async fn total_bytes(&self, user_id: &str) -> Result<i64> {
        let total = sqlx::query_scalar!(
            "SELECT COALESCE(SUM(size_bytes), 0) FROM cover_images WHERE user_id = ?",
            user_id,
        )
        .fetch_one(&self.db.pool)
        .await?;
        Ok(total.into())
    }

    /// Deletes files under [images_dir] that have no matching row in cover_images.
    /// Returns the count of files removed.
    pub async fn gc_orphaned_files(&self, images_dir: &std::path::Path) -> Result<usize> {
        let mut removed = 0usize;
        let mut user_dirs = match tokio::fs::read_dir(images_dir).await {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e.into()),
        };

        while let Some(user_entry) = user_dirs.next_entry().await? {
            if !user_entry.file_type().await?.is_dir() {
                continue;
            }
            let user_id = user_entry.file_name().to_string_lossy().to_string();

            // Fetch all known hashes for this user in one query.
            let known: std::collections::HashSet<String> = sqlx::query_scalar!(
                "SELECT hash FROM cover_images WHERE user_id = ?",
                user_id,
            )
            .fetch_all(&self.db.pool)
            .await?
            .into_iter()
            .collect();

            let mut files = tokio::fs::read_dir(user_entry.path()).await?;
            while let Some(file_entry) = files.next_entry().await? {
                let hash = file_entry.file_name().to_string_lossy().to_string();
                if !known.contains(&hash) {
                    if let Err(e) = tokio::fs::remove_file(file_entry.path()).await {
                        tracing::warn!("GC: failed to remove {user_id}/{hash}: {e}");
                    } else {
                        tracing::info!("GC: removed orphaned image {user_id}/{hash}");
                        removed += 1;
                    }
                }
            }
        }
        Ok(removed)
    }
}

// ── Auth token store ──────────────────────────────────────────────────────────

pub struct AuthStore<'a> {
    db: &'a Database,
}

impl<'a> AuthStore<'a> {
    pub fn new(db: &'a Database) -> Self {
        Self { db }
    }

    /// Looks up the user_id for a bearer token. Returns None if unknown.
    pub async fn user_id_for_token(&self, token: &str) -> Result<Option<String>> {
        let user_id = sqlx::query_scalar!(
            "SELECT user_id FROM auth_tokens WHERE token = ?",
            token,
        )
        .fetch_optional(&self.db.pool)
        .await?;
        Ok(user_id)
    }

    /// Returns the existing token for [user_id], creating one if none exists.
    pub async fn get_or_create_token(&self, user_id: &str) -> Result<String> {
        let candidate = Uuid::new_v4().to_string();
        let now = Utc::now();
        sqlx::query!(
            "INSERT OR IGNORE INTO auth_tokens (token, user_id, created_at) VALUES (?, ?, ?)",
            candidate, user_id, now,
        )
        .execute(&self.db.pool)
        .await?;

        let token = sqlx::query_scalar!(
            "SELECT token FROM auth_tokens WHERE user_id = ?",
            user_id,
        )
        .fetch_one(&self.db.pool)
        .await?;
        Ok(token)
    }
}

// ── User resolution ───────────────────────────────────────────────────────────

pub struct UserStore<'a> {
    db: &'a Database,
}

impl<'a> UserStore<'a> {
    pub fn new(db: &'a Database) -> Self {
        Self { db }
    }

    /// Returns (user_id, bearer_token), creating both if needed. Idempotent.
    pub async fn resolve_user_and_token(&self, nickname: &str) -> Result<(String, String)> {
        let user_id = self.resolve_user(nickname).await?;
        let token = AuthStore::new(self.db).get_or_create_token(&user_id).await?;
        Ok((user_id, token))
    }

    /// Returns the UUID for a nickname, creating the user if needed. Idempotent.
    pub async fn resolve_user(&self, nickname: &str) -> Result<String> {
        let id = Uuid::new_v4().to_string();
        let now = Utc::now();
        sqlx::query!(
            "INSERT OR IGNORE INTO users (id, nickname, created_at) VALUES (?, ?, ?)",
            id, nickname, now,
        )
        .execute(&self.db.pool)
        .await?;

        let user_id = sqlx::query_scalar!(
            "SELECT id FROM users WHERE nickname = ?",
            nickname,
        )
        .fetch_one(&self.db.pool)
        .await?;
        Ok(user_id)
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    async fn setup() -> (Database, TempDir) {
        let dir = TempDir::new().unwrap();
        let db = Database::connect(
            &format!("sqlite://{}", dir.path().join("test.db").display()),
            1,
        )
        .await
        .unwrap();
        db.migrate().await.unwrap();
        (db, dir)
    }

    fn make_event(entity_id: &str) -> EventInput {
        EventInput {
            domain: "term".to_string(),
            entity_id: entity_id.to_string(),
            payload: serde_json::json!({"text": "hello"}),
            client_ts: Utc::now(),
        }
    }

    // ── EventStore ────────────────────────────────────────────────────────────

    #[tokio::test]
    async fn push_pull_round_trip() {
        let (db, _dir) = setup().await;
        let store = EventStore::new(&db);

        let (last_seq, count) = store
            .push_events("user1", "device1", vec![make_event("e1")])
            .await
            .unwrap();
        assert_eq!(count, 1);
        assert!(last_seq > 0);

        let (events, latest_seq) = store.pull_events("user1", 0, None, 1000).await.unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].entity_id, "e1");
        assert_eq!(latest_seq, last_seq);
    }

    #[tokio::test]
    async fn pull_respects_since_cursor() {
        let (db, _dir) = setup().await;
        let store = EventStore::new(&db);

        let (seq1, _) = store.push_events("u", "d", vec![make_event("e1")]).await.unwrap();
        store.push_events("u", "d", vec![make_event("e2")]).await.unwrap();
        store.push_events("u", "d", vec![make_event("e3")]).await.unwrap();

        let (from_seq1, _) = store.pull_events("u", seq1, None, 1000).await.unwrap();
        assert_eq!(from_seq1.len(), 2);
        assert!(from_seq1.iter().all(|e| e.entity_id != "e1"));
    }

    #[tokio::test]
    async fn pull_pagination() {
        let (db, _dir) = setup().await;
        let store = EventStore::new(&db);

        for i in 0..5 {
            store.push_events("u", "d", vec![make_event(&i.to_string())]).await.unwrap();
        }

        let (page1, latest_seq) = store.pull_events("u", 0, None, 3).await.unwrap();
        assert_eq!(page1.len(), 3);
        assert_eq!(latest_seq, 5);

        let (page2, _) = store.pull_events("u", page1.last().unwrap().seq, None, 3).await.unwrap();
        assert_eq!(page2.len(), 2);
    }

    #[tokio::test]
    async fn pull_domain_filter() {
        let (db, _dir) = setup().await;
        let store = EventStore::new(&db);

        let mut log = make_event("log1");
        log.domain = "review_log".to_string();
        store.push_events("u", "d", vec![make_event("term1"), log]).await.unwrap();

        let (terms, _) = store.pull_events("u", 0, Some("term"), 1000).await.unwrap();
        assert_eq!(terms.len(), 1);
        assert_eq!(terms[0].domain, "term");
    }

    #[tokio::test]
    async fn pull_isolates_users() {
        let (db, _dir) = setup().await;
        let store = EventStore::new(&db);

        store.push_events("alice", "d", vec![make_event("a1")]).await.unwrap();
        store.push_events("bob", "d", vec![make_event("b1")]).await.unwrap();

        let (alice_events, _) = store.pull_events("alice", 0, None, 1000).await.unwrap();
        assert_eq!(alice_events.len(), 1);
        assert!(alice_events.iter().all(|e| e.user_id == "alice"));
    }

    // ── ImageStore ────────────────────────────────────────────────────────────

    #[tokio::test]
    async fn missing_hashes_empty_input() {
        let (db, _dir) = setup().await;
        let store = ImageStore::new(&db);
        let missing = store.missing_hashes("u", &[]).await.unwrap();
        assert!(missing.is_empty());
    }

    #[tokio::test]
    async fn missing_hashes_records_and_diff() {
        let (db, _dir) = setup().await;
        let store = ImageStore::new(&db);

        store.record_image("u", "hash1", 1024).await.unwrap();
        let missing = store
            .missing_hashes("u", &["hash1".to_string(), "hash2".to_string()])
            .await
            .unwrap();
        assert_eq!(missing, vec!["hash2".to_string()]);
    }

    #[tokio::test]
    async fn missing_hashes_caps_at_500() {
        let (db, _dir) = setup().await;
        let store = ImageStore::new(&db);
        let hashes: Vec<String> = (0..600).map(|i| format!("{:064}", i)).collect();
        let missing = store.missing_hashes("u", &hashes).await.unwrap();
        assert!(missing.len() <= 500);
    }

    #[tokio::test]
    async fn images_are_isolated_by_user() {
        let (db, _dir) = setup().await;
        let store = ImageStore::new(&db);

        store.record_image("alice", "hash1", 1024).await.unwrap();
        let missing = store.missing_hashes("bob", &["hash1".to_string()]).await.unwrap();
        assert_eq!(missing, vec!["hash1".to_string()]);
    }

    // ── UserStore ─────────────────────────────────────────────────────────────

    #[tokio::test]
    async fn resolve_user_idempotent() {
        let (db, _dir) = setup().await;
        let store = UserStore::new(&db);

        let id1 = store.resolve_user("alice").await.unwrap();
        let id2 = store.resolve_user("alice").await.unwrap();
        assert_eq!(id1, id2);
    }

    #[tokio::test]
    async fn resolve_user_different_nicknames() {
        let (db, _dir) = setup().await;
        let store = UserStore::new(&db);

        let id1 = store.resolve_user("alice").await.unwrap();
        let id2 = store.resolve_user("bob").await.unwrap();
        assert_ne!(id1, id2);
    }
}
