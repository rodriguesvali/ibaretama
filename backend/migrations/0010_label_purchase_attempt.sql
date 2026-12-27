-- LOG-04: Claim the purchase before contacting the provider.
ALTER TABLE shipments ADD COLUMN label_purchase_started_at TIMESTAMPTZ;

-- Legacy carts may already have been charged. Only reconciliation can resolve them.
UPDATE shipments
SET label_purchase_started_at = updated_at
WHERE provider_cart_id IS NOT NULL;
