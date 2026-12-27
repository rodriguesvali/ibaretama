import { Component, input } from '@angular/core';

@Component({
  selector: 'app-brand-mark',
  template: `
    <span class="inline-flex items-center gap-2.5 select-none">
      <!-- Stylized Echeveria rosette emblem inspired by Jardim das Suculentas -->
      <svg
        [attr.width]="iconSize()"
        [attr.height]="iconSize()"
        viewBox="0 0 48 48"
        fill="none"
        aria-hidden="true"
        class="shrink-0"
      >
        <circle
          cx="24"
          cy="24"
          r="23"
          [attr.fill]="isInverted() ? 'rgba(250, 247, 242, 0.14)' : '#264332'"
          [attr.stroke]="isInverted() ? 'rgba(250, 247, 242, 0.35)' : '#3d634d'"
          stroke-width="1"
        />
        <g transform="translate(24 24)">
          <path d="M0 -15.5 C4.2 -11 4.6 -4 0 0 C-4.6 -4 -4.2 -11 0 -15.5 Z" fill="#8EA68F" />
          <path
            d="M0 -15.5 C4.2 -11 4.6 -4 0 0 C-4.6 -4 -4.2 -11 0 -15.5 Z"
            fill="#8EA68F"
            transform="rotate(60)"
          />
          <path
            d="M0 -15.5 C4.2 -11 4.6 -4 0 0 C-4.6 -4 -4.2 -11 0 -15.5 Z"
            fill="#8EA68F"
            transform="rotate(120)"
          />
          <path
            d="M0 -15.5 C4.2 -11 4.6 -4 0 0 C-4.6 -4 -4.2 -11 0 -15.5 Z"
            fill="#8EA68F"
            transform="rotate(180)"
          />
          <path
            d="M0 -15.5 C4.2 -11 4.6 -4 0 0 C-4.6 -4 -4.2 -11 0 -15.5 Z"
            fill="#8EA68F"
            transform="rotate(240)"
          />
          <path
            d="M0 -15.5 C4.2 -11 4.6 -4 0 0 C-4.6 -4 -4.2 -11 0 -15.5 Z"
            fill="#8EA68F"
            transform="rotate(300)"
          />
          <path
            d="M0 -11 C3.2 -7.8 3.4 -2.8 0 0 C-3.4 -2.8 -3.2 -7.8 0 -11 Z"
            fill="#D6E3D4"
            transform="rotate(30)"
          />
          <path
            d="M0 -11 C3.2 -7.8 3.4 -2.8 0 0 C-3.4 -2.8 -3.2 -7.8 0 -11 Z"
            fill="#D6E3D4"
            transform="rotate(90)"
          />
          <path
            d="M0 -11 C3.2 -7.8 3.4 -2.8 0 0 C-3.4 -2.8 -3.2 -7.8 0 -11 Z"
            fill="#D6E3D4"
            transform="rotate(150)"
          />
          <path
            d="M0 -11 C3.2 -7.8 3.4 -2.8 0 0 C-3.4 -2.8 -3.2 -7.8 0 -11 Z"
            fill="#D6E3D4"
            transform="rotate(210)"
          />
          <path
            d="M0 -11 C3.2 -7.8 3.4 -2.8 0 0 C-3.4 -2.8 -3.2 -7.8 0 -11 Z"
            fill="#D6E3D4"
            transform="rotate(270)"
          />
          <path
            d="M0 -11 C3.2 -7.8 3.4 -2.8 0 0 C-3.4 -2.8 -3.2 -7.8 0 -11 Z"
            fill="#D6E3D4"
            transform="rotate(330)"
          />
          <circle r="3.2" fill="#FAF7F2" />
          <circle r="1.5" fill="#B86B5E" />
        </g>
      </svg>

      <span class="flex flex-col leading-none">
        <span
          class="font-display font-semibold tracking-tight"
          [class.text-2xl]="size() === 'md'"
          [class.text-3xl]="size() === 'lg'"
          [class.text-xl]="size() === 'sm'"
          [class.text-[#FAF7F2]]="isInverted()"
          [class.text-[#1E2A22]]="!isInverted()"
        >
          {{ title() }}
        </span>
        @if (subtitle()) {
          <span
            class="text-[10px] font-semibold uppercase tracking-[0.18em] mt-0.5"
            [class.text-[#CFE0CE]]="isInverted()"
            [class.text-[#5B7260]]="!isInverted()"
          >
            {{ subtitle() }}
          </span>
        }
      </span>
    </span>
  `,
})
export class BrandMark {
  readonly title = input('Ibaretama');
  readonly subtitle = input('Jardim das Suculentas');
  readonly variant = input<'default' | 'inverted'>('default');
  readonly size = input<'sm' | 'md' | 'lg'>('md');

  protected isInverted(): boolean {
    return this.variant() === 'inverted';
  }

  protected iconSize(): number {
    switch (this.size()) {
      case 'sm':
        return 32;
      case 'lg':
        return 44;
      default:
        return 36;
    }
  }
}
