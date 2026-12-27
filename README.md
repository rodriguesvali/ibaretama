# Ibaretama

E-commerce de loja única especializado na comercialização de suculentas avulsas (`STANDARD` / `UNIQUE`) e `KIT`s, com envio exclusivamente em raiz nua. O canal Jardim das Suculentas da Cida do Vale é o principal meio de divulgação.

## Documentação

- [Produto e regras de negócio](docs/PRODUCT.md): visão, requisitos e critérios de aceitação.
- [Arquitetura e integrações](docs/ARCHITECTURE.md): decisões técnicas (ADR-001 a ADR-032), segurança e contratos de integração.
- [Backlog e pendências](docs/BACKLOG.md): sequência de entregas e validações.
- [Runbook de Deploy e Backup](docs/RUNBOOK-DEPLOY-BACKUP.md): produção VPS, Docker Compose Secrets, Caddy/Cloudflare, rollback e restauração Restic/`pg_dump`.
- [Privacidade e Retenção (LGPD)](docs/PRIVACY-AND-RETENTION.md): mapa de dados, prazos e exportação do titular (`DAT-06`).
- [Dossiê de Homologação (`FIN-04`)](docs/HOMOLOGATION-FIN-04.md): evidências automatizadas e gates externos obrigatórios antes de produção.
- [AGENTS.md](AGENTS.md): instruções normativas para desenvolvimento.

## Estado atual

- **Ondas 0 a 6 implementadas e verificadas por CI automatizada:** backend Rust `1.100.1` / Axum / SQLx / PostgreSQL `18.7` (131 testes passando, `clippy`/`fmt`/`cargo audit` limpos), frontend Angular `22.3` / Material / Tailwind / CSR (31 testes Vitest passando, build de produção e `npm audit` limpos), containers Docker pinados, Caddyfile CSR+OG, `compose.prod.yml`, scripts de backup/restore (drill real `pg_dump`/`pg_restore` verificado em PostgreSQL `18.7`), suíte Playwright E2E, script k6 e workflow GHCR com deploy manual.
- **Produção ainda bloqueada por gates `FIN-04`:** homologação externa com contas reais (Mercado Pago, Melhor Envio etiquetas/rastreio, Gmail SMTP, WebView móvel), parecer fiscal/IMA/MAPA/CDC, provisionamento de VPS/Cloudflare/Restic externo e aprovação manual do release piloto seguem pendentes conforme [docs/HOMOLOGATION-FIN-04.md](docs/HOMOLOGATION-FIN-04.md).

## Escopo negativo

Não é marketplace nem SaaS multitenant. Não há gestão de múltiplos lojistas, comissões de marketplace, PWA, cupons ou IA em produção (`DOM-11` pós-MVP).

## Ambiente de desenvolvimento (Dev Container)

O ambiente reproduzível está configurado em [`.devcontainer/devcontainer.json`](.devcontainer/devcontainer.json) com Rust (`rust-toolchain.toml`), Node.js (`.nvmrc`), Python (`.python-version`), `sqlx-cli`, `cargo-audit`, Angular CLI e PostgreSQL `18.7` via [`.devcontainer/docker-compose.yml`](.devcontainer/docker-compose.yml).

1. Abra o repositório em uma IDE compatível com Dev Containers (*Reopen in Container*).
2. Copie [`.env.example`](.env.example) para `.env` e preencha apenas credenciais locais de desenvolvimento (nunca versione `.env` nem `secrets/`).
3. Para validar localmente:
   - Backend: `cd backend && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --locked && cargo audit`
   - Frontend: `cd frontend && npm run build && npm test -- --watch=false && npm audit --audit-level=critical`
   - Drill isolado de restore: `PG_CONTAINER=ibaretama_devcontainer-postgres-1 DATABASE_URL=<url> ./scripts/test-restore.sh`
