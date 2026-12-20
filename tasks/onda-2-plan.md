# Plano de Implementação — Onda 2: Catálogo, Fotos, Botânica Manual, Preços, Kits, Stands e Open Graph

**Especificação de origem:** [docs/BACKLOG.md](file:///workspaces/ibaretama/docs/BACKLOG.md) (`FIN-01 — Onda 2`, `E04`, `E05`), [docs/PRODUCT.md](file:///workspaces/ibaretama/docs/PRODUCT.md) (`DOM-01` a `DOM-07`, `DOM-09`, `UX-01`, `UX-02`, `UX-04`–`06`, `LOG-01`, `LOG-09`), [docs/ARCHITECTURE.md](file:///workspaces/ibaretama/docs/ARCHITECTURE.md) (`ADR-006`, `ADR-013`, `ADR-017`–`019`, `ADR-022`, `ADR-024`, `ADR-027`, `ADR-028`, `DOM-10`, `DAT-01`–`03`, `TEC-15`, `TEC-19`, `TEC-23`, `TEC-25`) e [AGENTS.md](file:///workspaces/ibaretama/AGENTS.md).

**Nota sobre arquivos de planejamento:** [tasks/plan.md](file:///workspaces/ibaretama/tasks/plan.md), [tasks/todo.md](file:///workspaces/ibaretama/tasks/todo.md), [tasks/onda-1-plan.md](file:///workspaces/ibaretama/tasks/onda-1-plan.md) e [tasks/onda-1-todo.md](file:///workspaces/ibaretama/tasks/onda-1-todo.md) foram preservados intactos.

---

## Visão Geral

A **Onda 2** entrega toda a camada de vitrine e administração de produtos da loja Ibaretama: cadastro botânico manual com autocomplete (`DOM-02`), produtos avulsos (`STANDARD`/`UNIQUE`) e `KIT`s (`DOM-01`/`04`), precificação decimal BRL com promoção por vigência, custo privado `ADMIN`-only e auditoria (`DOM-09`), processamento e armazenamento local de fotografias WebP com remoção de EXIF (`DOM-03`/`ADR-013`/`TEC-23`), entrada inicial auditada de estoque e consulta de disponibilidade derivada (`DOM-07`), stands virtuais com ciclo de vida e links compartilháveis (`DOM-05`/`06`) e metadados Open Graph dinâmicos servidos pelo Rust (`ADR-028`).

**Critério vertical obrigatório da Onda 2 (`docs/BACKLOG.md`):**
> *Na onda 2, pelo celular, a gestora ativa um UNIQUE com foto real. O sistema impede publicar o stand enquanto o único produto estiver sem saldo. A gestora registra a entrada de uma unidade, publica o stand e compartilha o link. O visitante vê foto, preço, indicação de exemplar único e envio em raiz nua. O custo permanece privado.*

---

## Premissas Explicitadas

1. **Entrega em 3 PRs sequenciais (`jev_decide` → `three_sequential_prs`, confiança 1.00, 3/3 requisitos suportados):**
   - **PR 2A (`feature/onda-2a-catalogo-botanica-estoque`):** Migrações SQLx (`Catalog` + `Inventory`), núcleo `Inventory` (entrada inicial `INITIAL_ENTRY` + consulta de disponibilidade), núcleo `Catalog` (taxonomia manual, `Product` FSM, kits, preços decimais + auditoria) e APIs REST Admin/Públicas de produtos e estoque inicial.
   - **PR 2B (`feature/onda-2b-imagens-stands-og`):** Porta `ImageStorage` + `LocalImageStorage` com pipeline WebP (`300`/`800`/`1600` px + correção/remoção EXIF), galeria de 1–6 fotos (`DOM-03`), agregado `Stand` (`DOM-05`/`06` FSM + regra de publicação com saldo disponível + duplicação), APIs de mídia/stands, Open Graph dinâmico via Rust (`ADR-028`) e teste ponta a ponta do cenário vertical da Onda 2 no backend.
   - **PR 2C (`feature/onda-2c-frontend-catalogo-stands`):** Frontend Angular 22 Feature-First mobile-first (`360px+`, WCAG 2.2 AA): telas administrativas (produtos, taxonomia, kits, upload/captura/ordenação de fotos, entrada inicial de estoque, stands e compartilhamento) e storefront (Home de stands, `/stands/:slug`, `/catalogo` com filtros e paginação 24, `/produtos/:slug` com galeria/zoom, aviso de raiz nua e disponibilidade simplificada) + testes Vitest.
2. **Escopo estrito de `Inventory` na Onda 2 (`FIN-01`):** inclui apenas `INITIAL_ENTRY` auditada e consulta de disponibilidade (avulsas e derivada de kits); `RESTOCK`, perdas, quarentena, transferências entre SKUs e regras de reserva ficam para a **Onda 3** conforme `BACKLOG.md`.
3. **Sem contas externas necessárias:** toda a Onda 2 roda 100% local com PostgreSQL `18.7`, volume local de imagens (`IMAGE_STORAGE_PATH`) e Angular CSR + Rust Open Graph.
4. **Custo estritamente `ADMIN`-only (`ADR-006` / `LOG-09`):** `cost_price` nunca aparece em respostas públicas nem em respostas para `MANAGER`, e `MANAGER` recebe `403 Forbidden` se tentar informar/alterar `cost_price`.

---

## Decisões Técnicas Verificadas (JEV + Context7)

- **Fatiamento em 3 PRs (`jev_decide` → `three_sequential_prs`, 1.00):** mantém cada PR revisável, testável no CI e sem explosão de escopo.
- **Processamento de imagens (`image 0.25.10` + `webp 0.3.1`, verificado via Context7):**
  - `ImageReader::new(Cursor::new(bytes)).with_guessed_format()` valida formato real por *magic bytes* (aceita apenas `JPEG`, `PNG` e `WebP`).
  - `Limits` no decodificador + checagem explícita `width * height <= 50_000_000` (50 MP) e payload ≤ `15 MB` (`TEC-23`).
  - `decoder.orientation()` + `DynamicImage::apply_orientation(orientation)` corrige rotação de fotos de celular nativamente sem crate EXIF extra; recodificação em WebP (qualidade `85%`) via `webp 0.3` remove 100% de EXIF/GPS automaticamente.
  - Geração de variantes `300`, `800` e `1600` px no maior lado (sem ampliar originais menores), executada dentro de `tokio::task::spawn_blocking` para não bloquear o runtime Axum.
- **Precisão monetária (`ADR-024` / `DOM-09` / `TEC-25`):** `rust_decimal::Decimal` + `NUMERIC(14,2)` no PostgreSQL + strings decimais com 2 casas no JSON REST (`"49.90"`), arredondamento `MidpointAwayFromZero` (*half-up*) para valores não negativos.
- **Open Graph dinâmico (`ADR-028` / `TEC-15`):** o backend Rust serve o shell HTML de `/stands/{slug}` e `/produtos/{slug}` injetando metadados `og:*` e `canonical` com escaping rigoroso de HTML/atributos, sem dados privados (`DRAFT`, `cost_price`, saldo exato admin).

---

## Grafo de Dependências

```text
=== PR 2A: feature/onda-2a-catalogo-botanica-estoque ===
[Task 1] Migração SQLx 0002_catalog_and_inventory.sql (DAT-01/02)
    ├──► [Task 2] Contexto Inventory (slice Onda 2): INITIAL_ENTRY + consulta disponibilidade SKU/KIT
    └──► [Task 3] Domínio Catalog (Taxonomia DOM-02, Product FSM DOM-01, Money DOM-09, Kit DOM-04)
             └──► [Task 4] Repositórios SQLx + Casos de uso Catalog (com auditoria de preço)
                      ├──► [Task 5] APIs REST Admin (taxonomy, products, kits, initial-entry + RBAC cost_price)
                      └──► [Task 6] APIs REST Públicas (/api/v1/products, /api/v1/products/{slug})
                           └──► [Checkpoint 2A] PR 2A revisado e integrado à main

=== PR 2B: feature/onda-2b-imagens-stands-og ===
[Task 7] Porta ImageStorage + LocalImageStorage + Pipeline WebP (300/800/1600px + EXIF strip)
    └──► [Task 8] Galeria 1–6 fotos (/admin/products/{id}/images + /media/images/{key}/{variant}.webp)
             └──► [Task 9] Agregado Stand (DOM-05/06 FSM + regra publicação c/ saldo + duplicação)
                      └──► [Task 10] APIs REST Stands (Admin + capa + Público /stands e /stands/{slug})
                               ├──► [Task 11] Open Graph dinâmico via Rust (/stands/{slug}, /produtos/{slug})
                               └──► [Task 12] Teste E2E backend do cenário vertical completo da Onda 2
                                    └──► [Checkpoint 2B] PR 2B revisado e integrado à main

=== PR 2C: feature/onda-2c-frontend-catalogo-stands ===
[Task 13] Modelos e serviços Angular (Catalog, Taxonomy, Inventory initial, Stands)
    ├──► [Task 14] Admin mobile-first: Produtos, Taxonomia autocomplete, Kits e Entrada Inicial
    ├──► [Task 15] Admin mobile-first: Galeria de fotos (captura móvel, upload, ordenação, real/rep.)
    ├──► [Task 16] Admin mobile-first: Stands (CRUD, capa, ordenação manual, publicar, duplicar, link)
    └──► [Task 17] Storefront: Home stands, /stands/:slug, /catalogo (24/pág + filtros), /produtos/:slug
             └──► [Task 18] Testes Vitest, build lazy-chunks, verificação vertical e atualização BACKLOG.md
                  └──► [Checkpoint 2C] PR 2C revisado e integrado à main (Fechamento Onda 2)
```

---

## Lista de Tarefas (Resumo)

O detalhamento completo com critérios de aceite, comandos de verificação e arquivos previstos está em [tasks/onda-2-todo.md](file:///workspaces/ibaretama/tasks/onda-2-todo.md).

### PR 2A — Catálogo, Botânica Manual, Preços, Kits e Entrada Inicial (`feature/onda-2a-catalogo-botanica-estoque`)
- [x] **Task 1:** Criar migração definitiva `0002_catalog_and_inventory.sql` (`DAT-01`/`DAT-02`) e testes de esquema
- [x] **Task 2:** Implementar slice Onda 2 do contexto `Inventory` (`INITIAL_ENTRY` auditada + disponibilidade avulsa/kit)
- [x] **Task 3:** Implementar domínio puro `Catalog` (`Product` FSM, `Money`, `DOM-01`/`02`/`04`/`09`)
- [x] **Task 4:** Implementar repositórios SQLx e casos de uso `Catalog` (taxonomia, produtos, kits, auditoria de preço)
- [x] **Task 5:** Expor endpoints REST Admin (`/admin/taxonomy/*`, `/admin/products*`, `/admin/inventory/initial-entry`) com RBAC `cost_price` `ADMIN`-only
- [x] **Task 6:** Expor endpoints REST Públicos (`/api/v1/products`, `/api/v1/products/{slug}`) com filtros, paginação 24 e disponibilidade simplificada

### PR 2B — Imagens WebP, Stands e Open Graph Dinâmico (`feature/onda-2b-imagens-stands-og`)
- [x] **Task 7:** Implementar `ImageStorage` + `LocalImageStorage` + pipeline WebP (`image 0.25` + `webp 0.3`, `TEC-23`)
- [x] **Task 8:** Implementar galeria de produtos (1–6 fotos, principal, ordenação, `REAL`/`REPRESENTATIVE`) e rota `/media/images/*`
- [x] **Task 9:** Implementar agregado `Stand` (`DOM-05`/`06` FSM, ordenação N:N, regra de publicação com saldo, duplicação)
- [x] **Task 10:** Expor endpoints REST Admin e Públicos de Stands (`/admin/stands*`, `/stands`, `/stands/{slug}`)
- [ ] **Task 11:** Implementar shell HTML com Open Graph dinâmico via Rust para `/stands/{slug}` e `/produtos/{slug}` (`ADR-028`)
- [ ] **Task 12:** Criar teste de integração ponta a ponta validando integralmente o cenário vertical da Onda 2 no backend

### PR 2C — Frontend Mobile-First Admin e Storefront (`feature/onda-2c-frontend-catalogo-stands`)
- [ ] **Task 13:** Criar modelos e serviços Angular (`core`/`features`) alinhados ao OpenAPI 3.1
- [ ] **Task 14:** Implementar telas Admin mobile-first de Produtos, Taxonomia (autocomplete), Kits e Entrada Inicial
- [ ] **Task 15:** Implementar galeria Admin mobile-first (captura móvel, upload, reordenação, principal, real/representativa)
- [ ] **Task 16:** Implementar telas Admin mobile-first de Stands (CRUD, capa, ordenação, publicação, duplicação e link)
- [ ] **Task 17:** Implementar Storefront (Home stands, `/stands/:slug`, `/catalogo` com filtros/24 por página, `/produtos/:slug` com zoom e aviso de raiz nua)
- [ ] **Task 18:** Consolidar testes Vitest, verificar chunks lazy no `ng build` e atualizar `docs/BACKLOG.md`

---

## Riscos e Mitigações

| Risco | Impacto | Mitigação |
|---|---|---|
| Compilação nativa de `libwebp-sys` (crate `webp`) ou vulnerabilidade no `cargo audit` | Médio | Validar `image 0.25` + `webp 0.3` com `cargo audit` logo no início da Task 7; se `webp` introduzir falha de build/audit, avaliar codificação WebP nativa do `image 0.25` (lossless) ou crate alternativa via JEV + aprovação. |
| Exposição acidental de `cost_price`, `DRAFT` ou saldo exato em endpoints públicos ou para `MANAGER` | Alto | DTOs de leitura separados (`PublicProductDto`, `ManagerProductDto`, `AdminProductDto`) e testes automatizados explícitos garantindo ausência de `cost_price` para público e `MANAGER`. |
| Ativação de produto sem requisitos obrigatórios (`DOM-02/03/04/09`) ou publicação de stand sem estoque | Alto | Validação centralizada no caso de uso transacional (ativação exige ≥1 foto na Task 8; publicação de stand consulta `Inventory` para exigir ≥1 produto `ACTIVE` com `available > 0`). |
| Path traversal ou entrega de arquivos não-imagem em `/media/images/*` | Alto | Nomes internos gerados exclusivamente como UUID v4, validação estrita de formato UUID + variante (`300`/`800`/`1600`) antes de tocar o sistema de arquivos e `Content-Type: image/webp` fixo. |
| XSS via metadados Open Graph (`ADR-028`) | Alto | Escaping HTML/atributo determinístico aplicado a título, descrição e URL em todas as interpolações do shell HTML, coberto por testes de injeção. |

---

## Questões em Aberto (Para Alinhamento Antes de Iniciar)

1. **Aprovação do fatiamento em 3 PRs (2A → 2B → 2C):** confirma iniciarmos imediatamente pelo **PR 2A (`feature/onda-2a-catalogo-botanica-estoque`)**?
2. **Ativação de produto entre PR 2A e PR 2B:** como o upload de fotos entra no PR 2B (Task 8), no PR 2A a regra de ativação já exige ≥1 registro em `product_images` (`DOM-03`) — testável via seed no PR 2A e via upload multipart real no PR 2B — para nunca existir janela com regra relaxada. Confirma essa abordagem?
