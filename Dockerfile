# ── Chef stage (installs cargo-chef once, cached) ────────────────────────────
FROM rust:1.95-slim AS chef
RUN cargo install cargo-chef --locked
WORKDIR /app

# ── Planner: derive recipe.json from Cargo.toml/Cargo.lock only ──────────────
FROM chef AS planner
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo chef prepare --recipe-path recipe.json

# ── Builder ───────────────────────────────────────────────────────────────────
FROM chef AS builder

# Cook dependencies — this layer is cached until Cargo.toml/Cargo.lock changes
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json

# Build the project — only reruns when src/ or .sqlx/ changes
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY migrations ./migrations
COPY .sqlx ./.sqlx
ENV SQLX_OFFLINE=true
RUN cargo build --release

# ── Runtime stage ─────────────────────────────────────────────────────────────
FROM debian:bookworm-slim

RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl \
 && rm -rf /var/lib/apt/lists/*

# Run as a non-root user for defence-in-depth.
RUN useradd -u 1001 -m app
USER app

WORKDIR /app
COPY --from=builder /app/target/release/lnt-server ./lnt-server
COPY --from=builder /app/migrations ./migrations

VOLUME /app/data
ENV DATABASE_URL=sqlite:///app/data/lnt_server.db
ENV IMAGES_DIR=/app/data/images
ENV BIND_ADDR=0.0.0.0:3000

EXPOSE 3000

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -sf http://localhost:3000/api/v1/health || exit 1

CMD ["./lnt-server"]
