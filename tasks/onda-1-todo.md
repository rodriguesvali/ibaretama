# Lista de Tarefas — Onda 1: Fundação

Plano de referência: [tasks/onda-1-plan.md](file:///workspaces/ibaretama/tasks/onda-1-plan.md)

---

# PR 1A — Fundação Core (`feature/onda-1a-fundacao-core`)

## Task 1: Estruturar `shared/` (Problem+JSON, erro padrão) e `bootstrap/` no backend

**Description:** Criar a branch `feature/onda-1a-fundacao-core` a partir de `main` e organizar a base modular do crate `ibaretama` sem pastas especulativas: `shared/error.rs` com respostas `application/problem+json` (`DAT-03`: `type`, `title`, `status`, `detail`, `code`, `request_id`, sem vazamento de detalhes internos) e `bootstrap/` reunindo `config.rs`, inicialização do pool PostgreSQL e composição do `Router`.

**Acceptance criteria:**
- [x] Respostas de erro da API retornam `Content-Type: application/problem+json` com `code`, detalhe seguro e `request_id` correlacionado ao header `x-request-id`.
- [x] `AppConfig` valida novas configurações obrigatórias/padrões seguros (`COOKIE_SECURE`, `CORS`/origem, `SWAGGER_ENABLED` derivado de `APP_ENV=development`).
- [x] Todos os testes existentes da Onda 0 continuam passando sem regressão.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml`
- [x] Lint/Build: `cargo fmt --manifest-path backend/Cargo.toml --all -- --check && cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`
- [x] Manual check: confirmar que não existem diretórios vazios de contextos não iniciados.

**Dependencies:** None (Onda 0 técnica aprovada e integrada na `main`)

**Files likely touched:**
- `backend/src/lib.rs`
- `backend/src/main.rs`
- `backend/src/bootstrap/mod.rs`
- `backend/src/bootstrap/config.rs`
- `backend/src/shared/problem.rs`

**Estimated scope:** M (5 arquivos)

---

## Task 2: Criar migração SQLx definitiva `0001_identity_and_audit.sql` (`DAT-01`)

**Description:** Criar a primeira migração definitiva em `backend/migrations/` cobrindo o contexto `Identity` (`users` com `role` fixo `ADMIN`/`MANAGER`/`CUSTOMER` e `session_version`, `user_identities` com `UNIQUE(issuer, subject)`, `customer_profiles` 1:1, `addresses` N:1 com índice parcial para endereço padrão único) e a tabela transversal `business_audit` (`ADR-017`), com UUIDs, `TIMESTAMPTZ` UTC e integridade referencial. Validar aplicação do zero e idempotência via `#[sqlx::test]`.

**Acceptance criteria:**
- [x] `backend/migrations/0001_identity_and_audit.sql` aplica limpa no PostgreSQL `18.7` via `sqlx::migrate!`.
- [x] Constraints garantem: `UNIQUE(issuer, subject)` em `user_identities`, `role IN ('ADMIN', 'MANAGER', 'CUSTOMER')`, 1:1 em `customer_profiles`, no máximo 1 endereço `is_default = true` por perfil.
- [x] Testes de integração validam criação, constraints de unicidade e rejeição de papéis inválidos.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test identity_migrations`
- [x] Lint: `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`
- [x] Manual check: confirmar que `backend/tests/poc_migrations/` continua isolado e verde.

**Dependencies:** Task 1

**Files likely touched:**
- `backend/migrations/0001_identity_and_audit.sql`
- `backend/tests/identity_migrations.rs`

**Estimated scope:** S (2 arquivos)

---

## Task 3: Integrar OpenAPI 3.1 (`utoipa 6`) e Swagger UI restrito a dev (`TEC-20`)

**Description:** Adicionar `utoipa` e `utoipa-swagger-ui` ao backend, estruturar o prefixo `/api/v1` (mantendo `/health/live` e `/health/ready` na raiz conforme `DAT-03`), gerar documento OpenAPI `3.1.0` com schemas de health e `ProblemDetails`, e montar `/swagger-ui` + `/api-docs/openapi.json` **exclusivamente** quando `APP_ENV == "development"`.

**Acceptance criteria:**
- [x] Em `development`, `GET /api-docs/openapi.json` retorna JSON válido com `"openapi": "3.1.0"` e sem segredos/dados reais.
- [x] Em `production` (ou qualquer `APP_ENV != "development"`), `/swagger-ui` e `/api-docs/openapi.json` retornam `404 Not Found`.
- [x] Schema `ProblemDetails` documentado em `components.schemas`.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test openapi`
- [x] Lint: `cargo fmt --manifest-path backend/Cargo.toml --all -- --check && cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`
- [x] Manual check: inspecionar JSON OpenAPI gerado no teste.

**Dependencies:** Task 1

**Files likely touched:**
- `backend/Cargo.toml`
- `backend/Cargo.lock`
- `backend/src/bootstrap/openapi.rs`
- `backend/src/bootstrap/mod.rs`
- `backend/tests/openapi.rs`

**Estimated scope:** M (4–5 arquivos)

---

## Checkpoint: Após Tasks 1–3
- [x] `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` e todos os testes Rust passando
- [x] OpenAPI 3.1 validado em dev e bloqueado fora de dev

---

## Task 4: Implementar porta e adaptador `BusinessAudit` em PostgreSQL (`ADR-017`)

**Description:** Definir no módulo `shared/audit.rs` a abstração (porta `BusinessAuditWriter` + tipo `AuditEntry` com `actor_type`, `actor_id`, `operation`, `resource_type`, `resource_id`, `request_id`, `metadata` sanitizado) e o adaptador SQLx `PgBusinessAuditWriter` gravando em `business_audit` (suportando gravação tanto via pool quanto dentro de uma transação SQLx para atomicidade com casos de uso).

**Acceptance criteria:**
- [x] `AuditEntry` grava ator (`USER` ou `SYSTEM`), operação, recurso, `request_id` e timestamp UTC em `business_audit`.
- [x] Teste de integração comprova persistência atômica dentro de transação (rollback descarta auditoria; commit persiste).
- [x] Nenhuma chave sensível (tokens/senhas) é aceita ou registrada nos exemplos/testes.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test audit`
- [x] Lint: `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`

**Dependencies:** Task 2

**Files likely touched:**
- `backend/src/shared/audit.rs`
- `backend/src/shared/mod.rs`
- `backend/tests/audit.rs`

**Estimated scope:** S (3 arquivos)

---

## Task 5: Configurar GitHub Actions CI (`ADR-016`/`ADR-018`) e Compose dev

**Description:** Criar `.github/workflows/ci.yml` acionado em pull requests e pushes na `main`, com jobs paralelos para: (a) **Backend** (PostgreSQL `18.7` service, Rust `1.100.1`, `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --locked`, `cargo audit`) e (b) **Frontend** (Node `24.24.0`, `npm ci`, `npm run build`, `npm test -- --watch=false`, `npm audit --audit-level=critical`). Adicionar `compose.dev.yml` enxuto na raiz para execução local padronizada do PostgreSQL `18.7` fora do Dev Container, sem segredos hardcoded além do padrão de desenvolvimento já documentado em `.env.example`.

**Acceptance criteria:**
- [x] `.github/workflows/ci.yml` tem sintaxe YAML válida, versões fixadas (sem `latest`) e executa todos os quality gates de backend e frontend do `ADR-016`/`ADR-018`.
- [x] `compose.dev.yml` fixa imagem `postgres:18.7-trixie` com healthcheck e leitura de variáveis via `.env`.
- [x] Nenhum segredo real ou permissão excessiva no workflow (`permissions: contents: read`).

**Verification:**
- [x] Validação local dos mesmos comandos do CI: `cargo fmt --check`, `cargo clippy`, `cargo test --locked`, `cargo audit` (se disponível), `cd frontend && npm run build && npm test -- --watch=false`.
- [x] Validação sintática YAML: `python3 -c "import yaml; yaml.safe_load(open('.github/workflows/ci.yml'))"` (ou parser equivalente).

**Dependencies:** Task 1

**Files likely touched:**
- `.github/workflows/ci.yml`
- `compose.dev.yml`

**Estimated scope:** S (2 arquivos)

---

## Task 6: Estruturar Angular 22 Feature-First com layouts `/` e `/admin` lazy-loaded (`ADR-019`)

**Description:** Organizar `frontend/src/app/` no padrão Feature-First (`core/`, `layouts/storefront/`, `layouts/admin/`, `features/` mínimos para shells de rota), configurando rotas lazy-loaded separadas para loja (`/`, `/catalogo`, `/stands/:slug`, `/produtos/:slug`, `/conta`) e administração (`/admin`), **sem preloading administrativo** para visitantes, `LOCALE_ID = 'pt-BR'`, `DEFAULT_CURRENCY_CODE = 'BRL'` e estrutura acessível básica (skip link, `<header>`, `<main>`, `<nav>`).

**Acceptance criteria:**
- [x] Layout da loja (`/`) e layout administrativo (`/admin`) são independentes visualmente e carregados via lazy loading em `app.routes.ts`.
- [x] Bundle de produção gera chunks separados para as rotas `/admin` (comprovável na saída de `ng build`).
- [x] `pt-BR` e `BRL` configurados em `app.config.ts`; testes Vitest cobrem navegação para `/` e `/admin` e presença de landmarks acessíveis.

**Verification:**
- [x] Build: `cd frontend && NG_CLI_ANALYTICS=false npm run build` (verificar chunk lazy de `admin`)
- [x] Testes: `cd frontend && NG_CLI_ANALYTICS=false npm test -- --watch=false`

**Dependencies:** None

**Files likely touched:**
- `frontend/src/app/app.config.ts`
- `frontend/src/app/app.routes.ts`
- `frontend/src/app/layouts/storefront/storefront-layout.ts`
- `frontend/src/app/layouts/admin/admin-layout.ts`
- `frontend/src/app/app.spec.ts`

**Estimated scope:** M (5 arquivos)

---

## Checkpoint 1A: Fechamento do PR 1A (`feature/onda-1a-fundacao-core`)
- [x] Backend: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --locked` verdes
- [x] Frontend: `npm run build` (chunks lazy verificados) e `npm test -- --watch=false` verdes
- [x] Revisão, PR aberto para `main` e merge após CI verde; rodar `graphify . --update`

---

# PR 1B — Identidade, Sessões, CSRF e RBAC (`feature/onda-1b-identidade-seguranca`)

## Task 7: Implementar núcleo do contexto `Identity` (domínio, casos de uso, adaptador SQLx)

**Description:** Criar `backend/src/identity/` com separação hexagonal pragmática (`domain/`, `application/`, `adapters/outbound/pg_repository.rs`): Newtypes `UserId`, `ExternalIdentity(issuer, subject)`, enum `Role { Admin, Manager, Customer }`, `CustomerProfile`, `Address` e casos de uso `authenticate_google_user` (cadastro automático como `CUSTOMER` no primeiro login, sem vincular contas por coincidência de e-mail), `get_me`, `manage_addresses` (ownership strict) e `update_user_role` (apenas `ADMIN`, incrementa `session_version` e grava `business_audit` na mesma transação).

**Acceptance criteria:**
- [x] Primeiro login válido cria `users (CUSTOMER)` + `user_identities (issuer, subject)` + `customer_profiles` atomicamente; segundo login com mesmo `(issuer, subject)` reutiliza o usuário.
- [x] Dois `(issuer, subject)` distintos com o mesmo e-mail **não** são mesclados automaticamente (`ADR-026`).
- [x] `update_user_role` incrementa `session_version` e registra `business_audit` na mesma transação ACID; não-`ADMIN` recebe erro de autorização.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml identity`
- [x] Lint: `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`

**Dependencies:** Checkpoint 1A (Task 2 + Task 4)

**Files likely touched:**
- `backend/src/identity/domain/mod.rs`
- `backend/src/identity/application/mod.rs`
- `backend/src/identity/adapters/outbound/pg_repository.rs`
- `backend/tests/identity_use_cases.rs`

**Estimated scope:** M (4–5 arquivos)

---

## Task 8: Implementar verificação de ID token Google (`openidconnect 4.1` + testes `wiremock`)

**Description:** Definir porta `IdentityTokenVerifier` em `identity/application/ports.rs` e adaptador `GoogleIdTokenVerifier` em `identity/adapters/outbound/google_oidc.rs` usando `openidconnect` (`CoreIdTokenVerifier`) com validação de assinatura via JWKS (com cache e refresh em `NoMatchingKey`), emissor `https://accounts.google.com`, audiência `GOOGLE_CLIENT_ID`, expiração e `nonce`. Testar com par de chaves RSA gerado em teste + servidor JWKS simulado via `wiremock`.

**Acceptance criteria:**
- [x] Token RS256 válido com `iss`, `aud`, `exp` e `nonce` corretos é aceito e extrai `(issuer, sub, email, email_verified, name)`.
- [x] Token expirado, com assinatura inválida, `aud` errada, `iss` inválido ou `nonce` divergente é rejeitado.
- [x] Rotação de chave (`kid` novo) aciona atualização de JWKS e valida o novo token sem reiniciar o servidor.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test google_oidc`
- [x] Lint: `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`

**Dependencies:** Task 7

**Files likely touched:**
- `backend/Cargo.toml`
- `backend/Cargo.lock`
- `backend/src/identity/adapters/outbound/google_oidc.rs`
- `backend/tests/google_oidc.rs`

**Estimated scope:** M (4 arquivos)

---

## Task 9: Integrar sessões PostgreSQL (`TEC-24`), revogação imediata e proteção CSRF

**Description:** Promover `tower-sessions` e `tower-sessions-sqlx-store` para `[dependencies]`, montar `SessionManagerLayer` com `HttpOnly=true`, `SameSite=Lax`, `Secure` via config, e implementar extractor `AuthenticatedUser` que valida: (a) janela de inatividade e **duração absoluta** por papel (`TEC-24`: 7d/30d cliente, 30m/12h admin/manager), (b) `session_version` atual do usuário no banco (revogação imediata após mudança de privilégio), e (c) middleware/extractor CSRF (`X-CSRF-Token` pareado com token da sessão + validação de `Origin`) em operações mutáveis.

**Acceptance criteria:**
- [x] Sessão que excede inatividade OU duração absoluta é invalidada no servidor (`401`) e removida do PostgreSQL.
- [x] Alteração de papel (`session_version` incrementado) invalida imediatamente sessões ativas daquele usuário.
- [x] Requisições mutáveis (`POST`/`PATCH`/`PUT`/`DELETE`) autenticadas sem `X-CSRF-Token` válido retornam `403 Forbidden`.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test session_security`
- [x] Lint: `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`

**Dependencies:** Task 7

**Files likely touched:**
- `backend/Cargo.toml`
- `backend/src/identity/adapters/inbound/session.rs`
- `backend/src/identity/adapters/inbound/csrf.rs`
- `backend/tests/session_security.rs`

**Estimated scope:** M (4 arquivos)

---

## Checkpoint: Após Tasks 7–9
- [x] Domínio `Identity`, verificação OIDC (`wiremock`), limites `TEC-24`, revogação e CSRF 100% testados em PostgreSQL `18.7`

---

## Task 10: Expor endpoints `/api/v1/auth/*`, `/me`, `/me/addresses` e `/admin/users` com RBAC e rate limiting

**Description:** Implementar handlers HTTP inbound em `identity/adapters/inbound/http.rs` registrados no OpenAPI 3.1: `POST /api/v1/auth/google` (rotação de ID de sessão após login + emissão de token CSRF), `POST /api/v1/auth/logout`, `GET /api/v1/me`, CRUD `/api/v1/me/addresses` (isolamento estrito por proprietário), `GET /api/v1/admin/users` e `PATCH /api/v1/admin/users/{id}/role` (`ADMIN`-only, negação por padrão para `CUSTOMER` e `MANAGER`), com rate limiting inicial (`DAT-05`: 10 login/min/IP, 30 mutações/min/sessão, `429` + `Retry-After`).

**Acceptance criteria:**
- [x] `CUSTOMER` e `MANAGER` recebem `403` em `/api/v1/admin/users*`; anônimo recebe `401`.
- [x] Cliente A não consegue ler, editar ou remover endereço do Cliente B (`404`/`403` sem vazamento).
- [x] Excesso de requisições em `POST /api/v1/auth/google` retorna `429 Too Many Requests` com header `Retry-After`.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test identity_http`
- [x] Lint: `cargo fmt --manifest-path backend/Cargo.toml --all -- --check && cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`

**Dependencies:** Task 8, Task 9

**Files likely touched:**
- `backend/src/identity/adapters/inbound/http.rs`
- `backend/src/shared/rate_limit.rs`
- `backend/src/bootstrap/openapi.rs`
- `backend/tests/identity_http.rs`

**Estimated scope:** M (4 arquivos)

---

## Task 11: Implementar comando CLI de uso único para bootstrap do primeiro `ADMIN` (`LOG-07`)

**Description:** Criar subcomando/binário administrativo `bootstrap-admin` (fora do fluxo HTTP público) que promove ou provisiona o primeiro `ADMIN` a partir de `(issuer, sub)` verificado, recusa executar caso já exista um `ADMIN` ativo (uso único), registra o evento em `business_audit` com ator `SYSTEM` e revoga sessões existentes daquele usuário.

**Acceptance criteria:**
- [x] Execução em banco sem `ADMIN` cria/promove exatamente 1 `ADMIN` identificado por `(issuer, sub)` e grava `business_audit`.
- [x] Segunda execução quando já existe `ADMIN` falha de forma segura sem alterar privilégios.
- [x] Não existe endpoint HTTP público capaz de elevar privilégios.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test bootstrap_admin`
- [x] Lint: `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`

**Dependencies:** Task 7

**Files likely touched:**
- `backend/src/bin/bootstrap_admin.rs`
- `backend/src/identity/application/bootstrap_admin.rs`
- `backend/tests/bootstrap_admin.rs`

**Estimated scope:** S (3 arquivos)

---

## Task 12: Integrar autenticação GIS, Signals, CSRF interceptor e route guards no Angular

**Description:** Implementar `core/auth/auth.service.ts` (Angular Signals + `HttpClient` com `withCredentials: true`, sem `localStorage` para sessão), `core/http/csrf.interceptor.ts` (anexa `X-CSRF-Token` em mutações), `authGuard` (`/conta`) e `roleGuard` (`/admin` exigindo `ADMIN` ou `MANAGER`), tela de login com botão Google Identity Services (`GOOGLE_CLIENT_ID` configurável via ambiente/endpoint público sem segredos) e testes Vitest cobrindo guards, interceptor e fluxo de login/logout.

**Acceptance criteria:**
- [x] Nenhuma credencial ou token de sessão é salvo em `localStorage` ou `sessionStorage`.
- [x] `csrfInterceptor` envia `X-CSRF-Token` automaticamente em mutações e nunca em requisições cross-origin.
- [x] `authGuard` e `roleGuard` redirecionam visitantes/usuários sem papel adequado; testes Vitest passam 100%.

**Verification:**
- [x] Build & Testes: `cd frontend && NG_CLI_ANALYTICS=false npm run build && NG_CLI_ANALYTICS=false npm test -- --watch=false`
- [ ] Manual check (quando Client ID GIS estiver disponível): validar login Google real em `http://localhost:4200` e acesso a `/me` e `/admin`.

**Dependencies:** Task 6, Task 10 (e Client ID GIS do responsável para validação real ao vivo)

**Files likely touched:**
- `frontend/src/app/core/auth/auth.service.ts`
- `frontend/src/app/core/auth/auth.guards.ts`
- `frontend/src/app/core/http/csrf.interceptor.ts`
- `frontend/src/app/features/auth/login-page.ts`
- `frontend/src/app/core/auth/auth.service.spec.ts`

**Estimated scope:** M (5 arquivos)

---

## Checkpoint 1B: Fechamento da Onda 1 (`feature/onda-1b-identidade-seguranca`)
- [x] Todos os testes de backend (incluindo Onda 0 + Onda 1) e frontend passando localmente e no GitHub Actions CI
- [ ] Homologação local do login Google GIS registrada (se Client ID disponível)
- [ ] PR 1B revisado e integrado na `main`; `docs/BACKLOG.md` atualizado e `graphify . --update` executado
