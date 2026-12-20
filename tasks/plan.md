# Plano de Implementação — Primeira Fase: Onda 0 (POCs de Risco)

**Especificação de origem:** [docs/BACKLOG.md](file:///workspaces/ibaretama/docs/BACKLOG.md) (`FIN-01`, critérios de saída da Onda 0), [docs/ARCHITECTURE.md](file:///workspaces/ibaretama/docs/ARCHITECTURE.md) (`ADR-001` a `ADR-032`, `TEC-01` a `TEC-29`, `DAT-02`, `DAT-08`), [docs/PRODUCT.md](file:///workspaces/ibaretama/docs/PRODUCT.md) (`DOM-07/08`, `COM-06–08`, `LOG-01–03/08/10`, `UX-03`) e [AGENTS.md](file:///workspaces/ibaretama/AGENTS.md).

## Visão Geral

Esta primeira fase executa integralmente a **Onda 0 (Provas de Conceito e Evidências de Risco)** definida em `FIN-01` do backlog. O objetivo é eliminar os principais riscos técnicos, de compatibilidade de stack, de concorrência em banco de dados e de integrações externas **antes** de construir a Fundação (Onda 1) e os fluxos de negócio das Ondas 2–6.

A Onda 0 é dividida em dois trilhos independentes:
1. **Trilho A — Prova Técnica Local (Gate obrigatório para iniciar a Onda 1):** compilar aplicações mínimas em Rust (`1.100.1`) e Angular (`22.3.x`), executar migração e teste SQLx sobre PostgreSQL `18.7` real, homologar `tower-sessions` persistido em PostgreSQL e comprovar atomicidade na disputa concorrente pela última unidade de estoque.
2. **Trilho B — Validações Externas e Regulatórias (em paralelo):** registrar evidências e impedimentos de `UX-03` (GIS + YouTube WebView), `COM-06–08` (Mercado Pago Checkout Pro), `LOG-01–03` (SuperFrete + raiz nua), `LOG-08` (Gmail SMTP/Lettre) e `LOG-10` (obrigações fiscais e fitossanitárias). Não bloqueiam o início da Onda 1, mas condicionam seus fluxos correspondentes e o gate de produção `FIN-04`.

---

## Premissas Explicitadas

1. **"Primeira fase" = Onda 0 (`FIN-01`):** conforme `README.md`, `BACKLOG.md` e `AGENTS.md`, a Onda 1 (Fundação) depende expressamente da aprovação da prova técnica da Onda 0. Planejar a Onda 1 em detalhe antes de validar compatibilidade de versões (`tower-sessions-sqlx-store`, `sqlx`, `axum`, Angular 22 + Material + Tailwind 4) geraria risco de retrabalho.
2. **Estrutura mínima definitiva (`backend/` e `frontend/`):** em vez de criar uma pasta descartável `poc/`, as aplicações mínimas nascem diretamente em `backend/` (crate Cargo único, Edition 2024) e `frontend/` (app Angular único), mantendo artefatos exclusivos de POC isolados (testes/migrações de validação) e **sem criar pastas de Bounded Contexts ou abstrações antecipadas**.
3. **Execução via GitHub Flow (`ADR-016`):** toda entrega de código/evidência técnica será desenvolvida em branch `feature/onda-0-poc-tecnica` para revisão e PR rumo à `main`.
4. **Ambiente local já provisionado:** Dev Container validado com Rust `1.100.1`, Cargo `1.100.1`, Node.js `24.24.0`, Angular CLI `22.3.2`, `sqlx-cli 0.9.1` e PostgreSQL `18.7` acessível em `postgres:5432`.
5. **Sem segredos nem vendas reais:** nenhuma credencial, token ou dado pessoal será versionado; vendas reais seguem bloqueadas até `FIN-04`.

---

## Decisões Arquiteturais e de Planejamento (Validadas via JEV e Context7)

- **Escopo estrito na Onda 0 (`jev_decide` → `onda_0_only`, confiança 0.99):** respeita o gate `FIN-01` e evita planejamento especulativo sobre matriz de dependências ainda não compilada.
- **Layout `backend/` + `frontend/` mínimo (`jev_decide` → `definitive_minimal_layout`, confiança 0.90):** reduz retrabalho na transição para a Onda 1, mantém lockfiles (`Cargo.lock`, `package-lock.json`) reproduzíveis desde o dia 1 e respeita KISS/YAGNI (sem criar camadas DDD vazias).
- **Atenção `tower-sessions` (verificado via Context7):** `SessionManagerLayer` usa `SameSite::Strict` por padrão; será configurado explicitamente `SameSite::Lax` + `HttpOnly=true` + `Secure` configurável por ambiente conforme `ADR-007`/`ADR-023`. Além disso, `Expiry::OnInactivity` não aplica sozinho o teto de duração absoluta exigido no `TEC-24` (30 dias cliente / 12 h admin) — a POC validará o comportamento nativo do store e documentará o mecanismo complementar necessário na Onda 1.
- **Atenção SQLx + PostgreSQL 18.7 (verificado via Context7):** utilizar `sqlx::migrate!` e `#[sqlx::test]` (com features `macros` e `migrate`) para garantir testes reprodutíveis em banco real isolado, usando `SELECT ... FOR UPDATE` com ordem determinística de bloqueio (`DAT-02`).
- **Atenção Angular 22 + Tailwind CSS 4 + Vitest (verificado via Context7):** usar `@angular/build:unit-test` (Vitest nativo no Angular CLI 22.3.2), `ng add @angular/material` e `ng add tailwindcss` (PostCSS `@tailwindcss/postcss`), validando que o preflight do Tailwind 4 não quebra estilos/temas públicos do Angular Material (`ADR-027`).

---

## Grafo de Dependências

```text
[Task 1] Branch feature/onda-0-poc-tecnica + configuração local (.env)
    │
    ├──► [Task 2] Backend Rust mínimo (backend/ Cargo + Axum + /health/live + /health/ready)
    │        │
    │        ├──► [Task 3] Migração SQLx + teste de integração PostgreSQL 18.7
    │        │        │
    │        │        └──► [Task 4] Prova de concorrência (2 transações x última unidade)
    │        │
    │        └──► [Task 5] Homologação técnica tower-sessions + PostgresStore
    │
    └──► [Task 6] Frontend Angular 22 mínimo (frontend/ + Material + CDK + Tailwind 4 + Vitest)
             │
    ┌────────┴──────────────────────────────────┐
    ▼                                           ▼
[Task 7] Dossiê de Evidências da Prova Técnica (Gate → Onda 1)

--- Trilho B (em paralelo — independente do Gate da Onda 1, condiciona Ondas 4–6 e FIN-04) ---
[Task 8]  POC UX-03: GIS + YouTube WebView / navegador externo
[Task 9]  POC COM-06–08: Mercado Pago Checkout Pro (Orders vs Preferences, webhook, estorno)
[Task 10] POC LOG-01–03: SuperFrete (autorização escrita raiz nua + sandbox cotação/etiqueta)
[Task 11] POC LOG-08: Gmail SMTP + Lettre (STARTTLS, senha de app, entregabilidade)
[Task 12] Validação LOG-10: Fiscal e Fitossanitário (Contador, IMA/MAPA/RENASEM, CDC/LGPD)
```

---

## Lista de Tarefas (Resumo)

O detalhamento completo com critérios de aceite, comandos de verificação e arquivos previstos está em [tasks/todo.md](file:///workspaces/ibaretama/tasks/todo.md).

### Subfase A1 — Bootstrap e Backend Mínimo
- [ ] **Task 1:** Criar branch `feature/onda-0-poc-tecnica` e validar ambiente local
- [ ] **Task 2:** Criar crate Rust mínimo em `backend/` com Axum, `tracing` e health checks (`/health/live`, `/health/ready`)

### Checkpoint A1 — Backend Compila e Conecta ao PostgreSQL
- [ ] `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` e `cargo test` passando
- [ ] `/health/live` e `/health/ready` respondem `200 OK` conectados ao PostgreSQL 18.7

### Subfase A2 — Banco Real, Concorrência e Sessão Persistida
- [ ] **Task 3:** Criar migração SQLx de POC e teste automatizado em PostgreSQL real (`#[sqlx::test]`)
- [ ] **Task 4:** Demonstrar disputa concorrente pela última unidade (2 transações simultâneas → 1 único compromisso)
- [ ] **Task 5:** Validar `tower-sessions` + `tower-sessions-sqlx-store` no PostgreSQL (criação, persistência pós-reinício, rotação, logout e expiração)

### Checkpoint A2 — Riscos Críticos de Backend Comprovados
- [ ] Teste de concorrência passa consistentemente em múltiplas execuções sem saldo negativo ou efeito parcial
- [ ] Sessão persistida sobrevive à recriação do app sobre o mesmo PostgreSQL e respeita atributos de cookie (`HttpOnly`, `SameSite=Lax`)

### Subfase A3 — Frontend Mínimo e Fechamento do Gate da Onda 0
- [ ] **Task 6:** Criar aplicação Angular `22.3.x` mínima em `frontend/` com Angular Material, CDK, Tailwind CSS 4 e Vitest
- [ ] **Task 7:** Consolidar evidências reproduzíveis da Prova Técnica (`docs/evidence/onda-0-prova-tecnica.md`) e atualizar `docs/BACKLOG.md`

### Checkpoint A3 — Gate de Saída para a Onda 1 (Fundação)
- [ ] Todos os critérios da prova técnica da Onda 0 em `docs/BACKLOG.md` demonstrados com evidência reproduzível
- [ ] Versões exatas registradas (`Cargo.lock`, `package-lock.json`, `rust-toolchain.toml`, `.nvmrc`)
- [ ] Revisão e aprovação humana para abrir a Onda 1 (Fundação)

### Subfase B — Validações Externas e Regulatórias (Paralelo)
- [ ] **Task 8:** Registrar evidência e impedimentos de `UX-03` (GIS em celular a partir do YouTube WebView)
- [ ] **Task 9:** Registrar POC `COM-06–08` (Mercado Pago Checkout Pro — Orders vs Preferences)
- [ ] **Task 10:** Registrar POC `LOG-01–03` (SuperFrete — confirmação escrita raiz nua + cotação/etiqueta sandbox)
- [ ] **Task 11:** Registrar POC `LOG-08` (Gmail SMTP + Lettre com STARTTLS)
- [ ] **Task 12:** Registrar parecer `LOG-10` (Contador, IMA/MAPA/RENASEM, CDC/LGPD)

### Checkpoint B — Visibilidade de Riscos Externos
- [ ] Evidências e bloqueios de todas as 5 frentes externas consolidados sem segredos em `docs/evidence/onda-0-validacoes-externas.md`
- [ ] Vendas reais permanecem bloqueadas até cumprimento integral de `FIN-04`

---

## Riscos e Mitigações

| Risco | Impacto | Mitigação |
|---|---|---|
| Incompatibilidade entre `tower-sessions-sqlx-store`, `sqlx` (0.8/0.9) e `axum` (0.8) em Rust `1.100.1` | Alto | Validar logo na Task 2/5 com matriz real no `Cargo.toml`; se houver conflito de versão transitiva de `sqlx`, registrar evidência e avaliar versão compatível ou store SQLx enxuto próprio antes da Onda 1 (via JEV + aprovação). |
| Conflito de preflight/CSS reset do Tailwind CSS 4 com componentes do Angular Material 22 (`ADR-027`) | Médio | Renderizar componente Material real (ex.: botão/card/input) junto com utilitários Tailwind na Task 6 e inspecionar build/testes; ajustar camadas CSS (`@layer`) se necessário. |
| `tower-sessions` não impor duração absoluta (`TEC-24`) nativamente junto com expiração por inatividade | Médio | Documentar na Task 5 o comportamento exato do store e definir o armazenamento de `created_at` na sessão para enforcement server-side na Onda 1. |
| Atraso em contas sandbox ou respostas oficiais (SuperFrete raiz nua, IMA/MAPA, contador) | Alto (para lançamento) | Isolar o Trilho B em paralelo para não travar a engenharia da Onda 1, mantendo cada fluxo dependente e vendas reais bloqueados até evidência (`FIN-04`). |
| Poluição do esquema definitivo de banco com tabelas de POC | Baixo | Nomear/isolar claramente a migração de POC (ou mantê-la restrita ao banco de teste da POC), garantindo que a Onda 1 inicie com migrações limpas do domínio `DAT-01`. |

---

## Oportunidades de Paralelização

- **Seguro paralelizar:** Task 6 (Frontend Angular 22) em paralelo com Tasks 3–5 (SQLx/Concorrência/Sessões no Backend); todas as Tasks 8–12 (Trilho B) em paralelo entre si e com o Trilho A.
- **Estritamente sequencial:** Task 1 → Task 2 → Task 3 → Task 4; Task 2 → Task 5; Tasks 4, 5 e 6 → Task 7 (fechamento do gate técnico).

---

## Questões em Aberto (Para Alinhamento com o Responsável)

1. **Confirmação de escopo:** confirmar se iniciamos a execução pelo **Trilho A (Prova Técnica Local)** na branch `feature/onda-0-poc-tecnica` para destravar a Onda 1.
2. **Contas e acessos do Trilho B:** quais contas de teste/sandbox já estão disponíveis para executarmos (ou prepararmos scripts de validação) nas frentes GIS, Mercado Pago, SuperFrete e Gmail SMTP?
3. **Migração de POC no banco:** prefere manter a migração de concorrência da Onda 0 apenas em uma pasta dedicada de testes (`backend/tests/poc_migrations/`) — mantendo `backend/migrations/` limpo para a Onda 1 — ou versioná-la como migração inicial temporária?
