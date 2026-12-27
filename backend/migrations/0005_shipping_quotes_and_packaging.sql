-- Onda 4B (Frete, Empacotamento e Cotacao): Shipping quotes, versioned box profiles, positive eligibility, and CheckoutQuote (LOG-01 / LOG-02 / LOG-03 / COM-03 / DAT-01)

CREATE TABLE box_profiles (
    id UUID PRIMARY KEY,
    code TEXT NOT NULL UNIQUE CHECK (btrim(code) <> ''),
    name TEXT NOT NULL CHECK (btrim(name) <> ''),
    rule_version INTEGER NOT NULL DEFAULT 1 CHECK (rule_version >= 1),

    -- Inner usable dimensions in cm (LOG-02)
    inner_length_cm NUMERIC(8,2) NOT NULL CHECK (inner_length_cm > 0),
    inner_width_cm NUMERIC(8,2) NOT NULL CHECK (inner_width_cm > 0),
    inner_height_cm NUMERIC(8,2) NOT NULL CHECK (inner_height_cm > 0),

    -- Outer shipping box dimensions sent to carrier API in cm (LOG-02)
    outer_length_cm NUMERIC(8,2) NOT NULL CHECK (outer_length_cm >= inner_length_cm),
    outer_width_cm NUMERIC(8,2) NOT NULL CHECK (outer_width_cm >= inner_width_cm),
    outer_height_cm NUMERIC(8,2) NOT NULL CHECK (outer_height_cm >= inner_height_cm),

    -- Weight & conservative packing parameters (grams / percent)
    tare_grams INTEGER NOT NULL CHECK (tare_grams > 0),
    max_gross_weight_grams INTEGER NOT NULL CHECK (max_gross_weight_grams > tare_grams),
    protection_margin_grams INTEGER NOT NULL DEFAULT 30 CHECK (protection_margin_grams >= 0),
    fill_factor_percent INTEGER NOT NULL DEFAULT 75 CHECK (fill_factor_percent BETWEEN 30 AND 95),

    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_box_profiles_active ON box_profiles (is_active, rule_version);

-- Initial conservative bare-root box profiles (subject to physical validation by store manager in FIN-04).
INSERT INTO box_profiles (
    id, code, name, rule_version,
    inner_length_cm, inner_width_cm, inner_height_cm,
    outer_length_cm, outer_width_cm, outer_height_cm,
    tare_grams, max_gross_weight_grams, protection_margin_grams, fill_factor_percent, is_active
) VALUES
    (
        '00000000-0000-4000-8000-00000000b001',
        'BOX-P-V1',
        'Caixa Pequena Raiz Nua (P)',
        1,
        18.00, 14.00, 10.00,
        20.00, 16.00, 12.00,
        140, 1500, 25, 75, TRUE
    ),
    (
        '00000000-0000-4000-8000-00000000b002',
        'BOX-M-V1',
        'Caixa Media Raiz Nua (M)',
        1,
        26.00, 20.00, 14.00,
        28.00, 22.00, 16.00,
        240, 3500, 30, 75, TRUE
    ),
    (
        '00000000-0000-4000-8000-00000000b003',
        'BOX-G-V1',
        'Caixa Grande Raiz Nua (G)',
        1,
        36.00, 28.00, 20.00,
        38.00, 30.00, 22.00,
        380, 6000, 35, 75, TRUE
    );

-- LOG-01: Positive fail-closed eligibility allowlist for bare-root plant routes & carrier services.
-- Rules default to is_active=FALSE and cannot be activated without explicit bare_root_confirmed=TRUE.
CREATE TABLE shipping_eligibility_rules (
    id UUID PRIMARY KEY,
    provider_code TEXT NOT NULL CHECK (btrim(provider_code) <> ''),
    service_code TEXT NOT NULL CHECK (btrim(service_code) <> ''),
    service_name TEXT NOT NULL CHECK (btrim(service_name) <> ''),
    allowed_origin_state CHAR(2) NOT NULL CHECK (allowed_origin_state ~ '^[A-Z]{2}$'),
    allowed_destination_states TEXT[] NOT NULL CHECK (cardinality(allowed_destination_states) > 0),
    bare_root_confirmed BOOLEAN NOT NULL DEFAULT FALSE,
    max_transit_days INTEGER NOT NULL CHECK (max_transit_days > 0),
    is_active BOOLEAN NOT NULL DEFAULT FALSE,
    evidence_note TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),

    CONSTRAINT uq_shipping_eligibility_provider_service_origin
        UNIQUE (provider_code, service_code, allowed_origin_state),
    CONSTRAINT chk_shipping_eligibility_active_requires_bare_root
        CHECK (NOT is_active OR bare_root_confirmed = TRUE)
);

CREATE INDEX idx_shipping_eligibility_active
    ON shipping_eligibility_rules (provider_code, allowed_origin_state)
    WHERE is_active = TRUE;

-- LOG-03 / DAT-01: Persisted shipping quote (TTL capped at <= 10 minutes or provider minimum).
CREATE TABLE shipping_quotes (
    id UUID PRIMARY KEY,
    cart_id UUID REFERENCES carts(id) ON DELETE SET NULL,
    customer_id UUID REFERENCES users(id) ON DELETE SET NULL,
    origin_postal_code CHAR(8) NOT NULL CHECK (origin_postal_code ~ '^[0-9]{8}$'),
    destination_postal_code CHAR(8) NOT NULL CHECK (destination_postal_code ~ '^[0-9]{8}$'),
    destination_state CHAR(2) CHECK (destination_state IS NULL OR destination_state ~ '^[A-Z]{2}$'),
    box_profile_id UUID NOT NULL REFERENCES box_profiles(id) ON DELETE RESTRICT,
    packaging_rule_version INTEGER NOT NULL CHECK (packaging_rule_version >= 1),
    package_snapshot JSONB NOT NULL,
    options JSONB NOT NULL,
    provider_code TEXT NOT NULL CHECK (btrim(provider_code) <> ''),
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_shipping_quotes_cart_created
    ON shipping_quotes (cart_id, created_at DESC);

CREATE INDEX idx_shipping_quotes_expires_at
    ON shipping_quotes (expires_at);

-- COM-03 / DAT-01: Versioned commercial checkout offer bound by canonical SHA-256 quote_hash.
CREATE TABLE checkout_quotes (
    id UUID PRIMARY KEY,
    cart_id UUID NOT NULL REFERENCES carts(id) ON DELETE RESTRICT,
    cart_version BIGINT NOT NULL CHECK (cart_version >= 1),
    customer_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    address_id UUID NOT NULL REFERENCES addresses(id) ON DELETE RESTRICT,
    shipping_quote_id UUID NOT NULL REFERENCES shipping_quotes(id) ON DELETE RESTRICT,
    selected_service_code TEXT NOT NULL CHECK (btrim(selected_service_code) <> ''),
    selected_service_name TEXT NOT NULL CHECK (btrim(selected_service_name) <> ''),
    selected_carrier TEXT NOT NULL CHECK (btrim(selected_carrier) <> ''),
    estimated_delivery_days INTEGER NOT NULL CHECK (estimated_delivery_days > 0),
    currency CHAR(3) NOT NULL DEFAULT 'BRL' CHECK (currency = 'BRL'),
    items_subtotal NUMERIC(14,2) NOT NULL CHECK (items_subtotal > 0),
    shipping_amount NUMERIC(14,2) NOT NULL CHECK (shipping_amount >= 0),
    total_amount NUMERIC(14,2) NOT NULL CHECK (total_amount = items_subtotal + shipping_amount),
    quote_hash CHAR(64) NOT NULL CHECK (quote_hash ~ '^[0-9a-f]{64}$'),
    commercial_snapshot JSONB NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_checkout_quotes_customer_created
    ON checkout_quotes (customer_id, created_at DESC);

CREATE INDEX idx_checkout_quotes_cart_created
    ON checkout_quotes (cart_id, created_at DESC);

-- ADR-002 / Melhor Envio OAuth 2.0: Persistent server-side access/refresh tokens (30d / 45d).
-- Never returned by REST APIs or logged (ADR-025 / DAT-06).
CREATE TABLE shipping_provider_oauth_tokens (
    provider_code TEXT PRIMARY KEY CHECK (btrim(provider_code) <> ''),
    access_token TEXT NOT NULL CHECK (btrim(access_token) <> ''),
    refresh_token TEXT NOT NULL CHECK (btrim(refresh_token) <> ''),
    token_type TEXT NOT NULL DEFAULT 'Bearer' CHECK (btrim(token_type) <> ''),
    scopes TEXT NOT NULL DEFAULT '',
    expires_at TIMESTAMPTZ NOT NULL,
    refresh_expires_at TIMESTAMPTZ NOT NULL,
    updated_by UUID REFERENCES users(id) ON DELETE SET NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
