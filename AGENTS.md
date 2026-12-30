# Instruções para agentes — Ibaretama

Antes de alterar o projeto, leia README.md, docs/PRODUCT.md, docs/ARCHITECTURE.md e docs/BACKLOG.md.

## Regras

- Respeite decisões aceitas; não transforme propostas em requisitos aprovados sem confirmação.
- Priorize KISS, YAGNI, mobile first e segurança. Use monólito modular, não microsserviços.
- Não introduza multitenancy, marketplace ou abstrações sem necessidade demonstrada.
- Mantenha as regras de negócio independentes das APIs externas; use portas e adaptadores nos limites de integração.
- Faça alterações pequenas, testáveis e coerentes com o backlog. Atualize a documentação correspondente quando uma decisão mudar, evitando duplicação.
- Antes de integrar uma API, consulte a documentação oficial vigente e valide em homologação. Não invente endpoints, tarifas ou capacidades.
- Nunca versione segredos, tokens, dados pessoais ou credenciais. Use configuração externa e exemplos sem valores reais.
- Valide autorização no servidor, integridade monetária, concorrência de estoque, idempotência e tratamento de falhas.
- Execute os testes disponíveis e informe resultados e limitações; não declare homologação sem evidência.
- Não inicie funcionalidades ainda indefinidas sem esclarecer os critérios de aceitação.
- Fases 1–7 aprovadas integralmente em 19/12/2026 (relatório v0.1). Seguir COM-01–10, LOG-01–10, UX-01–06, DAT-01–08 e FIN-01–05 nos documentos normativos. Parâmetros sujeitos à homologação não são garantias de provedores; não iniciar produção sem gates FIN-04. IA (DOM-11) fora do MVP. Expedição exclusivamente em raiz nua; território nacional liberado por padrão (decisão de 30/12/2026) com salvaguardas leves opcionais (`ShippingPolicy` / regras explícitas opcionais), mantendo bloqueio para envio internacional e documentação obrigatória na expedição.
- Use o JEV sempre que precisar fazer uma tomada de decisão.
- Use o Context7 como fonte preferencial para acesso à documentação atualizada alinhada às versões utilizadas na stack.
- Use as skills `graphify` e `using-agent-skills` em toda análise para planejar uma implementação.
- Após cada commit, execute `graphify . --update` na raiz do projeto para atualizar o grafo.

## Diretrizes arquiteturais e de qualidade

### Backend — Arquitetura Hexagonal + DDD

- Combinar Arquitetura Hexagonal (Ports and Adapters) com Domain-Driven Design (DDD), preservando o monólito modular.
- Organizar módulos por domínio de negócio, com linguagem ubíqua, regras e invariantes explícitas.
- Manter domínio e casos de uso independentes de Axum, SQLx, banco de dados e serviços externos; dependências apontam para o núcleo. Adaptadores implementam as portas necessárias.
- Aplicar DDD de forma pragmática: não criar camadas, traits ou abstrações sem necessidade concreta.
- Respeitar DOM-10 em ARCHITECTURE.md: sete contextos, agregados Product, Stand, Inventory e StockReservation, Value Objects/Newtypes e repositórios específicos. Sem GenericRepository, CQRS completo, Event Bus genérico ou Event Sourcing. Usar consultas otimizadas por portas e outbox somente quando necessário.
- Casos de uso coordenam transações ACID locais envolvendo múltiplos agregados quando exigido pelas invariantes; não realizar chamadas externas com transações/bloqueios de banco abertos. Preservar propriedade dos dados por contexto, atomicidade de saldos/histórico e idempotência. Não implementar regras ou agregados ainda pendentes. Seguir invariantes DOM-01.7 a DOM-01.10 em PRODUCT.md.

### Frontend — Feature First

- Organizar o frontend por funcionalidades de negócio (Feature First), agrupando componentes, rotas, serviços, modelos, estado e testes relacionados à mesma feature, conforme necessário.
- Manter funcionalidades coesas, com fronteiras claras. Compartilhar somente elementos efetivamente reutilizáveis; evitar organização global exclusivamente por tipo técnico.

### Regra geral — Clean Code e SOLID

- Adotar Clean Code e SOLID como premissas obrigatórias de desenvolvimento no backend e frontend.
- Priorizar nomes expressivos, responsabilidades bem definidas, baixo acoplamento, alta coesão, funções legíveis e código testável.
- Aplicar os princípios SOLID de forma idiomática à linguagem, respeitando KISS e YAGNI; não introduzir abstrações ou complexidade apenas para reproduzir padrões.
- Considerar essas diretrizes na implementação, refatoração e revisão de código.

## Fluxo de entrega

- Executar por ondas FIN-01 em BACKLOG.md, começando pelas POCs de risco; entregar verticalmente, com cenários FIN-02 e Definition of Done por história. Registrar evidências e falhas sem segredos. Não marcar item de execução como concluído apenas por aprovação conceitual.
- Respeitar COM-02/03/08/09, LOG-06 e DAT-02/03: merge e confirmação idempotentes, snapshots, inbox/outbox duráveis quando necessárias, conciliação antes de liberar reserva ou repetir cobrança/etiqueta, déficit explícito de estoque comprometido e estornos autorizados. Não tratar retorno de navegador como prova de pagamento. Usar contratos representativos DAT-03 e detalhar schemas antes da implementação.

- Alterações de código via pull request em branches feature/*, fix/* ou hotfix/*, com main estável e quality gates conforme ADR-016. Não criar branch develop permanente.
- Não implantar em produção sem aprovação manual explícita. Utilizar imagens versionadas do GHCR, Docker Compose e segredos externos; respeitar compatibilidade das migrações e validar health checks. Não declarar deploy ou rollback bem-sucedido sem evidência.

## Estratégia de testes

- Implementar testes junto às funcionalidades, cobrindo cenários positivos, negativos, limites e regras críticas. Criar testes de regressão para defeitos corrigidos.
- Seguir ADR-018: testes unitários Cargo Test/Vitest/Angular TestBed, integração PostgreSQL real com Testcontainers, APIs externas simuladas com wiremock e E2E críticos com Playwright; homologar integrações reais separadamente. Testes de carga com k6.
- Respeitar quality gates e metas de cobertura do ADR-018. Não desabilitar, enfraquecer ou contornar testes para satisfazer o pipeline. Executar verificações relevantes e informar resultados e limitações; não declarar validação sem evidência.

## Stack complementar

- Seguir ADR-019 a ADR-026 e ADR-008; consultar a arquitetura antes de adicionar dependências, definir versões ou implementar autenticação, pagamentos, imagens e sessões. Adicionar bibliotecas aprovadas somente conforme necessidade; validar compatibilidade e licenças. Versionar lockfiles e configurações de toolchain; não usar latest em imagens de produção.
- Manter cálculos monetários de negócio em decimal de precisão fixa, sem ponto flutuante; backend é fonte de verdade. Representar valores monetários REST como strings decimais.
- Validar configuração obrigatória no startup; usar .env.example sem segredos, GitHub Secrets e Compose Secrets conforme ambiente. Não registrar segredos.
- Utilizar Angular Material com Tailwind CSS e Angular CDK conforme ADR-027; preservar APIs públicas de temas, acessibilidade e separação de responsabilidades. Adotar CSR e Open Graph dinâmico via Rust conforme ADR-028, sem runtime Node.js em produção e sem dados privados nos metadados.
- Seguir ADR-029 a ADR-032: sem PWA no MVP; Caddy como proxy/servidor estático; Cloudflare com TLS estrito até a origem e cache exclusivamente público; backups externos criptografados com Restic e pg_dump, conforme frequência, retenção e metas de recuperação da arquitetura. Não declarar recuperação validada sem teste de restauração. Fornecedores de VPS e destino de backup ficam para implantação.
