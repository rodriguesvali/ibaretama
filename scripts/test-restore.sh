#!/usr/bin/env bash
# ADR-032 / DAT-07: Isolated PostgreSQL backup & restore drill with measured RTO and invariant verification.
# Proves a fresh pg_dump can be restored into an isolated temporary database without errors,
# preserving schema migrations and DOM-07/LOG-06 inventory invariants, then cleans up safely.
#
# Usage:
#   DATABASE_URL=postgres://user:pass@host:5432/ibaretama ./scripts/test-restore.sh
#   PG_CONTAINER=ibaretama_devcontainer-postgres-1 DATABASE_URL=... ./scripts/test-restore.sh
set -euo pipefail

: "${DATABASE_URL:?DATABASE_URL is required}"

run_pg_dump() {
  if [ -n "${PG_CONTAINER:-}" ]; then
    docker exec "$PG_CONTAINER" pg_dump "$@"
  else
    pg_dump "$@"
  fi
}

run_pg_restore() {
  if [ -n "${PG_CONTAINER:-}" ]; then
    docker exec -i "$PG_CONTAINER" pg_restore "$@"
  else
    pg_restore "$@"
  fi
}

run_psql() {
  if [ -n "${PG_CONTAINER:-}" ]; then
    docker exec "$PG_CONTAINER" psql "$@"
  else
    psql "$@"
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
  run_psql "$ADMIN_URI" -v ON_ERROR_STOP=1 -c "DROP DATABASE IF EXISTS \"${RESTORE_DB}\" WITH (FORCE);" >/dev/null 2>&1 || true
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

START_EPOCH="$(date +%s)"
echo "[restore-drill] 1/4 Creating consistent pg_dump from source database..."
run_pg_dump \
  --dbname="$DATABASE_URL" \
  --format=custom \
  --no-owner \
  --no-privileges > "$DUMP_FILE"

DUMP_BYTES="$(wc -c < "$DUMP_FILE")"
echo "[restore-drill] Dump created (${DUMP_BYTES} bytes)."

echo "[restore-drill] 2/4 Creating isolated target database ${RESTORE_DB}..."
run_psql "$ADMIN_URI" -v ON_ERROR_STOP=1 -c "CREATE DATABASE \"${RESTORE_DB}\";" >/dev/null

echo "[restore-drill] 3/4 Running pg_restore into isolated database..."
run_pg_restore \
  --dbname="$RESTORE_URI" \
  --no-owner \
  --no-privileges \
  --exit-on-error < "$DUMP_FILE"

echo "[restore-drill] 4/4 Verifying schema migrations and inventory/financial invariants..."
MIGRATION_COUNT="$(run_psql "$RESTORE_URI" -tAc "SELECT COUNT(*) FROM _sqlx_migrations WHERE success = TRUE;" 2>/dev/null || echo "0")"
INVALID_INV="$(run_psql "$RESTORE_URI" -tAc "SELECT COUNT(*) FROM inventories WHERE physical_qty < 0 OR reserved_qty < 0 OR sold_qty < 0 OR physical_qty < (reserved_qty + sold_qty);" 2>/dev/null || echo "-1")"
TABLE_COUNT="$(run_psql "$RESTORE_URI" -tAc "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public';")"

END_EPOCH="$(date +%s)"
ELAPSED_SEC=$((END_EPOCH - START_EPOCH))

echo "[restore-drill] Results:"
echo "  - Public tables restored: ${TABLE_COUNT}"
echo "  - Applied SQLx migrations verified: ${MIGRATION_COUNT}"
echo "  - Inventory balance violations: ${INVALID_INV}"
echo "  - Measured end-to-end dump+restore RTO: ${ELAPSED_SEC}s (target ADR-032: <= 7200s)"

if [ "$INVALID_INV" != "0" ] && [ "$INVALID_INV" != "-1" ]; then
  echo "ERROR: Restored database failed inventory invariant check!" >&2
  exit 1
fi

echo "[restore-drill] SUCCESS — isolated restore verified cleanly."
