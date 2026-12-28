import { ProductModality, ProductStatus } from '../catalog/catalog.models';

export type MovementType =
  | 'INITIAL_ENTRY'
  | 'RESTOCK'
  | 'RESERVE'
  | 'RELEASE'
  | 'SALE'
  | 'SHIPMENT'
  | 'LOSS'
  | 'RETURN'
  | 'ADJUSTMENT_IN'
  | 'ADJUSTMENT_OUT'
  | 'QUARANTINE_OUT'
  | 'QUARANTINE_IN'
  | 'TRANSFER_OUT'
  | 'TRANSFER_IN'
  | 'COMMITTED_LOSS'
  | 'DEFICIT_REALLOCATED';

export type AdminManualMovementType =
  | 'RESTOCK'
  | 'LOSS'
  | 'RETURN'
  | 'ADJUSTMENT_IN'
  | 'ADJUSTMENT_OUT'
  | 'QUARANTINE_OUT'
  | 'COMMITTED_LOSS';

export type CommittedPool = 'RESERVED' | 'SOLD';

export type StockIncidentType =
  | 'QUARANTINE'
  | 'COMMITTED_RESERVED_DEFICIT'
  | 'COMMITTED_SOLD_DEFICIT';

export type StockIncidentStatus = 'OPEN' | 'RESOLVED';

export type QuarantineResolutionAction = 'RETURN_TO_STOCK' | 'DECLARE_LOSS';

export interface InventoryBalancesDto {
  physical: number;
  reserved: number;
  sold: number;
  reserved_deficit: number;
  sold_deficit: number;
}

export interface AdminInventoryBalanceDto {
  product_id: string;
  sku: string;
  commercial_name: string;
  modality: ProductModality;
  status: ProductStatus;
  has_initial_entry: boolean;
  balances: InventoryBalancesDto;
  available_qty: number;
  open_incidents_count: number;
}

export interface RegisterMovementPayload {
  product_id: string;
  movement_type: AdminManualMovementType;
  quantity: number;
  reason: string;
  committed_pool?: CommittedPool | null;
  reservation_id?: string | null;
  order_id?: string | null;
  reference_id?: string | null;
}

export interface MovementOutcomeDto {
  product_id: string;
  movement_id: string;
  movement_type: MovementType;
  quantity: number;
  balances: InventoryBalancesDto;
  available_qty: number;
  incident_id: string | null;
}

export interface InventoryMovementDto {
  id: string;
  product_id: string;
  product_sku: string;
  product_name: string;
  movement_type: MovementType;
  quantity: number;
  balances_before: InventoryBalancesDto;
  balances_after: InventoryBalancesDto;
  actor_type: string;
  actor_id: string | null;
  reason: string;
  reference_id: string | null;
  correlation_id: string | null;
  created_at: string;
}

export interface MovementListResponse {
  items: InventoryMovementDto[];
  total: number;
  page: number;
  page_size: number;
}

export interface MovementListQuery {
  product_id?: string;
  movement_type?: MovementType | '';
  page?: number;
  page_size?: number;
}

export interface TransferSkusPayload {
  source_product_id: string;
  target_product_id: string;
  quantity: number;
  reason: string;
}

export interface TransferOutcomeDto {
  correlation_id: string;
  source_movement_id: string;
  target_movement_id: string;
  source_product_id: string;
  target_product_id: string;
  quantity: number;
  source_balances: InventoryBalancesDto;
  target_balances: InventoryBalancesDto;
}

export interface StockIncidentDto {
  id: string;
  product_id: string;
  product_sku: string;
  product_name: string;
  product_modality: ProductModality;
  incident_type: StockIncidentType;
  status: StockIncidentStatus;
  quantity: number;
  remaining_qty: number;
  blocking: boolean;
  reservation_id: string | null;
  order_id: string | null;
  reason: string;
  resolution_note: string | null;
  actor_id: string;
  resolved_by: string | null;
  created_at: string;
  updated_at: string;
  resolved_at: string | null;
}

export interface ResolveQuarantinePayload {
  quantity: number;
  action: QuarantineResolutionAction;
  note: string;
}

export interface ReallocateDeficitPayload {
  quantity: number;
  note: string;
}

export interface IncidentResolutionResponse {
  incident: StockIncidentDto;
  movement: MovementOutcomeDto;
}

export interface InventorySettingsDto {
  reservation_ttl_minutes: number;
  updated_by: string | null;
  updated_at: string;
}

export function movementTypeLabel(type: MovementType): string {
  switch (type) {
    case 'INITIAL_ENTRY':
      return 'Entrada inicial';
    case 'RESTOCK':
      return 'Reposição';
    case 'RESERVE':
      return 'Reserva';
    case 'RELEASE':
      return 'Liberação';
    case 'SALE':
      return 'Venda';
    case 'SHIPMENT':
      return 'Expedição';
    case 'LOSS':
      return 'Perda (livre)';
    case 'RETURN':
      return 'Retorno comercializável';
    case 'ADJUSTMENT_IN':
      return 'Ajuste (+)';
    case 'ADJUSTMENT_OUT':
      return 'Ajuste (-)';
    case 'QUARANTINE_OUT':
      return 'Saída para quarentena';
    case 'QUARANTINE_IN':
      return 'Retorno da quarentena';
    case 'TRANSFER_OUT':
      return 'Transferência (saída)';
    case 'TRANSFER_IN':
      return 'Transferência (entrada)';
    case 'COMMITTED_LOSS':
      return 'Perda comprometida';
    case 'DEFICIT_REALLOCATED':
      return 'Realocação de déficit';
  }
}

export function incidentTypeLabel(type: StockIncidentType): string {
  switch (type) {
    case 'QUARANTINE':
      return 'Quarentena';
    case 'COMMITTED_RESERVED_DEFICIT':
      return 'Déficit reservado';
    case 'COMMITTED_SOLD_DEFICIT':
      return 'Déficit vendido';
  }
}

const PT_BR_SAO_PAULO_DATE_TIME = new Intl.DateTimeFormat('pt-BR', {
  dateStyle: 'short',
  timeStyle: 'short',
  timeZone: 'America/Sao_Paulo',
});

export function formatPtBrDateTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  return PT_BR_SAO_PAULO_DATE_TIME.format(date);
}
