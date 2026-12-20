-- Onda 4A (Carrinho e Merge): Checkout Cart aggregate persistence (COM-01 / COM-02 / DAT-01 / DAT-02)

CREATE TYPE cart_status AS ENUM ('ACTIVE', 'CONVERTED', 'EXPIRED');
CREATE TYPE cart_expire_reason AS ENUM ('INACTIVITY', 'MERGED');

CREATE TABLE carts (
    id UUID PRIMARY KEY,
    customer_id UUID REFERENCES users(id) ON DELETE RESTRICT,
    anonymous_token_hash CHAR(64)
        CHECK (anonymous_token_hash IS NULL OR anonymous_token_hash ~ '^[0-9a-f]{64}$'),
    status cart_status NOT NULL DEFAULT 'ACTIVE',
    expire_reason cart_expire_reason,
    version BIGINT NOT NULL DEFAULT 1 CHECK (version >= 1),
    last_activity_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    expires_at TIMESTAMPTZ NOT NULL,
    converted_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),

    CONSTRAINT chk_carts_active_requires_owner
        CHECK (status <> 'ACTIVE' OR customer_id IS NOT NULL OR anonymous_token_hash IS NOT NULL),
    CONSTRAINT chk_carts_exclusive_owner
        CHECK (NOT (customer_id IS NOT NULL AND anonymous_token_hash IS NOT NULL)),
    CONSTRAINT chk_carts_expire_reason_consistency
        CHECK (
            (status = 'EXPIRED' AND expire_reason IS NOT NULL)
            OR (status <> 'EXPIRED' AND expire_reason IS NULL)
        ),
    CONSTRAINT chk_carts_converted_timestamp
        CHECK (
            (status = 'CONVERTED' AND converted_at IS NOT NULL)
            OR (status <> 'CONVERTED' AND converted_at IS NULL)
        )
);

-- DAT-02 / COM-01 / COM-02: At most one ACTIVE cart per customer and per anonymous opaque token hash.
CREATE UNIQUE INDEX uq_carts_active_customer
    ON carts (customer_id)
    WHERE status = 'ACTIVE' AND customer_id IS NOT NULL;

CREATE UNIQUE INDEX uq_carts_active_anonymous_token
    ON carts (anonymous_token_hash)
    WHERE status = 'ACTIVE' AND anonymous_token_hash IS NOT NULL;

CREATE INDEX idx_carts_status_expires_at
    ON carts (status, expires_at);

CREATE TABLE cart_items (
    id UUID PRIMARY KEY,
    cart_id UUID NOT NULL REFERENCES carts(id) ON DELETE CASCADE,
    product_id UUID NOT NULL REFERENCES products(id) ON DELETE RESTRICT,
    quantity INTEGER NOT NULL CHECK (quantity > 0),

    -- COM-01: Offer snapshot seen by the customer on add or last explicit acceptance (never updated on read!)
    seen_unit_price NUMERIC(14,2) NOT NULL CHECK (seen_unit_price > 0),
    seen_promo_applied BOOLEAN NOT NULL DEFAULT FALSE,
    seen_promo_ends_at TIMESTAMPTZ,
    seen_kit_composition_hash TEXT,
    origin_stand_id UUID REFERENCES stands(id) ON DELETE SET NULL,

    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),

    CONSTRAINT uq_cart_items_cart_product UNIQUE (cart_id, product_id)
);

CREATE INDEX idx_cart_items_cart_created
    ON cart_items (cart_id, created_at ASC, id);
