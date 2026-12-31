import type AfdianService from "@kovela/afdian";
import { AfdianError, type AfdianOrder } from "@kovela/afdian";
import type { ProductConfig } from "@kovela/protocol";
import { HttpError } from "./http";
import { sponsorAvatarSource } from "./sponsors";

type Mapping = { id: string; name: string; edition: string | null };
type Identify = (order: AfdianOrder) => Mapping[];
type Task = {
  kind: string;
  cursor: string;
  processed: number;
  total: number | null;
  lease: string;
};
const kinds = ["missing", "orders", "sponsors", "plans"];
// Membership orders have no purchases row. Include the reporting mirror itself,
// but don't re-query known app, relay, custom or redeemed orders for badge data.
function missingOrders(automatic: boolean) {
  return `SELECT p.order_no FROM purchases p LEFT JOIN afdian_orders a USING(order_no)
    WHERE p.payment_status=2 AND p.order_no NOT LIKE '%:%' AND (p.amount_cents IS NULL OR a.created_at IS NULL)
    ${automatic ? "AND (p.amount_cents IS NULL OR a.synced_at IS NULL OR a.synced_at<unixepoch()-86400)" : ""}
    UNION
    SELECT a.order_no FROM afdian_orders a
    WHERE a.payment_status=2 AND a.amount_cents>0 AND a.redeemed=0 AND a.plan_id<>'' AND a.matches='[]'
      AND (a.product_type IS NULL OR (a.product_type=0 AND a.member_months IS NULL))
      AND NOT EXISTS (SELECT 1 FROM astrobox_plans p WHERE p.plan_id=a.plan_id)
      ${automatic ? "AND a.synced_at<unixepoch()-86400" : ""}`;
}
const missing = missingOrders(false);
const scheduledMissing = missingOrders(true);

function clean(value: unknown, limit = 160) {
  if (typeof value !== "string") return "";
  return value.trim().slice(0, limit);
}
function cents(value: unknown) {
  if (typeof value !== "string" && typeof value !== "number") return null;
  if (!/^\d+(?:\.\d{1,2})?$/.test(String(value))) return null;
  const amount = Math.round(Number(value) * 100);
  return Number.isSafeInteger(amount) ? amount : null;
}
function timestamp(value: unknown) {
  const seconds = Number(value);
  return Number.isSafeInteger(seconds) && seconds > 0 && seconds < 1e10
    ? seconds
    : null;
}
function object(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === "object" && !Array.isArray(v);
}
function productType(value: unknown) {
  if (value === 0 || value === "0") return 0;
  if (value === 1 || value === "1") return 1;
  return null;
}
function skuList(input: unknown) {
  if (!Array.isArray(input)) return [];
  return input
    .filter(object)
    .map((s) => ({
      id: clean(s.sku_id),
      name: clean(s.name),
      price: cents(s.price),
      quantity:
        Number.isSafeInteger(Number(s.count)) && Number(s.count) > 0
          ? Number(s.count)
          : null,
      stock:
        s.stock != null && Number.isSafeInteger(Number(s.stock))
          ? Number(s.stock)
          : null,
    }))
    .filter((s) => s.id || s.name);
}
// Only query-order data belongs in the reporting mirror. Webhook signatures do not cover optional order fields.
export function orderSnapshot(
  db: D1Database,
  o: AfdianOrder,
  matches: Mapping[],
) {
  const amount = cents(o.total_amount);
  if (
    !/^\d{16,32}$/.test(o.out_trade_no) ||
    amount === null ||
    !/^([a-f0-9]{32})$/i.test(o.user_id)
  )
    return [];
  const buyer = o.user_id.toLowerCase();
  const months = typeof o.month === "string" ? Number(o.month) : o.month;
  return [
    db
      .prepare(
        `INSERT INTO afdian_orders(order_no,buyer_id,plan_id,payment_status,amount_cents,created_at,buyer_name,title,remark,show_cents,discount_cents,redeemed,skus,matches,product_type,member_months,synced_at)
 SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,unixepoch()
 WHERE NOT EXISTS (SELECT 1 FROM purchases WHERE order_no=?1 AND lower(buyer_id)<>?2)
 ON CONFLICT(order_no) DO UPDATE SET payment_status=excluded.payment_status,amount_cents=excluded.amount_cents,
 product_type=coalesce(excluded.product_type,product_type),
 member_months=coalesce(excluded.member_months,member_months),
 created_at=coalesce(excluded.created_at,created_at),buyer_name=coalesce(nullif(excluded.buyer_name,''),buyer_name),
 title=coalesce(nullif(excluded.title,''),title),remark=excluded.remark,show_cents=excluded.show_cents,discount_cents=excluded.discount_cents,
 redeemed=excluded.redeemed,skus=excluded.skus,matches=excluded.matches,synced_at=excluded.synced_at
 WHERE buyer_id=excluded.buyer_id`,
      )
      .bind(
        o.out_trade_no,
        buyer,
        o.plan_id,
        o.status,
        amount,
        timestamp(o.create_time),
        clean(o.user_name),
        clean(o.plan_title),
        clean(o.remark, 2000),
        cents(o.show_amount),
        cents(o.discount),
        Number(!!o.redeem_id),
        JSON.stringify(skuList(o.sku_detail)),
        JSON.stringify(matches),
        productType(o.product_type),
        months && Number.isSafeInteger(months) && months > 0 ? months : null,
      ),
  ];
}

function sponsorSnapshot(db: D1Database, row: Record<string, unknown>) {
  const u = row.user;
  if (
    !object(u) ||
    typeof u.user_id !== "string" ||
    !/^[a-f0-9]{32}$/i.test(u.user_id)
  )
    return [];
  const avatar = clean(u.avatar, 1024);
  const plans = (Array.isArray(row.sponsor_plans) ? row.sponsor_plans : []).filter(object);
  const current = row.current_plan;
  if (object(current) && current.plan_id) {
    const index = plans.findIndex(p => p.plan_id === current.plan_id);
    if (index === -1) plans.push(current);
    else plans[index] = { ...plans[index], ...current };
  }
  return [
    db
      .prepare(
        `INSERT OR REPLACE INTO afdian_sponsors(buyer_id,name,avatar,nominal_cents,first_pay,last_pay,current_plan,plans,synced_at,avatar_key)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,unixepoch(),
           CASE WHEN ?3<>'' THEN coalesce(
             (SELECT avatar_key FROM afdian_sponsors WHERE buyer_id=?1 AND avatar=?3),
             lower(hex(randomblob(16)))
           ) END)`,
      )
      .bind(
        u.user_id.toLowerCase(),
        clean(u.name),
        sponsorAvatarSource.test(avatar) ? avatar : "",
        cents(row.all_sum_amount),
        timestamp(row.first_pay_time ?? row.create_time),
        timestamp(row.last_pay_time),
        object(row.current_plan) ? clean(row.current_plan.name) : "",
        JSON.stringify(plans.map(p => ({
          id: clean(p.plan_id), name: clean(p.name),
          expires: timestamp(p.expire_time), permanent: Number(p.permanent) === 1,
        }))),
      ),
  ];
}

// Called only with the independent query-order result, never the unsigned webhook fields.
export async function syncMembership(db: D1Database, api: AfdianService, order: AfdianOrder) {
  if (productType(order.product_type) !== 0 || !order.plan_id || order.redeem_id || !cents(order.total_amount))
    return;
  const statements = orderSnapshot(db, order, []);
  if (!statements.length) return;
  await db.batch(statements);

  // A renewal extends the sponsor plan even when the buyer's profile is cached.
  const buyer = order.user_id.toLowerCase();
  try {
    const { list } = await api.sponsorPage(1, buyer);
    const profile = list.find(({ user }) => object(user) && clean(user.user_id).toLowerCase() === buyer);
    if (profile) await db.batch(sponsorSnapshot(db, profile));
  } catch (error) {
    if (!(error instanceof AfdianError)) throw error;
    // Keep the previous verified expiry until the next successful sponsor sync.
    console.warn("Afdian member profile unavailable", error.code);
  }
}

export async function storeOrders(
  db: D1Database,
  orders: AfdianOrder[],
  identify: Identify,
) {
  const statements = orders.flatMap((o) => orderSnapshot(db, o, identify(o)));
  if (!statements.length) return 0;
  // Fill missing amounts only. No updates to binding, activation, payment status or delivery queues.
  const ids = JSON.stringify(
    orders.filter((o) => o.status === 2).map((o) => o.out_trade_no),
  );
  const results = await db.batch([
    ...statements,
    db
      .prepare(
        `UPDATE purchases SET amount_cents=(SELECT amount_cents FROM afdian_orders a WHERE a.order_no=purchases.order_no AND a.buyer_id=lower(purchases.buyer_id) AND a.payment_status=2) WHERE amount_cents IS NULL AND payment_status=2 AND order_no IN (SELECT value FROM json_each(?))`,
      )
      .bind(ids),
  ]);
  return results.slice(0, -1).filter((r) => r.meta.changes > 0).length;
}

export async function startImport(
  db: D1Database,
  kind: string,
  resume = false,
) {
  if (!kinds.includes(kind) && kind !== "all")
    throw new HttpError(400, "SYNC_KIND", "请选择同步内容。");
  const requested = kind === "all" ? ["orders", "sponsors", "plans"] : [kind];
  const result = await db
    .prepare(
      `UPDATE afdian_tasks SET state='running',error='',updated_at=unixepoch(),lease=NULL,lease_until=0 ${resume ? "" : ",processed=0,skipped=0,cursor='',total=NULL"}
 WHERE kind IN (SELECT value FROM json_each(?)) AND state!='running' AND lease_until<=unixepoch()`,
    )
    .bind(JSON.stringify(requested))
    .run();
  if (!result.meta.changes)
    throw new HttpError(409, "SYNC_BUSY", "任务已在运行，请稍后刷新。");
}

export async function importStep(
  db: D1Database,
  api: AfdianService,
  products: ProductConfig[],
  identify: Identify,
) {
  const task = await db
    .prepare(
      `UPDATE afdian_tasks SET lease=?,lease_until=unixepoch()+90
       WHERE NOT EXISTS(SELECT 1 FROM afdian_tasks WHERE lease_until>unixepoch())
       AND kind=(SELECT kind FROM afdian_tasks WHERE state='running'
       ORDER BY CASE kind WHEN 'orders' THEN 1 WHEN 'missing' THEN 2 WHEN 'sponsors' THEN 3 ELSE 4 END LIMIT 1) RETURNING *`,
    )
    .bind(crypto.randomUUID())
    .first<Task>();
  if (!task) return;
  let cursor = task.cursor,
    total = task.total,
    read = 0,
    saved = 0,
    more = false;
  try {
    if (task.kind === "orders" || task.kind === "sponsors") {
      const page = Number(cursor || 1);
      if (task.kind === "orders") {
        const result = await api.orderPage(page);
        read = result.size;
        total = result.total;
        more = result.more;
        saved = await storeOrders(db, result.list, identify);
      } else {
        const result = await api.sponsorPage(page);
        read = result.size;
        total = result.total;
        more = result.more;
        const statements = result.list.flatMap((row) =>
          sponsorSnapshot(db, row),
        );
        if (statements.length) await db.batch(statements);
        saved = statements.length;
      }
      cursor = String(page + 1);
    } else if (task.kind === "missing") {
      // Persist the scan mode across batches. Manual scans also include recently queried records.
      const prefix = cursor.startsWith('auto:') ? 'auto:' : '';
      const selection = prefix ? scheduledMissing : missing;
      const lastOrder = cursor.slice(prefix.length);
      const rows = (
        await db
          .prepare(`SELECT order_no FROM (${selection}) WHERE order_no>? ORDER BY order_no LIMIT 11`)
          .bind(lastOrder)
          .all<{ order_no: string }>()
      ).results;
      if (!lastOrder)
        total = await db
          .prepare(`SELECT count(*) n FROM (${selection})`)
          .first<number>("n");
      const ids = rows.slice(0, 10).map((o) => o.order_no);
      if (ids.length) {
        const orders = await api.ordersByNumber(ids);
        saved = await storeOrders(
          db,
          orders.filter((o) => o.status === 2),
          identify,
        );
        cursor = prefix + ids[ids.length - 1];
      }
      read = ids.length;
      more = rows.length > 10;
    } else {
      const ids = JSON.stringify(products.flatMap((p) => p.planIds));
      const plans = `SELECT plan_id FROM afdian_orders WHERE plan_id<>'' UNION SELECT value FROM json_each(?1) UNION SELECT plan_id FROM purchases WHERE payment_status=2 AND plan_id<>'' UNION SELECT plan_id FROM astrobox_plans`;
      if (!cursor)
        total = await db
          .prepare(`SELECT count(*) n FROM (${plans})`)
          .bind(ids)
          .first<number>("n");
      const next = (
        await db
          .prepare(
            `SELECT plan_id FROM (${plans}) WHERE plan_id>?2 ORDER BY plan_id LIMIT 2`,
          )
          .bind(ids, cursor)
          .all<{ plan_id: string }>()
      ).results;
      if (next.length) {
        const id = next[0].plan_id;
        try {
          const p = await api.plan(id);
          await db
            .prepare(
              `INSERT OR REPLACE INTO afdian_plans(plan_id,name,description,price_cents,skus,synced_at,product_type) VALUES(?,?,?,?,?,unixepoch(),?)`,
            )
            .bind(
              id,
              clean(p.name),
              clean(p.desc, 1500),
              cents(p.price),
              JSON.stringify(skuList(p.skus)),
              productType(p.product_type),
            )
            .run();
          saved = 1;
        } catch (e) {
          if (!(
            e instanceof AfdianError &&
            ["UPSTREAM_SCHEMA", "UPSTREAM_REJECTED"].includes(e.code)
          ))
            throw e;
        }
        read = 1;
        cursor = id;
        more = next.length > 1;
      }
    }
    await db
      .prepare(
        `UPDATE afdian_tasks SET cursor=?,processed=processed+?,skipped=skipped+?,total=?,updated_at=unixepoch(),
          state=CASE WHEN state='paused' AND ?5='running' THEN 'paused' ELSE ?5 END,lease=NULL,lease_until=0 WHERE lease=?6`,
      )
      .bind(
        cursor,
        read,
        Math.max(0, read - saved),
        total,
        more ? "running" : "done",
        task.lease,
      )
      .run();
  } catch (e) {
    await db
      .prepare(
        `UPDATE afdian_tasks SET state='error',error=?,lease=NULL,lease_until=0,updated_at=unixepoch() WHERE lease=?`,
      )
      .bind(e instanceof AfdianError ? e.code : "SYNC_STORAGE", task.lease)
      .run();
  }
}

export async function scheduleImport(db: D1Database) {
  const enabled = await db
    .prepare("SELECT auto_sync FROM afdian_settings WHERE id=1")
    .first<number>("auto_sync");
  if (!enabled) return;
  // The current sweep may already have returned an order without a creation
  // timestamp. Don't immediately query it again just because that field is absent.
  await db
    .prepare(
      `UPDATE afdian_tasks SET state='running',processed=0,skipped=0,cursor='auto:',total=NULL,error='',updated_at=unixepoch()
       WHERE kind='missing' AND (state='idle' OR (state IN ('done','error') AND updated_at<unixepoch()-86400))
       AND EXISTS(${scheduledMissing})`,
    )
    .run();
  await db
    .prepare(
      `UPDATE afdian_tasks SET state='running',processed=0,skipped=0,cursor='',total=NULL,error='',updated_at=unixepoch()
       WHERE (kind='sponsors' AND state='idle') OR (kind IN ('sponsors','plans') AND state IN ('done','error') AND updated_at<unixepoch()-86400)`,
    )
    .run();
}
