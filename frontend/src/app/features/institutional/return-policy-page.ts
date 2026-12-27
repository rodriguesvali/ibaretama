import { Component } from '@angular/core';
import { RouterLink } from '@angular/router';

@Component({
  selector: 'app-return-policy-page',
  imports: [RouterLink],
  template: `
    <article class="max-w-3xl mx-auto space-y-6 bg-white rounded-lg border border-black/10 p-5 sm:p-6">
      <header class="space-y-1 border-b border-black/10 pb-3">
        <h1 class="text-2xl font-semibold m-0">Política de envio em raiz nua, cancelamento e devoluções</h1>
        <p class="text-xs text-neutral-600 m-0">
          Diretrizes transparentes conforme LOG-01, LOG-10 e COM-09 (sujeitas à revisão jurídica/contábil antes da produção).
        </p>
      </header>

      <section class="space-y-2 text-sm text-neutral-800">
        <h2 class="text-base font-semibold m-0">1. Como preparamos e enviamos as plantas</h2>
        <p class="m-0">
          Todas as suculentas comercializadas pela Ibaretama são enviadas <strong>sem terra, vaso ou substrato</strong>,
          com raízes limpas e proteção individual para transporte. Atendemos somente rotas e modalidades
          elegíveis no Brasil; não realizamos envios internacionais nem retirada local no MVP.
        </p>
      </section>

      <section class="space-y-2 text-sm text-neutral-800">
        <h2 class="text-base font-semibold m-0">2. Cancelamento e devolução</h2>
        <p class="m-0">
          Você pode solicitar cancelamento ou devolução diretamente em
          <a routerLink="/meus-pedidos" class="text-emerald-800 underline">Meus pedidos</a>.
          Pedidos pagos com solicitação pré-despacho têm a expedição bloqueada imediatamente até a
          resolução. Após o despacho, a equipe orienta a logística reversa e realiza inspeção da planta
          recebida antes de qualquer reintegração ao estoque.
        </p>
      </section>

      <section class="space-y-2 text-sm text-neutral-800">
        <h2 class="text-base font-semibold m-0">3. Estornos e comunicação</h2>
        <p class="m-0">
          Todo estorno é processado no mesmo provedor de pagamento utilizado na compra (Mercado Pago),
          limitado ao valor efetivamente capturado e sempre mediante autorização administrativa auditada.
          O acompanhamento principal ocorre em <strong>Meus pedidos</strong>; enviamos e-mail seletivamente
          apenas quando houver pendência acionável ou obrigação legal.
        </p>
      </section>

      <footer class="pt-3 border-t border-black/10 text-xs text-neutral-600 flex flex-wrap gap-4">
        <a routerLink="/ajuda-acesso" class="text-emerald-800 underline">Precisa de ajuda com acesso?</a>
        <a routerLink="/privacidade" class="text-emerald-800 underline">Política de Privacidade (LGPD)</a>
      </footer>
    </article>
  `,
})
export class ReturnPolicyPage {}
