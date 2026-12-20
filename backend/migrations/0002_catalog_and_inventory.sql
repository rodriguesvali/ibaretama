-- Onda 2 (Catalogo & Estoque inicial): Catalog + Inventory base schema (DAT-01 / DAT-02 / DOM-01..09)

CREATE TYPE product_modality AS ENUM ('STANDARD', 'UNIQUE', 'KIT');
CREATE TYPE product_status AS ENUM ('DRAFT', 'ACTIVE', 'INACTIVE', 'ARCHIVED');
CREATE TYPE tri_state_flag AS ENUM ('YES', 'NO', 'UNKNOWN');
CREATE TYPE image_representation_kind AS ENUM ('REAL', 'REPRESENTATIVE');
CREATE TYPE stand_status AS ENUM ('DRAFT', 'PUBLISHED', 'SUSPENDED', 'CLOSED');
CREATE TYPE inventory_movement_type AS ENUM (
    'INITIAL_ENTRY',
    'RESTOCK',
    'RESERVE',
    'RELEASE',
    'SALE',
    'SHIPMENT',
    'LOSS',
    'RETURN',
    'ADJUSTMENT_IN',
    'ADJUSTMENT_OUT',
    'QUARANTINE_OUT',
    'QUARANTINE_IN'
);

-- DOM-02: Manual botanical taxonomy (progressive registration with normalized deduplication)
CREATE TABLE families (
    id UUID PRIMARY KEY,
    name TEXT NOT NULL CHECK (btrim(name) <> ''),
    normalized_name TEXT NOT NULL UNIQUE CHECK (btrim(normalized_name) <> ''),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE genera (
    id UUID PRIMARY KEY,
    family_id UUID NOT NULL REFERENCES families(id) ON DELETE RESTRICT,
    name TEXT NOT NULL CHECK (btrim(name) <> ''),
    normalized_name TEXT NOT NULL CHECK (btrim(normalized_name) <> ''),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_genera_family_normalized UNIQUE (family_id, normalized_name)
);

CREATE INDEX idx_genera_family_id ON genera (family_id);

CREATE TABLE species (
    id UUID PRIMARY KEY,
    genus_id UUID NOT NULL REFERENCES genera(id) ON DELETE RESTRICT,
    name TEXT NOT NULL CHECK (btrim(name) <> ''),
    normalized_name TEXT NOT NULL CHECK (btrim(normalized_name) <> ''),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_species_genus_normalized UNIQUE (genus_id, normalized_name)
);

CREATE INDEX idx_species_genus_id ON species (genus_id);

-- DOM-01 / DOM-02 / DOM-09: Product aggregate root
CREATE TABLE products (
    id UUID PRIMARY KEY,
    sku TEXT NOT NULL UNIQUE CHECK (btrim(sku) <> ''),
    slug TEXT NOT NULL UNIQUE CHECK (btrim(slug) <> ''),
    commercial_name TEXT NOT NULL CHECK (btrim(commercial_name) <> ''),
    description TEXT NOT NULL DEFAULT '',
    modality product_modality NOT NULL,
    status product_status NOT NULL DEFAULT 'DRAFT',
    has_ever_been_activated BOOLEAN NOT NULL DEFAULT FALSE,

    -- Botanical references (DOM-02; NULL for KIT or incomplete DRAFT)
    family_id UUID REFERENCES families(id) ON DELETE RESTRICT,
    genus_id UUID REFERENCES genera(id) ON DELETE RESTRICT,
    species_id UUID REFERENCES species(id) ON DELETE RESTRICT,
    cultivar TEXT,
    hybrid TEXT,

    -- Descriptive & cultivation attributes (DOM-02; color intentionally excluded)
    variegation tri_state_flag NOT NULL DEFAULT 'UNKNOWN',
    cristation tri_state_flag NOT NULL DEFAULT 'UNKNOWN',
    light_care TEXT,
    watering_care TEXT,

    -- Commercial pricing in BRL (DOM-09 / ADR-024 / TEC-25)
    price_regular NUMERIC(14,2) CHECK (price_regular IS NULL OR price_regular > 0),
    price_promo NUMERIC(14,2) CHECK (price_promo IS NULL OR price_promo > 0),
    promo_starts_at TIMESTAMPTZ,
    promo_ends_at TIMESTAMPTZ,
    cost_price NUMERIC(14,2) CHECK (cost_price IS NULL OR cost_price >= 0),

    -- Packaging / logistics dimensions for bare-root plant (DOM-02 / LOG-02)
    weight_grams INTEGER CHECK (weight_grams IS NULL OR weight_grams > 0),
    length_cm NUMERIC(8,2) CHECK (length_cm IS NULL OR length_cm > 0),
    width_cm NUMERIC(8,2) CHECK (width_cm IS NULL OR width_cm > 0),
    height_cm NUMERIC(8,2) CHECK (height_cm IS NULL OR height_cm > 0),

    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),

    CONSTRAINT chk_products_promo_lower_than_regular
        CHECK (price_promo IS NULL OR (price_regular IS NOT NULL AND price_promo < price_regular)),
    CONSTRAINT chk_products_promo_window_valid
        CHECK (promo_starts_at IS NULL OR promo_ends_at IS NULL OR promo_starts_at < promo_ends_at),
    CONSTRAINT chk_products_non_draft_must_be_marked_activated
        CHECK (status = 'DRAFT' OR has_ever_been_activated = TRUE)
);

CREATE INDEX idx_products_status_created ON products (status, created_at DESC, id);
CREATE INDEX idx_products_taxonomy ON products (family_id, genus_id, species_id);
CREATE INDEX idx_products_modality ON products (modality);

-- DOM-03: 1 to 6 product photos, primary flag, real vs representative
CREATE TABLE product_images (
    id UUID PRIMARY KEY,
    product_id UUID NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    storage_key UUID NOT NULL UNIQUE,
    position INTEGER NOT NULL CHECK (position >= 0 AND position < 6),
    is_primary BOOLEAN NOT NULL DEFAULT FALSE,
    representation_kind image_representation_kind NOT NULL,
    alt_text TEXT NOT NULL DEFAULT '',
    width_px INTEGER NOT NULL CHECK (width_px > 0),
    height_px INTEGER NOT NULL CHECK (height_px > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_product_images_product_position ON product_images (product_id, position);

CREATE UNIQUE INDEX uq_product_images_single_primary
    ON product_images (product_id)
    WHERE is_primary = TRUE;

-- DOM-04: Fixed kit composition (no self-reference, no duplicate component)
CREATE TABLE kit_components (
    kit_id UUID NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    component_id UUID NOT NULL REFERENCES products(id) ON DELETE RESTRICT,
    quantity INTEGER NOT NULL CHECK (quantity > 0),
    PRIMARY KEY (kit_id, component_id),
    CONSTRAINT chk_kit_components_no_self_reference CHECK (kit_id <> component_id)
);

CREATE INDEX idx_kit_components_component_id ON kit_components (component_id);

-- DOM-05 / DOM-06: Virtual stands and N:N manual ordering
CREATE TABLE stands (
    id UUID PRIMARY KEY,
    title TEXT NOT NULL CHECK (btrim(title) <> ''),
    description TEXT NOT NULL DEFAULT '',
    slug TEXT NOT NULL UNIQUE CHECK (btrim(slug) <> ''),
    status stand_status NOT NULL DEFAULT 'DRAFT',
    has_ever_been_published BOOLEAN NOT NULL DEFAULT FALSE,
    cover_storage_key UUID,
    youtube_url TEXT,
    published_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT chk_stands_non_draft_must_be_marked_published
        CHECK (status = 'DRAFT' OR has_ever_been_published = TRUE)
);

CREATE INDEX idx_stands_status_published ON stands (status, published_at DESC NULLS LAST, id);

CREATE TABLE stand_items (
    stand_id UUID NOT NULL REFERENCES stands(id) ON DELETE CASCADE,
    product_id UUID NOT NULL REFERENCES products(id) ON DELETE RESTRICT,
    position INTEGER NOT NULL CHECK (position >= 0),
    PRIMARY KEY (stand_id, product_id)
);

CREATE INDEX idx_stand_items_stand_position ON stand_items (stand_id, position);

-- DOM-07 / LOG-06 / DAT-02: Centralized materialized stock balances per single SKU (no Event Sourcing)
CREATE TABLE inventories (
    product_id UUID PRIMARY KEY REFERENCES products(id) ON DELETE RESTRICT,
    physical_qty INTEGER NOT NULL DEFAULT 0 CHECK (physical_qty >= 0),
    reserved_qty INTEGER NOT NULL DEFAULT 0 CHECK (reserved_qty >= 0),
    sold_qty INTEGER NOT NULL DEFAULT 0 CHECK (sold_qty >= 0),
    reserved_deficit_qty INTEGER NOT NULL DEFAULT 0 CHECK (reserved_deficit_qty >= 0),
    sold_deficit_qty INTEGER NOT NULL DEFAULT 0 CHECK (sold_deficit_qty >= 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT chk_inventories_commitments_within_physical
        CHECK (physical_qty >= reserved_qty + sold_qty)
);

CREATE TABLE inventory_movements (
    id UUID PRIMARY KEY,
    product_id UUID NOT NULL REFERENCES products(id) ON DELETE RESTRICT,
    movement_type inventory_movement_type NOT NULL,
    quantity INTEGER NOT NULL CHECK (quantity > 0),
    physical_before INTEGER NOT NULL CHECK (physical_before >= 0),
    physical_after INTEGER NOT NULL CHECK (physical_after >= 0),
    reserved_before INTEGER NOT NULL CHECK (reserved_before >= 0),
    reserved_after INTEGER NOT NULL CHECK (reserved_after >= 0),
    sold_before INTEGER NOT NULL CHECK (sold_before >= 0),
    sold_after INTEGER NOT NULL CHECK (sold_after >= 0),
    actor_type TEXT NOT NULL CHECK (actor_type IN ('USER', 'SYSTEM')),
    actor_id UUID,
    reason TEXT NOT NULL CHECK (btrim(reason) <> ''),
    reference_id UUID,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT chk_inventory_movements_user_actor_requires_id
        CHECK (actor_type = 'SYSTEM' OR actor_id IS NOT NULL)
);

CREATE INDEX idx_inventory_movements_product_created
    ON inventory_movements (product_id, created_at DESC, id);
