-- H5: PostgreSQL performance index tuning (DAT-07 / DAT-02).
-- Adds missing composite/partial indexes for active hot queries and drops 3 strictly redundant
-- indexes that are exact prefixes of existing UNIQUE constraints.

-- 1. Open blocking stock incidents by order (queried in /admin/orders and every dispatch gate)
CREATE INDEX idx_stock_incidents_open_blocking_order
    ON stock_incidents (order_id)
    WHERE status = 'OPEN'::stock_incident_status
      AND blocking = TRUE
      AND order_id IS NOT NULL;

-- 2. Orders listing without status filter + align DESC tie-breaker for customer orders
CREATE INDEX idx_orders_created_desc
    ON orders (created_at DESC, id DESC);

DROP INDEX IF EXISTS idx_orders_customer_created;
CREATE INDEX idx_orders_customer_created
    ON orders (customer_id, created_at DESC, id DESC);

DROP INDEX IF EXISTS idx_orders_status_created;
CREATE INDEX idx_orders_status_created
    ON orders (status, created_at DESC, id DESC);

-- 3. Replace non-partial stock_reservations worker index with two focused partial indexes
DROP INDEX IF EXISTS idx_stock_reservations_worker_due;
CREATE INDEX idx_stock_reservations_active_expires
    ON stock_reservations (expires_at)
    WHERE status = 'ACTIVE'::reservation_status;
CREATE INDEX idx_stock_reservations_reconciling_due
    ON stock_reservations (next_reconcile_at ASC NULLS FIRST, created_at ASC)
    WHERE status = 'RECONCILING'::reservation_status;

-- 4. Partial indexes for cart expiration & purge workers
DROP INDEX IF EXISTS idx_carts_status_expires_at;
CREATE INDEX idx_carts_active_expires
    ON carts (expires_at)
    WHERE status = 'ACTIVE'::cart_status;
CREATE INDEX idx_carts_expired_updated
    ON carts (updated_at)
    WHERE status = 'EXPIRED'::cart_status;

-- 5. Align payment_inbox due polling index with ORDER BY next_attempt_at, created_at
DROP INDEX IF EXISTS idx_payment_inbox_due;
CREATE INDEX idx_payment_inbox_due
    ON payment_inbox (next_attempt_at ASC, created_at ASC)
    WHERE status IN ('RECEIVED'::payment_inbox_status, 'FAILED'::payment_inbox_status);

-- 6. Remove constant status column from partial worker indexes
DROP INDEX IF EXISTS idx_shipments_status_next_sync;
CREATE INDEX idx_shipments_next_sync_shipped
    ON shipments (next_tracking_sync_at ASC NULLS FIRST)
    WHERE status = 'SHIPPED'::shipment_status;

DROP INDEX IF EXISTS idx_email_outbox_due;
CREATE INDEX idx_email_outbox_due
    ON email_outbox (next_attempt_at ASC)
    WHERE status = 'PENDING'::email_outbox_status;

-- 7. Support / refund / outbox missing query indexes
CREATE INDEX idx_refund_requests_provider_payment
    ON refund_requests (provider_payment_id)
    WHERE provider_refund_id IS NOT NULL;

CREATE INDEX idx_support_tickets_customer_created
    ON support_tickets (customer_id, created_at DESC, id DESC);

CREATE INDEX idx_support_tickets_created_desc
    ON support_tickets (created_at DESC, id DESC);

CREATE INDEX idx_email_outbox_created_desc
    ON email_outbox (created_at DESC);

-- 8. Drop 3 strictly redundant indexes covered as leading prefixes of existing UNIQUE constraints
DROP INDEX IF EXISTS idx_order_items_order;
DROP INDEX IF EXISTS idx_genera_family_id;
DROP INDEX IF EXISTS idx_species_genus_id;
