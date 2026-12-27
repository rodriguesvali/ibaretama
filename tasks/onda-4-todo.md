# Lista de Tarefas — Onda 4: Carrinho, Merge, Frete, Checkout/Pedido/Reserva Atômicos e Pagamento Sandbox

Plano de referência: [tasks/onda-4-plan.md](file:///workspaces/ibaretama/tasks/onda-4-plan.md)

---

# PR 4A — Carrinho Persistente e Merge Transacional (`feature/onda-4a-carrinho-merge-com01-02`)

## Task 1: Criar migração `0004_carts.sql` (`DAT-01`/`DAT-02`/`COM-01`/`COM-02`)

**Description:** Criar branch `feature/onda-4a-carrinho-merge-com01-02` a partir de `main` e adicionar `backend/migrations/0004_carts.sql`:
- Enum `cart_status` (`ACTIVE`, `CONVERTED`, `EXPIRED`) e `cart_expire_reason` (`INACTIVITY`, `MERGED`).
- Tabela `carts` (`id UUID PK`, `customer_id UUID REFERENCES users(id)`, `anonymous_token_hash CHAR(64)` — apenas SHA-256 do token opaco, nunca o token em claro —, `status cart_status`, `expire_reason`, `version BIGINT >= 1`, `last_activity_at TIMESTAMPTZ`, `expires_at TIMESTAMPTZ`, `converted_at`, `created_at`, `updated_at`).
- Índices parciais únicos `uq_carts_active_customer` (`customer_id WHERE status = 'ACTIVE' AND customer_id IS NOT NULL`) e `uq_carts_active_anonymous_token` (`anonymous_token_hash WHERE status = 'ACTIVE' AND anonymous_token_hash IS NOT NULL`).
- Tabela `cart_items` (`id UUID PK`, `cart_id UUID REFERENCES carts(id) ON DELETE CASCADE`, `product_id UUID REFERENCES products(id) ON DELETE RESTRICT`, `quantity INTEGER > 0`, `seen_unit_price NUMERIC(14,2) > 0`, `seen_promo_applied BOOLEAN`, `seen_promo_ends_at TIMESTAMPTZ`, `seen_kit_composition_hash TEXT`, `origin_stand_id UUID REFERENCES stands(id) ON DELETE SET NULL`, `created_at`, `updated_at`, `UNIQUE (cart_id, product_id)`).

**Acceptance criteria:**
- [x] `0004_carts.sql` aplica limpa do zero e sobre `0001..0003` no PostgreSQL `18.7`.
- [x] Índices parciais garantem no máximo 1 carrinho `ACTIVE` por cliente e por token anônimo, permitindo múltiplos carrinhos históricos `CONVERTED`/`EXPIRED`.
- [x] `UNIQUE (cart_id, product_id)` e `quantity > 0` são impostos pelo banco.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test cart_migrations`
- [x] Lint: `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`

**Dependencies:** Onda 3 integrada na `main`

**Files likely touched:**
- `backend/migrations/0004_carts.sql`
- `backend/tests/cart_migrations.rs`

**Estimated scope:** S (2 arquivos)

---

## Task 2: Implementar domínio puro `Cart` e detecção de divergências (`COM-01`)

**Description:** Criar `backend/src/checkout/domain/cart.rs` (100% puro Rust, sem Axum/SQLx):
- `CartStatus` (`ACTIVE`, `CONVERTED`, `EXPIRED` com terminais imutáveis), `Cart`, `CartItem`, `CartDivergence` (`PriceChanged`, `PromoChanged`, `KitCompositionChanged`, `InsufficientStock`, `OutOfStock`, `ProductUnavailable`).
- Função pura `compute_kit_composition_hash(components: &[(Uuid, i32)]) -> String` (SHA-256 determinístico ordenado por `Uuid`).
- Função pura `evaluate_cart_state(...)` que consolida demanda agregada por SKU (avulsas + kits), detecta todas as divergências comparando oferta vista (`seen_*`) com estado vigente do catálogo/estoque, **sem remover itens nem alterar quantidades silenciosamente**, e calcula subtotais e total em `rust_decimal::Decimal` (half-up, 2 casas, `ADR-024`).
- Função pura `plan_cart_merge(anon_items, customer_items, product_modalities)` implementando `COM-02`: soma `STANDARD`/`KIT`, limita `UNIQUE` a no máximo 1 unidade, preserva itens indisponíveis com aviso e força flag de revisão quando ofertas divergirem.

**Acceptance criteria:**
- [x] Testes unitários cobrem todas as divergências (incluindo troca de componente de kit mantendo o mesmo preço!), demanda agregada avulsa+kit, limite de 1 unidade para `UNIQUE` e cálculo de merge `COM-02`.
- [x] Conversão e expiração são terminais; nunca existe estado `EMPTY`.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --lib checkout::domain`
- [x] Lint: `cargo clippy --all-targets -- -D warnings`

**Dependencies:** None

**Files likely touched:**
- `backend/src/checkout/mod.rs`
- `backend/src/checkout/domain/mod.rs`
- `backend/src/checkout/domain/cart.rs`
- `backend/src/lib.rs`

**Estimated scope:** M (4 arquivos)

---

## Task 3: Implementar `PgCartRepository`, `CartService`, Merge no Login Google (`COM-02`) e Expiração 30 d

**Description:** Implementar portas, `CartService` e `PgCartRepository` em `backend/src/checkout/`:
- Criação sob demanda do carrinho anônimo no primeiro item (token aleatório 32 bytes base64url → SHA-256 no banco; `CartId` isolado não autoriza acesso).
- `get_cart`, `add_item` (consolida repetidos, rejeita indisponível/acima da disponibilidade agregada ou `UNIQUE > 1`), `update_item_quantity` (controle de versão monotônica com conflito `409`), `remove_item`, `clear_cart`, `accept_divergences` (atualiza `seen_*` somente mediante ação explícita de aceite, nunca na consulta).
- `merge_anonymous_cart_on_login(anon_token_hash, customer_id, now)` invocado na transação/fluxo de `POST /api/v1/auth/google`:
  - Cliente sem carrinho `ACTIVE`: vincula o anônimo ao cliente, remove `anonymous_token_hash` e mantém `ACTIVE`.
  - Cliente com carrinho `ACTIVE`: aplica `plan_cart_merge`, marca somente a origem anônima como `EXPIRED (MERGED)` e incrementa versão; login repetido é idempotente e nunca duplica itens.
- Ciclo de expiração (30 dias sem alteração significativa → `EXPIRED (INACTIVITY)`) e purga após +30 dias sem referências (`COM-02`).

**Acceptance criteria:**
- [x] Trocar componente de um kit mantendo preço e consultar carrinho duas vezes mantém a divergência até `accept_divergences` explícito (`COM-01`).
- [x] Merge com e sem carrinho prévio do cliente + login repetido não duplica itens; conflito de versão concorrente retorna `409`.
- [x] Expiração de carrinho inativo após 30 dias funciona de forma idempotente.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test cart_use_cases`
- [x] Lint: `cargo clippy --all-targets -- -D warnings`

**Dependencies:** Task 1, Task 2

**Files likely touched:**
- `backend/src/checkout/application/mod.rs`
- `backend/src/checkout/application/ports.rs`
- `backend/src/checkout/adapters/outbound/pg_cart_repository.rs`
- `backend/tests/cart_use_cases.rs`

**Estimated scope:** L (4 arquivos)

---

## Task 4: Expor APIs REST `/api/v1/cart*`, Cookie Anônimo Separado e Integração no Login (`COM-02`/`DAT-03`)

**Description:** Criar `backend/src/checkout/adapters/inbound/http.rs`, integrar no `bootstrap/mod.rs`, `bootstrap/openapi.rs` e no login/logout de `identity/adapters/inbound/http.rs`:
- Cookie `ibaretama_cart` separado da sessão (`HttpOnly`, `Secure` conforme config, `SameSite=Lax`, `Path=/`), criado no primeiro item anônimo e limpo após merge no login Google; logout limpa sessão sem expor carrinho do usuário anterior.
- Endpoints públicos/autenticados:
  - `GET /api/v1/cart` (retorna carrinho vigente + divergências + subtotais/total em strings decimais; retorna representação vazia sem criar linha anônima desnecessária).
  - `POST /api/v1/cart/items`, `PATCH /api/v1/cart/items/{product_id}` (com `expected_version`), `DELETE /api/v1/cart/items/{product_id}`, `DELETE /api/v1/cart` (esvaziar), `POST /api/v1/cart/accept-divergences`.
- Proteção CSRF para sessões autenticadas + validação de origem `Origin`/`Referer` em mutações anônimas + rate limit `DAT-05` + OpenAPI 3.1.

**Acceptance criteria:**
- [x] Carrinho anônimo funciona sem login, persiste no PostgreSQL e é unificado automaticamente no `POST /api/v1/auth/google` com limpeza do cookie anônimo.
- [x] Logout não deixa o carrinho do cliente acessível anonimamente; `CartId` isolado não concede acesso.
- [x] CI backend completo (`fmt`, `clippy -D warnings`, `cargo test --locked`, `cargo audit`) 100% verde.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test cart_http --test openapi`
- [x] CI local: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --locked && (cd backend && cargo audit)`

**Dependencies:** Task 3

**Files likely touched:**
- `backend/src/checkout/adapters/inbound/http.rs`
- `backend/src/identity/adapters/inbound/http.rs`
- `backend/src/bootstrap/mod.rs`
- `backend/src/bootstrap/openapi.rs`
- `backend/tests/cart_http.rs`

**Estimated scope:** M (5 arquivos)

---

## Checkpoint 4A: Fechamento do PR 4A (`feature/onda-4a-carrinho-merge-com01-02`)
- [x] Todos os cenários `COM-01`/`COM-02` e suíte backend completos verdes
- [x] PR 4A revisado, CI verde no GitHub Actions e integrado na `main`; rodar `graphify . --update`

---

# PR 4B — Empacotamento Raiz Nua, Elegibilidade e Cotação Melhor Envio (`feature/onda-4b-frete-empacotamento-cotacao`)

## Task 5: Criar migração `0005_shipping_quotes_and_packaging.sql` (`DAT-01`/`LOG-01`/`LOG-02`/`LOG-03`)

**Description:** Criar branch `feature/onda-4b-frete-empacotamento-cotacao` a partir de `main` e adicionar `backend/migrations/0005_shipping_quotes_and_packaging.sql`:
- `box_profiles` (perfis versionados de caixas homologáveis: `id`, `code`, `rule_version`, `inner_length_cm`, `inner_width_cm`, `inner_height_cm`, `outer_length_cm`, `outer_width_cm`, `outer_height_cm`, `tare_grams`, `max_gross_weight_grams`, `protection_margin_grams`, `is_active`, seed inicial conservador configurável).
- `shipping_eligibility_rules` (lista positiva `LOG-01` fail-closed: `provider_code`, `service_code`, `service_name`, `allowed_origin_state`, `allowed_destination_states TEXT[]`, `bare_root_confirmed BOOLEAN`, `max_transit_days`, `is_active`, `evidence_note` — por padrão exige `is_active = TRUE` explícito para liberar serviço/rota).
- `shipping_quotes` (cotações persistidas com `id`, `cart_id`, `customer_id`, `destination_postal_code`, `box_profile_id`, `packaging_rule_version`, `package_snapshot JSONB`, `options JSONB`, `provider_code`, `expires_at`, `created_at`).
- `checkout_quotes` (oferta comercial consolidada versionada por `quote_hash` combinando `cart_id`, `cart_version`, `shipping_quote_id`, `selected_service_code`, `items_subtotal`, `shipping_price`, `total_amount`, `address_id`, `expires_at <= 10 min`).
- `shipping_provider_oauth_tokens` (persistência segura dos tokens OAuth 2.0 do provedor de frete: `access_token` 30 dias, `refresh_token` 45 dias, `scopes`, `expires_at`, `refresh_expires_at`, `updated_by`, `updated_at`, nunca auditados ou expostos em HTTP).

**Acceptance criteria:**
- [x] `0005_shipping_quotes_and_packaging.sql` aplica limpa do zero e sobre `0001..0004`.
- [x] Constraints impedem dimensões/pesos ≤ 0, CEP fora de 8 dígitos e valores monetários negativos.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test shipping_migrations`
- [x] Lint: `cargo clippy --all-targets -- -D warnings`

**Dependencies:** Checkpoint 4A

**Files likely touched:**
- `backend/migrations/0005_shipping_quotes_and_packaging.sql`
- `backend/tests/shipping_migrations.rs`

**Estimated scope:** S (2 arquivos)

---

## Task 6: Implementar domínio puro de empacotamento (`LOG-02`) e elegibilidade positiva (`LOG-01`)

**Description:** Criar `backend/src/shipping/domain/` (puro Rust):
- Consolidação de itens físicos (expandindo componentes de `KIT` para somar plantas individuais **sem dupla embalagem**).
- Algoritmo conservador versionado de seleção da menor caixa ativa adequada (`select_single_volume_box`): valida peso bruto (soma das plantas + tara da caixa + proteção por planta ≤ `max_gross_weight_grams`), maior dimensão individual ≤ interior da caixa e volume empacotado com folga de proteção (ex.: fator de ocupação conservador ≤ 75%) ≤ volume interno da caixa; quando não couber em nenhuma caixa ativa, retorna `ShippingError::ExceedsSingleVolumeLimit` orientando dividir a compra (`LOG-02`).
- Filtro de elegibilidade positiva (`filter_eligible_options`): aceita **somente** serviços/destinos explicitamente autorizados na lista positiva; bloqueia qualquer rota/serviço desconhecido ou não autorizado (`LOG-01`).
- Validação de CEP brasileiro (`^[0-9]{8}$`) e cálculo de expiração de cotação (`min(now + 10 min, provider_expires_at)`).

**Acceptance criteria:**
- [x] Testes unitários provam consolidação avulsa + kit sem dupla embalagem, recusa limpa quando exceder a maior caixa, bloqueio fail-closed de rotas/serviços fora da lista positiva e teto de 10 minutos de validade.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --lib shipping::domain`
- [x] Lint: `cargo clippy --all-targets -- -D warnings`

**Dependencies:** Task 5

**Files likely touched:**
- `backend/src/shipping/mod.rs`
- `backend/src/shipping/domain/mod.rs`
- `backend/src/shipping/domain/packaging.rs`
- `backend/src/shipping/domain/eligibility.rs`
- `backend/src/lib.rs`

**Estimated scope:** M (5 arquivos)

---

## Task 7: Implementar `ShippingProvider`, `MelhorEnvioShippingAdapter` (`wiremock`) e `CheckoutQuoteService`

**Description:** Criar portas e adaptadores do contexto `shipping`:
- Porta outbound `ShippingProvider` (`quote_shipment(&ShippingQuoteRequest) -> Result<Vec<RawShippingOption>, ShippingError>`).
- `MelhorEnvioShippingAdapter` usando `reqwest` apontando para `MELHOR_ENVIO_BASE_URL` (padrão sandbox `https://sandbox.melhorenvio.com.br`) em `POST /api/v2/me/shipment/calculate`, com fluxo completo **OAuth 2.0** (`GET /oauth/authorize`, `POST /oauth/token` com `authorization_code` e `refresh_token` automático proativo 5 min antes do vencimento e em `401 Unauthenticated` serializado por mutex), fallback opcional para token estático, enviando `Authorization: Bearer`, `User-Agent: Ibaretama (email)`, `Accept: application/json`, `from.postal_code`, `to.postal_code`, `services` (somente códigos da lista positiva) e `volumes[]` (`weight` em kg, `height`/`width`/`length` em cm externos), com timeout explícito e parsing decimal seguro via `rust_decimal` (sem `f64`!).
- `ShippingQuoteService` e `CheckoutQuoteService`: executam consulta HTTP **fora de transações**, filtram pela elegibilidade positiva `LOG-01`, persistem `shipping_quotes` e `checkout_quotes` com hash canônico `quote_hash` (incluindo versão do carrinho, preços, composição dos kits, frete e endereço).
- Atualizar `ShippingConfig` (`bootstrap/config.rs`) e `.env.example` (sem segredos) com configurações opcionais do Melhor Envio (fail-closed limpo quando não configurado).

**Acceptance criteria:**
- [x] Testes `wiremock` validam headers obrigatórios (`Authorization`, `User-Agent`, `Accept`), `volumes[]`, parsing decimal exato, filtragem de serviços não elegíveis (ex.: PAC/J&T Express), tratamento de timeout/5xx (retornando `503` sem travar banco) e expiração ≤ 10 min.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test shipping_melhor_envio_wiremock`
- [x] Lint: `cargo clippy --all-targets -- -D warnings`

**Dependencies:** Task 6

**Files likely touched:**
- `backend/src/shipping/application/mod.rs`
- `backend/src/shipping/application/ports.rs`
- `backend/src/shipping/adapters/outbound/melhor_envio.rs`
- `backend/src/shipping/adapters/outbound/pg_shipping_repository.rs`
- `backend/src/bootstrap/config.rs`
- `backend/tests/shipping_melhor_envio_wiremock.rs`

**Estimated scope:** L (6 arquivos — dividir em 2 commits atômicos: adaptador + serviço)

---

## Task 8: Expor `/api/v1/shipping/quotes` e `/api/v1/checkout/quote` + OpenAPI 3.1 (+ Smoke Sandbox Melhor Envio)

**Description:** Criar `backend/src/shipping/adapters/inbound/http.rs` e registrar rotas:
- `POST /api/v1/shipping/quotes` (público ou autenticado: recebe `postal_code` e usa carrinho ativo para retornar opções elegíveis de frete estimado, peso/caixa calculados, prazo estimado e aviso de raiz nua).
- `POST /api/v1/checkout/quote` (autenticado: recebe `address_id` pertencente ao cliente + `shipping_quote_id`/`service_code`, revalida carrinho sem divergências pendentes, recota se CEP do endereço divergir e emite `CheckoutQuote` versionada com `quote_hash` e `expires_at`).
- Endpoints `ADMIN`-only para OAuth 2.0 do Melhor Envio: `GET /api/v1/admin/shipping/melhor-envio/status`, `GET /api/v1/admin/shipping/melhor-envio/authorize` (gera `state` CSPRNG na sessão) e `GET /api/v1/admin/shipping/melhor-envio/callback` (valida `state` em tempo constante, troca `code` e persiste tokens no PostgreSQL sem nunca retorná-los na resposta).
- Documentar schemas no OpenAPI 3.1 e adicionar teste de homologação sandbox opcional (`#[ignore]` executado explicitamente após autorização OAuth 2.0 no banco ou com `MELHOR_ENVIO_API_TOKEN`).

**Acceptance criteria:**
- [x] CEP inválido retorna `400`, rota/serviço não elegível retorna `422`/`409` sem oferecer frete, endereço de terceiros retorna `404`/`403`, divergência não aceita no carrinho bloqueia `POST /api/v1/checkout/quote` com `409`.
- [x] CI backend completo (`fmt`, `clippy -D warnings`, `cargo test --locked`, `cargo audit`) verde.
- [ ] *(Quando token sandbox Melhor Envio for fornecido)*: executar smoke sandbox real (`cargo test --test shipping_melhor_envio_wiremock -- --ignored --nocapture`) e registrar evidência sem segredos.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test shipping_http --test openapi`
- [x] CI local: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --locked && (cd backend && cargo audit)`

**Dependencies:** Task 7

**Files likely touched:**
- `backend/src/shipping/adapters/inbound/http.rs`
- `backend/src/bootstrap/mod.rs`
- `backend/src/bootstrap/openapi.rs`
- `backend/tests/shipping_http.rs`

**Estimated scope:** M (4 arquivos)

---

## Checkpoint 4B: Fechamento do PR 4B (`feature/onda-4b-frete-empacotamento-cotacao`)
- [x] Todos os cenários `LOG-01`/`LOG-02`/`LOG-03` e testes `wiremock` (+ sandbox Melhor Envio pronto via `--ignored` quando token disponível) verdes
- [ ] PR 4B revisado, CI verde no GitHub Actions e integrado na `main`; rodar `graphify . --update`

---

# PR 4C — Pedidos, `ConfirmCheckout` Atômico e Pagamento Mercado Pago (`feature/onda-4c-pedidos-confirmacao-pagamentos-mp`)

## Task 9: Criar migração `0006_orders_and_payments.sql` (`DAT-01`/`DAT-02`/`COM-04`–`COM-08`)

**Description:** Criar branch `feature/onda-4c-pedidos-confirmacao-pagamentos-mp` a partir de `main` e adicionar `backend/migrations/0006_orders_and_payments.sql`:
- Sequência `order_public_number_seq` para gerar `IBA-00000001`.
- Tabelas `Orders`: `orders` (`id`, `public_number UNIQUE`, `customer_id`, `cart_id UNIQUE`, `checkout_quote_id`, `status order_status`, `version`, `currency='BRL'`, `items_subtotal`, `shipping_amount`, `total_amount`, `address_snapshot JSONB`, `shipping_snapshot JSONB`, `terms_version`, `accepted_at`, `created_at`, `updated_at`), `order_items` (snapshot imutável de SKU, nome, modalidade, quantidade, preço unitário, subtotal, `primary_image_storage_key`), `order_kit_components` (snapshot da composição do kit na hora da compra), `order_events`, `order_incidents` (ocorrências bloqueantes independentes), `confirmation_keys` (`customer_id`, `idempotency_key`, `request_hash`, `order_id`, `UNIQUE(customer_id, idempotency_key)`).
- Adicionar **`ALTER TABLE stock_reservations ADD CONSTRAINT fk_stock_reservations_order FOREIGN KEY (order_id) REFERENCES orders(id) ON DELETE RESTRICT`** (fechando o vínculo `1:1` preparado na Onda 3!).
- Tabelas `Payments`: `payment_intents` (intenção durável criada na mesma transação do pedido), `payment_attempts` (FSM `CREATED`/`PENDING`/`APPROVED`/`REJECTED`/`CANCELLED`/`UNKNOWN`, `provider_reference`, `checkout_url`, `expires_at`, `idempotency_key`), `payment_effects` (unicidade de no máximo 1 cobrança aplicada ao pedido + registro de exceções financeiras para cobrança tardia/duplicada), `payment_inbox` (inbox durável de webhooks com `provider_event_id` / `x_request_id`, assinatura verificada, status `RECEIVED`/`PROCESSED`/`FAILED`, `next_attempt_at`).

**Acceptance criteria:**
- [x] `0006_orders_and_payments.sql` aplica limpa do zero e sobre `0001..0005`.
- [x] `orders.cart_id UNIQUE`, `payment_effects` de aplicação única por pedido e FK `stock_reservations.order_id -> orders.id` são garantidos no banco.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test orders_payments_migrations`
- [x] Lint: `cargo clippy --all-targets -- -D warnings`

**Dependencies:** Checkpoint 4B

**Files likely touched:**
- `backend/migrations/0006_orders_and_payments.sql`
- `backend/tests/orders_payments_migrations.rs`

**Estimated scope:** S (2 arquivos)

---

## Task 10: Implementar contexto `Orders` (`COM-04` / `COM-05` / `GET /api/v1/me/orders*`)

**Description:** Criar `backend/src/orders/` (Hexagonal + DDD):
- `OrderStatus` (`PENDING_PAYMENT`, `PAID`, `PREPARING`, `SHIPPED`, `DELIVERED`, `CANCELLED`) com matriz de transições `COM-05`, snapshots imutáveis (`OrderItemSnapshot`, `KitComponentSnapshot`, `AddressSnapshot`, `ShippingSnapshot`) e eventos de timeline.
- `PgOrderRepository` + `OrderService` + `GET /api/v1/me/orders`, `GET /api/v1/me/orders/{id}` e `POST /api/v1/me/orders/{id}/recover-cart` (recupera itens de pedido não concluído em novo carrinho revalidando catálogo/estoque sem reabrir reserva terminal, `COM-01`/`COM-02`).
- Propriedade estrita no servidor: cliente só enxerga os próprios pedidos (nunca custo interno, nunca pedidos de terceiros — `404`/`403`).

**Acceptance criteria:**
- [x] Alterar preço/nome/foto/endereço no catálogo ou perfil após a compra não altera em nada o snapshot do pedido (`COM-04`).
- [x] Cliente A tentando ler pedido do Cliente B recebe `404`/`403`; custo interno nunca é serializado.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test orders_http`
- [x] Lint: `cargo clippy --all-targets -- -D warnings`

**Dependencies:** Task 9

**Files likely touched:**
- `backend/src/orders/domain/mod.rs`
- `backend/src/orders/application/mod.rs`
- `backend/src/orders/adapters/outbound/pg_order_repository.rs`
- `backend/src/orders/adapters/inbound/http.rs`
- `backend/tests/orders_http.rs`

**Estimated scope:** L (5 arquivos)

---

## Task 11: Implementar `ConfirmCheckout` Atômico (`COM-03` / `DOM-08` / `DAT-02`)

**Description:** Implementar `POST /api/v1/checkout/confirm` (exige sessão autenticada, CSRF, header `Idempotency-Key` e rate limit `5/min/cliente` conforme `DAT-05`):
- **Transação ACID local única** (zero chamadas de rede dentro da transação!):
  1. Verifica `confirmation_keys` (`(customer_id, idempotency_key)`): mesma chave + mesmo hash → retorna pedido/pagamento original; payload divergente → `409`.
  2. Se o cliente já possui reserva aberta (`ACTIVE`/`RECONCILING`), retorna redirecionamento controlado para o pedido existente sem duplicar (`COM-03`/`DOM-08`).
  3. Valida `Cart` (`ACTIVE`, versão compatível, sem divergências pendentes), `CheckoutQuote` (não vencida, `quote_hash` íntegro, preços/composição/frete ainda válidos) e endereço do cliente.
  4. Converte `Cart -> CONVERTED`, cria `Order` (`PENDING_PAYMENT`) com snapshots imutáveis + número `IBA-*`, cria `StockReservation` + `reservation_items` + `inventories.reserved_qty` + `RESERVE` movements **na mesma transação** (usando ordem global crescente de `product_id` da Onda 3!), e persiste `PaymentIntent` durável (`PENDING_INIT`).
  5. **Commit da transação local.**
- **Pós-commit (fora de lock):** aciona `PaymentService::ensure_checkout_session(order_id)` para criar/recuperar sessão hospedada no Mercado Pago e retornar `{ order, payment: { status, checkout_url } }`; se o provedor falhar/der timeout, o pedido `PENDING_PAYMENT` é preservado com retomada segura via `POST /api/v1/me/orders/{id}/retry-payment`!

**Acceptance criteria:**
- [x] Disputa concorrente real de checkout entre compra avulsa e compra de `KIT` pelo mesmo `UNIQUE`: exatamente 1 pedido+reserva é criado e o outro falha atomicamente preservando o carrinho intacto e 0 efeito parcial (`DAT-02`).
- [x] Clique duplo com mesma `Idempotency-Key` retorna o mesmo pedido sem duplicar reserva nem cobrança; oferta vencida ou alteração concorrente de preço retorna `409` exigindo novo aceite.
- [x] Falha de rede no provedor pós-commit preserva o pedido `PENDING_PAYMENT` e permite retomada idempotente segura.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test checkout_confirm_concurrency`
- [x] Lint: `cargo clippy --all-targets -- -D warnings`

**Dependencies:** Task 8, Task 10

**Files likely touched:**
- `backend/src/checkout/application/confirm_checkout.rs`
- `backend/src/checkout/adapters/outbound/pg_confirm_checkout.rs`
- `backend/src/checkout/adapters/inbound/http.rs`
- `backend/tests/checkout_confirm_concurrency.rs`

**Estimated scope:** M (4 arquivos)

---

## Task 12: Implementar Contexto `Payments`, Mercado Pago Checkout Pro, Webhook Assinado e Reconciliador Real (`COM-06`–`COM-08`)

**Description:** Criar `backend/src/payments/` (Hexagonal + DDD) e integrar no `main.rs`:
- Porta `PaymentProvider` (`create_checkout_session`, `get_official_status`, `cancel_session_if_supported`, `verify_webhook_signature`).
- `MercadoPagoPaymentAdapter` (`reqwest`, `MERCADOPAGO_BASE_URL`, `MERCADOPAGO_ACCESS_TOKEN`, `MERCADOPAGO_WEBHOOK_SECRET`, modo selecionável `orders` (`POST /v1/orders`) vs `preferences` (`POST /checkout/preferences`), PIX + cartão até 3x, `external_reference = order.id`, validação de moeda `BRL`, montante bruto e referência, verificação HMAC-SHA256 oficial de `x-signature` (`ts=...,v1=...`) + `x-request-id` + `data.id` em tempo constante).
- Endpoint `POST /api/v1/webhooks/mercado-pago` (sem CSRF de navegador, limite estrito de corpo, rate limit próprio): valida assinatura HMAC → persiste imediatamente em `payment_inbox` → responde `200 OK` somente após persistência durável → processa consulta oficial **fora de lock** → aplica efeito idempotente transacional em `Payment`/`Order`/`StockReservation`/`Inventory`:
  - Aprovado: `StockReservation -> CONSUMED` (`SALE`), `Order -> PAID`, registra único `payment_effects`; duplicata é no-op; aprovação tardia após `EXPIRED`/`CANCELLED` ou segunda aprovação distinta grava exceção financeira (`order_incidents` + `payment_effects`) sem nova baixa de estoque!
  - Impossibilidade segura confirmada: `StockReservation -> EXPIRED` (`RELEASE`), `Order -> CANCELLED`.
  - Pendente/Incerto/Erro de rede: mantém `RECONCILING` e `PENDING_PAYMENT`.
- Substituir `FailClosedUnconfiguredReconciler` em `main.rs` pelo `PaymentReservationReconciler` real que também drena `payment_inbox` pendente a cada 60 s no worker Tokio.
- Adicionar `POST /api/v1/me/orders/{id}/retry-payment` (retoma/recria sessão apenas quando permitido e reconciliado).

**Acceptance criteria:**
- [x] Testes `wiremock` cobrem: assinatura inválida (`401`), payload acima do limite (`413`), webhook duplicado e fora de ordem, valor/moeda divergente (rejeita aplicação e abre incidente!), timeout na criação de sessão + recuperação por `external_reference`, pagamento tardio após expiração e reinício do worker com `payment_inbox` pendente.
- [x] CI backend completo (`fmt`, `clippy -D warnings`, `cargo test --locked`, `cargo audit`) 100% verde.
- [ ] *(Quando credenciais sandbox Mercado Pago forem fornecidas)*: executar POC sandbox comparando `POST /v1/orders` vs `POST /checkout/preferences` e registrar evidência real sem segredos.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test payments_mercadopago_wiremock --test reservation_worker`
- [x] CI local: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --locked && (cd backend && cargo audit)`

**Dependencies:** Task 11

**Files likely touched:**
- `backend/src/payments/domain/mod.rs`
- `backend/src/payments/application/mod.rs`
- `backend/src/payments/adapters/outbound/mercadopago.rs`
- `backend/src/payments/adapters/outbound/pg_payment_repository.rs`
- `backend/src/payments/adapters/inbound/webhook_http.rs`
- `backend/src/main.rs`
- `backend/tests/payments_mercadopago_wiremock.rs`

**Estimated scope:** L (7 arquivos — dividir em 2–3 commits atômicos: domínio/repositório, adaptador MP + webhook, reconciliador + testes `wiremock`)

---

## Checkpoint 4C: Fechamento do PR 4C (`feature/onda-4c-pedidos-confirmacao-pagamentos-mp`)
- [x] Fluxo completo Cart → Quote → ConfirmCheckout (atômico com StockReservation) → Mercado Pago (wiremock + POC sandbox pronto via `--ignored`) → Webhook → Order PAID verde
- [ ] PR 4C revisado, CI verde no GitHub Actions e integrado na `main`; rodar `graphify . --update`

---

# PR 4D — Frontend Mobile-First de Carrinho, Checkout e Meus Pedidos (`feature/onda-4d-frontend-carrinho-checkout-pedidos`)

## Task 13: Criar serviços/modelos Angular (`CartService`, `CheckoutService`, `OrdersService`) e badge do carrinho

**Description:** Criar em `frontend/src/app/features/checkout/` e `frontend/src/app/features/orders/`:
- `cart.models.ts` + `cart.service.ts` (estado em Signals sincronizado com `/api/v1/cart`, sem `localStorage` como autoridade; atualizado automaticamente após login/logout).
- `checkout.models.ts` + `checkout.service.ts` (`/api/v1/shipping/quotes`, `/api/v1/checkout/quote`, `/api/v1/checkout/confirm`, `/api/v1/me/addresses`).
- `orders.models.ts` + `orders.service.ts` (`/api/v1/me/orders`, `/api/v1/me/orders/:id`, `retry-payment`, `recover-cart`).
- Adicionar ícone/link `Carrinho` com contador acessível (`aria-label`) no `StorefrontLayout` e link `Meus Pedidos` na área autenticada.

**Acceptance criteria:**
- [x] `ng build` compila mantendo `/admin` isolado em lazy chunk e sem regressão nos testes existentes.

**Verification:**
- [x] Build: `cd frontend && NG_CLI_ANALYTICS=false npm run build`

**Dependencies:** Checkpoint 4C

**Files likely touched:**
- `frontend/src/app/features/checkout/cart.models.ts`
- `frontend/src/app/features/checkout/cart.service.ts`
- `frontend/src/app/features/checkout/checkout.service.ts`
- `frontend/src/app/features/orders/orders.service.ts`
- `frontend/src/app/layouts/storefront/storefront-layout.ts`

**Estimated scope:** M (5 arquivos)

---

## Task 14: Implementar `/carrinho`, botão "Adicionar ao carrinho" na vitrine e aviso WebView YouTube (`UX-03`)

**Description:**
- Adicionar ação `Adicionar ao carrinho` (respeitando disponibilidade simplificada e limite `1` para `UNIQUE`) em `ProductDetail` (`/produtos/:slug`) e cards de `StandDetail` (`/stands/:slug`).
- Criar `frontend/src/app/features/checkout/cart-page.ts` (`/carrinho`, mobile-first `360px+`, WCAG 2.2 AA):
  - Lista itens com quantidade editável, remoção, esvaziar carrinho, subtotal/total em BRL (`pt-BR`), composição resumida de kits e **alerta explícito de divergências** com botão `Aceitar novos valores/composição`.
  - Simulador de frete estimado por CEP (`POST /api/v1/shipping/quotes`) com aviso de raiz nua e tratamento explícito para CEP sem rota elegível ou pacote acima de 1 volume.
  - Detecção de WebView restrito (YouTube/in-app browser) exibindo orientação clara para abrir no navegador externo antes da compra (`UX-03`, sem expor tokens em URL).

**Acceptance criteria:**
- [x] Divergências são sinalizadas claramente e bloqueiam avanço ao checkout até resolução/aceite explícito.
- [x] Fluxo responsivo desde `360px` com estados honestos de carregamento, carrinho vazio e erro recuperável.

**Verification:**
- [x] Build: `cd frontend && NG_CLI_ANALYTICS=false npm run build`

**Dependencies:** Task 13

**Files likely touched:**
- `frontend/src/app/features/checkout/cart-page.ts`
- `frontend/src/app/features/storefront/product-detail.ts`
- `frontend/src/app/features/storefront/stand-detail.ts`
- `frontend/src/app/app.routes.ts`

**Estimated scope:** M (4 arquivos)

---

## Task 15: Implementar `/checkout`, `/checkout/retorno` e `/meus-pedidos/:id` (`COM-03` / `UX-03`)

**Description:** Criar páginas mobile-first protegidas por `authGuard`:
- `/checkout` (`checkout-page.ts`): seleção/cadastro de endereço de entrega (`/api/v1/me/addresses`), recotação definitiva (`POST /api/v1/checkout/quote`), revisão completa (itens, composição dos kits, frete, prazo estimado, **aviso explícito de envio em raiz nua**, identificação da loja, política de atendimento e total em BRL), geração única de `Idempotency-Key` por tentativa de confirmação e redirecionamento seguro ao `checkout_url` do Mercado Pago Checkout Pro (nunca coletando dados de cartão).
- `/checkout/retorno` (`checkout-return-page.ts`): trata o retorno do navegador **apenas como informativo** (`COM-06`), consultando `GET /api/v1/me/orders/{id}` para exibir o estado oficial no servidor (incluindo estado `Aguardando confirmação` durante `RECONCILING`).
- `/meus-pedidos` e `/meus-pedidos/:id` (`my-orders-page.ts`, `order-detail-page.ts`): resumo, snapshots imutáveis, timeline, botão `Retomar pagamento` quando pendente elegível e `Recuperar itens em novo carrinho` para pedidos cancelados/expirados.

**Acceptance criteria:**
- [x] Nenhum dado de cartão é coletado no frontend; retorno do navegador consulta a API oficial do pedido.
- [x] Erro `409` por oferta alterada/vencida exibe os novos valores e exige novo aceite antes de confirmar.

**Verification:**
- [x] Build: `cd frontend && NG_CLI_ANALYTICS=false npm run build`

**Dependencies:** Task 14

**Files likely touched:**
- `frontend/src/app/features/checkout/checkout-page.ts`
- `frontend/src/app/features/checkout/checkout-return-page.ts`
- `frontend/src/app/features/orders/my-orders-page.ts`
- `frontend/src/app/features/orders/order-detail-page.ts`
- `frontend/src/app/app.routes.ts`

**Estimated scope:** M (5 arquivos)

---

## Task 16: Consolidar Suíte Vitest, CI Completo Backend+Frontend e Atualizar `docs/BACKLOG.md`

**Description:** Criar testes Vitest (`cart-page.spec.ts`, `checkout-page.spec.ts`, `order-detail-page.spec.ts`) validando divergências + aceite explícito, geração de `Idempotency-Key` e bloqueio de clique duplo, exibição informativa no `/checkout/retorno` consultando o backend, aviso WebView e ausência de dados privados; executar CI completo backend+frontend+audits e atualizar `docs/BACKLOG.md` apenas com evidências comprovadas da Onda 4 (mantendo Onda 5+ e `FIN-04` pendentes).

**Acceptance criteria:**
- [x] Todos os testes Rust e Vitest passam; `ng build` mantém `/admin` lazy; `cargo audit` e `npm audit --audit-level=critical` verdes.
- [x] `docs/BACKLOG.md` atualizado honestamente sem declarar homologação de itens não validados em sandbox/produção.

**Verification:**
- [x] Backend + Frontend completos: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --locked && (cd backend && cargo audit) && (cd frontend && NG_CLI_ANALYTICS=false npm run build && NG_CLI_ANALYTICS=false npm test -- --watch=false && npm audit --audit-level=critical)`

**Dependencies:** Tasks 14–15

**Files likely touched:**
- `frontend/src/app/features/checkout/cart-page.spec.ts`
- `frontend/src/app/features/checkout/checkout-page.spec.ts`
- `frontend/src/app/features/orders/order-detail-page.spec.ts`
- `docs/BACKLOG.md`

**Estimated scope:** M (4 arquivos)

---

## Checkpoint 4D: Fechamento da Onda 4 (`feature/onda-4d-frontend-carrinho-checkout-pedidos`)
- [x] Fluxo completo loja → carrinho → merge → frete → checkout atômico → pagamento (wiremock) → Meus Pedidos validado (homologação real nos sandboxes permanece pendente via testes `#[ignore]`)
- [ ] PRs 4B, 4C e 4D revisadas, CI verde no GitHub Actions e integradas na `main`; rodar `graphify . --update`
