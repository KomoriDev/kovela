CREATE TABLE astrobox_plans (
  plan_id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  sku_ids TEXT NOT NULL
);

-- Keep the signed body only while delivery is pending. Retain receipts to deduplicate retries.
CREATE TABLE astrobox_deliveries (
  order_no TEXT PRIMARY KEY,
  plan_id TEXT NOT NULL,
  title TEXT NOT NULL,
  payload TEXT,
  received_at INTEGER NOT NULL DEFAULT (unixepoch()),
  attempts INTEGER NOT NULL DEFAULT 0,
  next_attempt INTEGER NOT NULL DEFAULT (unixepoch()),
  sent_at INTEGER,
  last_error TEXT
);
CREATE INDEX astrobox_due ON astrobox_deliveries(next_attempt) WHERE payload IS NOT NULL;
CREATE INDEX astrobox_recent ON astrobox_deliveries(received_at DESC);
