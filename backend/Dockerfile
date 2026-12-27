# ADR-016 / ADR-021: Multi-stage pinned production build for Ibaretama Rust backend (no `latest` tags).
FROM node:24.14.0-alpine AS storefront
WORKDIR /app
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci --ignore-scripts
COPY frontend/ ./
RUN npm run build

FROM rust:1.100.1-slim-trixie AS builder

WORKDIR /app

# Copy manifests first for layer caching
COPY backend/Cargo.toml backend/Cargo.lock backend/build.rs ./
COPY backend/migrations ./migrations
COPY backend/src ./src

COPY --from=storefront /app/dist/ibaretama/browser/index.html /app/storefront-index.html
RUN IBAR_ANGULAR_INDEX=/app/storefront-index.html cargo build --release --locked --bins

FROM debian:trixie-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system ibaretama \
    && useradd --system --gid ibaretama --home-dir /app --shell /usr/sbin/nologin ibaretama \
    && mkdir -p /app /var/lib/ibaretama/images \
    && chown -R ibaretama:ibaretama /app /var/lib/ibaretama

WORKDIR /app

COPY --from=builder /app/target/release/ibaretama /usr/local/bin/ibaretama
COPY --from=builder /app/target/release/bootstrap-admin /usr/local/bin/bootstrap-admin
COPY backend/docker-entrypoint.sh /usr/local/bin/docker-entrypoint.sh
RUN chmod +x /usr/local/bin/docker-entrypoint.sh

USER ibaretama

ENV APP_ENV=production \
    APP_HOST=0.0.0.0 \
    APP_PORT=8080 \
    IMAGE_STORAGE_PATH=/var/lib/ibaretama/images \
    RUST_LOG=info,ibaretama=info

EXPOSE 8080

HEALTHCHECK --interval=30s --timeout=5s --start-period=15s --retries=3 \
  CMD curl -fsS http://127.0.0.1:8080/health/live || exit 1

ENTRYPOINT ["/usr/local/bin/docker-entrypoint.sh"]
CMD ["/usr/local/bin/ibaretama"]
