# Lista de Tarefas — Onda 6: Hardening, Acessibilidade/E2E, Produção, Backup/Restore, Carga e Prontidão `FIN-04`

Plano de referência: [tasks/onda-6-plan.md](file:///workspaces/ibaretama/tasks/onda-6-plan.md)

---

# PR 6A — Hardening HTTP, Rate Limits, Consistência Diária e Exportação LGPD (`feature/onda-6a-hardening-seguranca-consistencia`)

## Task 1: Middleware de Security Headers + CSP GIS + HSTS condicional + Rate Limits (`DAT-05`)
- [x] Adicionar middleware `security_headers` em `backend/src/shared/security.rs` (CSP GIS, `X-Content-Type-Options`, `X-Frame-Options`, `Referrer-Policy`, `Permissions-Policy`, HSTS somente quando `cookie_secure`).
- [x] Adicionar rate limit global de leitura (`60/min/IP`) e mutação (`30/min/sessão-ou-IP`) sem bloquear `/health/*` e retornando `429` + `Retry-After`.

## Task 2: Consistência Diária `ADMIN`-only (`DAT-04`), Exportação LGPD (`DAT-06`) e Testes
- [x] Expor `GET /api/v1/admin/operations/consistency-check` (`ADMIN`-only) verificando invariantes de estoque, pagamentos aplicados, expedições sem saída física, reservas incertas >60 min e outbox `FAILED_FINAL` sem mutação silenciosa.
- [x] Expor `GET /api/v1/me/privacy/export` (titular autenticado, `no-store`, dados minimizados sem segredos/custos).
- [x] Documentar no OpenAPI 3.1 e validar em `backend/tests/security_hardening_and_consistency.rs` (incluindo medição local de latência `DAT-07`).

---

# PR 6B — UX Final, Offline Honesto, Páginas Institucionais/LGPD, Acessibilidade e Playwright E2E (`feature/onda-6b-ux-acessibilidade-institucional-e2e`)

## Task 3: Estado Offline Honesto (`UX-06`) e Páginas Institucionais/LGPD (`LOG-08`/`LOG-10`/`DAT-06`)
- [x] Criar `NetworkStatusService` e banner offline em `StorefrontLayout` e `AdminLayout`.
- [x] Criar rotas `/politica-devolucao`, `/privacidade` (com botão de download JSON LGPD quando autenticado) e `/ajuda-acesso` (integrada a `POST /api/v1/public/support/access-help`) com links no rodapé.

## Task 4: Polimento WCAG 2.2 AA (`UX-05`), Vitest e Suíte E2E Playwright (`ADR-018`)
- [x] Adicionar `network-and-legal-pages.spec.ts` no Vitest.
- [x] Configurar `frontend/playwright.config.ts` e `frontend/e2e/critical-flows.spec.ts` (360 px mobile + desktop, navegação teclado/landmarks, vitrine/carrinho/ajuda-acesso/offline).

---

# PR 6C — Docker Pinado, Caddyfile CSR+OG, `compose.prod.yml`, Backup/Restore Real, k6 e CI/CD GHCR (`feature/onda-6c-infra-docker-caddy-backup-k6-cicd`)

## Task 5: Containers de Produção, Caddy e Compose Secrets (`ADR-012`/`017`/`025`/`028`/`030`)
- [x] Criar `backend/Dockerfile`, `frontend/Dockerfile` (Caddy sem Node.js), `deploy/Caddyfile` e `compose.prod.yml` com secrets externos, healthchecks e rotação de logs JSON.

## Task 6: Backup/Restore (`ADR-032`), Carga k6 (`DAT-07`) e Release Workflow GHCR (`ADR-016`)
- [x] Criar `scripts/backup.sh` (pg_dump + imagens + Restic 7d/4w/12m) e `scripts/test-restore.sh`.
- [x] Executar `scripts/test-restore.sh` contra PostgreSQL `18.7` real e registrar evidência medida de RTO e integridade.
- [x] Criar `tests/load/k6-baseline.js` e `.github/workflows/release.yml` (GHCR digest + deploy manual em `environment: production`).

---

# PR 6D — Runbooks, Dossiê de Homologação `FIN-04` e Atualização Honesta da Documentação (`feature/onda-6d-runbooks-homologacao-fin04-docs`)

## Task 7: Documentação Operacional, Privacidade e Gates `FIN-04`
- [x] Criar `docs/PRIVACY-AND-RETENTION.md`, `docs/RUNBOOK-DEPLOY-BACKUP.md` e `docs/HOMOLOGATION-FIN-04.md`.
- [x] Atualizar `docs/BACKLOG.md`, `tasks/onda-6-todo.md` e `README.md` com resultados reais e pendências honestas de `FIN-04`.
