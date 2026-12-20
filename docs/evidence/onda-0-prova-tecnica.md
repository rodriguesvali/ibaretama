# Evidências — Onda 0 (Prova Técnica Local)

**Data:** 20/12/2026  
**Branch:** `feature/onda-0-poc-tecnica`  
**Referência:** `docs/BACKLOG.md` (`FIN-01 — Onda 0 — Critérios de saída`), `docs/ARCHITECTURE.md` (`ADR-001`, `ADR-007`, `ADR-017`, `ADR-018`, `ADR-021`, `ADR-023`, `ADR-025`, `ADR-027`, `ADR-028`, `DAT-02`).

> **Escopo desta evidência:** valida exclusivamente os critérios técnicos de saída da **Onda 0** necessários para autorizar o início da **Onda 1 (Fundação)**. Integrações externas (`UX-03` GIS, `COM-06–08` Mercado Pago, `LOG-01–03` SuperFrete, `LOG-08` Gmail SMTP), requisitos regulatórios (`LOG-10`) e gates de produção (`FIN-04`) permanecem **pendentes** e vendas reais seguem **bloqueadas**.

---

## 1. Matriz de Versões Validadas

### Toolchain e Infraestrutura Local (Dev Container)
| Componente | Versão verificada | Fonte |
|---|---|---|
| Rust (`rustc` / `cargo`) | `1.100.1` (Edition `2024`) | `rust-toolchain.toml` |
| `sqlx-cli` | `0.9.1` | Dev Container |
| PostgreSQL | `18.7` (`PostgreSQL 18.7 (Debian 18.7-1.pgdg13+5)`) | `.devcontainer/docker-compose.yml` |
| Node.js | `24.24.0` | `.nvmrc` |
| npm | `11.21.3` | Dev Container |
| Angular CLI | `22.3.2` | Global / `frontend/package-lock.json` |

### Backend Rust (`backend/Cargo.lock`)
| Crate | Versão travada | Uso validado na Onda 0 |
|---|---|---|
| `axum` | `0.8.9` | Roteamento HTTP, `/health/live`, `/health/ready`, testes de sessão |
| `tokio` | `1.54.2` | Runtime multi-thread e `tokio::sync::Barrier` para disputa concorrente |
| `sqlx` | `0.9.1` | Pool PostgreSQL (`tls-rustls`), `#[sqlx::test]`, migrações e transações |
| `tower` | `0.5.3` | Composição de middlewares (`ServiceBuilder`) |
| `tower-http` | `0.7.1` | `TraceLayer`, `SetRequestId` (`x-request-id`) e propagação |
| `tower-sessions` | `0.15.0` | Middleware de sessão com cookies opacos (`axum-core`) |
| `tower-sessions-sqlx-store` | `0.16.0` | `PostgresStore` (compatível nativamente com `sqlx 0.9.1`) |
| `rust_decimal` | `1.43.0` | Dependência decimal de precisão fixa (`ADR-024`) |
| `serde` / `serde_json` | `1.0.230` / `1.0.157` | Serialização JSON |
| `tracing` / `tracing-subscriber` | `0.1.45` / `0.3.24` | Logs estruturados JSON em `stdout` (`ADR-017`) |
| `uuid` / `chrono` / `thiserror` / `dotenvy` | `1.29.3` / `0.4.46` / `2.0.21` / `0.15.7` | Identificadores, datas, erros e `.env` local |

### Frontend Angular (`frontend/package-lock.json`)
| Pacote | Versão travada | Uso validado na Onda 0 |
|---|---|---|
| `@angular/core` | `22.3.4` | Standalone Components + Signals (CSR puro) |
| `@angular/cli` / `@angular/build` | `22.3.2` | Build estático CSR e `@angular/build:unit-test` |
| `@angular/material` / `@angular/cdk` | `22.3.4` | API pública `mat.theme()` (`mat.$green-palette`), `MatCard`, `MatButton` |
| `tailwindcss` / `@tailwindcss/postcss` | `4.3.5` | Utilitários de layout coexistindo com Material (`ADR-027`) |
| `typescript` | `6.0.3` | Tipagem estrita |
| `vitest` / `jsdom` | `5.1.2` / `31.3.0` | Testes unitários com Angular TestBed (`ADR-018`) |
| `rxjs` | `7.8.2` | Suporte reativo |

---

## 2. Evidências Executadas e Resultados

| Critério da Onda 0 | Artefato | Resultado observado |
|---|---|---|
| Aplicação Rust mínima + health checks + config obrigatória | `backend/src/config.rs`, `backend/src/lib.rs`, `backend/src/main.rs`, `backend/tests/health.rs` | `cargo fmt --check` e `cargo clippy --all-targets -- -D warnings` limpos (0 avisos); 3/3 testes unitários de configuração + 3/3 testes `#[sqlx::test]` de `/health/live` e `/health/ready` aprovados; smoke test TCP ao vivo retornando `200 OK` e `x-request-id` com log JSON estruturado. |
| Migração SQLx e constraints no PostgreSQL 18.7 real | `backend/tests/poc_migrations/0001_poc_stock.sql`, `backend/tests/poc_migrations.rs` | 2/2 testes `#[sqlx::test]` aprovados: `CHECK (physical_qty >= reserved_qty + sold_qty)` rejeita excesso com código PostgreSQL `23514`; índice único parcial `uq_poc_reservations_open_customer` impede 2 reservas abertas (`ACTIVE`/`RECONCILING`) para o mesmo cliente com código `23505`. |
| Disputa concorrente pela última unidade (1 único compromisso) | `backend/tests/poc_concurrency.rs` | 2/2 testes aprovados contra PostgreSQL `18.7`: (1) 2 transações sincronizadas por `tokio::sync::Barrier` via `SELECT ... FOR UPDATE` disputando 1 unidade produzem exatamente 1 reserva (`physical=1, reserved=1, sold=0`), 1 `InsufficientStock` e 1 movimentação; (2) 10 rodadas com 4 transações concorrentes por rodada produzem exatamente 10 compromissos e 30 rejeições limpas, sem deadlock nem saldo negativo. |
| Sessão persistida no PostgreSQL (`tower-sessions`) | `backend/tests/poc_sessions.rs` | 2/2 testes aprovados contra PostgreSQL `18.7`: `PostgresStore::migrate()` compatível com `sqlx 0.9.1` e `axum 0.8.9`; `Set-Cookie` verificado com `HttpOnly`, `SameSite=Lax` e `Secure`; sessão sobrevive à recriação de `PostgresStore` + `Router` (simulação de reinício); `cycle_id()` gera novo ID e invalida o anterior; `flush()` remove o registro no banco e retorna `401`; `delete_expired()` remove sessões expiradas. |
| Aplicação Angular 22 mínima (CSR + Material + CDK + Tailwind 4 + Vitest) | `frontend/` (`src/app/app.ts`, `app.html`, `app.spec.ts`, `src/styles.scss`, `src/tailwind.css`) | `npm run build` concluído em ~3,5 s gerando estáticos CSR em `frontend/dist/ibaretama/browser/` (`280,81 kB` raw / `69,96 kB` transferidos), sem SSR/Node runtime; `npm test -- --watch=false` executado com Vitest `5.1.2` (3/3 testes passando: criação, `mat-card` e reatividade de `signal` ao clicar `mat-flat-button`). |

---

## 3. Comandos Reproduzíveis

A partir da raiz do repositório (com PostgreSQL 18.7 ativo e `DATABASE_URL` definido no ambiente / `.env`):

```bash
# Backend: formatação, lint estrito e suíte completa contra PostgreSQL 18.7
cargo fmt --manifest-path backend/Cargo.toml --all -- --check
cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path backend/Cargo.toml -- --nocapture

# Frontend: build de produção CSR e testes unitários Vitest
cd frontend
NG_CLI_ANALYTICS=false npm run build
NG_CLI_ANALYTICS=false npm test -- --watch=false
```

---

## 4. Achados Técnicos e Observações para a Onda 1 (Fundação)

1. **`tower-sessions` e `SameSite` padrão:** `SessionManagerLayer` utiliza `SameSite::Strict` por padrão; na Onda 1 manter explicitamente `.with_same_site(SameSite::Lax)`, `.with_http_only(true)` e `.with_secure(config.cookie_secure)` conforme `ADR-007`/`ADR-023`.
2. **Duração absoluta vs inatividade (`TEC-24` / `ADR-023`):** `Expiry::OnInactivity` cobre a janela deslizante de inatividade (7 dias cliente / 30 min admin), mas o teto de duração absoluta (30 dias cliente / 12 h admin) deverá ser validado explicitamente no servidor por meio de timestamp `created_at` gravado na sessão (e `with_always_save(true)` ou atualização controlada), com invalidação imediata ao exceder o teto e limpeza periódica via `delete_expired()`.
3. **Isolamento de dependências em Rust `1.100.1`:** o Cargo habilita o aviso `cargo::unused_dependencies` por padrão; na Onda 0 `tower-sessions` e `tower-sessions-sqlx-store` foram mantidos em `[dev-dependencies]` (usados em `tests/poc_sessions.rs`) e serão promovidos a `[dependencies]` na Onda 1 quando o middleware de sessão for conectado ao `Router` principal.
4. **Migrações definitivas preservadas:** a migração da POC foi isolada em `backend/tests/poc_migrations/`, preservando `backend/migrations/` limpo para o esquema definitivo da Onda 1 (`DAT-01`).
5. **Pendências mantidas abertas:** execução em imagem Docker de produção/dev, CSRF, RBAC, auditoria, `cargo-audit`, OpenAPI (`utoipa`), Testcontainers e todas as validações externas do Trilho B (`UX-03`, `COM-06–08`, `LOG-01–03`, `LOG-08`, `LOG-10`) seguem pendentes conforme `docs/BACKLOG.md`.
