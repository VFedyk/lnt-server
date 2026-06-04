-- sync_events: the append-only event log.
--
-- `seq` is a server-assigned monotonic integer (SQLite AUTOINCREMENT guarantees
-- it never reuses a value, even after deletes).
--
-- `domain` is one of:
--   review_log | term_status_log     <- append-only events (never updated)
--   term | text | collection | language  <- LWW upserts (payload = full record)
--   cover_image_ref                  <- announces a hash the server should expect
--
-- `payload` is opaque JSON stored verbatim. The server never inspects it.
CREATE TABLE IF NOT EXISTS sync_events (
    seq        INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL,
    user_id    TEXT    NOT NULL,
    device_id  TEXT    NOT NULL,
    domain     TEXT    NOT NULL,
    entity_id  TEXT    NOT NULL,  -- matches LNT's UUID PKs
    payload    TEXT    NOT NULL,  -- JSON
    client_ts  TEXT    NOT NULL,  -- ISO-8601, client wall clock (informational)
    server_ts  TEXT    NOT NULL   -- ISO-8601, server ingestion time
);

CREATE INDEX IF NOT EXISTS idx_events_user_seq    ON sync_events (user_id, seq);
CREATE INDEX IF NOT EXISTS idx_events_user_domain ON sync_events (user_id, domain, seq);
CREATE INDEX IF NOT EXISTS idx_events_entity      ON sync_events (user_id, entity_id);

-- cover_images: content-addressed binary store for book cover images.
-- Keyed by (user_id, SHA-256 hex hash). Immutable once written.
CREATE TABLE IF NOT EXISTS cover_images (
    user_id    TEXT NOT NULL,
    hash       TEXT NOT NULL,    -- SHA-256 hex of the image bytes
    data       BLOB NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (user_id, hash)
);
