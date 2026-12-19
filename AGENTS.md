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
