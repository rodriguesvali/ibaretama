-- Onda 5A (Expedicao Raiz Nua, Etiquetas Melhor Envio, Rastreamento e Documentacao Obrigatoria):
-- LOG-01 / LOG-04 / LOG-05 / LOG-06 / LOG-10 / DAT-01 / DAT-02

CREATE TYPE shipment_status AS ENUM (
    'PENDING',
    'PREPARING',
    'LABEL_PENDING',
    'LABEL_READY',
    'SHIPPED',
    'DELIVERED',
    'CANCELLED'
);

CREATE TABLE shipments (
    id UUID PRIMARY KEY,
    order_id UUID NOT NULL REFERENCES orders(id) ON DELETE RESTRICT,
    status shipment_status NOT NULL DEFAULT 'PENDING',
    version BIGINT NOT NULL DEFAULT 1 CHECK (version >= 1),

    provider_code TEXT NOT NULL DEFAULT 'MELHOR_ENVIO' CHECK (btrim(provider_code) <> ''),
    service_code TEXT NOT NULL CHECK (btrim(service_code) <> ''),
    service_name TEXT NOT NULL CHECK (btrim(service_name) <> ''),
    carrier TEXT NOT NULL CHECK (btrim(carrier) <> ''),

    -- Commercial vs actual shipping cost (LOG-04 / LOG-09: never silently charged to customer)
    quoted_shipping_amount NUMERIC(14,2) NOT NULL CHECK (quoted_shipping_amount >= 0),
    actual_label_cost NUMERIC(14,2) CHECK (actual_label_cost IS NULL OR actual_label_cost >= 0),
    cost_divergence_approved_by UUID REFERENCES users(id) ON DELETE SET NULL,
    cost_divergence_note TEXT,

    -- Physical measurements confirmed by MANAGER/ADMIN before label purchase (LOG-02 / LOG-04)
    measured_weight_grams INTEGER CHECK (measured_weight_grams IS NULL OR measured_weight_grams > 0),
    measured_length_cm NUMERIC(8,2) CHECK (measured_length_cm IS NULL OR measured_length_cm > 0),
    measured_width_cm NUMERIC(8,2) CHECK (measured_width_cm IS NULL OR measured_width_cm > 0),
    measured_height_cm NUMERIC(8,2) CHECK (measured_height_cm IS NULL OR measured_height_cm > 0),
    bare_root_inspected BOOLEAN NOT NULL DEFAULT FALSE,

    -- Durable label purchase intent & carrier references (LOG-04 / LOG-05)
    idempotency_key TEXT NOT NULL UNIQUE CHECK (btrim(idempotency_key) <> ''),
    provider_cart_id TEXT,
    provider_protocol TEXT,
    tracking_code TEXT,
    label_url TEXT,
    label_purchased_at TIMESTAMPTZ,

    -- Physical handoff & delivery evidence (LOG-04 / LOG-05: single physical stock deduction)
    handoff_evidence TEXT,
    shipped_by UUID REFERENCES users(id) ON DELETE SET NULL,
    shipped_at TIMESTAMPTZ,
    delivery_evidence TEXT,
    delivered_at TIMESTAMPTZ,

    -- Safe pre-dispatch cancellation (LOG-05)
    cancelled_by UUID REFERENCES users(id) ON DELETE SET NULL,
    cancelled_at TIMESTAMPTZ,
    cancellation_reason TEXT,

    -- Periodic 6h tracking sync state (LOG-05)
    last_tracking_sync_at TIMESTAMPTZ,
    next_tracking_sync_at TIMESTAMPTZ,
    tracking_sync_attempts INTEGER NOT NULL DEFAULT 0 CHECK (tracking_sync_attempts >= 0),
    last_tracking_error TEXT,

    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),

    CONSTRAINT chk_shipments_shipped_requires_evidence CHECK (
        status NOT IN ('SHIPPED', 'DELIVERED')
        OR (shipped_at IS NOT NULL AND handoff_evidence IS NOT NULL AND btrim(handoff_evidence) <> '')
    ),
    CONSTRAINT chk_shipments_delivered_requires_evidence CHECK (
        status <> 'DELIVERED'
        OR (delivered_at IS NOT NULL AND delivery_evidence IS NOT NULL AND btrim(delivery_evidence) <> '')
    ),
    CONSTRAINT chk_shipments_cancelled_clears_label_url CHECK (
        status <> 'CANCELLED'
        OR (cancelled_at IS NOT NULL AND label_url IS NULL)
    )
);

-- LOG-05: Strictly at most ONE active (non-CANCELLED) shipment/volume per order!
CREATE UNIQUE INDEX uq_shipments_single_active_order
    ON shipments (order_id)
    WHERE status <> 'CANCELLED'::shipment_status;

CREATE INDEX idx_shipments_status_next_sync
    ON shipments (status, next_tracking_sync_at)
    WHERE status = 'SHIPPED'::shipment_status;

CREATE INDEX idx_shipments_order_created
    ON shipments (order_id, created_at DESC);

-- LOG-05: Tracking history events (deduplicated per shipment/timestamp/status)
CREATE TABLE shipment_tracking_events (
    id UUID PRIMARY KEY,
    shipment_id UUID NOT NULL REFERENCES shipments(id) ON DELETE CASCADE,
    status_code TEXT NOT NULL CHECK (btrim(status_code) <> ''),
    description TEXT NOT NULL CHECK (btrim(description) <> ''),
    location TEXT,
    occurred_at TIMESTAMPTZ NOT NULL,
    source TEXT NOT NULL CHECK (source IN ('PROVIDER', 'STAFF')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_shipment_tracking_dedup UNIQUE (shipment_id, status_code, occurred_at, description)
);

CREATE INDEX idx_shipment_tracking_shipment_occurred
    ON shipment_tracking_events (shipment_id, occurred_at DESC, id);

-- LOG-05 / LOG-04: Independent logistics occurrences (never mutate historical dispatch improperly)
CREATE TABLE shipment_incidents (
    id UUID PRIMARY KEY,
    shipment_id UUID NOT NULL REFERENCES shipments(id) ON DELETE CASCADE,
    order_id UUID NOT NULL REFERENCES orders(id) ON DELETE RESTRICT,
    incident_type TEXT NOT NULL CHECK (incident_type IN (
        'DELAY',
        'AGENCY_HOLD',
        'LOST',
        'DAMAGED',
        'RETURN_TO_SENDER',
        'PRICE_DIVERGENCE',
        'LABEL_UNCERTAIN'
    )),
    status TEXT NOT NULL DEFAULT 'OPEN' CHECK (status IN ('OPEN', 'RESOLVED')),
    blocking BOOLEAN NOT NULL DEFAULT FALSE,
    summary TEXT NOT NULL CHECK (btrim(summary) <> ''),
    evidence_note TEXT,
    actor_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    resolved_by UUID REFERENCES users(id) ON DELETE SET NULL,
    resolution_note TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    resolved_at TIMESTAMPTZ,
    CONSTRAINT chk_shipment_incidents_resolved CHECK (
        (status = 'OPEN' AND resolved_at IS NULL)
        OR (status = 'RESOLVED' AND resolved_at IS NOT NULL)
    )
);

CREATE INDEX idx_shipment_incidents_shipment_status
    ON shipment_incidents (shipment_id, status, created_at DESC);

-- LOG-10: Mandatory fiscal & phytosanitary compliance document references (restricted staff access, no auto-issuance)
CREATE TABLE order_compliance_documents (
    id UUID PRIMARY KEY,
    order_id UUID NOT NULL REFERENCES orders(id) ON DELETE RESTRICT,
    document_type TEXT NOT NULL CHECK (document_type IN (
        'NFE_ACCESS_KEY',
        'CONTENT_DECLARATION',
        'RENASEM_PROOF',
        'PTV_TRANSIT_PERMIT',
        'OTHER_COMPLIANCE'
    )),
    reference_code TEXT NOT NULL CHECK (btrim(reference_code) <> ''),
    external_uri TEXT,
    notes TEXT NOT NULL DEFAULT '',
    recorded_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_order_compliance_type_ref UNIQUE (order_id, document_type, reference_code)
);

CREATE INDEX idx_order_compliance_order
    ON order_compliance_documents (order_id, created_at DESC);
