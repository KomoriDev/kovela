import { number } from "./console";
import { HttpError } from "./http";

// One paid order is counted once. A bundle is not attributed in full to each game.
export async function revenue(db: D1Database, b: Record<string, unknown>) {
  const now = Math.floor(Date.now() / 1000),
    day = 86400,
    today = Math.floor((now + 28800) / day) * day - 28800;
  const date = new Date((today + 28800) * 1000);
  const week = today - ((date.getUTCDay() + 6) % 7) * day;
  const month = today - (date.getUTCDate() - 1) * day;
  const year = Date.UTC(date.getUTCFullYear(), 0, 1) / 1000 - 28800;
  const start = number(b.start ?? month, 0, 4102444800),
    end = number(b.end ?? today + day, 1, 4102444800);
  if (end <= start || end - start > 366 * day)
    throw new HttpError(400, "DATE", "请选取不超过 366 天的有效日期区间。");
  const scope = `FROM sales_orders WHERE payment_status=2 AND sale_at>=?1 AND sale_at<?2`;
  const metrics = `count(*) n,count(amount_cents) known,coalesce(sum(amount_cents),0) cents,count(*) FILTER(WHERE amount_cents>0) paid,count(*) FILTER(WHERE amount_cents=0) free,count(*) FILTER(WHERE redeemed=1) redeemed,coalesce(sum(discount_cents),0) discounts`;
  const by = (group: string) =>
    db
      .prepare(
        `SELECT ${group} label,${metrics} ${scope} GROUP BY label ORDER BY label`,
      )
      .bind(start, end);
  const [
    periods,
    current,
    previous,
    cohorts,
    days,
    hours,
    months,
    products,
    skus,
  ] = await db.batch([
    db
      .prepare(
        `WITH ranges(label,start,end) AS (VALUES ('今日',?1,?2),('昨日',?3,?1),('本周',?4,?2),('本月',?5,?2),('今年',?6,?2),('累计',0,?2)) SELECT label,count(order_no) n,count(amount_cents) known,coalesce(sum(amount_cents),0) cents FROM ranges LEFT JOIN sales_orders ON sale_at>=start AND sale_at<end AND payment_status=2 GROUP BY label`,
      )
      .bind(today, today + day, today - day, week, month, year),
    db
      .prepare(
        `SELECT ${metrics},count(*) FILTER(WHERE created_at IS NULL) estimated ${scope}`,
      )
      .bind(start, end),
    db.prepare(`SELECT ${metrics} ${scope}`).bind(start - (end - start), start),
    db
      .prepare(
        `WITH buyers AS (SELECT buyer_id,min(sale_at) first_paid,sum(CASE WHEN sale_at>=?1 THEN 1 ELSE 0 END) purchases,sum(CASE WHEN sale_at>=?1 THEN amount_cents ELSE 0 END) spend FROM sales_orders WHERE payment_status=2 AND amount_cents>0 AND sale_at<?2 GROUP BY buyer_id) SELECT count(*) buyers,count(*) FILTER(WHERE purchases>1) repeat_buyers,count(*) FILTER(WHERE first_paid>=?1) newcomers,coalesce(sum(spend) FILTER(WHERE first_paid>=?1),0) new_cents FROM buyers WHERE purchases>0`,
      )
      .bind(start, end),
    by(`strftime('%Y-%m-%d',sale_at,'unixepoch','+8 hours')`),
    by(`strftime('%H',sale_at,'unixepoch','+8 hours')`),
    by(`strftime('%Y-%m',sale_at,'unixepoch','+8 hours')`),
    db
      .prepare(
        `WITH sales AS (SELECT * ${scope}), attribution AS (SELECT o.order_no,o.amount_cents,CASE WHEN count(m.product_id)>1 THEN '组合订单（不拆分）' ELSE coalesce(max(m.product_name),nullif(o.title,''),'未匹配商品') END label FROM sales o LEFT JOIN sale_products m USING(order_no) GROUP BY o.order_no) SELECT label,count(*) n,count(amount_cents) known,coalesce(sum(amount_cents),0) cents FROM attribution GROUP BY label ORDER BY cents DESC`,
      )
      .bind(start, end),
    db
      .prepare(
        `WITH sales AS (SELECT * ${scope}), attribution AS (SELECT amount_cents,CASE WHEN json_array_length(skus)>1 THEN '多个型号（不拆分）' WHEN json_array_length(skus)=0 THEN '无型号明细' ELSE coalesce(nullif(json_extract(skus,'$[0].name'),''),json_extract(skus,'$[0].id')) END label,(SELECT sum(json_extract(value,'$.quantity')) FROM json_each(skus)) units,CASE WHEN json_array_length(skus)=1 THEN json_extract(skus,'$[0].id') END sku FROM sales) SELECT label,sku,count(*) n,count(amount_cents) known,coalesce(sum(amount_cents),0) cents,sum(units) units FROM attribution GROUP BY label,sku ORDER BY cents DESC`,
      )
      .bind(start, end),
  ]);
  return {
    periods: periods.results,
    current: current.results[0],
    previous: previous.results[0],
    cohorts: cohorts.results[0],
    days: days.results,
    hours: hours.results,
    months: months.results,
    products: products.results,
    skus: skus.results,
  };
}
