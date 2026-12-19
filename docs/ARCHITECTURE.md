# Arquitetura — SAD e registro de decisões

Status: concepção inicial. Este documento reúne decisões e evita ADRs separados enquanto o projeto for pequeno.

## Decisões

| ADR | Decisão | Estado |
|---|---|---|
| 001 | Monólito modular Rust/Axum, Angular e PostgreSQL | Aceito; substitui Java/Spring Boot |
| 002 | SuperFrete para logística | Aceito, sujeito à homologação comercial e técnica |
| 003 | Mercado Pago para pagamentos | Aceito |
| 004 | Google Identity Services para autenticação | Aceito |
| 005 | Loja única, sem multitenancy ou marketplace | Aceito |
| 006 | RBAC simples ADMIN, MANAGER, CUSTOMER | Aceito |
| 007 | Sessão server-side PostgreSQL com cookie e tower-sessions | Aceito; sujeito à homologação |
| 008 | Checkout Pro hospedado (TEC-27) | Aceito; sujeito à homologação |
| 009 | GitHub como fonte de verdade da documentação | Aceito |
| 010 | Angular Material como biblioteca de componentes visuais | Aceito |
| 011 | Angular Signals + Services para gerenciamento de estado | Aceito |
| 012 | Hospedagem em VPS Linux com Docker Compose | Aceito; fornecedor e dimensionamento postergados para implantação |
| 013 | Armazenamento local de imagens em volume persistente Docker | Aceito |
| 014 | Acompanhamento de pedidos no sistema e notificações seletivas para ações do cliente | Aceito; e-mail por exceção |
| 015 | Gmail SMTP com Lettre para e-mails transacionais | Aceito; sujeito à homologação |
| 016 | GitHub Actions, GHCR, GitHub Flow e deploy manualmente autorizado | Aceito |
| 017 | Observabilidade enxuta com tracing, health checks e auditoria PostgreSQL | Aceito |
| 018 | Pirâmide de testes e quality gates automatizados | Aceito |
| 019 | Frontend Angular único, layouts separados e lazy loading por feature (TEC-14) | Aceito |
| 020 | Bibliotecas Rust e OpenAPI (TEC-19/20) | Aceito |
| 021 | Baseline de versões e Ubuntu Server LTS (TEC-21/29) | Aceito; compatibilidade a validar |
| 022 | Processamento de imagens (TEC-23) | Aceito |
| 023 | Política de sessões (TEC-24) | Aceito |
| 024 | Precisão monetária decimal (TEC-25) | Aceito |
| 025 | Configuração e segredos (TEC-26) | Aceito |
| 026 | Login Google exclusivo e cadastro automático (TEC-28) | Aceito |
| 027 | Tailwind CSS e Angular CDK complementares ao Angular Material (TEC-13) | Aceito |
| 028 | CSR com Open Graph dinâmico via Rust (TEC-15) | Aceito |
| 029 | PWA fora do MVP (TEC-16) | Aceito |
| 030 | Caddy como servidor web e proxy reverso (TEC-17) | Aceito |
| 031 | Cloudflare para DNS, CDN e proteção (TEC-18) | Aceito; sujeito à homologação |
| 032 | Backup externo criptografado com Restic e pg_dump (TEC-22) | Aceito |

## Estrutura

Angular (loja e área administrativa responsiva) → Rust/Axum → PostgreSQL. Adaptadores externos: GIS, Mercado Pago, SuperFrete. Fotografias em volume persistente local (ADR-013). Docker Compose em VPS Linux é a estratégia aprovada; CI/CD com GitHub Actions e GHCR está aprovado; PWA fica fora do MVP. Fornecedor, região e capacidade da VPS postergados para implantação; baseline de versões no ADR-021.

Módulos e Bounded Contexts aprovados no DOM-10: Identity, Catalog (produtos, stands, preços e composição de kits), Inventory (saldos, movimentações, reservas e consumo dos componentes), Checkout, Orders, Payments e Shipping. Limites claros, transações locais e interfaces apenas quando necessárias. Sem Redis, mensageria ou microsserviços por padrão. Eventos persistentes/outbox podem ser usados quando necessários para confiabilidade.

## Stack frontend

Angular e TypeScript como base, com organização Feature First conforme AGENTS.md. Angular Material é a biblioteca visual aprovada; Angular CDK complementa os componentes conforme necessidade (TEC-13). O gerenciamento de estado utiliza Angular Signals e Services, com estado local por feature e compartilhamento apenas quando necessário. Utilizar computed para valores derivados e RxJS quando adequado a fluxos assíncronos. Não adotar NgRx inicialmente; o backend permanece a fonte de verdade para preços, estoque, pedidos e pagamentos. Tailwind CSS para layout, espaçamento, responsividade e estilização complementar; utilizar a API pública de temas do Angular Material e evitar sobrescrever estruturas internas. CSR aprovado no TEC-15; ferramentas de testes definidas no ADR-018. Priorizar dependências com licenças permissivas e verificar compatibilidade de versões. PrimeNG não foi selecionado.

### Organização frontend (ADR-019 / TEC-14)

Uma única aplicação Angular, com Standalone Components, Angular Router, Reactive Forms e HttpClient. Layouts storefront (/) e administration (/admin) independentes visualmente, com lazy loading por feature e sem preloading administrativo para visitantes. Estrutura Feature First: core para serviços transversais, shared para componentes efetivamente reutilizados, layouts para shells de navegação e features para funcionalidades coesas (incluindo administration). Criar pastas e abstrações conforme necessidade. Autenticação compartilhada na mesma origem; guards de navegação não substituem RBAC e autorização por recurso no backend. Um build e uma imagem Docker frontend; Caddy é o proxy reverso e servidor estático aprovado (TEC-17). CSR é a estratégia aprovada (TEC-15), com arquivos estáticos e sem runtime Node.js em produção. Separação física futura somente se justificada.

### Renderização e compartilhamento (ADR-028 / TEC-15)

CSR no MVP: Angular executa no navegador e consome a API REST; Node.js apenas para desenvolvimento, build e testes. Para URLs públicas de stands e produtos, o backend Rust fornece o shell HTML inicial com metadados Open Graph específicos (título, descrição, imagem pública e URL canônica), escapando conteúdo não confiável e sem incluir dados privados. A aplicação Angular mantém a renderização do conteúdo e sua interatividade no cliente. Não implementar SSR completo nem distinguir conteúdo por user-agent. Validar prévias nos canais de compartilhamento, navegação direta, estados indisponíveis e cache/invalidação; não presumir garantia de indexação ou prévias imediatas. SSR/híbrido poderá ser reavaliado se SEO ou desempenho justificarem. Caddy encaminha as rotas públicas que exigem metadados dinâmicos ao Rust, conforme TEC-17.

## Stack backend

Rust, Axum, Tokio e SQLx são a base escolhida. Um único crate Cargo, organizado por módulos de negócio, com SQL explícito e migrações SQLx. Seleção aprovada (TEC-19): axum, tokio, sqlx, serde, serde_json, reqwest, tower, tower-http, openidconnect, tower-sessions, tower-sessions-sqlx-store, rust_decimal, uuid, chrono, thiserror, anyhow (fronteiras da aplicação), validator, lettre, image, webp (quando necessário), tracing, tracing-subscriber, utoipa e utoipa-swagger-ui. Validar versões compatíveis e segurança nas POCs; não adicionar dependências sem necessidade.

## Identidade e segurança

GIS é o único provedor de login no MVP; cadastro automático no primeiro login válido, catálogo público e autenticação obrigatória para finalizar compra ou acessar área pessoal. Sem senha própria, magic link, Apple ou Facebook. Recuperação da conta Google pelo próprio Google. GIS estabelece identidade; o backend controla autorização. Fluxo aprovado: Angular recebe ID token, backend verifica assinatura, emissor, audiência, expiração e nonce vinculado ao login quando aplicável, protege contra CSRF e cria sessão própria. Identidade externa identificada por (issuer, subject), não por e-mail. Não vincular contas automaticamente por coincidência de e-mail. Escopos mínimos; não pedir acesso a Gmail, Drive ou YouTube.

Novos clientes recebem exclusivamente CUSTOMER; privilégios administrativos concedidos explicitamente. RBAC no servidor e verificação de propriedade dos pedidos. Sessão server-side aprovada com tower-sessions e persistência PostgreSQL (tower-sessions-sqlx-store, compatibilidade a homologar). Cookie contém identificador opaco de sessão, com HttpOnly, Secure e SameSite=Lax; rotação após login e mudança de privilégio, expiração, revogação no logout e limpeza de sessões expiradas. Proteger operações mutáveis contra CSRF. Não utilizar Redis nem JWT próprio para sessões. TEC-24: clientes com expiração por inatividade de 7 dias e duração absoluta de 30 dias; ADMIN/MANAGER com 30 minutos de inatividade e duração absoluta de 12 horas. Sessões simultâneas permitidas; aplicar ambos os limites no servidor, revogar no logout e invalidar sessões afetadas por alteração de privilégio. Não armazenar credenciais de sessão em localStorage. MFA nas contas administrativas é recomendação, não garantia de MFA verificável pelo GIS.

### Matriz de autorização (ADR-006)

| Funcionalidade | ADMIN | MANAGER | CUSTOMER |
|---|---|---|---|
| Consultar catálogo, comprar e consultar próprios pedidos | Sim | Sim | Sim |
| Gerenciar produtos, stands, kits, estoque, pedidos e expedição | Sim | Sim | Não |
| Autorizar estornos e alterar configurações comerciais | Sim | Não | Não |
| Gerenciar usuários e atribuir privilégios | Sim | Não | Não |

RBAC nativo, sem Keycloak ou permissões dinâmicas no MVP. Negar por padrão operações não autorizadas; validar propriedade de recursos no backend. Route Guards Angular apenas para navegação. Invalidar sessões afetadas por mudanças de privilégios. Definir procedimento seguro de criação do primeiro ADMIN antes da produção. Cadastro automático e login exclusivamente Google aprovados no ADR-026; sem alternativa de login no MVP.

## Identificação botânica experimental (DOM-11)

Identificação assistida por IA fora do MVP. Ollaya como candidato a serviço auxiliar de inferência visual pós-MVP, sujeito a POC independente; começar sem treinamento adicional. Integração futura candidata via porta PlantIdentificationProvider e adaptador OllayaAdapter no backend Rust, sem dependência obrigatória no cadastro manual. Validar documentação vigente, capacidades multimodais, licenças, compatibilidade de modelos e recursos de execução. Comparar baseline e eventual modelo especializado em conjunto de teste independente, com separação por exemplar físico, classes desconhecidas, métricas Top-1/Top-3 por nível taxonômico, rejeição/calibração e latência. Confirmação humana obrigatória; não tratar pontuação do modelo como probabilidade calibrada sem evidência. Avaliar dataset próprio com imagens autorizadas e rótulos confiáveis; retenção específica e proveniência a definir, sem alterar a política vigente de imagens comerciais. Fine-tuning externo e compatibilidade de pesos/formato a investigar, não presumir suporte nativo. Nenhum serviço de produção ou GPU aprovado.

## Domínio e persistência

### DOM-10 — Fronteiras de domínio e consistência (aprovado)

Sete Bounded Contexts em um único crate Cargo e PostgreSQL compartilhado:

| Contexto | Responsabilidade |
|---|---|
| Identity | Usuários, autenticação, autorização e perfis |
| Catalog | Produtos, classificação botânica, composição de kits, preços e stands |
| Inventory | Estoque, movimentações, disponibilidade quantitativa, reservas e consumo de componentes |
| Checkout | Carrinho, cotação de frete e confirmação da compra |
| Orders | Pedidos e histórico comercial |
| Payments | Pagamentos, conciliação e estornos |
| Shipping | Preparação, etiquetas, expedição e rastreamento |

Agregados aprovados para Fase 2:

| Raiz | Elementos internos conceituais e responsabilidade |
|---|---|
| Product | BotanicalIdentity, CommercialAttributes e ProductPrice (Value Objects); ProductImage e KitComponent (entidades). Ciclo de vida, requisitos comerciais, preço e composição. Referenciar identidades botânicas reutilizáveis e produtos componentes sem incorporar outros agregados. |
| Stand | StandItem (entidade com ProductId e posição), Slug e CoverImage (Value Objects), StandStatus (enum). Ordenação, transições e identidade pública. Critérios envolvendo produtos/estoque coordenados pelo caso de uso. |
| Inventory | ProductId e StockBalance (Value Objects), um saldo por produto avulso. Integridade dos saldos; InventoryMovement é histórico imutável registrado atomicamente, sem carregar toda a coleção em memória. |
| StockReservation | ReservationItem (entidade com ProductId e quantidade), CustomerId, OrderId e Expiration (Value Objects), ReservationStatus (enum). FSM e compromisso temporário; coordenação transacional com estoques afetados. |

Usar Value Objects e Newtype Pattern idiomático em Rust para conceitos relevantes (IDs tipados, Sku, Money, Quantity, Slug, Weight, Dimensions, Email, StockBalance); encapsular validações, impedir estados inválidos e preservar regras de precisão aprovadas. Money comercial em BRL não negativo, com limites explícitos; casos financeiros negativos ainda pendentes. DOM-01.7–01.10: SKU único, SKU e modalidade imutáveis após primeira ativação, exclusão física apenas de rascunho nunca ativado sem referências, arquivamento preserva identidade/histórico, kit sem autorreferência/componente duplicado/aninhamento, fotos UNIQUE reais, identidade botânica reutilizável, pedidos históricos independentes de mudanças no catálogo. Transferências entre SKUs ainda pendentes.

Organização por contexto: domain/, application/, adapters/inbound/ e adapters/outbound/ conforme necessidade; shared/ apenas para compartilhamento efetivo e bootstrap/ para composição. Domain contém regras, agregados e Value Objects; application contém casos de uso, portas e coordenação transacional; inbound inclui Axum REST, webhooks, Tokio workers; outbound inclui SQLx e provedores externos. Dependências apontam para o núcleo; domínio e casos de uso independentes de frameworks, banco e serviços externos. Não criar pastas ou abstrações antecipadamente.

Transações ACID locais podem envolver múltiplos agregados quando invariantes exigirem. Fronteiras: preço + auditoria; perda + saldo + movimentação (ocorrências comprometidas ainda a definir); criação de reserva + pedido + estoques + movimentações; confirmação de pagamento + pedido + reserva + estoques + movimentações; expiração segura + reserva + estoques + movimentações + estado correspondente do pedido; expedição + pedido + estoques + movimentações. Casos de uso coordenam por interfaces entre módulos, respeitando responsabilidade de cada contexto. Chamadas externas fora de transações/bloqueios de banco. Não introduzir transações distribuídas. Estados e agregados comerciais/logísticos aprovados em COM-04/05/07/09/10 e LOG-05; implementação pendente.

Domain Services expressam regras puras entre conceitos (ex.: cálculo de disponibilidade de kits, consolidação de demanda, política de preço); Application Services coordenam casos de uso, autorização, I/O e transações (ex.: publicar stand, confirmar checkout/pagamento, conciliar reserva, registrar perda). Nomes ilustrativos, sem obrigação de criar uma classe/trait/arquivo por operação. Repositórios específicos orientados aos agregados, via portas e adaptadores SQLx; sem GenericRepository<T>. Consultas de catálogo, dashboards e relatórios podem usar SQL otimizado e DTOs de leitura através de portas de consulta, sem reconstruir agregados desnecessariamente ou impor infraestrutura completa de CQRS.

Domain Events seletivos (candidatos: ProductPriceChanged, StandPublished, StockReserved, ReservationReleased, PaymentConfirmed, OrderShipped); sem Event Bus genérico no MVP. Consistência imediata síncrona/transacional; Transactional Outbox apenas quando houver necessidade comprovada de processamento assíncrono confiável, com persistência atômica e tratamento idempotente. Não antecipar implementação de eventos, mensageria ou infraestrutura. Modelo lógico e contratos representativos aprovados em DAT-01–04; migrações físicas, schemas finais e implementação pendentes.

### Regras de domínio consolidadas

DOM-09 e DOM-01.4–01.6 aprovados: Product possui FSM DRAFT → ACTIVE; ACTIVE → INACTIVE/ARCHIVED; INACTIVE → ACTIVE/ARCHIVED; ARCHIVED terminal. Validar requisitos de ativação/reativação no backend, sem exigir estoque positivo; preservar histórico comercial. Disponibilidade não é estado persistido: derivar de ACTIVE, preço efetivo válido, requisitos comerciais e estoque, inclusive componentes KIT e estado PUBLISHED quando acessado via stand. Preço regular e promoção opcional por produto, vigência resolvida no backend; custo opcional privado, excluído dos DTOs públicos. Auditar alterações de preço/vigência conforme ADR-017. Revalidar preços no checkout e exigir novo aceite em divergências antes da transação de pedido/reserva; preservar snapshot monetário durante ACTIVE/RECONCILING e após pagamento. Respeitar precisão conforme TEC-25 complementado por DOM-09. Exibir indicadores reais de disponibilidade (poucas unidades de 1 a 3, exemplar UNIQUE disponível, esgotado), limitar seleção por saldo; saldos exatos na administração. Sem motor de descontos, cupons ou fidelidade. Invariantes complementares aprovadas em DOM-01.7–01.10 e limites conceituais em DOM-10; modelo físico a detalhar.

DOM-08 aprovado: StockReservation persistida em PostgreSQL, vinculada a pedido e cliente, com prazo inicial configurável de 30 minutos (sujeito à homologação), estado e quantidades consolidadas por SKU. FSM ACTIVE → RECONCILING/CONSUMED/CANCELLED; RECONCILING → CONSUMED/EXPIRED/CANCELLED; últimos três terminais. Uma reserva não finalizada por cliente, garantida também sob concorrência no banco. Criar pedido/reserva e movimentações em transação local após confirmação de checkout autenticado; nenhuma reserva parcial, nem renovação automática. Integração externa fora da transação de banco; persistir correlação e resultado incerto, evitar duplicidade e reconciliar falhas na criação da preferência. Worker Tokio no backend a cada 60 segundos consulta reservas pendentes persistidas e retoma após reinício; usar PaymentProvider, transições concorrentes idempotentes, revalidação transacional antes de aplicar resultado e logs de falhas. Não manter transação/bloqueio de banco durante chamadas de rede. Prazo atingido não libera estoque automaticamente; ACTIVE/RECONCILING mantêm compromisso até confirmação ou impossibilidade segura de pagamento, inclusive tentativas múltiplas e pagamentos em processamento. Pagamento tardio após liberação gera ocorrência financeira para estorno, sem consumir estoque automaticamente. Validar assinatura e estado oficial do gateway. Sem Redis, broker ou agendador externo. Retry/backoff, limites e escalonamento seguem COM-08 e DAT-05; cancelamento COM-09, capacidades do Checkout Pro a homologar; regras normativas em PRODUCT.md.

DOM-07 aprovado: Inventory mantém saldos materializados por SKU avulso (físico comercial, reservado e vendido aguardando expedição; disponível derivado pela diferença). InventoryMovement registra trilha imutável com tipo, quantidade, saldos antes/depois, ator, motivo, instante e referência de negócio. Não utilizar Event Sourcing. Atualizar saldos e histórico na mesma transação PostgreSQL; validar disponibilidade dentro da transação, usar bloqueio de registros (SELECT FOR UPDATE quando necessário) e ordem consistente por identificador de produto para reduzir deadlocks. Consolidar demandas dos componentes de kits e avulsas antes de reservar/baixar. Impedir saldos negativos e compromissos duplicados; operações de pagamento e expedição devem ser idempotentes. Confirmação de pagamento transfere reservado para vendido (baixa comercial); expedição reduz físico e vendido (baixa física), sem dupla redução da disponibilidade. UNIQUE limitado a um exemplar, sem reposição por outro; KIT sem estoque próprio. Regras e tipos de movimentação normativos em PRODUCT.md. Retirada temporária, perdas comprometidas e transferências seguem LOG-06; cancelamentos/devoluções COM-09, implementação pendente. Não incluir gestão completa de cultivo.

DOM-05: Stand representa vitrine temática e StandItem associa Stand a Product (N:N), com posição de exibição, sem copiar preços, estoque ou dados comerciais. Disponibilidade e preço são resolvidos pelas regras centrais de Product/Inventory e KIT; esgotamento deve refletir em todos os stands e permanecer visível sem habilitar compra. Carrinho compartilhado entre stands. Slug exclusivo e Open Graph dinâmico via Rust conforme ADR-028; link YouTube opcional, sem API YouTube no MVP. Campos e critérios de publicação normativos em PRODUCT.md. Stand é raiz de agregado aprovada no DOM-10; persistência física será detalhada na fase de dados. DOM-06 aprova FSM DRAFT → PUBLISHED; PUBLISHED → SUSPENDED ou CLOSED; SUSPENDED → PUBLISHED ou CLOSED; CLOSED terminal. Aplicar transições, critérios de publicação/reativação e autorização ADMIN/MANAGER no backend, conforme PRODUCT.md. Slug exclusivo e imutável após primeira publicação; preservar URLs públicas inclusive em suspensão/encerramento, com mensagem adequada e sem compra pelo stand nesses estados. Rascunhos privados; não listar SUSPENDED/CLOSED na página inicial. Esgotamento não altera estado; suspensão/encerramento não desativam produtos nem cancelam pedidos/reservas automaticamente. Permitir edição após publicação sem mudar slug e duplicação como novo DRAFT com identidade própria, sem copiar estoque. Exclusão física somente de rascunhos nunca publicados. Sem publicação programada no MVP. Validar transições concorrentes e consistência de metadados/cache público. Carrinho e checkout seguem COM-01–03; implementação pendente.

DOM-01: separar identidade botânica reutilizável, modalidade comercial e atributos descritivos, conforme PRODUCT.md. Product é o conceito comercial comum às modalidades STANDARD, UNIQUE e KIT. BotanicalFamily, BotanicalGenus, BotanicalSpecies e PlantIdentity são conceitos candidatos, não tabelas ou agregados aprovados; representar cultivares, híbridos e identificações incompletas sem exigir uma espécie artificial. A taxonomia não determina preço, estoque ou SKU. Limites conceituais de Product aprovados no DOM-10; cardinalidades e estrutura física das referências botânicas ainda a detalhar. DOM-02: cadastro botânico manual pela gestora no MVP, sem base taxonômica previamente alimentada, importador, APIs externas ou catálogo botânico independente. A estrutura Taxon autorreferenciada e outras propostas de normalização taxonômica não foram aprovadas; adotar estrutura mínima necessária, preservando a separação conceitual do DOM-01. Campos normativos em PRODUCT.md (DOM-02): família/gênero/espécie obrigatórios para avulsas comercializáveis, com exceção de espécie para cultivares/híbridos sem espécie definida; kits usam taxonomia dos componentes. Referências cadastradas progressivamente e reutilizadas via autocomplete. Cultivar e identificação híbrida opcionais; variegação e cristatação triestado (sim/não/não informado). Não manter campo de coloração nem duplicar nome científico. Modelo físico, cardinalidades e constraints definitivas ainda pendentes.

Entidades candidatas: User, UserIdentity, CustomerProfile, Address, Product, KitComponent, Stand, StandItem, Inventory, InventoryMovement, StockReservation, Cart, Order, OrderItem, Payment, Refund, Shipment. Sem StoreMembership ou tenant_id. Configuração comercial global. DOM-04: Product na modalidade KIT tem identidade e preço próprios e referencia componentes STANDARD/UNIQUE com quantidades inteiras positivas, sem kits aninhados ou estoque próprio. Disponibilidade derivada do menor quociente inteiro entre disponibilidade do componente e quantidade requerida; componentes indisponíveis/inativos bloqueiam venda. Consolidar demandas de cada componente em carrinho com avulsas e kits antes de reservar/baixar estoque, em transação PostgreSQL atômica e protegida contra concorrência; respeitar a unicidade de exemplares UNIQUE. Persistir composição histórica do pedido; não recalcular pedidos anteriores a partir do catálogo atual. Preço do kit independente dos preços individuais. Modelo físico permanece pendente (fase de dados); limites dos agregados de catálogo e estoque aprovados no DOM-10; regras de reserva aprovadas no DOM-08, protocolo externo a homologar.

PostgreSQL: integridade referencial, restrições de unicidade, transações para reservas e operações financeiras. TEC-25: rust_decimal::Decimal no Rust, NUMERIC no PostgreSQL, strings decimais em JSON/REST, strings decimais ou centavos inteiros no Angular para apresentação. Cálculos definitivos no backend; não usar ponto flutuante em cálculos monetários de negócio. DOM-09 complementa TEC-25/ADR-024: BRL, NUMERIC(14,2) para valores monetários finais, strings decimais REST com duas casas, arredondamento half-up para valores não negativos nos limites monetários definidos; preservar precisão intermediária e evitar arredondamentos sucessivos. Subtotal unitário × quantidade, total pela soma dos subtotais, frete e valores explicitamente autorizados. Validar escala/limites no backend. Regras para valores negativos e demais casos financeiros específicos a detalhar quando aplicáveis. Estados de pagamento, pedido e envio separados. Auditoria sem registrar segredos ou dados pessoais desnecessários.

### COM-01 — Agregado Cart e ciclo de vida (aprovado)

No contexto Checkout, Cart é Aggregate Root; CartItem referencia ProductId e quantidade positiva, único por produto dentro do carrinho. CartId, CustomerId opcional antes do login, CartStatus, timestamps de criação/alteração e versão para concorrência. FSM ACTIVE → CONVERTED ou EXPIRED, terminais; ACTIVE pode estar vazio. Um carrinho ativo por cliente autenticado, compartilhado entre stands. Não reservar estoque nem garantir preço no carrinho; consultar Catalog/Inventory por portas, consolidar demanda de avulsas e kits, validar UNIQUE <= 1 e sinalizar divergências sem eliminar itens/quantidades silenciosamente. Alterações de preço ou composição exigem aceite explícito antes da confirmação; stand suspenso/encerrado não invalida item comercializável por outro canal válido.

ConfirmCheckout coordena revalidação de preço, composição, disponibilidade e frete, conversão do Cart, criação de pedido/reserva e movimentações na mesma transação PostgreSQL, com controle de versão e idempotência, conforme DOM-08/09/10. Não manter chamadas externas dentro da transação. Pedido preserva snapshot e é independente do carrinho convertido. Recuperar itens de compras não concluídas em novo carrinho, com revalidação e sem reabrir estados terminais ou contornar unicidade da reserva. Persistência, identificação, merge e expiração seguem COM-02; contratos DAT-03, implementação pendente.

## Integrações

| Provedor | Documentação oficial |
|---|---|
| GIS | https://developers.google.com/identity/gsi/web/guides/overview |
| Mercado Pago | https://www.mercadopago.com.br/developers/pt |
| SuperFrete | https://developers.superfrete.com/ |

Mercado Pago: Checkout Pro hospedado aprovado (ADR-008), sem coleta direta de dados de cartão. Porta PaymentProvider para iniciar checkout, consultar, cancelar quando suportado, estornar e validar notificações. Verificar assinatura, consultar estado oficial e conferir pedido, valor e moeda; usar idempotência e conciliação. Não armazenar PAN/CVV. Redirecionamento do navegador não prova pagamento. Validar tarifas, expiração e modalidades em POC.

SuperFrete: porta ShippingProvider para cotar, contratar, obter etiqueta, rastrear e cancelar quando suportado. Persistir identificação do serviço e cotação escolhida. Validar dimensões, peso, saldo, vigência da cotação e elegibilidade de plantas. Evitar duplicidade na compra de etiquetas; reconciliar chamadas de resultado incerto. Não presumir autorização para transporte de plantas vivas.

GIS: configurar client ID, origens e domínios autorizados; validar login em navegadores móveis, inclusive acesso originado do YouTube. Documentação complementar: https://developers.google.com/identity/gsi/web/guides/verify-google-id-token

## Hospedagem

Uma VPS Linux (Ubuntu Server 26.04 LTS como referência) com Docker Compose hospeda o frontend Angular, o backend Rust/Axum e PostgreSQL com volume persistente. Caddy como proxy reverso HTTPS e servidor de arquivos estáticos, frontend e API na mesma origem, PostgreSQL restrito à rede interna e Cloudflare para DNS/CDN/proteção estão aprovados (ADR-030/031). Backups criptografados fora da VPS e restauração testada são requisitos operacionais. A VPS única é um ponto único de falha, aceito como característica da estratégia inicial, sem promessa de alta disponibilidade. Definir fornecedor, região, capacidade, monitoramento e destino de backups antes da produção; a escolha da VPS fica para a implantação. Sem Kubernetes ou banco gerenciado por padrão.

## Armazenamento de imagens

DOM-03 aprovado: galeria de 1 a 6 imagens para produto comercializável, com principal obrigatória, ordenação e substituição. Metadados devem permitir distinguir apresentação representativa da fotografia real conforme modalidade e regras de PRODUCT.md. Suportar captura móvel, seleção da galeria e ampliação no frontend. Manter os limites e formatos de TEC-23; validar quantidade e autorização no backend.

Utilizar volume Docker persistente dedicado às fotografias e PostgreSQL para metadados e referências. O backend valida formato, tamanho e dimensões, corrige orientação, remove EXIF (inclusive GPS) e gera variantes WebP otimizadas. Resoluções iniciais sugeridas: 300, 800 e 1600 px no maior lado, sem ampliar a imagem original. Limitar recursos de decodificação, gerar nomes internos seguros e restringir uploads a usuários autorizados. Incluir imagens e metadados em backups externos consistentes, com restauração testada.

Definir porta ImageStorage e adaptador LocalImageStorage, mantendo o domínio independente do sistema de arquivos. Não introduzir MinIO, S3 ou R2 no MVP; reavaliar somente se necessário. TEC-23: image para decodificação, orientação, validação e redimensionamento; webp para compressão ajustável quando necessário. Aceitar JPEG, PNG e WebP, até 15 MB por foto e 50 megapixels; gerar WebP com qualidade inicial 85%, ajustável após validação visual. Preservar proporções e fidelidade cromática, sem filtros que alterem a aparência das plantas. Não reter originais. Aplicar limites de memória/CPU e validar conteúdo real, não apenas extensão.

## Comunicação com clientes

A área autenticada é a fonte de acompanhamento dos pedidos. Notificações externas somente quando houver ação necessária do cliente ou obrigação legal. Não introduzir comunicação promocional, notificações rotineiras ou plataforma de mensageria. Canal externo aprovado: e-mail. Não notificar rejeição de pagamento por e-mail. Proposta: porta de notificação com adaptador de e-mail, envio confiável e idempotente, sem dados sensíveis na mensagem. Provedor inicial aprovado: conta Gmail exclusiva do Ibaretama, SMTP autenticado com STARTTLS (smtp.gmail.com:587), autenticação em duas etapas e senha de aplicativo, se disponível na conta. Utilizar Lettre no adaptador SMTP genérico da porta EmailProvider. Manter credenciais fora do código, GitHub e logs. Validar disponibilidade da senha de aplicativo, cotas, termos de uso, entregabilidade e acesso SMTP de saída na VPS antes da produção. Persistir tentativas e falhas, aplicar reenvio limitado e evitar duplicidades; aceitação SMTP não garante entrega. Resend, Brevo e SES ficam fora do MVP, salvo impedimento na homologação. Webhooks e conciliação dos provedores continuam independentes dessa política.

## CI/CD (ADR-016)

GitHub Flow: main estável, branches feature/*, fix/* e hotfix/*, tags vX.Y.Z para releases, sem develop permanente. Alterações de código via pull request e quality gates antes do merge. CI verifica formatação, lint, TypeScript, testes e builds Angular/Rust, auditoria de dependências e testes de integração PostgreSQL/E2E dos fluxos críticos. Ferramentas e critérios de testes definidos no ADR-018.

Após merge, construir imagens Docker e publicar no GitHub Container Registry (GHCR), identificadas por commit e digest imutável; releases versionadas. Deploy na VPS via Docker Compose somente após autorização manual, utilizando credenciais de privilégio mínimo e segredos externos. Controlar migrações, validar health checks e prever rollback de imagens quando compatível com o esquema; não presumir reversibilidade de migrações. Ambientes: desenvolvimento local, testes efêmeros na CI e produção na VPS. Staging permanente somente se necessário. Configuração de proteção de branches, workflows, acesso à VPS e estratégia de aprovação serão homologados antes da produção.

## Observabilidade (ADR-017)

Utilizar tracing, tracing-subscriber e tower-http para logs estruturados JSON em stdout, com request ID, duração, status HTTP e níveis configuráveis. Docker deve limitar tamanho e retenção dos logs. Não registrar tokens, cookies, credenciais ou dados pessoais desnecessários. Endpoints /health/live e /health/ready verificam respectivamente vitalidade e prontidão (incluindo PostgreSQL), sem expor detalhes sensíveis. Monitoramento HTTP externo simples e acompanhamento de recursos da VPS; fornecedor, limites e retenção a definir na implantação. Monitorar falhas de integrações e backups.

Auditoria de negócio persistida em PostgreSQL, distinta dos logs técnicos: alterações de preço, estoque e privilégios, cancelamentos, autorização de estornos, confirmações de pagamento e contratação de frete. Registrar ator (usuário ou sistema), operação, recurso e data/hora, com acesso restrito e política de retenção a definir. Prometheus, Grafana, Loki, Jaeger, Elasticsearch e OpenTelemetry Collector ficam fora do MVP.

## Estratégia de testes (ADR-018)

Pirâmide de testes: Cargo Test no backend; Vitest e Angular TestBed no frontend; Testcontainers com PostgreSQL real para integração; wiremock para simulação de APIs externas em Rust; Playwright para E2E; k6 para carga. Cobertura com cargo-llvm-cov e Vitest Coverage. Homologação de serviços externos separada dos testes simulados. Testar concorrência de estoque e kits, alterações de preço, cálculos monetários, idempotência de pagamentos e contratação de frete, autorização por recurso, expiração e revogação de sessões, CSRF, notificações e validação de uploads.

Quality gates no GitHub Actions: formatação/lint sem violações, compilação obrigatória, todos os testes unitários, de integração e E2E críticos aprovados, nenhuma vulnerabilidade crítica conhecida sem tratamento. Metas iniciais de cobertura: 80% geral e 90% ou superior nas regras críticas, sem substituir a análise de cenários. Exigir testes de regressão para defeitos corrigidos. Definir configuração de cobertura, critérios de carga e versões compatíveis durante implementação e homologação.

## Decisões complementares aprovadas

### Documentação REST (TEC-20)

OpenAPI 3.1 gerado do código Rust via utoipa, Swagger UI em desenvolvimento e restrito ou desabilitado em produção. Validar conformidade e compatibilidade da geração; não publicar segredos ou exemplos com dados reais.

### Baseline de versões (TEC-21/29)

Referências aprovadas, não matriz homologada: Angular 22.3.x, Angular Material/CDK 22.x, Node.js 24 LTS, Rust 1.100.x (Edition 2024), PostgreSQL 18.x, OpenAPI 3.1, Docker Compose V2, Ubuntu Server 26.04 LTS. Tailwind CSS 4.x é referência aprovada; validar integração com Angular Material/CDK. Confirmar disponibilidade, suporte de segurança e compatibilidade antes de fixar versões; registrar ajustes necessários. Versionar Cargo.lock, package-lock.json, rust-toolchain.toml e .nvmrc; fixar versões/digests das imagens Docker, sem latest em produção.

### Configuração e segredos (TEC-26)

Desenvolvimento: .env local não versionado; .env.example sem segredos. CI/CD: GitHub Secrets. Produção: Docker Compose Secrets (arquivos montados, protegidos no host) e variáveis de ambiente para configurações não sensíveis. Validar configuração obrigatória ao inicializar, falhar de forma segura e não registrar valores secretos. Não presumir criptografia automática de segredos pelo Compose.

### PWA, proxy reverso e proteção (TEC-16/17/18)

Sem PWA no MVP: aplicação web responsiva, sem instalação gerenciada, service worker para offline ou push. Caddy serve arquivos estáticos Angular, encaminha API e URLs públicas que precisam de Open Graph ao Rust e oferece HTTPS; fallback SPA não deve mascarar erros da API. Cloudflare inicialmente no plano gratuito, sujeito às condições vigentes: DNS, CDN, proteção DDoS e cache de recursos públicos. HTTPS entre cliente e Cloudflare e entre Cloudflare e origem com validação estrita de certificado (Full Strict). Restringir acesso direto à origem conforme viabilidade operacional, configurar proxies confiáveis e não cachear dados autenticados, pedidos, sessões, webhooks ou respostas privadas. Validar emissão/renovação TLS, encaminhamento de IP, políticas de cache e invalidação de conteúdo público na homologação.

### Backup e recuperação (TEC-22 / ADR-032)

Gerar dumps consistentes PostgreSQL com pg_dump e realizar backup incremental criptografado com Restic para destino fora da VPS; incluir fotografias, metadados e arquivos de configuração necessários, coordenando consistência entre banco e arquivos. Não copiar diretamente o diretório de dados do PostgreSQL ativo. Executar a cada 6 horas, retenção de 7 snapshots diários, 4 semanais e 12 mensais (política de retenção por períodos); RPO desejado de até 6 horas e RTO de até 2 horas, condicionados a backups bem-sucedidos e restauração medida. Testar restauração mensalmente em ambiente isolado, monitorar falhas e idade do último backup válido; preservar chave de recuperação separadamente da VPS e restringir acesso ao destino. Definir fornecedor de armazenamento externo, procedimento de recuperação, retenção compatível com LGPD e custos na implantação. Reconciliar pagamentos e expedições externas após recuperação, evitando duplicidades.

### Situação das decisões

As 29 decisões TEC-01 a TEC-29 estão aprovadas. Fornecedor, região, dimensionamento e contratação da VPS, domínio, destino externo dos backups e parâmetros operacionais ainda não definidos ficam para implantação. Implementação, compatibilidade, homologação de integrações e requisitos legais continuam pendentes; aprovação não equivale a homologação.

## Complementos aprovados — relatório v0.1 (19/12/2026)

### COM-02 a COM-10 — Arquitetura comercial
Cart persistido no PostgreSQL, inclusive anônimo, token aleatório opaco separado da sessão em cookie Secure/HttpOnly/Lax, hash no banco; autorização por token/cliente, não pelo CartId. Merge transacional e idempotente no login, expiração MERGED para origem, uma cart ACTIVE por cliente/visitante, versão monotônica, conflito 409, expiração 30 dias de inatividade significativa e limpeza após mais 30 dias quando sem referência/obrigação. Logout isola carrinho. Recuperação entre navegadores WebView e externo deve ser homologada, sem token em URL. Não usar localStorage como autoridade.

CheckoutQuote versionada/hash, validade inicial 10 min ou menor conforme provedor; revalidar oferta, preço, composição, estoque e frete no aceite. Transação de confirmação cria Order/StockReservation, converte Cart, registra movimentos e intenção de pagamento durável; rede após commit, uma reserva aberta por cliente e um pedido por carrinho. Recuperar resultado incerto sem retry cego. Order UUID e número público por sequência, snapshots imutáveis de itens, componentes, endereço, frete, preços e termos; revisões de endereço auditadas, sem sobrescrever original.

Agregados adicionais: Order em Orders, Payment e RefundRequest em Payments; Cart no Checkout já aprovado. Payment contém PaymentAttempt e referência externa; um pagamento aplicado por pedido; estorno independente e limite capturado serializado. OrderItem, KitSnapshot, AddressSnapshot, ShippingSnapshot e Money; status/histórico. PaymentAttempt, RefundRequest e Order FSM normativas em PRODUCT.md COM-04/05/07/09; não combinar estados logísticos/financeiros. Ocorrências bloqueantes independentes. Usar transações ACID locais coordenadas entre módulos conforme DOM-10; sem I/O remoto sob locks.

Checkout Pro hospedado: homologar Orders primeiro versus Preferences e escolher uma variante suportada, sem presumir equivalência; PIX/cartão até 3 parcelas condicionados às condições da conta. Uma sessão utilizável por pedido; múltiplas tentativas históricas, validar recebedor, referência, moeda, montante. Callback navegador não prova pagamento. Inbox de webhook assinada, limite de corpo, persistência antes de 2xx, consulta oficial fora da transação; efeitos idempotentes, sem regressão por ordem de evento. Worker 60 s, backoff inicial 1/2/5/10/30 min, jitter/Retry-After, alertar incerteza 15 min, destacar após 60 min; conciliação diária, reprocessamento auditado, sem abandono de reserva incerta. Pagamento tardio/duplicado e estorno COM-09; ADMIN autoriza, valor em curso/confirmado limitado ao capturado, consultar antes de reenviar. Não coletar dados de cartão.

### LOG-01 a LOG-10 — Logística e exceções
Raiz nua obrigatória; elegibilidade positiva por espécie/rota/modalidade/documentação homologada; bloquear demais. Um volume por pedido, regras conservadoras de empacotamento versionadas, caixa validada, dimensões externas/peso bruto, cotação 10 min ou menor conforme fornecedor. ShippingProvider e intenção durável/idempotência para etiqueta, reconciliação de resultado incerto; compra/reimpressão não é despacho. Shipment Aggregate Root com pacote, serviço, etiqueta, tracking e histórico; FSM conforme LOG-05, ocorrências independentes, consulta após despacho a cada 6 h, backoff e webhook se homologado. Uma expedição ativa, reemissão após resolução; saída física confirmada e baixa em transação idempotente. Documento fiscal/fitossanitário externo restrito, sem emissão automática. Confirmar aceitação por escrito antes do lançamento.

LOG-06 complementa Inventory: QUARANTINE_OUT/IN para unidades livres impróprias/recuperadas, perda definitiva separada. Comprometida perdida gera ocorrência bloqueante; físico apto e compromisso em déficit explícito (reservado/vendido fora dos saldos aptos), mesma transação, sem aumentar artificialmente disponível nem extinguir obrigação. STANDARD realocar equivalente após reposição; UNIQUE sem troca unilateral, resolução com cliente/estorno. Transferir SKUs livres por saída/entrada atômicas correlacionadas. Movimentações e auditoria preservadas; testes de déficit, recuperação, cancelamento e devolução.

Identity: CustomerProfile candidato a raiz, User/UserIdentity vinculados; Address interno ao perfil, padrão opcional, dados mínimos e CPF/telefone só se necessário. Primeiro ADMIN por comando de uso único com issuer/sub validado fora do fluxo público, remoção do segredo bootstrap, auditoria e revogação de sessão. Tickets de suporte com estado/motivo/ator/evidência mínima. Notificação seletiva por outbox com chave ocorrência/versão, 3 retentativas em 5 min/30 min/2 h, falha final visível e reenvio auditado; Gmail SMTP + Lettre, comunicações legais excepcionais, sem marketing/status rotineiro/rejeição. Financeiro por pedido/período, conciliação diária por extratos, distinguir recebíveis e valores confirmados; custos e relatórios financeiros ADMIN-only, CSV autorizado, carteira logística separada.

### UX-01 a UX-06 — Aplicação
Rotas públicas /, /stands/:slug, /produtos/:slug, /catalogo, área autenticada e /admin; slug produto exclusivo e imutável após ativação; lista de catálogo inicialmente 24 itens, filtros DOM-02 e disponibilidade. Angular Feature First, Signals/Services, Material/CDK/Tailwind; CSR e OG dinâmico conforme ADR-028. Interface pt-BR/BRL, métricas, horários America/Sao_Paulo; layout desde 360 px, WCAG 2.2 AA como meta, teclado/foco/labels/contraste e estados de erro/vazio/offline honestos. Mobile first na administração, validar fluxos reais; logo final a revisar. Não introduzir PWA/app nativo.

### DAT-01 — Modelo lógico aprovado (migrações pendentes)
UUID internos, timestamptz UTC, NUMERIC(14,2) final, unidades inteiras, ownership por contexto no PostgreSQL único. Tabelas conceituais:
| Contexto | Tabelas/cardinalidades |
|---|---|
| Identity | users, user_identities (N:1, issuer/sub único), customer_profiles (1:1), addresses (N:1), sessions, role enum fixo |
| Catalog | families → genera → species (1:N, chave normalizada no pai), products, product_images (N:1), kit_components e stand_items (N:N), stands; atributos botânicos no produto |
| Inventory | inventories (1:1 avulso), inventory_movements (N:1), stock_reservations (N:1 cliente, 1:1 pedido), reservation_items (N:1, produto único), stock_incidents (déficit/quarentena) |
| Checkout | carts (N históricos), cart_items (N:1), checkout_quotes, confirmation_keys |
| Orders | orders (1:1 cart convertido), order_items (N:1), order_kit_components (N:1 item), order_events, order_incidents, support_tickets; snapshots |
| Payments | payment_intents, payment_attempts, payment_effects, refund_requests, payment_inbox; IDs externos únicos por provedor/conta |
| Shipping | shipping_quotes, shipments, label_attempts, tracking_events, shipment_documents; um envio ativo por pedido |
| Transversal | business_audit, outbox quando necessário; sem event store |

### DAT-02 — Integridade e concorrência
SKU/slug únicos; UNIQUE saldo apto máximo 1, CHECK saldos não negativos e físico >= reservado+vendido (déficit separado), KIT sem inventory. UNIQUE compostos (kit_id,component_id), (stand_id,product_id), (cart_id,product_id), (reservation_id,product_id); índices parciais únicos cart ACTIVE por cliente/visitante, reserva ACTIVE/RECONCILING por cliente, envio ativo por pedido. Pedido único por cart_id, efeito de consumo único por pedido, IDs externos únicos, estornos serializados por pagamento. FK RESTRICT em histórico, exclusão conforme domínio. Invariantes intertabelas na transação. Índices catálogo/status/slug, pedidos cliente/data, tarefas estado/next_attempt_at e paginação estável. Versão/locks em ordem global documentada por SKU/ID, retry limitado deadlock/serialization, revalidar oferta/kit/estoque dentro da transação, sem rede sob lock. Migrações SQLx do zero e atualização testadas; backup antes de mudança irreversível.

### DAT-03 — REST
/api/v1, OpenAPI 3.1 via utoipa, DTOs leitura/escrita separados, validação backend. Decimal string, quantidade inteira, ISO 8601 UTC, UUID. Limite inicial de página 100, filtros permitidos; application/problem+json com code, detalhe seguro, request_id. 400/422 inválido, 401 sem sessão, 403 proibido, 404 ausente/não visível, 409 conflito, 429 limite, 503 indisponibilidade. Idempotency-Key para confirmação/financeiro/logística, escopo usuário/operação + hash payload; mesma chave/payload retorna resultado original, diferente 409. Guarda conforme vida do efeito, unicidade permanente do pedido não depende de TTL.
| Acesso | Rotas representativas (sob /api/v1 salvo health) |
|---|---|
| Público | GET /stands, /stands/{slug}, /products, /products/{slug}; GET/POST/PATCH/DELETE /cart/items conforme método/ID; POST /shipping/quotes |
| Sessão | POST /auth/google, /auth/logout; GET /me; CRUD /me/addresses; GET /me/orders e /me/orders/{id}; POST /checkout/quote, /checkout/confirm, /me/orders/{id}/support, /me/orders/{id}/retry-payment |
| Administração | /admin/products, /admin/stands, /admin/inventory/movements, /admin/orders, /admin/shipments, /admin/tickets, /admin/users; ações publish/suspend/close, approve-refund, prepare, buy-label, dispatch |
| Integração | POST /webhooks/mercado-pago; webhook logístico se homologado; /health/live e /health/ready minimalistas |

Contratos representativos, detalhar schemas e métodos finais no desenvolvimento; não confundir com endpoints de provedores.

### DAT-04 — FSM e coordenação
FSM independentes Product/Stand/Cart/Reservation/Order/PaymentAttempt/RefundRequest/Shipment, guardas e RBAC, versão/estado anterior no UPDATE. Eventos seletivos com IDs/correlação, timestamps e payload mínimo; workers recuperáveis por due date, leases curtos, revalidar efeito, sem broker. Consistência diária de saldos/movimentos/reservas/pedidos/efeitos, bloquear operações afetadas por divergência e revisar, sem correção silenciosa.

### DAT-05 — Segurança
ADR-006/007/023/025/026; cookie sessão separado do carrinho, CSRF, proteção fixation/XSS/IDOR/SQL injection/replay. CSP compatível GIS, HSTS após TLS validado, headers de segurança, mesma origem, sanitização URLs/OG. Limites iniciais a medir: 60 consultas/min/IP, 30 mutações/min/sessão, 5 confirmações/min/cliente, 10 login/min/IP; webhook limites próprios, sem CSRF navegador, assinatura obrigatória. Evitar bloquear NAT legítimo, Retry-After.

### DAT-06 — Privacidade e retenção
Mapa de dados/finalidades/bases legais e política/canal titular a validar; mínimo acesso, métricas pseudonimizadas, sem analytics terceiro por padrão. Logs técnicos 30 dias; inbox/outbox mínimo 90 dias pós-resolução; auditoria 12 meses como referência sujeita a obrigação legal; carrinhos COM-02; pedidos/documentos conforme prazo fiscal/legal validado, não prazo arbitrário. Expurgo após restore, backups ADR-032; não logar CPF/endereço/tokens/payload financeiro completo. Incidentes, acesso/correção/exclusão conforme LGPD e guarda obrigatória.

### DAT-07 — Metas iniciais de homologação
p95 leitura API interna catálogo <=500 ms, mutação carrinho <=800 ms, excluindo serviços externos; 50 usuários simultâneos em carga mista, pico 10 checkouts concorrentes. LCP p75 <=2,5 s em cenário móvel representativo. Disponibilidade mensal própria meta 99,5%, sem HA garantida; zero perda de integridade em concorrência. RPO <=6 h/RTO <=2 h e restore mensal já aprovados. Alertas health/disco/integrações/conciliação prolongada/backup >6 h; disco 80% alerta, 90% crítico. Medir e ajustar, não declarar SLA ou homologação. VPS, domínio, fornecedor backup, capacidade e custo na implantação; validar versões/licenças.

### DAT-08 — Qualidade e CI/CD
ADR-018 e ADR-016 mantidos; testes de invariantes/FSM/decimal/UNIQUE-kit concorrente/GIS-CSRF-RBAC/webhook/etiqueta duplicada ou incerta/perda comprometida/estorno-retorno/upload/OG/privacidade/backup-restore e conciliação; metas 80% geral e >=90% crítico. Format/lint/build/testes/vulnerabilidades sem crítico não tratado, PR, main, GHCR digest, deploy manual autorizado, migrações e rollback compatível. Release condicionado FIN-04 em BACKLOG.md.

## Qualidade e operação

CI Rust: cargo fmt --all -- --check, cargo clippy --all-targets -- -D warnings, cargo test --locked e auditoria de dependências. Validar consultas SQLx estáticas com metadados de esquema quando aplicável.

HTTPS, CSRF, autorização por recurso, limites de requisições, segredos externos, logs sanitizados, backups com restauração testada e monitoramento básico. Testes unitários de regras, integração PostgreSQL para concorrência, testes dos adaptadores em sandbox e testes ponta a ponta dos fluxos críticos. LGPD: minimizar dados e definir retenção, atendimento de direitos e política de privacidade. Não publicar credenciais ou dados reais no repositório.

Nenhuma API foi homologada até o momento. Custos e capacidades devem ser confirmados nas contas efetivamente utilizadas.
