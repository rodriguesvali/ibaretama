export type Role = 'ADMIN' | 'MANAGER' | 'CUSTOMER';

export interface UserDto {
  readonly id: string;
  readonly role: Role;
  readonly is_active: boolean;
  readonly created_at: string;
}

export interface CustomerProfileDto {
  readonly id: string;
  readonly full_name: string;
  readonly contact_email: string | null;
  readonly phone: string | null;
}

export interface MeResponse {
  readonly user: UserDto;
  readonly profile: CustomerProfileDto;
  readonly csrf_token: string;
}

export interface AuthConfigResponse {
  readonly google_client_id: string | null;
}
