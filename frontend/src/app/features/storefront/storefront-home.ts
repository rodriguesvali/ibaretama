import { Component, OnInit, inject, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { RouterLink } from '@angular/router';

import { extractProblemDetail } from '../../shared/format-brl';
import { PublicStandSummaryDto } from '../stands/stands.models';
import { StandsService } from '../stands/stands.service';

@Component({
  selector: 'app-storefront-home',
  imports: [RouterLink, MatButtonModule],
  templateUrl: './storefront-home.html',
  styleUrl: './storefront-home.scss',
})
export class StorefrontHome implements OnInit {
  private readonly standsService = inject(StandsService);

  protected readonly categories = [
    { title: 'Suculentas avulsas', type: 'STANDARD', src: '/garden/standard.webp' },
    { title: 'Exemplares únicos', type: 'UNIQUE', src: '/garden/unique.webp' },
    { title: 'Kits de suculentas', type: 'KIT', src: '/garden/kit.webp' },
  ];

  protected readonly stands = signal<PublicStandSummaryDto[]>([]);
  protected readonly loading = signal(true);
  protected readonly errorMessage = signal<string | null>(null);

  async ngOnInit(): Promise<void> {
    await this.loadStands();
  }

  protected async loadStands(): Promise<void> {
    this.loading.set(true);
    this.errorMessage.set(null);
    try {
      this.stands.set(await this.standsService.listPublicStands());
    } catch (err) {
      this.errorMessage.set(extractProblemDetail(err));
    } finally {
      this.loading.set(false);
    }
  }
}
