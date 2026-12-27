# Runbook de Implantação, Proxy/Cloudflare, Backup e Restauração (`ADR-012`/`016`/`025`/`030`–`032`)

> **REGRA OBRIGATÓRIA (`AGENTS.md` / `FIN-04`):** Não implantar em produção sem cumprimento explícito de todos os gates de [HOMOLOGATION-FIN-04.md](HOMOLOGATION-FIN-04.md) e aprovação manual formal no GitHub Environment `production`.

---

## 1. Arquitetura de Produção (VPS Linux + Docker Compose)

- **Banco de dados:** `postgres:18.7-trixie` com volume persistente `ibaretama-pgdata` (rede interna apenas; porta `5432` **nunca** exposta publicamente).
- **Backend:** imagem GHCR pinada por digest (`backend/Dockerfile`, Rust `1.100.1`, usuário não-root `ibaretama`, migrações SQLx automáticas no startup, `/health/live` e `/health/ready`).
- **Frontend / Proxy:** imagem GHCR pinada por digest (`frontend/Dockerfile`, Caddy `2.10.0` servindo Angular 22 CSR sem runtime Node.js, [deploy/Caddyfile](../deploy/Caddyfile) encaminhando `/api/*`, `/health/*`, `/media/*` e Open Graph `/stands/*`, `/produtos/*` ao Rust sem mascarar erros da API).
- **Edge / TLS (`ADR-031`):** Cloudflare DNS + CDN + TLS **Full (Strict)** até a origem; cache **exclusivamente** para ativos estáticos/públicos (rotas privadas e `/api/*` protegidas com `Cache-Control: no-store`).

---

## 2. Segredos Externos (`ADR-025`)

Nunca versione segredos no repositório. Na VPS, crie o diretório `./secrets/` com permissão `chmod 700 secrets && chmod 600 secrets/*` contendo:

- `secrets/postgres_password.txt`
- `secrets/database_url.txt`
- `secrets/mercadopago_access_token.txt`
- `secrets/mercadopago_webhook_secret.txt`
- `secrets/melhor_envio_client_secret.txt`
- `secrets/smtp_password.txt`

O script [backend/docker-entrypoint.sh](../backend/docker-entrypoint.sh) carrega esses arquivos de `/run/secrets/*` para o ambiente do processo em memória sem logar nenhum valor.

---

## 3. Deploy Versionado por Digest e Rollback (`ADR-016`)

### 3.1 Implantação (somente após aprovação manual no GitHub Actions)

1. Confirme que a CI (`ci.yml`) passou integralmente e que `release.yml` publicou os digests imutáveis (`@sha256:...`) no GHCR.
2. **Antes de qualquer deploy com nova migração:** execute um backup consistente (`./scripts/backup.sh`).
3. Atualize as variáveis `IBARETAMA_BACKEND_IMAGE` e `IBARETAMA_FRONTEND_IMAGE` na VPS com os digests publicados (nunca `latest`).
4. Suba os containers e valide a prontidão:
   ```bash
   docker compose -f compose.prod.yml pull
   docker compose -f compose.prod.yml up -d
   curl -fsS https://SEU-DOMINIO/health/ready
   ```
5. Execute a verificação de consistência diária (`GET /api/v1/admin/operations/consistency-check` como `ADMIN`) e valide o fluxo smoke em navegador real.

### 3.2 Estratégia de Rollback

- **Sem mudança destrutiva de schema (migração aditiva compatível):** aponte `IBARETAMA_BACKEND_IMAGE` e `IBARETAMA_FRONTEND_IMAGE` para o digest anterior conhecido e execute `docker compose -f compose.prod.yml up -d`, validando `/health/ready`.
- **Com mudança incompatível de schema:** não assuma reversibilidade automática de SQLx; restaure o snapshot pré-deploy do banco + volume de imagens conforme seção 4 e **reconcilie pagamentos/etiquetas externas** antes de reabrir vendas (`ADR-032`).

---

## 4. Backup Criptografado (Restic + `pg_dump`) e Teste Mensal de Restauração (`ADR-032`)

### 4.1 Backup periódico (a cada 6 h — RPO ≤ 6 h)

Agende [scripts/backup.sh](../scripts/backup.sh) via `systemd timer` ou `cron` a cada 6 horas:
- Gera `pg_dump --format=custom` consistente (suporta `PG_CONTAINER=<container-postgres-18>` para evitar divergência de versão do cliente no host!).
- Empacota `IMAGE_STORAGE_PATH` com manifesto `SHA256SUMS`.
- Envia snapshot criptografado via Restic para destino externo fora da VPS.
- Aplica retenção `7 diários / 4 semanais / 12 mensais` e executa `restic check --read-data-subset=5%`.
- **Chave de recuperação Restic:** guarde cópia offline/segura separada da VPS.

### 4.2 Drill de Restauração Isolada (RTO alvo ≤ 2 h)

Execute mensalmente em ambiente isolado usando [scripts/test-restore.sh](../scripts/test-restore.sh):

```bash
PG_CONTAINER=ibaretama-postgres-1 DATABASE_URL="postgres://..." ./scripts/test-restore.sh
```

#### Evidência real medida na Onda 6 (PostgreSQL `18.7-trixie`, 27/12/2026)

Execução real de `PG_CONTAINER=ibaretama_devcontainer-postgres-1 ./scripts/test-restore.sh` contra o banco PostgreSQL `18.7-trixie` com todas as 9 migrações SQLx (`0001`–`0009`):
- **Dump custom gerado:** `181.618 bytes`
- **Tabelas públicas restauradas em banco isolado:** `48`
- **Migrações SQLx verificadas (`success = TRUE`):** `9`
- **Violações de invariante de estoque (`inventories`):** `0`
- **RTO medido ponta a ponta (dump + create + restore + verificação):** **`1 s`** (alvo `ADR-032`: `≤ 7200 s`)
- *Nota honesta:* este teste comprovou `pg_dump`/`pg_restore` em PostgreSQL `18.7` local; o teste completo com **destino externo Restic + restauração de volume de imagens + reconciliação pós-restore** permanece como gate obrigatório de `FIN-04` na VPS de homologação/produção.

---

## 5. Monitoramento Enxuto (`ADR-017` / `DAT-07`)

Monitorar continuamente:
1. `/health/live` e `/health/ready` (alerta imediato em falha consecutiva).
2. Espaço em disco da VPS (`80%` alerta, `90%` crítico).
3. Idade do último backup Restic bem-sucedido (alerta se `> 6 h`).
4. Relatório `GET /api/v1/admin/operations/consistency-check` (`stale_uncertain_reservations_over_60m_count`, `failed_final_email_outbox_count`, `healthy`).
