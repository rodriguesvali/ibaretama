-- Onda 5B (Cancelamento, Estornos ADMIN, Devolucoes e Disputas):
-- COM-05 / COM-09 / LOG-06 / ADR-006 / DAT-01 / DAT-02

-- Expand order_incidents.incident_type to cover COM-09 cancellation, return, dispute, and refund reconciliation incidents
ALTER TABLE order_incidents
    DROP CONSTRAINT order_incidents_incident_type_check;

ALTER TABLE order_incidents
    ADD CONSTRAINT order_incidents_incident_type_check CHECK (incident_type IN (
        'LATE_PAYMENT_AFTER_EXPIRATION',
        'DUPLICATE_PAYMENT_APPROVED',
        'AMOUNT_OR_CURRENCY_MISMATCH',
        'PAYMENT_INIT_FAILED',
        'STOCK_DEFICIT',
        'MANUAL_REVIEW',
        'CANCELLATION_REQUESTED',
        'POST_DISPATCH_RETURN',
        'PAYMENT_DISPUTE',
        'REFUND_RECONCILIATION_REQUIRED'
    ));

-- COM-09: RefundRequest FSM
CREATE TYPE refund_request_status AS ENUM (
    'REQUESTED',
    'AUTHORIZED',
    'PROCESSING',
    'CONFIRMED',
    'FAILED',
    'UNKNOWN'
);

CREATE TABLE refund_requests (
    id UUID PRIMARY KEY,
    order_id UUID NOT NULL REFERENCES orders(id) ON DELETE RESTRICT,
    payment_effect_id UUID NOT NULL REFERENCES payment_effects(id) ON DELETE RESTRICT,
    provider_code TEXT NOT NULL DEFAULT 'MERCADO_PAGO' CHECK (btrim(provider_code) <> ''),
    provider_payment_id TEXT NOT NULL CHECK (btrim(provider_payment_id) <> ''),
    idempotency_key TEXT NOT NULL UNIQUE CHECK (btrim(idempotency_key) <> ''),
    currency CHAR(3) NOT NULL DEFAULT 'BRL' CHECK (currency = 'BRL'),
    requested_amount NUMERIC(14,2) NOT NULL CHECK (requested_amount > 0),
    captured_amount NUMERIC(14,2) NOT NULL CHECK (captured_amount > 0 AND requested_amount <= captured_amount),
    status refund_request_status NOT NULL DEFAULT 'REQUESTED',
    reason TEXT NOT NULL CHECK (btrim(reason) <> ''),
    requested_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    authorized_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    authorized_at TIMESTAMPTZ,
    authorization_note TEXT,
    provider_refund_id TEXT,
    provider_status TEXT,
    last_error TEXT,
    confirmed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT chk_refund_requests_authorization CHECK (
        status = 'REQUESTED'
        OR (authorized_by IS NOT NULL AND authorized_at IS NOT NULL)
    ),
    CONSTRAINT chk_refund_requests_confirmed CHECK (
        (status = 'CONFIRMED' AND confirmed_at IS NOT NULL AND provider_refund_id IS NOT NULL)
        OR (status <> 'CONFIRMED' AND confirmed_at IS NULL)
    )
);

CREATE INDEX idx_refund_requests_order_created
    ON refund_requests (order_id, created_at DESC);

CREATE INDEX idx_refund_requests_status_updated
    ON refund_requests (status, updated_at DESC);

CREATE UNIQUE INDEX uq_refund_requests_provider_refund_id
    ON refund_requests (provider_code, provider_refund_id)
    WHERE provider_refund_id IS NOT NULL;

-- COM-09: Post-dispatch return inspection (reintegrates RETURN only when inspected APT; LOSS never restores stock)
CREATE TYPE return_inspection_disposition AS ENUM (
    'APT_FOR_RETURN',
    'LOSS'
);

CREATE TABLE return_inspections (
    id UUID PRIMARY KEY,
    order_id UUID NOT NULL REFERENCES orders(id) ON DELETE RESTRICT,
    product_id UUID NOT NULL REFERENCES products(id) ON DELETE RESTRICT,
    quantity INTEGER NOT NULL CHECK (quantity > 0),
    disposition return_inspection_disposition NOT NULL,
    is_same_unique_specimen BOOLEAN NOT NULL DEFAULT FALSE,
    condition_notes TEXT NOT NULL CHECK (btrim(condition_notes) <> ''),
    inspected_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    inventory_movement_id UUID REFERENCES inventory_movements(id) ON DELETE RESTRICT,
    inspected_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT chk_return_inspections_apt_has_movement CHECK (
        (disposition = 'APT_FOR_RETURN' AND inventory_movement_id IS NOT NULL)
        OR (disposition = 'LOSS' AND inventory_movement_id IS NULL)
    )
);

CREATE INDEX idx_return_inspections_order_created
    ON return_inspections (order_id, inspected_at DESC);

-- COM-09: Payment disputes / chargebacks (blocks dispatch if pre-shipment, tracks evidence, prevents duplicate refund)
CREATE TABLE payment_disputes (
    id UUID PRIMARY KEY,
    order_id UUID NOT NULL REFERENCES orders(id) ON DELETE RESTRICT,
    provider_code TEXT NOT NULL DEFAULT 'MERCADO_PAGO' CHECK (btrim(provider_code) <> ''),
    provider_dispute_id TEXT NOT NULL UNIQUE CHECK (btrim(provider_dispute_id) <> ''),
    provider_payment_id TEXT,
    disputed_amount NUMERIC(14,2) NOT NULL CHECK (disputed_amount > 0),
    status TEXT NOT NULL DEFAULT 'OPEN' CHECK (status IN ('OPEN', 'WON', 'LOST', 'CLOSED')),
    reason TEXT NOT NULL CHECK (btrim(reason) <> ''),
    evidence_summary TEXT NOT NULL DEFAULT '',
    recorded_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    resolved_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT chk_payment_disputes_resolved CHECK (
        (status = 'OPEN' AND resolved_at IS NULL)
        OR (status <> 'OPEN' AND resolved_at IS NOT NULL)
    )
);

CREATE INDEX idx_payment_disputes_order_status
    ON payment_disputes (order_id, status, created_at DESC);
