# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Commands

```bash
# First-time local setup (creates DB and runs migrations)
make initdb

# Run locally (cargo, not Docker)
cargo run

# Build release binary
make build          # cargo build --release

# After modifying any sqlx::query! macros, regenerate offline query cache
make prepare        # cargo sqlx prepare

# Run tests (11 integration tests, uses temp SQLite files)
cargo test

# Build Docker image (runs prepare first)
make docker

# Deploy/redeploy container (port 5646)
make redeploy
```

### sqlx offline mode

All `sqlx::query!` / `sqlx::query_as!` / `sqlx::query_scalar!` macros are verified at compile time against cached query metadata in `.sqlx/`. **Run `make prepare` after adding or changing any query.** The `.sqlx/` directory is committed.

When adding queries against new tables, first apply migrations to the dev DB:
```bash
DATABASE_URL=sqlite://data/lnt-server.db cargo sqlx migrate run
make prepare
```

**Never edit an already-applied migration file.** Its checksum is stored in the DB; any edit (even whitespace) causes `Error: migration N was previously applied but has been modified`.

## Architecture

Sync backend for the LNT mobile app (a language-learning tool). **Schema-agnostic**: event payloads are opaque JSON blobs the server never inspects. LNT can evolve its data model without server migrations.

### Module layout

```
src/
├── main.rs        — startup, AppState, rate-limiting middleware, GC background task
├── config.rs      — Config::from_env() reads all env vars with defaults
├── error.rs       — AppError (thiserror) implementing IntoResponse; typed HTTP status codes
├── auth.rs        — AuthUser extractor: reads Bearer token, validates against auth_tokens table
├── db/mod.rs      — Database::connect(url, max_connections); sets WAL, busy_timeout, foreign_keys
├── models/mod.rs  — request/response structs; SyncEvent
├── routes/
│   ├── mod.rs     — Router with all route registrations
│   ├── health.rs  — GET /health — pings DB; returns 200 or 500
│   ├── users.rs   — POST /users/resolve — unauthenticated; returns user_id + bearer token
│   ├── events.rs  — POST/GET /users/:user_id/events — authenticated
│   └── images.rs  — POST/GET /users/:user_id/images/… — authenticated; quota + path validation
└── sync/mod.rs    — EventStore, ImageStore (+ GC, quota), AuthStore, UserStore
```

### State & layering

`AppState` (shared via `Arc`) holds `db: Database` and `config: Config`. Route handlers instantiate stores from `&state.db` on each call (zero-cost reference).

```
routes/    — axum handlers; validate, authenticate, delegate, return HTTP responses
sync/      — EventStore, ImageStore, AuthStore, UserStore; all DB queries
db/        — thin wrapper: SqlitePool + sqlx::migrate!
config/    — all env var reading in one place
error/     — AppError with distinct status codes (400, 401, 403, 404, 413, 429, 500, 507)
auth/      — AuthUser extractor (Bearer token → user_id lookup)
```

### Sync model

Core primitive: **append-only event log** (`sync_events` table). Clients push event batches; the server assigns a global monotonic `seq` (SQLite `AUTOINCREMENT`). Reads always filter `WHERE user_id = ? AND seq > ?` so each user only sees their own events.

Event pull is **paginated**: `GET /events?since=<seq>&limit=<n>` (default 1000, server-capped at 1000). Clients loop until `events` is empty.

Event `domain` values:
- `review_log`, `term_status_log` — append-only; client applies with `ConflictAlgorithm.ignore`
- `review_card` — FSRS card state (next_due, card_data); LWW upsert
- `term`, `text`, `collection`, `language` — LWW upserts (payload = full record)
- `cover_image_ref` — announces an image hash the server should expect

### Image sync

Content-addressed by SHA-256 hex hash. Bytes on disk at `{IMAGES_DIR}/{user_id}/{hash}`; `cover_images` table stores `(user_id, hash, size_bytes, created_at)`.

Upload flow: `POST /images/check` with hash list → server returns missing → client uploads each.

**Quota**: total `size_bytes` per user is tracked in the DB. `POST /images/:hash` returns `507 Insufficient Storage` if the upload would exceed `USER_IMAGE_QUOTA_BYTES` (default 500 MB).

**Orphan GC**: background task runs hourly, walks `IMAGES_DIR/*`, removes files with no matching `cover_images` row.

**File ordering invariant**: file is written to disk _before_ the DB row is inserted. If the DB insert fails, the orphaned file is harmless — `missing_hashes()` will return the hash as "missing" and the client re-uploads. The reverse order (DB-first) would leave a DB row pointing to a missing file that `check()` considers present, which is not self-healing.

### Authentication

`POST /users/resolve` is unauthenticated — clients call it to get their bearer token. All other routes require `Authorization: Bearer <token>`.

The `AuthUser` extractor (`src/auth.rs`) reads the header, looks up `auth_tokens`, and returns the associated `user_id`. Handlers then verify `auth.user_id == path_user_id` and return `403 Forbidden` if they differ.

One stable token per user (UNIQUE on `user_id` in `auth_tokens`). Token is a UUID v4 string.

### Rate limiting

Per-IP token bucket via the `governor` crate. Defaults: 10 req/s, burst 30. Configurable via `RATE_LIMIT_PER_SECOND` and `RATE_LIMIT_BURST`. Returns `429 Too Many Requests` with no body.

The server uses `axum::serve(...).into_make_service_with_connect_info::<SocketAddr>()` so the middleware can extract the peer IP.

### SQLite configuration

`Database::connect` sets: `PRAGMA journal_mode=WAL`, `busy_timeout=5s`, `synchronous=NORMAL`, `foreign_keys=ON`. Pool size configurable via `DB_MAX_CONNECTIONS` (default 5).

### Path-traversal hardening

`:user_id` is validated as a UUID and `:hash` as exactly 64 lowercase hex chars before any `images_dir.join(...)` call. Invalid formats return `400 Bad Request`.

## Environment variables

All have sensible defaults; copy `.env.example` to `.env` to customise:

| Variable | Default | Notes |
|---|---|---|
| `DATABASE_URL` | `sqlite://lnt-server.db` | SQLite file path |
| `IMAGES_DIR` | `./data/images` | Cover image directory |
| `BIND_ADDR` | `0.0.0.0:3000` | Listen address |
| `DB_MAX_CONNECTIONS` | `5` | SQLite pool size |
| `IMAGE_MAX_BYTES` | `10485760` | Per-upload size cap (10 MB) |
| `BODY_MAX_BYTES` | `104857600` | Global HTTP body cap (100 MB) |
| `USER_IMAGE_QUOTA_BYTES` | `524288000` | Per-user image storage quota (500 MB) |
| `RATE_LIMIT_PER_SECOND` | `10` | Sustained req/s per IP |
| `RATE_LIMIT_BURST` | `30` | Burst capacity per IP |
| `RUST_LOG` | `lnt-server=debug,tower_http=debug` | Log filter |

## Docker

Multi-stage build: `cargo-chef` for dependency caching, `debian:bookworm-slim` runtime.

- Runs as non-root user `app` (UID 1001) inside the container.
- `make redeploy` passes `--user $(id -u):$(id -g)` so the container process owns the mounted `data/` volume.
- `HEALTHCHECK` hits `GET /api/v1/health` every 30 s (5 s timeout, 3 retries).

## Tests

`cargo test` runs **11 integration tests** in `src/sync/mod.rs` against a temporary SQLite DB:

- **EventStore**: push/pull round-trip, since-cursor, pagination, domain filter, user isolation
- **ImageStore**: empty input, record + diff, per-user isolation, 500-hash cap
- **UserStore**: resolve idempotency, distinct nicknames get distinct IDs

Tests use `tempfile::TempDir` for isolation; each test gets its own fresh DB with full migrations applied.
