#!/usr/bin/env bash
# ADR-032 / DAT-07: Isolated PostgreSQL backup & restore drill with measured RTO and invariant verification.
# Proves a fresh pg_dump (or Restic snapshot when RESTIC_REPOSITORY + RESTIC_PASSWORD_FILE are set)
# can be restored into an isolated temporary database without errors, preserving schema migrations
# and DOM-07/LOG-06 inventory invariants, then cleans up safely.
#
# Usage:
#   DATABASE_URL=postgres://user:pass@host:5432/ibaretama ./scripts/test-restore.sh
#   PG_CONTAINER=ibaretama_devcontainer-postgres-1 DATABASE_URL=... ./scripts/test-restore.sh
#
# Optional Restic drill mode:
#   RESTIC_REPOSITORY=... RESTIC_PASSWORD_FILE=... RESTIC_SNAPSHOT_ID=latest ./scripts/test-restore.sh
set -euo pipefail
umask 077

: "${DATABASE_URL:?DATABASE_URL is required}"

run_pg_dump_to_file() {
  local dest="$1"
  if [ -n "${PG_CONTAINER:-}" ]; then
    # Pass DSN via env var (not argv) to avoid leaking credentials in /proc/*/cmdline.
    docker exec -e "PG_DUMP_DSN=${DATABASE_URL}" "$PG_CONTAINER" sh -c \
      'exec pg_dump --dbname="$PG_DUMP_DSN" --format=custom --no-owner --no-privileges' > "$dest"
  else
    PG_DUMP_DSN="$DATABASE_URL" sh -c \
      'exec pg_dump --dbname="$PG_DUMP_DSN" --format=custom --no-owner --no-privileges' > "$dest"
  fi
}

run_pg_restore_from_file() {
  local target_uri="$1"
  local src="$2"
  if [ -n "${PG_CONTAINER:-}" ]; then
    docker exec -i -e "PG_RESTORE_DSN=${target_uri}" "$PG_CONTAINER" sh -c \
      'exec pg_restore --dbname="$PG_RESTORE_DSN" --no-owner --no-privileges --exit-on-error' < "$src"
  else
    PG_RESTORE_DSN="$target_uri" sh -c \
      'exec pg_restore --dbname="$PG_RESTORE_DSN" --no-owner --no-privileges --exit-on-error' < "$src"
  fi
}

run_psql_cmd() {
  local uri="$1"
  shift
  if [ -n "${PG_CONTAINER:-}" ]; then
    docker exec -e "PG_QUERY_DSN=${uri}" "$PG_CONTAINER" sh -c \
      'dsn="$PG_QUERY_DSN"; exec psql "$dsn" "$@"' sh "$@"
  else
    PG_QUERY_DSN="$uri" sh -c \
      'dsn="$PG_QUERY_DSN"; exec psql "$dsn" "$@"' sh "$@"
  fi
}

# Derive admin maintenance DB URI (replace database name with 'postgres')
BASE_URI="${DATABASE_URL%/*}"
RESTORE_DB="ibaretama_restore_drill_$(date -u +%Y%m%d%H%M%S)_$$"
RESTORE_URI="${BASE_URI}/${RESTORE_DB}"
ADMIN_URI="${BASE_URI}/postgres"

WORK_DIR="$(mktemp -d /tmp/ibaretama-restore-drill.XXXXXX)"
DUMP_FILE="${WORK_DIR}/drill.dump"

cleanup() {
  run_psql_cmd "$ADMIN_URI" -v ON_ERROR_STOP=1 -c "DROP DATABASE IF EXISTS \"${RESTORE_DB}\" WITH (FORCE);" >/dev/null 2>&1 || true
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

START_EPOCH="$(date +%s)"

if [ -n "${RESTIC_REPOSITORY:-}" ]; then
  : "${RESTIC_PASSWORD_FILE:?RESTIC_PASSWORD_FILE is required when RESTIC_REPOSITORY is set}"
  command -v restic >/dev/null 2>&1 || { echo "ERROR: restic not found" >&2; exit 1; }
  SNAPSHOT_ID="${RESTIC_SNAPSHOT_ID:-latest}"
  RESTIC_OUT="${WORK_DIR}/restic-restore"
  mkdir -p "$RESTIC_OUT"
  echo "[restore-drill] 1/4 Restoring encrypted Restic snapshot (${SNAPSHOT_ID})..."
  restic restore "$SNAPSHOT_ID" --target "$RESTIC_OUT" --tag ibaretama
  FOUND_DUMP="$(find "$RESTIC_OUT" -type f -name 'ibaretama*.dump' | head -n 1)"
  if [ -z "$FOUND_DUMP" ]; then
    echo "ERROR: no ibaretama*.dump found in Restic snapshot ${SNAPSHOT_ID}" >&2
    exit 1
  fi
  cp "$FOUND_DUMP" "$DUMP_FILE"
  FOUND_SUMS="$(find "$RESTIC_OUT" -type f -name 'SHA256SUMS' | head -n 1)"
  if [ -n "$FOUND_SUMS" ]; then
    echo "[restore-drill] Verifying dump checksum against SHA256SUMS..."
    DUMP_DIR="$(dirname "$FOUND_DUMP")"
    DUMP_BASENAME="$(basename "$FOUND_DUMP")"
    EXPECTED_HASH="$(grep -E "[[:space:]](\./)?${DUMP_BASENAME}$" "$FOUND_SUMS" | awk '{print $1}' | head -n 1)"
    if [ -n "$EXPECTED_HASH" ]; then
      ACTUAL_HASH="$(sha256sum "${DUMP_DIR}/${DUMP_BASENAME}" | awk '{print $1}')"
      if [ "$ACTUAL_HASH" != "$EXPECTED_HASH" ]; then
        echo "ERROR: SHA-256 mismatch for restored dump!" >&2
        exit 1
      fi
    fi
  fi
else
  echo "[restore-drill] 1/4 Creating consistent pg_dump from source database..."
  run_pg_dump_to_file "$DUMP_FILE"
fi

DUMP_BYTES="$(wc -c < "$DUMP_FILE")"
echo "[restore-drill] Dump ready (${DUMP_BYTES} bytes)."
if [ "$DUMP_BYTES" -le 0 ]; then
  echo "ERROR: dump file is empty!" >&2
  exit 1
fi

echo "[restore-drill] 2/4 Creating isolated target database ${RESTORE_DB}..."
run_psql_cmd "$ADMIN_URI" -v ON_ERROR_STOP=1 -c "CREATE DATABASE \"${RESTORE_DB}\";" >/dev/null

echo "[restore-drill] 3/4 Running pg_restore into isolated database..."
run_pg_restore_from_file "$RESTORE_URI" "$DUMP_FILE"

echo "[restore-drill] 4/4 Verifying schema migrations and inventory/financial invariants..."
MIGRATION_COUNT="$(run_psql_cmd "$RESTORE_URI" -v ON_ERROR_STOP=1 -tAc "SELECT COUNT(*) FROM _sqlx_migrations WHERE success = TRUE;")"
INVALID_INV="$(run_psql_cmd "$RESTORE_URI" -v ON_ERROR_STOP=1 -tAc "SELECT COUNT(*) FROM inventories WHERE physical_qty < 0 OR reserved_qty < 0 OR sold_qty < 0 OR reserved_deficit_qty < 0 OR sold_deficit_qty < 0 OR physical_qty < (reserved_qty + sold_qty);")"
TABLE_COUNT="$(run_psql_cmd "$RESTORE_URI" -v ON_ERROR_STOP=1 -tAc "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public';")"

END_EPOCH="$(date +%s)"
ELAPSED_SEC=$((END_EPOCH - START_EPOCH))

echo "[restore-drill] Results:"
echo "  - Public tables restored: ${TABLE_COUNT}"
echo "  - Applied SQLx migrations verified: ${MIGRATION_COUNT}"
echo "  - Inventory balance violations: ${INVALID_INV}"
echo "  - Measured end-to-end dump+restore RTO: ${ELAPSED_SEC}s (target ADR-032: <= 7200s)"

if ! [[ "$TABLE_COUNT" =~ ^[0-9]+$ ]] || [ "$TABLE_COUNT" -le 0 ]; then
  echo "ERROR: restored database has no public tables (${TABLE_COUNT})!" >&2
  exit 1
fi

if ! [[ "$MIGRATION_COUNT" =~ ^[0-9]+$ ]] || [ "$MIGRATION_COUNT" -le 0 ]; then
  echo "ERROR: restored database has no verified SQLx migrations (${MIGRATION_COUNT})!" >&2
  exit 1
fi

if [ "$INVALID_INV" != "0" ]; then
  echo "ERROR: restored database failed inventory invariant check (violations=${INVALID_INV})!" >&2
  exit 1
fi

echo "[restore-drill] SUCCESS — isolated restore verified cleanly."
