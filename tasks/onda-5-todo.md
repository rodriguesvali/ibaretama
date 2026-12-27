# Lista de Tarefas — Onda 5: Expedição, Etiquetas, Rastreamento, Estornos, Atendimento e Financeiro

Plano de referência: [tasks/onda-5-plan.md](file:///workspaces/ibaretama/tasks/onda-5-plan.md)

---

# PR 5A — Expedição Raiz Nua, Etiquetas Melhor Envio, Rastreamento e Documentação (`feature/onda-5a-expedicao-etiquetas-rastreamento`)

## Task 1: Criar migração `0007_shipments_and_compliance.sql` (`LOG-04`/`LOG-05`/`LOG-10`)
- [x] `shipment_status` ENUM (`PENDING`, `PREPARING`, `LABEL_PENDING`, `LABEL_READY`, `SHIPPED`, `DELIVERED`, `CANCELLED`).
- [x] `shipments` com índice parcial único `uq_shipments_single_active_order (order_id) WHERE status <> 'CANCELLED'`.
- [x] `shipment_tracking_events`, `shipment_incidents` e `order_compliance_documents` (`LOG-10`).
- [x] Teste `backend/tests/shipment_migrations.rs` validando 1 expedição ativa por pedido e constraints.

## Task 2: Implementar domínio puro `Shipment` (`LOG-04`/`LOG-05`/`LOG-10`) e adaptador Melhor Envio Etiquetas/Rastreio
- [x] `backend/src/shipping/domain/shipment.rs`: FSM `LOG-05`, gates de expedição (`bare_root_inspected`, documentação `LOG-10`, zero incidentes bloqueantes `LOG-06`, divergência material de preço `LOG-04`) e schedule 6 h de rastreamento.
- [x] Porta `ShippingFulfillmentProvider` e extensão do `MelhorEnvioShippingAdapter` (`POST /api/v2/me/cart`, `POST /api/v2/me/shipment/checkout`, `POST /api/v2/me/shipment/generate`, `POST /api/v2/me/shipment/print`, `GET /api/v2/me/orders/{id}`, `POST /api/v2/me/shipment/cancel`).

## Task 3: Implementar `ShipmentService`, `PgShipmentRepository` e baixa física única `SHIPMENT` (`LOG-04`/`LOG-05`/`LOG-06`)
- [x] Preparação (`PAID -> PREPARING`), registro de documentação `LOG-10`, contratação/reimpressão/conciliação de etiqueta sem compra duplicada em timeout, handoff físico único deduzindo `physical_qty` e `sold_qty` via `MovementType::Shipment`, entrega por evidência, cancelamento pré-despacho e sincronização de rastreio.

## Task 4: Expor APIs REST Admin/Cliente, OpenAPI 3.1, worker 6 h e testes `wiremock` (`LOG-04`/`LOG-05`/`LOG-06`/`LOG-10`)
- [x] Endpoints `MANAGER`/`ADMIN`: `/api/v1/admin/orders*`, `/api/v1/admin/shipments/*`.
- [x] Expor `shipment` + `tracking_events` (sem custo de etiqueta nem docs internos) em `GET /api/v1/me/orders/{id}`.
- [x] Worker de rastreamento 6 h em `main.rs` e suíte `backend/tests/shipments_fulfillment_wiremock.rs`.

---

# PR 5B — Cancelamento, Estornos `ADMIN` e Devoluções (`feature/onda-5b-cancelamento-estornos-devolucoes`)

## Task 5: Migração `0008_refunds_and_returns.sql` (`COM-09`)
- [x] `refund_requests` (`REQUESTED`, `AUTHORIZED`, `PROCESSING`, `CONFIRMED`, `FAILED`, `UNKNOWN`), `return_inspections` (apta vs perda) e `payment_disputes`.

## Task 6: Domínio `COM-09`, adaptador Mercado Pago Refunds e serviço transacional
- [x] Regras: `ADMIN`-only para autorizar/executar estorno; teto acumulado ≤ valor capturado; cancelamento pré-envio bloqueia despacho; devolução só reintegra `RETURN` se inspecionada apta (`UNIQUE` mesmo exemplar); conciliação de timeout/estorno incerto.
- [x] Extensão `MercadoPagoPaymentAdapter` (`POST /v1/payments/{id}/refunds` + consulta) e APIs `/api/v1/admin/orders/{id}/cancel`, `/api/v1/admin/orders/{id}/refunds*`, `/api/v1/admin/orders/{id}/returns`, `/api/v1/me/orders/{id}/cancel-request`.
- [x] Testes de concorrência (cancelamento × pagamento × despacho) e `wiremock` para estorno parcial/incerto/duplicado.

---

# PR 5C — Atendimento, Notificações Seletivas Outbox e Financeiro Operacional (`feature/onda-5c-atendimento-notificacoes-financeiro`)

## Task 7: Migração `0009_support_notifications_financial.sql` (`LOG-08`/`LOG-09`)
- [ ] `support_tickets`, `support_ticket_messages`, `email_outbox` (5m / 30m / 2h) e `financial_order_entries` / `financial_reconciliations`.

## Task 8: Contexto `Support` + `EmailOutbox` (`LOG-08`) e `Financial` `ADMIN`-only (`LOG-09`)
- [ ] Tickets vinculados ao pedido (cliente + staff), disparo seletivo no `email_outbox` (nunca rejeição de pagamento/rotina), worker de retry 5m/30m/2h e reenvio auditado.
- [ ] Relatório operacional `ADMIN`-only (nega `MANAGER` com `403`): bruto, frete cobrado, taxas, estornos, líquido, custo de etiqueta, diferença de frete, margem sem assumir custo ausente como zero e CSV restrito.

---

# PR 5D — Frontend Angular Mobile-First Admin Operação & Área do Cliente (`feature/onda-5d-frontend-admin-operacao-cliente`)

## Task 9: Telas Admin `/admin/pedidos`, `/admin/expedicao`, `/admin/atendimento`, `/admin/financeiro` + dashboard operacional (`UX-04`)
- [ ] Respeitar RBAC na UI e servidor (`MANAGER` não vê custos, financeiro, CSV nem botão de autorizar estorno; `ADMIN` vê tudo).

## Task 10: Rastreamento e atendimento na área do cliente (`/meus-pedidos/:id`), Vitest e atualização honesta de `docs/BACKLOG.md`
- [ ] Exibir código/eventos de rastreamento, solicitação de cancelamento/ajuda e tickets no detalhe do pedido.
- [ ] CI completo backend + frontend + audits verde.
