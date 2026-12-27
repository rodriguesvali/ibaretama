#!/usr/bin/env bash
# ADR-032 / TEC-22: Consistent encrypted backup for Ibaretama (PostgreSQL pg_dump + images -> Restic).
# Schedule via systemd timer or cron every 6 hours (RPO <= 6h).
# Retention policy: 7 daily, 4 weekly, 12 monthly snapshots.
#
# Required environment variables (supplied via root-only env file, NEVER committed):
#   DATABASE_URL           - PostgreSQL connection URI
#   IMAGE_STORAGE_PATH     - Local persistent directory of product/stand WebP images
#   RESTIC_REPOSITORY      - External offsite Restic repository URI (S3/B2/SFTP/etc.)
#   RESTIC_PASSWORD_FILE   - Path to file containing the Restic encryption passphrase (keep copy offsite!)
#
# Optional:
#   PG_CONTAINER           - Running PostgreSQL 18.7 container name (avoids host pg_dump version mismatch)
set -euo pipefail

: "${DATABASE_URL:?DATABASE_URL is required}"
: "${IMAGE_STORAGE_PATH:?IMAGE_STORAGE_PATH is required}"
: "${RESTIC_REPOSITORY:?RESTIC_REPOSITORY is required}"
: "${RESTIC_PASSWORD_FILE:?RESTIC_PASSWORD_FILE is required}"

command -v restic >/dev/null 2>&1 || { echo "ERROR: restic not found" >&2; exit 1; }

STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
WORK_DIR="$(mktemp -d /tmp/ibaretama-backup.XXXXXX)"
trap 'rm -rf "$WORK_DIR"' EXIT

echo "[backup] Starting consistent PostgreSQL dump at ${STAMP}..."
if [ -n "${PG_CONTAINER:-}" ]; then
  docker exec "$PG_CONTAINER" pg_dump \
    --dbname="$DATABASE_URL" \
    --format=custom \
    --compress=6 \
    --no-owner \
    --no-privileges > "${WORK_DIR}/ibaretama_${STAMP}.dump"
else
  command -v pg_dump >/dev/null 2>&1 || { echo "ERROR: pg_dump not found (or set PG_CONTAINER)" >&2; exit 1; }
  pg_dump \
    --dbname="$DATABASE_URL" \
    --format=custom \
    --compress=6 \
    --no-owner \
    --no-privileges \
    --file="${WORK_DIR}/ibaretama_${STAMP}.dump"
fi

echo "[backup] Archiving persistent image storage (${IMAGE_STORAGE_PATH})..."
if [ -d "$IMAGE_STORAGE_PATH" ]; then
  tar -C "$IMAGE_STORAGE_PATH" -cf "${WORK_DIR}/images_${STAMP}.tar" .
else
  echo "[backup] WARNING: IMAGE_STORAGE_PATH directory does not exist yet; creating empty manifest."
  touch "${WORK_DIR}/images_${STAMP}.empty"
fi

# Generate SHA-256 manifest for integrity verification after restore
(cd "$WORK_DIR" && sha256sum * > SHA256SUMS)

echo "[backup] Uploading encrypted snapshot to external Restic repository..."
restic backup "$WORK_DIR" \
  --tag ibaretama \
  --tag "utc-${STAMP}" \
  --host "${BACKUP_HOST:-ibaretama-vps}"

echo "[backup] Applying ADR-032 retention policy (7 daily, 4 weekly, 12 monthly)..."
restic forget \
  --tag ibaretama \
  --keep-daily 7 \
  --keep-weekly 4 \
  --keep-monthly 12 \
  --prune

echo "[backup] Verifying repository integrity (5% data subset)..."
restic check --read-data-subset=5%

echo "[backup] Completed successfully at $(date -u +%Y-%m-%dT%H:%M:%SZ)."
