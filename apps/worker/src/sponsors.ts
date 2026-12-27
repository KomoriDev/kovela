// Only count verified Afdian purchases. A sponsor profile alone can be a redemption.
const classified = `WITH classified AS (
        SELECT o.buyer_id, o.buyer_name,
          CASE
            WHEN o.matches <> '[]' THEN 1
            WHEN p.plan_id IS NOT NULL AND (p.sku_ids = '' OR EXISTS (
              SELECT 1 FROM json_each(o.skus) sku
              WHERE json_extract(sku.value, '$.quantity') > 0
                AND instr(',' || p.sku_ids || ',', ',' || json_extract(sku.value, '$.id') || ',')
            )) THEN 1
            WHEN o.product_type = 0 AND p.plan_id IS NULL THEN 2
          END AS tier
        FROM afdian_orders o LEFT JOIN astrobox_plans p USING(plan_id)
        WHERE o.payment_status = 2 AND o.amount_cents > 0 AND o.redeemed = 0 AND o.plan_id <> ''
      )`;

export function sponsorCount(db: D1Database) {
  return db
    .prepare(`${classified} SELECT count(DISTINCT buyer_id) AS count FROM classified WHERE tier IS NOT NULL`)
    .first<{ count: number }>();
}

export async function publicSponsors(db: D1Database) {
  const { results } = await db
    .prepare(
      `${classified}, buyers AS (
        SELECT buyer_id, max(tier) tier, max(buyer_name) order_name
        FROM classified WHERE tier IS NOT NULL GROUP BY buyer_id
      ), names AS (
        SELECT tier, coalesce(nullif(s.name, ''), order_name) nickname
        FROM buyers LEFT JOIN afdian_sponsors s USING(buyer_id)
      )
      SELECT tier, CASE WHEN length(nickname) >= 2 THEN substr(nickname, 1, 1) || '***' ||
        CASE WHEN length(nickname) > 2 THEN substr(nickname, -1) ELSE '' END END AS masked
      FROM names ORDER BY masked COLLATE NOCASE`,
    )
    .all<{ tier: 1 | 2; masked: string | null }>();

  const members = { names: [] as string[], anonymous: 0 };
  const buyers = { names: [] as string[], anonymous: 0 };
  for (const { tier, masked } of results) {
    const group = tier === 2 ? members : buyers;
    if (masked) group.names.push(masked);
    else group.anonymous++;
  }
  return { members, buyers };
}
