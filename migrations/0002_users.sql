CREATE TABLE IF NOT EXISTS users (
    id       TEXT PRIMARY KEY NOT NULL,
    nickname TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL
);
