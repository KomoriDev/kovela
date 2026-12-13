ALTER TABLE purchases ADD COLUMN amount_cents INTEGER;
ALTER TABLE purchases ADD COLUMN recorded_at INTEGER;
UPDATE purchases SET recorded_at=updated_at;
CREATE INDEX purchase_dates ON purchases(payment_status,recorded_at);
ALTER TABLE entitlements ADD COLUMN note TEXT NOT NULL DEFAULT '';
ALTER TABLE entitlements ADD COLUMN flagged INTEGER NOT NULL DEFAULT 0;
ALTER TABLE entitlements ADD COLUMN first_issued INTEGER;
UPDATE entitlements SET first_issued=issued_at;
CREATE TABLE transfers (
 id INTEGER PRIMARY KEY, license_id TEXT NOT NULL REFERENCES entitlements(license_id), at INTEGER NOT NULL,
 old_device TEXT NOT NULL, new_device TEXT NOT NULL, reason TEXT NOT NULL
);
CREATE INDEX license_transfers ON transfers(license_id,id);
CREATE TABLE sweeps (id INTEGER PRIMARY KEY, ran_at INTEGER NOT NULL, pages INTEGER NOT NULL, seen INTEGER NOT NULL, backfilled INTEGER NOT NULL, error TEXT NOT NULL);
INSERT INTO sweeps(ran_at,pages,seen,backfilled,error) SELECT ran_at,pages,seen,backfilled,error FROM reconcile_runs;
CREATE TABLE guide_template (id INTEGER PRIMARY KEY CHECK(id=1), content TEXT NOT NULL);
CREATE TABLE vouchers (
 hash TEXT PRIMARY KEY, hint TEXT NOT NULL, batch TEXT NOT NULL, product TEXT NOT NULL, edition TEXT,
 created INTEGER NOT NULL, expires INTEGER NOT NULL, capacity INTEGER NOT NULL, disabled INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE redemptions (
 voucher TEXT NOT NULL REFERENCES vouchers(hash), device TEXT NOT NULL, at INTEGER NOT NULL,
 order_no TEXT NOT NULL UNIQUE, PRIMARY KEY(voucher,device)
);
CREATE INDEX outbox_license ON outbox(license_id);
CREATE TABLE order_events (
 id INTEGER PRIMARY KEY, order_no TEXT NOT NULL REFERENCES purchases(order_no),
 at INTEGER NOT NULL, event TEXT NOT NULL
);
CREATE INDEX order_events_by_order ON order_events(order_no,id);
INSERT INTO order_events(order_no,at,event)
 SELECT order_no,issued_at,product_name||' · 已签发' FROM entitlements WHERE issued_at IS NOT NULL;
