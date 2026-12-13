import type { ProductConfig } from "@kovela/protocol";
import { digest, randomToken, HttpError } from "./http";
import { number, text } from "./console";
import type { Entitlement } from "./index";

export async function generate(
  db: D1Database,
  b: Record<string, unknown>,
  products: ProductConfig[],
) {
  const product = products.find(
    (p) =>
      p.productId === b.product &&
      p.planIds.length &&
      p.productId !== "com.komoridev.watermelon",
  );
  if (
    !product ||
    (product.editions?.length
      ? !product.editions.some((e) => e.id === b.edition)
      : !!b.edition)
  )
    throw new HttpError(400, "INVALID_PRODUCT", "请选择可签发的应用和档位。");
  const count = number(b.count, 1, 100),
    capacity = number(b.capacity, 1, 100),
    expires = number(
      b.expires,
      Math.floor(Date.now() / 1000) + 60,
      253402300799,
    ),
    batch = text(b.batch, 60);
  const codes = Array.from(
    { length: count },
    () =>
      `KV-${randomToken().slice(0, 32).toUpperCase().match(/.{8}/g)!.join("-")}`,
  );
  const hashes = await Promise.all(codes.map((code) => digest(code)));
  await db.batch(
    codes.map((code, i) =>
      db
        .prepare(
          "INSERT INTO vouchers(hash,hint,batch,product,edition,created,expires,capacity) VALUES(?,?,?,?,?,unixepoch(),?,?)",
        )
        .bind(
          hashes[i],
          code.slice(-8),
          batch,
          product.productId,
          b.edition || null,
          expires,
          capacity,
        ),
    ),
  );
  return { codes };
}
export async function claim(
  db: D1Database,
  code: string,
  device: string,
  products: ProductConfig[],
  check: (product: ProductConfig, edition: string | null) => Promise<void>,
) {
  const hash = await digest(code.trim().toUpperCase());
  const gift = await db
    .prepare("SELECT product,edition FROM vouchers WHERE hash=?")
    .bind(hash)
    .first<{ product: string; edition: string | null }>();
  const product = products.find(
    (p) => p.productId === gift?.product && p.planIds.length,
  );
  const invalid = new HttpError(
    409,
    "INVALID_VOUCHER",
    "兑换码无效、已过期或名额已用完。",
  );
  if (
    !gift ||
    !product ||
    (gift.edition && !product.editions?.some((e) => e.id === gift.edition))
  )
    throw invalid;
  await check(product, gift.edition);
  // Reserve a slot and create its entitlement in one transaction. Repeated claims from
  // this device recover the same order, even if the HTTP response was lost.
  const order = "gift:" + crypto.randomUUID();
  const result = await db.batch<Entitlement>([
    db
      .prepare(
        `INSERT OR IGNORE INTO redemptions(voucher,device,at,order_no) SELECT hash,?,unixepoch(),? FROM vouchers WHERE hash=? AND disabled=0 AND expires>unixepoch() AND capacity>(SELECT count(*) FROM redemptions WHERE voucher=?)`,
      )
      .bind(device, order, hash, hash),
    db
      .prepare(
        `INSERT INTO purchases(order_no,buyer_id,plan_id,payment_status,updated_at,recorded_at) SELECT order_no,'gift','gift',0,at,at FROM redemptions WHERE order_no=?`,
      )
      .bind(order),
    db
      .prepare(
        `INSERT INTO entitlements(license_id,order_no,product_id,product_name,edition,updated_at) SELECT ?,order_no,?,?,?,at FROM redemptions WHERE order_no=?`,
      )
      .bind(
        crypto.randomUUID(),
        product.productId,
        product.productName,
        gift.edition,
        order,
      ),
    db
      .prepare(
        `SELECT e.*,p.buyer_id FROM redemptions r JOIN entitlements e USING(order_no) JOIN purchases p USING(order_no) WHERE r.voucher=? AND r.device=?`,
      )
      .bind(hash, device),
  ]);
  const entitlement = result[3].results[0];
  if (!entitlement) throw invalid;
  return { product, entitlement };
}
