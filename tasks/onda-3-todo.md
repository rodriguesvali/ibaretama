# Lista de Tarefas — Onda 3: Estoque Avançado, Exceções LOG-06 e Reservas Transacionais

Plano de referência: [tasks/onda-3-plan.md](file:///workspaces/ibaretama/tasks/onda-3-plan.md)

---

# PR 3A — Movimentações, Quarentena, Perda Comprometida/Déficit e Transferências (`feature/onda-3a-estoque-movimentos-log06`)

## Task 1: Criar migração `0003_inventory_operations_and_reservations.sql` (`DAT-01`/`DAT-02`/`LOG-06`)

**Description:** Criar branch `feature/onda-3a-estoque-movimentos-log06` a partir de `main` e adicionar `backend/migrations/0003_inventory_operations_and_reservations.sql`:
- Estender enum `inventory_movement_type` com `TRANSFER_OUT`, `TRANSFER_IN`, `COMMITTED_LOSS` e `DEFICIT_REALLOCATED`.
- Adicionar colunas de rastreabilidade de déficit e correlação em `inventory_movements` (`reserved_deficit_before`, `reserved_deficit_after`, `sold_deficit_before`, `sold_deficit_after`, `correlation_id`).
- Criar enums/tabelas `stock_incidents` (quarentena e ocorrências bloqueantes de déficit), `inventory_settings` (singleton com `reservation_ttl_minutes = 30`, faixa `5..=120`), `stock_reservations` (FSM 5 estados, `order_id UUID NOT NULL UNIQUE`, `idempotency_key UNIQUE`, índice parcial único `uq_stock_reservations_open_customer` para `ACTIVE`/`RECONCILING`, campos de reconciliação/alertas) e `reservation_items` (com `deficit_qty`).

**Acceptance criteria:**
- [x] `0003_inventory_operations_and_reservations.sql` aplica limpa sobre `0001` e `0002` no PostgreSQL `18.7`.
- [x] Índice parcial único bloqueia duas reservas `ACTIVE`/`RECONCILING` para o mesmo `customer_id`, permitindo novas reservas após estados terminais (`CONSUMED`/`EXPIRED`/`CANCELLED`).
- [x] Constraints impedem `remaining_qty > quantity`, `deficit_qty > quantity`, `reservation_ttl_minutes` fora de `5..=120` e saldos/déficits negativos.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test inventory_migrations`
- [x] Lint: `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`

**Dependencies:** Onda 2 integrada na `main`

**Files likely touched:**
- `backend/migrations/0003_inventory_operations_and_reservations.sql`
- `backend/tests/inventory_migrations.rs`

**Estimated scope:** M (2 arquivos)

---

## Task 2: Expandir domínio puro `Inventory` (`DOM-07` / `LOG-06`)

**Description:** Expandir `backend/src/inventory/domain/` (100% puro Rust, sem Axum/SQLx) com:
- `InventorySnapshot` contemplando os 5 saldos (`physical`, `reserved`, `sold`, `reserved_deficit`, `sold_deficit`) e invariantes (`physical >= reserved + sold`, todos ≥ 0, `available = physical - reserved - sold`).
- `MovementType` completo, `StockIncidentType`, `StockIncidentStatus` e funções puras de transição de saldo para cada operação: `RESTOCK`, `LOSS` (unidade livre), `COMMITTED_LOSS` (reclassifica comprometida `reserved` → `reserved_deficit` ou `sold` → `sold_deficit` reduzindo `physical`, sem alterar `available`!), `RETURN` (comercializável), `ADJUSTMENT_IN`, `ADJUSTMENT_OUT`, `QUARANTINE_OUT`, `QUARANTINE_IN`, `TRANSFER_OUT`/`TRANSFER_IN` e `DEFICIT_REALLOCATED` (`STANDARD` apenas).
- Guardas explícitas por modalidade: `KIT` nunca tem estoque próprio; `UNIQUE` rejeita `RESTOCK`, rejeita qualquer entrada que gere `physical > 1` ou reabasteça exemplar já vendido, e rejeita realocação de déficit (`LOG-06`).

**Acceptance criteria:**
- [x] Testes unitários validam todas as transições de saldo, invariantes negativas/limites e bloqueios em `UNIQUE` e `KIT`.
- [x] Perda de unidade comprometida mantém `available` inalterado (nunca cria saldo fictício) e incrementa o déficit correspondente.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --lib inventory::domain`
- [x] Lint: `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`

**Dependencies:** None

**Files likely touched:**
- `backend/src/inventory/domain/mod.rs`
- `backend/src/inventory/domain/operations.rs`

**Estimated scope:** M (2 arquivos)

---

## Task 3: Implementar repositório SQLx e casos de uso de movimentações, incidentes, realocação e transferências

**Description:** Expandir `InventoryRepository`, `InventoryService` e `PgInventoryRepository` com operações ACID auditadas (atualizando `inventories`, `inventory_movements`, `stock_incidents` e `business_audit` na mesma transação):
- `register_restock`, `register_free_loss`, `register_return`, `register_adjustment` (`IN`/`OUT`).
- `quarantine_out` (cria `stock_incidents` `QUARANTINE` aberta) e `resolve_quarantine` (retorna aptas via `QUARANTINE_IN` ou declara perda definitiva via `LOSS`, fechando ou abatendo `remaining_qty`).
- `register_committed_loss` (reduz `physical` e `reserved`/`sold`, eleva `reserved_deficit`/`sold_deficit`, atualiza `reservation_items.deficit_qty` quando vinculada a reserva e abre `stock_incidents` bloqueante).
- `reallocate_standard_deficit` (somente `STANDARD`, usando unidades disponíveis para cobrir déficit aberto e encerrar/abater o incidente bloqueante).
- `transfer_between_skus` (bloqueio global ordenado dos dois `product_id` via `FOR UPDATE`, validando elegibilidade/disponibilidade e registrando `TRANSFER_OUT` + `TRANSFER_IN` com mesmo `correlation_id`).
- Consultas paginadas de saldos administrativos, histórico imutável de movimentações, listagem de incidentes e leitura/atualização `ADMIN`-only de `inventory_settings`.

**Acceptance criteria:**
- [x] Toda operação grava `inventory_movements` com saldos antes/depois exatos + `business_audit` atomicamente; rollback não deixa efeito parcial.
- [x] Transferência entre SKUs trava em ordem global por `product_id` (evitando deadlock entre A→B e B→A simultâneos) e rejeita `KIT`, `ARCHIVED` ou destino `UNIQUE` incompatível.
- [x] Realocação de déficit em `UNIQUE` é recusada (`409`); em `STANDARD` consome saldo disponível e resolve o incidente bloqueante.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test inventory_operations`
- [x] Lint: `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`

**Dependencies:** Task 1, Task 2

**Files likely touched:**
- `backend/src/inventory/application/ports.rs`
- `backend/src/inventory/application/mod.rs`
- `backend/src/inventory/adapters/outbound/pg_repository.rs`
- `backend/tests/inventory_operations.rs`

**Estimated scope:** L (4 arquivos)

---

## Task 4: Expor endpoints REST Admin `/api/v1/admin/inventory/*` + OpenAPI 3.1

**Description:** Expandir `backend/src/inventory/adapters/inbound/http.rs` (protegidos por `MANAGER`/`ADMIN` + CSRF + rate limit; configuração de prazo de reserva `ADMIN`-only):
- `GET /api/v1/admin/inventory/balances` (lista produtos avulsos + kits com saldos reais, déficits e contadores de incidentes abertos).
- `GET /api/v1/admin/inventory/movements` (histórico imutável paginado com filtro por `product_id` e `movement_type`).
- `POST /api/v1/admin/inventory/movements` (`RESTOCK`, `LOSS`, `RETURN`, `ADJUSTMENT_IN`, `ADJUSTMENT_OUT`, `QUARANTINE_OUT`, `COMMITTED_LOSS`).
- `POST /api/v1/admin/inventory/transfers` (transferência correlacionada entre SKUs livres).
- `GET /api/v1/admin/inventory/incidents`, `POST /api/v1/admin/inventory/incidents/{id}/quarantine-resolve` (`RETURN_TO_STOCK` | `DECLARE_LOSS`) e `POST /api/v1/admin/inventory/incidents/{id}/reallocate`.
- `GET /api/v1/admin/inventory/settings` (`MANAGER`/`ADMIN`) e `PATCH /api/v1/admin/inventory/settings` (**`ADMIN`-only**).
- Documentar todos os endpoints e schemas no OpenAPI 3.1 (`bootstrap/openapi.rs`).

**Acceptance criteria:**
- [x] `CUSTOMER` recebe `403`, anônimo recebe `401`, mutações exigem CSRF.
- [x] `MANAGER` opera movimentações, quarentena, perdas e transferências, mas recebe `403` ao tentar `PATCH /admin/inventory/settings` (`ADMIN`-only).
- [x] OpenAPI 3.1 compila e inclui todos os novos caminhos/schemas.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test inventory_admin_http --test openapi`
- [x] CI local: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --locked && (cd backend && cargo audit)`

**Dependencies:** Task 3

**Files likely touched:**
- `backend/src/inventory/adapters/inbound/http.rs`
- `backend/src/bootstrap/openapi.rs`
- `backend/tests/inventory_admin_http.rs`

**Estimated scope:** M (3 arquivos)

---

## Checkpoint 3A: Fechamento do PR 3A (`feature/onda-3a-estoque-movimentos-log06`)
- [x] Todos os testes Rust, Clippy, `fmt`, `cargo audit` e OpenAPI 3.1 passando
- [x] PR 3A revisado, CI verde no GitHub Actions e integrado na `main`; rodar `graphify . --update`

---

# PR 3B — Agregado `StockReservation`, Concorrência e Worker Tokio (`feature/onda-3b-reservas-concorrencia-worker`)

## Task 5: Implementar domínio puro `StockReservation` (`DOM-08`)

**Description:** Criar `backend/src/inventory/domain/reservation.rs` (puro Rust):
- `ReservationStatus` (`ACTIVE`, `RECONCILING`, `CONSUMED`, `EXPIRED`, `CANCELLED`) com matriz de transições `DOM-08` (`CONSUMED`/`EXPIRED`/`CANCELLED` terminais).
- `StockReservation`, `ReservationItem`, `DemandLine` e função pura `consolidate_sku_demand` (consolida quantidades de produtos avulsos + componentes expandidos de `KIT`s em mapa ordenado por `Uuid`, rejeitando quantidade ≤ 0 e validando teto de 1 para `UNIQUE`).
- Política de backoff exponencial com jitter (`1/2/5/10/30 min` conforme `COM-08`) e detecção de alertas de incerteza prolongada (`>= 15 min` alerta, `>= 60 min` destaque).

**Acceptance criteria:**
- [x] Matriz FSM bloqueia qualquer reabertura de estado terminal (`CONSUMED`/`EXPIRED`/`CANCELLED`).
- [x] `consolidate_sku_demand` soma corretamente avulsa + múltiplos kits compartilhando o mesmo componente e ordena `Uuid` deterministicamente.
- [x] Cálculo de backoff e limiares de 15/60 min têm testes unitários determinísticos.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --lib inventory::domain::reservation`
- [x] Lint: `cargo clippy --all-targets -- -D warnings`

**Dependencies:** Checkpoint 3A

**Files likely touched:**
- `backend/src/inventory/domain/reservation.rs`
- `backend/src/inventory/domain/mod.rs`

**Estimated scope:** M (2 arquivos)

---

## Task 6: Implementar `PgReservationRepository` e `ReservationService` (Bloqueio Ordenado, Idempotência e Déficit `LOG-06`)

**Description:** Criar `backend/src/inventory/application/reservation_service.rs` e `backend/src/inventory/adapters/outbound/pg_reservation_repository.rs` (**interface interna Rust apenas — sem rota HTTP independente de criação de reserva conforme `FIN-01`**):
- `reserve_for_order(customer_id, order_id, idempotency_key, requested_products, now)`:
  - Em transação ACID com retry limitado para `40P01`/`40001`: verifica idempotência (`idempotency_key` igual + mesmo pedido → retorna reserva original; payload divergente → `409`), expande kits ativos em demandas por SKU, ordena todos os `product_id` globalmente (`ASC`), executa `SELECT ... FOR UPDATE` nos produtos e `inventories`, valida `ACTIVE` + disponibilidade total (rejeita integralmente se faltar 1 unidade), insere `stock_reservations` (respeitando índice parcial único por cliente e `reservation_ttl_minutes` de `inventory_settings`) + `reservation_items` + `inventories.reserved_qty += qty` + `inventory_movements` (`RESERVE`) + `business_audit`.
- `mark_reconciling(reservation_id, now)`: `ACTIVE → RECONCILING` mantendo `reserved_qty` intacto.
- `consume_on_verified_payment(reservation_id, actor, reason)`: idempotente (`ACTIVE`/`RECONCILING → CONSUMED`), converte `reserved_qty → sold_qty` (parcela apta) e **`reserved_deficit_qty → sold_deficit_qty`** (parcela em déficit `LOG-06`, mantendo o incidente bloqueante!), grava `SALE` + `business_audit`. Se reserva já terminal `EXPIRED`/`CANCELLED`, sinaliza `LatePaymentAfterRelease` sem reativar reserva nem baixar estoque (`DOM-08`).
- `release_reservation(reservation_id, target: Expired | Cancelled, actor, reason)`: `ACTIVE`/`RECONCILING → EXPIRED`/`CANCELLED`, devolve apenas a parcela apta (`reserved_qty -= normal_qty`), **encerra a parcela em déficit (`reserved_deficit_qty -= deficit_qty`) sem elevar `available` (`LOG-06`)**, resolve incidente vinculado, grava `RELEASE` + `business_audit`.

**Acceptance criteria:**
- [x] Idempotência, unicidade de reserva aberta por cliente e expansão atômica avulsa+`KIT` funcionam integralmente.
- [x] Pagamento sobre reserva em déficit converte `reserved_deficit → sold_deficit` mantendo bloqueio; cancelamento/expiração encerra `reserved_deficit` sem criar estoque disponível fictício.
- [x] Pagamento após `EXPIRED`/`CANCELLED` retorna erro explícito `LatePaymentAfterRelease` sem tocar em estoque.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test reservation_use_cases`
- [x] Lint: `cargo clippy --all-targets -- -D warnings`

**Dependencies:** Task 5

**Files likely touched:**
- `backend/src/inventory/application/reservation_service.rs`
- `backend/src/inventory/adapters/outbound/pg_reservation_repository.rs`
- `backend/tests/reservation_use_cases.rs`

**Estimated scope:** L (3 arquivos)

---

## Task 7: Implementar Worker Tokio de 60 s com Recuperação e Conciliação Externa Fora de Lock (`DOM-08`/`DAT-04`)

**Description:** Criar `backend/src/inventory/application/reservation_worker.rs` com porta `ReservationPaymentReconciler`:
- Ciclo `run_reconciliation_tick(now)`:
  1. Promove reservas `ACTIVE` vencidas (`expires_at <= now`) para `RECONCILING` (sem liberar estoque!).
  2. Seleciona reservas `RECONCILING` vencidas para nova tentativa (`next_reconcile_at IS NULL OR next_reconcile_at <= now`).
  3. Para cada reserva, consulta `ReservationPaymentReconciler::check_payment_status(reservation_id, order_id)` **estritamente fora de qualquer transação/lock do banco**!
  4. Aplica resultado idempotentemente:
     - `PaymentApproved` → `consume_on_verified_payment`.
     - `ConfirmedNoPaymentPossible` → `release_reservation(..., Expired)`.
     - `UncertainOrPending(reason)` → reagenda `next_reconcile_at` com backoff `1/2/5/10/30 min` + jitter, emite log/alerta estruturado após `15 min` e destaque após `60 min`, **nunca abandonando nem liberando reserva incerta** (`DOM-08`/`COM-08`).
- Integrar loop Tokio de 60 s no `main.rs` com encerramento gracioso via sinal (`CancellationToken`/shutdown), sem rodar em testes unitários que não o iniciem.

**Acceptance criteria:**
- [x] Provedor indisponível ou resultado incerto mantém a reserva em `RECONCILING` e agenda backoff sem liberar estoque.
- [x] Somente confirmação inequívoca de impossibilidade de pagamento libera saldo (`EXPIRED`); pagamento aprovado durante `RECONCILING` consome uma única vez (`CONSUMED`).
- [x] Recuperação pós-reinício retoma reservas pendentes persistidas no PostgreSQL sem duplicar movimentações.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test reservation_worker`
- [x] Lint: `cargo clippy --all-targets -- -D warnings`

**Dependencies:** Task 6

**Files likely touched:**
- `backend/src/inventory/application/reservation_worker.rs`
- `backend/src/main.rs`
- `backend/tests/reservation_worker.rs`

**Estimated scope:** M (3 arquivos)

---

## Task 8: Bateria de Testes de Concorrência PostgreSQL `18.7` (`DAT-02` / `DOM-08` / `LOG-06`)

**Description:** Criar `backend/tests/reservation_concurrency.rs` validando cenários críticos sob disputa simultânea real no PostgreSQL `18.7`:
- Disputa concorrente pelo mesmo `UNIQUE` entre uma compra avulsa e uma compra de `KIT` contendo esse `UNIQUE` (`DAT-02`): exatamente 1 reserva vence e a outra falha integralmente sem efeito parcial nos demais componentes do kit!
- Múltiplas reservas simultâneas disputando estoque limitado de componentes compartilhados entre dois kits diferentes em ordem inversa (comprovando ausência de deadlock pelo lock global ordenado por `product_id`).
- Tentativa simultânea do mesmo cliente criar duas reservas abertas: índice parcial único permite exatamente 1.
- Corrida concorrente entre `consume_on_verified_payment` (webhook) e `release_reservation` (worker) sobre a mesma reserva: exatamente 1 vence de forma limpa e o outro vê estado terminal sem duplicar movimentações.
- Cenário `LOG-06` completo sob reserva: perda do único exemplar reservado gera déficit reservado bloqueante → chegada de pagamento converte para déficit vendido mantendo saldo disponível `0` e bloqueio ativo; segundo cenário com cancelamento encerra o déficit sem criar saldo disponível fictício.

**Acceptance criteria:**
- [x] Todos os testes de concorrência passam de forma determinística e preservam invariantes (`physical >= reserved + sold`, zero saldo negativo, zero efeito parcial).
- [x] CI backend completo (`fmt`, `clippy -D warnings`, `cargo test --locked`, `cargo audit`) 100% verde.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test reservation_concurrency -- --nocapture`
- [x] CI local: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --locked && (cd backend && cargo audit)`

**Dependencies:** Task 6, Task 7

**Files likely touched:**
- `backend/tests/reservation_concurrency.rs`

**Estimated scope:** M (1 arquivo)

---

## Checkpoint 3B: Fechamento do PR 3B (`feature/onda-3b-reservas-concorrencia-worker`)
- [x] Todos os testes de concorrência, worker, déficit e suíte backend completos verdes
- [x] PR 3B revisado, CI verde no GitHub Actions e integrado na `main`; rodar `graphify . --update`

---

# PR 3C — Frontend Mobile-First Admin de Estoque (`feature/onda-3c-frontend-admin-estoque`)

## Task 9: Criar modelos TypeScript e `InventoryAdminService`

**Description:** Criar `frontend/src/app/features/inventory/inventory.models.ts` e `inventory.service.ts` alinhados aos endpoints `/api/v1/admin/inventory/*` do OpenAPI 3.1 (saldos, movimentações, transferências, incidentes, resolução de quarentena, realocação de déficit e configuração de prazo de reserva).

**Acceptance criteria:**
- [x] Todos os métodos utilizam `withCredentials: true` e respeitam `csrfInterceptor`.
- [x] Build Angular compila sem erros nem inclusão de código admin no bundle inicial da loja.

**Verification:**
- [x] Build & Testes: `cd frontend && NG_CLI_ANALYTICS=false npm run build && NG_CLI_ANALYTICS=false npm test -- --watch=false`

**Dependencies:** Checkpoint 3B

**Files likely touched:**
- `frontend/src/app/features/inventory/inventory.models.ts`
- `frontend/src/app/features/inventory/inventory.service.ts`

**Estimated scope:** S (2 arquivos)

---

## Task 10: Implementar tela Admin Mobile-First `/admin/estoque` (Saldos, Movimentações e Transferências)

**Description:** Criar `frontend/src/app/features/admin/inventory/admin-inventory-page.ts` e adicionar link `Estoque` no `AdminLayout` e `AdminDashboard` (lazy-loaded sob `/admin/estoque`):
- Painel de saldos reais por produto (`Físico`, `Reservado`, `Vendido`, `Disponível` e destaque explícito quando houver `Déficit reservado`/`Déficit vendido` ou incidentes abertos).
- Formulário mobile-first para registrar movimentações (`RESTOCK`, `LOSS`, `RETURN`, `ADJUSTMENT_IN`, `ADJUSTMENT_OUT`, `QUARANTINE_OUT`, `COMMITTED_LOSS`) com motivo obrigatório e exibição clara de erros `ProblemDetails` do backend.
- Formulário mobile-first de transferência atômica entre SKUs livres (`SKU origem → SKU destino`, quantidade, motivo).

**Acceptance criteria:**
- [x] Responsivo desde `360px`, acessível por teclado/leitor de tela, com estados honestos de carregamento, vazio e erro.
- [x] Movimentações e transferências atualizam saldos reais imediatamente e exibem erros de domínio (ex.: `RESTOCK` em `UNIQUE`).

**Verification:**
- [x] Build: `cd frontend && NG_CLI_ANALYTICS=false npm run build`

**Dependencies:** Task 9

**Files likely touched:**
- `frontend/src/app/features/admin/inventory/admin-inventory-page.ts`
- `frontend/src/app/features/admin/admin.routes.ts`
- `frontend/src/app/layouts/admin/admin-layout.ts`
- `frontend/src/app/features/admin/admin-dashboard.ts`

**Estimated scope:** M (4 arquivos)

---

## Task 11: Implementar Histórico Imutável, Gestão de Incidentes (`LOG-06`) e Configuração de Prazo de Reserva (`ADMIN`-only)

**Description:** Integrar (como subcomponentes coesos em `frontend/src/app/features/admin/inventory/`) na tela `/admin/estoque`:
- **Histórico imutável de movimentações:** filtro por produto e tipo de movimento, exibindo quantidade, saldos antes/depois, ator, motivo, correlação de transferência e data/hora local (`pt-BR`).
- **Incidentes abertos (`QUARANTINE` e déficits comprometidos):** ações `Retornar ao estoque apto` / `Declarar perda definitiva` para quarentena, e `Realocar unidade disponível` para déficit `STANDARD` (com orientação explícita de tratamento com cliente/estorno para `UNIQUE`, sem botão de realocação!).
- **Prazo inicial de reserva (`DOM-08`):** exibido para staff, editável **exclusivamente quando `auth.isAdmin()`**.

**Acceptance criteria:**
- [ ] Campo/botão de edição de `reservation_ttl_minutes` só aparece para `ADMIN` (somente leitura para `MANAGER`).
- [ ] Incidentes de déficit em `UNIQUE` não oferecem realocação unilateral; incidentes de `STANDARD` permitem realocação quando houver saldo disponível.

**Verification:**
- [ ] Build: `cd frontend && NG_CLI_ANALYTICS=false npm run build`

**Dependencies:** Task 10

**Files likely touched:**
- `frontend/src/app/features/admin/inventory/admin-inventory-history.ts`
- `frontend/src/app/features/admin/inventory/admin-inventory-incidents.ts`
- `frontend/src/app/features/admin/inventory/admin-inventory-page.ts`

**Estimated scope:** M (3 arquivos)

---

## Task 12: Consolidar Testes Vitest, Verificar CI Completo e Atualizar `docs/BACKLOG.md`

**Description:** Criar testes Vitest (`admin-inventory-page.spec.ts`) validando ocultação da edição de prazo de reserva para `MANAGER` (e habilitação para `ADMIN`), bloqueio visual de realocação em déficit `UNIQUE`, exibição de déficits/incidentes e envio correto de movimentações/transferências; executar toda a suíte backend+frontend+audits e atualizar `docs/BACKLOG.md` registrando estritamente as evidências comprovadas da Onda 3 (mantendo Onda 4+ e gates `FIN-04` pendentes).

**Acceptance criteria:**
- [ ] Todos os testes Rust e Vitest passam; `ng build` mantém `/admin` estritamente lazy; `cargo audit` e `npm audit --audit-level=critical` verdes.
- [ ] `docs/BACKLOG.md` atualizado apenas com itens efetivamente comprovados por evidência.

**Verification:**
- [ ] Backend + Frontend completos: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --locked && (cd backend && cargo audit) && (cd frontend && NG_CLI_ANALYTICS=false npm run build && NG_CLI_ANALYTICS=false npm test -- --watch=false && npm audit --audit-level=critical)`

**Dependencies:** Tasks 10–11

**Files likely touched:**
- `frontend/src/app/features/admin/inventory/admin-inventory-page.spec.ts`
- `docs/BACKLOG.md`

**Estimated scope:** S (2 arquivos)

---

## Checkpoint 3C: Fechamento da Onda 3 (`feature/onda-3c-frontend-admin-estoque`)
- [ ] Todos os cenários de estoque, exceções `LOG-06`, reservas concorrentes `DOM-08` e UI admin de estoque validados
- [ ] PR 3C revisado, CI verde no GitHub Actions e integrado na `main`; rodar `graphify . --update`
