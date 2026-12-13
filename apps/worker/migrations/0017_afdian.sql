-- Analytics mirror: an imported order never constitutes an entitlement.
CREATE TABLE afdian_orders (
  order_no TEXT PRIMARY KEY, buyer_id TEXT NOT NULL, plan_id TEXT NOT NULL,
  payment_status INTEGER NOT NULL, amount_cents INTEGER NOT NULL,
  created_at INTEGER, buyer_name TEXT NOT NULL, title TEXT NOT NULL, remark TEXT NOT NULL,
  show_cents INTEGER, discount_cents INTEGER, redeemed INTEGER NOT NULL,
  skus TEXT NOT NULL, matches TEXT NOT NULL, synced_at INTEGER NOT NULL
);
CREATE INDEX afdian_buyer_orders ON afdian_orders(buyer_id,created_at);
CREATE INDEX afdian_plan_orders ON afdian_orders(plan_id);
CREATE TABLE afdian_sponsors (
  buyer_id TEXT PRIMARY KEY, name TEXT NOT NULL, avatar TEXT NOT NULL, nominal_cents INTEGER,
  first_pay INTEGER, last_pay INTEGER, current_plan TEXT NOT NULL, plans TEXT NOT NULL, synced_at INTEGER NOT NULL
);
CREATE TABLE afdian_plans (
  plan_id TEXT PRIMARY KEY, name TEXT NOT NULL, description TEXT NOT NULL,
  price_cents INTEGER, skus TEXT NOT NULL, synced_at INTEGER NOT NULL
);
CREATE TABLE afdian_tasks (
  kind TEXT PRIMARY KEY, state TEXT NOT NULL DEFAULT 'idle', cursor TEXT NOT NULL DEFAULT '',
  processed INTEGER NOT NULL DEFAULT 0, skipped INTEGER NOT NULL DEFAULT 0,
  total INTEGER, updated_at INTEGER, error TEXT NOT NULL DEFAULT '',
  lease TEXT, lease_until INTEGER NOT NULL DEFAULT 0
);
INSERT INTO afdian_tasks(kind) VALUES ('orders'),('sponsors'),('missing'),('plans');
CREATE TABLE afdian_settings (id INTEGER PRIMARY KEY CHECK(id=1), auto_sync INTEGER NOT NULL, last_auto INTEGER NOT NULL DEFAULT 0);
INSERT INTO afdian_settings(id,auto_sync) VALUES(1,1);
CREATE TABLE buyer_notes (buyer_id TEXT PRIMARY KEY, note TEXT NOT NULL);
CREATE TABLE support_replies(id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, content TEXT NOT NULL);
CREATE TABLE support_messages (
  id TEXT PRIMARY KEY, buyer_id TEXT NOT NULL, order_no TEXT, content TEXT NOT NULL,
  created_at INTEGER NOT NULL, state TEXT NOT NULL, error TEXT
);
CREATE INDEX support_history ON support_messages(buyer_id,created_at);

-- One row per order. Preserve local insertion times separately from provider creation times.
CREATE VIEW sales_orders AS
 SELECT a.order_no,a.buyer_id,a.plan_id,a.payment_status,a.amount_cents,a.created_at,
   coalesce(a.created_at,p.recorded_at,a.synced_at) AS sale_at,coalesce(p.recorded_at,a.synced_at) recorded_at,
   a.synced_at updated_at,a.buyer_name,a.title,a.remark,a.show_cents,a.discount_cents,a.redeemed,a.skus,a.matches
 FROM afdian_orders a LEFT JOIN purchases p USING(order_no)
 UNION ALL
 SELECT p.order_no,lower(p.buyer_id),p.plan_id,p.payment_status,p.amount_cents,NULL,
   coalesce(p.recorded_at,p.updated_at),p.recorded_at,p.updated_at,'','','',NULL,NULL,0,'[]','[]'
 FROM purchases p WHERE NOT EXISTS(SELECT 1 FROM afdian_orders a WHERE a.order_no=p.order_no);

CREATE VIEW sale_products AS
 SELECT order_no,product_id,product_name,edition,license_id,device_id,state,flagged FROM entitlements
 UNION ALL
 SELECT a.order_no,json_extract(m.value,'$.id'),json_extract(m.value,'$.name'),json_extract(m.value,'$.edition'),NULL,NULL,NULL,0
 FROM afdian_orders a JOIN json_each(a.matches) m
 WHERE NOT EXISTS(SELECT 1 FROM entitlements e WHERE e.order_no=a.order_no AND e.product_id=json_extract(m.value,'$.id'));
