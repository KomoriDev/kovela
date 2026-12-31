import type AfdianService from "@kovela/afdian";
import type { AfdianOrder } from "@kovela/afdian";
import type { ProductConfig } from "@kovela/protocol";
import type { Env } from "./index";
import { number, text } from "./console";
import { HttpError } from "./http";
import { revenue } from "./revenue";
import { buyerBadge } from "./sponsors";
import { IMPORT_DAILY_LIMIT } from "./afdian-sync";

type Input = Record<string, unknown>;
const customers = `WITH totals AS (
 SELECT buyer_id,count(*) orders,count(amount_cents) known,sum(amount_cents) cents,
 count(*) FILTER(WHERE amount_cents>0) paid,min(sale_at) first_order,max(sale_at) last_order,
 max(nullif(buyer_name,'')) order_name FROM sales_orders WHERE payment_status=2 GROUP BY buyer_id
), identities AS (SELECT buyer_id FROM totals UNION SELECT buyer_id FROM afdian_sponsors),
 licenses AS (SELECT p.buyer_id,count(DISTINCT product_id) apps,count(DISTINCT device_id) devices,
 count(*) FILTER(WHERE e.state='ready') unissued FROM sales_orders p JOIN sale_products e USING(order_no) WHERE p.payment_status=2 GROUP BY p.buyer_id)
 SELECT i.buyer_id,coalesce(nullif(s.name,''),t.order_name,'') name,s.avatar,${buyerBadge} AS badge,
 s.current_plan,s.first_pay,s.last_pay,s.nominal_cents,s.plans,s.synced_at,
 t.first_order,t.last_order,coalesce(t.orders,0) orders,coalesce(t.known,0) known,t.cents,coalesce(t.paid,0) paid,
 coalesce(l.apps,0) apps,coalesce(l.devices,0) devices,coalesce(l.unissued,0) unissued,coalesce(n.note,'') note
 FROM identities i LEFT JOIN totals t USING(buyer_id) LEFT JOIN afdian_sponsors s USING(buyer_id) LEFT JOIN licenses l USING(buyer_id) LEFT JOIN buyer_notes n USING(buyer_id)`;

function buyerId(b: Input) {
  const id = text(b.buyerId, 32).toLowerCase();
  if (!/^[a-f0-9]{32}$/.test(id))
    throw new HttpError(400, "BUYER", "买家 ID 不正确。");
  return id;
}
function messageText(value: unknown) {
  const message = text(value, 500).replaceAll("\r\n", "\n");
  if (/[<>\x00-\x09\x0b-\x1f]/.test(message))
    throw new HttpError(400, "MESSAGE", "私信请勿使用尖括号或控制字符。");
  return message;
}
export async function sendSupport(
  db: D1Database,
  api: AfdianService,
  b: Input,
) {
  const buyer = buyerId(b),
    order = text(b.orderNo ?? "", 32, true),
    content = messageText(b.content),
    id = text(b.id, 36);
  if (b.confirmed !== true || !/^[a-f0-9-]{36}$/.test(id))
    throw new HttpError(400, "CONFIRM", "请确认收件人及内容。");
  const recipient = await db
    .prepare(
      `SELECT 1 FROM sales_orders WHERE buyer_id=?1 AND payment_status=2 AND (?2='' OR order_no=?2) UNION ALL SELECT 1 FROM afdian_sponsors WHERE buyer_id=?1 AND ?2='' LIMIT 1`,
    )
    .bind(buyer, order)
    .first();
  if (!recipient) throw new HttpError(404, "BUYER", "未找到对应买家或订单。");
  const saved = await db
    .prepare(
      `INSERT OR IGNORE INTO support_messages(id,buyer_id,order_no,content,created_at,state) VALUES(?,?,?,?,unixepoch(),'sending')`,
    )
    .bind(id, buyer, order || null, content)
    .run();
  if (!saved.meta.changes)
    throw new HttpError(409, "DUPLICATE", "已提交该消息，请检查发送记录。");
  try {
    await api.sendMessage(buyer, content);
  } catch (e) {
    await db
      .prepare(
        `UPDATE support_messages SET state='failed',error='未确认送达，请先核实再重发' WHERE id=?`,
      )
      .bind(id)
      .run();
    throw e;
  }
  await db
    .prepare(`UPDATE support_messages SET state='sent' WHERE id=?`)
    .bind(id)
    .run();
  return { ok: true };
}

export async function creatorData(
  env: Env,
  action: string,
  b: Input,
  products: ProductConfig[],
  identify: (order: AfdianOrder) => { id: string; name: string }[],
) {
  const db = env.DB,
    offset = number(b.page ?? 0, 0, 100000) * 20;
  const query = text(b.query ?? "", 128, true);
  switch (action) {
    case "syncInfo": {
      const [tasks, settings] = await db.batch<Record<string, unknown>>([
        db.prepare("SELECT kind,state,processed,skipped,total,updated_at,error FROM afdian_tasks ORDER BY rowid"),
        db.prepare(`SELECT auto_sync,last_auto,
          (SELECT coalesce(sum(budget_used),0) FROM afdian_tasks WHERE budget_day=unixepoch()/86400) AS used
          FROM afdian_settings WHERE id=1`),
      ]);
      const uid = env.AFDIAN_USER_ID ?? "";
      return {
        configured: !!env.AFDIAN_TOKEN && /^[a-f0-9]{32}$/i.test(uid),
        account: uid ? uid.slice(0, 5) + "…" + uid.slice(-5) : "",
        tasks: tasks.results,
        limit: IMPORT_DAILY_LIMIT,
        ...settings.results[0],
      };
    }
    case "syncStats":
      // Never include these historical aggregates in progress polling.
      return db.prepare(`SELECT count(*) orders,count(*) FILTER(WHERE amount_cents IS NULL) missing,
        count(*) FILTER(WHERE created_at IS NULL) estimated,
        (SELECT count(*) FROM afdian_sponsors) sponsors,(SELECT count(*) FROM afdian_plans) plans,
        (SELECT max(last_at) FROM api_metrics WHERE route='爱发电通知' AND status=200) webhook
        FROM sales_orders WHERE payment_status=2`).first();
    case "syncSettings":
      return db
        .prepare(
          "UPDATE afdian_settings SET auto_sync=? WHERE id=1 RETURNING auto_sync",
        )
        .bind(number(b.enabled, 0, 1))
        .first();
    case "syncPause":
      if (b.kind === "all") {
        await db.batch([
          db.prepare("UPDATE afdian_settings SET auto_sync=0 WHERE id=1"),
          db.prepare("UPDATE afdian_tasks SET state='paused',updated_at=unixepoch() WHERE state='running'"),
        ]);
        return { ok: true };
      }
      await db
        .prepare(
          `UPDATE afdian_tasks SET state='paused',updated_at=unixepoch() WHERE kind=? AND state='running'`,
        )
        .bind(text(b.kind))
        .run();
      return { ok: true };
    case "revenue":
      return revenue(db, b);
    case "buyers": {
      const filters: Record<string, string> = {
        repeat: "paid>1",
        multiple: "devices>1",
        unissued: "unissued>0",
        redeem: "orders>0 AND known=orders AND cents=0",
        new: "first_order>=unixepoch()-2592000",
        inactive: "last_order<unixepoch()-7776000",
        sponsor: "synced_at IS NOT NULL",
        high: "cents>=10000",
      };
      const filter = text(b.filter ?? "", 32, true);
      const where = Object.hasOwn(filters, filter) ? filters[filter] : "1";
      const { results } = await db
        .prepare(
          `SELECT * FROM (${customers}) WHERE (${where}) AND instr(lower(name||buyer_id||note||coalesce(current_plan,'')),lower(?)) ORDER BY ${b.sort === "paid" ? "cents DESC" : "coalesce(last_order,last_pay) DESC"},buyer_id LIMIT 21 OFFSET ?`,
        )
        .bind(query, offset)
        .all();
      return { items: results.slice(0, 20), more: results.length > 20 };
    }
    case "buyer": {
      const buyer = buyerId(b);
      const [profile, orders, licenses, messages, replies] = await db.batch([
        db.prepare(`SELECT * FROM (${customers}) WHERE buyer_id=?`).bind(buyer),
        db
          .prepare(
            `SELECT s.order_no,s.sale_at,s.amount_cents,s.remark,coalesce(nullif(s.title,''),group_concat(e.product_name,'、'),s.plan_id) title FROM sales_orders s LEFT JOIN sale_products e USING(order_no) WHERE buyer_id=? AND payment_status=2 GROUP BY s.order_no ORDER BY s.sale_at DESC,s.order_no LIMIT 21 OFFSET ?`,
          )
          .bind(buyer, offset),
        db
          .prepare(
            `SELECT product_name,license_id,device_id,issued_at,state,edition,e.order_no FROM entitlements e JOIN purchases p USING(order_no) WHERE lower(buyer_id)=? AND payment_status=2 ORDER BY e.updated_at DESC,license_id LIMIT 21 OFFSET ?`,
          )
          .bind(buyer, offset),
        db
          .prepare(
            `SELECT id,content,state,created_at,order_no,error FROM support_messages WHERE buyer_id=?1 UNION ALL SELECT o.id,o.content,o.state,coalesce(o.sent_at,e.updated_at),e.order_no,o.last_error FROM outbox o JOIN entitlements e USING(license_id) WHERE lower(o.recipient)=?1 ORDER BY 4 DESC,1 LIMIT 21 OFFSET ?2`,
          )
          .bind(buyer, offset),
        db.prepare("SELECT * FROM support_replies ORDER BY id DESC"),
      ]);
      if (!profile.results.length)
        throw new HttpError(404, "BUYER", "未找到买家。");
      return {
        profile: profile.results[0],
        orders: orders.results.slice(0, 20),
        licenses: licenses.results.slice(0, 20),
        messages: messages.results.slice(0, 20),
        replies: replies.results,
        more: [orders, licenses, messages].some((r) => r.results.length > 20),
      };
    }
    case "buyerNote":
      return db
        .prepare(
          `INSERT OR REPLACE INTO buyer_notes(buyer_id,note) VALUES(?,?) RETURNING buyer_id`,
        )
        .bind(buyerId(b), text(b.note, 500, true))
        .first();
    case "replySave": {
      const title = text(b.title, 48),
        content = messageText(b.content);
      return b.id
        ? db
            .prepare(
              "UPDATE support_replies SET title=?,content=? WHERE id=? RETURNING id",
            )
            .bind(title, content, number(b.id, 1))
            .first()
        : db
            .prepare(
              "INSERT INTO support_replies(title,content) VALUES(?,?) RETURNING id",
            )
            .bind(title, content)
            .first();
    }
    case "replyRemove":
      return db
        .prepare("DELETE FROM support_replies WHERE id=? RETURNING id")
        .bind(number(b.id, 1))
        .first();
    case "plans": {
      const ids = JSON.stringify(products.flatMap((p) => p.planIds));
      const { results } = await db
        .prepare(
          `WITH ids AS (
            SELECT plan_id FROM sales_orders WHERE payment_status=2 AND plan_id<>''
            UNION SELECT value FROM json_each(?1) UNION SELECT plan_id FROM afdian_plans
            UNION SELECT plan_id FROM astrobox_plans
          )
          SELECT ids.plan_id,coalesce(nullif(p.name,''),a.title,max(o.title),'') name,
            p.description,p.price_cents,p.skus,p.synced_at,count(o.order_no) orders,sum(o.amount_cents) cents,
            a.title relay_title,a.sku_ids relay_skus,
            coalesce(p.product_type,(SELECT max(product_type) FROM afdian_orders WHERE plan_id=ids.plan_id)) product_type
          FROM ids LEFT JOIN afdian_plans p USING(plan_id) LEFT JOIN astrobox_plans a USING(plan_id)
          LEFT JOIN sales_orders o ON o.plan_id=ids.plan_id AND o.payment_status=2 GROUP BY ids.plan_id
          HAVING instr(lower(ids.plan_id||coalesce(p.name,'')||coalesce(a.title,'')||coalesce(max(o.title),'')||coalesce(p.skus,'')||coalesce(a.sku_ids,'')),lower(?2))
          ORDER BY orders DESC,ids.plan_id LIMIT 21 OFFSET ?3`,
        )
        .bind(ids, query, offset)
        .all<{
          plan_id: string;
          skus: string | null;
          relay_title: string | null;
          relay_skus: string | null;
          product_type: number | null;
        }>();
      const items = results.slice(0, 20).map(({ relay_title, relay_skus, product_type, ...plan }) => {
        const skus: { id: string; name: string }[] = JSON.parse(
          plan.skus ?? "[]",
        );
        const applications = products
          .filter((p) => p.planIds.includes(plan.plan_id))
          .map((p) => p.productName);
        const relay = applications.length ? null : relay_title;
        const allowed = relay_skus ? new Set(relay_skus.split(",")) : null;
        return {
          ...plan,
          kind: applications.length ? "kovela" : relay ? "astrobox" : product_type === 0 ? "member" : "none",
          applications: relay ? [relay] : applications,
          skus: skus.map((s) => ({
            ...s,
            matches: relay
              ? (!allowed || allowed.has(s.id) ? [relay] : [])
              : identify({
                  out_trade_no: "",
                  user_id: "",
                  status: 2,
                  plan_id: plan.plan_id,
                  total_amount: "0",
                  sku_detail: [{ sku_id: s.id, name: s.name, count: 1 }],
                }).map((match) => match.name),
          })),
        };
      });
      return { items, more: results.length > 20 };
    }
    default:
      throw new HttpError(404, "NOT_FOUND", "接口不存在。");
  }
}
