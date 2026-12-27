# Plano de Implementação — Onda 6: Hardening, Acessibilidade/E2E, Infraestrutura de Produção, Backup/Restore, Carga e Prontidão `FIN-04`

Decisão arquitetural tomada via JEV (`four_prs_6a_6b_6c_6d`, todos os 3 requisitos suportados sem contradições) seguindo `ADR-012`, `ADR-016`–`018`, `ADR-025`–`032`, `DAT-04`–`08`, `UX-05`/`06` e `FIN-01`–`04`.

## Premissas e Limites Honestos

1. **Separar prontidão de código/automação de homologação externa (`FIN-04`):** código, hardening HTTP, testes automatizados (Rust/PostgreSQL `18.7`, Vitest, Playwright), imagens Docker pinadas, Caddyfile, scripts de backup/restore (com execução real local de `pg_dump`/`pg_restore`), script k6 e runbooks são entregues e evidenciados na Onda 6. Homologação com contas/fornecedores reais (Melhor Envio etiquetas, Mercado Pago sandbox/produção, Gmail SMTP, IMA/MAPA/fiscal, VPS/domínio/Cloudflare) permanece explicitamente aberta até cumprimento de `FIN-04`.
2. **Sem `latest` em produção e sem deploy automático (`ADR-016` / `ADR-021`):** imagens Docker multi-stage com tags fixas, execução não-root, secrets externos (`compose.prod.yml`), workflow GHCR por digest e aprovação manual obrigatória (`environment: production`).
3. **Sem PWA nem analytics de terceiros (`ADR-029` / `DAT-06`):** estado offline tratado honestamente via eventos de conectividade do navegador (nunca simulando sucesso); privacidade minimizada com exportação do titular (`GET /api/v1/me/privacy/export`).

---

## Divisão em 4 PRs Verticais

| PR | Branch | Escopo |
|---|---|---|
| **6A** | `feature/onda-6a-hardening-seguranca-consistencia` | Headers de segurança HTTP + CSP compatível com GIS + HSTS condicional (`DAT-05`), rate limit de leitura/mutação por IP/sessão, verificação de consistência diária `ADMIN`-only (`DAT-04`), exportação LGPD do titular (`DAT-06`) e suíte `security_hardening_and_consistency.rs` |
| **6B** | `feature/onda-6b-ux-acessibilidade-institucional-e2e` | Banner honesto offline (`UX-06`), páginas públicas `/politica-devolucao`, `/privacidade` (com exportação LGPD autenticada) e `/ajuda-acesso` (`LOG-08`/`LOG-10`/`DAT-06`), polimento WCAG 2.2 AA (`UX-05`), Vitest e suíte Playwright E2E crítica (`ADR-018`) |
| **6C** | `feature/onda-6c-infra-docker-caddy-backup-k6-cicd` | `backend/Dockerfile`, `frontend/Dockerfile` (CSR + Caddy sem Node.js), `deploy/Caddyfile` (`ADR-028`/`030`), `compose.prod.yml` (`ADR-025`/`017`), `scripts/backup.sh` + `scripts/test-restore.sh` (executado em PostgreSQL `18.7` real com RTO medido), `tests/load/k6-baseline.js` (`DAT-07`) e `.github/workflows/release.yml` (GHCR digest + aprovação manual) |
| **6D** | `feature/onda-6d-runbooks-homologacao-fin04-docs` | `docs/PRIVACY-AND-RETENTION.md` (`DAT-06`), `docs/RUNBOOK-DEPLOY-BACKUP.md` (`ADR-016`/`032`), `docs/HOMOLOGATION-FIN-04.md` (`FIN-02`/`03`/`04`), atualização honesta de `docs/BACKLOG.md`, `tasks/onda-6-todo.md` e `README.md` |
