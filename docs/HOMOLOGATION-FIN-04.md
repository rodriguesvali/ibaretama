# Dossiê de Homologação, Piloto e Gates de Produção (`FIN-02` / `FIN-03` / `FIN-04`)

Este documento consolida o estado **verificado por evidência automatizada** ao final da Onda 6 e lista de forma transparente todos os **gates externos obrigatórios (`FIN-04`)** que impedem abertura de vendas em produção até sua comprovação real.

---

## 1. O que JÁ está implementado e comprovado por CI automatizada (Ondas 0–6)

| Dimensão | Evidência automatizada executada |
|---|---|
| **Backend Rust (`1.100.1`, Axum, SQLx, PostgreSQL `18.7`)** | **131 testes passando** (`0 failed`, `2 ignored` manuais de sandbox), `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` limpos, `cargo audit` com **0 vulnerabilidades** |
| **Frontend Angular `22.3` (Signals, Material/CDK, Tailwind, CSR)** | `ng build` produção verde com lazy loading isolado para `/admin`; **11 arquivos / 31 testes Vitest passando** (`31/31`); `npm audit --audit-level=critical` com **0 vulnerabilidades críticas** |
| **Regras críticas de concorrência e invariantes** | Disputa concorrente avulsa × `KIT` pelo último `UNIQUE`, `ConfirmCheckout` idempotente, webhook duplicado/assinatura HMAC-SHA256, corrida `cancel × dispatch` sem deadlock, teto acumulado de estornos `ADMIN`-only, `LOG-06` déficit sem saldo fictício |
| **Hardening HTTP, Consistência e Privacidade (`DAT-04`/`05`/`06`)** | CSP compatível com GIS, `X-Content-Type-Options`, `X-Frame-Options`, `Referrer-Policy`, `Permissions-Policy`, HSTS condicional a TLS, rate limit `60/min/IP` leitura + `30/min/sessão` mutação + login/checkout/webhook dedicados, consistency-check `ADMIN`-only, exportação LGPD `/api/v1/me/privacy/export` |
| **Backup/Restore SQLx (`ADR-032`)** | Drill real executado via `scripts/test-restore.sh` no PostgreSQL `18.7-trixie` (`48` tabelas, `9` migrações, `0` violações de estoque, RTO local medido `1 s`) |
| **Infraestrutura & Qualidade (`ADR-016`/`018`/`030`)** | `backend/Dockerfile`, `frontend/Dockerfile` (Caddy sem Node.js), `deploy/Caddyfile`, `compose.prod.yml` validado (`docker compose config`), `.github/workflows/release.yml` (GHCR digest + deploy manual em `environment: production`), `frontend/e2e/critical-flows.spec.ts` (Playwright) e `tests/load/k6-baseline.js` (k6) |

---

## 2. Gates de Produção PENDENTES (`FIN-04`) — Vendas reais bloqueadas até conclusão

Nenhum dos itens abaixo foi simulado como concluído; todos exigem validação externa real:

### 2.1 Legal, Fiscal e Fitossanitário (`LOG-01` / `LOG-10` / `DAT-06`)
- [ ] Validação com contador: enquadramento, regime tributário, emissão e guarda de NF-e/documentos fiscais.
- [ ] Validação com IMA/MAPA: registro RENASEM, origem, regras de trânsito vegetal/PTV por espécie e UF.
- [ ] Confirmação **por escrito** com Melhor Envio/transportadora homologada sobre aceitação de envio em raiz nua, espécies, rotas/UFs, embalagem, cobertura e responsabilidade.
- [ ] Revisão jurídica/contábil de CDC (arrependimento, frete, devoluções de plantas vivas) e textos finais de `/politica-devolucao` e `/privacidade` (LGPD).

### 2.2 Homologação Real de Integrações (`COM-06`–`09`, `LOG-03`–`05`, `LOG-08`, `UX-03`)
- [ ] **Google Identity Services em celular real (`UX-03`):** abrir link compartilhado de stand no WebView do YouTube (com carrinho vazio e com itens), validar orientação para navegador externo e login Google.
- [ ] **Mercado Pago Checkout Pro (`COM-06`–`09`):** POC viva executada em 28/12/2026 com escolha pela **Orders API (`MERCADOPAGO_MODE=orders`)** ([evidência](evidence/mercadopago-orders-poc.md)); seguem pendentes homologação de PIX e cartão (até 3x) com comprador de teste, webhook assinado vivo em HTTPS (`MERCADOPAGO_WEBHOOK_SECRET`), estorno total/parcial vivo e tarifas reais da conta de produção.
- [ ] **Melhor Envio (`LOG-03`–`05`):** homologar OAuth 2.0 real, cotação, compra de etiqueta, reimpressão PDF, cancelamento pré-despacho e sincronização de rastreamento 6 h na conta real.
- [ ] **Gmail SMTP / Lettre (`LOG-08` / `ADR-015`):** validar senha de aplicativo, envio real de aviso seletivo, entregabilidade e porta de saída SMTP na VPS.

### 2.3 Operação, Infraestrutura e Desempenho (`ADR-012`/`031`/`032`, `DAT-07`, `FIN-03`)
- [ ] Contratação e hardening da VPS Linux (Ubuntu Server LTS), domínio, Cloudflare **Full (Strict)** TLS e restrição de acesso direto à origem.
- [ ] Configuração do repositório externo Restic + execução de `scripts/backup.sh` e drill completo de restauração (banco + imagens + reconciliação externa) na VPS.
- [ ] Validação física de embalagem com a gestora (`LOG-02`: caixa com avulsa + kit sem dupla embalagem, peso bruto/dimensões reais).
- [ ] Execução de `tests/load/k6-baseline.js` e `frontend/e2e/critical-flows.spec.ts` (Playwright + auditoria mobile `360 px` / LCP p75 ≤ 2,5 s) contra o ambiente de homologação real.
- [ ] Validação de usabilidade mobile/desktop com a gestora e comprador representativo (`UX-04` / `UX-05`).
- [ ] Aceite formal explícito do responsável para abertura do piloto (`FIN-03`: catálogo enxuto, rotas homologadas, limite diário definido pela gestora e revisão semanal).
