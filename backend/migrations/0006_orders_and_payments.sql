-- Onda 4C (Pedidos, ConfirmCheckout Atomico e Pagamentos Mercado Pago):
-- DAT-01 / DAT-02 / COM-03 / COM-04 / COM-05 / COM-06 / COM-07 / COM-08

-- Public order numbering sequence: IBA-00000001, IBA-00000002, ...
CREATE SEQUENCE order_public_number_seq START WITH 1 INCREMENT BY 1;

-- COM-05: 6-state Order lifecycle FSM
CREATE TYPE order_status AS ENUM (
    'PENDING_PAYMENT',
    'PAID',
    'PREPARING',
    'SHIPPED',
    'DELIVERED',
    'CANCELLED'
);

CREATE TABLE orders (
    id UUID PRIMARY KEY,
    public_number TEXT NOT NULL UNIQUE CHECK (public_number ~ '^IBA-[0-9]{8,}$'),
    customer_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    cart_id UUID UNIQUE REFERENCES carts(id) ON DELETE RESTRICT,
    checkout_quote_id UUID UNIQUE REFERENCES checkout_quotes(id) ON DELETE RESTRICT,
    status order_status NOT NULL DEFAULT 'PENDING_PAYMENT',
    version BIGINT NOT NULL DEFAULT 1 CHECK (version >= 1),
    currency CHAR(3) NOT NULL DEFAULT 'BRL' CHECK (currency = 'BRL'),
    items_subtotal NUMERIC(14,2) NOT NULL CHECK (items_subtotal > 0),
    shipping_amount NUMERIC(14,2) NOT NULL CHECK (shipping_amount >= 0),
    total_amount NUMERIC(14,2) NOT NULL CHECK (total_amount = items_subtotal + shipping_amount),
    address_snapshot JSONB NOT NULL,
    shipping_snapshot JSONB NOT NULL,
    terms_version TEXT NOT NULL CHECK (btrim(terms_version) <> ''),
    accepted_at TIMESTAMPTZ NOT NULL,
    paid_at TIMESTAMPTZ,
    cancelled_at TIMESTAMPTZ,
    cancellation_reason TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT chk_orders_paid_timestamp CHECK (
        status <> 'PAID' OR paid_at IS NOT NULL
    ),
    CONSTRAINT chk_orders_cancelled_timestamp CHECK (
        (status = 'CANCELLED' AND cancelled_at IS NOT NULL)
        OR (status <> 'CANCELLED' AND cancelled_at IS NULL)
    )
);

CREATE INDEX idx_orders_customer_created
    ON orders (customer_id, created_at DESC, id);

CREATE INDEX idx_orders_status_created
    ON orders (status, created_at DESC);

-- COM-04: Immutable commercial snapshot of each ordered item
CREATE TABLE order_items (
    id UUID PRIMARY KEY,
    order_id UUID NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
    product_id UUID NOT NULL REFERENCES products(id) ON DELETE RESTRICT,
    sku TEXT NOT NULL CHECK (btrim(sku) <> ''),
    product_name TEXT NOT NULL CHECK (btrim(product_name) <> ''),
    modality product_modality NOT NULL,
    quantity INTEGER NOT NULL CHECK (quantity > 0),
    unit_price NUMERIC(14,2) NOT NULL CHECK (unit_price > 0),
    subtotal NUMERIC(14,2) NOT NULL CHECK (subtotal = unit_price * quantity),
    promo_applied BOOLEAN NOT NULL DEFAULT FALSE,
    primary_image_storage_key TEXT,
    origin_stand_id UUID REFERENCES stands(id) ON DELETE SET NULL,
    kit_composition_hash TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_order_items_order_product UNIQUE (order_id, product_id),
    CONSTRAINT chk_order_items_unique_qty CHECK (modality <> 'UNIQUE' OR quantity = 1)
);

CREATE INDEX idx_order_items_order
    ON order_items (order_id);

-- COM-04: Immutable snapshot of KIT components at purchase time
CREATE TABLE order_kit_components (
    order_item_id UUID NOT NULL REFERENCES order_items(id) ON DELETE CASCADE,
    component_product_id UUID NOT NULL REFERENCES products(id) ON DELETE RESTRICT,
    component_sku TEXT NOT NULL CHECK (btrim(component_sku) <> ''),
    component_name TEXT NOT NULL CHECK (btrim(component_name) <> ''),
    component_modality product_modality NOT NULL,
    quantity_per_kit INTEGER NOT NULL CHECK (quantity_per_kit > 0),
    total_quantity INTEGER NOT NULL CHECK (total_quantity > 0),
    PRIMARY KEY (order_item_id, component_product_id)
);

-- COM-05: Immutable order timeline events
CREATE TABLE order_events (
    id UUID PRIMARY KEY,
    order_id UUID NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
    event_type TEXT NOT NULL CHECK (btrim(event_type) <> ''),
    from_status order_status,
    to_status order_status,
    actor_type TEXT NOT NULL CHECK (actor_type IN ('CUSTOMER', 'STAFF', 'SYSTEM', 'WEBHOOK')),
    actor_id UUID,
    note TEXT NOT NULL DEFAULT '',
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_order_events_order_created
    ON order_events (order_id, created_at ASC, id);

-- COM-05 / COM-07 / LOG-06: Independent blocking/financial incidents attached to an order
CREATE TABLE order_incidents (
    id UUID PRIMARY KEY,
    order_id UUID NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
    incident_type TEXT NOT NULL CHECK (incident_type IN (
        'LATE_PAYMENT_AFTER_EXPIRATION',
        'DUPLICATE_PAYMENT_APPROVED',
        'AMOUNT_OR_CURRENCY_MISMATCH',
        'PAYMENT_INIT_FAILED',
        'STOCK_DEFICIT',
        'MANUAL_REVIEW'
    )),
    status TEXT NOT NULL DEFAULT 'OPEN' CHECK (status IN ('OPEN', 'RESOLVED')),
    blocking BOOLEAN NOT NULL DEFAULT TRUE,
    provider_payment_id TEXT,
    summary TEXT NOT NULL CHECK (btrim(summary) <> ''),
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    resolved_by UUID REFERENCES users(id) ON DELETE SET NULL,
    resolution_note TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    resolved_at TIMESTAMPTZ,
    CONSTRAINT chk_order_incidents_resolved_consistency CHECK (
        (status = 'OPEN' AND resolved_at IS NULL)
        OR (status = 'RESOLVED' AND resolved_at IS NOT NULL)
    )
);

CREATE INDEX idx_order_incidents_order_status
    ON order_incidents (order_id, status, created_at DESC);

-- COM-03 / DAT-03: Idempotency keys for POST /api/v1/checkout/confirm
CREATE TABLE confirmation_keys (
    id UUID PRIMARY KEY,
    customer_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    idempotency_key TEXT NOT NULL CHECK (btrim(idempotency_key) <> ''),
    request_hash CHAR(64) NOT NULL CHECK (request_hash ~ '^[0-9a-f]{64}$'),
    order_id UUID NOT NULL REFERENCES orders(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_confirmation_keys_customer_key UNIQUE (customer_id, idempotency_key)
);

-- Close the 1:1 link prepared in Onda 3 (0003_inventory_operations_and_reservations.sql)
ALTER TABLE stock_reservations
    ADD CONSTRAINT fk_stock_reservations_order
    FOREIGN KEY (order_id) REFERENCES orders(id) ON DELETE RESTRICT;

-- COM-06 / COM-07 / COM-08 / DAT-01 / DAT-02: Payments context
CREATE TYPE payment_intent_status AS ENUM (
    'PENDING_INIT',
    'READY',
    'APPROVED',
    'CANCELLED',
    'FAILED_INIT'
);

CREATE TYPE payment_attempt_status AS ENUM (
    'CREATED',
    'PENDING',
    'APPROVED',
    'REJECTED',
    'CANCELLED',
    'UNKNOWN'
);

CREATE TYPE payment_effect_type AS ENUM (
    'APPLIED_TO_ORDER',
    'LATE_PAYMENT_EXCEPTION',
    'DUPLICATE_PAYMENT_EXCEPTION',
    'MISMATCH_REJECTED'
);

CREATE TYPE payment_inbox_status AS ENUM (
    'RECEIVED',
    'PROCESSED',
    'FAILED'
);

-- Durable payment intent created atomically inside ConfirmCheckout local ACID transaction
CREATE TABLE payment_intents (
    id UUID PRIMARY KEY,
    order_id UUID NOT NULL UNIQUE REFERENCES orders(id) ON DELETE RESTRICT,
    customer_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    provider_code TEXT NOT NULL DEFAULT 'MERCADO_PAGO' CHECK (btrim(provider_code) <> ''),
    provider_mode TEXT NOT NULL DEFAULT 'orders' CHECK (provider_mode IN ('orders', 'preferences')),
    currency CHAR(3) NOT NULL DEFAULT 'BRL' CHECK (currency = 'BRL'),
    expected_amount NUMERIC(14,2) NOT NULL CHECK (expected_amount > 0),
    status payment_intent_status NOT NULL DEFAULT 'PENDING_INIT',
    active_attempt_id UUID,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_payment_intents_status_updated
    ON payment_intents (status, updated_at DESC);

CREATE TABLE payment_attempts (
    id UUID PRIMARY KEY,
    payment_intent_id UUID NOT NULL REFERENCES payment_intents(id) ON DELETE RESTRICT,
    order_id UUID NOT NULL REFERENCES orders(id) ON DELETE RESTRICT,
    attempt_number INTEGER NOT NULL CHECK (attempt_number >= 1),
    idempotency_key TEXT NOT NULL UNIQUE CHECK (btrim(idempotency_key) <> ''),
    provider_code TEXT NOT NULL CHECK (btrim(provider_code) <> ''),
    provider_mode TEXT NOT NULL CHECK (provider_mode IN ('orders', 'preferences')),
    provider_reference TEXT,
    provider_payment_id TEXT,
    checkout_url TEXT,
    status payment_attempt_status NOT NULL DEFAULT 'CREATED',
    provider_status TEXT,
    provider_status_detail TEXT,
    last_error TEXT,
    expires_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_payment_attempts_intent_number UNIQUE (payment_intent_id, attempt_number)
);

CREATE INDEX idx_payment_attempts_order
    ON payment_attempts (order_id, created_at DESC);

CREATE INDEX idx_payment_attempts_provider_ref
    ON payment_attempts (provider_reference)
    WHERE provider_reference IS NOT NULL;

ALTER TABLE payment_intents
    ADD CONSTRAINT fk_payment_intents_active_attempt
    FOREIGN KEY (active_attempt_id) REFERENCES payment_attempts(id) ON DELETE SET NULL;

-- Durable webhook inbox persisted BEFORE returning 200 OK to Mercado Pago (COM-07 / DAT-02)
CREATE TABLE payment_inbox (
    id UUID PRIMARY KEY,
    provider_code TEXT NOT NULL DEFAULT 'MERCADO_PAGO' CHECK (btrim(provider_code) <> ''),
    dedup_key TEXT NOT NULL UNIQUE CHECK (btrim(dedup_key) <> ''),
    x_request_id TEXT,
    event_type TEXT NOT NULL CHECK (btrim(event_type) <> ''),
    provider_resource_id TEXT NOT NULL CHECK (btrim(provider_resource_id) <> ''),
    signature_verified BOOLEAN NOT NULL DEFAULT FALSE CHECK (signature_verified = TRUE),
    payload JSONB NOT NULL,
    status payment_inbox_status NOT NULL DEFAULT 'RECEIVED',
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_error TEXT,
    processed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT chk_payment_inbox_processed_timestamp CHECK (
        (status = 'PROCESSED' AND processed_at IS NOT NULL)
        OR (status <> 'PROCESSED' AND processed_at IS NULL)
    )
);

CREATE INDEX idx_payment_inbox_due
    ON payment_inbox (status, next_attempt_at)
    WHERE status IN ('RECEIVED', 'FAILED');

-- Guarantees at most ONE approved payment is applied to an order, and idempotency per provider payment ID (COM-07)
CREATE TABLE payment_effects (
    id UUID PRIMARY KEY,
    order_id UUID NOT NULL REFERENCES orders(id) ON DELETE RESTRICT,
    provider_code TEXT NOT NULL CHECK (btrim(provider_code) <> ''),
    provider_payment_id TEXT NOT NULL CHECK (btrim(provider_payment_id) <> ''),
    effect_type payment_effect_type NOT NULL,
    currency CHAR(3) NOT NULL CHECK (btrim(currency) <> ''),
    amount NUMERIC(14,2) NOT NULL CHECK (amount >= 0),
    provider_status TEXT NOT NULL CHECK (btrim(provider_status) <> ''),
    provider_status_detail TEXT,
    inbox_id UUID REFERENCES payment_inbox(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_payment_effects_provider_payment UNIQUE (provider_code, provider_payment_id)
);

CREATE UNIQUE INDEX uq_payment_effects_single_applied_order
    ON payment_effects (order_id)
    WHERE effect_type = 'APPLIED_TO_ORDER';

CREATE INDEX idx_payment_effects_order
    ON payment_effects (order_id, created_at DESC);
