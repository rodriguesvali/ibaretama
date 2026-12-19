# Arquitetura — SAD e registro de decisões

Status: concepção inicial. Este documento reúne decisões e evita ADRs separados enquanto o projeto for pequeno.

## Decisões

| ADR | Decisão | Estado |
|---|---|---|
| 001 | Monólito modular Java/Spring Boot, Angular e PostgreSQL | Base de trabalho discutida |
| 002 | SuperFrete para logística | Aceito, sujeito à homologação comercial e técnica |
| 003 | Mercado Pago para pagamentos | Aceito |
| 004 | Google Identity Services para autenticação | Aceito |
| 005 | Loja única, sem multitenancy ou marketplace | Aceito |
| 006 | RBAC simples ADMIN, MANAGER, CUSTOMER | Proposto |
| 007 | Spring Security e Spring Session JDBC com cookie | Proposto |
| 008 | Checkout Pro hospedado | Proposto |
| 009 | GitHub como fonte de verdade da documentação | Aceito |

## Estrutura

Angular (loja e área administrativa responsiva) → Spring Boot → PostgreSQL. Adaptadores externos: GIS, Mercado Pago, SuperFrete. Armazenamento de fotografias S3 ou compatível é proposta. Docker, CI GitHub Actions e PWA são candidatos; provedor de hospedagem e versões ainda não escolhidos.

Módulos: identidade e acesso, catálogo/stands, estoque/kits, carrinho/checkout, pedidos, pagamentos, expedição. Limites claros, transações locais e interfaces apenas quando necessárias. Sem Redis, mensageria ou microsserviços por padrão. Eventos persistentes/outbox podem ser usados quando necessários para confiabilidade.

## Identidade e segurança

GIS estabelece identidade; o backend controla autorização. Proposta: Angular recebe ID token, backend verifica assinatura, emissor, audiência, expiração e nonce vinculado ao login quando aplicável, protege contra CSRF e cria sessão própria. Identidade externa identificada por (issuer, subject), não por e-mail. Não vincular contas automaticamente por coincidência de e-mail. Escopos mínimos; não pedir acesso a Gmail, Drive ou YouTube.

Cadastro automático de clientes é proposta; privilégios administrativos concedidos explicitamente. RBAC no servidor e verificação de propriedade dos pedidos. Sessão server-side com cookie HttpOnly, Secure e SameSite=Lax; rotação após login, expiração e revogação. Não armazenar credenciais de sessão em localStorage. MFA nas contas administrativas é recomendação, não garantia de MFA verificável pelo GIS.

## Domínio e persistência

Entidades candidatas: User, UserIdentity, CustomerProfile, Address, Product, KitComponent, Stand, StandItem, Inventory, StockReservation, Cart, Order, OrderItem, Payment, Refund, Shipment. Sem StoreMembership ou tenant_id. Configuração comercial global. Modelo final depende das regras de kits e estoque.

PostgreSQL: integridade referencial, restrições de unicidade, transações para reservas e operações financeiras. BigDecimal/NUMERIC ou valores inteiros em centavos com arredondamento explícito. Estados de pagamento, pedido e envio separados. Auditoria sem registrar segredos ou dados pessoais desnecessários.

## Integrações

| Provedor | Documentação oficial |
|---|---|
| GIS | https://developers.google.com/identity/gsi/web/guides/overview |
| Mercado Pago | https://www.mercadopago.com.br/developers/pt |
| SuperFrete | https://developers.superfrete.com/ |

Mercado Pago: porta PaymentProvider para iniciar checkout, consultar, cancelar quando suportado, estornar e validar notificações. Verificar assinatura, consultar estado oficial e conferir pedido, valor e moeda; usar idempotência e conciliação. Não armazenar PAN/CVV. Redirecionamento do navegador não prova pagamento. Validar tarifas, expiração e modalidades em POC.

SuperFrete: porta ShippingProvider para cotar, contratar, obter etiqueta, rastrear e cancelar quando suportado. Persistir identificação do serviço e cotação escolhida. Validar dimensões, peso, saldo, vigência da cotação e elegibilidade de plantas. Evitar duplicidade na compra de etiquetas; reconciliar chamadas de resultado incerto. Não presumir autorização para transporte de plantas vivas.

GIS: configurar client ID, origens e domínios autorizados; validar login em navegadores móveis, inclusive acesso originado do YouTube. Documentação complementar: https://developers.google.com/identity/gsi/web/guides/verify-google-id-token

## Qualidade e operação

HTTPS, CSRF, autorização por recurso, limites de requisições, segredos externos, logs sanitizados, backups com restauração testada e monitoramento básico. Testes unitários de regras, integração PostgreSQL para concorrência, testes dos adaptadores em sandbox e testes ponta a ponta dos fluxos críticos. LGPD: minimizar dados e definir retenção, atendimento de direitos e política de privacidade. Não publicar credenciais ou dados reais no repositório.

Nenhuma API foi homologada até o momento. Custos e capacidades devem ser confirmados nas contas efetivamente utilizadas.
