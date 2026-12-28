# Evidência — POC Viva Mercado Pago Checkout Pro (`COM-06` / `COM-07` / `COM-08` / `COM-09`)

**Data:** 28/12/2026  
**Branch:** `feature/mercadopago-orders-homologation`  
**Referência:** `docs/PRODUCT.md` (`COM-06` a `COM-09`), `docs/ARCHITECTURE.md` (`ADR-003`, `ADR-008`, `ADR-025`), `docs/HOMOLOGATION-FIN-04.md`.

> **Escopo desta evidência:** comprova a execução da POC viva em sandbox comparando **Orders API (`/v1/orders`)** versus **Preferences API (`/checkout/preferences`)**, selecionando **`Orders API` (`MERCADOPAGO_MODE=orders`)** como variante única oficial e validando os ajustes do adaptador no backend. **Homologação completa `FIN-04` permanece aberta** até conclusão de webhook assinado vivo em HTTPS, compra real de conta teste (PIX e cartão até 3x), estorno total/parcial vivo e validação das tarifas comerciais na conta de produção.

---

## 1. Comparativo Vivo em Sandbox (`Orders` vs `Preferences`)

| Critério (`COM-06`–`09`) | Orders API (`POST /v1/orders`) | Preferences API (`POST /checkout/preferences`) |
|---|---|---|
| Criação de Checkout Pro hospedado (`checkout_url`) | **201 Created** (`processing_mode: "manual"`) | **201 Created** (`sandbox_init_point` / `init_point`) |
| Expiração alinhada à reserva (`30 min`) | **Validado** (`expiration_time: "PT30M"`) | **Validado** (`expires: true`, `expiration_date_to`) |
| Parcelamento até 3x + exclusão de boleto (`ticket`) | **Validado** (`config.payment_method: { max_installments: 3, not_allowed_types: ["ticket"] }`) | **Validado** (`payment_methods.installments: 3`, `excluded_payment_types: [{ id: "ticket" }]`) |
| Retorno em `http://localhost:4200` (dev) | **201 Created** (omitindo `auto_return` fora de HTTPS) | **201 Created** apenas omitindo `auto_return` (retorna `400 invalid_auto_return` se `auto_return: "approved"` com `http://localhost`) |
| Consulta oficial por ID e por `external_reference` | **200 OK** (`GET /v1/orders/{id}` e `GET /v1/orders?external_reference=...&begin_date=...&end_date=...&limit=10`), retornando `user_id` (conta recebedora), `currency: "BRL"` e `total_amount` | **200 OK** (`GET /v1/payments/search?external_reference=...`) |
| Cancelamento explícito de sessão não paga (`COM-06` / `COM-09`) | **200 OK** (`POST /v1/orders/{id}/cancel` → `status: "canceled"`, permitindo comprovação de `ClosedCheckout` antes de liberar reserva) | **Não suportado nativamente** para encerramento explícito de sessão |

### Decisão (`COM-06`)
Selecionada a **Orders API (`MERCADOPAGO_MODE=orders`)** como variante oficial única do Checkout Pro hospedado no Ibaretama.

---

## 2. Ajustes Implementados e Verificados

1. **`backend/src/payments/adapters/outbound/mercadopago.rs`:**
   - Corrigido `create_via_orders_api` para o contrato oficial validado em sandbox: `processing_mode: "manual"`, `expiration_time: "PT{1..30}M"`, `config.payment_method: { max_installments: 3, not_allowed_types: ["ticket"] }`, e `config.online.auto_return = "approved"` somente quando `return_base_url` usar `https://`.
   - Adicionado `cancel_checkout_session` (`POST /v1/orders/{id}/cancel`) para invalidar tentativas em aberto (`status: "created"`) antes de liberar reservas em cancelamentos pré-pagamento (`COM-06`/`COM-09`).
   - Adaptados `create_refund` e `list_refunds` para a Orders API (`POST /v1/orders/{order_id}/refund` com corpo vazio para estorno total ou `transactions` para parcial, e leitura de reembolsos via `GET /v1/orders/{order_id}`), mantendo compatibilidade com `/v1/payments/{id}/refunds` quando não houver `provider_order_id`.
   - Extração do identificador da conta recebedora (`user_id` / `collector_id`) nos vereditos aprovados.
2. **`backend/src/payments/domain/mod.rs` & `pg_payment_repository.rs`:**
   - Validação explícita de conta recebedora (`expected_collector_id`) em `validate_approved_payment_integrity`, rejeitando divergência com `MISMATCH_REJECTED` e incidente bloqueante `AMOUNT_OR_CURRENCY_MISMATCH`.
3. **`backend/src/bootstrap/config.rs` & `main.rs` & `compose.prod.yml`:**
   - Adicionada variável `MERCADOPAGO_COLLECTOR_ID` e validação fail-fast no startup em `APP_ENV=production` (`PaymentConfig::validate_for_env`), exigindo `MERCADOPAGO_ACCESS_TOKEN`, `MERCADOPAGO_WEBHOOK_SECRET`, `MERCADOPAGO_COLLECTOR_ID` e `MERCADOPAGO_USE_SANDBOX_INIT_POINT=false`.
4. **`.env.example`:**
   - Adicionado `MERCADOPAGO_COLLECTOR_ID` e corrigidas as aspas de `MELHOR_ENVIO_USER_AGENT` para compatibilidade com `dotenvy`.

---

## 3. Evidência Automatizada e Sandbox Reproduzível

- `cargo fmt --manifest-path backend/Cargo.toml --all -- --check`: **OK**
- `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`: **OK (0 avisos)**
- `cargo test --manifest-path backend/Cargo.toml --locked`: **149 testes passando (`0 failed`, `2 ignored`)**, incluindo novos testes:
  - `production_payment_config_requires_credentials_collector_and_disables_sandbox`
  - `approved_payment_integrity_rejects_amount_currency_collector_or_reference_mismatch`
  - `orders_api_schema_cancel_and_collector_id_validation_wiremock`
  - `orders_api_refund_and_reconciliation_wiremock`
- POC viva em sandbox (`live_mercadopago_sandbox_orders_vs_preferences_poc`):
  - `Preferences OK` (`201 Created`)
  - `Orders OK` (`201 Created`, `checkout_url` gerado)
  - `Orders GET verdict: Pending { provider_status: "created", ... }`
  - `Orders CANCEL verdict: ClosedCheckout { provider_status: "canceled", ... }`

---

## 4. Pendências Restantes para Fechar o Gate Mercado Pago (`FIN-04`)

- [ ] Configurar URL HTTPS de webhook no painel Mercado Pago Developers (evento **Order**), preencher `MERCADOPAGO_WEBHOOK_SECRET` e validar entrega real assinada (`x-signature` HMAC-SHA256) até `PAID` + baixa comercial.
- [ ] Executar compra completa no sandbox com conta de teste compradora em **PIX** e **Cartão (até 3x)**, incluindo rejeição + `retry-payment` e expiração de 30 min.
- [ ] Executar **estorno total e parcial vivo** no sandbox via painel Admin (`ADMIN`-only) e confirmar conciliação no painel do Mercado Pago.
- [ ] Registrar tarifas efetivas e prazos da conta real de produção e repetir validação controlada no piloto (`FIN-03` / `FIN-04`).
