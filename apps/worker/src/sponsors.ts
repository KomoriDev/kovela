import type { MemberBadge, SponsorGroup } from "@kovela/protocol";
import { HttpError } from "./http";

export const sponsorAvatarSource = /^https:\/\/[\w.-]+\.afdiancdn\.com\//i;
const avatarPrefix = "/api/sponsors/avatars/";
// Lifetime paid months determine tier, but a matching, currently valid plan
// must exist. Check the clock at read time, even between sponsor refreshes.
const badgeTier = `CASE WHEN max(active_member)=1 THEN CASE
  WHEN sum(member_months) >= 24 THEN 24 WHEN sum(member_months) >= 12 THEN 12
  WHEN sum(member_months) >= 6 THEN 6 WHEN sum(member_months) >= 3 THEN 3
  WHEN sum(member_months) >= 2 THEN 2 ELSE 1 END END`;

// Only count verified Afdian purchases. A sponsor profile alone can be a redemption.
const classified = `WITH classified AS (
        SELECT o.order_no, o.buyer_id, o.buyer_name, o.member_months,
          EXISTS (SELECT 1 FROM afdian_sponsors s, json_each(s.plans) plan
            WHERE s.buyer_id=o.buyer_id AND json_extract(plan.value,'$.id')=o.plan_id
            AND (json_extract(plan.value,'$.permanent')=1 OR
              (json_type(plan.value,'$.expires')='integer' AND json_extract(plan.value,'$.expires')>unixepoch()))) AS active_member,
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

// Correlated by indexed buyer ID, so a leaderboard page never groups the full order history.
function badgeFor(buyer: string) {
  return `(${classified} SELECT ${badgeTier} FROM classified WHERE buyer_id=${buyer} AND tier=2)`;
}
export const buyerBadge = badgeFor("i.buyer_id");
export const rankBadge = `CASE WHEN p.badge_hidden=0 AND p.mask_name=0 AND p.mask_avatar=0 THEN
  (SELECT ${badgeFor("link.buyer_id")} FROM rank_memberships link WHERE link.player=p.id) END`;

// A host binding is a display hint, never proof of player ownership. Keep the
// existing link on lookup failure, and never take another player's membership.
export function syncRankMembership(db: D1Database, tokenHash: string, binding: unknown) {
  if (binding === undefined) return [];
  if (binding !== null && (typeof binding !== "string" || !/^[a-f0-9]{32}$/i.test(binding)))
    throw new HttpError(400, "BAD_REQUEST", "爱发电账号格式不正确。");
  const buyer = binding?.toLowerCase() ?? null;
  const manager = `SELECT player FROM rank_sessions WHERE token_hash=?1 AND can_manage=1 AND expires_at>?2`;
  const now = Date.now();
  const statements = [db.prepare(`DELETE FROM rank_memberships
      WHERE player=(${manager}) AND buyer_id IS NOT ?3`).bind(tokenHash, now, buyer)];
  if (buyer) {
    statements.push(db.prepare(`${classified}
      INSERT INTO rank_memberships(player,buyer_id)
      SELECT player,?3 FROM (${manager}) AS manager
      WHERE NOT EXISTS (SELECT 1 FROM rank_memberships WHERE player=manager.player)
        AND EXISTS (SELECT 1 FROM classified WHERE buyer_id=?3 AND tier=2 AND active_member=1)
      ON CONFLICT DO NOTHING`).bind(tokenHash, now, buyer));
  }
  return statements;
}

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
          ${badgeTier} badge
        FROM (SELECT buyer_id, buyer_name, tier, CASE WHEN tier=2 THEN member_months END AS member_months,
          CASE WHEN tier=2 THEN active_member END AS active_member
          FROM classified WHERE tier IS NOT NULL) GROUP BY buyer_id
      ), names AS (
        SELECT tier, badge, coalesce(nullif(s.name, ''), order_name) nickname,
          CASE WHEN length(s.name) >= 2 THEN s.avatar_key END avatar_key
        FROM buyers LEFT JOIN afdian_sponsors s USING(buyer_id)
      )
      SELECT tier, badge, avatar_key, CASE WHEN length(nickname) >= 2 THEN substr(nickname, 1, 1) || '***' ||
        CASE WHEN length(nickname) > 2 THEN substr(nickname, -1) ELSE '' END END AS masked
      FROM names ORDER BY masked COLLATE NOCASE`,
    )
    .all<{ tier: 1 | 2; badge: MemberBadge | null; masked: string | null; avatar_key: string | null }>();

  const members: SponsorGroup = { items: [], anonymous: 0 };
  const buyers: SponsorGroup = { items: [], anonymous: 0 };
  for (const { tier, badge, masked, avatar_key } of results) {
    const group = tier === 2 ? members : buyers;
    if (!masked) {
      group.anonymous++;
      continue;
    }
    const person: SponsorGroup["items"][number] = {
      name: masked,
      avatar: avatar_key ? avatarPrefix + avatar_key : null,
    };
    if (tier === 2 && badge !== null) person.badge = badge;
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
