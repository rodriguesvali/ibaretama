import { Component, input } from '@angular/core';

@Component({
  selector: 'app-brand-mark',
  template: `
    <span
      class="wordmark"
      [class.inverse]="variant() === 'inverted'"
      [class.small]="size() === 'sm'"
    >
      <img src="/favicon.svg" width="48" height="45" alt="" />
      <span>
        {{ title() }}
        @if (subtitle()) {
          <small>{{ subtitle() }}</small>
        }
      </span>
    </span>
  `,
  styles: `
    .wordmark {
      display: inline-flex;
      align-items: center;
      gap: 0.55rem;
      color: var(--iba-forest);
      font: 550 clamp(1.65rem, 2.7vw, 2.25rem)/1 var(--iba-font-display);
      letter-spacing: -0.045em;
      vertical-align: middle;
    }
    img {
      width: 1.37em;
    }
    small {
      display: block;
      font: 600 0.3em/1.3 var(--iba-font-sans);
      letter-spacing: 0.16em;
      text-transform: uppercase;
    }
    .small {
      font-size: 1.6rem;
    }
    .inverse {
      color: var(--iba-cream);
    }
    .inverse img {
      filter: brightness(0) invert(1);
    }
  `,
})
export class BrandMark {
  readonly title = input('Ibaretama');
  readonly subtitle = input('');
  readonly variant = input<'default' | 'inverted'>('default');
  readonly size = input<'sm' | 'md' | 'lg'>('md');
}
