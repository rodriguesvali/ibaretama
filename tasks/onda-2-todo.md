# Lista de Tarefas — Onda 2: Catálogo, Fotos, Botânica Manual, Preços, Kits, Stands e Open Graph

Plano de referência: [tasks/onda-2-plan.md](file:///workspaces/ibaretama/tasks/onda-2-plan.md)

---

# PR 2A — Catálogo, Botânica Manual, Preços, Kits e Entrada Inicial (`feature/onda-2a-catalogo-botanica-estoque`)

## Task 1: Criar migração definitiva `0002_catalog_and_inventory.sql` (`DAT-01`/`DAT-02`)

**Description:** Criar a branch `feature/onda-2a-catalogo-botanica-estoque` a partir de `main` e adicionar a migração SQLx definitiva `backend/migrations/0002_catalog_and_inventory.sql` com as tabelas do contexto `Catalog` (`families`, `genera`, `species`, `products`, `product_images`, `kit_components`, `stands`, `stand_items`) e base de `Inventory` (`inventories`, `inventory_movements`), aplicando chaves únicas, `CHECK` constraints (`DAT-02`), enums de domínio e índices de busca/paginação.

**Acceptance criteria:**
- [x] `0002_catalog_and_inventory.sql` aplica limpa sobre `0001_identity_and_audit.sql` no PostgreSQL `18.7`.
- [x] Constraints garantem: `SKU` e `slug` únicos; `price_regular > 0` quando definido; `price_promo < price_regular`; `kit_components` sem autorreferência nem duplicata; no máximo 1 foto principal por produto; `inventories` com saldos não negativos e `physical_qty >= reserved_qty + sold_qty`.
- [x] Testes de integração validam aplicação da migração e violação controlada das constraints principais.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test catalog_migrations`
- [x] Lint: `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`

**Dependencies:** None (Onda 1 integrada na `main`)

**Files likely touched:**
- `backend/migrations/0002_catalog_and_inventory.sql`
- `backend/tests/catalog_migrations.rs`

**Estimated scope:** M (2 arquivos)

---

## Task 2: Implementar slice Onda 2 do contexto `Inventory` (`INITIAL_ENTRY` auditada + disponibilidade)

**Description:** Criar `backend/src/inventory/` (`domain/`, `application/`, `adapters/outbound/pg_repository.rs`) para a parcela da Onda 2 (`FIN-01`): `Inventory` aggregate root, `StockBalance` (`available = physical - reserved - sold`), operação atômica `register_initial_entry` (cria/atualiza `inventories`, grava `inventory_movements` `INITIAL_ENTRY` e `business_audit` na mesma transação; rejeita `KIT` e impõe teto de 1 unidade para `UNIQUE`), porta de consulta de disponibilidade por SKU avulso e cálculo derivado de disponibilidade de `KIT` (`min(floor(avail / qty))` exigindo componentes `ACTIVE`).

**Acceptance criteria:**
- [x] `INITIAL_ENTRY` cria saldo físico e movimentação imutável + `business_audit` atomicamente; rejeita segunda entrada inicial ou quantidade `> 1` em `UNIQUE` e rejeita `KIT`.
- [x] Consulta de disponibilidade calcula corretamente `STANDARD`, `UNIQUE` e `KIT` (inclusive com componente inativo → disponibilidade 0) e deriva o selo público simplificado (`AVAILABLE`, `LOW_STOCK`, `UNIQUE_AVAILABLE`, `OUT_OF_STOCK`).
- [x] Testes unitários e de integração PostgreSQL `18.7` cobrem cenários positivos, negativos e limites.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test inventory_initial`
- [x] Lint: `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`

**Dependencies:** Task 1

**Files likely touched:**
- `backend/src/inventory/mod.rs`
- `backend/src/inventory/domain/mod.rs`
- `backend/src/inventory/application/mod.rs`
- `backend/src/inventory/adapters/outbound/pg_repository.rs`
- `backend/tests/inventory_initial.rs`

**Estimated scope:** M (5 arquivos)

---

## Task 3: Implementar domínio puro `Catalog` (`DOM-01`/`02`/`04`/`09`)

**Description:** Criar `backend/src/catalog/domain/` (100% puro Rust, sem Axum/SQLx) com Newtypes/Value Objects (`ProductId`, `StandId`, `Sku`, `Slug`, `Money` em `rust_decimal::Decimal` BRL com escala 2 e half-up, `Dimensions`, `WeightGrams`), `ProductModality` (`STANDARD`/`UNIQUE`/`KIT`), `ProductStatus` FSM (`DRAFT`/`ACTIVE`/`INACTIVE`/`ARCHIVED`), `TriStateFlag` (`YES`/`NO`/`UNKNOWN`), `ProductPrice` (preço efetivo por vigência promocional UTC), regras de composição de `KIT` (`≥ 2` unidades totais, sem autorreferência, sem duplicata, sem kit aninhado, `UNIQUE` máximo 1) e validador de ativação (`DOM-01`–`04`/`09`).

**Acceptance criteria:**
- [x] FSM de `ProductStatus` permite apenas transições válidas (`ARCHIVED` terminal) e impede alterar `SKU`, `slug` ou `modality` após primeira ativação (`DOM-01.7`).
- [x] `Money` valida BRL não negativo/positivo, escala 2, arredondamento half-up e serializa como string decimal (`"49.90"`).
- [x] `ProductPrice::effective_price(now)` respeita vigência opcional de `promo_starts_at` / `promo_ends_at` e rejeita `promo >= regular` ou intervalo inválido.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --lib catalog::domain`
- [x] Lint: `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`

**Dependencies:** None

**Files likely touched:**
- `backend/src/catalog/mod.rs`
- `backend/src/catalog/domain/mod.rs`
- `backend/src/catalog/domain/money.rs`
- `backend/src/catalog/domain/product.rs`

**Estimated scope:** M (4 arquivos)

---

## Checkpoint: Após Tasks 1–3
- [x] `0002_catalog_and_inventory.sql`, domínio `Catalog` e `Inventory` (slice Onda 2) verdes em `fmt`, `clippy` e testes PostgreSQL `18.7`

---

## Task 4: Implementar repositórios SQLx e casos de uso `Catalog` (Taxonomia, Produtos, Kits e Auditoria de Preço)

**Description:** Implementar portas em `backend/src/catalog/application/` e adaptador SQLx em `backend/src/catalog/adapters/outbound/pg_repository.rs`: cadastro manual e autocomplete de `families`/`genera`/`species` (`DOM-02`), CRUD de produtos (rascunho sem exigir taxonomia completa), ativação/inativação/arquivamento validando todos os requisitos (`DOM-02/03/04/09`), exclusão física restrita a `DRAFT` nunca ativado sem referências, composição de `KIT` (rejeitando kits aninhados no banco) e gravação atômica de mudanças de preço regular/promocional em `business_audit` (`DOM-09` / `ADR-017`).

**Acceptance criteria:**
- [x] Autocomplete taxonômico normaliza nomes para evitar duplicatas e associa corretamente `family → genus → species`.
- [x] Alterar preço regular ou promocional grava entrada auditada em `business_audit` na mesma transação ACID; excluir produto já ativado falha (`409`).
- [x] Kits rejeitam kits aninhados, autorreferência e componente `UNIQUE` com quantidade `> 1`.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test catalog_use_cases`
- [x] Lint: `cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings`

**Dependencies:** Task 1, Task 2, Task 3

**Files likely touched:**
- `backend/src/catalog/application/ports.rs`
- `backend/src/catalog/application/mod.rs`
- `backend/src/catalog/adapters/outbound/pg_repository.rs`
- `backend/tests/catalog_use_cases.rs`

**Estimated scope:** M (4 arquivos)

---

## Task 5: Expor endpoints REST Admin de Taxonomia, Produtos, Kits e Entrada Inicial (`RBAC` + `cost_price` `ADMIN`-only)

**Description:** Implementar rotas protegidas sob `/api/v1/admin/` (`MANAGER` e `ADMIN` + CSRF + rate limit): `/taxonomy/families`, `/taxonomy/genera`, `/taxonomy/species`, `/products`, `/products/{id}`, `/products/{id}/activate`, `/products/{id}/deactivate`, `/products/{id}/archive`, `/products/{id}/kit-components` e `/inventory/initial-entry`. Garantir que `cost_price` seja omitido para `MANAGER` e que tentativa de escrita de `cost_price` por `MANAGER` retorne `403 Forbidden` (`ADR-006`/`LOG-09`). Registrar tudo no OpenAPI 3.1.

**Acceptance criteria:**
- [x] `CUSTOMER` recebe `403` em todas as rotas `/admin/*`; anônimo recebe `401`.
- [x] `MANAGER` opera catálogo/kits/entrada inicial, **nunca** visualiza `cost_price` e recebe `403` se tentar definir/alterar `cost_price`; `ADMIN` lê e edita `cost_price`.
- [x] Valores monetários serializam como strings decimais (`"39.90"`) e aparecem documentados no OpenAPI 3.1.

**Verification:**
- [x] Testes: `cargo test --manifest-path backend/Cargo.toml --test catalog_admin_http`
- [x] Lint: `cargo fmt --check && cargo clippy --all-targets -- -D warnings`

**Dependencies:** Task 4

**Files likely touched:**
- `backend/src/catalog/adapters/inbound/http.rs`
- `backend/src/inventory/adapters/inbound/http.rs`
- `backend/src/bootstrap/mod.rs`
- `backend/src/bootstrap/openapi.rs`
- `backend/tests/catalog_admin_http.rs`

**Estimated scope:** M (5 arquivos)

---

## Task 6: Expor endpoints REST Públicos de Catálogo (`/api/v1/products`, `/api/v1/products/{slug}`)

**Description:** Implementar consultas públicas otimizadas (DTOs de leitura dedicados) em `/api/v1/products` (paginação padrão 24, máximo 100; filtros `family_id`, `genus_id`, `species_id`, `cultivar`, `hybrid`, `variegation`, `cristation`, `modality`, `available_only` e busca `q` por nome/SKU) e `/api/v1/products/{slug}`, retornando apenas produtos `ACTIVE`, preço efetivo vigente, disponibilidade simplificada (`DOM-09`), aviso de envio em raiz nua e jamais expondo `cost_price`, `DRAFT`/`INACTIVE`/`ARCHIVED` ou saldos exatos de estoque.

**Acceptance criteria:**
- [ ] Somente produtos `ACTIVE` são retornados; `DRAFT`/`INACTIVE`/`ARCHIVED` retornam `404` em `/api/v1/products/{slug}`.
- [ ] Resposta pública nunca contém `cost_price` nem saldo numérico exato; retorna disponibilidade simplificada (`AVAILABLE`, `LOW_STOCK`, `UNIQUE_AVAILABLE`, `OUT_OF_STOCK`).
- [ ] Filtros botânicos, busca e paginação (24 padrão, cap 100) funcionam e têm testes de integração.

**Verification:**
- [ ] Testes: `cargo test --manifest-path backend/Cargo.toml --test catalog_public_http`
- [ ] CI local: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --locked && (cd backend && cargo audit)`

**Dependencies:** Task 5

**Files likely touched:**
- `backend/src/catalog/adapters/inbound/public_http.rs`
- `backend/src/catalog/adapters/outbound/pg_query.rs`
- `backend/tests/catalog_public_http.rs`

**Estimated scope:** M (3 arquivos)

---

## Checkpoint 2A: Fechamento do PR 2A (`feature/onda-2a-catalogo-botanica-estoque`)
- [ ] Todos os testes Rust, Clippy, `fmt`, `cargo audit` e OpenAPI 3.1 passando
- [ ] PR 2A revisado, CI verde no GitHub Actions e integrado na `main`; rodar `graphify . --update`

---

# PR 2B — Imagens WebP, Stands e Open Graph Dinâmico (`feature/onda-2b-imagens-stands-og`)

## Task 7: Implementar `ImageStorage` + `LocalImageStorage` + Pipeline WebP (`ADR-013`/`ADR-022`/`TEC-23`)

**Description:** Criar porta `ImageStorage` e adaptador `LocalImageStorage` (usando `IMAGE_STORAGE_PATH` configurado no `AppConfig`) com pipeline de processamento (`image 0.25` + `webp 0.3` em `spawn_blocking`): validação por *magic bytes* (`JPEG`/`PNG`/`WebP`), limite `15 MB` e `50 MP`, `Limits` de decodificação, correção de orientação EXIF + remoção total de EXIF/GPS, geração de variantes WebP `300`, `800` e `1600` px (sem upscaling, qualidade `85%`), nomes internos seguros UUID e descarte do original.

**Acceptance criteria:**
- [ ] Rejeita arquivos acima de 15 MB, acima de 50 MP ou com magic bytes inválidos (ex.: texto renomeado para `.jpg`).
- [ ] Gera arquivos `.webp` válidos para as variantes (`300`/`800`/`1600`), não amplia imagens menores e remove metadados EXIF.
- [ ] `cargo audit` segue verde com as crates de imagem adicionadas.

**Verification:**
- [ ] Testes: `cargo test --manifest-path backend/Cargo.toml --test image_pipeline`
- [ ] Audit/Lint: `cargo clippy --all-targets -- -D warnings && (cd backend && cargo audit)`

**Dependencies:** Checkpoint 2A

**Files likely touched:**
- `backend/Cargo.toml`
- `backend/Cargo.lock`
- `backend/src/bootstrap/config.rs`
- `backend/src/catalog/adapters/outbound/local_image_storage.rs`
- `backend/tests/image_pipeline.rs`

**Estimated scope:** M (5 arquivos)

---

## Task 8: Implementar Galeria de Produtos (1–6 fotos) e Entrega Segura `/media/images/*` (`DOM-03`)

**Description:** Habilitar feature `multipart` do `axum` e expor endpoints admin em `/api/v1/admin/products/{id}/images` (upload com limite 1–6 fotos e campo `representation_kind: REAL | REPRESENTATIVE`, reordenação, definir principal, substituição/remoção impedindo zerar fotos de produto `ACTIVE` e exigindo `REAL` para `UNIQUE`). Expor `GET /media/images/{key}/{variant}.webp` validando estritamente UUID + variante permitida (`300`/`800`/`1600`) contra path traversal, com cache imutável público.

**Acceptance criteria:**
- [ ] Upload multipart grava variantes WebP e metadados em `product_images`; rejeita a 7ª foto (`409`/`400`) e rejeita `REPRESENTATIVE` em produto `UNIQUE`.
- [ ] Remover a última foto de produto `ACTIVE` é bloqueado; substituir/reordenar e trocar foto principal funcionam atomicamente.
- [ ] `/media/images/{key}/{variant}.webp` entrega `image/webp` com `Cache-Control` público e bloqueia qualquer tentativa de path traversal (`../`).

**Verification:**
- [ ] Testes: `cargo test --manifest-path backend/Cargo.toml --test product_images_http`
- [ ] Lint: `cargo clippy --all-targets -- -D warnings`

**Dependencies:** Task 7

**Files likely touched:**
- `backend/Cargo.toml`
- `backend/src/catalog/adapters/inbound/images_http.rs`
- `backend/src/catalog/adapters/outbound/pg_repository.rs`
- `backend/tests/product_images_http.rs`

**Estimated scope:** M (4 arquivos)

---

## Task 9: Implementar Agregado `Stand` (`DOM-05`/`DOM-06`) — Domínio, FSM e Repositório SQLx

**Description:** Implementar `Stand` Aggregate Root em `backend/src/catalog/domain/stand.rs` e casos de uso/repositório SQLx: FSM `DRAFT → PUBLISHED`, `PUBLISHED → SUSPENDED|CLOSED`, `SUSPENDED → PUBLISHED|CLOSED`, `CLOSED` terminal; critérios de publicação/reativação exigindo título, descrição, slug único, capa, `≥ 1` produto associado e **`≥ 1` produto `ACTIVE` com estoque disponível positivo** (consultando `Inventory`); slug imutável após 1ª publicação; exclusão física somente de `DRAFT` nunca publicado; duplicação como novo `DRAFT`; ordenação manual de `stand_items`.

**Acceptance criteria:**
- [ ] Publicar stand cujo único produto está sem saldo (`available == 0`) é recusado com erro de domínio claro (`409`/`422`).
- [ ] Após entrada de estoque, publicação sucede; após publicar, tentativa de alterar slug falha e `CLOSED` não reativa.
- [ ] Duplicar stand cria novo `DRAFT` com novo slug e mesmos itens, sem duplicar produtos ou estoque.

**Verification:**
- [ ] Testes: `cargo test --manifest-path backend/Cargo.toml --test stand_use_cases`
- [ ] Lint: `cargo clippy --all-targets -- -D warnings`

**Dependencies:** Task 2, Task 4

**Files likely touched:**
- `backend/src/catalog/domain/stand.rs`
- `backend/src/catalog/application/stand_service.rs`
- `backend/src/catalog/adapters/outbound/pg_stand_repository.rs`
- `backend/tests/stand_use_cases.rs`

**Estimated scope:** M (4 arquivos)

---

## Checkpoint: Após Tasks 7–9
- [ ] Pipeline WebP, galeria 1–6 fotos e FSM/invariantes de `Stand` validados em PostgreSQL `18.7`

---

## Task 10: Expor Endpoints REST Admin e Públicos de Stands (`/admin/stands*`, `/stands`, `/stands/{slug}`)

**Description:** Expor `/api/v1/admin/stands` (CRUD, upload de capa via `ImageStorage`, definir/reordenar produtos, ações `publish`, `suspend`, `close`, `duplicate` para `MANAGER`/`ADMIN` com CSRF) e endpoints públicos `GET /api/v1/stands` (apenas `PUBLISHED`) e `GET /api/v1/stands/{slug}` (`PUBLISHED` completo com esgotados ativos visíveis e marcados `OUT_OF_STOCK`; `SUSPENDED` e `CLOSED` preservando a URL com status e mensagem sem compra habilitada; `DRAFT` retornando `404`). Documentar no OpenAPI 3.1.

**Acceptance criteria:**
- [ ] `GET /api/v1/stands` lista somente `PUBLISHED`; `DRAFT` retorna `404` no público.
- [ ] `SUSPENDED` e `CLOSED` continuam acessíveis por `/api/v1/stands/{slug}` com estado explícito e compra desabilitada (`DOM-06`).
- [ ] Produtos esgotados ativos aparecem no stand `PUBLISHED` identificados como `OUT_OF_STOCK`, sem expor `cost_price` nem saldo exato.

**Verification:**
- [ ] Testes: `cargo test --manifest-path backend/Cargo.toml --test stands_http`
- [ ] Lint: `cargo clippy --all-targets -- -D warnings`

**Dependencies:** Task 8, Task 9

**Files likely touched:**
- `backend/src/catalog/adapters/inbound/stands_http.rs`
- `backend/src/bootstrap/mod.rs`
- `backend/src/bootstrap/openapi.rs`
- `backend/tests/stands_http.rs`

**Estimated scope:** M (4 arquivos)

---

## Task 11: Implementar Open Graph Dinâmico via Rust para `/stands/{slug}` e `/produtos/{slug}` (`ADR-028`)

**Description:** Adicionar handler HTML em `backend/src/bootstrap/open_graph.rs` que serve o shell HTML inicial para `GET /stands/{slug}` e `GET /produtos/{slug}`, injetando `<title>`, `meta[property="og:title"]`, `og:description`, `og:image`, `og:url`, `og:type` e `link[rel="canonical"]` com escaping HTML/atributo rigoroso e sem vazar dados privados (`DRAFT`, `cost_price`, saldos). Retornar `404` com shell genérico seguro para slugs inexistentes ou `DRAFT`.

**Acceptance criteria:**
- [ ] `GET /stands/{slug}` (`PUBLISHED`/`SUSPENDED`/`CLOSED`) e `GET /produtos/{slug}` (`ACTIVE`) retornam `text/html` com tags `og:*` e `canonical` preenchidas e escapadas.
- [ ] Caracteres especiais (`<script>`, `"`, `'`, `&`) em títulos/descrições são escapados com segurança (proteção XSS).
- [ ] Slugs `DRAFT` ou inexistentes não vazam título, descrição ou imagem privada.

**Verification:**
- [ ] Testes: `cargo test --manifest-path backend/Cargo.toml --test open_graph`
- [ ] Lint: `cargo clippy --all-targets -- -D warnings`

**Dependencies:** Task 6, Task 10

**Files likely touched:**
- `backend/src/bootstrap/open_graph.rs`
- `backend/src/bootstrap/mod.rs`
- `backend/tests/open_graph.rs`

**Estimated scope:** S (3 arquivos)

---

## Task 12: Teste Ponta a Ponta Backend do Cenário Vertical da Onda 2 (`docs/BACKLOG.md`)

**Description:** Criar teste de integração HTTP completo em `backend/tests/onda_2_vertical.rs` reproduzindo literalmente o critério de aceite vertical da Onda 2: `MANAGER` cria `UNIQUE`, faz upload multipart de foto real, ativa produto, cria stand com capa e tenta publicar sem saldo (recusado) → registra `INITIAL_ENTRY` de 1 unidade → publica stand → visitante consulta stand, produto e HTML Open Graph verificando foto, preço decimal, `UNIQUE_AVAILABLE`, aviso de raiz nua e ausência absoluta de `cost_price` (e confirmando que `ADMIN` vê/edita `cost_price` enquanto `MANAGER` não).

**Acceptance criteria:**
- [ ] Cenário completo passa 100% via chamadas HTTP reais sobre PostgreSQL `18.7` e `LocalImageStorage` em diretório temporário isolado.
- [ ] Valida privacidade de `cost_price` para visitante e `MANAGER`, e acesso legítimo para `ADMIN`.

**Verification:**
- [ ] Testes: `cargo test --manifest-path backend/Cargo.toml --test onda_2_vertical -- --nocapture`
- [ ] CI local completo: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --locked && (cd backend && cargo audit)`

**Dependencies:** Task 10, Task 11

**Files likely touched:**
- `backend/tests/onda_2_vertical.rs`

**Estimated scope:** S (1 arquivo)

---

## Checkpoint 2B: Fechamento do PR 2B (`feature/onda-2b-imagens-stands-og`)
- [ ] Todos os testes backend (Onda 0 + Onda 1 + PR 2A + PR 2B), `clippy` e `cargo audit` verdes
- [ ] PR 2B revisado, CI verde no GitHub Actions e integrado na `main`; rodar `graphify . --update`

---

# PR 2C — Frontend Mobile-First Admin e Storefront (`feature/onda-2c-frontend-catalogo-stands`)

## Task 13: Criar modelos e serviços Angular de Catálogo, Taxonomia, Estoque Inicial e Stands

**Description:** Criar modelos TypeScript e serviços baseados em `HttpClient` + Angular Signals em `frontend/src/app/features/catalog/` e `frontend/src/app/features/stands/` (alinhados ao OpenAPI 3.1), incluindo pipe/helper de formatação BRL para strings decimais e atualização de `proxy.conf.json` para encaminhar `/media` ao backend em dev.

**Acceptance criteria:**
- [ ] Serviços cobrem taxonomia, produtos admin/públicos, fotos (FormData), entrada inicial e stands admin/públicos usando o `csrfInterceptor` existente.
- [ ] `proxy.conf.json` encaminha `/media` para `http://127.0.0.1:8080` em dev.

**Verification:**
- [ ] Build & Testes: `cd frontend && NG_CLI_ANALYTICS=false npm run build && NG_CLI_ANALYTICS=false npm test -- --watch=false`

**Dependencies:** Checkpoint 2B

**Files likely touched:**
- `frontend/proxy.conf.json`
- `frontend/src/app/features/catalog/catalog.models.ts`
- `frontend/src/app/features/catalog/catalog.service.ts`
- `frontend/src/app/features/stands/stands.models.ts`
- `frontend/src/app/features/stands/stands.service.ts`

**Estimated scope:** M (5 arquivos)

---

## Task 14: Implementar Telas Admin Mobile-First de Produtos, Taxonomia (Autocomplete), Kits e Entrada Inicial

**Description:** Construir as telas administrativas lazy-loaded sob `/admin/produtos` (`UX-04`, desde `360px`): listagem com saldo real e status, formulário mobile-first com autocomplete progressivo de família/gênero/espécie (`DOM-02`), seleção de modalidade (`STANDARD`/`UNIQUE`/`KIT`), composição de kit com soma auxiliar dos avulsos, campo `cost_price` exibido **exclusivamente quando `auth.isAdmin()`**, ações de FSM (`ACTIVE`/`INACTIVE`/`ARCHIVED` com confirmação irreversível) e ação de entrada inicial (`INITIAL_ENTRY`).

**Acceptance criteria:**
- [ ] Campo de custo não é renderizado nem enviado quando logado como `MANAGER`; aparece e funciona para `ADMIN`.
- [ ] Validação cliente + exibição de erros `ProblemDetails` do servidor (ex.: ativação bloqueada sem foto).
- [ ] Ação irreversível (`ARCHIVED`) exige confirmação explícita do usuário.

**Verification:**
- [ ] Testes: `cd frontend && NG_CLI_ANALYTICS=false npm test -- --watch=false`

**Dependencies:** Task 13

**Files likely touched:**
- `frontend/src/app/features/admin/products/admin-products-list.ts`
- `frontend/src/app/features/admin/products/admin-product-form.ts`
- `frontend/src/app/features/admin/admin.routes.ts`
- `frontend/src/app/layouts/admin/admin-layout.ts`

**Estimated scope:** M (4 arquivos)

---

## Task 15: Implementar Galeria Admin Mobile-First (Captura Móvel, Upload, Reordenação e Real/Representativa)

**Description:** Criar componente `admin-product-gallery.ts` integrado ao formulário do produto permitindo captura direta pela câmera móvel (`capture="environment"`) e seleção da galeria, indicador de 1–6 fotos, seleção de `REAL`/`REPRESENTATIVE` (travado em `REAL` para `UNIQUE`), definição de imagem principal, reordenação e exclusão com feedback claro de carregamento/erro.

**Acceptance criteria:**
- [ ] Suporta upload multipart de `JPEG`/`PNG`/`WebP` (até 6 fotos), reordenação, escolha da principal e remoção.
- [ ] Produto `UNIQUE` impõe `REAL` na UI (coerente com validação do servidor).

**Verification:**
- [ ] Build & Testes: `cd frontend && NG_CLI_ANALYTICS=false npm run build && NG_CLI_ANALYTICS=false npm test -- --watch=false`

**Dependencies:** Task 14

**Files likely touched:**
- `frontend/src/app/features/admin/products/admin-product-gallery.ts`
- `frontend/src/app/features/admin/products/admin-product-form.ts`

**Estimated scope:** S (2 arquivos)

---

## Task 16: Implementar Telas Admin Mobile-First de Stands (CRUD, Capa, Ordenação, Publicação e Link)

**Description:** Construir telas lazy-loaded sob `/admin/stands`: listagem por status, formulário mobile-first com upload de capa, link opcional de vídeo do YouTube, seleção e ordenação manual de produtos (`stand_items`), ações `Publicar`, `Suspender`, `Encerrar` (com confirmação irreversível), `Duplicar como rascunho` e botão para copiar link compartilhável (`/stands/:slug`), exibindo claramente a recusa do backend quando o stand não tiver produto ativo com saldo.

**Acceptance criteria:**
- [ ] Gestora cria stand, envia capa, ordena produtos, publica após entrada de estoque e copia URL `/stands/:slug`.
- [ ] Mensagem de erro do backend é exibida claramente ao tentar publicar stand sem produto com saldo disponível.

**Verification:**
- [ ] Build & Testes: `cd frontend && NG_CLI_ANALYTICS=false npm run build && NG_CLI_ANALYTICS=false npm test -- --watch=false`

**Dependencies:** Task 13

**Files likely touched:**
- `frontend/src/app/features/admin/stands/admin-stands-list.ts`
- `frontend/src/app/features/admin/stands/admin-stand-form.ts`
- `frontend/src/app/features/admin/admin.routes.ts`

**Estimated scope:** M (3 arquivos)

---

## Task 17: Implementar Storefront (Home Stands, `/stands/:slug`, `/catalogo` e `/produtos/:slug`) (`UX-01/02/05/06`)

**Description:** Construir as telas públicas mobile-first (`360px+`, WCAG 2.2 AA):
- **Home (`/`):** lista stands `PUBLISHED` com capa e resumo.
- **`/stands/:slug`:** exibe vitrine `PUBLISHED` na ordem manual (esgotados ativos visíveis e rotulados como *Esgotado*), link do YouTube quando houver, e tratamento honesto para `SUSPENDED` e `CLOSED` (mensagem adequada + link para outros stands ativos).
- **`/catalogo`:** busca + filtros `DOM-02` (família, gênero, espécie, cultivar, híbrido, variegação, cristatação, modalidade, somente disponíveis) + paginação de 24 itens.
- **`/produtos/:slug`:** galeria de 1–6 fotos com zoom acessível (`MatDialog`), selo claro *Foto real do exemplar* vs *Imagem representativa*, **aviso explícito de envio em raiz nua**, preço efetivo/promocional em BRL e disponibilidade simplificada (*Disponível*, *Restam poucas unidades*, *Exemplar único*, *Esgotado*).

**Acceptance criteria:**
- [ ] Fluxo público responsivo desde `360px` com estados honestos de carregamento, vazio e erro (`UX-06`) e textos alternativos/rótulos acessíveis (`UX-05`).
- [ ] Nunca exibe custo nem saldo numérico exato na loja pública.
- [ ] Aviso de envio em raiz nua e identificação real/representativa sempre visíveis no detalhe do produto.

**Verification:**
- [ ] Build: `cd frontend && NG_CLI_ANALYTICS=false npm run build` (confirmar que telas `/admin/*` seguem em chunks lazy!)
- [ ] Testes: `cd frontend && NG_CLI_ANALYTICS=false npm test -- --watch=false`

**Dependencies:** Task 13

**Files likely touched:**
- `frontend/src/app/features/storefront/storefront-home.ts`
- `frontend/src/app/features/storefront/stand-detail.ts`
- `frontend/src/app/features/storefront/catalog-list.ts`
- `frontend/src/app/features/storefront/product-detail.ts`
- `frontend/src/app/app.routes.ts`

**Estimated scope:** M (5 arquivos)

---

## Task 18: Consolidar Testes Vitest, Verificar Fluxo Vertical da Onda 2 e Atualizar `docs/BACKLOG.md`

**Description:** Adicionar suíte de testes Vitest cobrindo regras críticas de UI (ocultação de `cost_price` para `MANAGER`, badges de disponibilidade simplificada, aviso de raiz nua, stands `SUSPENDED`/`CLOSED`, filtros de catálogo), executar build de produção CSR + toda a suíte backend/frontend e atualizar `docs/BACKLOG.md` registrando estritamente as evidências comprovadas da Onda 2 (mantendo pendentes Onda 3+ e gates `FIN-04`).

**Acceptance criteria:**
- [ ] Todos os testes Vitest e Rust passam; `ng build` mantém zero código `/admin` no bundle inicial da loja.
- [ ] `docs/BACKLOG.md` atualizado apenas com itens efetivamente comprovados por evidência.

**Verification:**
- [ ] Backend + Frontend completos: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --locked && (cd backend && cargo audit) && (cd frontend && NG_CLI_ANALYTICS=false npm run build && NG_CLI_ANALYTICS=false npm test -- --watch=false && npm audit --audit-level=critical)`

**Dependencies:** Tasks 14–17

**Files likely touched:**
- `frontend/src/app/features/admin/products/admin-product-form.spec.ts`
- `frontend/src/app/features/storefront/product-detail.spec.ts`
- `frontend/src/app/features/storefront/stand-detail.spec.ts`
- `docs/BACKLOG.md`

**Estimated scope:** M (4 arquivos)

---

## Checkpoint 2C: Fechamento da Onda 2 (`feature/onda-2c-frontend-catalogo-stands`)
- [ ] Cenário vertical da Onda 2 verificado ponta a ponta (backend + frontend mobile-first)
- [ ] PR 2C revisado, CI verde no GitHub Actions e integrado na `main`; rodar `graphify . --update`
