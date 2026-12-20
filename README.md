# Ibaretama

E-commerce de loja única especializado na comercialização de suculentas avulsas e kits. O canal Jardim das Suculentas da Cida do Vale é o principal meio de divulgação.

## Documentação

- [Produto e regras de negócio](docs/PRODUCT.md): visão, requisitos e critérios de aceitação.
- [Arquitetura e integrações](docs/ARCHITECTURE.md): decisões técnicas, segurança e contratos de integração.
- [Backlog e pendências](docs/BACKLOG.md): sequência de entregas e validações.
- [AGENTS.md](AGENTS.md): instruções para agentes de desenvolvimento.

## Estado

Planejamento conceitual das fases 1–7 aprovado integralmente em 19/12/2026 após revisão do relatório v0.1. Não há implementação, integração homologada ou produção autorizada. As especificações distinguem decisões aprovadas, parâmetros condicionais e pendências de execução. A documentação é a fonte de verdade compartilhada entre ChatGPT e Codex. A próxima etapa é a onda 0 (POCs de risco), seguida pelas ondas FIN-01 de BACKLOG.md. Envio de suculentas exclusivamente em raiz nua, condicionado à elegibilidade e documentação aplicáveis; DOM-11 (IA) permanece pós-MVP.

## Escopo negativo

Não é marketplace nem SaaS multitenant. Não haverá gestão de múltiplos lojistas, comissões de marketplace ou infraestrutura de isolamento entre lojas.

## Ambiente de desenvolvimento (Dev Container)

O ambiente reproduzível de desenvolvimento está configurado em [`.devcontainer/devcontainer.json`](.devcontainer/devcontainer.json) com Rust (`rust-toolchain.toml`), Node.js (`.nvmrc`), Python (`.python-version`, para ferramentas de apoio), ferramentas de CI/migração (`sqlx-cli`, `cargo-llvm-cov`, `cargo-audit`, Angular CLI), Docker-outside-of-Docker (para Testcontainers) e PostgreSQL 18.7 via [`.devcontainer/docker-compose.yml`](.devcontainer/docker-compose.yml).

Para usar, abra o repositório em uma IDE compatível com Dev Containers (opção *Reopen in Container*) e copie [`.env.example`](.env.example) para `.env` quando iniciar o desenvolvimento local.

