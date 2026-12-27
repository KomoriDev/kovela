import type AfdianService from "@kovela/afdian";
import type { AfdianOrder } from "@kovela/afdian";
import type { ProductConfig } from "@kovela/protocol";
import { number, text } from "./console";
import { HttpError } from "./http";

const endpoint = "https://astrobox-api.astralsight.space/webhook/ifdian";
const id = /^[a-f0-9]{32}$/;
const localPlan = (products: ProductConfig[], plan: string) =>
  products.some((p) => p.planIds.includes(plan));

export async function manageRelay(
  db: D1Database,
  products: ProductConfig[],
  action: string,
  input: Record<string, unknown>,
) {
  if (action === "relay") {
    const page = number(input.page ?? 0, 0, 1000000);
    const [plans, items] = await db.batch([
      db.prepare(
        "SELECT plan_id,title,sku_ids FROM astrobox_plans ORDER BY title",
      ),
      db
        .prepare(
          `SELECT order_no,title,received_at,attempts,next_attempt,sent_at,last_error,
        payload IS NOT NULL AS pending FROM astrobox_deliveries
        WHERE instr(order_no,?) ORDER BY received_at DESC,order_no LIMIT 21 OFFSET ?`,
        )
        .bind(text(input.query ?? "", 32, true), page * 20),
    ]);
    return {
      plans: plans.results,
      items: items.results.slice(0, 20),
      more: items.results.length > 20,
    };
  }
  if (action === "relayRetry") {
    const result = await db
      .prepare(
        `UPDATE astrobox_deliveries SET next_attempt=unixepoch()
      WHERE order_no=? AND payload IS NOT NULL AND last_error IS NOT NULL
      AND received_at>unixepoch()-604800`,
      )
      .bind(text(input.orderNo, 32))
      .run();
    if (!result.meta.changes)
      throw new HttpError(
        409,
        "RELAY_STATE",
        "该订单已过期、正在处理或无需重试。",
      );
    return { ok: true };
  }
  const plan = text(input.id, 32);
  if (!id.test(plan))
    throw new HttpError(
      400,
      "INVALID_INPUT",
      "请填写爱发电 32 位方案 ID，而非 AstroBox 资源 ID。",
    );
  if (action === "relayRemove") {
    await db.batch([
      db.prepare("DELETE FROM astrobox_plans WHERE plan_id=?").bind(plan),
      db
        .prepare(
          `UPDATE astrobox_deliveries SET payload=NULL,last_error='方案已移除'
        WHERE plan_id=? AND payload IS NOT NULL`,
        )
        .bind(plan),
    ]);
  } else {
    if (localPlan(products, plan))
      throw new HttpError(
        409,
        "LOCAL_PLAN",
        "该方案已用于 Kovela 授权，请使用独立的爱发电方案。",
      );
    const skus = text(input.skus ?? "", 2048, true)
      .split(/[,，\s]+/)
      .filter(Boolean);
    if (skus.some((s) => !id.test(s)))
      throw new HttpError(400, "INVALID_INPUT", "请检查爱发电 SKU ID。");
    await db
      .prepare(
        `INSERT INTO astrobox_plans(plan_id,title,sku_ids) VALUES(?,?,?)
      ON CONFLICT(plan_id) DO UPDATE SET title=excluded.title,sku_ids=excluded.sku_ids`,
      )
      .bind(plan, text(input.title, 60), [...new Set(skus)].join(","))
      .run();
  }
  return { ok: true };
}

// Afdian signs the plan but not the status or SKU list. Only send the original
// notice if its items agree with the independently queried, paid order.
function items(order: AfdianOrder) {
  const rows = order.sku_detail ?? [];
  if (
    !Array.isArray(rows) ||
    rows.some(
      (s) =>
        !s ||
        typeof s.sku_id !== "string" ||
        !Number.isSafeInteger(Number(s.count)) ||
        Number(s.count) < 1,
    )
  )
    return null;
  return JSON.stringify(rows.map((s) => [s.sku_id, Number(s.count)]).sort());
}

export function astroboxRelay(
  db: D1Database,
  products: ProductConfig[],
  api: AfdianService,
  transport: typeof fetch,
) {
  async function deliver(orderNo: string) {
    // The claim and attempt increment are atomic across cron, retries and duplicate callbacks.
    const job = await db
      .prepare(
        `UPDATE astrobox_deliveries SET attempts=attempts+1,
      next_attempt=unixepoch()+90,last_error=NULL WHERE order_no=? AND payload IS NOT NULL
      AND next_attempt<=unixepoch() AND received_at>unixepoch()-604800
      RETURNING payload,attempts,plan_id`,
      )
      .bind(orderNo)
      .first<{ payload: string; attempts: number; plan_id: string }>();
    if (!job) return;
    const finish = async (error: string | null, retry = false) => {
      const delay = Math.min(3600, 60 * 2 ** Math.min(job.attempts - 1, 6));
      await db
        .prepare(
          `UPDATE astrobox_deliveries SET last_error=?,next_attempt=unixepoch()+?,
        sent_at=CASE WHEN ? IS NULL THEN unixepoch() END,payload=CASE WHEN ? THEN payload END
        WHERE order_no=? AND attempts=? AND payload IS NOT NULL`,
        )
        .bind(error, delay, error, retry ? 1 : 0, orderNo, job.attempts)
        .run();
    };
    const notice: AfdianOrder = JSON.parse(job.payload).data.order;
    const order = await api.getOrder(orderNo).catch(() => null);
    if (!order || order.status !== 2) return finish("等待爱发电核实付款", true);
    const allowed = await db
      .prepare("SELECT sku_ids FROM astrobox_plans WHERE plan_id=?")
      .bind(job.plan_id)
      .first<string>("sku_ids");
    if (allowed === null || localPlan(products, job.plan_id))
      return finish("方案已停用或与 Kovela 冲突");
    const confirmed = items(order);
    if (
      order.plan_id !== job.plan_id ||
      order.user_id !== notice.user_id ||
      !/^\d+(?:\.\d{1,2})?$/.test(order.total_amount) ||
      Number(order.total_amount) !== Number(notice.total_amount) ||
      confirmed === null ||
      confirmed !== items(notice)
    )
      return finish("通知与爱发电订单不一致");
    if (allowed) {
      const skus = new Set(allowed.split(","));
      if (
        !order.sku_detail?.length ||
        !order.sku_detail.every((s) => skus.has(s.sku_id))
      )
        return finish("未匹配转发 SKU");
    }
    let response: Response;
    try {
      response = await transport(endpoint, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: job.payload,
        // workerd 不支持 "error"。不跟随跳转，下面按非 2xx 处理。
        redirect: "manual",
        signal: AbortSignal.timeout(6000),
      });
    } catch (error) {
      const timeout = error instanceof Error && error.name === "TimeoutError";
      return finish(timeout ? "AstroBox 请求超时" : "AstroBox 网络请求失败", true);
    }
    if (!response.ok) return finish(`AstroBox HTTP ${response.status}`, true);
    let result: unknown;
    try {
      result = await response.json();
    } catch {
      return finish(`AstroBox HTTP ${response.status}，无法读取 JSON 回执`, true);
    }
    if (!result || typeof result !== "object" || !("ec" in result) || result.ec !== 200)
      return finish("AstroBox 未确认接收（ec 非 200）", true);
    await finish(null);
  }

  return {
    async accept(order: AfdianOrder, payload: string) {
      if (localPlan(products, order.plan_id) || Number(order.status) !== 2)
        return false;
      const result = await db
        .prepare(
          `INSERT INTO astrobox_deliveries(order_no,plan_id,title,payload)
        SELECT ?,plan_id,title,? FROM astrobox_plans WHERE plan_id=? ON CONFLICT(order_no) DO NOTHING`,
        )
        .bind(order.out_trade_no, payload, order.plan_id)
        .run();
      if (result.meta.changes) {
        await deliver(order.out_trade_no);
        return true;
      }
      // An existing receipt belongs to the relay. An unconfigured plan may be a membership.
      return !!(await db.prepare("SELECT 1 FROM astrobox_plans WHERE plan_id=?")
        .bind(order.plan_id).first());
    },
    async flush() {
      await db
        .prepare(
          `UPDATE astrobox_deliveries SET payload=NULL,last_error='已超过 7 天重试期限'
        WHERE payload IS NOT NULL AND received_at<=unixepoch()-604800`,
        )
        .run();
      const due = await db
        .prepare(
          `SELECT order_no FROM astrobox_deliveries WHERE payload IS NOT NULL
        AND next_attempt<=unixepoch() ORDER BY next_attempt LIMIT 4`,
        )
        .all<{ order_no: string }>();
      await Promise.all(due.results.map((row) => deliver(row.order_no)));
    },
  };
}
