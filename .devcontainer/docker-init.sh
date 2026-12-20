#!/usr/bin/env bash
set -euo pipefail

HOST_SOCK="/var/run/docker-host.sock"
TARGET_SOCK="/var/run/docker.sock"

if [ -S "${HOST_SOCK}" ] && [ "$(id -u)" -eq 0 ]; then
  rm -f "${TARGET_SOCK}"
  nohup socat \
    "UNIX-LISTEN:${TARGET_SOCK},fork,mode=660,user=vscode,group=docker" \
    "UNIX-CONNECT:${HOST_SOCK}" \
    >/tmp/docker-socat.log 2>&1 &

  for _ in $(seq 1 20); do
    [ -S "${TARGET_SOCK}" ] && break
    sleep 0.1
  done
fi

exec "$@"
