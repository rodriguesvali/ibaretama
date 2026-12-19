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

- [ ] Implementar estratégia de testes ADR-018 (Cargo Test, Vitest, Angular TestBed, Testcontainers/PostgreSQL, wiremock, Playwright, k6, cargo-llvm-cov e Vitest Coverage), quality gates e metas de cobertura; definir critérios de carga e validar compatibilidade das ferramentas. Homologar integrações reais separadamente.

- [ ] Implementar observabilidade ADR-017: logs estruturados e correlação, rotação Docker, health checks, monitoramento HTTP externo e recursos da VPS, auditoria de negócio e testes de proteção de dados; definir retenção e limites operacionais.

- [ ] Confirmar SuperFrete e transportadoras autorizadas para suculentas, inclusive raiz nua, documentação, origem/destino e responsabilidade por avarias; bloquear modalidades não elegíveis.
- [ ] Homologar Gmail SMTP com Lettre, conta exclusiva, senha de aplicativo e STARTTLS; verificar acesso SMTP na VPS, cotas, termos e entregabilidade. Definir regras de reenvio e comunicações obrigatórias ao consumidor. Canal e gatilhos de negócio aprovados em PRODUCT.md; sem e-mail por rejeição de pagamento ou mudanças rotineiras de status.
- [ ] Validar obrigações fiscais e fitossanitárias (IMA/RENASEM e trânsito vegetal conforme atividade e destino).
- [ ] Homologar cotação, contratação, etiqueta e rastreamento SuperFrete; confirmar saldo e custos.
- [ ] Homologar Mercado Pago: checkout, taxas efetivas, PIX, cartão, parcelamento, expiração, webhook, estorno e conciliação.
- [ ] Validar stack Rust: compilação e execução Docker, transações concorrentes SQLx, sessão PostgreSQL e bibliotecas de segurança.
- [ ] Homologar GIS: origens, login móvel, proteção CSRF e recuperação de sessão.
- [ ] Detalhar política de cadastro e alternativa para usuários sem Google.
- [ ] Implementar e testar RBAC aprovado (ADR-006), propriedade de recursos, negação por padrão, atribuição explícita de privilégios, invalidação de sessões e criação segura do primeiro ADMIN.
- [ ] Homologar tower-sessions com PostgreSQL: compatibilidade, expiração, rotação, logout, revogação, limpeza e proteção CSRF; definir tempos de sessão e política de sessões simultâneas.
- [ ] Detalhar estoque, kits, stands, embalagem, cancelamentos e devoluções com a gestora.
- [ ] Definir hospedagem, domínio, versões de tecnologias, armazenamento, identidade visual e custos operacionais.
- [ ] Confirmar visibilidade do repositório; não armazenar dados pessoais ou segredos.
- [ ] Implementar CI/CD aprovado (ADR-016): proteção de main, PRs e quality gates, GitHub Actions, publicação GHCR por digest, release com aprovação manual, deploy Compose, migrações, health checks e rollback compatível. Validar permissões, segredos e mecanismo de aprovação.

## Governança

Atualizar PRODUCT.md quando requisitos forem aprovados; ARCHITECTURE.md quando decisões técnicas mudarem; este arquivo quando uma pendência for resolvida. Registrar evidências de homologação sem dados sensíveis. Não duplicar especificações em issues; referenciar IDs dos requisitos quando necessário.
