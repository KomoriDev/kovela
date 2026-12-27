import { HttpError } from "./http";
import { buckets } from "./kovela-rank";
import { rankBadge } from "./sponsors";
import type { ProductConfig } from "@kovela/protocol";

type Input = Record<string, unknown>;
export const labels: Record<string, string> = {
  syncStart:'同步爱发电',syncSettings:'修改同步设置',syncPause:'暂停同步',buyerNote:'保存买家备注',
  replySave:'保存快捷回复',replyRemove:'删除快捷回复',supportSend:'发送售后私信',
  session: "管理员登录",
  licenses: "签发许可证",
  "rank/games/save": "保存榜单",
  transfer: "授权换机",
  annotate: "授权备注",
  recheck: "重新核单",
  retry: "重试私信",
  relaySave: "保存 AstroBox 转发方案",
  relayRemove: "移除 AstroBox 转发方案",
  relayRetry: "重试 AstroBox 转发",
  resend: "补发引导",
  sweep: "手动补单",
  template: "保存模板",
  test: "发送测试私信",
  generate: "生成兑换码",
  void: "作废兑换码",
  notice: "保存公告",
  remove: "删除公告",
  moderate: "管理成绩与玩家",
};
export async function audited(
  db: D1Database,
  action: string,
  input: Input,
  task: () => Promise<unknown>,
) {
  if (!Object.hasOwn(labels, action)) return task();
  const target = String(
    input.licenseId ??
      input.player ??
      input.orderNo ??
      input.id ??
      input.batch ??
      input.buyerId ?? input.kind ?? input.product ??
      "",
  ).slice(0, 128);
  // Never serialize the request or response: these may contain license tokens or gift codes.
  const detail = [
    "productId",
    "revision",
    "enabled",
    "seq",
    "change",
    "reason",
    "flagged",
    "count",
    "edition",
    "title",
    "capacity",
  ]
    .filter((k) => k in input)
    .map((k) => `${k}: ${String(input[k]).slice(0, 180)}`)
    .join(" · ");
  const entry = await db
    .prepare(
      `INSERT INTO admin_audit(at,action,target,detail,outcome) VALUES(unixepoch(),?,?,?,'处理中') RETURNING id`,
    )
    .bind(labels[action], target, detail)
    .first<number>("id");
  let outcome = "失败";
  try {
    const result = await task();
    outcome = "成功";
    return result;
  } catch (e) {
    if (e instanceof HttpError) outcome = e.code;
    throw e;
  } finally {
    await db
      .prepare("UPDATE admin_audit SET outcome=? WHERE id=?")
      .bind(outcome, entry)
      .run();
  }
}
export async function measure(
  db: D1Database,
  request: Request,
  status: number,
  ms: number,
) {
  const path = new URL(request.url).pathname;
  const route = path.startsWith("/api/kovela-rank/")
    ? path.endsWith("/scores:batch")
      ? "排行榜提交"
      : "排行榜"
    : path.startsWith("/api/admin/")
      ? "管理后台"
      : path === "/api/webhooks/afdian"
        ? "爱发电通知"
        : path === "/api/config"
          ? "配置"
          : path === "/api/redeem"
            ? "兑换"
            : "授权与其他";
  await db
    .prepare(
      `INSERT INTO api_metrics VALUES(unixepoch()/3600,?,?,1,?,unixepoch()) ON CONFLICT(hour,route,status) DO UPDATE SET requests=requests+1,duration=duration+excluded.duration,last_at=excluded.last_at`,
    )
    .bind(route, status, ms)
    .run();
}
export async function activeNotices(db: D1Database, version: string) {
  const { results } = await db
    .prepare(
      `SELECT title,content,category,product FROM notices WHERE enabled=1 AND starts<=unixepoch() AND (ends=0 OR ends>unixepoch()) AND (version='' OR version=?) ORDER BY starts DESC,id DESC LIMIT 10`,
    )
    .bind(version)
    .all<{
      title: string;
      content: string;
      category: string;
      product: string;
    }>();
  // The plugin limits the entire configuration response to 16 KiB.
  if (version) {
    const encoder = new TextEncoder();
    let remaining = 10_000;
    return results.filter((item) => {
      const bytes = encoder.encode(JSON.stringify(item)).length + 1;
      if (bytes > remaining) return false;
      remaining -= bytes;
      return true;
    });
  }
  return results;
}
export function text(value: unknown, max = 120, optional = false) {
  if (
    typeof value !== "string" ||
    (!optional && !value.trim()) ||
    value.length > max ||
    value.includes("\0")
  )
    throw new HttpError(
      400,
      "INVALID_INPUT",
      `请检查输入内容（最长 ${max} 字符）。`,
    );
  return value.trim();
}
export function number(value: unknown, min = 0, max = Number.MAX_SAFE_INTEGER) {
  if (
    typeof value !== "number" ||
    !Number.isSafeInteger(value) ||
    value < min ||
    value > max
  )
    throw new HttpError(400, "INVALID_INPUT", "数字或时间范围不正确。");
  return value;
}
export async function consoleData(
  db: D1Database,
  action: string,
  b: Input,
  products: ProductConfig[],
  ready: boolean,
) {
  const offset = number(b.page ?? 0, 0, 1000000) * 20;
  const query = text(b.query ?? "", 150, true);
  const filter = text(b.filter ?? "", 128, true);
  const rows = async (sql: string, ...args: (string | number)[]) => {
    const stmt = db.prepare(sql);
    return (await (args.length ? stmt.bind(...args) : stmt).all()).results;
  };
  const list = async (sql: string, ...args: (string | number)[]) => {
    const items = await rows(sql + " LIMIT 21 OFFSET ?", ...args, offset);
    return { more: items.length > 20, items: items.slice(0, 20) };
  };
  const queue = `SELECT count(*) total,count(*) FILTER(WHERE state='sent') sent,count(*) FILTER(WHERE state!='sent' AND last_error IS NULL) waiting,count(*) FILTER(WHERE state!='sent' AND last_error IS NOT NULL) failed,count(*) FILTER(WHERE state!='sent' AND attempts>=3) repeated FROM outbox`;
  switch (action) {
    case "overview": {
      const days = number(b.days ?? 7, 1, 90),
        today = Math.floor((Date.now() / 1000 + 28800) / 86400) * 86400 - 28800;
      const start = today - (days - 1) * 86400,
        month =
          Date.parse(
            new Date((today + 28800) * 1000).toISOString().slice(0, 7) +
              "-01T00:00:00+08:00",
          ) / 1000;
      const [sales, trend, top, licenses, recent, mail] = await db.batch([
        db
          .prepare(
            `WITH orders AS (SELECT sale_at recorded_at,amount_cents,EXISTS(SELECT 1 FROM entitlements e WHERE e.order_no=p.order_no AND e.state='activated') active FROM sales_orders p WHERE payment_status=2), periods(label,since,until) AS (VALUES ('今日',?,?),('昨日',?,?),('本月',?,?),('累计',0,?)) SELECT label,count(recorded_at) n,count(amount_cents) known,coalesce(sum(amount_cents),0) cents,coalesce(sum(active),0) active FROM periods LEFT JOIN orders ON recorded_at>=since AND recorded_at<until GROUP BY label`,
          )
          .bind(
            today,
            today + 86400,
            today - 86400,
            today,
            month,
            today + 86400,
            today + 86400,
          ),
        db
          .prepare(
            `SELECT CAST((sale_at-?)/86400 AS INTEGER) day,count(*) n,sum(amount_cents) cents,count(amount_cents) known FROM sales_orders WHERE payment_status=2 AND sale_at>=? GROUP BY day ORDER BY day`,
          )
          .bind(start, start),
        db
          .prepare(
            `SELECT product_name,count(*) n,count(*) FILTER(WHERE state='activated') active FROM sale_products JOIN sales_orders USING(order_no) WHERE payment_status=2 AND sale_at>=? GROUP BY product_id,edition ORDER BY n DESC`,
          )
          .bind(start),
        db
          .prepare(
            `SELECT (SELECT count(DISTINCT player) FROM rank_bests) players,count(*) FILTER(WHERE first_issued>=?) issued,(SELECT count(*) FROM (SELECT device_id FROM entitlements WHERE first_issued IS NOT NULL GROUP BY device_id HAVING min(first_issued)>=?)) devices FROM entitlements`,
          )
          .bind(today, today),
        db.prepare(
          `SELECT order_no,sale_at AS recorded_at,amount_cents FROM sales_orders WHERE payment_status=2 ORDER BY sale_at DESC LIMIT 5`,
        ),
        db.prepare(queue),
      ]);
      return {
        days,
        start,
        sales: sales.results,
        trend: trend.results,
        top: top.results,
        licenses: licenses.results[0],
        recent: recent.results,
        mail: mail.results[0],
      };
    }
    case "health": {
      const [mail, sweep, metrics, errors, rank] = await db.batch([
        db.prepare(queue),
        db.prepare("SELECT * FROM reconcile_runs"),
        db.prepare(
          `SELECT route,sum(requests) n,sum(CASE WHEN status>=400 THEN requests ELSE 0 END) failed,round(sum(duration)*1.0/sum(requests)) ms,max(last_at) last FROM api_metrics WHERE hour>unixepoch()/3600-24 GROUP BY route`,
        ),
        db.prepare(
          `SELECT route,status,requests,last_at FROM api_metrics WHERE status>=400 ORDER BY last_at DESC LIMIT 12`,
        ),
        db.prepare("SELECT count(*) n FROM rank_games WHERE enabled=1"),
      ]);
      const games = rank.results[0];
      return {
        ready,
        mail: mail.results[0],
        sweep: sweep.results[0],
        metrics: metrics.results,
        errors: errors.results,
        games: games && typeof games === "object" && "n" in games ? games.n : 0,
      };
    }
    case "audit":
      return list(
        `SELECT * FROM admin_audit WHERE instr(action||target||detail,?) ORDER BY id DESC`,
        query,
      );
    case "orders":
    case "records": {
      const where = `(instr(p.order_no,?1) OR instr(lower(p.buyer_id),lower(?1)) OR instr(p.buyer_name,?1) OR instr(p.remark,?1) OR instr(p.title,?1) OR instr(e.device_id,?1) OR instr(e.license_id,?1)) AND (?2='' OR product_id=?2) AND (?3='' OR edition=?3) AND p.sale_at>=?4 AND p.sale_at<?5 AND (?6='' OR e.state=?6 OR (?6='flagged' AND flagged=1) OR (?6='unknown' AND p.amount_cents IS NULL))`;
      const args = [
        query,
        filter,
        text(b.edition ?? "", 32, true),
        number(b.from ?? 0),
        number(b.to ?? 9999999999),
        text(b.state ?? "", 20, true),
      ];
      const sql =
        action === "orders"
          ? `SELECT p.order_no,p.buyer_id,p.buyer_name,p.remark,p.payment_status,p.created_at,p.sale_at,p.amount_cents,coalesce(group_concat(e.product_name,'、'),nullif(p.title,''),p.plan_id) products FROM sales_orders p LEFT JOIN sale_products e USING(order_no) WHERE ${where} AND p.order_no NOT LIKE '%:%' GROUP BY p.order_no ORDER BY p.sale_at DESC,p.order_no DESC`
          : `SELECT e.order_no,e.product_name,e.license_id,e.state,e.device_id,e.issued_at,e.flagged FROM entitlements e JOIN sales_orders p USING(order_no) WHERE ${where} ORDER BY e.updated_at DESC,e.license_id`;
      const result = await list(sql, ...args);
      return {
        ...result,
        editions: products
          .flatMap((p) =>
            filter && p.productId !== filter ? [] : (p.editions ?? []),
          )
          .map(({ id, name }) => ({ id, name })),
      };
    }
    case "detail": {
      const order = text(b.orderNo, 128);
      const [purchase, items, messages, history, events] = await db.batch([
        db
          .prepare(
            "SELECT order_no,buyer_id,buyer_name,title,remark,plan_id,skus,show_cents,discount_cents,redeemed,payment_status,amount_cents,recorded_at,created_at,updated_at FROM sales_orders WHERE order_no=?",
          )
          .bind(order),
        db
          .prepare(
            "SELECT license_id,product_id,product_name,edition,upgrade,device_id,first_issued,issued_at,state,updated_at,note,flagged FROM entitlements WHERE order_no=?",
          )
          .bind(order),
        db
          .prepare(
            "SELECT o.id,result,o.state,sent_at,last_error FROM outbox o JOIN entitlements USING(license_id) WHERE order_no=?",
          )
          .bind(order),
        db
          .prepare(
            "SELECT t.*,product_name FROM transfers t JOIN entitlements USING(license_id) WHERE order_no=? ORDER BY t.id DESC",
          )
          .bind(order),
        db
          .prepare(
            `SELECT at,event FROM (
          SELECT at,event FROM order_events WHERE order_no=?1
          UNION ALL SELECT sent_at,CASE result WHEN 'guide' THEN '激活引导' WHEN 'activated' THEN '激活成功通知' ELSE '安装失败通知' END||' · 私信已发送' FROM outbox JOIN entitlements USING(license_id) WHERE order_no=?1 AND sent_at IS NOT NULL
          UNION ALL SELECT at,product_name||' · 换机' FROM transfers JOIN entitlements USING(license_id) WHERE order_no=?1
        ) ORDER BY at DESC LIMIT 100`,
          )
          .bind(order),
      ]);
      if (!purchase.results.length)
        throw new HttpError(404, "NOT_FOUND", "未找到订单。");
      return {
        purchase: purchase.results[0],
        items: items.results,
        messages: messages.results,
        history: history.results,
        events: events.results,
      };
    }
    case "annotate":
      return db
        .prepare(
          "UPDATE entitlements SET note=?,flagged=? WHERE license_id=? RETURNING license_id",
        )
        .bind(
          text(b.note, 500, true),
          number(b.flagged, 0, 1),
          text(b.licenseId),
        )
        .first();
    case "delivery": {
      const result = await list(
        `SELECT o.id,e.order_no,o.result,o.state,o.attempts,o.next_attempt,o.sent_at,o.last_error,o.content FROM outbox o JOIN entitlements e USING(license_id) WHERE instr(e.order_no,?1) AND (?2='' OR o.state=?2 OR (?2='error' AND o.last_error IS NOT NULL AND o.state!='sent')) ORDER BY coalesce(o.sent_at,o.next_attempt) DESC,o.id`,
        query,
        filter,
      );
      return {
        ...result,
        mail: await db.prepare(queue).first(),
        history: await rows("SELECT * FROM sweeps ORDER BY id DESC LIMIT 20"),
        template:
          (await db
            .prepare("SELECT content FROM guide_template")
            .first("content")) ?? "{引导}",
      };
    }
    case "notices":
      return list("SELECT * FROM notices ORDER BY id DESC");
    case "notice": {
      const starts = number(b.starts),
        ends = number(b.ends),
        version = text(b.version, 32, true);
      if (
        (ends && ends <= starts) ||
        (version && !/^\d+\.\d+\.\d+$/.test(version))
      )
        throw new HttpError(400, "INVALID_INPUT", "请检查起止时间和插件版本。");
      const args = [
        text(b.title, 60),
        text(b.content, 800),
        text(b.category, 16),
        text(b.product, 128, true),
        version,
        starts,
        ends,
        number(b.enabled, 0, 1),
      ];
      return b.id
        ? db
            .prepare(
              "UPDATE notices SET title=?,content=?,category=?,product=?,version=?,starts=?,ends=?,enabled=? WHERE id=? RETURNING id",
            )
            .bind(...args, number(b.id, 1))
            .first()
        : db
            .prepare(
              "INSERT INTO notices(title,content,category,product,version,starts,ends,enabled) VALUES(?,?,?,?,?,?,?,?) RETURNING id",
            )
            .bind(...args)
            .first();
    }
    case "remove":
      return db
        .prepare("DELETE FROM notices WHERE id=? RETURNING id")
        .bind(number(b.id, 1))
        .first();
    case "scores": {
      const period =
        b.period === "day" ? "day" : b.period === "week" ? "week" : "all";
      const table = b.model === true ? "rank_model_bests" : "rank_bests";
      return list(
        `SELECT b.seq,b.player,b.device_model,b.value,b.suppressed,b.hidden,b.achieved_at,b.game,b.board,p.name,p.mask_name,p.mask_avatar,p.banned_until,p.avatar_hash,
         CASE WHEN b.hidden=0 AND b.suppressed=0 THEN ${rankBadge} END AS badge,
         g.name game_name,json_extract(j.value,'$.max') ceiling,json_extract(j.value,'$.min') floor FROM ${table} b JOIN rank_players p ON p.id=b.player LEFT JOIN rank_games g ON g.id=b.game LEFT JOIN json_each(g.boards) j ON json_extract(j.value,'$.id')=b.board WHERE b.period=?1 AND b.bucket=?2 AND instr(lower(p.name||b.player||b.game||b.board||coalesce(g.name,'')||b.device_model),lower(?3)) AND (?4='' OR (?4='hidden' AND b.suppressed=1) OR (?4='ban' AND banned_until>unixepoch()) OR (?4='risk' AND (b.value>=ceiling OR b.value<floor))) ORDER BY b.value DESC,b.seq`,
        period,
        buckets(Date.now())[period],
        query,
        filter,
      );
    }
    case "moderate": {
      const player = text(b.player),
        seq = number(b.seq, 1),
        change = text(b.change);
      text(b.reason, 180);
      if (change === "隐藏成绩" || change === "恢复成绩") {
        const updates = await db.batch(
          ["rank_bests", "rank_model_bests"].map((table) =>
            db
              .prepare(
                `UPDATE ${table} SET suppressed=? WHERE seq=? AND player=?`,
              )
              .bind(Number(change === "隐藏成绩"), seq, player),
          ),
        );
        if (!updates.some((r) => r.meta.changes))
          throw new HttpError(409, "STALE_SCORE", "该成绩已更新，请刷新。");
        return { seq };
      }
      const changes: Record<string, [string, number]> = {
        封禁七天: ["banned_until", Math.floor(Date.now() / 1000) + 604800],
        永久封禁: ["banned_until", 253402300799],
        解除封禁: ["banned_until", 0],
        隐藏昵称: ["mask_name", 1],
        恢复昵称: ["mask_name", 0],
        隐藏头像: ["mask_avatar", 1],
        恢复头像: ["mask_avatar", 0],
      };
      if (!Object.hasOwn(changes, change))
        throw new HttpError(400, "INVALID_INPUT", "未知操作。");
      const [field, value] = changes[change];
      return db
        .prepare(`UPDATE rank_players SET ${field}=? WHERE id=? RETURNING id`)
        .bind(value, player)
        .first();
    }
    case "vouchers": {
      const result = await list(
        `SELECT v.rowid id,hint,batch,product,edition,created,expires,capacity,disabled,(SELECT count(*) FROM redemptions r WHERE r.voucher=v.hash) used FROM vouchers v WHERE instr(batch||hint,?) ORDER BY v.rowid DESC`,
        query,
      );
      return {
        ...result,
        products: products
          .filter(
            (p) =>
              p.planIds.length && p.productId !== "com.komoridev.watermelon",
          )
          .map((p) => ({
            id: p.productId,
            name: p.productName,
            editions: p.editions?.map(({ id, name }) => ({ id, name })) ?? [],
          })),
      };
    }
    case "redemptions":
      return rows(
        `SELECT device,at,order_no FROM redemptions WHERE voucher=(SELECT hash FROM vouchers WHERE rowid=?) ORDER BY at DESC`,
        number(b.id, 1),
      );
    case "void":
      return db
        .prepare("UPDATE vouchers SET disabled=1 WHERE rowid=? RETURNING hint")
        .bind(number(b.id, 1))
        .first();
    default:
      throw new HttpError(404, "NOT_FOUND", "管理接口不存在。");
  }
}
