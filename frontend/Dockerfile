# ADR-019 / ADR-028 / ADR-030: Angular 22 CSR static build served by Caddy (ZERO Node.js in production; no `latest` tags).
FROM node:24.24.0-alpine AS builder

WORKDIR /app

COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci --ignore-scripts

COPY frontend/ ./
RUN npm run build

FROM caddy:2.10.0-alpine AS runtime

COPY --from=builder /app/dist/ibaretama/browser /srv/www
COPY deploy/Caddyfile /etc/caddy/Caddyfile

EXPOSE 80 443

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD wget -qO- http://127.0.0.1:80/health/live >/dev/null 2>&1 || exit 1
