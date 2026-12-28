#!/bin/sh
# ADR-028 (C15): Atomically publish the active release's Angular index.html into the
# shared runtime volume before Caddy begins serving traffic, keeping Open Graph shells
# in sync even across independent frontend/backend deploys or rollbacks.
set -eu

if [ -n "${STOREFRONT_SHELL_DEST:-}" ] && [ -f /srv/www/index.html ]; then
  dest_dir="$(dirname "$STOREFRONT_SHELL_DEST")"
  mkdir -p "$dest_dir"
  tmp_file="${STOREFRONT_SHELL_DEST}.tmp"
  cp /srv/www/index.html "$tmp_file"
  chmod 644 "$tmp_file"
  mv -f "$tmp_file" "$STOREFRONT_SHELL_DEST"
fi

exec caddy run --config /etc/caddy/Caddyfile --adapter caddyfile
