-- Onda 5C (Atendimento LOG-08, Notificacoes Seletivas Outbox e Financeiro Operacional LOG-09):
-- LOG-08 / LOG-09 / ADR-006 / ADR-014 / ADR-015 / DAT-01 / DAT-02

CREATE SEQUENCE support_ticket_protocol_seq START WITH 1 INCREMENT BY 1;

CREATE TYPE support_ticket_status AS ENUM (
    'OPEN',
    'IN_PROGRESS',
    'RESOLVED'
);

CREATE TABLE support_tickets (
    id UUID PRIMARY KEY,
    public_protocol TEXT NOT NULL UNIQUE CHECK (public_protocol ~ '^SUP-[0-9]{8,}$'),
    order_id UUID REFERENCES orders(id) ON DELETE RESTRICT,
    customer_id UUID REFERENCES users(id) ON DELETE RESTRICT,
    requester_email TEXT,
    category TEXT NOT NULL CHECK (category IN (
        'ADDRESS_CORRECTION',
        'DELIVERY_ISSUE',
        'STOCK_UNAVAILABILITY',
        'AGENCY_PICKUP',
        'CANCELLATION_RETURN',
        'ACCESS_ISSUE',
        'OTHER'
    )),
    subject TEXT NOT NULL CHECK (btrim(subject) <> ''),
    status support_ticket_status NOT NULL DEFAULT 'OPEN',
    assigned_to UUID REFERENCES users(id) ON DELETE SET NULL,
    resolution_summary TEXT,
    resolved_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT chk_support_tickets_owner_or_access CHECK (
        (customer_id IS NOT NULL)
        OR (category = 'ACCESS_ISSUE' AND requester_email IS NOT NULL AND btrim(requester_email) <> '')
    ),
    CONSTRAINT chk_support_tickets_resolved_timestamp CHECK (
        (status = 'RESOLVED' AND resolved_at IS NOT NULL)
        OR (status <> 'RESOLVED' AND resolved_at IS NULL)
    )
);

CREATE INDEX idx_support_tickets_order
    ON support_tickets (order_id, created_at DESC)
    WHERE order_id IS NOT NULL;

CREATE INDEX idx_support_tickets_status_created
    ON support_tickets (status, created_at DESC);

CREATE TABLE support_ticket_messages (
    id UUID PRIMARY KEY,
    ticket_id UUID NOT NULL REFERENCES support_tickets(id) ON DELETE CASCADE,
    actor_type TEXT NOT NULL CHECK (actor_type IN ('CUSTOMER', 'STAFF', 'SYSTEM')),
    actor_id UUID REFERENCES users(id) ON DELETE SET NULL,
    body TEXT NOT NULL CHECK (btrim(body) <> ''),
    evidence_reference TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_support_ticket_messages_ticket
    ON support_ticket_messages (ticket_id, created_at ASC, id);

-- LOG-08 / ADR-014: Selective email notifications ONLY for actionable customer pending items or legal obligations.
-- Explicitly forbids payment rejection, marketing, and routine status updates at the type level!
CREATE TYPE email_notification_trigger AS ENUM (
    'ADDRESS_CORRECTION_REQUIRED',
    'DELIVERY_INCIDENT_ACTION',
    'STOCK_UNAVAILABILITY_DECISION',
    'AGENCY_PICKUP_REQUIRED',
    'LEGAL_ORDER_CONFIRMATION'
);

CREATE TYPE email_outbox_status AS ENUM (
    'PENDING',
    'SENT',
    'FAILED_FINAL'
);

CREATE TABLE email_outbox (
    id UUID PRIMARY KEY,
    dedup_key TEXT NOT NULL UNIQUE CHECK (btrim(dedup_key) <> ''),
    order_id UUID REFERENCES orders(id) ON DELETE RESTRICT,
    ticket_id UUID REFERENCES support_tickets(id) ON DELETE SET NULL,
    trigger_type email_notification_trigger NOT NULL,
    recipient_email TEXT NOT NULL CHECK (btrim(recipient_email) <> ''),
    subject TEXT NOT NULL CHECK (btrim(subject) <> ''),
    body_text TEXT NOT NULL CHECK (btrim(body_text) <> ''),
    status email_outbox_status NOT NULL DEFAULT 'PENDING',
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    provider_message_id TEXT,
    last_error TEXT,
    sent_at TIMESTAMPTZ,
    last_resent_by UUID REFERENCES users(id) ON DELETE SET NULL,
    last_resent_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT chk_email_outbox_sent_timestamp CHECK (
        (status = 'SENT' AND sent_at IS NOT NULL)
        OR (status <> 'SENT' AND sent_at IS NULL)
    )
);

CREATE INDEX idx_email_outbox_due
    ON email_outbox (status, next_attempt_at)
    WHERE status = 'PENDING'::email_outbox_status;

CREATE INDEX idx_email_outbox_status_created
    ON email_outbox (status, created_at DESC);

-- LOG-09: Optional immutable cost snapshot on order_items (NULL = unknown cost; NEVER assumed zero!)
ALTER TABLE order_items
    ADD COLUMN unit_cost_snapshot NUMERIC(14,2)
    CHECK (unit_cost_snapshot IS NULL OR unit_cost_snapshot >= 0);

-- LOG-09: Operational financial ledger per order (gateway fees, receivables vs confirmed settlement, daily reconciliation)
CREATE TABLE financial_order_entries (
    order_id UUID PRIMARY KEY REFERENCES orders(id) ON DELETE RESTRICT,
    gateway_fee_amount NUMERIC(14,2) NOT NULL DEFAULT 0 CHECK (gateway_fee_amount >= 0),
    gateway_fee_confirmed BOOLEAN NOT NULL DEFAULT FALSE,
    settlement_status TEXT NOT NULL DEFAULT 'RECEIVABLE' CHECK (
        settlement_status IN ('RECEIVABLE', 'CONFIRMED_SETTLED', 'RECONCILED')
    ),
    reconciliation_reference TEXT,
    notes TEXT NOT NULL DEFAULT '',
    reconciled_by UUID REFERENCES users(id) ON DELETE SET NULL,
    reconciled_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_financial_entries_settlement
    ON financial_order_entries (settlement_status, updated_at DESC);
