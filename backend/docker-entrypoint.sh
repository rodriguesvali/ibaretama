#!/bin/sh
# ADR-025 / TEC-26: Load Docker Compose Secrets from /run/secrets/* into environment
# without printing or logging any secret value.
set -eu

load_secret() {
  var_name="$1"
  secret_file="/run/secrets/$2"
  if [ -f "$secret_file" ]; then
    value="$(tr -d '\r\n' < "$secret_file")"
    export "$var_name=$value"
  fi
}

load_secret "DATABASE_URL" "database_url"
load_secret "MERCADOPAGO_ACCESS_TOKEN" "mercadopago_access_token"
load_secret "MERCADOPAGO_WEBHOOK_SECRET" "mercadopago_webhook_secret"
load_secret "MELHOR_ENVIO_CLIENT_SECRET" "melhor_envio_client_secret"
load_secret "SMTP_PASSWORD" "smtp_password"

exec "$@"
