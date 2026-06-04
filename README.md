# lnt-sync

Self-hosted sync server for [LNT (Language Nerd Tools)](https://github.com/VFedyk/lnt).

## Architecture

The server is an **append-only event log** over HTTP. It stores two kinds of data:

| Domain | Strategy | Description |
|---|---|---|
| `review_log` | Append-only | One entry per FSRS review — immutable facts |
| `term_status_log` | Append-only | Term status transitions |
| `term` | Last-write-wins | Term scalar fields (text, translation, romanization…) |
| `text` | Last-write-wins | Text metadata (title, position, status…) |
| `collection` | Last-write-wins | Collection records |
| `language` | Last-write-wins | Language configuration |
| `cover_image_ref` | Content-addressed | Announces a cover image hash to sync |

Payloads are **opaque JSON** — the server never inspects them. All business logic stays in the Flutter app.

## API

```
GET  /api/v1/health
POST /api/v1/users/:user_id/events        — push events from a device
GET  /api/v1/users/:user_id/events?since= — pull events since a seq cursor
POST /api/v1/users/:user_id/images/check  — check which image hashes are missing
POST /api/v1/users/:user_id/images/:hash  — upload image bytes
GET  /api/v1/users/:user_id/images/:hash  — download image bytes
```

### Sync flow

1. Device pushes its pending events (since last successful push) → `POST /events`
2. Server assigns `seq` numbers and stores them
3. Device pulls events from other devices → `GET /events?since=<last_known_seq>`
4. Device applies pulled events to local DB (LWW for upserts, append for logs)
5. Device saves the new `latest_seq` as its cursor for the next pull

### Cover image flow

1. Before pushing a `text` event with a `cover_image` field, device calls `POST /images/check`
2. Server returns which hashes it's missing
3. Device uploads missing images → `POST /images/:hash`
4. Other devices download when they encounter an unknown hash → `GET /images/:hash`

## Running

```bash
cp .env.example .env
cargo run
```

## Docker

```bash
docker build -t lnt-sync .
docker run -p 3000:3000 -v $(pwd)/data:/app/data lnt-sync
```

## What's not implemented yet

- **Authentication** — currently all endpoints are open. Add a bearer token or API key before exposing to the internet.
- **Multi-user isolation** — `user_id` is in the path but not verified. Wire up auth first.
- **Event compaction** — for LWW domains, old events can be pruned once a device has caught up.
- **Push notifications** — devices currently poll; long-polling or SSE would reduce latency.
