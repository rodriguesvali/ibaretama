# Produto — visão e requisitos iniciais

Status: planejamento conceitual aprovado integralmente pelo responsável em 19/12/2026, incluindo relatório v0.1 (COM-02–10, LOG-01–10, UX-01–06, DAT-01–08 e FIN-01–05). Parâmetros condicionais, homologação, implementação e lançamento permanecem pendentes.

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
| RF-05 | Contratar frete via Melhor Envio e permitir impressão da etiqueta pela gestora. | Aceito, sujeito à homologação |
| RF-06 | Autenticar usuários exclusivamente via Google Identity Services (GIS), com cadastro automático no primeiro login válido. | Aceito |
| RF-07 | Controlar catálogo, estoque, pedidos e expedição em portal administrativo mobile first. | Aceito |
| RF-08 | Disponibilizar histórico, situação do pedido e rastreamento na área autenticada do cliente. | Aceito |
| RF-10 | Notificar o cliente seletivamente quando houver ação necessária de sua parte. | Aceito; e-mail por exceção |
| RF-09 | Confirmar pagamentos automaticamente, permitir estornos e conciliação. | Aceito; sujeito à homologação |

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
- Alterações do catálogo não modificam pedidos anteriores. Alteração de modalidade após ativação exige novo produto e movimentações correspondentes, observando regras de transferência LOG-06.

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

Kits não possuem taxonomia própria; usam a dos componentes. Não exigir taxonomia completa durante rascunho. Não cadastrar coloração como atributo no MVP: a fotografia apresenta a aparência. Não duplicar nome científico em campo independente; compor a apresentação a partir da identificação conhecida, respeitando nomenclatura. Cultivar, híbrido, variegação e cristatação podem coexistir e devem permitir filtros de catálogo. A logística segue LOG-01 a LOG-04. Estrutura física e atributos adicionais continuam pendentes.

### DOM-03 — Fotografias e apresentação comercial

Cada produto comercializável deve possuir de uma a seis fotografias, com uma imagem principal obrigatória e complementares opcionais. Permitir captura pelo celular, seleção da galeria, substituição e ordenação manual pela gestora; permitir ampliação pelo comprador. STANDARD utiliza imagens representativas de plantas comercialmente equivalentes; UNIQUE exige fotografias do exemplar exato; KIT utiliza imagens representativas ou reais do conjunto conforme a natureza dos componentes. Informar claramente ao comprador quando as imagens são representativas e quando correspondem ao exemplar ou conjunto real. Usar acervo próprio ou imagens com autorização de uso; não usar imagens geradas por IA para representar produtos comercializados nem filtros que alterem artificialmente a aparência. Processamento conforme TEC-23/ADR-022.

### DOM-04 — Composição e precificação de kits

Decisões aprovadas DOM-04.1 a DOM-04.7:

- Kits de composição fixa no MVP, definida pela gestora, com pelo menos duas unidades de plantas; quantidades inteiras positivas por componente. Sem personalização pelo comprador.
- Componentes podem ser produtos STANDARD ou UNIQUE; um exemplar UNIQUE não pode aparecer em quantidade superior a uma unidade. Não permitir kits dentro de kits.
- Kit tem identidade comercial própria: SKU, nome, descrição, fotografias e preço. Preço definido independentemente dos valores avulsos; alterações nos preços dos componentes não alteram automaticamente o preço do kit. A soma dos valores avulsos pode auxiliar a gestora na precificação.
- Kit não possui estoque independente. Disponibilidade calculada a partir do estoque disponível de cada componente, dividindo pela quantidade exigida e arredondando para baixo; o menor resultado limita a quantidade de kits. Componente inativo ou indisponível impede a venda do kit. Venda avulsa afeta todos os kits que usam o componente, sem duplicação de estoque.
- Reserva e baixa dos componentes devem ser atômicas, inclusive quando o carrinho reúne avulsas e kits ou múltiplos kits com componentes comuns. Não vender além da disponibilidade. Alterações de composição não modificam pedidos anteriores; preservar composição comercial no pedido.

Concorrência e liberação seguem DOM-07/08 e DAT-02.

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
- Distinguir estoque físico comercial, reservado (comprometido com pedidos aguardando pagamento), vendido (pago, ainda não expedido) e disponível. Disponível = físico - reservado - vendido, no fluxo normal. Saldos inteiros não negativos; não admitir compromissos superiores ao estoque comercial disponível. Plantas em cultivo ou temporariamente impróprias para venda não integram o estoque físico comercial apto. Ver LOG-06 para quarentena, perdas e déficit.
- Movimentações tipadas: INITIAL_ENTRY (entrada inicial), RESTOCK (reposição), RESERVE (reserva), RELEASE (liberação), SALE (confirmação de pagamento), SHIPMENT (saída física na expedição), LOSS (perda), RETURN (retorno em condições comercializáveis), ADJUSTMENT_IN e ADJUSTMENT_OUT (ajustes de inventário). Movimentos complementares e ocorrências seguem LOG-06 e COM-09.
- Registrar cada movimentação com identificador, produto/SKU, tipo, quantidade, saldos anteriores e posteriores, data/hora, responsável (usuário ou sistema), motivo e referência a pedido/reserva quando aplicável. Histórico imutável, com correções por movimentações compensatórias; nenhuma alteração direta de saldo sem registro correspondente.
- STANDARD permite estoque quantitativo e reposição de exemplares comercialmente equivalentes. UNIQUE tem estoque máximo de uma unidade e não pode ser reabastecido com outro exemplar após venda; eventual retorno do mesmo exemplar depende das regras de devolução. KIT não tem estoque próprio; movimentações são aplicadas aos componentes conforme DOM-04.
- Reserva reduz disponibilidade sem reduzir físico; confirmação verificada do pagamento converte reservado em vendido uma única vez (baixa comercial definitiva, sem nova redução da disponibilidade); expedição reduz físico e vendido na mesma quantidade. Liberação segura de reserva reduz reservado e restaura disponibilidade. Entradas, perdas e ajustes de unidades livres alteram físico e disponível. Perdas de unidades comprometidas exigem tratamento explícito do pedido/reserva, sem ocultar divergências ou liberar estoque indevidamente.
- Saldos atuais materializados e histórico de movimentações, sem Event Sourcing. Atualizar saldos e histórico atomicamente, com validação de disponibilidade dentro da transação e controle de concorrência. Consolidar demandas por SKU em pedidos com avulsas e kits, impedindo venda duplicada ou saldo negativo.

Reserva, expiração, liberação e condições de conciliação seguem DOM-08. Cancelamento/devolução seguem COM-09 e perdas comprometidas/transferências LOG-06; implementação e homologação pendentes.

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

Worker Rust/Tokio verifica reservas persistidas no PostgreSQL a cada 60 segundos, com recuperação após reinício, idempotência e controle de concorrência. Aplicar COM-08/09 e DAT-05. Validar o protocolo do provedor na homologação.

### DOM-09 — Precificação e disponibilidade

Decisões aprovadas DOM-09.1 a DOM-09.10:

- Preço comercial único por produto em BRL, independente de stand e, para KIT, dos preços dos componentes. Preço regular obrigatório e positivo para comercialização. Preço promocional opcional, positivo e inferior ao regular; início e término opcionais, respeitados automaticamente quando definidos, com intervalo válido. Backend determina preço efetivo pela vigência. Custo de aquisição/produção opcional e privado, sem cálculo automático de preço a partir do custo. Cupons, fidelidade, descontos progressivos e motor de descontos fora do MVP.
- Histórico auditável de mudanças de preços regulares e promocionais, incluindo produto, valores anteriores/novos, tipo, vigência, responsável e data/hora; usar auditoria do ADR-017.
- Carrinho não garante preço. Revalidar preços no backend antes de confirmar checkout; se houver alteração, informar e exigir aceite explícito do cliente antes de criar pedido/reserva. Preços e valores confirmados ficam protegidos no pedido durante ACTIVE/RECONCILING da reserva e preservados no histórico após pagamento. Alterações posteriores no catálogo não alteram a obrigação financeira daquele pedido.
- Valores monetários comerciais finais em BRL com duas casas decimais, arredondamento half-up para valores não negativos, precisão decimal conforme TEC-25/ADR-024. Subtotal = preço unitário × quantidade; total = soma dos subtotais + frete + outros valores explicitamente autorizados. Manter precisão intermediária suficiente, sem arredondamentos sucessivos.
- Disponibilidade comercial derivada dinamicamente: produto ACTIVE, preço efetivo válido, requisitos comerciais atendidos e estoque suficiente; para KIT, componentes ativos/disponíveis conforme DOM-04. Em um stand, exigir também PUBLISHED; suspensão/encerramento do stand não desabilita venda do produto por outros canais válidos. Esgotamento não é estado administrativo do produto (DOM-01.5).
- Loja mostra disponibilidade simplificada: disponível, restam poucas unidades (de uma a três unidades, exceto indicação própria de exemplar UNIQUE), exemplar único quando disponível, esgotado quando saldo zero. Não divulgar indiscriminadamente saldos exatos; seletor de quantidade respeita disponibilidade efetiva; portal administrativo mostra quantidades reais. Não criar urgência artificial. Produtos esgotados ativos permanecem visíveis nos stands conforme DOM-05. Estados administrativos e visibilidade não devem ser confundidos com estoque.

Modelo lógico aprovado em DAT-01/02, migrações e implementação pendentes; cancelamento/devolução seguem COM-09. Invariantes de produto e limites conceituais dos agregados seguem DOM-01 e DOM-10.

### DOM-10 — Invariantes e agregados

Decisões DOM-10.1 a DOM-10.10 aprovadas; arquitetura normativa em ARCHITECTURE.md. As regras comerciais aprovadas nesta fase devem ser preservadas pelas fronteiras de consistência e casos de uso. A fase de definição conceitual do domínio de catálogo, stands, estoque e reservas está concluída; carrinho, pedidos, pagamentos e logística seguem COM e LOG. Implementação e homologação continuam pendentes.

### DOM-11 — Identificação botânica assistida por IA (experimentação aprovada)

Avaliar Ollaya (https://ollaya.dev/) para sugerir identificação botânica a partir de fotografias durante o cadastro de produtos. Começar com modelos multimodais existentes sem treinamento adicional, estabelecer baseline e avaliar resultados antes de decidir sobre especialização/fine-tuning. O objetivo é auxiliar a gestora, não substituir sua validação; permitir identificação desconhecida ou parcial e manter cadastro manual independente da IA. A identificação assistida por IA fica explicitamente fora do MVP; POC independente e eventual inclusão pós-MVP dependem de avaliação e aprovação posterior. Não aprovar treinamento efetivo, contratação de infraestrutura ou funcionalidade pública nesta etapa.

## Fase 3 — Decisões comerciais aprovadas

### COM-01 — Conceito e ciclo de vida do carrinho

Decisões aprovadas COM-01.1 a COM-01.11:

- Carrinho representa intenção de compra, sem reserva ou garantia de preço/estoque. Navegação, inclusão de itens, revisão e cotação de frete públicas; autenticação Google obrigatória na confirmação do checkout. Um carrinho ativo por cliente autenticado, compartilhado entre catálogo e stands; identificação e unificação conforme COM-02.
- Cart é raiz de agregado com CartId, CustomerId quando autenticado, CartItem (ProductId, quantidade e referência à oferta vista pelo cliente), CartStatus, CreatedAt, UpdatedAt e controle de versão. Avulsas e kits são referenciados por ProductId, sem duplicar a composição do kit como itens comerciais do carrinho.
- FSM: ACTIVE (permite edição, inclusive vazio) → CONVERTED (pedido e reserva criados atomicamente) ou EXPIRED (inatividade). CONVERTED e EXPIRED terminais; não criar estado EMPTY. Conversão não significa pagamento confirmado. Nova compra utiliza novo carrinho.
- Consolidar produtos repetidos em um único item, incrementando quantidade; UNIQUE máximo de uma unidade. Rejeitar inclusão de indisponíveis ou aumento acima da disponibilidade; validar demanda agregada por SKU de avulsas e componentes de kits. Remover item e esvaziar carrinho por ação explícita. Disponibilidade continua sujeita à revalidação transacional no checkout.
- Guardar por item o preço efetivo, a referência da promoção aplicável e, nos kits, a versão da composição apresentados na inclusão ou no último aceite. A consulta do carrinho não atualiza essa referência. Sinalizar alterações externas, incluindo preço ou promoção alterados, estoque insuficiente/esgotado, produto inativado/arquivado e composição de kit modificada. Não remover itens nem reduzir quantidades silenciosamente. Exigir aceite explícito dos preços e da composição modificados e resolução das divergências antes da confirmação. Se o stand for suspenso/encerrado, manter item quando comercializável por outro canal válido; suspensão do stand não cancela pedido/reserva existentes.
- Na confirmação autenticada, converter carrinho, criar pedido e reserva e registrar movimentações em uma transação local atômica; preservar snapshot comercial independente do carrinho. Confirmações repetidas não criam pedidos duplicados. Controlar alterações concorrentes por versão e garantir idempotência no backend.
- Permitir recuperar itens de compras não concluídas em novo carrinho, sujeitos a preços, composição e disponibilidade vigentes; não reabrir carrinho convertido nem reserva terminal, não contornar o limite de uma reserva não finalizada por cliente (DOM-08).

Persistência e fluxo seguem COM-02 a COM-10 aprovados; implementação e migrações pendentes.

### COM-02 — Persistência e recuperação
PostgreSQL é fonte de verdade também para o carrinho anônimo, criado sob demanda no primeiro item. Token opaco aleatório em cookie Secure, HttpOnly, SameSite=Lax, somente hash no banco. CartId isolado não autoriza acesso. Sem dados pessoais antes do login. Carrinho autenticado recuperável entre dispositivos, versão monotônica e conflito 409.

Se houver carrinho anônimo ativo no login, invalidar seu token e executar uma das operações abaixo na mesma transação.

- Sem carrinho ativo do cliente, vincular o anônimo ao cliente e manter o mesmo carrinho ACTIVE.
- Com carrinho ativo do cliente, somar STANDARD/KIT no carrinho do cliente, manter no máximo uma unidade por UNIQUE e preservar indisponíveis com aviso. Exigir revisão de quantidade e composição, inclusive quando as ofertas observadas divergirem. Somente a origem anônima passa a EXPIRED com motivo MERGED.

Login repetido não duplica itens. Logout não expõe carrinho autenticado. Expirar após 30 dias sem alteração significativa e limpar após outros 30 dias, salvo referências ou obrigação legal. Sem e-mail de abandono. Recuperar compra explicitamente em novo carrinho, revalidando, sem reabrir reserva terminal.

### COM-03 — Checkout
Carrinho público, CEP/cotação estimada, login Google, endereço completo e recotação real. Exibir itens, composição, preço, frete, prazo estimado, envio em raiz nua, identificação da loja, política de atendimento e total. Cliente confirma endereço, modalidade e valores. Oferta versionada/hash, validade inicial 10 min ou menor se fornecedor exigir; divergência de preço/composição/frete/quantidade exige novo aceite. Sem cotação elegível não confirmar. ConfirmCheckout com versão e chave idempotente verifica propriedade, oferta, estoque e limite de reserva; em transação cria pedido/reserva/movimentos, converte carrinho e registra intenção de pagamento; rede somente após commit. Reserva aberta anterior direciona ao pedido existente. Falha externa preserva pedido pendente e retomada segura, sem nova cobrança paralela incerta. Homologar WebView YouTube e abertura em navegador externo, sem login alternativo.

### COM-04 — Formação e identidade do pedido
Order com UUID interno e número público legível único por sequência (ex. IBA-00001234), não usado como segredo. Um pedido por conversão. Snapshot imutável de SKU, nome, modalidade, quantidade, preço unitário, subtotal, composição dos kits, referência da imagem principal, destinatário/endereço, modalidade e valor de frete, moeda, prazo estimado, total, versão dos termos e correlação. Custo não é público. Correção de endereço gera revisão auditada, nova elegibilidade/frete quando necessário e aceite de mudanças materiais, sem sobrescrever snapshot.

### COM-05 — FSM do pedido
| Estado | Transições e guardas |
|---|---|
| PENDING_PAYMENT | PAID após pagamento verificado; CANCELLED após liberação segura |
| PAID | PREPARING; CANCELLED após resolução financeira e destinação do estoque |
| PREPARING | SHIPPED somente após saída física confirmada; PAID por ajuste auditado; cancelamento pré-envio após resolução |
| SHIPPED | DELIVERED após evidência confiável |
| DELIVERED | Atendimento pós-venda possível |
| CANCELLED | Terminal para atendimento normal, não para conciliação tardia/estorno |

Estados de pagamento, reserva e logística independentes. Ocorrências OPEN/RESOLVED com motivo, responsável, evidência e bloqueio quando necessário. RECONCILING mantém PENDING_PAYMENT e mensagem adequada. Estorno não confirmado não é reembolso concluído. Devolução não regride expedição; chargeback não desfaz entrega. Cancelamento pago pré-envio bloqueia despacho antes da resolução. Não expedir pedido pendente/cancelado/bloqueado ou sem documentação. Histórico com ator, data, motivo e correlação.

### COM-06 — Mercado Pago
Checkout Pro hospedado conforme ADR-008. Avaliar Orders primeiro e comparar Preferences em POC, selecionar uma única variante suportada pela conta; não presumir equivalência de endpoints. PaymentProvider inicia, consulta, cancela quando suportado, estorna e verifica notificações. Não coletar PAN/CVV/token de cartão; segredos servidor, ambientes separados. Retorno do navegador informativo. Intenção persistida antes de chamada remota; timeout exige recuperação por referência, nunca retry cego sem idempotência comprovada. Validar conta recebedora, referência, moeda e montante bruto.

### COM-07 — Modalidades e tentativas
PIX/cartão, até três parcelas inicialmente, condicionadas a custos e condições homologados. Excluir modalidades de vencimento longo quando suportado; não prometer exclusividade se saldo em conta permanecer disponível. Prazo inicial da reserva 30 min (DOM-08), homologar vencimentos. Uma sessão de pagamento utilizável por pedido, múltiplas tentativas históricas. PaymentAttempt: CREATED, PENDING, APPROVED, REJECTED, CANCELLED, UNKNOWN; estorno/chargeback separados. Uma cobrança aprovada aplicada ao pedido; adicionais/tardias geram exceção financeira sem nova baixa.

### COM-08 — Webhooks e conciliação
Assinatura oficial, limite de corpo, inbox durável, chave externa/correlação; 2xx só após persistência. Consultar estado oficial fora da transação; efeitos idempotentes e transacionais em Payment/Order/StockReservation/Inventory/movimentos. Duplicatas e eventos fora de ordem não substituem verdade oficial. Worker a cada 60 s; backoff 1/2/5/10/30 min com jitter e Retry-After; alertar após 15 min de incerteza e destacar após 60 min. Não abandonar reserva por excesso de tentativas. Conciliação diária de cobranças/estornos, reprocessamento manual auditado, sem fila externa.

### COM-09 — Cancelamento, estorno e devolução
Solicitação pela área autenticada/canal eletrônico; MANAGER trata, ADMIN autoriza estorno, sem impedir exercício tempestivo de direitos. Antes do pagamento invalidar tentativa quando possível e conciliar todas antes de liberar. Pago antes do despacho: bloquear envio, abrir RefundRequest, retornar vendido ao disponível somente planta apta com destinação definida. Após despacho, ocorrência, logística reversa, inspeção e reentrada apenas após recebimento apto; UNIQUE somente o mesmo exemplar. Perda não retorna. Sem substituição unilateral, crédito obrigatório ou cobrança silenciosa. RefundRequest: REQUESTED → AUTHORIZED → PROCESSING → CONFIRMED ou FAILED/UNKNOWN; reconciliar antes de reenviar. Referência externa, autorização auditada, chave por solicitação; total confirmado/em curso limitado ao capturado. Estorno total/parcial quando cabível, cálculo explícito e aceite quando exigido. Revisar CDC, frete, arrependimento e devoluções com assessoria jurídica/contábil; não presumir exceção para planta viva. Disputa/chargeback: registrar evidências, bloquear despacho se possível, evitar reembolso duplicado.

### COM-10 — Agregados comerciais
Cart, Order (OrderItem, KitSnapshot, AddressSnapshot, ShippingSnapshot, Money, status/histórico), Payment (PaymentAttempt, referências, estado/valor, no máximo um pagamento aplicado), RefundRequest (autorização, valor, motivo, estado e referência). Preservar agregados Inventory/StockReservation e transações coordenadas conforme DOM-10. Ver ARCHITECTURE.md para limites técnicos.

## Fase 4 — Logística, clientes e financeiro (aprovada)

### LOG-01 — Envio em raiz nua
Todas as suculentas são expedidas sem terra ou substrato. Inspecionar sanidade, limpar raízes, acondicionar adequadamente à espécie, proteger individualmente folhas/raízes, identificar e fornecer instruções de replantio. Testar ventilação/resistência; não fixar secagem ou trânsito seguro universal sem validação da gestora. Fotos não devem induzir expectativa de receber vaso/substrato. **Decisão atualizada em 30/12/2026:** atendimento habilitado para todo o território nacional (sem envio internacional), utilizando por padrão as modalidades ativas na conta Melhor Envio da loja sem bloqueio obrigatório por UF. Salvaguardas leves opcionais permanecem disponíveis por configuração (`SHIPPING_MAX_TRANSIT_DAYS`, `SHIPPING_ALLOWED_SERVICES`, `SHIPPING_BLOCKED_SERVICES`) ou por regras explícitas opcionais em `shipping_eligibility_rules` caso a gestora deseje restringir serviços/rotas específicas. Validar RENASEM, origem, trânsito vegetal/PTV quando aplicável com IMA/MAPA. Declaração de conteúdo não substitui nota fiscal obrigatória.

### LOG-02 — Embalagem
Peso/dimensões da planta preparada sem solo; perfis de caixas (medidas internas/externas, tara, carga e proteção). Consolidar componentes sem dupla embalagem. Um volume por pedido no MVP; menor caixa homologada adequada por regras conservadoras testadas, não apenas soma de comprimentos/volume. Se não couber, impedir cotação e orientar dividir compra. Peso bruto inclui embalagem/proteção; medidas externas, arredondamentos, peso cubado e limites a homologar. Versionar regra; confirmar medidas antes de contratar, sem cobrança adicional automática.

### LOG-03 — Cotação
ShippingProvider recebe origem, destino/CEP, pacote, valor declarado e dados necessários (omitindo `services` quando não houver filtro explícito, para consultar todas as modalidades ativas da conta Melhor Envio). Aplicar salvaguardas leves configuradas (serviços permitidos/bloqueados e teto opcional de dias úteis de trânsito) e eventuais regras explícitas ativas em `shipping_eligibility_rules`; exibir modalidade, valor, prazo estimado, condições e data. Validade inicial 10 min ou menor conforme fornecedor. Sem serviço elegível, CEP válido ou cotação disponível não confirmar. Não prometer data fixa. Sem frete grátis, margem extra automática ou retirada local no MVP.

### LOG-04 — Contratação e despacho
Após pagamento, MANAGER/ADMIN separa snapshot, inspeciona, pesa, mede e verifica documentos/rota. Recotar se necessário, preservar modalidade/valor aceitos. Loja pode absorver pequena diferença autorizada; divergência material exige resolução registrada e aceite, sem cobrança silenciosa. Intenção durável de contratação, idempotência quando suportada, referência externa e conciliação de timeout, sem compra duplicada. Reimprimir PDF existente autenticado, nunca etiqueta cancelada. Compra de etiqueta não é despacho. Handoff confirmado por código/data/evidência gera baixa física e registro uma única vez.

### LOG-05 — Rastreamento
Shipment: PENDING (pago) → PREPARING → LABEL_PENDING (em curso/incerto) → LABEL_READY → SHIPPED (handoff físico) → DELIVERED (evidência); CANCELLED antes da saída após resolução segura da etiqueta. Ocorrências de atraso, agência, extravio, avaria e retorno independentes. Consultar a cada 6 h após despacho, backoff em falha, webhook se homologado. Exibir último evento/data; não inventar rastreio. Uma expedição/volume ativo por pedido; reemissão somente após resolução auditada da anterior. Cancelamento/reembolso de etiqueta independente do estorno comercial.

### LOG-06 — Estoque excepcional (complementa DOM-07)
Planta livre imprópria: QUARANTINE_OUT retira do saldo comercial, QUARANTINE_IN após inspeção; registrar perda definitiva quando aplicável. Controle simples de retiradas, não gestão de cultivo. Perda de comprometida: ocorrência bloqueante, retirar físico apto e reclassificar compromisso afetado como déficit explícito reservado/vendido fora dos saldos aptos na mesma transação, sem disponível fictício. Preservar obrigação de pedido/reserva e conciliar conforme DOM-08. Se o pagamento for confirmado durante o déficit, converter a parcela em falta de déficit reservado para déficit vendido, mantendo o bloqueio. Liberar ou cancelar a parcela em falta encerra o déficit correspondente sem aumentar o saldo disponível. STANDARD pode repor equivalente e realocar; UNIQUE requer decisão do cliente/estorno, sem trocar exemplar unilateralmente. Transferências entre SKUs livres/elegíveis: saída/entrada atômicas correlacionadas, motivo, quantidade, sem mudar histórico.

### LOG-07 — Cliente
Google exclusivo. CustomerProfile vinculado a User/UserIdentity/RBAC, agregado candidato. Nome, e-mail verificado quando disponível, destinatário, CEP, logradouro, número, complemento opcional, bairro, cidade, UF; telefone/CPF apenas se necessário para entrega/fiscal, a validar. Sem nascimento obrigatório. Múltiplos endereços e padrão opcional; edição não altera snapshot. Primeiro ADMIN via comando de uso único, issuer/sub verificado fora do fluxo público, remover segredo de bootstrap, auditar e revogar sessões na mudança de privilégio. MFA admin recomendado; não presumir verificação GIS.

### LOG-08 — Atendimento
Meus Pedidos é fonte principal; ticket vinculado ao pedido ou canal público para problemas de acesso. OPEN/IN_PROGRESS/RESOLVED, motivo, responsável, datas e evidência mínima. Confirmação da solicitação e resposta eletrônica nos prazos legais. Gmail SMTP/Lettre; só ação necessária ou obrigação legal (endereço, entrega, indisponibilidade, agência, confirmação obrigatória), sem rejeição de pagamento, marketing ou status rotineiro. Outbox por ocorrência/versão, 3 retentativas após 5 min, 30 min, 2 h; falha final visível e reenvio auditado. SMTP aceito não garante entrega.

### LOG-09 — Financeiro operacional
Por pedido/período: bruto produtos, frete cobrado, taxas, estornos, líquido, etiqueta e diferença de frete; estimativas e recebíveis separados dos confirmados. Aprovação não implica dinheiro disponível. Conciliação diária por IDs/extratos; carteira logística separada; CSV restrito. Margem = receita efetiva - estornos - taxas - frete pago - custo conhecido, sem dupla dedução ou custo ausente como zero. ADMIN acessa custos/relatórios/configuração financeira e autoriza estornos; MANAGER opera pedido/expedição. Sem contabilidade completa.

### LOG-10 — Fiscal e conformidade
Contador valida atividade/regime/inscrição/documentos/emissão/guarda; IMA/MAPA validam produção/comércio/trânsito. Referência ou documento externo com acesso restrito, sem emissão automática. Não expedir sem documento obrigatório. Política de devolução, privacidade, identificação do fornecedor, contato, prazos e atendimento; evidência escrita como gate de produção.

## Fase 5 — UX/UI (aprovada)

### UX-01 — Identidade e navegação
Visual natural, verde profundo, branco quente, neutros, tipografia legível e fotos protagonistas; marca/logo finais a revisar. Angular único, layouts loja/admin. Home de stands publicados, catálogo, pesquisa, carrinho e conta. pt-BR, BRL, métricas e datas locais America/Sao_Paulo.
### UX-02 — Catálogo
/, /stands/:slug, /produtos/:slug, /catalogo. Slug de produto único, imutável após ativação. Filtros botânicos, cultivar/híbrido/variegação/cristatação/modalidade/disponibilidade; pesquisa nome/SKU público conforme necessidade; paginação 24. Galeria 1–6, zoom, real/representativa, raiz nua, preço efetivo e disponibilidade. URLs de stands preservadas; sem rascunho/custo/saldo admin público. OG dinâmico.
### UX-03 — Compra e acompanhamento
Carrinho persistente, contador, quantidade/subtotal/frete, divergências explícitas. Checkout curto: identificação/endereço, entrega, revisão, pagamento hospedado. Prazo de reserva sem prometer liberação; resultado pendente consultável. Meus Pedidos com resumo, detalhes, timeline, rastreio, pendências, ajuda/cancelamento. Quando o link abrir em WebView sem suporte ao GIS, orientar a abertura do mesmo stand no navegador externo antes do primeiro item. Se já houver itens, validar a recuperação sem presumir cookies compartilhados e sem expor token na URL. Homologar os dois percursos.
### UX-04 — Administração
Mobile first: dashboard pedidos a preparar, etiquetas pendentes, ocorrências, conciliação, estoque baixo, falhas de notificação. Telas produtos/fotos/kits/stands/estoque/pedidos/expedição/atendimento/financeiro/usuários por RBAC. Captura móvel, reordenação, prévia; confirmar ações irreversíveis, validação cliente/servidor, preservar rascunhos.
### UX-05 e UX-06 — Acessibilidade e estados
Meta WCAG 2.2 AA, foco/teclado/contraste/labels/alt/erros associados/anúncios/alvos adequados; não depender só de cor. Desde 360 px, imagens responsivas/lazy, skeleton sem bloquear ações, vazio orientado, erro recuperável, offline sem simular sucesso. Validar mobile/desktop com gestora e comprador representativo. Sem PWA, app nativo ou design system próprio complexo.

## Regras de negócio consolidadas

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
- Conforme DOM-07, pagamento confirmado converte reserva em quantidade vendida uma única vez (baixa comercial); baixa física somente na expedição. Expiração/cancelamento libera reserva quando seguro. Pagamento tardio ou duplicado segue DOM-08; fluxo financeiro conforme COM-09.
- Valores calculados no servidor; nunca confiar em totais enviados pelo navegador.

### Pagamentos e expedição

- Checkout Pro hospedado aprovado, com redirecionamento ao Mercado Pago; Ibaretama não coleta dados de cartão. PIX e cartão; parcelamento inicial até três vezes aprovado, sujeito às tarifas e políticas da conta.
- Somente confirmação verificada no gateway libera expedição.
- Gestora prepara embalagem, confirma peso/dimensões, contrata frete escolhido e imprime etiqueta. Divergência relevante de preço/modalidade exige tratamento explícito, não cobrança silenciosa.
- Somente serviços que aceitem efetivamente o tipo de planta, embalagem, origem e destino podem ser oferecidos.
- Carteira logística e conta de pagamentos são independentes; considerar saldo e capital de giro.

### Acompanhamento e comunicação

- O cliente acompanha seus próprios pedidos no sistema, incluindo pagamentos, preparação, despacho, rastreamento e eventuais ocorrências.
- Não enviar notificações rotineiras de mudança de status nem mensagens promocionais no MVP. Notificar seletivamente quando uma ação do cliente for necessária para resolver uma pendência do pedido. Enviar e-mail quando for necessário corrigir endereço, intervir em ocorrência de entrega, decidir sobre indisponibilidade de produto ou retirar encomenda em agência. Pagamento rejeitado é tratado no checkout e consultável na área autenticada, sem e-mail; resultados assíncronos também são refletidos no sistema. Política de reenvio conforme LOG-08; prazos legais a validar.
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
