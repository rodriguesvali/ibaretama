-- Onda 1 (Fundacao): Identity bounded context + transversal business_audit (DAT-01 / ADR-006 / ADR-017 / LOG-07)

CREATE TYPE user_role AS ENUM ('ADMIN', 'MANAGER', 'CUSTOMER');

CREATE TABLE users (
    id UUID PRIMARY KEY,
    role user_role NOT NULL DEFAULT 'CUSTOMER',
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    session_version BIGINT NOT NULL DEFAULT 1 CHECK (session_version >= 1),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE user_identities (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    issuer TEXT NOT NULL CHECK (btrim(issuer) <> ''),
    subject TEXT NOT NULL CHECK (btrim(subject) <> ''),
    email TEXT,
    email_verified BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_user_identities_issuer_subject UNIQUE (issuer, subject)
);

CREATE INDEX idx_user_identities_user_id ON user_identities (user_id);

CREATE TABLE customer_profiles (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL UNIQUE REFERENCES users(id) ON DELETE RESTRICT,
    full_name TEXT NOT NULL CHECK (btrim(full_name) <> ''),
    contact_email TEXT,
    phone TEXT,
    tax_id TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE addresses (
    id UUID PRIMARY KEY,
    customer_profile_id UUID NOT NULL REFERENCES customer_profiles(id) ON DELETE CASCADE,
    recipient_name TEXT NOT NULL CHECK (btrim(recipient_name) <> ''),
    postal_code CHAR(8) NOT NULL CHECK (postal_code ~ '^[0-9]{8}$'),
    street TEXT NOT NULL CHECK (btrim(street) <> ''),
    number TEXT NOT NULL CHECK (btrim(number) <> ''),
    complement TEXT,
    neighborhood TEXT NOT NULL CHECK (btrim(neighborhood) <> ''),
    city TEXT NOT NULL CHECK (btrim(city) <> ''),
    state CHAR(2) NOT NULL CHECK (state ~ '^[A-Z]{2}$'),
    is_default BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_addresses_customer_profile_id ON addresses (customer_profile_id);

CREATE UNIQUE INDEX uq_addresses_single_default_per_profile
    ON addresses (customer_profile_id)
    WHERE is_default = TRUE;

CREATE TABLE business_audit (
    id UUID PRIMARY KEY,
    actor_type TEXT NOT NULL CHECK (actor_type IN ('USER', 'SYSTEM')),
    actor_id UUID,
    operation TEXT NOT NULL CHECK (btrim(operation) <> ''),
    resource_type TEXT NOT NULL CHECK (btrim(resource_type) <> ''),
    resource_id TEXT NOT NULL CHECK (btrim(resource_id) <> ''),
    request_id TEXT,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    occurred_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT chk_business_audit_user_actor_requires_id
        CHECK (actor_type = 'SYSTEM' OR actor_id IS NOT NULL)
);

CREATE INDEX idx_business_audit_resource
    ON business_audit (resource_type, resource_id, occurred_at DESC);

CREATE INDEX idx_business_audit_occurred_at
    ON business_audit (occurred_at DESC);
