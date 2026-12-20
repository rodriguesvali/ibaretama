-- Onda 0 POC schema (isolated under backend/tests/poc_migrations/)
-- Validates PostgreSQL 18.7 constraints (DAT-02) and row-level locking concurrency (DOM-07/08).

CREATE TABLE poc_inventories (
    product_id UUID PRIMARY KEY,
    sku TEXT NOT NULL UNIQUE,
    physical_qty INTEGER NOT NULL CHECK (physical_qty >= 0),
    reserved_qty INTEGER NOT NULL CHECK (reserved_qty >= 0),
    sold_qty INTEGER NOT NULL CHECK (sold_qty >= 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT chk_poc_inventory_commitments_within_physical
        CHECK (physical_qty >= reserved_qty + sold_qty)
);

CREATE TABLE poc_stock_reservations (
    id UUID PRIMARY KEY,
    product_id UUID NOT NULL REFERENCES poc_inventories(product_id) ON DELETE RESTRICT,
    customer_id UUID NOT NULL,
    quantity INTEGER NOT NULL CHECK (quantity > 0),
    status TEXT NOT NULL CHECK (status IN ('ACTIVE', 'RECONCILING', 'CONSUMED', 'EXPIRED', 'CANCELLED')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- DOM-08 / DAT-02: at most one non-finalized reservation (ACTIVE or RECONCILING) per customer.
CREATE UNIQUE INDEX uq_poc_reservations_open_customer
    ON poc_stock_reservations (customer_id)
    WHERE status IN ('ACTIVE', 'RECONCILING');

CREATE TABLE poc_inventory_movements (
    id UUID PRIMARY KEY,
    product_id UUID NOT NULL REFERENCES poc_inventories(product_id) ON DELETE RESTRICT,
    reservation_id UUID REFERENCES poc_stock_reservations(id) ON DELETE RESTRICT,
    movement_type TEXT NOT NULL CHECK (movement_type IN ('INITIAL_ENTRY', 'RESERVE', 'RELEASE', 'SALE', 'SHIPMENT')),
    quantity INTEGER NOT NULL CHECK (quantity > 0),
    physical_before INTEGER NOT NULL CHECK (physical_before >= 0),
    physical_after INTEGER NOT NULL CHECK (physical_after >= 0),
    reserved_before INTEGER NOT NULL CHECK (reserved_before >= 0),
    reserved_after INTEGER NOT NULL CHECK (reserved_after >= 0),
    sold_before INTEGER NOT NULL CHECK (sold_before >= 0),
    sold_after INTEGER NOT NULL CHECK (sold_after >= 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
