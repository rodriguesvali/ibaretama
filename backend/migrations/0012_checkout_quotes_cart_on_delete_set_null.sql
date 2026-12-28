-- C7: Allow expired/abandoned carts to be purged cleanly after the 30d grace period
-- without failing on checkout_quotes FK ON DELETE RESTRICT (matching shipping_quotes.cart_id).
-- Orders retain their own immutable commercial snapshot and checkout_quote_id reference.
ALTER TABLE checkout_quotes
    ALTER COLUMN cart_id DROP NOT NULL;

ALTER TABLE checkout_quotes
    DROP CONSTRAINT checkout_quotes_cart_id_fkey;

ALTER TABLE checkout_quotes
    ADD CONSTRAINT checkout_quotes_cart_id_fkey
        FOREIGN KEY (cart_id) REFERENCES carts(id) ON DELETE SET NULL;
