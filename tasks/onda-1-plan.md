# Plano de Implementação — Onda 1: Fundação

**Especificação de origem:** [docs/BACKLOG.md](file:///workspaces/ibaretama/docs/BACKLOG.md) (`FIN-01 — Onda 1`, `E02`, `E03`), [docs/ARCHITECTURE.md](file:///workspaces/ibaretama/docs/ARCHITECTURE.md) (`ADR-001`, `ADR-004`, `ADR-006`, `ADR-007`, `ADR-016`–`ADR-021`, `ADR-023`, `ADR-025`–`ADR-028`, `DOM-10`, `DAT-01`–`DAT-05`, `DAT-08`), [docs/PRODUCT.md](file:///workspaces/ibaretama/docs/PRODUCT.md) (`RF-06`, `LOG-07`, `UX-01`, `UX-05`) e [AGENTS.md](file:///workspaces/ibaretama/AGENTS.md).

**Nota sobre arquivos de planejamento:** [tasks/plan.md](file:///workspaces/ibaretama/tasks/plan.md) e [tasks/todo.md](file:///workspaces/ibaretama/tasks/todo.md) foram preservados intactos porque ainda rastreiam o Trilho B (validações externas pendentes) da Onda 0.

---

## Visão Geral

A **Onda 1 (Fundação)** estabelece a base definitiva do monólito modular Rust/Axum, o esquema inicial PostgreSQL (`Identity` + `business_audit`), o pipeline automatizado de CI (`GitHub Actions`), os contratos REST v1 com OpenAPI 3.1 e `application/problem+json`, o controle de sessões persistidas com política `TEC-24` e proteção CSRF, o RBAC nativo (`ADMIN`, `MANAGER`, `CUSTOMER`) com login exclusivamente Google (GIS) e bootstrap seguro do primeiro `ADMIN`, e a arquitetura Feature-First do Angular 22 com layouts independentes loja (`/`) e administrativo (`/admin`) sob lazy loading.

---

## Premissas Explicitadas

1. **Entrega em 2 PRs sequenciais (`jev_decide` → `two_sequential_prs`, 3/3 requisitos suportados):**
   - **PR 1A (`feature/onda-1a-fundacao-core`):** núcleo estrutural, migrações SQLx definitivas, `Problem+JSON`, OpenAPI 3.1 (`utoipa`), `BusinessAudit`, CI (`GitHub Actions`) e layouts/rotas base do Angular 22. **Zero dependência de contas externas.**
   - **PR 1B (`feature/onda-1b-identidade-seguranca`):** já nasce protegido pelos quality gates do CI do PR 1A e entrega o contexto `Identity`, verificação GIS (`openidconnect`), sessões com `TEC-24` (inatividade + duração absoluta), CSRF, RBAC, bootstrap do primeiro `ADMIN`, rate limiting inicial e integração de autenticação/guards no Angular.
2. **Sem abstrações ou pastas especulativas (`AGENTS.md` / `DOM-10`):** criaremos em `backend/src/` apenas `shared/`, `bootstrap/` e `identity/` (nada de pastas vazias para `catalog/`, `inventory/`, `orders/`, `payments/` ou `shipping/` antes das respectivas ondas).
3. **Migração definitiva separada da POC:** as tabelas reais nascem em `backend/migrations/0001_identity_and_audit.sql`, enquanto os testes de POC da Onda 0 continuam passando isolados com `backend/tests/poc_migrations/`.
4. **Testes determinísticos sem dependência de rede externa:** a verificação de ID token Google no backend será testada com chave RSA de teste + `wiremock` (`ADR-018`); a homologação real no navegador exigirá o **Google Cloud OAuth 2.0 Client ID (GIS)** solicitado ao responsável.

---

## Decisões Arquiteturais e Verificações (JEV + Context7)

- **Slicing em 2 PRs (`jev_decide`):** ativa quality gates no GitHub Actions antes do merge do código crítico de autenticação/RBAC e evita um PR monolítico gigante.
- **OpenAPI 3.1 (`utoipa 6.0.0` + `utoipa-swagger-ui 10.0.2`, verificado via Context7):** usar `#[openapi(version = "3.1.0", ...)]`; montar Swagger UI (`/swagger-ui` e `/api-docs/openapi.json`) **somente quando `APP_ENV=development`** (`TEC-20`).
- **Verificação GIS (`openidconnect 4.1.0`, verificado via Context7):** encapsular atrás da porta `IdentityTokenVerifier`; adaptador `GoogleIdTokenVerifier` usa `CoreIdTokenVerifier::new_public_client` com cache de JWKS e refresh em `NoMatchingKey`, validando assinatura, emissor (`https://accounts.google.com`), audiência (`GOOGLE_CLIENT_ID`), expiração e `nonce`. Sem client secret (cliente público GIS).
- **Política de sessões `TEC-24` (`ADR-023`):** `tower-sessions 0.15` controla inatividade (7 dias `CUSTOMER` / 30 min `ADMIN`/`MANAGER`); um extractor/middleware próprio valida o teto de duração absoluta (`created_at` gravado na sessão: 30 dias `CUSTOMER` / 12 h `ADMIN`/`MANAGER`) e um `session_version` / índice de sessões do usuário permite revogar sessões afetadas ao alterar privilégios (`ADR-006`/`LOG-07`).
- **Proteção CSRF (`ADR-007` / `DAT-05`):** padrão *Synchronizer Token* vinculado à sessão (token CSRF exposto via `GET /api/v1/auth/csrf` ou em `/me` e exigido no header `X-CSRF-Token` em todas as mutações autenticadas, além de validação de `Origin`/`Sec-Fetch-Site`), mantendo `POST /api/v1/auth/google` protegido pelo fluxo CSRF/nonce do GIS.
- **Angular Feature-First (`ADR-019` / `UX-01`):** `src/app/core/` (auth, http/csrf interceptor, guards), `src/app/layouts/storefront/`, `src/app/layouts/admin/` (carregado via `loadChildren` sem preloading para visitantes), `src/app/features/` criados sob demanda.

---

## Grafo de Dependências

```text
=== PR 1A: feature/onda-1a-fundacao-core ===
[Task 1] Esqueleto hexagonal backend (shared/ + bootstrap/) + Problem+JSON
    ├──► [Task 2] Migração SQLx definitiva 0001_identity_and_audit.sql (DAT-01)
    │        └──► [Task 4] Porta BusinessAuditRepository + adaptador SQLx (ADR-017)
    └──► [Task 3] Prefixo /api/v1 + OpenAPI 3.1 (utoipa) + Swagger UI dev-only
[Task 5] GitHub Actions CI (.github/workflows/ci.yml) + docker-compose dev
[Task 6] Angular 22 Feature-First: core/, layouts storefront (/) e admin (/admin lazy) + pt-BR
    └──► [Checkpoint 1A] PR 1A revisado e integrado à main

=== PR 1B: feature/onda-1b-identidade-seguranca (baseado na main pós-PR 1A) ===
[Task 7] Contexto Identity (domínio, casos de uso, repositórios SQLx)
    ├──► [Task 8] Porta IdentityTokenVerifier + GoogleIdTokenVerifier (openidconnect + wiremock)
    ├──► [Task 9] Sessões PostgreSQL (TEC-24 inatividade+absoluta) + revogação + CSRF
    │        └──► [Task 10] Rotas /api/v1/auth/*, /me, /me/addresses, /admin/users + RBAC + rate limit
    └──► [Task 11] CLI bootstrap único do primeiro ADMIN (LOG-07)
[Task 12] Angular AuthService (Signals), CSRF interceptor, guards e botão/fluxo GIS
    └──► [Checkpoint 1B] PR 1B revisado, integrado à main + validação real GIS (UX-03)
```

---

## Lista de Tarefas (Resumo)

O detalhamento completo com critérios de aceite, verificações e arquivos está em [tasks/onda-1-todo.md](file:///workspaces/ibaretama/tasks/onda-1-todo.md).

### PR 1A — Fundação Core (`feature/onda-1a-fundacao-core`)
- [ ] **Task 1:** Estruturar `shared/` (erros `application/problem+json`, tipos base) e `bootstrap/` no backend
- [ ] **Task 2:** Criar migração SQLx definitiva `0001_identity_and_audit.sql` (`DAT-01`) e testes de esquema
- [ ] **Task 3:** Integrar OpenAPI 3.1 (`utoipa`) e Swagger UI restrito a desenvolvimento (`TEC-20`)
- [ ] **Task 4:** Implementar porta e adaptador `BusinessAudit` em PostgreSQL (`ADR-017`)
- [ ] **Task 5:** Configurar GitHub Actions CI (`ADR-016`/`ADR-018`) e Compose dev
- [ ] **Task 6:** Estruturar Angular 22 Feature-First com layouts `/` e `/admin` lazy-loaded (`ADR-019`)

### Checkpoint 1A — Fundação Core + CI Ativo
- [ ] CI verde para backend e frontend; PR 1A revisado e integrado na `main`

### PR 1B — Identidade, Sessões, CSRF e RBAC (`feature/onda-1b-identidade-seguranca`)
- [ ] **Task 7:** Implementar núcleo do contexto `Identity` (domínio, portas, adaptador SQLx)
- [ ] **Task 8:** Implementar verificação de ID token Google (`openidconnect` + testes `wiremock`)
- [ ] **Task 9:** Integrar `tower-sessions` + `PostgresStore` com limites `TEC-24`, revogação e CSRF
- [ ] **Task 10:** Expor `/api/v1/auth/*`, `/api/v1/me`, `/api/v1/me/addresses` e `/api/v1/admin/users` com RBAC e rate limiting inicial
- [ ] **Task 11:** Implementar comando CLI de uso único para criação do primeiro `ADMIN` (`LOG-07`)
- [ ] **Task 12:** Integrar `AuthService` (Signals), interceptor CSRF, route guards e login GIS no Angular

### Checkpoint 1B — Fechamento da Onda 1
- [ ] Todos os testes (unitários, integração PostgreSQL, `wiremock`, Vitest) e quality gates passando no CI
- [ ] Fluxo real de login Google validado em ambiente local com o Client ID GIS fornecido
- [ ] `docs/BACKLOG.md` atualizado apenas com o que foi evidenciado e grafo atualizado

---

## Riscos e Mitigações

| Risco | Impacto | Mitigação |
|---|---|---|
| Revogação imediata de sessões ao alterar privilégio de usuário (`ADR-006`) com `tower-sessions` (tabela armazena apenas blob binário por session ID) | Alto | Guardar `user_id` e `session_version` (ou `token_version` na tabela `users`) dentro da sessão e checar contra `users.session_version` no extractor autenticado (e/ou tabela auxiliar `user_sessions`), garantindo revogação instantânea de todas as sessões do usuário ao alterar papel. |
| Expiração absoluta vs inatividade (`TEC-24`) diferindo entre `CUSTOMER` (7d/30d) e `ADMIN`/`MANAGER` (30m/12h) | Alto | Armazenar `created_at` e `last_seen_at` na sessão, validando ambos no servidor conforme o papel do usuário antes de aceitar a requisição, além do `Expiry::OnInactivity` do `tower-sessions` e tarefa periódica de `delete_expired()`. |
| Acoplamento acidental do domínio `Identity` ao `sqlx` ou `openidconnect` | Médio | Manter `identity/domain/` e `identity/application/` sem imports de `axum`, `sqlx` ou `openidconnect`; injetar portas (`UserRepository`, `IdentityTokenVerifier`, `BusinessAuditWriter`). |
| Vazamento de dados sensíveis ou Swagger UI exposto fora de dev | Alto | Bloquear montagem do `SwaggerUi` quando `APP_ENV != "development"`, sanitizar logs estruturados e testar que respostas `application/problem+json` nunca vazam SQL/stack traces. |
| Dependência de credencial real Google Cloud (GIS) atrasar PR 1B | Médio | Isolar PR 1A (zero credencial) e usar `wiremock` + par RSA de teste no PR 1B; solicitar desde já o Client ID GIS ao responsável para validação ao vivo no fechamento do PR 1B. |

---

## Solicitação Externa Necessária para Fechar a Onda 1 (PR 1B)

Conforme combinado (*"Quando gerar a hora, solicite e eu providenciarei"*), **para a etapa final do PR 1B** precisaremos da primeira conta/credencial externa:
- **Google Cloud Console — OAuth 2.0 Client ID (tipo *Web application*) para Google Identity Services (GIS):**
  - Origem JavaScript autorizada para desenvolvimento local: `http://localhost:4200` (e opcionalmente `http://127.0.0.1:4200`).
  - Apenas o **Client ID** público (ex.: `xxxx.apps.googleusercontent.com`) — **sem Client Secret** e **sem escopos além de `openid email profile`** (`ADR-026`).
  - Será configurado somente no `.env` local (nunca versionado).

> **Observação:** o **PR 1A** não depende dessa credencial e pode começar imediatamente após aprovação deste plano.
