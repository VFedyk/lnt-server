-- Move image bytes to filesystem; keep metadata (user_id, hash, created_at) in DB.
-- Existing BLOB data is intentionally discarded — clients will re-upload on next sync.
CREATE TABLE IF NOT EXISTS cover_images_new (
    user_id    TEXT NOT NULL,
    hash       TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (user_id, hash)
);

INSERT OR IGNORE INTO cover_images_new (user_id, hash, created_at)
    SELECT user_id, hash, created_at FROM cover_images;

DROP TABLE cover_images;
ALTER TABLE cover_images_new RENAME TO cover_images;
