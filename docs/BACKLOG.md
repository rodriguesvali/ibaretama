# Backlog inicial e decisões pendentes

Status: planejamento. Nenhum item foi implementado. A ordem abaixo é proposta, não compromisso de prazo.

| Épico | Entrega / saída esperada |
|---|---|
| E01 — Validação externa | POCs GIS, Mercado Pago e SuperFrete; evidências e limitações documentadas |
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

- [ ] Confirmar SuperFrete e transportadoras autorizadas para suculentas, inclusive raiz nua, documentação, origem/destino e responsabilidade por avarias; bloquear modalidades não elegíveis.
- [ ] Homologar Gmail SMTP com Lettre, conta exclusiva, senha de aplicativo e STARTTLS; verificar acesso SMTP na VPS, cotas, termos e entregabilidade. Implementar reenvio LOG-08 e validar comunicações obrigatórias ao consumidor. Canal e gatilhos de negócio aprovados em PRODUCT.md; sem e-mail por rejeição de pagamento ou mudanças rotineiras de status.
- [ ] Validar obrigações fiscais e fitossanitárias (IMA/RENASEM e trânsito vegetal conforme atividade e destino).
- [ ] Homologar cotação, contratação, etiqueta e rastreamento SuperFrete; confirmar saldo e custos.
- [ ] Homologar Mercado Pago: checkout, taxas efetivas, PIX, cartão, parcelamento, expiração, webhook, estorno e conciliação.
- [ ] Validar stack Rust: compilação e execução Docker, transações concorrentes SQLx, sessão PostgreSQL e bibliotecas de segurança.
- [ ] Homologar GIS: origens, login móvel, proteção CSRF e recuperação de sessão.
- [ ] Implementar login exclusivamente Google e cadastro automático conforme ADR-026; homologar fluxo em dispositivos móveis e navegadores de aplicativos, especialmente YouTube. Alternativas de login ficam fora do MVP.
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
- [ ] DOM-04 — Implementar e testar composição, disponibilidade, precificação e histórico dos kits; testar concorrência entre avulsas e kits, componentes comuns, exemplares únicos e indisponibilidade de componentes. Detalhar reserva e persistência nos tópicos subsequentes.
- [x] DOM-05 — Aprovar DOM-05.1 a DOM-05.9: vitrine temática, N:N, preços/estoque centralizados, URL exclusiva/Open Graph, vídeo opcional, ordenação manual, esgotados visíveis, carrinho compartilhado e atributos conforme PRODUCT.md.
- [ ] DOM-05 — Implementar e testar associação N:N, ordenação, critérios de publicação, URL/Open Graph, visibilidade de esgotados, consistência de preço/estoque entre stands e carrinho compartilhado. Seguir ciclo de vida aprovado no DOM-06; respeitar agregado Stand aprovado no DOM-10.
- [x] DOM-06 — Aprovar DOM-06.1 a DOM-06.10: quatro estados, FSM e critérios de publicação, CLOSED terminal, URL preservada/slug imutável, esgotamento independente, edição após publicação, exclusão apenas de rascunhos nunca publicados, sem publicação programada, duplicação como rascunho e independência de produtos/pedidos.
- [ ] DOM-06 — Implementar e testar FSM, autorização, critérios de publicação/reativação, transições inválidas e concorrentes, visibilidade pública por estado, URLs e Open Graph, edição, exclusão e duplicação. Testar esgotamento e reposição sem transição automática, independência de produtos e preservação de pedidos/reservas. Seguir comportamento do carrinho aprovado no COM-01.
- [x] DOM-07 — Aprovar DOM-07.1 a DOM-07.10: estoque centralizado, saldos físico/reservado/vendido/disponível, movimentações tipadas e imutáveis, regras por modalidade, perdas/reposições/ajustes, escopo comercial, consistência transacional, saldos materializados sem Event Sourcing e baixas comercial/física separadas.
- [ ] DOM-07 — Implementar e testar Inventory/InventoryMovement, movimentações compensatórias, transações concorrentes, saldos e invariantes, compras avulsas e kits, idempotência de pagamento/expedição e rastreabilidade. Implementar tratamento conforme LOG-06 e COM-09; não confundir perdas com liberação de estoque.
- [x] DOM-08 — Aprovar DOM-08.1 a DOM-08.11: reserva na confirmação do checkout, prazo inicial de 30 minutos sujeito à homologação, FSM de cinco estados, conciliação segura, pagamentos tardios excepcionais, worker Tokio/PostgreSQL a cada 60 segundos, uma reserva não finalizada por cliente, idempotência/recuperação, atomicidade de avulsas e kits e sem renovação automática.
- [ ] DOM-08 — Implementar e testar FSM, transações, concorrência, unicidade por cliente, recuperação após reinício, worker, webhooks duplicados, vencimento, indisponibilidade do gateway e pagamentos tardios. Homologar vencimentos da preferência e modalidades de pagamento Checkout Pro, segurança de liberação inclusive múltiplas tentativas, criação de preferência com resultado incerto; implementar retry/backoff, escalonamento, rate limiting e estorno conforme COM-08/09 e DAT-05. Não liberar estoque apenas pelo prazo local.
- [x] DOM-09 — Aprovar DOM-09.1 a DOM-09.10: preço único BRL, promoção opcional com vigência, custo privado opcional, auditoria, revalidação/aceite no checkout, proteção do preço reservado, precisão de duas casas/half-up, disponibilidade derivada, visibilidade simplificada e exclusão de cupons/motor de descontos.
- [ ] DOM-09 — Implementar e testar preço efetivo, vigência promocional, privacidade do custo, auditoria, mudanças concorrentes de preço, aceite explícito e snapshot do pedido, cálculos decimais/limites, disponibilidade de avulsas/kits/stands e indicadores reais de estoque; detalhar casos financeiros restantes nas fases subsequentes.
- [x] DOM-10 — Aprovar DOM-10.1 a DOM-10.10: sete contextos, quatro agregados, Value Objects/Newtypes, arquitetura hexagonal modular, independência do núcleo, transações ACID multiagregado quando necessárias, Domain/Application Services, repositórios específicos, consultas sem CQRS completo e eventos/outbox seletivos.
- [ ] DOM-10 — Implementar fronteiras e invariantes conforme ARCHITECTURE.md, com testes unitários e transacionais de concorrência; implementar modelo lógico DAT-01/02, contratos DAT-03 e agregados COM-10/LOG-05; detalhar migrações e schemas finais. Não criar infraestrutura especulativa.

Definição conceitual da Fase 2 (DOM-01 a DOM-10) concluída; itens de implementação, homologação e exceções operacionais permanecem abertos. DOM-11 é pós-MVP.

- [ ] DOM-11 — POC Ollaya para identificação botânica assistida: confirmar modelos vision disponíveis e licenças; preparar dataset de avaliação rotulado, estabelecer baseline sem treinamento e avaliar Top-1, Top-3, rejeição de desconhecidos, calibração, latência e recursos. Proposta inicial a validar: 5 famílias, 10 gêneros, 30 espécies/cultivares, 600 fotos, meta Top-3 de 90%. Separar exemplares físicos entre conjuntos e avaliar desempenho por classe. Investigar dataset próprio, especialização/fine-tuning e compatibilidade de execução somente após análise da baseline. Definir critérios de aceitação para eventual evolução pós-MVP. IA explicitamente fora do MVP; a POC não bloqueia sua entrega.

## Fase 3 — Carrinho, checkout, pagamentos e pedidos

- [x] COM-01 — Aprovar COM-01.1 a COM-01.11: intenção de compra sem reserva, acesso anônimo, carrinho compartilhado, Cart Aggregate Root, FSM de três estados, consolidação de itens, disponibilidade agregada, divergências explícitas, conversão atômica, recuperação e concorrência/idempotência.
- [ ] COM-01 — Implementar e testar agregado Cart, regras de quantidade e composição, divergências de preço/estoque/kit, produtos e stands alterados, conversão atômica com pedido/reserva e idempotência, recuperação sem reabertura de estados terminais.
- [x] COM-02 — Aprovar persistência e recuperação do carrinho conforme relatório v0.1 e PRODUCT.md/ARCHITECTURE.md.
- [ ] COM-02 — Implementar, testar e homologar quando aplicável.
- [x] COM-03 — Aprovar fluxo de checkout conforme relatório v0.1 e PRODUCT.md/ARCHITECTURE.md.
- [ ] COM-03 — Implementar, testar e homologar quando aplicável.
- [x] COM-04 — Aprovar formação e identidade do pedido conforme relatório v0.1 e PRODUCT.md/ARCHITECTURE.md.
- [ ] COM-04 — Implementar, testar e homologar quando aplicável.
- [x] COM-05 — Aprovar máquina de estados do pedido conforme relatório v0.1 e PRODUCT.md/ARCHITECTURE.md.
- [ ] COM-05 — Implementar, testar e homologar quando aplicável.
- [x] COM-06 — Aprovar integração com mercado pago conforme relatório v0.1 e PRODUCT.md/ARCHITECTURE.md.
- [ ] COM-06 — Implementar, testar e homologar quando aplicável.
- [x] COM-07 — Aprovar modalidades e tentativas de pagamento conforme relatório v0.1 e PRODUCT.md/ARCHITECTURE.md.
- [ ] COM-07 — Implementar, testar e homologar quando aplicável.
- [x] COM-08 — Aprovar webhooks e conciliação financeira conforme relatório v0.1 e PRODUCT.md/ARCHITECTURE.md.
- [ ] COM-08 — Implementar, testar e homologar quando aplicável.
- [x] COM-09 — Aprovar cancelamentos e estornos conforme relatório v0.1 e PRODUCT.md/ARCHITECTURE.md.
- [ ] COM-09 — Implementar, testar e homologar quando aplicável.
- [x] COM-10 — Aprovar invariantes e agregados do domínio comercial conforme relatório v0.1 e PRODUCT.md/ARCHITECTURE.md.
- [ ] COM-10 — Implementar, testar e homologar quando aplicável.

## Fase 4 — Logística, clientes e financeiro

- [x] LOG-01 — Aprovar envio em raiz nua e elegibilidade (relatório v0.1).
- [ ] LOG-01 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] LOG-02 — Aprovar embalagem e cálculo de frete (relatório v0.1).
- [ ] LOG-02 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] LOG-03 — Aprovar cotação e escolha (relatório v0.1).
- [ ] LOG-03 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] LOG-04 — Aprovar contratação, etiqueta e despacho (relatório v0.1).
- [ ] LOG-04 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] LOG-05 — Aprovar rastreamento e fsm logística (relatório v0.1).
- [ ] LOG-05 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] LOG-06 — Aprovar perdas, bloqueios e transferências (relatório v0.1).
- [ ] LOG-06 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] LOG-07 — Aprovar identidade, endereço e privacidade (relatório v0.1).
- [ ] LOG-07 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] LOG-08 — Aprovar atendimento e notificações (relatório v0.1).
- [ ] LOG-08 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] LOG-09 — Aprovar financeiro operacional (relatório v0.1).
- [ ] LOG-09 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] LOG-10 — Aprovar fiscal e conformidade (relatório v0.1).
- [ ] LOG-10 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.

## Fase 5 — UX/UI

- [x] UX-01 — Aprovar identidade e navegação (relatório v0.1).
- [ ] UX-01 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] UX-02 — Aprovar catálogo e stands (relatório v0.1).
- [ ] UX-02 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] UX-03 — Aprovar compra e acompanhamento (relatório v0.1).
- [ ] UX-03 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] UX-04 — Aprovar administração mobile first (relatório v0.1).
- [ ] UX-04 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] UX-05 — Aprovar acessibilidade (relatório v0.1).
- [ ] UX-05 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] UX-06 — Aprovar estados de interface e validação de fluxos (relatório v0.1).
- [ ] UX-06 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.

## Fase 6 — Dados, FSM, APIs e NFRs

- [x] DAT-01 — Aprovar modelo lógico de persistência (relatório v0.1).
- [ ] DAT-01 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] DAT-02 — Aprovar constraints, índices e concorrência (relatório v0.1).
- [ ] DAT-02 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] DAT-03 — Aprovar rest e contratos (relatório v0.1).
- [ ] DAT-03 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] DAT-04 — Aprovar fsm, eventos e coordenação (relatório v0.1).
- [ ] DAT-04 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] DAT-05 — Aprovar segurança (relatório v0.1).
- [ ] DAT-05 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] DAT-06 — Aprovar privacidade e retenção (relatório v0.1).
- [ ] DAT-06 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] DAT-07 — Aprovar metas operacionais (relatório v0.1).
- [ ] DAT-07 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.
- [x] DAT-08 — Aprovar testes e ci/cd (relatório v0.1).
- [ ] DAT-08 — Executar, implementar, testar e homologar conforme PRODUCT.md/ARCHITECTURE.md, quando aplicável.

## Fase 7 — Revisão final e entrega

- [x] FIN-01 — Aprovar sequência de execução por ondas.
- [x] FIN-02 — Aprovar cenários ponta a ponta obrigatórios.
- [x] FIN-03 — Aprovar métricas e estratégia de piloto.
- [x] FIN-04 — Aprovar gates de produção (a execução dos gates permanece pendente).
- [x] FIN-05 — Aprovação integral, sem ressalvas, pelo responsável após leitura do relatório v0.1 de 19/12/2026. Decisões COM-02–10, LOG-01–10, UX-01–06, DAT-01–08 e FIN-01–05 (38 tópicos) consolidadas nos cinco arquivos existentes.

### FIN-01 — Ondas de implementação (todas pendentes)

| Onda | Entrega verificável | Dependência |
|---|---|---|
| 0 | POCs de risco: GIS no YouTube, Mercado Pago, frete raiz nua, SMTP, concorrência SQLx, embalagem e compliance | Escopo aprovado; credenciais de teste e respostas oficiais |
| 1 | Fundação: monólito, Angular, PostgreSQL, Compose dev, CI, migrações, sessões, RBAC, auditoria | Onda 0 parcial e stack validada |
| 2 | Catálogo, fotos, botânica manual, preço, kits, stands, links/OG | Fundação, DOM-01–06/09 |
| 3 | Estoque, movimentos, reserva, concorrência, perdas e administração | Catálogo, DOM-07/08/10 e LOG-06 |
| 4 | Carrinho, merge, checkout, pedido, frete estimado, pagamento sandbox | Estoque, COM-01–08, LOG-02/03 |
| 5 | Expedição, etiqueta, rastreamento, atendimento, estornos, financeiro, área cliente | Onda 4, COM-09/10, LOG-04–10 |
| 6 | UX final, carga, segurança, restore, homologação real, documentação e release piloto | Todas as anteriores, gates FIN-04 |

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
- [ ] Integrações: GIS mobile/WebView, Checkout Pro variante/expiração/métodos/tarifas/estorno, SuperFrete elegibilidade/cotação/etiqueta/rastreio, Gmail SMTP; testes reais controlados.
- [ ] Operação: embalagem validada pela gestora, perdas/devoluções, saldos/conciliação, restore medido, domínio/VPS/backup/custos/segredos configurados.
- [ ] Qualidade: ADR-018, segurança/RBAC, desempenho DAT-07, acesso comprador/gestora, documentação e aceite explícito do release.

### FIN-05 — Governança da aprovação

Fases 1 a 7 conceitualmente aprovadas. A aprovação não equivale a homologação, contratação, implantação, autorização de produção ou conclusão de desenvolvimento. Condições de fornecedor, parâmetros a medir, logo final, dados fiscais/fitossanitários e migrações/contratos detalhados seguem pendentes. DOM-11 permanece pós-MVP. Manter as fontes oficiais do relatório como referências para consulta atualizada na homologação: Mercado Pago Checkout Pro Preferences/Orders, webhooks e estornos; SuperFrete (https://ajuda.superfrete.com/artigo/posso-enviar-flores-ou-plantas/); IMA (https://www.ima.mg.gov.br/sanidade-vegetal/renasem e https://www.ima.mg.gov.br/sanidade-vegetal/transito-vegetal); MAPA trânsito vegetal; CDC Lei 8.078/1990, Decreto 7.962/2013, LGPD Lei 13.709/2018; Google GIS integração e verificação de ID token. Não presumir autorização com base apenas em documentação pública.

## Governança

Atualizar PRODUCT.md quando requisitos forem aprovados; ARCHITECTURE.md quando decisões técnicas mudarem; este arquivo quando uma pendência for resolvida. Registrar evidências de homologação sem dados sensíveis. Não duplicar especificações em issues; referenciar IDs dos requisitos quando necessário.
