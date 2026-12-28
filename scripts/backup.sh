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
#   BACKUP_STAGING_DIR     - Fixed private staging dir (keeps Restic grouping/parent caching consistent)
set -euo pipefail
umask 077

: "${DATABASE_URL:?DATABASE_URL is required}"
: "${IMAGE_STORAGE_PATH:?IMAGE_STORAGE_PATH is required}"
: "${RESTIC_REPOSITORY:?RESTIC_REPOSITORY is required}"
: "${RESTIC_PASSWORD_FILE:?RESTIC_PASSWORD_FILE is required}"

command -v restic >/dev/null 2>&1 || { echo "ERROR: restic not found" >&2; exit 1; }

STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
WORK_DIR="${BACKUP_STAGING_DIR:-/var/lib/ibaretama/backup-staging}"
mkdir -p "$WORK_DIR"
chmod 700 "$WORK_DIR"

LOCK_FILE="${WORK_DIR}/.backup.lock"
cleanup() {
  rm -f "${WORK_DIR}/ibaretama.dump" "${WORK_DIR}/SHA256SUMS" "${WORK_DIR}/backup.meta" "$LOCK_FILE"
}
trap cleanup EXIT

if ! (set -o noclobber; echo "$$" > "$LOCK_FILE") 2>/dev/null; then
  echo "ERROR: another backup run appears to be active (${LOCK_FILE})" >&2
  exit 1
fi

DUMP_FILE="${WORK_DIR}/ibaretama.dump"

echo "[backup] Starting consistent uncompressed PostgreSQL dump at ${STAMP} (Restic handles compression & dedup)..."
if [ -n "${PG_CONTAINER:-}" ]; then
  # Pass DATABASE_URL via env var (not CLI argv) to avoid leaking credentials in /proc/*/cmdline.
  docker exec -e "PG_DUMP_DSN=${DATABASE_URL}" "$PG_CONTAINER" sh -c \
    'exec pg_dump --dbname="$PG_DUMP_DSN" --format=custom --compress=0 --no-owner --no-privileges' \
    > "$DUMP_FILE"
else
  command -v pg_dump >/dev/null 2>&1 || { echo "ERROR: pg_dump not found (or set PG_CONTAINER)" >&2; exit 1; }
  PG_DUMP_DSN="$DATABASE_URL" sh -c \
    'exec pg_dump --dbname="$PG_DUMP_DSN" --format=custom --compress=0 --no-owner --no-privileges' \
    > "$DUMP_FILE"
fi

echo "timestamp=${STAMP}" > "${WORK_DIR}/backup.meta"

BACKUP_PATHS=("$WORK_DIR")
if [ -d "$IMAGE_STORAGE_PATH" ]; then
  echo "[backup] Including persistent image storage directly (${IMAGE_STORAGE_PATH})..."
  BACKUP_PATHS+=("$IMAGE_STORAGE_PATH")
else
  echo "[backup] WARNING: IMAGE_STORAGE_PATH directory does not exist yet; backing up database only."
fi

# Generate SHA-256 manifest for dump + images integrity verification after restore
(
  cd "$WORK_DIR"
  sha256sum ibaretama.dump backup.meta > SHA256SUMS
)
if [ -d "$IMAGE_STORAGE_PATH" ]; then
  (
    cd "$IMAGE_STORAGE_PATH"
    find . -type f | sort | xargs -r sha256sum >> "${WORK_DIR}/SHA256SUMS"
  )
fi

echo "[backup] Uploading encrypted snapshot to external Restic repository..."
restic backup "${BACKUP_PATHS[@]}" \
  --exclude "$LOCK_FILE" \
  --tag ibaretama \
  --tag "utc-${STAMP}" \
  --host "${BACKUP_HOST:-ibaretama-vps}"

echo "[backup] Applying ADR-032 retention policy (7 daily, 4 weekly, 12 monthly)..."
restic forget \
  --group-by host,tags \
  --tag ibaretama \
  --keep-daily 7 \
  --keep-weekly 4 \
  --keep-monthly 12 \
  --prune

echo "[backup] Verifying repository integrity (5% data subset)..."
restic check --read-data-subset=5%

echo "[backup] Completed successfully at $(date -u +%Y-%m-%dT%H:%M:%SZ)."
