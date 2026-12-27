-- Older snapshots have no type until the next order import.
ALTER TABLE afdian_orders ADD COLUMN product_type INTEGER;
