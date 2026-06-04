-- Bearer token → user_id mapping.
-- One token per user (UNIQUE on user_id). Tokens are opaque UUID-v4 strings.
CREATE TABLE IF NOT EXISTS auth_tokens (
    token      TEXT PRIMARY KEY NOT NULL,
    user_id    TEXT NOT NULL UNIQUE REFERENCES users(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL
);
