-- Track stored byte size per image for per-user quota enforcement.
-- Existing rows default to 0; new uploads record actual size on insert.
ALTER TABLE cover_images ADD COLUMN size_bytes INTEGER NOT NULL DEFAULT 0;
