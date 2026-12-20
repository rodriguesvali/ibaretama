# Plano de Implementação — Onda 3: Estoque Avançado, Exceções LOG-06 e Reservas Transacionais com Concorrência

**Especificação de origem:** [docs/BACKLOG.md](file:///workspaces/ibaretama/docs/BACKLOG.md) (`FIN-01 — Onda 3`, `E04`), [docs/PRODUCT.md](file:///workspaces/ibaretama/docs/PRODUCT.md) (`DOM-07`, `DOM-08`, `DOM-10`, `LOG-06`), [docs/ARCHITECTURE.md](file:///workspaces/ibaretama/docs/ARCHITECTURE.md) (`ADR-006`, `ADR-017`, `ADR-018`, `DOM-10`, `DAT-01`–`04`, `LOG-06`) e [AGENTS.md](file:///workspaces/ibaretama/AGENTS.md).

**Nota sobre arquivos de planejamento:** [tasks/plan.md](file:///workspaces/ibaretama/tasks/plan.md), [tasks/todo.md](file:///workspaces/ibaretama/tasks/todo.md), [tasks/onda-1-plan.md](file:///workspaces/ibaretama/tasks/onda-1-plan.md), [tasks/onda-1-todo.md](file:///workspaces/ibaretama/tasks/onda-1-todo.md), [tasks/onda-2-plan.md](file:///workspaces/ibaretama/tasks/onda-2-plan.md) e [tasks/onda-2-todo.md](file:///workspaces/ibaretama/tasks/onda-2-todo.md) foram preservados intactos.

---

## Visão Geral

A **Onda 3** completa o contexto **Inventory** do monólito modular Ibaretama:
1. **Movimentações administrativas e exceções (`DOM-07` / `LOG-06`):** reposição (`RESTOCK` bloqueada em `UNIQUE`), perdas livres (`LOSS`), retornos comercializáveis (`RETURN`), ajustes de inventário (`ADJUSTMENT_IN`/`ADJUSTMENT_OUT`), quarentena (`QUARANTINE_OUT`/`QUARANTINE_IN` + incidente de quarentena), perda de unidade comprometida com **déficit explícito** (`reserved_deficit_qty` / `sold_deficit_qty` + incidente bloqueante + realocação de `STANDARD` após reposição, vedada para `UNIQUE`), transferências atômicas correlacionadas entre SKUs livres (`TRANSFER_OUT`/`TRANSFER_IN`) e histórico imutável auditado.
2. **Agregado `StockReservation` isolado + Worker Tokio (`DOM-08` / `DAT-02` / `DAT-04`):** consolidação de demanda por SKU (avulsas + componentes de `KIT`), bloqueio global ordenado por `product_id` (`SELECT ... FOR UPDATE`), unicidade de uma reserva aberta (`ACTIVE`/`RECONCILING`) por cliente, idempotência por chave, FSM de 5 estados (`ACTIVE`, `RECONCILING`, `CONSUMED`, `EXPIRED`, `CANCELLED`), conciliação de pagamento fora da transação (sem liberar estoque apenas pelo prazo local), interação exata com déficit comprometido (`LOG-06`) e worker recuperável a cada 60 s com backoff exponencial + jitter e alertas de incerteza (15 min / 60 min).
3. **Portal Administrativo de Estoque (`UX-04`):** interface Angular 22 mobile-first (`360px+`, WCAG 2.2 AA) sob `/admin/estoque` para visualização de saldos reais e déficits, registro de movimentações/quarentena/perdas/transferências, consulta ao histórico imutável, resolução de incidentes e configuração `ADMIN`-only do prazo de reserva (`DOM-08`, inicial 30 min).

**Restrição obrigatória da Onda 3 (`docs/BACKLOG.md — FIN-01`):**
> *Na onda 3, testar as regras da reserva de forma isolada. Na onda 4, integrar sua criação ao pedido na mesma transação de checkout. Não expor uma operação de reserva independente do checkout.*

---

## Decisões Técnicas Verificadas (JEV)

1. **Fatiamento em 3 PRs sequenciais (`jev_decide` → `three_sequential_prs`, confiança `0.98`, 3/3 requisitos suportados):**
   - **PR 3A (`feature/onda-3a-estoque-movimentos-log06`):** Migração SQLx `0003_inventory_operations_and_reservations.sql`, domínio puro expandido de `Inventory`, movimentações `RESTOCK`/`LOSS`/`RETURN`/`ADJUSTMENT_*`/`QUARANTINE_*`/`TRANSFER_*`/perda comprometida com déficit e `stock_incidents`, configuração global `reservation_ttl_minutes` e APIs REST Admin `/api/v1/admin/inventory/*` (+ OpenAPI 3.1).
   - **PR 3B (`feature/onda-3b-reservas-concorrencia-worker`):** Agregado `StockReservation` (`DOM-08`), serviço de reserva com consolidação avulsa+`KIT` e bloqueio em ordem global por `product_id`, interação completa com déficit comprometido (`LOG-06`), porta `ReservationPaymentReconciler` (consulta externa fora da transação), worker Tokio de 60 s com backoff/jitter/alertas 15m/60m e suíte de testes de concorrência PostgreSQL `18.7` (incluindo disputa simultânea de `UNIQUE` avulsa vs `KIT` per `DAT-02`). **Sem endpoint REST de criação isolada de reserva.**
   - **PR 3C (`feature/onda-3c-frontend-admin-estoque`):** Telas Angular 22 mobile-first sob `/admin/estoque` (saldos, movimentações, quarentena, perdas/déficits, transferências entre SKUs, histórico imutável, configuração `ADMIN`-only do prazo de reserva), testes Vitest e atualização honesta de `docs/BACKLOG.md`.
2. **Modelagem de `stock_reservations.order_id` antes da Onda 4 (`jev_decide` → `not_null_order_id_fk_in_onda_4`, confiança `0.95`, 3/3 requisitos suportados):**
   - `stock_reservations` nasce em `0003` com `order_id UUID NOT NULL UNIQUE` (preservando a cardinalidade `1:1` de `DAT-01`/`DAT-02` sem criar tabela stub `orders` fora de escopo); na Onda 4, a migração `0004` cria `orders` e adiciona `FOREIGN KEY (order_id) REFERENCES orders(id)`.
3. **Sem contas externas necessárias:** toda a Onda 3 executa 100% localmente sobre PostgreSQL `18.7` (a porta de conciliação de pagamento é testada com adaptadores simulados determinísticos na Onda 3 e ligada ao Mercado Pago homologado na Onda 4).

---

## Grafo de Dependências

```text
=== PR 3A: feature/onda-3a-estoque-movimentos-log06 ===
[Task 1] Migração SQLx 0003_inventory_operations_and_reservations.sql (DAT-01/02/LOG-06)
    └──► [Task 2] Domínio puro Inventory (saldos + déficit, regras UNIQUE/STANDARD/KIT, transferências, incidentes)
             └──► [Task 3] Repositório SQLx + InventoryService (RESTOCK, LOSS livre/comprometida, RETURN, ADJUSTMENT, QUARANTINE, TRANSFER, realocação)
                      └──► [Task 4] APIs REST Admin /api/v1/admin/inventory/* (RBAC, CSRF, OpenAPI 3.1, settings ADMIN-only)
                           └──► [Checkpoint 3A] PR 3A revisado e integrado à main

=== PR 3B: feature/onda-3b-reservas-concorrencia-worker ===
[Task 5] Domínio puro StockReservation (DOM-08 FSM 5 estados, consolidação demanda SKU+KIT, backoff/alertas)
    └──► [Task 6] Repositório SQLx + ReservationService (lock global ordenado por product_id, idempotência, déficit LOG-06)
             ├──► [Task 7] Worker Tokio 60s recuperável (ACTIVE->RECONCILING->CONSUMED/EXPIRED/CANCELLED fora de lock)
             └──► [Task 8] Bateria de testes de concorrência PostgreSQL 18.7 (UNIQUE avulsa vs KIT, déficit + pagamento/cancelamento, restart worker)
                  └──► [Checkpoint 3B] PR 3B revisado e integrado à main

=== PR 3C: feature/onda-3c-frontend-admin-estoque ===
[Task 9] Modelos e serviço Angular de Estoque (saldos, movimentos, incidentes, transferências, config reserva)
    ├──► [Task 10] Tela Admin mobile-first /admin/estoque (painel saldos/déficits, registro de movimentos e transferências)
    └──► [Task 11] Histórico imutável, gestão de incidentes (quarentena/déficit/realocação) e prazo reserva ADMIN-only
             └──► [Task 12] Testes Vitest, build lazy-chunks, verificação completa e atualização BACKLOG.md
                  └──► [Checkpoint 3C] PR 3C revisado e integrado à main (Fechamento Onda 3)
```

---

## Lista de Tarefas (Resumo)

O detalhamento completo com critérios de aceite, comandos de verificação e arquivos previstos está em [tasks/onda-3-todo.md](file:///workspaces/ibaretama/tasks/onda-3-todo.md).

### PR 3A — Movimentações, Quarentena, Perda Comprometida/Déficit e Transferências (`feature/onda-3a-estoque-movimentos-log06`)
- [x] **Task 1:** Criar migração `0003_inventory_operations_and_reservations.sql` e testes de schema/constraints
- [x] **Task 2:** Expandir domínio puro `Inventory` (5 saldos, regras por modalidade, quarentena, déficit, transferências)
- [x] **Task 3:** Implementar casos de uso e repositório SQLx de movimentações, incidentes, realocação e transferências correlacionadas
- [x] **Task 4:** Expor endpoints REST Admin `/api/v1/admin/inventory/*` + OpenAPI 3.1 + testes HTTP/RBAC

### PR 3B — Agregado `StockReservation`, Concorrência e Worker Tokio (`feature/onda-3b-reservas-concorrencia-worker`)
- [x] **Task 5:** Implementar domínio puro `StockReservation` (FSM 5 estados `DOM-08`, consolidação SKU/KIT, política backoff/alertas)
- [x] **Task 6:** Implementar `PgReservationRepository` e `ReservationService` (lock global por `product_id`, unicidade por cliente, idempotência e déficit `LOG-06`)
- [ ] **Task 7:** Implementar worker Tokio de 60 s com recuperação pós-reinício e conciliação externa fora da transação
- [ ] **Task 8:** Implementar testes de concorrência intensivos (`UNIQUE` avulsa vs `KIT`, pagamento/cancelamento sob déficit, duplicatas e reinício do worker)

### PR 3C — Frontend Mobile-First Admin de Estoque (`feature/onda-3c-frontend-admin-estoque`)
- [ ] **Task 9:** Criar modelos TypeScript e `InventoryAdminService` alinhados ao OpenAPI 3.1
- [ ] **Task 10:** Implementar tela `/admin/estoque` (saldos reais + déficits, registro de `RESTOCK`/`LOSS`/`RETURN`/`ADJUSTMENT`/`QUARANTINE` e transferências entre SKUs)
- [ ] **Task 11:** Implementar aba/painel de histórico imutável, gestão de incidentes (quarentena/realocação `STANDARD`) e configuração `ADMIN`-only do prazo de reserva
- [ ] **Task 12:** Consolidar testes Vitest, verificação completa backend+frontend e atualização honesta de `docs/BACKLOG.md`

---

## Riscos e Mitigações

| Risco | Impacto | Mitigação |
|---|---|---|
| Deadlock em reservas concorrentes envolvendo múltiplos SKUs ou `KIT`s com componentes em comum | Alto | Ordenar estritamente `product_id` em ordem crescente antes de `SELECT ... FOR UPDATE` (`DAT-02`) + retry limitado para `40P01`/`40001` em transações concorrentes. |
| Criação de saldo disponível fictício ao perder unidade comprometida ou cancelar parcela em déficit (`LOG-06`) | Alto | Separar `reserved_deficit_qty` e `sold_deficit_qty` em `inventories` + `deficit_qty` em `reservation_items`; testar explicitamente que perda comprometida não eleva disponível e que cancelamento de déficit zera apenas o déficit. |
| Exposição indevida de endpoint público/admin criando reservas fora do checkout (`FIN-01`) | Alto | Manter `ReservationService::reserve_for_order` exclusivamente como interface interna Rust (sem rota HTTP); testar apenas por casos de uso/integração na Onda 3 e ligar ao `ConfirmCheckout` na Onda 4. |
| Liberação prematura de reserva por prazo local sem conciliação ou sob falha do provedor (`DOM-08`) | Alto | Transição `ACTIVE -> RECONCILING` mantém `reserved_qty` intacto; somente `ReconciliationOutcome::ConfirmedNoPaymentPossible` permite `RECONCILING -> EXPIRED` liberando saldo; `Uncertain`/`ProviderUnavailable` agenda retry com backoff. |
| Alteração de `UNIQUE` acima de 1 unidade via reposição/ajuste/transferência (`DOM-07`) | Alto | Guardas no domínio e no repositório bloqueiam `RESTOCK`, `ADJUSTMENT_IN` ou `TRANSFER_IN` que excedam `1` unidade física ou reabasteçam `UNIQUE` já vendido; `RETURN` em `UNIQUE` exige vínculo ao mesmo exemplar e saldo físico final ≤ 1. |

---

## Alinhamento Antes de Iniciar

1. Confirma o fatiamento da **Onda 3** em **3 PRs sequenciais (`3A → 3B → 3C`)** e a modelagem de `stock_reservations.order_id NOT NULL UNIQUE` (com FK para `orders` adicionada na Onda 4, sem rota HTTP independente de reserva), iniciando imediatamente pelo **PR 3A (`feature/onda-3a-estoque-movimentos-log06`)**?
