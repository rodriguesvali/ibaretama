# Lista de Tarefas — Onda 0 (POCs de Risco)

Plano de referência: [tasks/plan.md](file:///workspaces/ibaretama/tasks/plan.md)

---

## Subfase A1 — Bootstrap e Backend Mínimo

## Task 1: Criar branch de trabalho e validar ambiente local

**Description:** Criar a branch `feature/onda-0-poc-tecnica` a partir de `main` (conforme `ADR-016`), preparar `.env` local a partir de `.env.example` (sem versionar segredos) e confirmar conectividade com o PostgreSQL `18.7` do Dev Container e versões das ferramentas instaladas.

**Acceptance criteria:**
- [x] Branch `feature/onda-0-poc-tecnica` criada a partir de `main` atualizado.
- [x] Arquivo `.env` local presente (ignorado pelo `.gitignore`) apontando para `DATABASE_URL` do PostgreSQL 18.7.
- [x] Conectividade com PostgreSQL 18.7 e versões de `rustc`, `cargo`, `node`, `ng` e `sqlx` verificadas.

**Verification:**
- [x] Comando: `git status -sb && rustc --version && node --version && ng version && sqlx --version`
- [x] Banco: `pg_isready -h postgres -p 5432 -U ibaretama`
- [x] Checagem manual: confirmar que `.env` não aparece em `git status`.

**Dependencies:** None

**Files likely touched:**
- `.env` (local, não versionado)

**Estimated scope:** XS (0–1 arquivo)

---

## Task 2: Inicializar crate Rust mínimo em `backend/` com Axum e health checks

**Description:** Criar o crate Cargo único em `backend/` com Rust `1.100.1` (Edition 2024), declarar o subconjunto mínimo de dependências necessárias à Onda 0 (`axum`, `tokio`, `sqlx`, `serde`, `tracing`, `tracing-subscriber`, `tower-http`, `uuid`, `chrono`, `rust_decimal`) com `Cargo.lock` versionado, e expor os endpoints minimalistas `/health/live` e `/health/ready` (verificando conexão real no PostgreSQL 18.7).

**Acceptance criteria:**
- [x] `backend/Cargo.toml` e `backend/Cargo.lock` compilam limpos na Edition 2024 com Rust `1.100.1`.
- [x] `GET /health/live` retorna `200 OK` sem expor dados sensíveis; `GET /health/ready` executa `SELECT 1` no PostgreSQL 18.7 e retorna `200 OK` (ou `503` se indisponível).
- [x] Configuração obrigatória (`DATABASE_URL`, `APP_HOST`, `APP_PORT`) validada no startup sem segredos hardcoded.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml`
- [x] Build & lint: `cargo fmt --manifest-path backend/Cargo.toml --all -- --check && cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`
- [x] Checagem manual: subir servidor localmente e validar resposta HTTP de `/health/live` e `/health/ready`.

**Dependencies:** Task 1

**Files likely touched:**
- `backend/Cargo.toml`
- `backend/Cargo.lock`
- `backend/src/lib.rs`
- `backend/src/main.rs`
- `backend/tests/health.rs`

**Estimated scope:** M (4–5 arquivos)

---

## Checkpoint: Após Tasks 1–2 (Subfase A1)
- [x] `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` e `cargo test` passam sem avisos
- [x] `/health/live` e `/health/ready` validados contra o PostgreSQL 18.7 real
- [x] Revisar compatibilidade de versões iniciais de crates antes de avançar para SQLx/sessões

---

## Subfase A2 — Banco Real, Concorrência e Sessão Persistida

## Task 3: Criar migração SQLx de POC e teste de integração em PostgreSQL real

**Description:** Criar uma migração SQLx isolada para a prova técnica (tabelas mínimas de estoque e compromissos/reservas com restrições `CHECK` de saldos não negativos e `physical >= reserved + sold`, alinhadas ao `DAT-02`) e validá-la tanto via CLI (`sqlx migrate run`) quanto em teste automatizado com `#[sqlx::test]` contra o PostgreSQL `18.7`.

**Acceptance criteria:**
- [x] Migração SQL aplica limpa do zero no PostgreSQL 18.7 e impõe invariantes básicas via `CHECK` constraints (`available >= 0` / `physical >= reserved + sold`).
- [x] Teste `#[sqlx::test]` cria banco temporário isolado, aplica a migração, insere registro de estoque e confirma rejeição pelo PostgreSQL em tentativa de violar a constraint.
- [x] Migrações de POC ficam claramente isoladas para não contaminar o esquema definitivo da Onda 1.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test poc_migrations`
- [x] Build: `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`
- [x] Checagem manual: confirmar criação e limpeza automática do banco de teste pelo `#[sqlx::test]`.

**Dependencies:** Task 2

**Files likely touched:**
- `backend/tests/poc_migrations/0001_poc_stock.sql`
- `backend/tests/poc_migrations.rs`

**Estimated scope:** S (2 arquivos)

---

## Task 4: Demonstrar disputa concorrente pela última unidade (1 único compromisso)

**Description:** Implementar um teste automatizado de concorrência real no PostgreSQL 18.7 usando `tokio::sync::Barrier` para disparar simultaneamente duas transações disputando a última unidade disponível de um item (`SELECT ... FOR UPDATE`), comprovando que exatamente uma transação conclui a reserva/compromisso e a outra falha de forma controlada sem efeitos parciais nem saldo negativo.

**Acceptance criteria:**
- [x] Com estoque inicial `physical = 1, reserved = 0, sold = 0`, duas transações concorrentes sincronizadas por `Barrier` produzem exatamente **1 sucesso** e **1 erro de estoque insuficiente**.
- [x] Ao final da disputa, o banco contém exatamente `physical = 1, reserved = 1, sold = 0` e exatamente **1** registro de compromisso/movimentação.
- [x] Repetir o cenário em loop (ex.: 10 iterações independentes) mantém 100% de consistência sem deadlock nem saldo negativo.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test poc_concurrency -- --nocapture`
- [x] Build: `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`
- [x] Checagem manual: inspecionar saída do teste confirmando sincronização real das duas conexões no pool.

**Dependencies:** Task 3

**Files likely touched:**
- `backend/tests/poc_concurrency.rs`

**Estimated scope:** S (1 arquivo)

---

## Task 5: Homologar `tower-sessions` com `tower-sessions-sqlx-store` no PostgreSQL 18.7

**Description:** Integrar `tower-sessions` e `tower-sessions-sqlx-store` (`PostgresStore`) ao router Axum da POC e criar testes de integração comprovando: compatibilidade de compilação com `axum` e `sqlx`, migração da tabela de sessões no PostgreSQL 18.7, atributos de cookie (`HttpOnly=true`, `SameSite=Lax`, `Secure` configurável), persistência entre reinícios do serviço, rotação de ID (`cycle_id`) e revogação no logout.

**Acceptance criteria:**
- [x] `PostgresStore::migrate()` executa sem erro no PostgreSQL 18.7 e grava sessões opacas no banco.
- [x] Teste HTTP (in-process via Axum `Router`) valida criação de sessão, atributo `HttpOnly` e `SameSite=Lax` no header `Set-Cookie`, leitura da mesma sessão por uma nova instância de `Router` conectada ao mesmo banco (simulando reinício), rotação de ID de sessão e invalidação após logout.
- [x] Compatibilidade de versões e lacuna/estratégia para duração absoluta (`TEC-24` / `ADR-023`) documentadas para a Onda 1.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test poc_sessions -- --nocapture`
- [x] Build & lint: `cargo fmt --manifest-path backend/Cargo.toml --all -- --check && cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`
- [x] Checagem manual: verificar headers `Set-Cookie` retornados nas respostas do teste.

**Dependencies:** Task 2

**Files likely touched:**
- `backend/Cargo.toml`
- `backend/Cargo.lock`
- `backend/tests/poc_sessions.rs`

**Estimated scope:** M (3 arquivos)

---

## Checkpoint: Após Tasks 3–5 (Subfase A2)
- [x] Todos os testes Rust (`health`, `poc_migrations`, `poc_concurrency`, `poc_sessions`) passam sobre PostgreSQL 18.7 real
- [x] `cargo fmt --check` e `cargo clippy --all-targets -- -D warnings` limpos
- [x] Nenhuma incompatibilidade crítica aberta no backend (ou registrada com proposta de mitigação)

---

## Subfase A3 — Frontend Mínimo e Fechamento do Gate Técnico

## Task 6: Inicializar aplicação Angular 22 mínima em `frontend/` com Material, CDK, Tailwind CSS 4 e Vitest

**Description:** Gerar a aplicação Angular única mínima em `frontend/` com Angular CLI `22.3.2` (Standalone Components, CSR, sem SSR/PWA, `package-lock.json` versionado), adicionar `@angular/material`, `@angular/cdk` e Tailwind CSS 4 (`ng add tailwindcss`), configurar teste unitário com Vitest (`@angular/build:unit-test`) e validar que um componente mínimo usando Angular Material + utilitários Tailwind compila e passa nos testes sem conflito de tema/CSS.

**Acceptance criteria:**
- [ ] `frontend/` criado com Angular `22.3.x`, `@angular/material` `22.x`, `@angular/cdk` `22.x` e `tailwindcss` `4.x`, com `package-lock.json` versionado.
- [ ] Componente inicial renderiza elemento Angular Material (ex.: `MatButton` ou `MatCard`) combinado com classes utilitárias Tailwind CSS 4 sem sobrescrever classes internas do Material (`ADR-027`).
- [ ] Build de produção CSR (`npm run build`) e testes unitários Vitest (`npm test` / `ng test --watch=false`) concluem com sucesso.

**Verification:**
- [ ] Testes: `cd frontend && npm test -- --watch=false`
- [ ] Build: `cd frontend && npm run build`
- [ ] Checagem manual: confirmar que não há runtime Node.js de SSR configurado (`angular.json`) e que os arquivos estáticos são gerados em `frontend/dist/`.

**Dependencies:** Task 1

**Files likely touched:**
- `frontend/package.json`
- `frontend/package-lock.json`
- `frontend/angular.json`
- `frontend/.postcssrc.json`
- `frontend/src/app/app.ts` (e `.html`, `.spec.ts`, `src/styles.scss`)

**Estimated scope:** M (geração CLI + ajuste em 3–4 arquivos)

---

## Task 7: Consolidar dossiê de evidências da Prova Técnica e atualizar backlog

**Description:** Registrar em documento versionado (sem segredos ou dados pessoais) todas as versões exatas validadas, comandos de reprodução, resultados dos testes da Prova Técnica (Rust, Angular, SQLx, concorrência, `tower-sessions`) e eventuais ressalvas para a Onda 1. Atualizar o checkbox correspondente da Prova Técnica da Onda 0 em `docs/BACKLOG.md` e executar `graphify . --update` após commit na branch.

**Acceptance criteria:**
- [ ] Documento `docs/evidence/onda-0-prova-tecnica.md` contém matriz de versões exatas, comandos reproduzíveis e resumo das evidências de todos os 5 pontos técnicos da Onda 0.
- [ ] Nenhum segredo, credencial ou dado pessoal aparece no dossiê ou nos commits.
- [ ] `docs/BACKLOG.md` reflete estritamente o que foi comprovado (mantendo pendentes as validações externas ainda não concluídas e os gates `FIN-04`).

**Verification:**
- [ ] Reexecução limpa ponta a ponta: `cargo fmt --manifest-path backend/Cargo.toml --all -- --check && cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings && cargo test --manifest-path backend/Cargo.toml` e `cd frontend && npm run build && npm test -- --watch=false`
- [ ] Checagem manual: revisão de `git diff` para garantir ausência de segredos e coerência documental.

**Dependencies:** Task 4, Task 5, Task 6

**Files likely touched:**
- `docs/evidence/onda-0-prova-tecnica.md`
- `docs/BACKLOG.md`

**Estimated scope:** S (2 arquivos)

---

## Checkpoint: Após Tasks 6–7 (Gate da Onda 0 → Onda 1)
- [ ] Prova técnica completa aprovada e reproduzível
- [ ] PR aberto de `feature/onda-0-poc-tecnica` para `main` e revisado pelo responsável
- [ ] Após merge, executar `graphify . --update` e iniciar planejamento detalhado da Onda 1 (Fundação)

---

## Subfase B — Validações Externas e Regulatórias (Paralelo)

> Estas tarefas dependem de contas de teste, credenciais externas (nunca versionadas) ou respostas formais de fornecedores/especialistas. Executam em paralelo e consolidam evidências em `docs/evidence/onda-0-validacoes-externas.md`.

## Task 8: Validar `UX-03` — Google Identity Services (GIS) e fluxo a partir do YouTube WebView

**Description:** Configurar credencial de teste GIS (origens autorizadas, escopos mínimos) e validar: (a) verificação server-side de ID token (`issuer`, `sub`, `aud`, `exp`, `nonce`) e (b) comportamento real ao abrir um link de teste a partir do app do YouTube no celular (WebView vs abertura em navegador externo), com carrinho vazio e com itens.

**Acceptance criteria:**
- [ ] Verificação de ID token Google documentada com evidência de validação de assinatura e claims obrigatórios (`ADR-026`).
- [ ] Comportamento em Android/iOS (YouTube WebView vs navegador externo) testado e documentado, incluindo estratégia confirmada de orientação ao usuário sem expor token na URL.
- [ ] Limitações e pré-requisitos de produção (origens/domínio definitivo) registrados sem credenciais.

**Verification:**
- [ ] Manual check: evidência registrada em `docs/evidence/onda-0-validacoes-externas.md` (seção `UX-03`).

**Dependencies:** Conta/projeto Google Cloud de teste (input externo)

**Files likely touched:**
- `docs/evidence/onda-0-validacoes-externas.md`

**Estimated scope:** S (1 arquivo de evidência + teste controlado)

---

## Task 9: Validar `COM-06–08` — Mercado Pago Checkout Pro (Orders vs Preferences)

**Description:** Avaliar em ambiente sandbox da conta Mercado Pago as variantes **Orders** e **Preferences** do Checkout Pro hospedado, selecionando uma única variante suportada; validar métodos (PIX, cartão, parcelamento até 3x), prazos de expiração vs reserva de 30 min (`DOM-08`), assinatura e entrega de webhooks, consulta oficial de status e fluxo de estorno/tarifas efetivas.

**Acceptance criteria:**
- [ ] Decisão formal documentada entre **Orders** e **Preferences** com base na documentação oficial vigente e testes em sandbox.
- [ ] Expiração efetiva de sessão/PIX/cartão, comportamento de múltiplas tentativas, verificação de assinatura de webhook e estorno total/parcial evidenciados.
- [ ] Parâmetros de conciliação e eventuais limitações da conta registrados (sem tokens ou dados reais).

**Verification:**
- [ ] Manual check: evidência registrada em `docs/evidence/onda-0-validacoes-externas.md` (seção `COM-06–08`).

**Dependencies:** Conta de teste/sandbox Mercado Pago (input externo)

**Files likely touched:**
- `docs/evidence/onda-0-validacoes-externas.md`

**Estimated scope:** S (1 arquivo de evidência + validação sandbox)

---

## Task 10: Validar `LOG-01–03` — SuperFrete e elegibilidade de suculentas em raiz nua

**Description:** Obter confirmação escrita junto à SuperFrete e transportadoras parceiras sobre envio de suculentas em raiz nua (espécies, rotas, modalidades, documentação exigida, embalagem e responsabilidade por avarias) e validar em sandbox cotação, validade da cotação, peso cubado/dimensões, geração/cancelamento de etiqueta e rastreamento.

**Acceptance criteria:**
- [ ] Resposta formal/escrita sobre elegibilidade de raiz nua registrada (ou bloqueio documentado se negado por alguma transportadora).
- [ ] Lista positiva inicial de modalidades/rotas elegíveis e regras de validade/peso cubado confirmadas em sandbox.
- [ ] Fluxo de cotação, emissão, reimpressão e cancelamento de etiqueta testado em sandbox sem cobrança duplicada.

**Verification:**
- [ ] Manual check: evidência registrada em `docs/evidence/onda-0-validacoes-externas.md` (seção `LOG-01–03`).

**Dependencies:** Conta sandbox SuperFrete e contato comercial/suporte (input externo)

**Files likely touched:**
- `docs/evidence/onda-0-validacoes-externas.md`

**Estimated scope:** S (1 arquivo de evidência + validação sandbox)

---

## Task 11: Validar `LOG-08` — Gmail SMTP + Lettre

**Description:** Validar envio transacional autenticado via `smtp.gmail.com:587` (STARTTLS) usando conta Gmail exclusiva com 2FA e senha de aplicativo através da crate `lettre`, confirmando cotas diárias, entregabilidade básica, termos de uso e viabilidade para o modelo de notificação por exceção.

**Acceptance criteria:**
- [ ] Envio real de e-mail de teste via `lettre` + Gmail SMTP (STARTTLS) concluído com sucesso em conta de teste.
- [ ] Cotas, limites e eventuais restrições de entregabilidade/SPF/DKIM documentados.
- [ ] Nenhum segredo ou senha de aplicativo versionado.

**Verification:**
- [ ] Manual check: evidência registrada em `docs/evidence/onda-0-validacoes-externas.md` (seção `LOG-08`).

**Dependencies:** Conta Gmail dedicada de teste com 2FA + senha de app (input externo)

**Files likely touched:**
- `docs/evidence/onda-0-validacoes-externas.md`

**Estimated scope:** S (1 arquivo de evidência + teste controlado)

---

## Task 12: Validar `LOG-10` — Enquadramento fiscal, fitossanitário (IMA/MAPA) e CDC/LGPD

**Description:** Consolidar consulta formal com contador e validação junto ao IMA/MAPA sobre enquadramento fiscal, emissão/guarda de nota fiscal, RENASEM e exigências de trânsito vegetal/PTV por espécie e UF, além das obrigações mínimas de CDC (Decreto 7.962/2013) e LGPD.

**Acceptance criteria:**
- [ ] Parecer contábil/fiscal sobre regime, documentação obrigatória no envio e guarda legal registrado.
- [ ] Exigências fitossanitárias (IMA/MAPA/RENASEM/PTV) por espécie e UF documentadas com impacto claro na lista positiva de elegibilidade (`LOG-01`).
- [ ] Lista de obrigações legais de comunicação/devolução/privacidade (CDC/LGPD) consolidada como entrada do gate `FIN-04`.

**Verification:**
- [ ] Manual check: evidência registrada em `docs/evidence/onda-0-validacoes-externas.md` (seção `LOG-10`).

**Dependencies:** Consultas externas com contador, IMA/MAPA e assessoria jurídica (input externo)

**Files likely touched:**
- `docs/evidence/onda-0-validacoes-externas.md`

**Estimated scope:** S (1 arquivo de evidência)

---

## Checkpoint: Fechamento do Trilho B (Visibilidade de Riscos Externos)
- [ ] Todas as 5 frentes (`UX-03`, `COM-06–08`, `LOG-01–03`, `LOG-08`, `LOG-10`) possuem status, evidência ou impedimento registrado em `docs/evidence/onda-0-validacoes-externas.md`
- [ ] `docs/BACKLOG.md` atualizado apenas com o que tiver evidência comprovada
- [ ] Vendas reais permanecem bloqueadas até conclusão integral dos gates `FIN-04`
