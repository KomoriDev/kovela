import type { SponsorGroup } from "@kovela/protocol";
import { HttpError } from "./http";

export const sponsorAvatarSource = /^https:\/\/[\w.-]+\.afdiancdn\.com\//i;
const avatarPrefix = "/api/sponsors/avatars/";
const milestones = [24, 12, 6, 3, 2] as const;

// Only count verified Afdian purchases. A sponsor profile alone can be a redemption.
const classified = `WITH classified AS (
        SELECT o.buyer_id, o.buyer_name, o.member_months,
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
        SELECT buyer_id, max(tier) tier, max(buyer_name) order_name,
          coalesce(sum(member_months) FILTER (WHERE tier = 2), 0) months
        FROM classified WHERE tier IS NOT NULL GROUP BY buyer_id
      ), names AS (
        SELECT tier, months, coalesce(nullif(s.name, ''), order_name) nickname,
          CASE WHEN length(s.name) >= 2 THEN s.avatar_key END avatar_key
        FROM buyers LEFT JOIN afdian_sponsors s USING(buyer_id)
      )
      SELECT tier, months, avatar_key, CASE WHEN length(nickname) >= 2 THEN substr(nickname, 1, 1) || '***' ||
        CASE WHEN length(nickname) > 2 THEN substr(nickname, -1) ELSE '' END END AS masked
      FROM names ORDER BY masked COLLATE NOCASE`,
    )
    .all<{ tier: 1 | 2; months: number; masked: string | null; avatar_key: string | null }>();

  const members: SponsorGroup = { items: [], anonymous: 0 };
  const buyers: SponsorGroup = { items: [], anonymous: 0 };
  for (const { tier, months, masked, avatar_key } of results) {
    const group = tier === 2 ? members : buyers;
    if (!masked) {
      group.anonymous++;
      continue;
    }
    const person: SponsorGroup["items"][number] = {
      name: masked,
      avatar: avatar_key ? avatarPrefix + avatar_key : null,
    };
    if (tier === 2) person.badge = milestones.find((threshold) => months >= threshold) ?? 1;
    group.items.push(person);
  }
  return { members, buyers };
}

export async function sponsorAvatar(
  db: D1Database,
  path: string,
  headers: Headers,
  transport: typeof fetch,
) {
  const key = path.slice(avatarPrefix.length);
  if (!/^[a-f0-9]{32}$/.test(key)) throw new HttpError(404, "NOT_FOUND", "头像不存在。");
  // A previously issued URL must stop working if the buyer no longer qualifies.
  const url = await db.prepare(`${classified}
    SELECT s.avatar FROM afdian_sponsors s WHERE s.avatar_key=? AND length(s.name)>=2
    AND EXISTS (SELECT 1 FROM classified c WHERE c.buyer_id=s.buyer_id AND c.tier IS NOT NULL)`)
    .bind(key).first<string>("avatar");
  if (!url || !sponsorAvatarSource.test(url)) throw new HttpError(404, "NOT_FOUND", "头像不存在。");
  const image = await transport(url, { redirect: "manual", signal: AbortSignal.timeout(6000) });
  const type = image.headers.get("content-type")?.split(";")[0].trim().toLowerCase();
  if (image.status !== 200 || !type || !/^image\/(jpeg|png|webp|gif|avif)$/.test(type)) {
    await image.body?.cancel();
    throw new HttpError(502, "AVATAR", "头像暂时不可用。");
  }
  headers.set("Content-Type", type);
  headers.set("Cross-Origin-Resource-Policy", "same-origin");
  headers.set("Cache-Control", "private, max-age=3600");
  return new Response(image.body, { headers });
}
