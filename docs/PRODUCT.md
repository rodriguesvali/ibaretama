# Produto — visão e requisitos iniciais

Status: especificação inicial, 2026-12-19. Requisitos centrais abaixo derivam das decisões discutidas; regras marcadas como proposta precisam de aprovação.

## Visão (MRD)

Permitir que uma pequena loja de suculentas transforme a audiência do YouTube em vendas, com operação simples pelo celular. Público: colecionadores e iniciantes. A loja deve permitir comprar sem negociação manual de cada pedido, e à gestora administrar catálogo, estoque, pagamentos e expedição.

Escopo: loja única. Não há marketplace ou multitenancy. Métricas sugeridas: conversão, pedidos pagos, abandono do checkout, tempo até despacho e divergências de estoque. Metas quantitativas ainda não definidas.

## Requisitos (PRD)

| ID | Requisito | Estado |
|---|---|---|
| RF-01 | Criar e publicar stands com suculentas avulsas e kits; fornecer link compartilhável no YouTube. | Aceito |
| RF-02 | Navegar no catálogo e adicionar itens ao carrinho; concluir compra. | Aceito |
| RF-03 | Cotar frete, exibir modalidades elegíveis e permitir escolha do cliente. | Aceito |
| RF-04 | Receber pagamento via Mercado Pago Checkout Pro hospedado. | Aceito; sujeito à homologação |
| RF-05 | Contratar frete via SuperFrete e permitir impressão da etiqueta pela gestora. | Aceito, sujeito à homologação |
| RF-06 | Autenticar usuários exclusivamente via Google Identity Services (GIS), com cadastro automático no primeiro login válido. | Aceito |
| RF-07 | Controlar catálogo, estoque, pedidos e expedição em portal administrativo mobile first. | Proposto |
| RF-08 | Disponibilizar histórico, situação do pedido e rastreamento na área autenticada do cliente. | Aceito |
| RF-10 | Notificar o cliente seletivamente quando houver ação necessária de sua parte. | Aceito; e-mail por exceção |
| RF-09 | Confirmar pagamentos automaticamente, permitir estornos e conciliação. | Proposto |

## Decisões de domínio aprovadas

### DOM-01 — Dimensões de classificação do produto

Separar três dimensões independentes:

- Identidade botânica: família, gênero, espécie, eventual classificação infraespecífica, cultivar e híbrido, conforme identificação conhecida. Cultivares e híbridos não são obrigatoriamente subordinados a uma espécie; admitir identificação incompleta sem inventar taxonomia.
- Modalidade comercial: STANDARD (plantas comercialmente equivalentes), UNIQUE (exemplar individualizado) e KIT (composição de produtos).
- Características descritivas e comerciais: porte, hábito de crescimento, luminosidade, dificuldade de cultivo, raridade comercial, variegação, cristatação e outras pertinentes. Não confundir atributos com níveis taxonômicos.

Uma identidade botânica pode ser compartilhada por diversos produtos com preços, tamanhos, fotos e estoques distintos. Kits podem reunir identidades botânicas diferentes por meio dos componentes. A identificação botânica não substitui o SKU ou a identidade comercial do produto. Bases taxonômicas externas e catálogo botânico previamente alimentado ficam fora do MVP, conforme DOM-02.

Campos e obrigatoriedade definidos no DOM-02; ciclo de vida aprovado em DOM-01.4 a DOM-01.6 (abaixo); regras de kits/estoque em DOM-04/07/08. Invariantes complementares aprovadas em DOM-01.7 a DOM-01.10; estrutura física permanece pendente.

#### DOM-01.4 a DOM-01.6 — Ciclo de vida do produto

Estados administrativos: DRAFT (rascunho), ACTIVE (habilitado para comercialização), INACTIVE (temporariamente desabilitado) e ARCHIVED (retirado definitivamente). Transições permitidas: DRAFT → ACTIVE; ACTIVE → INACTIVE ou ARCHIVED; INACTIVE → ACTIVE ou ARCHIVED; ARCHIVED terminal. Ativação/reativação deve respeitar os requisitos de comercialização aprovados em DOM-02/03/04/09, sem exigir estoque positivo. Esgotamento e reposição não alteram automaticamente o estado administrativo. Arquivamento preserva identidade e histórico dos pedidos existentes; não reativar produto arquivado. Invariantes complementares e exclusão física seguem DOM-01.7 a DOM-01.10; limites conceituais dos agregados em DOM-10 (ARCHITECTURE.md).

#### DOM-01.7 a DOM-01.10 — Invariantes complementares

- SKU único em todo o catálogo e imutável após primeira ativação. Modalidade comercial também imutável após primeira ativação.
- Exclusão física restrita a rascunhos nunca ativados e sem referências. Preservar identidade e histórico do produto arquivado.
- Kit sem autorreferência, componente duplicado ou kit aninhado; quantidades conforme DOM-04. Fotografias de UNIQUE correspondem ao exemplar real (DOM-03). Identidade botânica pode ser compartilhada entre produtos.
- Alterações do catálogo não modificam pedidos anteriores. Alteração de modalidade após ativação exige novo produto e movimentações correspondentes, observando regras de transferência ainda pendentes.

### DOM-02 — Cadastro botânico manual no MVP

A gestora possui conhecimento suficiente para cadastrar corretamente as plantas. Não construir base de conhecimento botânico independente ou previamente alimentada, importador taxonômico, integração com APIs botânicas ou enciclopédia no MVP. Preservar as três dimensões aprovadas no DOM-01. Cadastro manual simples, com família, gênero e espécie cadastrados progressivamente e reutilizados por autocomplete, sem base externa. Não inventar identificação taxonômica. WCVP e demais fontes externas podem ser reavaliados pós-MVP, inclusive no contexto do DOM-11.

#### Campos aprovados (DOM-02)

| Grupo | Campo | Obrigatoriedade para comercialização |
|---|---|---|
| Botânico | Família e gênero | Obrigatórios para avulsas |
| Botânico | Espécie | Obrigatória para avulsas, exceto cultivares/híbridos sem espécie definida |
| Botânico | Cultivar | Texto opcional |
| Botânico | Híbrido | Identificação textual opcional |
| Descritivo | Variegação | Sim / Não / Não informado |
| Descritivo | Cristatação | Sim / Não / Não informado |
| Cultivo | Luminosidade e orientações de rega | Opcionais |
| Comercial | SKU, nome comercial, descrição, modalidade e preço | Obrigatórios |
| Comercial | Estoque | Conforme modalidade |
| Comercial | Fotografias | Obrigatórias para venda |
| Logístico | Peso e dimensões | Obrigatórios para venda |

Kits não possuem taxonomia própria; usam a dos componentes. Não exigir taxonomia completa durante rascunho. Não cadastrar coloração como atributo no MVP: a fotografia apresenta a aparência. Não duplicar nome científico em campo independente; compor a apresentação a partir da identificação conhecida, respeitando nomenclatura. Cultivar, híbrido, variegação e cristatação podem coexistir e devem permitir filtros de catálogo. A estrutura física, demais atributos ainda propostos e regras logísticas detalhadas serão especificados posteriormente.

### DOM-03 — Fotografias e apresentação comercial

Cada produto comercializável deve possuir de uma a seis fotografias, com uma imagem principal obrigatória e complementares opcionais. Permitir captura pelo celular, seleção da galeria, substituição e ordenação manual pela gestora; permitir ampliação pelo comprador. STANDARD utiliza imagens representativas de plantas comercialmente equivalentes; UNIQUE exige fotografias do exemplar exato; KIT utiliza imagens representativas ou reais do conjunto conforme a natureza dos componentes. Informar claramente ao comprador quando as imagens são representativas e quando correspondem ao exemplar ou conjunto real. Usar acervo próprio ou imagens com autorização de uso; não usar imagens geradas por IA para representar produtos comercializados nem filtros que alterem artificialmente a aparência. Processamento conforme TEC-23/ADR-022.

### DOM-04 — Composição e precificação de kits

Decisões aprovadas DOM-04.1 a DOM-04.7:

- Kits de composição fixa no MVP, definida pela gestora, com pelo menos duas unidades de plantas; quantidades inteiras positivas por componente. Sem personalização pelo comprador.
- Componentes podem ser produtos STANDARD ou UNIQUE; um exemplar UNIQUE não pode aparecer em quantidade superior a uma unidade. Não permitir kits dentro de kits.
- Kit tem identidade comercial própria: SKU, nome, descrição, fotografias e preço. Preço definido independentemente dos valores avulsos; alterações nos preços dos componentes não alteram automaticamente o preço do kit. A soma dos valores avulsos pode auxiliar a gestora na precificação.
- Kit não possui estoque independente. Disponibilidade calculada a partir do estoque disponível de cada componente, dividindo pela quantidade exigida e arredondando para baixo; o menor resultado limita a quantidade de kits. Componente inativo ou indisponível impede a venda do kit. Venda avulsa afeta todos os kits que usam o componente, sem duplicação de estoque.
- Reserva e baixa dos componentes devem ser atômicas, inclusive quando o carrinho reúne avulsas e kits ou múltiplos kits com componentes comuns. Não vender além da disponibilidade. Alterações de composição não modificam pedidos anteriores; preservar composição comercial no pedido.

Detalhes de concorrência, expiração e liberação de reservas, ciclo de vida e modelo físico serão consolidados nos tópicos posteriores; implementação pendente.

### DOM-05 — Conceito de stand virtual

Decisões aprovadas DOM-05.1 a DOM-05.9:

- Stand é uma vitrine comercial temática, contendo referências a plantas avulsas e kits cadastrados. Relacionamento N:N: um produto pode participar de vários stands simultaneamente, sem duplicação de cadastro, preço ou estoque. Preços e disponibilidade são provenientes do produto e das regras de estoque/kit; não há preços nem estoque próprios do stand.
- Cada stand possui URL exclusiva com slug amigável e metadados Open Graph próprios, conforme TEC-15/ADR-028. Link de vídeo do YouTube opcional; integração com API do YouTube desnecessária no MVP.
- Gestora define a ordem dos produtos manualmente. Produtos esgotados permanecem visíveis, identificados como esgotados e sem possibilidade de compra enquanto indisponíveis. Carrinho único compartilhado entre stands; não separar pedidos por stand.
- Atributos: identificador, título, descrição, slug e status obrigatórios; fotografia de capa e pelo menos um produto associado obrigatórios para publicação; ordem dos produtos configurável; link de vídeo opcional; datas de criação, publicação e atualização preenchidas automaticamente quando aplicáveis.

Ciclo de vida, transições e tratamento das URLs seguem DOM-06; agregado Stand aprovado no DOM-10. Modelo físico permanece pendente.

### DOM-06 — Ciclo de vida dos stands

Decisões aprovadas DOM-06.1 a DOM-06.10. Estados: DRAFT (rascunho privado), PUBLISHED (vitrine pública habilitada para vendas), SUSPENDED (vendas temporariamente interrompidas) e CLOSED (encerrado definitivamente, estado terminal).

| Estado atual | Operação | Próximo estado |
|---|---|---|
| DRAFT | Publicar | PUBLISHED |
| PUBLISHED | Suspender | SUSPENDED |
| PUBLISHED | Encerrar | CLOSED |
| SUSPENDED | Reativar | PUBLISHED |
| SUSPENDED | Encerrar | CLOSED |
| CLOSED | Nenhuma | — |

Somente ADMIN e MANAGER podem executar as operações. Publicação e reativação exigem título, descrição, slug exclusivo, capa, pelo menos um produto associado e pelo menos um produto ativo e disponível para venda. Esgotamento posterior, mesmo de todos os produtos, não altera automaticamente o estado do stand; reposição pode restaurar a disponibilidade comercial.

- Após a primeira publicação, o slug permanece imutável e a URL é preservada. Permitir edição de título, descrição, capa, produtos e ordenação após publicação, sem mudar o slug. CLOSED não pode ser reativado.
- PUBLISHED: página pública com compras conforme disponibilidade dos produtos. SUSPENDED e CLOSED: preservar acesso pela URL, apresentar mensagem adequada ao estado, desabilitar compra pelo stand e oferecer navegação para outros stands disponíveis. Não listar stands suspensos ou encerrados na página inicial. DRAFT não é acessível ao público.
- Exclusão definitiva somente de rascunhos nunca publicados. Permitir duplicação de stand como novo DRAFT, com identidade e slug próprios, sem duplicar produtos, estoque ou preços.
- Publicação programada fora do MVP.
- Suspensão e encerramento não desativam produtos nem cancelam automaticamente pedidos ou reservas existentes. Produtos podem continuar à venda em outros stands ou no catálogo geral, conforme suas próprias condições comerciais.

O comportamento do carrinho diante de mudanças de estado segue COM-01; implementação e modelo físico permanecem pendentes.

### DOM-07 — Controle de estoque

Decisões aprovadas DOM-07.1 a DOM-07.10:

- Estoque centralizado por produto avulso, compartilhado entre catálogo, stands e kits. Controlar somente plantas destinadas à comercialização, sem sistema completo de gestão de cultivo no MVP.
- Distinguir estoque físico comercial, reservado (comprometido com pedidos aguardando pagamento), vendido (pago, ainda não expedido) e disponível. Disponível = físico - reservado - vendido, no fluxo normal. Saldos inteiros não negativos; não admitir compromissos superiores ao estoque comercial disponível. Plantas em cultivo ou temporariamente impróprias para venda não integram o estoque físico comercial apto; tratamento de indisponibilidade temporária e de perdas de unidades já comprometidas será detalhado separadamente.
- Movimentações tipadas: INITIAL_ENTRY (entrada inicial), RESTOCK (reposição), RESERVE (reserva), RELEASE (liberação), SALE (confirmação de pagamento), SHIPMENT (saída física na expedição), LOSS (perda), RETURN (retorno em condições comercializáveis), ADJUSTMENT_IN e ADJUSTMENT_OUT (ajustes de inventário). Detalhes de devoluções, transferências entre SKUs, retirada temporária e ocorrências em pedidos comprometidos permanecem pendentes.
- Registrar cada movimentação com identificador, produto/SKU, tipo, quantidade, saldos anteriores e posteriores, data/hora, responsável (usuário ou sistema), motivo e referência a pedido/reserva quando aplicável. Histórico imutável, com correções por movimentações compensatórias; nenhuma alteração direta de saldo sem registro correspondente.
- STANDARD permite estoque quantitativo e reposição de exemplares comercialmente equivalentes. UNIQUE tem estoque máximo de uma unidade e não pode ser reabastecido com outro exemplar após venda; eventual retorno do mesmo exemplar depende das regras de devolução. KIT não tem estoque próprio; movimentações são aplicadas aos componentes conforme DOM-04.
- Reserva reduz disponibilidade sem reduzir físico; confirmação verificada do pagamento converte reservado em vendido uma única vez (baixa comercial definitiva, sem nova redução da disponibilidade); expedição reduz físico e vendido na mesma quantidade. Liberação segura de reserva reduz reservado e restaura disponibilidade. Entradas, perdas e ajustes de unidades livres alteram físico e disponível. Perdas de unidades comprometidas exigem tratamento explícito do pedido/reserva, sem ocultar divergências ou liberar estoque indevidamente.
- Saldos atuais materializados e histórico de movimentações, sem Event Sourcing. Atualizar saldos e histórico atomicamente, com validação de disponibilidade dentro da transação e controle de concorrência. Consolidar demandas por SKU em pedidos com avulsas e kits, impedindo venda duplicada ou saldo negativo.

Reserva, expiração, liberação e condições de conciliação seguem DOM-08. Regras de cancelamento, devolução, perdas comprometidas e transferências entre SKUs continuam pendentes; não presumir sua aprovação.

### DOM-08 — Reserva de estoque

Decisões aprovadas DOM-08.1 a DOM-08.11:

- Carrinho e seleção de frete não reservam estoque. Após autenticação e confirmação do checkout, validar preço, disponibilidade e frete no backend e criar pedido e reserva integralmente em transação local. Consolidar quantidades por SKU de avulsas e componentes de kits; rejeitar toda a operação se qualquer quantidade for insuficiente.
- Prazo inicial de 30 minutos, configurável pela administração, sujeito à homologação dos vencimentos de preferência e pagamentos do Checkout Pro. Sem prorrogação pelo cliente ou renovação automática. Prazo local não garante impossibilidade de aprovação externa.
- Uma única reserva não finalizada por cliente (ACTIVE ou RECONCILING), com idempotência de criação; nova tentativa após estado terminal exige nova reserva. Autenticação e rate limiting; limites de unidades por compra permanecem a avaliar.

| Estado atual | Condição | Próximo estado |
|---|---|---|
| ACTIVE | Prazo atingido ou resultado incerto | RECONCILING |
| ACTIVE | Pagamento verificado e confirmado | CONSUMED |
| ACTIVE | Cancelamento seguro confirmado | CANCELLED |
| RECONCILING | Pagamento verificado e confirmado | CONSUMED |
| RECONCILING | Vencimento e impossibilidade segura de pagamento | EXPIRED |
| RECONCILING | Cancelamento seguro confirmado | CANCELLED |

ACTIVE e RECONCILING mantêm estoque reservado. CONSUMED, EXPIRED e CANCELLED são terminais. Consumir uma única vez, transferindo reservado para vendido conforme DOM-07; liberar somente quando conciliação demonstrar que não existe pagamento aprovado, em processamento ou ainda passível de aprovação para a tentativa. Rejeição de uma tentativa isolada não basta se outras tentativas continuarem possíveis. Se provedor indisponível ou resultado incerto, manter reserva e repetir conciliação. Pagamento confirmado após liberação gera ocorrência financeira para tratamento de estorno; não reativar reserva terminal nem consumir estoque automaticamente. Webhooks duplicados não repetem movimentações.

Worker no backend Rust/Tokio verifica reservas a cada 60 segundos, persistidas em PostgreSQL, com recuperação após reinício, idempotência e controle de concorrência. Detalhar protocolo de integração, cancelamento/estorno, limites de requisições, política de tentativas e escalonamento de conciliações prolongadas na fase de pagamentos/homologação; não presumir capacidades do provedor.

### DOM-09 — Precificação e disponibilidade

Decisões aprovadas DOM-09.1 a DOM-09.10:

- Preço comercial único por produto em BRL, independente de stand e, para KIT, dos preços dos componentes. Preço regular obrigatório e positivo para comercialização. Preço promocional opcional, positivo e inferior ao regular; início e término opcionais, respeitados automaticamente quando definidos, com intervalo válido. Backend determina preço efetivo pela vigência. Custo de aquisição/produção opcional e privado, sem cálculo automático de preço a partir do custo. Cupons, fidelidade, descontos progressivos e motor de descontos fora do MVP.
- Histórico auditável de mudanças de preços regulares e promocionais, incluindo produto, valores anteriores/novos, tipo, vigência, responsável e data/hora; usar auditoria do ADR-017.
- Carrinho não garante preço. Revalidar preços no backend antes de confirmar checkout; se houver alteração, informar e exigir aceite explícito do cliente antes de criar pedido/reserva. Preços e valores confirmados ficam protegidos no pedido durante ACTIVE/RECONCILING da reserva e preservados no histórico após pagamento. Alterações posteriores no catálogo não alteram a obrigação financeira daquele pedido.
- Valores monetários comerciais finais em BRL com duas casas decimais, arredondamento half-up para valores não negativos, precisão decimal conforme TEC-25/ADR-024. Subtotal = preço unitário × quantidade; total = soma dos subtotais + frete + outros valores explicitamente autorizados. Manter precisão intermediária suficiente, sem arredondamentos sucessivos.
- Disponibilidade comercial derivada dinamicamente: produto ACTIVE, preço efetivo válido, requisitos comerciais atendidos e estoque suficiente; para KIT, componentes ativos/disponíveis conforme DOM-04. Em um stand, exigir também PUBLISHED; suspensão/encerramento do stand não desabilita venda do produto por outros canais válidos. Esgotamento não é estado administrativo do produto (DOM-01.5).
- Loja mostra disponibilidade simplificada: disponível, restam poucas unidades (de uma a três unidades, exceto indicação própria de exemplar UNIQUE), exemplar único quando disponível, esgotado quando saldo zero. Não divulgar indiscriminadamente saldos exatos; seletor de quantidade respeita disponibilidade efetiva; portal administrativo mostra quantidades reais. Não criar urgência artificial. Produtos esgotados ativos permanecem visíveis nos stands conforme DOM-05. Estados administrativos e visibilidade não devem ser confundidos com estoque.

Modelo físico e detalhes operacionais de cancelamento/devolução permanecem pendentes. Invariantes de produto e limites conceituais dos agregados seguem DOM-01 e DOM-10.

### DOM-10 — Invariantes e agregados

Decisões DOM-10.1 a DOM-10.10 aprovadas; arquitetura normativa em ARCHITECTURE.md. As regras comerciais aprovadas nesta fase devem ser preservadas pelas fronteiras de consistência e casos de uso. A fase de definição conceitual do domínio de catálogo, stands, estoque e reservas está concluída; implementação, dados, homologação e detalhamento de carrinho, pedidos, pagamentos, expedição e exceções operacionais continuam pendentes.

### DOM-11 — Identificação botânica assistida por IA (experimentação aprovada)

Avaliar Ollaya (https://ollaya.dev/) para sugerir identificação botânica a partir de fotografias durante o cadastro de produtos. Começar com modelos multimodais existentes sem treinamento adicional, estabelecer baseline e avaliar resultados antes de decidir sobre especialização/fine-tuning. O objetivo é auxiliar a gestora, não substituir sua validação; permitir identificação desconhecida ou parcial e manter cadastro manual independente da IA. A identificação assistida por IA fica explicitamente fora do MVP; POC independente e eventual inclusão pós-MVP dependem de avaliação e aprovação posterior. Não aprovar treinamento efetivo, contratação de infraestrutura ou funcionalidade pública nesta etapa.

## Fase 3 — Decisões comerciais aprovadas

### COM-01 — Conceito e ciclo de vida do carrinho

Decisões aprovadas COM-01.1 a COM-01.11:

- Carrinho representa intenção de compra, sem reserva ou garantia de preço/estoque. Navegação, inclusão de itens, revisão e cotação de frete públicas; autenticação Google obrigatória na confirmação do checkout. Um carrinho ativo por cliente autenticado, compartilhado entre catálogo e stands; identificação e unificação dos carrinhos anônimos a detalhar no COM-02.
- Cart é raiz de agregado com CartId, CustomerId quando autenticado, CartItem (ProductId e quantidade), CartStatus, CreatedAt, UpdatedAt e controle de versão. Avulsas e kits são referenciados por ProductId, sem duplicar a composição do kit como itens comerciais do carrinho.
- FSM: ACTIVE (permite edição, inclusive vazio) → CONVERTED (pedido e reserva criados atomicamente) ou EXPIRED (inatividade). CONVERTED e EXPIRED terminais; não criar estado EMPTY. Conversão não significa pagamento confirmado. Nova compra utiliza novo carrinho.
- Consolidar produtos repetidos em um único item, incrementando quantidade; UNIQUE máximo de uma unidade. Rejeitar inclusão de indisponíveis ou aumento acima da disponibilidade; validar demanda agregada por SKU de avulsas e componentes de kits. Remover item e esvaziar carrinho por ação explícita. Disponibilidade continua sujeita à revalidação transacional no checkout.
- Sinalizar alterações externas: preço ou promoção alterados, estoque insuficiente/esgotado, produto inativado/arquivado e composição de kit modificada. Não remover itens nem reduzir quantidades silenciosamente. Exigir aceite explícito dos preços e da composição modificados e resolução das divergências antes da confirmação. Se o stand for suspenso/encerrado, manter item quando comercializável por outro canal válido; suspensão do stand não cancela pedido/reserva existentes.
- Na confirmação autenticada, converter carrinho, criar pedido e reserva e registrar movimentações em uma transação local atômica; preservar snapshot comercial independente do carrinho. Confirmações repetidas não criam pedidos duplicados. Controlar alterações concorrentes por versão e garantir idempotência no backend.
- Permitir recuperar itens de compras não concluídas em novo carrinho, sujeitos a preços, composição e disponibilidade vigentes; não reabrir carrinho convertido nem reserva terminal, não contornar o limite de uma reserva não finalizada por cliente (DOM-08).

COM-02 detalhará persistência, identificação anônima, sincronização, unificação após login e prazos de inatividade/expiração. COM-03 e tópicos subsequentes detalharão checkout, pedidos, pagamentos e recuperação de compras. Modelo físico e implementação pendentes.

## Regras de negócio (propostas)

### Catálogo e stands

- Produto avulso pode representar estoque de exemplares semelhantes ou um exemplar único com fotografia real.
- Kits seguem as regras aprovadas em DOM-04; sem estoque duplicado.
- Stands seguem as regras aprovadas em DOM-05 e DOM-06.
- Kits personalizados e publicação programada de stands ficam fora do MVP conforme DOM-04 e DOM-06.

### Compra e estoque

- Navegação, carrinho e cotação públicos; autenticação obrigatória para finalizar compra ou acessar a área pessoal. Login exclusivamente Google no MVP; cadastro automático no primeiro login válido, sem senha própria, magic link ou outros provedores de identidade. Recuperação da conta Google pelo próprio Google.
- Carrinho não reserva estoque. Na confirmação do checkout autenticado, validar preço, disponibilidade e frete no servidor e reservar atomicamente os itens e componentes, conforme DOM-08.
- Prazo inicial de reserva de 30 minutos, sujeito à homologação do Checkout Pro; liberação somente após conciliação segura conforme DOM-08.
- Pedido mantém fotografia comercial imutável dos itens, quantidades, preços, endereço e modalidade de frete.
- Conforme DOM-07, pagamento confirmado converte reserva em quantidade vendida uma única vez (baixa comercial); baixa física somente na expedição. Expiração/cancelamento libera reserva quando seguro. Pagamento tardio ou duplicado segue DOM-08; fluxo financeiro de estorno a detalhar.
- Valores calculados no servidor; nunca confiar em totais enviados pelo navegador.

### Pagamentos e expedição

- Checkout Pro hospedado aprovado, com redirecionamento ao Mercado Pago; Ibaretama não coleta dados de cartão. PIX e cartão; parcelamento até três vezes é proposta sujeita às tarifas e políticas da conta.
- Somente confirmação verificada no gateway libera expedição.
- Gestora prepara embalagem, confirma peso/dimensões, contrata frete escolhido e imprime etiqueta. Divergência relevante de preço/modalidade exige tratamento explícito, não cobrança silenciosa.
- Somente serviços que aceitem efetivamente o tipo de planta, embalagem, origem e destino podem ser oferecidos.
- Carteira logística e conta de pagamentos são independentes; considerar saldo e capital de giro.

### Acompanhamento e comunicação

- O cliente acompanha seus próprios pedidos no sistema, incluindo pagamentos, preparação, despacho, rastreamento e eventuais ocorrências.
- Não enviar notificações rotineiras de mudança de status nem mensagens promocionais no MVP. Notificar seletivamente quando uma ação do cliente for necessária para resolver uma pendência do pedido. Enviar e-mail quando for necessário corrigir endereço, intervir em ocorrência de entrega, decidir sobre indisponibilidade de produto ou retirar encomenda em agência. Pagamento rejeitado é tratado no checkout e consultável na área autenticada, sem e-mail; resultados assíncronos também são refletidos no sistema. Prazos e política de reenvio ainda serão definidos.
- A pendência e a ação solicitada devem estar disponíveis na área autenticada. Validar obrigações legais de confirmação e comunicação antes da produção; comunicações obrigatórias são exceções à política de redução de notificações.

## Critérios mínimos de aceitação

- Um stand publicado possui URL acessível e permite comprar avulsas e kits.
- Duas compras concorrentes não vendem o mesmo exemplar único nem consomem estoque abaixo de zero.
- Checkout apresenta total dos produtos e frete escolhido e preserva seus valores no pedido.
- Evento duplicado de pagamento não gera baixa ou expedição duplicada; evento inválido não altera pedido.
- Pedido pago pode gerar etiqueta válida em ambiente homologado e ser acompanhado pela gestora.
- Cliente acompanha seus próprios pedidos sem depender de notificações externas; uma pendência acionável pode gerar aviso seletivo, sem alertas redundantes.
- Cliente não acessa pedidos de terceiros; cliente comum não acessa operações administrativas. Perfis fixos aprovados: ADMIN (administração integral, usuários, configurações e autorização de estornos), MANAGER (catálogo, stands, kits, estoque, pedidos e expedição) e CUSTOMER (compras e recursos próprios). Novos clientes recebem apenas CUSTOMER; elevação de privilégios explícita. A matriz normativa consta no ADR-006 em ARCHITECTURE.md.
- Fluxos principais funcionam em celular.

## Fora do MVP ou pendente

Multitenancy e marketplace excluídos definitivamente do escopo. Magic link e outros métodos de login além de Google ficam fora do MVP. IA em produção (POC DOM-11 aprovada), cupons, fidelidade, descontos progressivos e motor de descontos (DOM-09), notificações promocionais e funcionalidades fiscais automatizadas ficam fora do MVP. Obrigações fiscais e fitossanitárias reais precisam ser atendidas antes da produção, independentemente de automação.
