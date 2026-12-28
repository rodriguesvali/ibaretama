-- A resumed refund owns a new token. Older executions cannot change its result.
ALTER TABLE refund_requests ADD COLUMN execution_token UUID;

-- Creating the remote cart does not debit the wallet.
ALTER TABLE shipments ADD COLUMN label_cart_creation_claimed_at TIMESTAMPTZ;

-- With no saved cart, the previous application could only have started cart creation.
-- Keep the purchase marker on every existing remote cart, since it may have been debited.
UPDATE shipments
SET label_cart_creation_claimed_at = label_purchase_started_at,
    label_purchase_started_at = NULL
WHERE provider_cart_id IS NULL AND label_purchase_started_at IS NOT NULL;

UPDATE shipments
SET label_purchase_started_at = updated_at
WHERE provider_cart_id IS NOT NULL AND label_purchase_started_at IS NULL;
