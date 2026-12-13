# Multi-stage release build for ARIA Laravel Rust backend (supports amd64 and arm64/aarch64)
FROM rust:1-slim-bookworm AS builder

WORKDIR /build

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    && rm -rf /var/lib/apt/lists/*

COPY Cargo.toml Cargo.lock ./
COPY migrations ./migrations
COPY src ./src

RUN cargo build --release --locked --bin aria-rust --bin migrate

FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home --shell /bin/bash aria

WORKDIR /app
COPY --from=builder /build/target/release/aria-rust /usr/local/bin/aria-rust
COPY --from=builder /build/target/release/migrate /usr/local/bin/aria-migrate
COPY templates ./templates
COPY static ./static

USER aria

ENV APP_HOST=0.0.0.0
ENV APP_PORT=8001

EXPOSE 8001

HEALTHCHECK --interval=30s --timeout=3s --start-period=10s --retries=3 \
  CMD curl -fsS http://127.0.0.1:8001/health/live || exit 1

CMD ["aria-rust"]
