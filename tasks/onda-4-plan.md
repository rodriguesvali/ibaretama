# Plano de Implementação — Onda 4: Carrinho, Merge, Frete, Checkout/Pedido/Reserva Atômicos e Pagamento Sandbox

**Especificação de origem:** [docs/BACKLOG.md](file:///workspaces/ibaretama/docs/BACKLOG.md) (`FIN-01 — Onda 4`, `E06`, `E07`), [docs/PRODUCT.md](file:///workspaces/ibaretama/docs/PRODUCT.md) (`COM-01`–`COM-08`, `COM-10`, `DOM-08`, `DOM-09`, `LOG-01`–`LOG-03`, `UX-01`–`UX-06`), [docs/ARCHITECTURE.md](file:///workspaces/ibaretama/docs/ARCHITECTURE.md) (`ADR-002`, `ADR-003`, `ADR-008`, `ADR-018`, `ADR-024`, `DOM-10`, `DAT-01`–`DAT-05`) e [AGENTS.md](file:///workspaces/ibaretama/AGENTS.md).

**Nota sobre arquivos de planejamento:** [tasks/plan.md](file:///workspaces/ibaretama/tasks/plan.md), [tasks/todo.md](file:///workspaces/ibaretama/tasks/todo.md), [tasks/onda-1-plan.md](file:///workspaces/ibaretama/tasks/onda-1-plan.md), [tasks/onda-1-todo.md](file:///workspaces/ibaretama/tasks/onda-1-todo.md), [tasks/onda-2-plan.md](file:///workspaces/ibaretama/tasks/onda-2-plan.md), [tasks/onda-2-todo.md](file:///workspaces/ibaretama/tasks/onda-2-todo.md), [tasks/onda-3-plan.md](file:///workspaces/ibaretama/tasks/onda-3-plan.md) e [tasks/onda-3-todo.md](file:///workspaces/ibaretama/tasks/onda-3-todo.md) foram preservados intactos.

---

## Visão Geral

A **Onda 4** entrega o núcleo transacional completo de compra da loja Ibaretama, integrando quatro contextos delimitados (`Checkout`, `Shipping`, `Orders` e `Payments`) aos contextos já entregues nas Ondas 1–3 (`Identity`, `Catalog` e `Inventory`/`StockReservation`):

1. **Carrinho Persistente e Merge Transacional (`COM-01` / `COM-02`):** `Cart` Aggregate Root em PostgreSQL com cookie opaco separado da sessão (`ibaretama_cart`, `HttpOnly`, `Secure`, `SameSite=Lax`, apenas hash SHA-256 no banco), validação de demanda agregada por SKU (avulsas + kits), detecção explícita de divergências de preço/promoção/composição de kit/estoque com aceite explícito, merge atômico e idempotente no login Google (`POST /api/v1/auth/google`), e worker de expiração de 30 dias.
2. **Empacotamento Raiz Nua, Elegibilidade Positiva e Cotação de Frete (`LOG-01` / `LOG-02` / `LOG-03`):** perfis de caixas homologáveis versionados, consolidação de componentes sem dupla embalagem em volume único, lista positiva fail-closed de rotas/serviços autorizados para envio exclusivamente em raiz nua, porta `ShippingProvider` + adaptador HTTP oficial **Melhor Envio** (`POST /api/v2/me/shipment/calculate` com `volumes[]`, `Authorization: Bearer` e `User-Agent` obrigatório) validado com `wiremock` + sandbox real, e `CheckoutQuote` versionada por hash com validade máxima de 10 minutos.
3. **Pedido Imutável, `ConfirmCheckout` Atômico e Pagamento Mercado Pago (`COM-03`–`COM-08` / `COM-10` / `DOM-08`):** `Order` com sequência legível (`IBA-00000001`), snapshots imutáveis (itens, composição de kit, imagem principal, endereço, frete, preços, termos) e FSM `COM-05`; `POST /api/v1/checkout/confirm` executando **na mesma transação ACID local** conversão do carrinho (`CONVERTED`), criação do pedido (`PENDING_PAYMENT`), criação da `StockReservation` (via `PgReservationRepository` da Onda 3, agora com `FOREIGN KEY (order_id) REFERENCES orders(id)`), movimentos `RESERVE` e intenção durável `PaymentIntent` — fazendo chamada de rede **somente após o commit**; porta `PaymentProvider` + adaptador **Mercado Pago Checkout Pro** (comparando `POST /v1/orders` vs `POST /checkout/preferences` conforme `COM-06`), webhook assinado HMAC-SHA256 (`x-signature` + `x-request-id` + `data.id`) com `payment_inbox` durável antes do `2xx`, consulta oficial fora de lock e integração do `PaymentReconciler` real no worker Tokio de 60 s.
4. **Vitrine de Compra Mobile-First (`UX-01`–`UX-06`):** `CartService` (Signals + badge sem `localStorage` como autoridade), `/carrinho`, `/checkout` (login Google, endereços, cotação definitiva, revisão integral com aviso de raiz nua, confirmação idempotente e redirecionamento Checkout Pro), `/checkout/retorno` (informativo, consultando estado oficial no backend) e `/meus-pedidos` + `/meus-pedidos/:id` (snapshots, timeline, retentativa de pagamento elegível e recuperação explícita em novo carrinho).

---

## Decisões Técnicas Verificadas (JEV)

1. **Fatiamento em 4 PRs sequenciais (`jev_decide` → `four_sequential_prs`, confiança `0.93`, 3/3 requisitos suportados):**
   - **PR 4A (`feature/onda-4a-carrinho-merge-com01-02`):** Migração `0004_carts.sql`, contexto `checkout` (`Cart` + divergências + aceite + cookie opaco + merge atômico no `POST /api/v1/auth/google` + expiração 30 d) e APIs `/api/v1/cart*` + OpenAPI 3.1. **100% local, sem dependência de contas externas.**
   - **PR 4B (`feature/onda-4b-frete-empacotamento-cotacao`):** Migração `0005_shipping_quotes_and_packaging.sql`, contexto `shipping` (perfis de caixa versionados `LOG-02`, elegibilidade positiva fail-closed `LOG-01`, porta `ShippingProvider`, adaptador oficial Melhor Envio `POST /api/v2/me/shipment/calculate`, testes `wiremock`), `CheckoutQuote` versionada por hash (`POST /api/v1/shipping/quotes` e `POST /api/v1/checkout/quote`) e validação em sandbox Melhor Envio quando o token for fornecido.
   - **PR 4C (`feature/onda-4c-pedidos-confirmacao-pagamentos-mp`):** Migração `0006_orders_and_payments.sql` (incluindo `ALTER TABLE stock_reservations ADD CONSTRAINT fk_stock_reservations_order FOREIGN KEY (order_id) REFERENCES orders(id)`), contexto `orders` (`Order` + snapshots + FSM + `GET /api/v1/me/orders*`), `ConfirmCheckout` atômico (`POST /api/v1/checkout/confirm`), contexto `payments` (`PaymentProvider` + adaptador Mercado Pago Checkout Pro + webhook HMAC-SHA256 + `payment_inbox` + substituição do `FailClosedUnconfiguredReconciler` pelo reconciliador real no worker de 60 s), testes `wiremock`/concorrência e validação em sandbox Mercado Pago quando credenciais forem fornecidas.
   - **PR 4D (`feature/onda-4d-frontend-carrinho-checkout-pedidos`):** Interface mobile-first Angular 22 (`/carrinho`, `/checkout`, `/checkout/retorno`, `/meus-pedidos`, `/meus-pedidos/:id`, indicador de carrinho na loja, orientação WebView YouTube `UX-03`), testes Vitest e atualização honesta de `docs/BACKLOG.md`.
2. **Migrações incrementais por PR (`jev_decide` → `incremental_migrations_per_pr`, confiança `1.00`, 3/3 requisitos suportados):**
   - `0004_carts.sql` (PR 4A), `0005_shipping_quotes_and_packaging.sql` (PR 4B) e `0006_orders_and_payments.sql` (PR 4C), evitando tabelas ociosas antecipadas e validando sempre migração do zero e upgrade incremental (`DAT-01`).
3. **Estratégia de contas sandbox (`jev_decide` → `parallel_accounts_and_wiremock_then_sandbox`, confiança `1.00`, 3/3 requisitos suportados):**
   - Não bloquear o PR 4A aguardando contas externas. Solicitar desde já a preparação das contas sandbox (**SuperFrete Sandbox** para PR 4B e **Mercado Pago Sandbox** para PR 4C) para o usuário providenciar em paralelo; testar determinísticamente todos os adaptadores com `wiremock` na CI e executar checkpoint explícito de homologação sandbox real assim que os tokens estiverem configurados em `.env` (sem jamais declarar homologação sem evidência real).

---

## Contas Sandbox que Serão Necessárias na Onda 4

> **Quando cada uma será usada:** o **PR 4A** roda 100% localmente hoje; o **Melhor Envio Sandbox** entra na homologação do **PR 4B** e o **Mercado Pago Sandbox** entra na homologação do **PR 4C**. Nenhuma credencial deve ser versionada (apenas no `.env` local).

1. **Melhor Envio Sandbox (para PR 4B — Cotação de frete, ADR-002 atualizado em 27/12/2026):**
   - Variáveis previstas em `.env` (OAuth 2.0): `MELHOR_ENVIO_BASE_URL=https://sandbox.melhorenvio.com.br`, `MELHOR_ENVIO_CLIENT_ID`, `MELHOR_ENVIO_CLIENT_SECRET`, `MELHOR_ENVIO_REDIRECT_URI=http://localhost:8080/api/v1/admin/shipping/melhor-envio/callback`, `MELHOR_ENVIO_USER_AGENT="Ibaretama (email-tecnico)"`, `SHIPPING_ORIGIN_POSTAL_CODE` (CEP de origem da loja, 8 dígitos).
2. **Mercado Pago Sandbox (para PR 4C — Checkout Pro + Webhook assinado):**
   - Variáveis previstas em `.env`: `MERCADOPAGO_BASE_URL=https://api.mercadopago.com`, `MERCADOPAGO_ACCESS_TOKEN` (credencial de **teste/sandbox** `TEST-...`), `MERCADOPAGO_WEBHOOK_SECRET` (assinatura secreta do webhook) e variante selecionada na POC (`MERCADOPAGO_CHECKOUT_MODE=orders|preferences`, avaliando `POST /v1/orders` primeiro conforme `COM-06`).

---

## Grafo de Dependências

```text
=== PR 4A: feature/onda-4a-carrinho-merge-com01-02 (100% local) ===
[Task 1] Migração 0004_carts.sql (carts, cart_items, índices parciais únicos COM-01/02)
    └──► [Task 2] Domínio puro Cart + detecção de divergências + consolidação de demanda SKU/KIT
             └──► [Task 3] PgCartRepository + CartService + merge atômico no login Google (COM-02) + worker expiração 30d
                      └──► [Task 4] Endpoints REST /api/v1/cart* (cookie opaco SHA-256, CSRF, OpenAPI 3.1)
                           └──► [Checkpoint 4A] PR 4A revisado e integrado à main

=== PR 4B: feature/onda-4b-frete-empacotamento-cotacao ===
[Task 5] Migração 0005_shipping_quotes_and_packaging.sql (box_profiles, shipping_eligibility_rules, shipping_quotes, checkout_quotes)
    └──► [Task 6] Domínio puro LOG-01/02/03 (empacotamento conservador volume único + elegibilidade positiva fail-closed)
             └──► [Task 7] Porta ShippingProvider + MelhorEnvioAdapter (POST /api/v2/me/shipment/calculate + wiremock) + CheckoutQuoteService
                      └──► [Task 8] Endpoints REST /api/v1/shipping/quotes e /api/v1/checkout/quote + OpenAPI 3.1 + teste sandbox Melhor Envio
                           └──► [Checkpoint 4B] PR 4B revisado e integrado à main

=== PR 4C: feature/onda-4c-pedidos-confirmacao-pagamentos-mp ===
[Task 9] Migração 0006_orders_and_payments.sql (orders + seq IBA-*, snapshots, payment_intents/attempts/effects/inbox + FK stock_reservations.order_id)
    └──► [Task 10] Contexto Orders (domínio FSM COM-05, snapshots imutáveis, PgOrderRepository, GET /api/v1/me/orders*)
             └──► [Task 11] ConfirmCheckout atômico (POST /api/v1/checkout/confirm: Cart->Order->StockReservation->PaymentIntent ACID + rede pós-commit)
                      └──► [Task 12] Contexto Payments (PaymentProvider + MercadoPagoAdapter + webhook HMAC-SHA256 + payment_inbox + worker reconciliador real + wiremock/sandbox)
                           └──► [Checkpoint 4C] PR 4C revisado e integrado à main

=== PR 4D: feature/onda-4d-frontend-carrinho-checkout-pedidos ===
[Task 13] Serviços Angular (CartService com Signals + badge, ShippingService, CheckoutService, OrdersService)
    ├──► [Task 14] Tela /carrinho mobile-first + botões "Adicionar ao carrinho" na loja + orientação WebView YouTube (UX-03)
    ├──► [Task 15] Telas /checkout, /checkout/retorno e /meus-pedidos/:id (endereços, cotação, revisão, pagamento hospedado, timeline, recuperação)
    └──► [Task 16] Suíte Vitest completa, CI backend+frontend+audits e atualização honesta de docs/BACKLOG.md
         └──► [Checkpoint 4D] PR 4D revisado e integrado à main (Fechamento Onda 4)
```

---

## Lista de Tarefas (Resumo)

O detalhamento completo com critérios de aceite, comandos de verificação e arquivos previstos está em [tasks/onda-4-todo.md](file:///workspaces/ibaretama/tasks/onda-4-todo.md).

### PR 4A — Carrinho Persistente e Merge Transacional (`feature/onda-4a-carrinho-merge-com01-02`)
- [x] **Task 1:** Criar migração `0004_carts.sql` e testes de schema/unicidade parcial (`DAT-01`/`DAT-02`)
- [x] **Task 2:** Implementar domínio puro `Cart` (`COM-01`: FSM, consolidação de demanda SKU/KIT, detecção de divergências e aceite)
- [x] **Task 3:** Implementar `PgCartRepository`, `CartService`, merge atômico no `POST /api/v1/auth/google` (`COM-02`) e limpeza/expiração 30 d
- [x] **Task 4:** Expor endpoints `/api/v1/cart*` (cookie opaco SHA-256 separado da sessão, controle de versão `409`, OpenAPI 3.1) e testes HTTP

### PR 4B — Empacotamento Raiz Nua, Elegibilidade e Cotação Melhor Envio (`feature/onda-4b-frete-empacotamento-cotacao`)
- [x] **Task 5:** Criar migração `0005_shipping_quotes_and_packaging.sql` (caixas versionadas, lista positiva de rotas/serviços, cotações)
- [x] **Task 6:** Implementar domínio puro de empacotamento volume único (`LOG-02`) e elegibilidade positiva fail-closed (`LOG-01`)
- [x] **Task 7:** Implementar `ShippingProvider`, `MelhorEnvioShippingAdapter` (`POST /api/v2/me/shipment/calculate`, `wiremock`) e `CheckoutQuoteService` (hash + TTL ≤ 10 min)
- [x] **Task 8:** Expor `/api/v1/shipping/quotes` e `/api/v1/checkout/quote` + OpenAPI 3.1 + testes HTTP/wiremock (+ smoke sandbox Melhor Envio pronto para token)

### PR 4C — Pedidos, `ConfirmCheckout` Atômico e Pagamento Mercado Pago (`feature/onda-4c-pedidos-confirmacao-pagamentos-mp`)
- [ ] **Task 9:** Criar migração `0006_orders_and_payments.sql` (tabelas `orders*`, `payment_*`, sequência `IBA-`, e FK em `stock_reservations.order_id`)
- [ ] **Task 10:** Implementar contexto `Orders` (`COM-04`/`COM-05`: snapshots imutáveis, FSM, `GET /api/v1/me/orders*` com propriedade estrita)
- [ ] **Task 11:** Implementar `ConfirmCheckout` atômico (`POST /api/v1/checkout/confirm` + concorrência avulsa vs `KIT` ponta a ponta + idempotência `DAT-03`)
- [ ] **Task 12:** Implementar contexto `Payments` (`PaymentProvider`, `MercadoPagoPaymentAdapter` `Orders`/`Preferences`, webhook HMAC-SHA256 + `payment_inbox`, `PaymentReconciler` real no worker de 60 s, `wiremock` + smoke sandbox Mercado Pago)

### PR 4D — Frontend Mobile-First de Carrinho, Checkout e Meus Pedidos (`feature/onda-4d-frontend-carrinho-checkout-pedidos`)
- [ ] **Task 13:** Criar serviços/modelos Angular (`CartService`, `CheckoutService`, `OrdersService`) e contador reativo de carrinho na loja
- [ ] **Task 14:** Implementar `/carrinho` mobile-first, adição ao carrinho em `/produtos/:slug` e `/stands/:slug`, divergências + aceite, cotação estimada por CEP e aviso WebView YouTube (`UX-03`)
- [ ] **Task 15:** Implementar `/checkout` (endereços, cotação definitiva, revisão integral com aviso raiz nua, confirmação idempotente), `/checkout/retorno` e `/meus-pedidos*`
- [ ] **Task 16:** Consolidar testes Vitest, verificação CI completa backend+frontend e atualização honesta de `docs/BACKLOG.md`

---

## Riscos e Mitigações

| Risco | Impacto | Mitigação |
|---|---|---|
| Chamada de rede ao Mercado Pago ou Melhor Envio mantida dentro de transação/lock PostgreSQL (`DOM-10`) | Alto | `ConfirmCheckout` commita `Cart -> CONVERTED`, `Order`, `StockReservation`, `RESERVE` e `PaymentIntent` primeiro e só dispara HTTP ao Mercado Pago **após o commit**; timeout/erro preserva o pedido `PENDING_PAYMENT` com retomada idempotente segura. |
| Diferenças entre `POST /v1/orders` e `POST /checkout/preferences` na conta Mercado Pago (`COM-06`) | Alto | Isolar a escolha atrás da porta `PaymentProvider` e validar na POC sandbox com a conta real antes de declarar homologação; nunca presumir equivalência de campos de expiração ou vencimento de PIX. |
| Liberação indevida de frete para rotas/serviços sem autorização para plantas vivas em raiz nua (`LOG-01`) | Alto | Lista positiva explícita em banco (`shipping_eligibility_rules`) fail-closed por padrão: qualquer serviço/UF não listado é filtrado e impede confirmação do checkout. |
| Duplicação de itens no merge repetido ou exposição de carrinho autenticado após logout (`COM-02`) | Alto | Invalidar cookie anônimo + marcar carrinho anônimo como `EXPIRED (MERGED)` na mesma transação do login Google; logout limpa sessão e nunca reutiliza carrinho do cliente anterior. |
| Vazamento de dados pessoais ou segredos de pagamento em logs/auditoria (`DAT-06`) | Alto | Nunca logar `MERCADOPAGO_ACCESS_TOKEN`, `MERCADOPAGO_WEBHOOK_SECRET`, `MELHOR_ENVIO_API_TOKEN`, cookie bruto do carrinho, payload completo de webhook ou CPF/endereço completo; testar sanitização na suíte. |

---

## Premissas e Alinhamento Antes de Iniciar

**Premissas assumidas:**
1. O fatiamento em **4 PRs sequenciais (`4A → 4B → 4C → 4D`)** com migrações incrementais (`0004`, `0005`, `0006`) está alinhado ao GitHub Flow (`ADR-016`) já usado nas Ondas 1–3.
2. O **PR 4A (Carrinho + Merge)** começa imediatamente em modo 100% local enquanto as contas sandbox (**SuperFrete** para o PR 4B e **Mercado Pago** para o PR 4C) são providenciadas em paralelo.
3. Os endpoints reais de produção/vendas permanecem bloqueados pelos gates `FIN-04` (mesmo após validação sandbox na Onda 4); emissão de etiqueta/despacho (`LOG-04`/`LOG-05`) e estornos/atendimento (`COM-09`/`LOG-08`) permanecem no escopo da **Onda 5**.

**Confirmação solicitada:**
1. Aprova o plano da **Onda 4** em 4 PRs (`4A → 4B → 4C → 4D`) para iniciarmos imediatamente pelo **PR 4A (`feature/onda-4a-carrinho-merge-com01-02`)**?
2. Deseja que eu já envie o passo a passo de criação das contas sandbox do **SuperFrete** e **Mercado Pago** agora, ou prefere que eu envie quando chegarmos ao checkpoint de cada integração (`4B` e `4C`)?
