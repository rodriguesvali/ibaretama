# Plano de Implementação — Onda 5: Expedição, Etiquetas, Rastreamento, Estornos, Atendimento e Financeiro Operacional

Decisão arquitetural tomada via JEV (`four_prs_5a_5b_5c_5d`, confiança `0.99`) seguindo `ADR-016` (GitHub Flow), `DOM-10` (monólito modular Hexagonal + DDD pragmático), `COM-09/10`, `LOG-04–10` e `UX-04–06`.

## Premissas e Restrições Normativas

1. **Envio exclusivamente em raiz nua (`LOG-01`/`LOG-04`/`LOG-10`):** nenhuma expedição avança sem inspeção em raiz nua registrada, documentação obrigatória vinculada (`order_compliance_documents`) e zero incidentes bloqueantes (`order_incidents` ou `stock_incidents` de déficit `LOG-06`).
2. **Idempotência de etiqueta e saída física única (`LOG-04`/`LOG-05`):** intenção durável `LABEL_PENDING` antes da chamada HTTP ao Melhor Envio (sempre fora de transação/lock); timeout concilia via `GET /api/v2/me/orders/{id}` antes de nova contratação; reimpressão devolve URL existente sem nova compra; etiqueta `CANCELLED` nunca é impressa; baixa física (`SHIPMENT`: `physical_qty -= q`, `sold_qty -= q`) ocorre **uma única vez** no handoff confirmado; no máximo 1 expedição ativa por pedido (`uq_shipments_single_active_order`).
3. **Estornos sob autorização `ADMIN` (`COM-09`):** `MANAGER` opera pedidos, expedição e atendimento; **somente `ADMIN`** autoriza/executa `RefundRequest` (`REQUESTED → AUTHORIZED → PROCESSING → CONFIRMED | FAILED | UNKNOWN`) e acessa custos/relatórios financeiros/CSV (`LOG-09`). Devolução só reintegra ao estoque se inspecionada como apta (`UNIQUE` somente o mesmo exemplar).
4. **Comunicação seletiva (`LOG-08`):** `Meus Pedidos` é fonte primária; e-mail via `outbox` durável (retentativas 5 min, 30 min, 2 h) apenas para pendência acionável ou obrigação legal — nunca para rejeição de pagamento ou status rotineiro.
5. **Homologação honesta (`FIN-04`):** testes automatizados usam PostgreSQL `18.7` + `wiremock` + Vitest; homologação real em sandbox/produção (Melhor Envio etiquetas, Mercado Pago estornos, Gmail SMTP) permanece explicitamente marcada para validação com credenciais reais.

---

## Divisão em 4 PRs Verticais

| PR | Branch | Escopo | Migração |
|---|---|---|---|
| **5A** | `feature/onda-5a-expedicao-etiquetas-rastreamento` | `Shipment` FSM (`LOG-05`), documentação obrigatória (`LOG-10`), bloqueio por `LOG-06`, adaptador Melhor Envio etiquetas/rastreamento/cancelamento (`cart → checkout → generate → print → orders/{id} → cancel`), baixa física única `SHIPMENT`, APIs `/api/v1/admin/orders*` e `/api/v1/admin/shipments*`, rastreamento na área do cliente e worker 6 h | `0007_shipments_and_compliance.sql` |
| **5B** | `feature/onda-5b-cancelamento-estornos-devolucoes` | `COM-09`: solicitação de cancelamento/devolução, inspeção de retorno apto/inapto (`RETURN` vs perda), `RefundRequest` FSM com autorização estrita `ADMIN`, limite acumulado ≤ valor capturado, adaptador Mercado Pago Refunds (`POST /v1/payments/{id}/refunds` + conciliação) e testes de concorrência cancelamento × pagamento × despacho | `0008_refunds_and_returns.sql` |
| **5C** | `feature/onda-5c-atendimento-notificacoes-financeiro` | `LOG-08`: `SupportTicket` (`OPEN`/`IN_PROGRESS`/`RESOLVED`), `email_outbox` durável (5m/30m/2h) + adaptador SMTP (Lettre/mock) para avisos acionáveis; `LOG-09`: financeiro operacional (`ADMIN`-only) com bruto, frete cobrado, taxas, estornos, líquido, custo etiqueta, diferença de frete, margem sem assumir custo ausente como zero e exportação CSV restrita | `0009_support_notifications_financial.sql` |
| **5D** | `feature/onda-5d-frontend-admin-operacao-cliente` | Portal Angular mobile-first (`/admin/pedidos`, `/admin/expedicao`, `/admin/atendimento`, `/admin/financeiro` com guarda RBAC estrita ocultando custos/estornos/CSV de `MANAGER`), rastreamento + abertura de atendimento em `/meus-pedidos/:id`, suíte Vitest e atualização honesta de `docs/BACKLOG.md` | — |
