# Privacidade, Minimização e Retenção de Dados (LGPD — `DAT-06`)

Documento normativo operacional para a loja Ibaretama. **Atenção (`FIN-04`):** bases legais, prazos fiscais e texto final da política de privacidade devem ser validados com assessoria jurídica/contábil antes do início das vendas em produção.

---

## 1. Mapa de Dados Pessoais e Minimização

| Contexto | Dados coletados | Finalidade | Observação de minimização |
|---|---|---|---|
| **Identidade (`Identity`)** | `issuer`, `subject` (Google OIDC), `full_name`, `contact_email` | Autenticação exclusiva via Google (GIS) e contato operacional | Sem senha própria, sem nascimento obrigatório, sem escopos Gmail/Drive/YouTube (`ADR-026` / `LOG-07`) |
| **Endereços (`Identity`)** | Destinatário, CEP, logradouro, número, complemento, bairro, cidade, UF; `phone`/`tax_id` opcionais | Cotação de frete e entrega em raiz nua | CPF/telefone coletados apenas se exigidos pela transportadora ou emissão fiscal (`LOG-07`) |
| **Pedidos (`Orders`)** | Snapshots imutáveis de itens, valores, destinatário, endereço e frete | Execução do contrato de compra e obrigações legais/fiscais | Custo unitário (`cost_price`) é estritamente privado (`ADMIN`-only) |
| **Pagamentos (`Payments`)** | Referências externas Mercado Pago, valores, status de tentativa e estornos | Confirmação verificada de pagamento, conciliação e estorno | **Zero coleta ou armazenamento de PAN, CVV ou token de cartão** (`COM-06` / `ADR-008`) |
| **Atendimento (`Orders/Support`)** | Protocolo, mensagens do ticket, e-mail do solicitante (canal de acesso) | Resolução de ocorrências, pós-venda e suporte de acesso | E-mail enviado somente por gatilho acionável ou obrigação legal (`LOG-08`) |
| **Analytics / Cookies** | Cookie `ibaretama_sid` (sessão) e cookie opaco do carrinho anônimo | Funcionamento essencial de sessão e carrinho | **Sem cookies publicitários e sem analytics de terceiros por padrão** (`DAT-06`) |

---

## 2. Política de Retenção de Referência

| Categoria | Prazo de referência | Mecanismo |
|---|---|---|
| Logs técnicos (`stdout` / Docker JSON) | Até **30 dias** | Rotação Docker `max-size: 10m`, `max-file: 5` (`compose.prod.yml`) |
| Filas duráveis (`payment_inbox`, `email_outbox`) | Mínimo **90 dias** após resolução | Expurgo programado após conciliação |
| Auditoria de negócio (`business_audit`) | **12 meses** (referência sujeita à obrigação legal) | Tabela append-only sem segredos/tokens (`ADR-017`) |
| Carrinhos inativos/expirados (`carts`) | 30 dias inatividade + 30 dias graça | Worker periódico em `backend/src/main.rs` (`COM-02`) |
| Pedidos e documentos fiscais/fitossanitários | Conforme prazo fiscal/legal validado pelo contador | Retenção legal prevalece sobre exclusão comercial |
| Backups criptografados (Restic) | 7 diários, 4 semanais, 12 mensais (`ADR-032`) | `restic forget --prune` em `scripts/backup.sh` |

---

## 3. Direitos do Titular e Expurgo Pós-Restore

1. **Acesso e portabilidade:** o titular autenticado pode consultar e exportar seus próprios dados minimizados via `GET /api/v1/me/privacy/export` (ou na página `/privacidade`), com cabeçalho `Cache-Control: no-store` e sem segredos, custos internos ou dados de terceiros.
2. **Correção e canal do titular:** correções cadastrais são feitas na área autenticada (sem alterar snapshots de pedidos já fechados); problemas de acesso utilizam `/ajuda-acesso` (`POST /api/v1/public/support/access-help`).
3. **Expurgo após restauração de backup (`DAT-06`):** caso um backup anterior contenha dados de titulares que solicitaram exclusão/anonimização posteriormente (quando não houver obrigação legal de guarda), manter registro mínimo de IDs anonimizados/excluídos fora do dump restaurado e reaplicar o expurgo antes de reabrir o tráfego público.
4. **Higiene de logs:** nunca registrar tokens OAuth/sessão/CSRF, senhas SMTP, payloads financeiros completos, CPF ou endereços completos nos logs técnicos.
