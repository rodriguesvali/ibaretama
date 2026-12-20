#!/usr/bin/env bash
set -euo pipefail

ANGULAR_CLI_VERSION="22.3.2"

# Garante permissao de escrita nos volumes nomeados de cache do Cargo
if [ -d /usr/local/cargo/registry ] || [ -d /usr/local/cargo/git ]; then
  sudo mkdir -p /usr/local/cargo/registry /usr/local/cargo/git
  sudo chown -R "$(id -un):rustlang" /usr/local/cargo/registry /usr/local/cargo/git
  sudo chmod -R g+w /usr/local/cargo/registry /usr/local/cargo/git
fi

# Instala Angular CLI na versao estavel confirmada se ausente
if ! command -v ng >/dev/null 2>&1; then
  echo "Instalando @angular/cli@${ANGULAR_CLI_VERSION}..."
  npm install -g "@angular/cli@${ANGULAR_CLI_VERSION}"
fi

echo ""
echo "=== Ibaretama Dev Container — Versoes instaladas ==="
rustc --version
cargo --version
cargo clippy --version
rustfmt --version
sqlx --version
cargo llvm-cov --version
cargo audit --version
node --version
npm --version
ng version --minimal 2>/dev/null || ng version | head -n 10
python3 --version
pip3 --version
psql --version
docker --version || true
docker compose version || true

echo ""
echo "=== Verificando conexao com Docker daemon do host ==="
if docker info >/dev/null 2>&1; then
  docker info --format 'Docker daemon: {{.ServerVersion}} ({{.OSType}}/{{.Architecture}})'
else
  echo "Aviso: Docker daemon nao acessivel em /var/run/docker.sock (verifique /tmp/docker-socat.log e DOCKER_SOCK)."
fi

echo ""
echo "=== Verificando conexao com PostgreSQL ==="
if pg_isready -h "${POSTGRES_HOST:-postgres}" -p "${POSTGRES_PORT:-5432}" -U "${POSTGRES_USER:-ibaretama}" -d "${POSTGRES_DB:-ibaretama}"; then
  psql "${DATABASE_URL}" -c "SELECT version(), current_setting('TimeZone') AS timezone;"
else
  echo "Aviso: PostgreSQL ainda nao respondeu em ${POSTGRES_HOST:-postgres}:${POSTGRES_PORT:-5432}."
fi
