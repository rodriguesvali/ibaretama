-- Onda 3 (Estoque avancado, LOG-06 e StockReservation): DAT-01 / DAT-02 / DOM-07 / DOM-08 / LOG-06

ALTER TYPE inventory_movement_type ADD VALUE IF NOT EXISTS 'TRANSFER_OUT';
ALTER TYPE inventory_movement_type ADD VALUE IF NOT EXISTS 'TRANSFER_IN';
ALTER TYPE inventory_movement_type ADD VALUE IF NOT EXISTS 'COMMITTED_LOSS';
ALTER TYPE inventory_movement_type ADD VALUE IF NOT EXISTS 'DEFICIT_REALLOCATED';

-- Extend immutable movement history with deficit snapshots and transfer correlation
ALTER TABLE inventory_movements
    ADD COLUMN reserved_deficit_before INTEGER NOT NULL DEFAULT 0 CHECK (reserved_deficit_before >= 0),
    ADD COLUMN reserved_deficit_after INTEGER NOT NULL DEFAULT 0 CHECK (reserved_deficit_after >= 0),
    ADD COLUMN sold_deficit_before INTEGER NOT NULL DEFAULT 0 CHECK (sold_deficit_before >= 0),
    ADD COLUMN sold_deficit_after INTEGER NOT NULL DEFAULT 0 CHECK (sold_deficit_after >= 0),
    ADD COLUMN correlation_id UUID;

CREATE INDEX idx_inventory_movements_correlation
    ON inventory_movements (correlation_id)
    WHERE correlation_id IS NOT NULL;

CREATE INDEX idx_inventory_movements_type_created
    ON inventory_movements (movement_type, created_at DESC, id);

-- DOM-08: Global commercial configuration for reservation TTL (single-store, ADMIN-only edit)
CREATE TABLE inventory_settings (
    id BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (id = TRUE),
    reservation_ttl_minutes INTEGER NOT NULL DEFAULT 30
        CHECK (reservation_ttl_minutes >= 5 AND reservation_ttl_minutes <= 120),
    updated_by UUID REFERENCES users(id) ON DELETE SET NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

INSERT INTO inventory_settings (id, reservation_ttl_minutes)
VALUES (TRUE, 30)
ON CONFLICT (id) DO NOTHING;

-- DOM-08 / DAT-01 / DAT-02: StockReservation aggregate root (5-state FSM, 1 open per customer, 1:1 order)
-- Note: FOREIGN KEY (order_id) REFERENCES orders(id) is added in Onda 4 migration 0004 once Orders exists.
CREATE TYPE reservation_status AS ENUM (
    'ACTIVE',
    'RECONCILING',
    'CONSUMED',
    'EXPIRED',
    'CANCELLED'
);

CREATE TABLE stock_reservations (
    id UUID PRIMARY KEY,
    customer_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    order_id UUID NOT NULL UNIQUE,
    idempotency_key TEXT NOT NULL UNIQUE CHECK (btrim(idempotency_key) <> ''),
    request_hash TEXT NOT NULL CHECK (btrim(request_hash) <> ''),
    status reservation_status NOT NULL DEFAULT 'ACTIVE',
    version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    expires_at TIMESTAMPTZ NOT NULL,
    reconciliation_started_at TIMESTAMPTZ,
    next_reconcile_at TIMESTAMPTZ,
    reconcile_attempts INTEGER NOT NULL DEFAULT 0 CHECK (reconcile_attempts >= 0),
    last_reconcile_error TEXT,
    alert_15m_emitted BOOLEAN NOT NULL DEFAULT FALSE,
    alert_60m_emitted BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    finalized_at TIMESTAMPTZ,
    CONSTRAINT chk_stock_reservations_finalized_matches_status CHECK (
        (status IN ('CONSUMED', 'EXPIRED', 'CANCELLED') AND finalized_at IS NOT NULL)
        OR (status IN ('ACTIVE', 'RECONCILING') AND finalized_at IS NULL)
    )
);

CREATE UNIQUE INDEX uq_stock_reservations_open_customer
    ON stock_reservations (customer_id)
    WHERE status IN ('ACTIVE', 'RECONCILING');

CREATE INDEX idx_stock_reservations_worker_due
    ON stock_reservations (status, expires_at, next_reconcile_at);

CREATE TABLE reservation_items (
    reservation_id UUID NOT NULL REFERENCES stock_reservations(id) ON DELETE CASCADE,
    product_id UUID NOT NULL REFERENCES products(id) ON DELETE RESTRICT,
    quantity INTEGER NOT NULL CHECK (quantity > 0),
    deficit_qty INTEGER NOT NULL DEFAULT 0 CHECK (deficit_qty >= 0 AND deficit_qty <= quantity),
    PRIMARY KEY (reservation_id, product_id)
);

CREATE INDEX idx_reservation_items_product
    ON reservation_items (product_id);

-- LOG-06 / DAT-01: Stock incidents for quarantine and committed-loss deficits
CREATE TYPE stock_incident_type AS ENUM (
    'QUARANTINE',
    'COMMITTED_RESERVED_DEFICIT',
    'COMMITTED_SOLD_DEFICIT'
);

CREATE TYPE stock_incident_status AS ENUM ('OPEN', 'RESOLVED');

CREATE TABLE stock_incidents (
    id UUID PRIMARY KEY,
    product_id UUID NOT NULL REFERENCES products(id) ON DELETE RESTRICT,
    incident_type stock_incident_type NOT NULL,
    status stock_incident_status NOT NULL DEFAULT 'OPEN',
    quantity INTEGER NOT NULL CHECK (quantity > 0),
    remaining_qty INTEGER NOT NULL CHECK (remaining_qty >= 0 AND remaining_qty <= quantity),
    blocking BOOLEAN NOT NULL DEFAULT FALSE,
    reservation_id UUID REFERENCES stock_reservations(id) ON DELETE RESTRICT,
    order_id UUID,
    reason TEXT NOT NULL CHECK (btrim(reason) <> ''),
    resolution_note TEXT,
    actor_id UUID NOT NULL,
    resolved_by UUID,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    resolved_at TIMESTAMPTZ,
    CONSTRAINT chk_stock_incidents_resolved_consistency CHECK (
        (status = 'OPEN' AND remaining_qty > 0 AND resolved_at IS NULL)
        OR (status = 'RESOLVED' AND remaining_qty = 0 AND resolved_at IS NOT NULL)
    )
);

CREATE INDEX idx_stock_incidents_status_product
    ON stock_incidents (status, product_id, created_at DESC);

CREATE INDEX idx_stock_incidents_reservation
    ON stock_incidents (reservation_id)
    WHERE reservation_id IS NOT NULL;
