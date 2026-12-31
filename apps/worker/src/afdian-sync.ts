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
  total: number | null;
  lease: string;
};
const kinds = ["missing", "orders", "sponsors", "plans"];
export const IMPORT_DAILY_LIMIT = 128;
const budgetAvailable = `(SELECT coalesce(sum(budget_used),0) FROM afdian_tasks
  WHERE budget_day=unixepoch()/86400)<${IMPORT_DAILY_LIMIT}`;

// Merge two primary-key ranges *before* filtering. Even a page with no missing
// fields must advance the cursor, rather than searching all remaining history.
async function missingPage(db: D1Database, cursor: string) {
  const prefix = cursor.startsWith("auto:") ? "auto:" : "";
  const { results } = await db.prepare(`WITH page AS MATERIALIZED (
      SELECT order_no FROM purchases WHERE order_no>?1
      UNION SELECT order_no FROM afdian_orders WHERE order_no>?1
      ORDER BY order_no LIMIT 65
    )
    SELECT page.order_no, (
      (p.payment_status=2 AND p.order_no NOT LIKE '%:%' AND (p.amount_cents IS NULL OR a.created_at IS NULL)
        AND (?2=0 OR p.amount_cents IS NULL OR a.synced_at IS NULL OR a.synced_at<unixepoch()-86400))
      OR (a.payment_status=2 AND a.amount_cents>0 AND a.redeemed=0 AND a.plan_id<>'' AND a.matches='[]'
        AND (a.product_type IS NULL OR (a.product_type=0 AND a.member_months IS NULL))
        AND NOT EXISTS (SELECT 1 FROM astrobox_plans r WHERE r.plan_id=a.plan_id)
        AND (?2=0 OR a.synced_at<unixepoch()-86400))
    ) AS missing FROM page LEFT JOIN purchases p USING(order_no)
      LEFT JOIN afdian_orders a USING(order_no) ORDER BY page.order_no`)
    .bind(cursor.slice(prefix.length), Number(!!prefix))
    .all<{order_no: string; missing: number | null}>();
  const ids: string[] = [];
  for (let i = 0; i < results.length; i++) {
    if (i === 64 || ids.length === 10) return { ids, cursor, more: true };
    const row = results[i];
    cursor = prefix + row.order_no;
    if (row.missing) ids.push(row.order_no);
  }
  return { ids, cursor, more: false };
}

type PlanCursor = { run: string; purchase: string | null; plan: string; next?: string | null };
async function planPage(db: D1Database, products: ProductConfig[], cursor: string) {
  // Legacy cursors contain just the last plan ID. Keep that boundary on resume.
  const progress: PlanCursor = cursor.startsWith("{")
    ? JSON.parse(cursor)
    : { run: crypto.randomUUID(), purchase: "", plan: cursor };
  if (progress.purchase !== null) {
    // purchases has no plan index. Materialize its distinct paid IDs once per
    // run without a full-table migration or an unbounded DELETE on restart.
    const [, boundary] = await db.batch<{order_no:string}>([
      db.prepare(`INSERT INTO afdian_purchase_plans(plan_id,run)
        SELECT DISTINCT plan_id,?1 FROM (SELECT plan_id,payment_status FROM purchases
          WHERE order_no>?2 ORDER BY order_no LIMIT 128)
        WHERE payment_status=2 AND plan_id>?3
        ON CONFLICT(plan_id) DO UPDATE SET run=excluded.run WHERE run<>excluded.run`)
        .bind(progress.run, progress.purchase, progress.plan),
      db.prepare(`SELECT order_no FROM purchases WHERE order_no>? ORDER BY order_no LIMIT 1 OFFSET 127`)
        .bind(progress.purchase),
    ]);
    progress.purchase = boundary.results[0]?.order_no ?? null;
    if (progress.purchase !== null) return { cursor: JSON.stringify(progress), more: true, id: null };
  }
  // One indexed seek per source, including the mirror with many orders per plan.
  const configured = JSON.stringify(products.flatMap(p => p.planIds));
  const next = db.prepare(`SELECT min(id) AS id FROM (
    SELECT (SELECT plan_id FROM afdian_orders WHERE plan_id>?1 ORDER BY plan_id LIMIT 1) id
    UNION ALL SELECT (SELECT plan_id FROM astrobox_plans WHERE plan_id>?1 ORDER BY plan_id LIMIT 1)
    UNION ALL SELECT (SELECT plan_id FROM afdian_purchase_plans WHERE run=?2 AND plan_id>?1 ORDER BY plan_id LIMIT 1)
    UNION ALL SELECT value FROM json_each(?3) WHERE value>?1)`);
  // Persist one lookahead so the last real request completes the task even if
  // it consumed the final batch of the day.
  const id = progress.next === undefined
    ? await next.bind(progress.plan, progress.run, configured).first<string>("id")
    : progress.next;
  if (id) {
    progress.plan = id;
    progress.next = await next.bind(id, progress.run, configured).first<string>("id");
  }
  return { cursor: JSON.stringify(progress), more: !!progress.next, id };
}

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
 WHERE buyer_id=excluded.buyer_id AND (
   (payment_status,amount_cents,remark,show_cents,discount_cents,redeemed,skus,matches) IS NOT
   (excluded.payment_status,excluded.amount_cents,excluded.remark,excluded.show_cents,excluded.discount_cents,excluded.redeemed,excluded.skus,excluded.matches)
   OR product_type IS NOT coalesce(excluded.product_type,product_type)
   OR member_months IS NOT coalesce(excluded.member_months,member_months)
   OR created_at IS NOT coalesce(excluded.created_at,created_at)
   OR (excluded.buyer_name<>'' AND buyer_name<>excluded.buyer_name)
   OR (excluded.title<>'' AND title<>excluded.title)
 )`,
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
        `INSERT INTO afdian_sponsors(buyer_id,name,avatar,nominal_cents,first_pay,last_pay,current_plan,plans,synced_at,avatar_key)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,unixepoch(),CASE WHEN ?3<>'' THEN lower(hex(randomblob(16))) END)
         ON CONFLICT(buyer_id) DO UPDATE SET name=?2,avatar=?3,nominal_cents=?4,first_pay=?5,last_pay=?6,
           current_plan=?7,plans=?8,synced_at=excluded.synced_at,
           avatar_key=CASE WHEN avatar=?3 THEN avatar_key ELSE excluded.avatar_key END
         WHERE (name,avatar,nominal_cents,first_pay,last_pay,current_plan,plans) IS NOT (?2,?3,?4,?5,?6,?7,?8)`,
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

function paidMember(order: AfdianOrder) {
  return order.status === 2 && productType(order.product_type) === 0 && !!order.plan_id &&
    !order.redeem_id && !!cents(order.total_amount);
}

// Called only with the independent query-order result, never the unsigned webhook fields.
export async function syncMembership(db: D1Database, api: AfdianService, order: AfdianOrder) {
  if (!paidMember(order)) return;
  const statements = orderSnapshot(db, order, []);
  if (!statements.length) return;
  await db.batch(statements);

  // A renewal extends the sponsor plan even when the buyer's profile is cached.
  await refreshMember(db, api, order.user_id.toLowerCase());
}

async function refreshMember(db: D1Database, api: AfdianService, buyer: string) {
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
  api?: AfdianService,
) {
  const statements: D1PreparedStatement[] = [];
  const ids: string[] = [];
  let members: Map<number, string> | undefined;
  for (const order of orders) {
    const [snapshot] = orderSnapshot(db, order, identify(order));
    if (!snapshot) continue;
    if (order.status === 2) ids.push(order.out_trade_no);
    if (api && paidMember(order)) (members ??= new Map()).set(statements.length, order.user_id.toLowerCase());
    statements.push(snapshot);
  }
  const snapshots = statements.length;
  if (!snapshots) return 0;
  // Unary + prevents SQLite from scanning the payment_status index instead of
  // looking up the few requested primary keys. Never modify delivery state.
  if (ids.length) statements.push(db.prepare(`UPDATE purchases SET amount_cents=a.amount_cents
    FROM json_each(?) ids CROSS JOIN afdian_orders a ON a.order_no=ids.value
    WHERE purchases.order_no=ids.value AND +purchases.payment_status=2 AND purchases.amount_cents IS NULL
      AND a.payment_status=2 AND a.buyer_id=lower(purchases.buyer_id)`).bind(JSON.stringify(ids)));
  const results = await db.batch(statements);
  if (api && members) {
    const buyers = new Set<string>();
    for (const [i, buyer] of members) if (results[i].meta.changes) buyers.add(buyer);
    for (const buyer of buyers) await refreshMember(db, api, buyer);
  }
  let saved = 0;
  for (let i = 0; i < snapshots; i++) {
    if (results[i].meta.changes) saved++;
  }
  return saved;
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
 WHERE kind IN (SELECT value FROM json_each(?)) AND state!='running' AND lease_until<=unixepoch() AND ${budgetAvailable}`,
    )
    .bind(JSON.stringify(requested))
    .run();
  if (!result.meta.changes) {
    if (!await db.prepare(`SELECT ${budgetAvailable} available`).first("available"))
      throw new HttpError(429, "SYNC_DAILY_LIMIT", "今日导入批次已用完，请在 UTC 次日继续。");
    throw new HttpError(409, "SYNC_BUSY", "任务已在运行，请稍后刷新。");
  }
}

export async function importStep(
  db: D1Database,
  api: AfdianService,
  products: ProductConfig[],
  identify: Identify,
  canImport?: () => Promise<boolean>,
) {
  // One statement serializes the lease and UTC reservation across Workers.
  const task = await db
    .prepare(
      `UPDATE afdian_tasks SET lease=?,lease_until=unixepoch()+90,budget_day=unixepoch()/86400,
       budget_used=CASE WHEN budget_day=unixepoch()/86400 THEN budget_used+1 ELSE 1 END
       WHERE NOT EXISTS(SELECT 1 FROM afdian_tasks WHERE lease_until>unixepoch()) AND ${budgetAvailable}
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
  const pauseAtLimit = db.prepare(`UPDATE afdian_tasks SET state='paused',error='SYNC_DAILY_LIMIT',updated_at=unixepoch()
    WHERE state='running' AND lease_until<=unixepoch() AND NOT (${budgetAvailable})`);
  try {
    if (canImport && !await canImport()) {
      await db.prepare(`UPDATE afdian_tasks SET state='paused',error='D1_LIMIT',updated_at=unixepoch(),
          budget_used=budget_used-CASE WHEN lease=?1 THEN 1 ELSE 0 END,lease=NULL,lease_until=0
        WHERE (state='running' OR lease=?1) AND EXISTS(SELECT 1 FROM afdian_tasks WHERE lease=?1)`)
        .bind(task.lease).run();
      return;
    }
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
        if (statements.length) {
          for (const row of await db.batch(statements)) if (row.meta.changes) saved++;
        }
      }
      cursor = String(page + 1);
    } else if (task.kind === "missing") {
      const page = await missingPage(db, cursor);
      const { ids } = page;
      cursor = page.cursor;
      more = page.more;
      total = null;
      if (ids.length) {
        const orders = await api.ordersByNumber(ids);
        saved = await storeOrders(
          db,
          orders.filter((o) => o.status === 2),
          identify,
        );
      }
      read = ids.length;
    } else {
      const page = await planPage(db, products, cursor);
      const { id } = page;
      cursor = page.cursor;
      more = page.more;
      total = null;
      if (id) {
        try {
          const p = await api.plan(id);
          const result = await db
            .prepare(
              `INSERT INTO afdian_plans(plan_id,name,description,price_cents,skus,synced_at,product_type)
               VALUES(?1,?2,?3,?4,?5,unixepoch(),?6)
               ON CONFLICT(plan_id) DO UPDATE SET name=?2,description=?3,price_cents=?4,skus=?5,
                 synced_at=excluded.synced_at,product_type=?6
               WHERE (name,description,price_cents,skus,product_type) IS NOT (?2,?3,?4,?5,?6)`,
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
          saved = result.meta.changes;
        } catch (e) {
          if (!(
            e instanceof AfdianError &&
            ["UPSTREAM_SCHEMA", "UPSTREAM_REJECTED"].includes(e.code)
          ))
            throw e;
        }
        read = 1;
      }
    }
    await db.batch([
      db.prepare(`UPDATE afdian_tasks SET cursor=?,processed=processed+?,skipped=skipped+?,total=?,updated_at=unixepoch(),
          state=CASE WHEN state='paused' AND ?5='running' THEN 'paused' ELSE ?5 END,lease=NULL,lease_until=0 WHERE lease=?6`)
        .bind(cursor, read, Math.max(0, read - saved), total, more ? "running" : "done", task.lease),
      pauseAtLimit,
    ]);
  } catch (e) {
    await db.batch([
      db.prepare(`UPDATE afdian_tasks SET state='error',error=?,lease=NULL,lease_until=0,updated_at=unixepoch() WHERE lease=?`)
        .bind(e instanceof AfdianError ? e.code : "SYNC_STORAGE", task.lease),
      pauseAtLimit,
    ]);
  }
}

export async function scheduleImport(db: D1Database) {
  // Enqueue at most one daily sweep. Only a leased, budgeted step reads history.
  await db
    .prepare(
      `UPDATE afdian_tasks SET state='running',processed=0,skipped=0,cursor='auto:',total=NULL,error='',updated_at=unixepoch()
       WHERE kind='missing' AND (state='idle' OR (state IN ('done','error') AND updated_at<unixepoch()-86400))
       AND (SELECT auto_sync FROM afdian_settings WHERE id=1)=1 AND ${budgetAvailable}`,
    )
    .run();
}
