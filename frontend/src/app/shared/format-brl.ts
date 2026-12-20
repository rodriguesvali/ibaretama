import { HttpErrorResponse } from '@angular/common/http';

import {
  ImageRepresentationKind,
  ProductModality,
  ProductStatus,
  PublicAvailability,
} from '../features/catalog/catalog.models';
import { StandStatus } from '../features/stands/stands.models';

/**
 * Formats an exact REST decimal string (e.g. "1234.90") into Brazilian Reais ("R$ 1.234,90")
 * without using IEEE-754 floating-point arithmetic (ADR-024).
 */
export function formatBrl(decimalStr: string | null | undefined): string {
  if (!decimalStr) {
    return '—';
  }
  const trimmed = decimalStr.trim();
  const match = /^(-)?(\d+)(?:\.(\d+))?$/.exec(trimmed);
  if (!match) {
    return `R$ ${trimmed}`;
  }
  const sign = match[1] ? '-' : '';
  const intRaw = match[2];
  const fracRaw = (match[3] ?? '00').padEnd(2, '0').slice(0, 2);
  const intFormatted = intRaw.replace(/\B(?=(\d{3})+(?!\d))/g, '.');
  return `${sign}R$ ${intFormatted},${fracRaw}`;
}

export function extractProblemDetail(
  err: unknown,
  fallback = 'Não foi possível concluir a operação. Tente novamente.',
): string {
  if (err instanceof HttpErrorResponse) {
    const body = err.error as { detail?: string; title?: string } | null;
    if (body?.detail && typeof body.detail === 'string') {
      return body.detail;
    }
    if (body?.title && typeof body.title === 'string') {
      return body.title;
    }
    if (err.status === 0) {
      return 'Sem conexão com o servidor no momento. Verifique sua internet e tente novamente.';
    }
  }
  return fallback;
}

export function availabilityBadge(availability: PublicAvailability): {
  label: string;
  cssClass: string;
} {
  switch (availability) {
    case 'UNIQUE_AVAILABLE':
      return {
        label: 'Exemplar único disponível',
        cssClass: 'bg-amber-100 text-amber-900 border border-amber-300',
      };
    case 'LOW_STOCK':
      return {
        label: 'Restam poucas unidades',
        cssClass: 'bg-orange-100 text-orange-900 border border-orange-300',
      };
    case 'AVAILABLE':
      return {
        label: 'Disponível',
        cssClass: 'bg-emerald-100 text-emerald-900 border border-emerald-300',
      };
    case 'OUT_OF_STOCK':
      return {
        label: 'Esgotado',
        cssClass: 'bg-neutral-200 text-neutral-800 border border-neutral-300',
      };
  }
}

export function representationLabel(kind: ImageRepresentationKind): string {
  return kind === 'REAL'
    ? 'Foto real do exemplar'
    : 'Imagem representativa de exemplar equivalente';
}

export function modalityLabel(modality: ProductModality): string {
  switch (modality) {
    case 'STANDARD':
      return 'Padrão';
    case 'UNIQUE':
      return 'Exemplar único';
    case 'KIT':
      return 'Kit';
  }
}

export function productStatusLabel(status: ProductStatus): string {
  switch (status) {
    case 'DRAFT':
      return 'Rascunho';
    case 'ACTIVE':
      return 'Ativo';
    case 'INACTIVE':
      return 'Inativo';
    case 'ARCHIVED':
      return 'Arquivado';
  }
}

export function standStatusLabel(status: StandStatus): string {
  switch (status) {
    case 'DRAFT':
      return 'Rascunho';
    case 'PUBLISHED':
      return 'Publicado';
    case 'SUSPENDED':
      return 'Suspenso';
    case 'CLOSED':
      return 'Encerrado';
  }
}
