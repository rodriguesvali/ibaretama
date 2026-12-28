# Backlog inicial e decisões pendentes

Planejamento conceitual aprovado. Nenhum item implementado. FIN-01 define a ordem de execução. Os épicos E01–E09 agrupam o escopo e não definem outra sequência. As aprovações de COM-02–10, LOG-01–10, UX-01–06 e DAT-01–08 estão consolidadas em FIN-05. As caixas abertas nas fases 3 a 6 exigem implementação, testes e homologação quando aplicável. Os cenários destacados complementam as regras de PRODUCT.md e ARCHITECTURE.md.

| Épico | Entrega / saída esperada |
|---|---|
| E01 — Validação externa | POCs GIS, Mercado Pago e Melhor Envio; evidências e limitações documentadas |
| E02 — Fundação | Crate Rust/Axum modular, SQLx/PostgreSQL, migrações, configuração, CI e testes básicos |
| E03 — Identidade | Login GIS, sessão, autorização e proteção de recursos |
| E04 — Catálogo | Cadastro mobile de produtos, fotografias, kits e estoque |
| E05 — Stands | Publicação de vitrines e links compartilháveis |
| E06 — Checkout | Carrinho, cotação elegível, reserva transacional e pedido |
| E07 — Pagamentos | Checkout Pro, confirmação verificada, estorno e conciliação |
| E08 — Expedição | Contratação, impressão de etiqueta, status e rastreamento na área autenticada |
| E09 — Operação | Homologação ponta a ponta, requisitos legais, privacidade, implantação e recuperação |

## Pendências prioritárias

### Decisões tecnológicas

As 29 decisões TEC estão aprovadas em ARCHITECTURE.md. Permanecem pendentes implantação, homologação e parâmetros não definidos; fornecedor da VPS será escolhido na implantação.

### Implementação e homologação

- [ ] Implementar ADR-029 a ADR-032: web responsiva sem PWA, Caddy, Cloudflare com TLS estrito e cache exclusivamente público, Restic e pg_dump com backup externo a cada 6 horas, retenção diária/semanal/mensal e restauração mensal. Validar RPO/RTO, consistência de imagens e banco, segurança da origem, recuperação e reconciliação das integrações. Selecionar destino de backup e confirmar custos na implantação.

- [ ] Implementar Angular Material + Tailwind CSS + CDK (ADR-027), validando temas, resets CSS, acessibilidade e responsividade; adotar CSR e metadados Open Graph dinâmicos via Rust para URLs públicas de stands e produtos (ADR-028), testando navegação direta, escaping, cache e prévias em redes sociais. Sem runtime Node.js em produção.

- [ ] Implementar e validar bibliotecas Rust e documentação OpenAPI/Swagger (ADR-020), baseline e sistema operacional (ADR-021), processamento de imagens (ADR-022), sessões (ADR-023), precisão monetária (ADR-024), configuração e segredos (ADR-025) e login Google exclusivo (ADR-026). Verificar compatibilidade, licenças e segurança; validar qualidade de imagens, limites de upload, serialização decimal e tratamento de segredos. Homologar Checkout Pro (ADR-008).

- [ ] Implementar estratégia de testes ADR-018 (Cargo Test, Vitest, Angular TestBed, Testcontainers/PostgreSQL, wiremock, Playwright, k6, cargo-llvm-cov e Vitest Coverage), quality gates e metas de cobertura; definir critérios de carga e validar compatibilidade das ferramentas. Homologar integrações reais separadamente.

- [ ] Implementar observabilidade ADR-017: logs estruturados e correlação, rotação Docker, health checks, monitoramento HTTP externo e recursos da VPS, auditoria de negócio e testes de proteção de dados; definir retenção e limites operacionais.

- [ ] Confirmar Melhor Envio e transportadoras autorizadas para suculentas, inclusive raiz nua, documentação, origem/destino e responsabilidade por avarias; bloquear modalidades não elegíveis.
- [ ] Homologar Gmail SMTP com Lettre, conta exclusiva, senha de aplicativo e STARTTLS; verificar acesso SMTP na VPS, cotas, termos e entregabilidade. Implementar reenvio LOG-08 e validar comunicações obrigatórias ao consumidor. Canal e gatilhos de negócio aprovados em PRODUCT.md; sem e-mail por rejeição de pagamento ou mudanças rotineiras de status.
- [ ] Validar obrigações fiscais e fitossanitárias (IMA/RENASEM e trânsito vegetal conforme atividade e destino).
- [ ] Homologar cotação, contratação, etiqueta e rastreamento Melhor Envio; confirmar saldo e custos.
- [ ] Homologar Mercado Pago: checkout, taxas efetivas, PIX, cartão, parcelamento, expiração, webhook, estorno e conciliação.
- [ ] Validar stack Rust: compilação e execução Docker, transações concorrentes SQLx, sessão PostgreSQL e bibliotecas de segurança.
- [ ] Homologar GIS: origens, login móvel, proteção CSRF e recuperação de sessão.
- [ ] Implementar login exclusivamente Google e cadastro automático conforme ADR-026; homologar o percurso UX-03 a partir do YouTube em dispositivos móveis. Alternativas de login ficam fora do MVP.
- [ ] Implementar e testar RBAC aprovado (ADR-006), propriedade de recursos, negação por padrão, atribuição explícita de privilégios, invalidação de sessões e criação segura do primeiro ADMIN.
- [ ] Homologar tower-sessions com PostgreSQL: compatibilidade, expiração, rotação, logout, revogação, limpeza e proteção CSRF; validar política aprovada no TEC-24/ADR-023 (inatividade, duração absoluta e sessões simultâneas).
- [ ] Implementar e validar estoque, kits, stands, embalagem, cancelamentos e devoluções conforme DOM/COM/LOG aprovados; homologar procedimentos operacionais com a gestora.
- [ ] Definir domínio, identidade visual e custos operacionais; selecionar fornecedor, região e dimensionamento da VPS na implantação. Validar baseline de versões aprovado no ADR-021 e fixar versões compatíveis.
- [ ] Confirmar visibilidade do repositório; não armazenar dados pessoais ou segredos.
- [ ] Implementar CI/CD aprovado (ADR-016): proteção de main, PRs e quality gates, GitHub Actions, publicação GHCR por digest, release com aprovação manual, deploy Compose, migrações, health checks e rollback compatível. Validar permissões, segredos e mecanismo de aprovação.

## Fase 2 — Modelagem do domínio

- [x] DOM-01 — Aprovar as três dimensões independentes: identidade botânica, modalidade comercial e características descritivas.
- [x] DOM-01.4 a DOM-01.6 — Aprovar FSM DRAFT/ACTIVE/INACTIVE/ARCHIVED, esgotamento independente e arquivamento terminal com preservação do histórico.
- [x] DOM-01.7 a DOM-01.10 — Aprovar SKU único/imutável após ativação, modalidade imutável após ativação, exclusão física somente de rascunho nunca ativado sem referências e demais invariantes complementares conforme PRODUCT.md.
- [ ] DOM-01 — Implementar e testar FSM, requisitos de ativação, identidade, imutabilidade, exclusão e invariantes aprovadas. Implementar transferências entre SKUs conforme LOG-06.
- [x] DOM-02 — Definir cadastro botânico manual pela gestora; base de conhecimento previamente alimentada, importação e APIs externas fora do MVP.
- [x] DOM-02 — Aprovar campos botânicos, de cultivo e comerciais e obrigatoriedade conforme PRODUCT.md; excluir coloração e permitir autocomplete de referências cadastradas manualmente.
- [ ] DOM-02 — Implementar cadastro e filtros aprovados; detalhar estrutura física e validação das referências taxonômicas na fase de dados.
- [ ] Pós-MVP — Reavaliar base de conhecimento botânico e fontes taxonômicas (cobertura, licenças e importação), inclusive para DOM-11; não bloquear MVP.
- [x] DOM-03 — Aprovar fotografias e apresentação comercial conforme PRODUCT.md.
- [ ] DOM-03 — Implementar galeria de 1 a 6 fotografias, principal, ordenação, substituição, captura móvel, ampliação e identificação representativa/real; validar regras por modalidade e processamento TEC-23.
- [x] DOM-04 — Aprovar DOM-04.1 a DOM-04.7: composição fixa, STANDARD/UNIQUE, sem kits aninhados, estoque derivado, preço independente, reserva/baixa atômicas e identidade comercial própria.
- [ ] DOM-04 — Implementar e testar composição, disponibilidade, precificação e histórico dos kits; testar concorrência entre avulsas e kits, componentes comuns, exemplares únicos e indisponibilidade de componentes. Aplicar DOM-08 e DAT-01/02.
- [x] DOM-05 — Aprovar DOM-05.1 a DOM-05.9: vitrine temática, N:N, preços/estoque centralizados, URL exclusiva/Open Graph, vídeo opcional, ordenação manual, esgotados visíveis, carrinho compartilhado e atributos conforme PRODUCT.md.
- [ ] DOM-05 — Implementar e testar associação N:N, ordenação, critérios de publicação, URL/Open Graph, visibilidade de esgotados, consistência de preço/estoque entre stands e carrinho compartilhado. Seguir ciclo de vida aprovado no DOM-06; respeitar agregado Stand aprovado no DOM-10.
- [x] DOM-06 — Aprovar DOM-06.1 a DOM-06.10: quatro estados, FSM e critérios de publicação, CLOSED terminal, URL preservada/slug imutável, esgotamento independente, edição após publicação, exclusão apenas de rascunhos nunca publicados, sem publicação programada, duplicação como rascunho e independência de produtos/pedidos.
- [ ] DOM-06 — Implementar e testar FSM, autorização, critérios de publicação/reativação, transições inválidas e concorrentes, visibilidade pública por estado, URLs e Open Graph, edição, exclusão e duplicação. Testar esgotamento e reposição sem transição automática, independência de produtos e preservação de pedidos/reservas. Seguir comportamento do carrinho aprovado no COM-01.
- [x] DOM-07 — Aprovar DOM-07.1 a DOM-07.10: estoque centralizado, saldos físico/reservado/vendido/disponível, movimentações tipadas e imutáveis, regras por modalidade, perdas/reposições/ajustes, escopo comercial, consistência transacional, saldos materializados sem Event Sourcing e baixas comercial/física separadas.
- [ ] DOM-07 — Implementar e testar Inventory/InventoryMovement, movimentações compensatórias, transações concorrentes, saldos e invariantes, compras avulsas e kits, idempotência de pagamento/expedição e rastreabilidade. Implementar tratamento conforme LOG-06 e COM-09; não confundir perdas com liberação de estoque.
- [x] DOM-08 — Aprovar DOM-08.1 a DOM-08.11: reserva na confirmação do checkout, prazo inicial de 30 minutos sujeito à homologação, FSM de cinco estados, conciliação segura, pagamentos tardios excepcionais, worker Tokio/PostgreSQL a cada 60 segundos, uma reserva não finalizada por cliente, idempotência/recuperação, atomicidade de avulsas e kits e sem renovação automática.
- [ ] DOM-08 — Implementar e testar FSM, transações, concorrência, unicidade por cliente, recuperação após reinício, worker, webhooks duplicados, vencimento, indisponibilidade do gateway e pagamentos tardios. Homologar vencimentos da sessão e das tentativas na variante de Checkout Pro escolhida, segurança de liberação inclusive múltiplas tentativas, criação de sessão com resultado incerto; implementar retry/backoff, escalonamento, rate limiting e estorno conforme COM-08/09 e DAT-05. Não liberar estoque apenas pelo prazo local.
- [x] DOM-09 — Aprovar DOM-09.1 a DOM-09.10: preço único BRL, promoção opcional com vigência, custo privado opcional, auditoria, revalidação/aceite no checkout, proteção do preço reservado, precisão de duas casas/half-up, disponibilidade derivada, visibilidade simplificada e exclusão de cupons/motor de descontos.
- [ ] DOM-09 — Implementar e testar preço efetivo, vigência promocional, privacidade do custo, auditoria, mudanças concorrentes de preço, aceite explícito e snapshot do pedido, cálculos decimais/limites, disponibilidade de avulsas/kits/stands e indicadores reais de estoque; aplicar LOG-09.
- [x] DOM-10 — Aprovar DOM-10.1 a DOM-10.10: sete contextos, quatro agregados, Value Objects/Newtypes, arquitetura hexagonal modular, independência do núcleo, transações ACID multiagregado quando necessárias, Domain/Application Services, repositórios específicos, consultas sem CQRS completo e eventos/outbox seletivos.
- [ ] DOM-10 — Implementar fronteiras e invariantes conforme ARCHITECTURE.md, com testes unitários e transacionais de concorrência; implementar modelo lógico DAT-01/02, contratos DAT-03 e agregados COM-10/LOG-05; detalhar migrações e schemas finais. Não criar infraestrutura especulativa.

Definição conceitual da Fase 2 (DOM-01 a DOM-10) concluída; itens de implementação, homologação e exceções operacionais permanecem abertos. DOM-11 é pós-MVP.

- [ ] DOM-11 — POC Ollaya para identificação botânica assistida: confirmar modelos vision disponíveis e licenças; preparar dataset de avaliação rotulado, estabelecer baseline sem treinamento e avaliar Top-1, Top-3, rejeição de desconhecidos, calibração, latência e recursos. Proposta inicial a validar: 5 famílias, 10 gêneros, 30 espécies/cultivares, 600 fotos, meta Top-3 de 90%. Separar exemplares físicos entre conjuntos e avaliar desempenho por classe. Investigar dataset próprio, especialização/fine-tuning e compatibilidade de execução somente após análise da baseline. Definir critérios de aceitação para eventual evolução pós-MVP. IA explicitamente fora do MVP; a POC não bloqueia sua entrega.

## Fase 3 — Carrinho, checkout, pagamentos e pedidos

- [x] COM-01 — Aprovar COM-01.1 a COM-01.11: intenção de compra sem reserva, acesso anônimo, carrinho compartilhado, Cart Aggregate Root, FSM de três estados, consolidação de itens, disponibilidade agregada, divergências explícitas, conversão atômica, recuperação e concorrência/idempotência.
- [ ] COM-01 — Implementar e testar agregado Cart, regras de quantidade e composição, divergências de preço/estoque/kit, produtos e stands alterados, conversão atômica com pedido/reserva e idempotência, recuperação sem reabertura de estados terminais. Trocar um componente do kit mantendo o preço e reabrir o carrinho duas vezes. Manter o aviso até o aceite explícito.
- [ ] COM-02 — Vincular visitante a cliente sem carrinho e manter ACTIVE. Com carrinho existente, unificar uma vez, expirar só a origem e repetir login sem somar novamente. Testar logout e expiração.
- [ ] COM-03 — Confirmar com oferta vigente. Repetir clique sem duplicar pedido. Oferta vencida ou alterada exige revisão. Sem frete elegível, preservar carrinho e não cobrar.
- [ ] COM-04 — Alterar catálogo, foto e endereço após compra. Manter o histórico original e rastrear revisões autorizadas.
- [ ] COM-05 — Testar transições válidas e inválidas e negar despacho pendente, cancelado, bloqueado ou sem documento obrigatório.
- [ ] COM-06 — Homologar uma variante de Checkout Pro. Simular timeout após criação remota e recuperar a tentativa sem cobrança paralela.
- [ ] COM-07 — Verificar PIX e cartão, vencimentos e múltiplas tentativas. Aplicar só uma aprovação ao pedido e registrar cobranças extras como exceção.
- [ ] COM-08 — Testar assinatura inválida, duplicação, atraso, divergência, queda e reinício. Conciliar todas as tentativas antes de liberar saldo.
- [ ] COM-09 — Simular cancelamento simultâneo ao pagamento ou ao despacho. Testar estorno parcial, incerto e repetido, autorização e limite capturado. Reintegrar apenas devolução apta.
- [ ] COM-10 — Rastrear do carrinho ao estorno. Simular falha durante a confirmação e comprovar reversão integral dos efeitos locais.

## Fase 4 — Logística, clientes e financeiro

- [ ] LOG-01 — Evidenciar autorização por espécie, rota, modalidade e documentos. Bloquear combinações sem evidência, inclusive em kits mistos.
- [ ] LOG-02 — Validar com a gestora um volume com kit e avulsa. Medir peso bruto e caixa, sem dupla embalagem. Recusar conjunto sem caixa adequada.
- [ ] LOG-03 — Testar CEP inválido, serviço indisponível, cotação vencida e recotação com endereço real.
- [ ] LOG-04 — Simular timeout e reimpressão sem segunda compra de etiqueta. Registrar uma única saída física, mesmo com despacho repetido.
- [ ] LOG-05 — Validar rastreio e entrega por evidência. Testar atraso, cancelamento de etiqueta e reemissão sem dois envios ativos.
- [ ] LOG-06 — Testar quarentena, transferência, perda e realocação. Se o único exemplar reservado for perdido e o pagamento chegar, manter saldo apto zero, reclassificar o déficit como vendido e bloquear despacho até resolução. Cancelar sem criar saldo fictício. *(Implementado e comprovado no contexto `Inventory`/`StockReservation` na Onda 3 e integrado ao bloqueio de despacho de `Shipment` e cancelamento pré-despacho na Onda 5 — `inventory_operations.rs`, `reservation_use_cases.rs`, `reservation_concurrency.rs`, `shipments_fulfillment_wiremock.rs` e `refunds_returns_wiremock.rs`; validação operacional com a gestora e gates `FIN-04` permanecem pendentes antes de produção.)*
- [ ] LOG-07 — Validar primeiro ADMIN, revogação, isolamento entre clientes e alteração de endereço sem mudar pedido anterior.
- [ ] LOG-08 — Testar atendimento, aviso acionável, exceção obrigatória, tentativas e falha visível. Pagamento rejeitado não gera e-mail.
- [ ] LOG-09 — Conciliar pedido com estorno parcial, taxa e diferença de frete. Custo ausente continua desconhecido. Negar custos, relatórios e CSV ao MANAGER.
- [ ] LOG-10 — Registrar evidência fiscal e vegetal aplicável. Bloquear despacho com documentação obrigatória ausente e testar acesso restrito.

## Fase 5 — UX/UI

- [ ] UX-01 — Navegar no celular entre home, stand, catálogo, carrinho e conta em pt-BR. Validar moeda e datas locais.
- [ ] UX-02 — Testar filtros, paginação, galeria, links antigos e prévias. Garantir que rascunhos e custos permaneçam privados.
- [ ] UX-03 — Abrir link do YouTube no celular com carrinho vazio e com itens. Concluir login em navegador compatível, recuperar itens uma vez e consultar o pedido pendente.
- [ ] UX-04 — Gestora cadastra produto com foto, publica stand, prepara pedido e trata ocorrência pelo celular. Validar rascunhos e confirmação de ações irreversíveis.
- [ ] UX-05 — Verificar o fluxo principal desde 360 px, teclado, foco, contraste, rótulos, textos alternativos e anúncio de erros.
- [ ] UX-06 — Testar vazio, demora, erro e perda de rede. Recuperar sem simular sucesso nem duplicar operações.

## Fase 6 — Dados, FSM, APIs e NFRs

- [ ] DAT-01 — Testar migrações SQLx do zero e sobre versão anterior. Conferir a responsabilidade de escrita por contexto.
- [ ] DAT-02 — Disputar o mesmo UNIQUE em duas compras simultâneas, uma avulsa e outra em kit. Uma reserva vence e a outra não deixa efeitos parciais. Validar unicidade, saldos e histórico. *(Disputa concorrente de `StockReservation` isolada entre avulsa e `KIT` com lock global ordenado por `product_id` comprovada em `backend/tests/reservation_concurrency.rs` na Onda 3; integração atômica ao pedido no checkout permanece pendente na Onda 4.)*
- [ ] DAT-03 — Validar schemas por entrega no OpenAPI. Repetir chave e conteúdo com o mesmo resultado. Alterar conteúdo com a mesma chave retorna 409.
- [ ] DAT-04 — Reiniciar worker durante processamento, retomar sem efeito duplicado e sinalizar divergência na conferência diária.
- [ ] DAT-05 — Validar sessão, CSRF, limites, mudança de privilégios e acesso por proprietário. Testar requisições anônimas e autenticadas.
- [ ] DAT-06 — Verificar minimização, retenção, expurgo após restauração e ausência de dados sensíveis nos logs.
- [ ] DAT-07 — Medir latência, carga, LCP e recuperação nos cenários definidos. Registrar ambiente, resultados e divergências.
- [ ] DAT-08 — Demonstrar gates do PR, cobertura, artefato por digest, aprovação manual e compatibilidade de rollback.

## Fase 7 — Revisão final e entrega

- [x] FIN-01 — Aprovar sequência de execução por ondas.
- [x] FIN-02 — Aprovar cenários ponta a ponta obrigatórios.
- [x] FIN-03 — Aprovar métricas e estratégia de piloto.
- [x] FIN-04 — Aprovar gates de produção (a execução dos gates permanece pendente).
- [x] FIN-05 — Aprovação integral, sem ressalvas, pelo responsável após leitura do relatório v0.1 de 19/12/2026. Decisões COM-02–10, LOG-01–10, UX-01–06, DAT-01–08 e FIN-01–05 (38 tópicos) consolidadas nos cinco arquivos existentes.

### FIN-01 — Ondas de implementação (todas pendentes)

| Onda | Entrega verificável | Dependência |
|---|---|---|
| 0 | Provas de conceito e evidências de risco conforme critérios abaixo | Escopo aprovado. Contas de teste e respostas oficiais conforme cada prova |
| 1 | Fundação: monólito, Angular, PostgreSQL, Compose dev, CI, migrações, sessões, RBAC, auditoria | Prova técnica da onda 0 aprovada |
| 2 | Catálogo, fotos, botânica manual, preço, kits, stands e links/OG. Incluir entrada inicial auditada e consulta de disponibilidade por SKU avulso | Fundação, DOM-01–07/09 |
| 3 | Demais movimentos, perdas, administração e regras de reserva com testes de concorrência | Onda 2, DOM-07/08/10 e LOG-06 |
| 4 | Carrinho, merge, checkout, pedido e reserva atômicos, frete estimado e definitivo, pagamento sandbox | Estoque, COM-01–08, LOG-01–03 |
| 5 | Expedição, etiqueta, rastreamento, atendimento, estornos, financeiro, área cliente | Onda 4, COM-09/10, LOG-04–10 |
| 6 | UX final, carga, segurança, restore, homologação real, documentação e release piloto | Todas as anteriores, gates FIN-04 |

#### Onda 0 — Critérios de saída

- [x] Para iniciar a fundação, compilar aplicações mínimas nas versões escolhidas de Rust e Angular, executar migração e teste SQLx no PostgreSQL real, validar sessão persistida e demonstrar que duas transações disputando a última unidade produzem um único compromisso. Registrar versões e resultado reproduzível. *(Evidência registrada em `docs/evidence/onda-0-prova-tecnica.md` em 20/12/2026; validações externas paralelas e execução Docker/homologação integral permanecem pendentes.)*
- [ ] Em paralelo, registrar resultados e impedimentos de UX-03, COM-06–08, LOG-01–03, LOG-08 e LOG-10. Cada pendência condiciona o fluxo correspondente. Manter vendas reais bloqueadas até FIN-04.

#### Ondas 2 a 4 — Da vitrine à reserva

- [x] Na onda 2, pelo celular, a gestora ativa um UNIQUE com foto real. O sistema impede publicar o stand enquanto o único produto estiver sem saldo. A gestora registra a entrada de uma unidade, publica o stand e compartilha o link. O visitante vê foto, preço, indicação de exemplar único e envio em raiz nua. O custo permanece privado. *(Implementado e comprovado por testes automatizados backend/frontend em `backend/tests/onda_2_vertical.rs`, 66 testes Rust/PostgreSQL `18.7` e 14 testes Vitest/Angular 22; homologação em dispositivo móvel real, prévias externas de compartilhamento e gates `FIN-04` permanecem pendentes antes de produção.)*
- [x] Na onda 3, testar as regras da reserva de forma isolada. Na onda 4, integrar sua criação ao pedido na mesma transação de checkout. Não expor uma operação de reserva independente do checkout. *(Implementado e evidenciado por testes automatizados em PostgreSQL `18.7`, `wiremock` e Angular 22/Vitest — 115 testes Rust + 25 testes Vitest: Onda 3 com `StockReservation` isolado, `LOG-06` e `/admin/estoque`; Onda 4 com carrinho persistente/merge `COM-01/02`, empacotamento raiz nua `LOG-01..03` + Melhor Envio OAuth 2.0, `Orders` imutáveis `COM-04/05`, `ConfirmCheckout` atômico com `StockReservation` + `Idempotency-Key` `COM-03`, pagamentos Mercado Pago Checkout Pro `orders|preferences` + webhook HMAC-SHA256 com `payment_inbox` durável + `PaymentReservationReconciler` real `COM-06..08`, e telas mobile-first `/carrinho`, `/checkout`, `/checkout/retorno` e `/meus-pedidos`. Homologação real nos sandboxes Melhor Envio/Mercado Pago, WebView real em dispositivo móvel e gates `FIN-04` permanecem pendentes antes de produção.)*
- [x] Na onda 5, entregar expedição em raiz nua, documentação obrigatória (`LOG-10`), etiquetas e rastreamento Melhor Envio (`LOG-04/05`), cancelamento/estornos sob autorização exclusiva `ADMIN` e devoluções inspecionadas (`COM-09`), atendimento + outbox seletivo de e-mail com Lettre (`LOG-08`), financeiro operacional + CSV restrito a `ADMIN` (`LOG-09`), e telas mobile-first Admin/Cliente (`UX-03/04`). *(Implementado e comprovado por testes automatizados — 129 testes Rust/PostgreSQL `18.7`/`wiremock` + 28 testes Vitest/Angular 22 + `cargo audit` e `npm audit` sem vulnerabilidades críticas: `0007_shipments_and_compliance.sql`, `0008_refunds_and_returns.sql`, `0009_support_notifications_financial.sql`, `shipments_fulfillment_wiremock.rs`, `refunds_returns_wiremock.rs` incluindo corrida `cancel × dispatch` sem deadlock, `support_notifications_financial.rs`, `admin-operations-rbac.spec.ts` e `order-detail-page.spec.ts`. Homologação real em sandbox/produção — etiquetas Melhor Envio, estornos Mercado Pago, Gmail SMTP, documentação fiscal/IMA/MAPA — Onda 6 e gates `FIN-04` permanecem explicitamente pendentes antes de produção.)*
- [x] Na onda 6, concluir hardening de segurança HTTP/CSP/rate limits (`DAT-05`), consistência diária `ADMIN`-only (`DAT-04`), exportação LGPD (`DAT-06`), estado offline honesto (`UX-06`), páginas institucionais/privacidade/ajuda de acesso (`LOG-08`/`LOG-10`), suíte Playwright E2E (`ADR-018`), containers Docker pinados + Caddy CSR/OG + `compose.prod.yml` com Compose Secrets (`ADR-012`/`025`/`030`), scripts de backup Restic + drill real de `pg_dump`/`pg_restore` (`ADR-032`), baseline k6 (`DAT-07`), workflow GHCR com aprovação manual (`ADR-016`) e dossiê de homologação `FIN-04`. *(Implementado e comprovado por CI automatizada — 131 testes Rust/PostgreSQL `18.7` + 31 testes Vitest/Angular 22 + `cargo audit`/`npm audit` limpos + drill real `scripts/test-restore.sh` no PostgreSQL `18.7-trixie` com `48` tabelas, `9` migrações e RTO local medido de `1 s`. Todos os gates externos de produção listados em `docs/HOMOLOGATION-FIN-04.md` — homologação real de contas Melhor Envio, Mercado Pago, Gmail SMTP, WebView móvel, parecer contábil/IMA/MAPA, VPS/Cloudflare/Restic externo e aceite formal do piloto — permanecem explicitamente pendentes antes de liberar vendas reais.)*

Entregar verticalmente; testar compra antes de finalizar todas as telas. Definition of Done por história: ID aprovado, testes, revisão, documentação, sem regressão, evidência de homologação quando aplicável. Não estimar prazo/custo sem capacidade, carga e propostas de fornecedores.

### FIN-02 — Aceite ponta a ponta (pendente)

- [ ] Criar STANDARD/UNIQUE, kit e stand; abrir link do vídeo, carrinho anônimo, login e compra PIX/cartão.
- [ ] Disputa concorrente pelo mesmo UNIQUE: apenas uma reserva vence.
- [ ] Mudança de preço/kit/frete exige novo aceite.
- [ ] Pagamento tardio/duplicado, gateway fora, reinício: sem liberação/baixa indevida.
- [ ] Timeout da etiqueta e reimpressão sem cobrança dupla; expedição física única.
- [ ] Cancelamento antes/depois de pagamento, perda e devolução apta/inapta, estoque e financeiro conciliados.
- [ ] Negar acesso a pedido/custo alheio, preservar links antigos, upload seguro.
- [ ] Restore isolado com banco/imagens e reconciliação antes de reabrir vendas.
- [ ] Aceite COM-02/03: login repetido não duplica, persistência entre sessões, checkout desatualizado conflita, clique duplo gera um pedido, sem cotação válida não cobrar. Homologar WebView e navegador externo.
- [ ] Aceite COM-04–10: propriedade e número público sem vazamento; bloquear expedição pendente/cancelada/bloqueada/sem documentos; webhook falso, fora de ordem, valor divergente e timeout remoto; corrida cancelamento/pagamento/despacho; estorno parcial/incerto/duplicado, autoria e limite capturado; rastreabilidade de todos os agregados.

### FIN-03 — Piloto e métricas

- [ ] Medir conversão por stand (sem tracking pessoal desnecessário), pedidos pagos, abandono, tempo até despacho, divergência estoque, ocorrências de transporte/estorno e diferença de frete. Definir metas comerciais com dados reais.
- [ ] Piloto com catálogo pequeno, poucas rotas homologadas, limite diário definido pela gestora, revisão semanal, ampliar após estabilidade.

### FIN-04 — Gates de produção (todos pendentes)

- [ ] Legal/vegetal: contador, IMA/MAPA, enquadramento, documentos espécie/UF, CDC/LGPD, confirmação escrita de transportadora para raiz nua.
- [ ] Integrações: login Google em navegador compatível a partir do YouTube (UX-03), Checkout Pro variante/expiração/métodos/tarifas/estorno, Melhor Envio elegibilidade/cotação/etiqueta/rastreio, Gmail SMTP; testes reais controlados.
- [ ] Operação: embalagem validada pela gestora, perdas/devoluções, saldos/conciliação, restore medido, domínio/VPS/backup/custos/segredos configurados.
- [ ] Qualidade: ADR-018, segurança/RBAC, desempenho DAT-07, acesso comprador/gestora, documentação e aceite explícito do release.

### FIN-05 — Governança da aprovação

Fases 1 a 7 conceitualmente aprovadas. A aprovação não equivale a homologação, contratação, implantação, autorização de produção ou conclusão de desenvolvimento. Condições de fornecedor, parâmetros a medir, logo final, dados fiscais/fitossanitários e migrações/contratos detalhados seguem pendentes. DOM-11 permanece pós-MVP. Manter as fontes oficiais do relatório como referências para consulta atualizada na homologação: Mercado Pago Checkout Pro Preferences/Orders, webhooks e estornos; Melhor Envio (https://docs.melhorenvio.com.br/docs/introducao-a-api e guias de restrições das transportadoras parceiras); IMA (https://www.ima.mg.gov.br/sanidade-vegetal/renasem e https://www.ima.mg.gov.br/sanidade-vegetal/transito-vegetal); MAPA trânsito vegetal; CDC Lei 8.078/1990, Decreto 7.962/2013, LGPD Lei 13.709/2018; Google GIS integração e verificação de ID token. Não presumir autorização com base apenas em documentação pública.

## Governança

Atualizar PRODUCT.md quando requisitos forem aprovados; ARCHITECTURE.md quando decisões técnicas mudarem; este arquivo quando uma pendência for resolvida. Registrar evidências de homologação sem dados sensíveis. Não duplicar especificações em issues; referenciar IDs dos requisitos quando necessário.

### Verificação das correções da revisão técnica

- COM-08 e LOG-04. Testar timeout de criação de sessão ou compra de etiqueta, consulta indisponível e retomada após falha. Enquanto a conciliação estiver inconclusiva, manter a tentativa anterior e a reserva associada ao pagamento. Certificar os estados definitivos e o procedimento de tratamento de pendências na homologação FIN-04.
- COM-08, COM-09 e LOG-04. Cobrir sessão Orders encerrada com transações aninhadas, aprovação tardia após liberação, retorno de execução de estorno substituída e reinício entre a criação do carrinho de frete e o débito. Se o débito já tiver sido iniciado, a retomada exige conciliação.
- COM-03 e LOG-03. Validar alteração do endereço ou da elegibilidade após a cotação e troca do serviço de frete com respostas fora de ordem. O aceite exige uma cotação válida para o destino atual.
- LOG-09. Conferir resumo e CSV com mais de 500 pedidos. Medir custos apenas com o valor registrado no pedido. Custos históricos ausentes permanecem desconhecidos.
- ADR-028. Publicar as imagens de frontend e backend do mesmo release. O backend inclui o HTML produzido pelo build Angular, com os nomes dos arquivos JS e CSS daquele release. Verificar abertura direta e recarga de links públicos no Caddy.
- DAT-07. Medir catálogo com `k6 run tests/load/k6-baseline.js`. Para medir mutações, usar `K6_FLOW=cart` com `K6_PRODUCT_ID` de um produto ativo de teste, `K6_CART_SESSIONS` com dez sessões isoladas em JSON (campos `cookie` e `csrfToken`) e `K6_ORIGIN` se a origem confiável for diferente de `BASE_URL`. Usar carrinhos descartáveis e dados sintéticos. Os cenários medem catálogo e carrinho separadamente. O pico de checkout com provedores simulados continua como cenário de homologação. Em uma tabela temporária com 10.000 produtos sintéticos, o PostgreSQL manteve a varredura sequencial no teste com índices por trigramas. Reavaliar os planos com a distribuição de dados da homologação.
