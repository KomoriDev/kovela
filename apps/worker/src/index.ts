import { Context } from "cordis";
import { rankRequest, rankPrefix, pruneRank } from "./kovela-rank";
import { adminRankGames, saveRankGame } from "./rank-catalog";
import { HttpError, digest, randomToken } from "./http";
import { activeNotices, audited, consoleData, measure, text } from './console';
import { claim, generate } from './vouchers';
import { importStep, orderSnapshot, scheduleImport, startImport, storeOrders, syncMembership } from './afdian-sync';
import { creatorData, sendSupport } from './creator';
import { canImport, d1Usage } from './d1-usage';
import { publicSponsors, sponsorAvatar, sponsorCount } from "./sponsors";
import { astroboxRelay, manageRelay } from "./astrobox";
import AfdianService, {
  AfdianError,
  verifyWebhookSignature,
  type AfdianOrder,
} from "@kovela/afdian";
import { signLicense } from "@kovela/license/signing";
import {
  PLUGIN_NAME,
  type ProductConfig,
  type ProductEdition,
  type OfflineLicense,
} from "@kovela/protocol";

export interface Env {
  DB: D1Database;
  ASSETS?: Fetcher;
  PUBLIC_ORIGIN: string;
  DEV_MODE?: string;
  PRODUCTS?: ProductConfig[] | string;
  AFDIAN_USER_ID: string;
  AFDIAN_TOKEN: string;
  LICENSE_SIGNING_SEED: string;
  WEBHOOK_TOKEN: string;
  ADMIN_KEY?: string;
  CLOUDFLARE_ACCOUNT_ID?: string;
  CLOUDFLARE_ANALYTICS_TOKEN?: string;
  TURNSTILE_SITE_KEY?: string;
  TURNSTILE_SECRET_KEY?: string;
  AFDIAN_WEBHOOK_PUBLIC_KEY?: string;
}
export interface Entitlement {
  order_no: string;
  buyer_id: string;
  product_id: string;
  product_name: string;
  license_id: string;
  device_id: string | null;
  license_token: string | null;
  issued_at: number | null;
  state: "ready" | "issued" | "activated" | "failed";
  // 型号编号（没有型号的商品为 NULL）与是否为补差价升级授权（0/1）。
  edition: string | null;
  upgrade: number;
}
interface Session {
  handoff_hash: string;
  license_id: string;
  expires_at: number;
  status_expires_at: number;
  device_id: string | null;
  request_id: string | null;
  receipt_hash: string | null;
  receipt_expires_at: number | null;
  verified_at: number | null;
}
interface Outbox {
  id: string;
  recipient: string;
  content: string;
  attempts: number;
}
const encoder = new TextEncoder();
const now = () => Math.floor(Date.now() / 1000);
const productIdPattern = /^[a-z][a-z0-9_]*(?:\.[a-z][a-z0-9_]*)+$/;
const loopbackHosts: Record<string, true> = {
  localhost: true,
  "127.0.0.1": true,
  "[::1]": true,
};

function localDevelopment(env: Env, url: URL, configured: URL) {
  return (
    env.DEV_MODE === "true" &&
    Object.hasOwn(loopbackHosts, url.hostname) &&
    Object.hasOwn(loopbackHosts, configured.hostname) &&
    configured.origin === env.PUBLIC_ORIGIN
  );
}

function allowedOrigin(env: Env, url: URL, origin: string) {
  if (origin === env.PUBLIC_ORIGIN) return true;
  if (env.DEV_MODE !== "true") return false;
  try {
    const configured = new URL(env.PUBLIC_ORIGIN);
    if (!localDevelopment(env, url, configured)) return false;
    const source = new URL(origin);
    return (
      source.origin === origin &&
      Object.hasOwn(loopbackHosts, source.hostname) &&
      source.protocol === configured.protocol &&
      source.port === configured.port
    );
  } catch {
    return false;
  }
}

// 签发的会话只要还在这个窗口内，就直接沿用查询订单时核过的爱发电结论。
// 用户的实际节奏是查询后几秒内点激活；把窗口放长只会让「签发」白等一次
// 外呼，放短则等于每次激活都重新核对一遍。
const VERIFIED_SESSION_SECONDS = 120;
// 创作者自用的合成订单号前缀；真实爱发电订单号只有数字，不会撞上。
const CREATOR_ORDER_PREFIX = "creator:";
// 爱发电的 Webhook 官方说明「如果服务器异常，不保证能及时推送」。丢一单就少了
// 购买记录、教学私信，账号激活也看不到商品，所以另起一个 15 分钟（wrangler.jsonc
// 里的第二个触发器）的定时任务，把爱发电那边已经成立的订单重放一遍，走的仍是
// Webhook 那条落库路径。
// 每分钟的触发器只做私信重试与清理：补单挂在上面等于每分钟问一次订单列表。
const OUTBOX_CRON = "* * * * *";
// 一页 50 单，一页就够覆盖本店的成交节奏；第二页是忙时的余量。
const RECONCILE_PAGES = 2;
// 单次补单上限：一次 cron 的请求数有上限，私信还有频率限制，剩下的下一轮接着
// 补。正常节奏下每轮也就一两单。
const RECONCILE_LIMIT = 20;
// 账号激活一次最多向爱发电复核几份候选订单。
const ACCOUNT_CHECKS = 3;
function oneLine(value: string, maximum = 80) {
  return value
    .replace(/[\u0000-\u001f]/g, " ")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, maximum);
}
// 私信发不出去要留下能查的痕迹：错误码加上游原话。爱发电把拒收理由放在 em 里
// （例如「私信内容不能包含尖括号」），只看 attempts 永远猜不到。
function failureDetail(error: unknown) {
  const text =
    error instanceof AfdianError
      ? error.code + (error.detail ? ": " + error.detail : "")
      : error instanceof Error
        ? error.name + ": " + error.message
        : "UNKNOWN";
  return text.slice(0, 200);
}
function chinaTime(unix: number) {
  return new Intl.DateTimeFormat("sv-SE", {
    timeZone: "Asia/Shanghai",
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hourCycle: "h23",
  })
    .format(new Date(unix * 1000))
    .replace("T", " ");
}
function purchaseGuide(names: string[], orderNo: string, notes: string[] = []) {
  const labels = names.map((name) => oneLine(name)).filter(Boolean);
  const list = labels
    .map((name, index) => `${index + 1}. 【${name}】\n👉 ${orderNo}`)
    .join("\n");
  return [
    "【Kovela】",
    `感谢您购买 ${labels.join("、")}`,
    "为你分配商品激活订单号：",
    list,
    "",
    ...(names.includes("合成大西瓜图片自定义")
      ? ["合成大西瓜：打开 AstroBox 的「合成大西瓜自定义工具」插件，登录并绑定购买商品的爱发电账号，验证后即可导入自定义图片。",
        ...(names.some((name) => name !== "合成大西瓜图片自定义") ? ["其他应用请在 Kovela 插件中输入订单号完成激活。"] : [])]
      : ["请打开 AstroBox 的 Kovela 插件，选择对应应用并输入订单号完成激活。"]),
    ...notes.map((note) => oneLine(note, 120)),
    "",
    "--------",
    "",
    // 爱发电拒收含尖括号的私信（ec 400001），所以这里和激活回执都不用 `>` 引用。
    "· 售后群：993666186",
    "· 更多商品：https://afdian.com/a/komoridev",
    "· 作者开学中，若不能及时回复请耐心等待，没有跑路的风险",
  ].join("\n");
}
function activationNotice(input: {
  result: string;
  productName: string;
  orderNo: string;
  deviceId: string;
  deviceModel: string;
  ip: string;
  activatedAt: number;
}) {
  const productName = oneLine(input.productName);
  if (input.result !== "activated") {
    return `【Kovela】\n${productName} 本次激活未完成，请查看手环提示后重试。\n订单：${input.orderNo}\n设备码：${input.deviceId}`;
  }
  return [
    "【Kovela】",
    "",
    `感谢您使用 Kovela 激活系统，你已成功激活 ${productName}`,
    "",
    `· 软件名称：${productName}`,
    `· 激活时间：${chinaTime(input.activatedAt)}`,
    `· 设备型号：${input.deviceModel || "未上报"}`,
    `· 设备码：${input.deviceId}`,
    `· 操作IP：${input.ip}`,
    "",
    "温馨提示：若本次操作非本人执行，请及时核查账号与设备安全",
  ].join("\n");
}
function operatorIp(request: Request) {
  const value = request.headers.get("CF-Connecting-IP") ?? "";
  return /^[0-9a-fA-F:.]+$/.test(value) && value.length <= 64 ? value : "未知";
}
function deviceModelOf(body: Record<string, unknown>) {
  return typeof body.deviceModel === "string" ? oneLine(body.deviceModel) : "";
}

// 宿主安装标识（Level 4 `os.device-id`）只用于限流与排查：不是硬件序列号，
// 清除 AstroBox 数据后会变，格式不对就当没带。
const HOST_INSTALL_PATTERN = /^ab-install-[a-f0-9]{32}$/;

const SKU_ID_PATTERN = /^[A-Za-z0-9_-]{1,128}$/;
const EDITION_ID_PATTERN = /^[a-z][a-z0-9-]{0,31}$/;
const chars = (value: string) => [...value].length;
function skuIdList(values: unknown): values is string[] {
  return (
    Array.isArray(values) &&
    values.every((value) => typeof value === "string" && SKU_ID_PATTERN.test(value))
  );
}
function skuNameList(values: unknown): values is string[] {
  return (
    Array.isArray(values) &&
    values.every(
      (value) =>
        typeof value === "string" && !!value.trim() && chars(value) <= 40,
    )
  );
}
// 型号配置：可选，非空数组，按档位从低到高排列。每个型号至少要有一个能匹配的
// SKU（普通或升级），第一个型号不能有升级 SKU（没有更低的档位可升）。
function validEditions(product: ProductConfig): boolean {
  const editions: unknown = product.editions;
  if (editions === undefined) return true;
  if (!Array.isArray(editions) || !editions.length) return false;
  const ids = new Set<string>();
  return editions.every((edition: ProductEdition, index) => {
    if (
      !edition ||
      typeof edition !== "object" ||
      typeof edition.id !== "string" ||
      !EDITION_ID_PATTERN.test(edition.id) ||
      ids.has(edition.id) ||
      typeof edition.name !== "string" ||
      !edition.name.trim() ||
      chars(edition.name) > 20 ||
      // 展示名「商品（型号）」要能放进插件的 80 字标签。
      chars(product.productName) + chars(edition.name) + 2 > 80
    )
      return false;
    ids.add(edition.id);
    const lists = [
      [edition.skuIds, skuIdList],
      [edition.skuNames, skuNameList],
      [edition.upgradeSkuIds, skuIdList],
      [edition.upgradeSkuNames, skuNameList],
    ] as const;
    if (!lists.every(([values, valid]) => values === undefined || valid(values)))
      return false;
    const upgrades =
      (edition.upgradeSkuIds?.length ?? 0) + (edition.upgradeSkuNames?.length ?? 0);
    const plain = (edition.skuIds?.length ?? 0) + (edition.skuNames?.length ?? 0);
    return (index === 0 ? upgrades === 0 : true) && plain + upgrades > 0;
  });
}

interface EditionMatch {
  edition: ProductEdition;
  rank: number;
  // 只经由补差价升级 SKU 命中：首次绑定要求设备已有更低型号。
  upgrade: boolean;
}
function skuHit(
  order: AfdianOrder,
  ids: string[] | undefined,
  names: string[] | undefined,
) {
  const wanted = (names ?? []).map((name) => name.trim());
  return !!order.sku_detail?.some(
    (sku) =>
      sku.count > 0 &&
      (!!ids?.includes(sku.sku_id) ||
        (typeof sku.name === "string" && wanted.includes(sku.name.trim()))),
  );
}
// 订单对应的型号：取命中的最高档位。最高档位只由升级 SKU 命中时是升级授权；
// 但同一订单里同时买了更低档位的普通 SKU（基础版和升级包一起下单）时，基础就在
// 这单里，按普通授权处理。没有型号的商品返回 null。
function orderEdition(order: AfdianOrder, product: ProductConfig): EditionMatch | null {
  const editions = product.editions ?? [];
  const plain = editions.map((edition) => skuHit(order, edition.skuIds, edition.skuNames));
  for (let rank = editions.length - 1; rank >= 0; rank -= 1) {
    const edition = editions[rank];
    if (plain[rank]) return { edition, rank, upgrade: false };
    if (skuHit(order, edition.upgradeSkuIds, edition.upgradeSkuNames))
      return { edition, rank, upgrade: !plain.slice(0, rank).some(Boolean) };
  }
  return null;
}
function editionRank(product: ProductConfig, edition: string | null | undefined) {
  return edition ? (product.editions ?? []).findIndex((item) => item.id === edition) : -1;
}
// 插件列表、私信里的商品名带上型号，买家能看到自己买的是哪一档。
function productLabel(product: ProductConfig, edition: string | null | undefined) {
  const name = product.editions?.find((item) => item.id === edition)?.name;
  return name ? `${product.productName}（${name}）` : product.productName;
}
// 升级授权可以接在任意更低型号上：提示里列出它们，如「普通版」。
function lowerEditionNames(product: ProductConfig, rank: number) {
  return (product.editions ?? [])
    .slice(0, Math.max(rank, 0))
    .map((edition) => edition.name)
    .join("或");
}
function highestEdition(product: ProductConfig) {
  return product.editions?.[product.editions.length - 1]?.id ?? null;
}

function catalog(env: Env): ProductConfig[] {
  let products: unknown = env.PRODUCTS ?? [];
  try {
    if (typeof products === "string") products = JSON.parse(products);
    if (!Array.isArray(products)) throw new Error();
    const ids = new Set<string>();
    for (const product of products) {
      if (
        !product ||
        typeof product !== "object" ||
        typeof product.productId !== "string" ||
        product.productId.length > 128 ||
        !productIdPattern.test(product.productId) ||
        ids.has(product.productId) ||
        typeof product.productName !== "string" ||
        !product.productName.trim() ||
        product.productName.length > 80 ||
        typeof product.purchaseUrl !== "string" ||
        (product.purchaseUrl !== "" &&
          new URL(product.purchaseUrl).protocol !== "https:") ||
        ![product.planIds, product.skuIds].every((values) => skuIdList(values)) ||
        !validEditions(product)
      )
        throw new Error();
      ids.add(product.productId);
    }
    return products;
  } catch {
    throw new HttpError(
      503,
      "NOT_CONFIGURED",
      "商品目录配置不正确，请联系创作者。",
    );
  }
}

function availableProduct(
  products: ProductConfig[],
  productId: string,
): ProductConfig {
  const product = products.find((product) => product.productId === productId);
  if (!product?.planIds.length)
    throw new HttpError(
      404,
      "PRODUCT_NOT_AVAILABLE",
      "该应用尚未开放购买验证。",
    );
  return product;
}

function matchesProduct(order: AfdianOrder, product: ProductConfig): boolean {
  return (
    product.planIds.includes(order.plan_id) &&
    (product.skuIds.length === 0 ||
      !!order.sku_detail?.some(
        (sku) => product.skuIds.includes(sku.sku_id) && sku.count > 0,
      )) &&
    // 配了型号的商品，订单必须命中某个型号的 SKU（普通或升级）才算买了它。
    (!product.editions?.length || orderEdition(order, product) !== null)
  );
}

function identifyProducts(products: ProductConfig[], order: AfdianOrder) {
  return products.filter(product => matchesProduct(order, product)).map(product => {
    const edition = orderEdition(order, product)?.edition.id ?? null;
    return {id:product.productId,name:productLabel(product,edition),edition};
  });
}

function requireString(
  body: Record<string, unknown>,
  field: string,
  pattern: RegExp,
): string {
  const value = body[field];
  if (typeof value !== "string" || !pattern.test(value))
    throw new HttpError(400, "INVALID_INPUT", "请求参数不正确，请重新操作。");
  return value;
}
async function bodyOf(
  request: Request,
  webhook?: { raw: string },
): Promise<Record<string, unknown>> {
  if (
    !webhook &&
    !request.headers
      .get("content-type")
      ?.toLowerCase()
      .startsWith("application/json")
  )
    throw new HttpError(415, "CONTENT_TYPE", "请使用 JSON 请求。");
  const reader = request.body?.getReader();
  if (!reader) throw new HttpError(400, "INVALID_JSON", "请求内容为空。");
  const chunks: Uint8Array[] = [];
  let length = 0;
  for (;;) {
    const part = await reader.read();
    if (part.done) break;
    length += part.value.byteLength;
    if (length > 16384) {
      await reader.cancel();
      throw new HttpError(413, "BODY_TOO_LARGE", "请求内容过长。");
    }
    chunks.push(part.value);
  }
  const bytes = new Uint8Array(length);
  let offset = 0;
  for (const chunk of chunks) {
    bytes.set(chunk, offset);
    offset += chunk.length;
  }
  try {
    const raw = new TextDecoder().decode(bytes);
    if (webhook) webhook.raw = raw;
    const value: unknown = JSON.parse(raw);
    if (!value || typeof value !== "object" || Array.isArray(value))
      throw new Error();
    return value as Record<string, unknown>;
  } catch {
    throw new HttpError(400, "INVALID_JSON", "请求内容格式错误。");
  }
}

// Provider transport is injectable so the actual Worker/D1 flow can be exercised without real purchases.
export function createWorker(
  providerFetch: typeof fetch = globalThis.fetch.bind(globalThis),
) {
  function provider(env: Env, ctx: Context) {
    if (!env.AFDIAN_TOKEN || !/^[a-f0-9]{32}$/i.test(env.AFDIAN_USER_ID ?? ""))
      throw new HttpError(
        503,
        "NOT_CONFIGURED",
        "授权服务尚未配置完成，请联系创作者。",
      );
    return new AfdianService(ctx, {
      userId: env.AFDIAN_USER_ID,
      token: env.AFDIAN_TOKEN,
      fetch: providerFetch,
    });
  }
  async function limit(
    env: Env,
    key: string,
    maximum: number,
    seconds: number,
  ) {
    const time = now();
    const row = await env.DB.prepare(
      "INSERT INTO rate_limits(key,count,expires_at) VALUES(?,1,?) ON CONFLICT(key) DO UPDATE SET count=CASE WHEN expires_at<=? THEN 1 ELSE count+1 END, expires_at=CASE WHEN expires_at<=? THEN excluded.expires_at ELSE expires_at END RETURNING count",
    )
      .bind(key, time + seconds, time, time)
      .first<{ count: number }>();
    if (!row || row.count > maximum)
      throw new HttpError(429, "RATE_LIMITED", "操作过于频繁，请稍后重试。");
  }
  async function eligible(
    api: AfdianService,
    orderNo: string,
    pending?: "pending",
  ): Promise<AfdianOrder> {
    const order = await api.getOrder(orderNo);
    if (!order)
      throw new HttpError(
        pending ? 503 : 404,
        pending ? "ORDER_NOT_FOUND" : "ORDER_NOT_ELIGIBLE",
        pending
          ? "订单尚未同步，请稍后重试。"
          : "未找到符合条件的有效订单，请核对订单号和购买商品。",
      );
    if (order.status !== 2 || !/^\d+(?:\.\d{1,2})?$/.test(order.total_amount))
      throw new HttpError(
        404,
        "ORDER_NOT_ELIGIBLE",
        "未找到符合条件的有效订单，请核对订单号和购买商品。",
      );
    return order;
  }
  async function deliverPurchaseGuide(
    env: Env,
    api: AfdianService,
    order: AfdianOrder,
    purchased: ProductConfig[],
    source = '订单核验通过',
    verified = true,
  ) {
    const anchor = purchased[0];
    if (!anchor) return;
    const editions = purchased.map((product) => orderEdition(order, product));
    const labels = purchased.map((product, index) =>
      productLabel(product, editions[index]?.edition.id),
    );
    const notes = purchased.flatMap((product, index) => {
      const match = editions[index];
      if (!match?.upgrade) return [];
      return [
        `${labels[index]}为升级订单：请在已激活${lowerEditionNames(product, match.rank)}的同一台手环上激活。`,
      ];
    });
    const guide=purchaseGuide(labels,order.out_trade_no,notes);
    const template=await env.DB.prepare('SELECT content FROM guide_template').first<string>('content');
    await env.DB.batch([
      env.DB.prepare(
        'INSERT INTO purchases(order_no,buyer_id,plan_id,payment_status,updated_at,amount_cents,recorded_at) VALUES(?,?,?,?,?,?,?) ON CONFLICT(order_no) DO UPDATE SET payment_status=excluded.payment_status,updated_at=excluded.updated_at,amount_cents=excluded.amount_cents',
      ).bind(
        order.out_trade_no,
        order.user_id,
        order.plan_id,
        order.status,
        now(),
        Math.round(Number(order.total_amount)*100),now(),
      ),
      ...(verified ? orderSnapshot(env.DB,order,identifyProducts(purchased,order)) : []),
      env.DB.prepare('INSERT INTO order_events(order_no,at,event) VALUES(?,?,?)').bind(order.out_trade_no,now(),source),
      // 型号只在还没签发时随订单刷新：已签发的令牌里写死了型号，库里要与之一致。
      ...purchased.map((product, index) =>
        env.DB.prepare(
          "INSERT INTO entitlements(license_id,order_no,product_id,product_name,updated_at,edition,upgrade) VALUES(?,?,?,?,?,?,?) ON CONFLICT(order_no,product_id) DO UPDATE SET product_name=excluded.product_name,edition=CASE WHEN license_token IS NULL THEN excluded.edition ELSE edition END,upgrade=CASE WHEN license_token IS NULL THEN excluded.upgrade ELSE upgrade END",
        ).bind(
          crypto.randomUUID(),
          order.out_trade_no,
          product.productId,
          labels[index],
          now(),
          editions[index]?.edition.id ?? null,
          editions[index]?.upgrade ? 1 : 0,
        ),
      ),
      env.DB.prepare(
        "INSERT OR IGNORE INTO outbox(id,license_id,result,recipient,content,next_attempt) SELECT ?,license_id,'guide',?,?,? FROM entitlements WHERE order_no=? AND product_id=?",
      ).bind(
        "guide:" + order.out_trade_no,
        order.user_id,
        template ? template.replace('{引导}',()=>guide) : guide,
        now(),
        order.out_trade_no,
        anchor.productId,
      ),
    ]);
    await flushOutbox(env, api);
  }
  // 补单：把爱发电上最近成交、但本地没有购买记录的订单补成正常订单。Webhook
  // 丢一单就少一条 purchases/entitlements 和一条教学私信，买家不上报订单号就
  // 永远拿不到货；这里从爱发电的订单列表把漏掉的补回来。
  //
  // 复用 deliverPurchaseGuide，所以和 Webhook 重复处理是安全的：purchases 与
  // entitlements 都是幂等写入，私信 outbox 主键是 guide:<订单号>，先到先得。
  async function reconcileOrders(
    env: Env,
    api: AfdianService,
    products: ProductConfig[],
  ) {
    let remaining = RECONCILE_LIMIT;
    let pages = 0;
    let seen = 0;
    let backfilled = 0;
    try {
      for (let page = 1; page <= RECONCILE_PAGES && remaining > 0; page += 1) {
        const {list:orders} = await api.orderPage(page);
        pages += 1;
        seen += orders.length;
        // Reporting is independent of delivery. A malformed analytics row must not stop order reconciliation.
        try {
          if (await env.DB.prepare('SELECT auto_sync FROM afdian_settings WHERE id=1').first('auto_sync')) {
            await storeOrders(env.DB, orders, o => identifyProducts(products, o), api);
            await env.DB.prepare('UPDATE afdian_settings SET last_auto=unixepoch() WHERE id=1').run();
          }
        } catch {
          console.error('Afdian reporting refresh failed');
        }
        const paid = orders.filter(
          (order) =>
            /^\d{16,32}$/.test(order.out_trade_no) &&
            order.status === 2 &&
            /^\d+(?:\.\d{1,2})?$/.test(order.total_amount) &&
            products.some((product) => matchesProduct(order, product)),
        );
        if (!paid.length) break;
        const known = new Set(
          (
            await env.DB.prepare(
              "SELECT order_no FROM purchases WHERE order_no IN (" +
                paid.map(() => "?").join(",") +
                ")",
            )
              .bind(...paid.map((order) => order.out_trade_no))
              .all<{ order_no: string }>()
          ).results.map((row) => row.order_no),
        );
        const missing = paid.filter((order) => !known.has(order.out_trade_no));
        // 这一页没有漏单就停：分页按创建时间倒序，更旧的页只可能是更早的成交，
        // 而更早的成交上一轮已经扫过。
        if (!missing.length) break;
        for (const order of missing.slice(0, remaining)) {
          await deliverPurchaseGuide(
            env,
            api,
            order,
            products.filter((product) => matchesProduct(order, product)),
            '自动扫描补录',
          );
          remaining -= 1;
          backfilled += 1;
        }
      }
    } catch (error) {
      await recordSweep(env, failureDetail(error), pages, seen, backfilled);
      throw error;
    }
    await recordSweep(env, "", pages, seen, backfilled);
  }
  // 补单没人盯着：跑没跑、看见多少单、补了几单，事后只能靠这张单行表回答。
  async function recordSweep(
    env: Env,
    error: string,
    pages: number,
    seen: number,
    backfilled: number,
  ) {
    const values=[now(),pages,seen,backfilled,error];
    await env.DB.batch([
      env.DB.prepare('INSERT OR REPLACE INTO reconcile_runs(id,ran_at,pages,seen,backfilled,error) VALUES(1,?,?,?,?,?)').bind(...values),
      env.DB.prepare('INSERT INTO sweeps(ran_at,pages,seen,backfilled,error) VALUES(?,?,?,?,?)').bind(...values),
      env.DB.prepare('DELETE FROM sweeps WHERE id<=(SELECT max(id)-3000 FROM sweeps)'),
      env.DB.prepare('DELETE FROM api_metrics WHERE hour<unixepoch()/3600-168'),
    ]);
  }
  // 不同买家的手环可能返回相同设备码。升级和防降级只看该买家在本机的
  // 同一应用授权；买家取自订单，兑换记录使用独立的 gift 身份。
  async function heldEditions(
    env: Env,
    product: ProductConfig,
    deviceId: string,
    buyerId: string,
  ): Promise<{ license_id: string; rank: number }[]> {
    if (!product.editions?.length) return [];
    const rows = await env.DB.prepare(
      `SELECT e.license_id,e.edition FROM entitlements e JOIN purchases p USING(order_no)
       WHERE e.product_id=? AND e.device_id=? AND p.buyer_id=? COLLATE NOCASE
         AND e.edition IS NOT NULL AND (p.payment_status=2 OR e.order_no LIKE ? OR e.order_no LIKE 'gift:%')`,
    )
      .bind(product.productId, deviceId, buyerId, CREATOR_ORDER_PREFIX + "%")
      .all<{ license_id: string; edition: string }>();
    return rows.results.map((row) => ({
      license_id: row.license_id,
      rank: editionRank(product, row.edition),
    }));
  }
  // 型号规则，返回拒绝理由（null 表示放行）：
  // - 防降级：设备已持有更高型号时，不再签发（含重发）更低型号——手环只存一份
  //   许可证，装上低档位会把高档位覆盖掉。同一授权对同一设备重发照常放行。
  // - 升级：只经由升级 SKU 获得的授权，首次绑定要求这台设备已持有更低型号。
  function editionBlock(
    product: ProductConfig,
    order: Pick<Entitlement,'license_id'|'edition'|'device_id'|'upgrade'>,
    deviceId: string,
    held: { license_id: string; rank: number }[],
  ): HttpError | null {
    if (!order.edition || !product.editions?.length) return null;
    const rank = editionRank(product, order.edition);
    const others = held.filter((item) => item.license_id !== order.license_id);
    const top = others.reduce((maximum, item) => Math.max(maximum, item.rank), -1);
    const name = product.editions[rank]?.name ?? order.edition;
    if (top > rank)
      return new HttpError(
        409,
        "EDITION_DOWNGRADE",
        `这台设备已激活更高版本（${product.editions[top].name}），无需再激活${name}`,
      );
    if (order.upgrade && order.device_id !== deviceId) {
      if (top === rank)
        return new HttpError(
          409,
          "EDITION_DOWNGRADE",
          `这台设备已激活${name}，无需再使用升级订单`,
        );
      if (!others.some((item) => item.rank >= 0 && item.rank < rank)) {
        const base = lowerEditionNames(product, rank) || "基础版本";
        return new HttpError(
          409,
          "UPGRADE_REQUIRES_BASE",
          `升级型号需要这台设备先激活${base}，请先用${base}订单激活`,
        );
      }
    }
    return null;
  }
  async function checkEdition(
    env: Env,
    product: ProductConfig,
    order: Entitlement,
    deviceId: string,
  ) {
    if (!order.edition || !product.editions?.length) return;
    const held = await heldEditions(env, product, deviceId, order.buyer_id);
    const block = editionBlock(product, order, deviceId, held);
    if (block) throw block;
  }
  async function bindLicense(
    env: Env,
    product: ProductConfig,
    order: Entitlement,
    deviceId: string,
  ): Promise<Entitlement> {
    if (order.device_id && order.device_id !== deviceId)
      throw new HttpError(409, "DEVICE_BOUND", "此应用授权已绑定其他设备。");
    // 检查与下面的绑定不在同一事务里：同一买家同时激活两档的极端并发下可能都放行，
    // 结果只是这台设备多绑了一份授权，不会越权拿到没买的型号。
    await checkEdition(env, product, order, deviceId);
    const issuedAt = now();
    const licenseToken = order.license_token ?? signLicense({
      v: 1,
      licenseId: order.license_id,
      productId: order.product_id,
      deviceId,
      issuedAt,
      ...(order.edition ? { edition: order.edition } : {}),
    }, env.LICENSE_SIGNING_SEED);
    const [update] = await env.DB.batch<Entitlement>([
      env.DB.prepare(
        "UPDATE entitlements SET device_id=?,license_token=COALESCE(license_token,?),issued_at=COALESCE(issued_at,?),first_issued=COALESCE(first_issued,?),state=CASE WHEN state='activated' THEN state ELSE 'issued' END,updated_at=? WHERE license_id=? AND (device_id IS NULL OR device_id=?) RETURNING *",
      ).bind(deviceId,licenseToken,issuedAt,issuedAt,issuedAt,order.license_id,deviceId),
      env.DB.prepare(`INSERT INTO order_events(order_no,at,event) SELECT order_no,?,product_name||? FROM entitlements WHERE license_id=? AND device_id=?`)
        .bind(issuedAt,order.license_token?' · 重新签发':' · 已签发',order.license_id,deviceId),
    ]);
    const bound=update.results[0];
    if (!bound) throw new HttpError(409, "DEVICE_BOUND", "此应用授权已绑定其他设备。");
    return bound;
  }
  // 账号维度找订单：先在 D1 里挑这个买家在这个商品上已完成的候选订单，再逐条
  // 向爱发电现场复核付款状态与商品匹配。绑定了其他设备的订单会跳过（同订单
  // 只能绑一台），所以同一账号买过多份时可以继续用下一份。
  async function accountOrder(
    env: Env,
    api: AfdianService,
    afdianUserId: string,
    product: ProductConfig,
    deviceId?: string,
  ): Promise<Entitlement | null> {
    // 先只用 D1 挑选：签发时排除已绑定其他设备的授权（以前是复核完爱发电才
    // 跳过，最新几单都绑了别的设备时，后面没绑定的订单永远轮不到）。
    const rows = await env.DB.prepare(
      "SELECT e.*,p.buyer_id FROM purchases p JOIN entitlements e ON e.order_no=p.order_no WHERE lower(p.buyer_id)=? AND p.payment_status=2 AND e.product_id=? AND (?='' OR e.device_id IS NULL OR e.device_id=?) ORDER BY p.updated_at DESC LIMIT 20",
    )
      .bind(afdianUserId, product.productId, deviceId ?? "", deviceId ?? "")
      .all<Entitlement>();
    // 有型号时高档位优先（排序稳定，同档位仍是最新订单在前）；同档位里已绑定
    // 本机的优先，重复激活拿回原许可证，不额外占用一份订单。
    const candidates = rows.results
      .map((entitlement) => ({ entitlement, rank: editionRank(product, entitlement.edition) }))
      .sort(
        (a, b) =>
          b.rank - a.rank ||
          Number(!!deviceId && b.entitlement.device_id === deviceId) -
            Number(!!deviceId && a.entitlement.device_id === deviceId),
      );
    // 签发时按本机已持有的型号预先排除会被拒的候选：没有基础版的升级订单
    // 跳过、退回普通订单；低于本机已有型号的订单跳过。都被排除时如实报原因。
    const held =
      deviceId && product.editions?.length ? await heldEditions(env, product, deviceId, afdianUserId) : [];
    let blocked: HttpError | null = null;
    // 每个候选都要现场问一次爱发电：一次请求最多复核 3 单，与以前相同。
    let checks = 0;
    for (const { entitlement } of candidates) {
      if (deviceId) {
        const block = editionBlock(product, entitlement, deviceId, held);
        if (block) {
          blocked ??= block;
          continue;
        }
      }
      if (checks >= ACCOUNT_CHECKS) break;
      checks += 1;
      const order = await api.getOrder(entitlement.order_no);
      if (
        !order ||
        order.user_id.toLowerCase() !== afdianUserId ||
        order.status !== 2 ||
        !/^\d+(?:\.\d{1,2})?$/.test(order.total_amount) ||
        !matchesProduct(order, product)
      )
        continue;
      return entitlement;
    }
    if (blocked) throw blocked;
    return null;
  }
  // 创作者自用：爱发电不允许创作者购买或兑换自己的商品，所以创作者账号
  // （AFDIAN_USER_ID）走账号激活时不查订单，直接放行全部可激活应用。
  //
  // 注意：账号路由只信任插件递上来的 afdianUserId，不认证 HTTP 调用者，而创作者
  // ID 是公开的——任何人伪造这个 ID 都能走到这里。这是创作者明确接受的取舍。
  function isCreator(env: Env, afdianUserId: string) {
    return /^[a-f0-9]{32}$/i.test(env.AFDIAN_USER_ID ?? "") &&
      env.AFDIAN_USER_ID.toLowerCase() === afdianUserId;
  }
  // 创作者每台设备一条合成购买记录（payment_status=0，账号/西瓜候选查询都只认 2，
  // 不会被当成真实订单拿去问爱发电），每个应用一条授权，复用正常的绑定与回执路径。
  async function creatorEntitlement(
    env: Env,
    afdianUserId: string,
    product: ProductConfig,
    deviceId: string,
  ): Promise<Entitlement | null> {
    const orderNo = CREATOR_ORDER_PREFIX + deviceId;
    const time = now();
    await env.DB.batch([
      env.DB.prepare(
        "INSERT OR IGNORE INTO purchases(order_no,buyer_id,plan_id,payment_status,updated_at) VALUES(?,?,?,0,?)",
      ).bind(orderNo, afdianUserId, product.planIds[0] ?? "creator", time),
      // 创作者拿最高型号（普通授权，不走升级规则）。已签发的记录保持原型号。
      env.DB.prepare(
        "INSERT INTO entitlements(license_id,order_no,product_id,product_name,updated_at,edition,upgrade) VALUES(?,?,?,?,?,?,0) ON CONFLICT(order_no,product_id) DO UPDATE SET edition=excluded.edition,product_name=excluded.product_name WHERE license_token IS NULL",
      ).bind(
        crypto.randomUUID(),
        orderNo,
        product.productId,
        productLabel(product, highestEdition(product)),
        time,
        highestEdition(product),
      ),
    ]);
    return env.DB.prepare("SELECT e.*,p.buyer_id FROM entitlements e JOIN purchases p USING(order_no) WHERE order_no=? AND product_id=?")
      .bind(orderNo, product.productId)
      .first<Entitlement>();
  }
  async function receiptFor(
    env: Env,
    handoffHash: string,
    requestId: string,
    deviceId: string,
  ) {
    const key = await crypto.subtle.importKey(
      "raw",
      encoder.encode(env.LICENSE_SIGNING_SEED),
      { name: "HMAC", hash: "SHA-256" },
      false,
      ["sign"],
    );
    return Array.from(
      new Uint8Array(
        await crypto.subtle.sign(
          "HMAC",
          key,
          encoder.encode(
            "Kovela-receipt:v1|" +
              handoffHash +
              "|" +
              requestId +
              "|" +
              deviceId,
          ),
        ),
      ),
      (x) => x.toString(16).padStart(2, "0"),
    ).join("");
  }
  async function flushOutbox(env: Env, api: AfdianService) {
    const time = now();
    const due = await env.DB.prepare(
      "SELECT id,recipient,content,attempts FROM outbox WHERE (state='pending' AND next_attempt<=?) OR (state='sending' AND lease_until<=?) ORDER BY next_attempt LIMIT 8",
    )
      .bind(time, time)
      .all<Outbox>();
    for (const message of due.results) {
      try {
        await limit(env, "afdian:second:" + now(), 8, 2);
        await limit(env, "afdian:hour:" + Math.floor(now() / 3600), 900, 3601);
      } catch {
        return;
      }
      const lease = randomToken();
      const claimed = await env.DB.prepare(
        "UPDATE outbox SET state='sending',lease_until=?,lease_token=?,attempts=attempts+1 WHERE id=? AND ((state='pending' AND next_attempt<=?) OR (state='sending' AND lease_until<=?)) RETURNING id",
      )
        .bind(time + 60, lease, message.id, time, time)
        .first();
      if (!claimed) continue;
      try {
        await api.sendMessage(message.recipient, message.content);
        await env.DB.prepare(
          "UPDATE outbox SET state='sent',sent_at=?,lease_until=0,last_error=NULL WHERE id=? AND lease_token=?",
        )
          .bind(now(), message.id, lease)
          .run();
      } catch (error) {
        // Afdian has no documented idempotency key. A lost response may cause a duplicate on retry.
        // 失败原因（含爱发电的原话）留在行上：整批私信静默失败时，只能靠它事后定位。
        await env.DB.prepare(
          "UPDATE outbox SET state='pending',next_attempt=?,lease_until=0,last_error=? WHERE id=? AND lease_token=?",
        )
          .bind(
            now() + Math.min(3600, 30 * 2 ** Math.min(message.attempts, 7)),
            failureDetail(error),
            message.id,
            lease,
          )
          .run();
      }
    }
  }
  function advanceImport(env: Env, api: AfdianService, products: ProductConfig[]) {
    return importStep(env.DB, api, products, order => identifyProducts(products, order),
      () => canImport(env, providerFetch));
  }
  async function manage(
    env: Env,
    ctx: Context,
    products: ProductConfig[],
    ready: boolean,
    action: string,
    b: Record<string, unknown>,
  ) {
    const db = env.DB;
    switch (action) {
      case "session":
        return { authenticated: true };
      case "relay":
      case "relaySave":
      case "relayRemove":
      case "relayRetry":
        return manageRelay(db, products, action, b);
      case "rank/games":
        return adminRankGames(db);
      case "rank/games/save":
        return saveRankGame(db, b);
      case "generate":
        return generate(db, b, products);
      case "sweep":
        await reconcileOrders(env, provider(env, ctx), products);
        return { ok: true };
      case "probe":
        await provider(env, ctx).orderPage(1);
        return { ok: true };
      case 'syncStart':
      case 'syncStep': {
        const api = provider(env,ctx);
        if (action==='syncStart') await startImport(db,text(b.kind),b.resume===true);
        await advanceImport(env, api, products);
        return {ok:true};
      }
      case 'supportSend': {
        await limit(env,'support-send',10,60);
        return sendSupport(db,provider(env,ctx),b);
      }
      case 'syncStats':
        if (!await canImport(env, providerFetch))
          throw new HttpError(429, 'D1_LIMIT', 'D1 用量达到保护阈值或监控暂时不可用，已停止历史统计。');
        return creatorData(env,action,b,products,o=>identifyProducts(products,o));
      case 'syncInfo': case 'syncPause': case 'syncSettings': case 'buyers': case 'buyer':
      case 'buyerNote': case 'plans': case 'revenue': case 'replySave': case 'replyRemove':
        return creatorData(env,action,b,products,o=>identifyProducts(products,o));
      case "recheck":
      case "diagnosis": {
        const orderNo = requireString(b, "orderNo", /^\d{16,32}$/);
        const api = provider(env, ctx);
        const order = await eligible(api, orderNo);
        const matched = products.filter((p) => matchesProduct(order, p));
        if (!matched.length)
          throw new HttpError(
            409,
            "NO_MATCH",
            "付款成功，但商品方案或 SKU 未匹配。",
          );
        if (action === "recheck") {
          await deliverPurchaseGuide(env, api, order, matched);
          return { ok: true };
        }
        const results = [];
        const device = requireString(b, "deviceId", /^[a-f0-9]{64}$/);
        for (const p of matched) {
          const existing = await db
            .prepare(
              "SELECT * FROM entitlements WHERE order_no=? AND product_id=?",
            )
            .bind(orderNo, p.productId)
            .first<Entitlement>();
          const match = orderEdition(order, p);
          const row = existing ?? {
            license_id: "",
            edition: match?.edition.id ?? null,
            upgrade: Number(!!match?.upgrade),
            device_id: null,
          };
          const block = editionBlock(
            p,
            row,
            device,
            await heldEditions(env, p, device, order.user_id),
          );
          let message = "核验通过，可在本机激活。";
          if (p.productId === "com.komoridev.watermelon")
            message = "请使用换肤插件的账号验证，无需签发。";
          else if (row.device_id && row.device_id !== device)
            message = "已绑定其他设备，请核实换机申请。";
          else if (block) message = block.message;
          else if (!ready) message = "签发配置未就绪。";
          else if (!existing) message = "本地缺少授权记录，请重新核单补录。";
          else if (existing.state === "failed")
            message = "设备安装失败，请重新连接手环并重试。";
          else if (existing.device_id) message = "已绑定本机，可重新传输。";
          results.push({ name: productLabel(p, row.edition), message });
        }
        return results;
      }
      case "template":
      case "test": {
        const content = text(b.content, 500);
        if (
          content.split("{引导}").length !== 2 ||
          /[<>\x00-\x09\x0b-\x1f]/.test(content)
        )
          throw new HttpError(
            400,
            "INVALID_TEMPLATE",
            "必须保留一个 {引导}，不能包含尖括号或控制字符。",
          );
        if (action === "template")
          await db
            .prepare("INSERT OR REPLACE INTO guide_template VALUES(1,?)")
            .bind(content)
            .run();
        else
          await provider(env, ctx).sendMessage(
            requireString(b, "recipient", /^[a-f0-9]{32}$/i),
            content.replace(
              "{引导}",
              purchaseGuide(["测试商品"], "0000000000000000"),
            ),
          );
        return { ok: true };
      }
      case "preview":
        return { guide: purchaseGuide(["测试商品"], "0000000000000000") };
      case "retry":
      case "resend": {
        const api = provider(env, ctx);
        const update =
          action === "resend"
            ? db
                .prepare(
                  `UPDATE outbox SET state='pending',next_attempt=?,sent_at=NULL,last_error=NULL WHERE id=? AND result='guide' AND state='sent'`,
                )
                .bind(
                  now(),
                  "guide:" + requireString(b, "orderNo", /^\d{16,32}$/),
                )
            : b.batch === true
              ? db
                  .prepare(
                    `UPDATE outbox SET next_attempt=? WHERE id IN(SELECT id FROM outbox WHERE state='pending' AND last_error IS NOT NULL ORDER BY next_attempt LIMIT 8)`,
                  )
                  .bind(now())
              : db
                  .prepare(
                    `UPDATE outbox SET next_attempt=? WHERE state='pending' AND id=?`,
                  )
                  .bind(now(), text(b.id));
        if (!(await update.run()).meta.changes)
          throw new HttpError(
            409,
            "STALE_MESSAGE",
            "没有可操作的消息，请刷新队列。",
          );
        await flushOutbox(env, api);
        return { ok: true };
      }
      case "transfer": {
        const id = text(b.licenseId),
          reason = text(b.reason, 180),
          device = requireString(b, "deviceId", /^[a-f0-9]{64}$/);
        const row = await db
          .prepare(
            `SELECT e.*,p.buyer_id FROM entitlements e JOIN purchases p USING(order_no) WHERE license_id=? AND payment_status=2`,
          )
          .bind(id)
          .first<Entitlement>();
        if (
          !ready ||
          !row?.device_id ||
          row.device_id !== b.oldDevice ||
          device === row.device_id ||
          b.confirmed !== true
        )
          throw new HttpError(
            409,
            "STALE_LICENSE",
            "请刷新授权记录，确认原绑定和新设备。",
          );
        const product = availableProduct(products, row.product_id);
        const order = await eligible(provider(env, ctx), row.order_no);
        if (
          order.user_id !== row.buyer_id ||
          !matchesProduct(order, product) ||
          (orderEdition(order, product)?.edition.id ?? null) !== row.edition
        )
          throw new HttpError(409, "ORDER_MISMATCH", "买家或商品档位不匹配。");
        await checkEdition(env, product, row, device);
        const time = now();
        const token = signLicense(
          {
            v: 1,
            licenseId: id,
            productId: row.product_id,
            deviceId: device,
            issuedAt: time,
            ...(row.edition ? { edition: row.edition } : {}),
          },
          env.LICENSE_SIGNING_SEED,
        );
        const result = await db.batch([
          db
            .prepare(
              `INSERT INTO transfers(license_id,at,old_device,new_device,reason) SELECT license_id,?,device_id,?,? FROM entitlements WHERE license_id=? AND device_id=?`,
            )
            .bind(time, device, reason, id, row.device_id),
          db
            .prepare(
              `DELETE FROM sessions WHERE license_id=? AND EXISTS(SELECT 1 FROM entitlements WHERE license_id=? AND device_id=?)`,
            )
            .bind(id, id, row.device_id),
          db
            .prepare(
              `DELETE FROM outbox WHERE license_id=? AND result!='guide' AND state='pending' AND EXISTS(SELECT 1 FROM entitlements WHERE license_id=? AND device_id=?)`,
            )
            .bind(id, id, row.device_id),
          db
            .prepare(
              `UPDATE outbox SET id=id||':'||lower(hex(randomblob(8))) WHERE id IN (?,?) AND state='sent' AND EXISTS(SELECT 1 FROM entitlements WHERE license_id=? AND device_id=?)`,
            )
            .bind(id + ":activated", id + ":failed", id, row.device_id),
          db
            .prepare(
              `UPDATE entitlements SET device_id=?,license_token=?,issued_at=?,updated_at=?,state='issued' WHERE license_id=? AND device_id=?`,
            )
            .bind(device, token, time, time, id, row.device_id),
        ]);
        if (!result[0].meta.changes)
          throw new HttpError(409, "STALE_LICENSE", "绑定已变更，请刷新。");
        return { ok: true };
      }
      default:
        return consoleData(db, action, b, products, ready);
    }
  }
  async function dispatch(
    request: Request,
    env: Env,
    apiContext: Context,
  ): Promise<unknown> {
    const url = new URL(request.url);
    const origin = new URL(env.PUBLIC_ORIGIN);
    const local = localDevelopment(env, url, origin);
    if (
      origin.origin !== env.PUBLIC_ORIGIN ||
      (!local && origin.protocol !== "https:")
    )
      throw new HttpError(503, "NOT_CONFIGURED", "服务域名配置不正确。");
    const products = catalog(env);
    const signingReady = /^[a-f0-9]{64}$/i.test(env.LICENSE_SIGNING_SEED ?? "");
    const verificationEnabled = !!(
      env.AFDIAN_TOKEN &&
      /^[a-f0-9]{32}$/i.test(env.AFDIAN_USER_ID ?? "") &&
      signingReady &&
      products.some((product) => product.planIds.length > 0)
    );
    if(request.method==='GET'&&url.pathname==='/api/notices')return activeNotices(env.DB,'');
    if (request.method === "GET" && url.pathname === "/api/sponsors")
      return publicSponsors(env.DB);
    if (request.method === "GET" && url.pathname === "/api/sponsors/count")
      return sponsorCount(env.DB);
    if (request.method === "GET" && url.pathname === "/api/config")
      return {
        ...(url.searchParams.has('plugin')?{notices:await activeNotices(env.DB,url.searchParams.get('plugin')!).catch(()=>[])}:{}),
        products: products.map(
          ({ productId, productName, purchaseUrl, planIds }) => ({
            productId,
            productName,
            purchaseUrl,
            available: planIds.length > 0,
          }),
        ),
        verificationEnabled,
        pluginName: PLUGIN_NAME,
        publicOrigin: env.PUBLIC_ORIGIN,
        turnstileSiteKey:
          local || !env.TURNSTILE_SITE_KEY || !env.TURNSTILE_SECRET_KEY
            ? ""
            : env.TURNSTILE_SITE_KEY,
      };
    if (request.method !== "POST")
      throw new HttpError(405, "METHOD_NOT_ALLOWED", "不支持此请求方式。");
    const admin = url.pathname.startsWith("/api/admin/");
    if (admin) {
      if (!/^[a-f0-9]{64}$/.test(env.ADMIN_KEY ?? ""))
        throw new HttpError(503, "ADMIN_NOT_CONFIGURED", "管理员访问密钥尚未配置。");
      const supplied = request.headers.get("Authorization")?.match(/^Bearer ([a-f0-9]{64})$/)?.[1];
      const [expectedHash, suppliedHash] = await Promise.all([digest(env.ADMIN_KEY!), digest(supplied ?? "")]);
      let difference = 0;
      for (let i = 0; i < expectedHash.length; i += 1) difference |= expectedHash.charCodeAt(i) ^ suppliedHash.charCodeAt(i);
      const authorized=!!supplied&&difference===0;
      // A verified administrator must still be able to inspect usage when D1 rejects every query.
      if (authorized && url.pathname === '/api/admin/d1Usage') {
        await bodyOf(request);
        return d1Usage(env, providerFetch);
      }
      await limit(env,(authorized?'console:':'admin:')+await digest(request.headers.get('CF-Connecting-IP')??'local'),authorized?180:20,60);
      if (!authorized) throw new HttpError(401, 'ADMIN_AUTH', '管理员访问密钥不正确。');
      const action=url.pathname.slice('/api/admin/'.length);
      if(action!=='licenses'){
        const input=await bodyOf(request);
        return audited(env.DB,action,input,()=>manage(env,apiContext,products,verificationEnabled,action,input));
      }
    }
    const webhook = url.pathname === "/api/webhooks/afdian" ? { raw: "" } : undefined;
    const body = await bodyOf(request, webhook);
    if(url.pathname==='/api/redeem'){
      await limit(env,'redeem:'+await digest(request.headers.get('CF-Connecting-IP')??'local'),10,60);
      if(!signingReady)throw new HttpError(503,'NOT_CONFIGURED','签发服务未配置。');
      const deviceId=requireString(body,'deviceId',/^[a-f0-9]{64}$/);
      const {product,entitlement}=await claim(env.DB,text(body.code,60),deviceId,products,async(p,edition)=>{
        const blocked=editionBlock(p,{edition,license_id:'',upgrade:0,device_id:null},deviceId,await heldEditions(env,p,deviceId,'gift'));
        if(blocked)throw blocked;
      });
      const bound=await bindLicense(env,product,entitlement,deviceId);
      return {v:1,type:'kovela-offline-license',deviceId,productId:product.productId,productName:productLabel(product,bound.edition),licenseId:bound.license_id,licenseToken:bound.license_token!} satisfies OfflineLicense;
    }
    if (url.pathname === "/api/orders/verify" && !verificationEnabled)
      throw new HttpError(
        503,
        "NOT_CONFIGURED",
        "购买验证尚未开放，请等待创作者完成服务配置。",
      );
    if (url.pathname === "/api/activate" && !signingReady)
      throw new HttpError(503, "NOT_CONFIGURED", "授权签发服务尚未配置完成。");
    const api = provider(env, apiContext);
    if (webhook) {
      if (
        !env.WEBHOOK_TOKEN ||
        env.WEBHOOK_TOKEN.length < 32 ||
        (await digest(url.searchParams.get("token") ?? "")) !==
          (await digest(env.WEBHOOK_TOKEN))
      )
        throw new HttpError(401, "WEBHOOK_AUTH", "Webhook 认证失败。");
      if (
        body.ec !== 200 ||
        !body.data ||
        typeof body.data !== "object" ||
        !("type" in body.data) ||
        body.data.type !== "order"
      )
        return { ec: 200 };
      const data = body.data as { order?: AfdianOrder; sign?: string };
      if (
        !data.order ||
        !/^\d{16,32}$/.test(data.order.out_trade_no) ||
        typeof data.order.user_id !== "string" ||
        typeof data.order.plan_id !== "string" ||
        typeof data.order.total_amount !== "string" ||
        !data.sign ||
        !(await verifyWebhookSignature(
          data.order,
          data.sign,
          env.AFDIAN_WEBHOOK_PUBLIC_KEY,
        ))
      )
        throw new HttpError(401, "WEBHOOK_SIGNATURE", "Webhook 签名验证失败。");
      if (await astroboxRelay(env.DB, products, api, providerFetch).accept(data.order, webhook.raw))
        return { ec: 200, em: "" };
      try {
        const order = await eligible(api, data.order.out_trade_no, "pending");
        const purchased = products.filter((product) => matchesProduct(order, product));
        if (purchased.length) {
          await deliverPurchaseGuide(env, api, order, purchased, '爱发电 Webhook 已核验');
        } else {
          await syncMembership(env.DB, api, order);
        }
      } catch (error) {
        if (error instanceof HttpError && error.code === "ORDER_NOT_FOUND") {
          const status = Number(data.order.status);
          const fallback =
            status === 2 && /^\d+(?:\.\d{1,2})?$/.test(data.order.total_amount)
              ? { ...data.order, status }
              : null;
          // Webhook 签名只覆盖订单号、买家、方案和金额，不覆盖 sku_detail：
          // 按 SKU（含型号）区分的商品必须等 query-order 查到订单再落库，
          // 否则改一下推送里的型号就能把普通版写成联机版。
          const skuBound = (product: ProductConfig) =>
            product.skuIds.length > 0 || !!product.editions?.length;
          const waitsForSku =
            !!fallback &&
            products.some(
              (product) =>
                product.planIds.includes(fallback.plan_id) && skuBound(product),
            );
          if (!fallback) {
            // Unpaid or malformed notices are not purchase replies.
          } else if (waitsForSku) throw error;
          else
            await deliverPurchaseGuide(
              env,
              api,
              fallback,
              products.filter(
                (product) =>
                  !skuBound(product) && matchesProduct(fallback, product),
              ),
              '爱发电 Webhook 签名核验通过',
              false,
            );
        } else if (!(
          error instanceof HttpError && error.code === "ORDER_NOT_ELIGIBLE"
        ))
          throw error;
      }
      return { ec: 200 };
    }
    const ip = request.headers.get("CF-Connecting-IP") ?? "local";
    await limit(env, "ip:" + (await digest(ip)), 90, 60);
    // The host binding supplies the buyer ID. This boolean endpoint returns no
    // credentials, order details, or device licenses and does not authenticate HTTP callers.
    if (url.pathname === "/api/watermelon/entitlement") {
      const afdianUserId = requireString(body, "afdianUserId", /^[a-f0-9]{32}$/i).toLowerCase();
      const product = availableProduct(products, "com.komoridev.watermelon");
      if (!env.AFDIAN_TOKEN || !/^[a-f0-9]{32}$/i.test(env.AFDIAN_USER_ID ?? ""))
        throw new HttpError(503, "NOT_CONFIGURED", "购买验证服务尚未配置完成。");
      await limit(env, "skin:" + (await digest(ip)), 20, 60);
      await limit(env, "skin-buyer:" + (await digest(afdianUserId)), 20, 60);
      if (isCreator(env, afdianUserId)) return { productId: product.productId, afdianUserId, entitled: true };
      const candidates = await env.DB.prepare(
        "SELECT p.order_no FROM purchases p JOIN entitlements e ON e.order_no=p.order_no WHERE lower(p.buyer_id)=? AND e.product_id=? AND p.payment_status=2 ORDER BY p.updated_at DESC",
      ).bind(afdianUserId, product.productId).all<{ order_no: string }>();
      let entitled = false;
      for (const candidate of candidates.results) {
        const order = await api.getOrder(candidate.order_no);
        const paid = !!order && order.user_id.toLowerCase() === afdianUserId && order.status === 2 &&
          /^\d+(?:\.\d{1,2})?$/.test(order.total_amount) && matchesProduct(order, product);
        if (!paid) continue;
        entitled = true;
        break;
      }
      return { productId: product.productId, afdianUserId, entitled };
    }
    if (url.pathname === "/api/admin/licenses") {
      return audited(env.DB,'licenses',body,async()=>{
      if (!verificationEnabled) throw new HttpError(503, "NOT_CONFIGURED", "授权签发服务尚未配置完成。");
      if (body.v !== 1 || body.type !== "kovela-offline-request")
        throw new HttpError(400, "INVALID_INPUT", "不是 Kovela 离线激活申请。");
      const orderNo = requireString(body, "orderNo", /^\d{16,32}$/);
      const productId = requireString(body, "productId", productIdPattern);
      if (productId === "com.komoridev.watermelon")
        throw new HttpError(409, "PLUGIN_ENTITLEMENT", "合成大西瓜自定义是插件账号权益，无需手环许可证，请在「合成大西瓜自定义工具」插件中验证。");
      const deviceId = requireString(body, "deviceId", /^[a-f0-9]{64}$/);
      if (body.deviceModel !== undefined && (typeof body.deviceModel !== "string" || [...body.deviceModel].length > 80 || /[\u0000-\u001f\u007f]/.test(body.deviceModel)))
        throw new HttpError(400, "INVALID_INPUT", "设备型号格式不正确。");
      const product = availableProduct(products, productId);
      const paidOrder = await eligible(api, orderNo);
      if (!matchesProduct(paidOrder, product)) throw new HttpError(404, "ORDER_NOT_ELIGIBLE", "此订单不包含所选应用。");
      await deliverPurchaseGuide(env, api, paidOrder, products.filter((item) => item.planIds.length > 0 && matchesProduct(paidOrder, item)));
      const order = await env.DB.prepare("SELECT e.*,p.buyer_id FROM entitlements e JOIN purchases p USING(order_no) WHERE order_no=? AND product_id=?").bind(orderNo, productId).first<Entitlement>();
      if (!order) throw new HttpError(503, "SERVICE_UNAVAILABLE", "暂时无法读取授权订单。");
      const bound = await bindLicense(env, product, order, deviceId);
      return {
        v: 1, type: "kovela-offline-license", productId,
        productName: productLabel(product, bound.edition), deviceId,
        licenseId: bound.license_id, licenseToken: bound.license_token!,
      } satisfies OfflineLicense;
      });
    }
    if (
      url.pathname === "/api/orders/verify" ||
      url.pathname === "/api/orders/lookup"
    ) {
      const orderNo = requireString(body, "orderNo", /^\d{16,32}$/);
      await limit(env, "verify:" + (await digest(ip)), 6, 60);
      await limit(env, "order:" + (await digest(orderNo)), 4, 600);
      if (url.pathname === "/api/orders/verify" && !local) {
        if (!env.TURNSTILE_SECRET_KEY || !env.TURNSTILE_SITE_KEY)
          throw new HttpError(503, "NOT_CONFIGURED", "人机验证服务尚未配置。");
        const token = requireString(body, "turnstileToken", /^.{1,2048}$/);
        let check: { success?: boolean; hostname?: string; action?: string };
        try {
          const response = await providerFetch(
            "https://challenges.cloudflare.com/turnstile/v0/siteverify",
            {
              method: "POST",
              body: new URLSearchParams({
                secret: env.TURNSTILE_SECRET_KEY,
                response: token,
                remoteip: ip,
              }),
              signal: AbortSignal.timeout(10000),
            },
          );
          check = await response.json();
        } catch {
          throw new HttpError(
            502,
            "CHALLENGE_UNAVAILABLE",
            "人机验证服务暂时不可用。",
          );
        }
        if (
          !check.success ||
          check.hostname !== origin.hostname ||
          check.action !== "verify-order"
        )
          throw new HttpError(403, "CHALLENGE_FAILED", "人机验证未通过，请重试。");
      }
      const paidOrder = await eligible(api, orderNo);
      const matched =
        url.pathname === "/api/orders/lookup"
          ? products.filter(
              (product) =>
                product.planIds.length > 0 && matchesProduct(paidOrder, product),
            )
          : [
              availableProduct(
                products,
                requireString(body, "productId", productIdPattern),
              ),
            ].filter((product) => matchesProduct(paidOrder, product));
      if (!matched.length)
        throw new HttpError(
          404,
          "ORDER_NOT_ELIGIBLE",
          url.pathname === "/api/orders/lookup"
            ? "此订单没有可激活的应用，请核对订单号。"
            : "此订单不包含所选应用，请核对购买商品。",
        );
      await deliverPurchaseGuide(env, api, paidOrder, matched);
      const expiresAt = now() + 600;
      const items = [];
      for (const product of matched) {
        const entitlement = await env.DB.prepare(
          "SELECT * FROM entitlements WHERE order_no=? AND product_id=?",
        )
          .bind(orderNo, product.productId)
          .first<Entitlement>();
        if (!entitlement)
          throw new HttpError(
            503,
            "SERVICE_UNAVAILABLE",
            "暂时无法读取授权订单。",
          );
        const handoffToken = randomToken();
        const statusToken = randomToken();
        // 刚刚用爱发电核过这个订单：记下时刻，签发时可以直接复用结论
        // （见 VERIFIED_SESSION_SECONDS）。
        const verifiedAt = now();
        await env.DB.prepare(
          "INSERT INTO sessions(handoff_hash,status_hash,license_id,expires_at,status_expires_at,verified_at) VALUES(?,?,?,?,?,?)",
        )
          .bind(
            await digest(handoffToken),
            await digest(statusToken),
            entitlement.license_id,
            expiresAt,
            expiresAt + 3600,
            verifiedAt,
          )
          .run();
        items.push({
          productId: product.productId,
          productName: productLabel(product, entitlement.edition),
          handoffToken,
          statusToken,
          expiresAt,
          boundDeviceId: entitlement.device_id,
        });
      }
      if (url.pathname === "/api/orders/lookup") return { orderNo, items };
      return { orderNo, ...items[0] };
    }
    // 账号维度：宿主确认过的爱发电账号。插件只递账号 ID（可选的宿主安装标识
    // 仅用于限流），服务端自己找订单、现场向爱发电复核付款状态；返回的只有
    // 商品与绑定状态，不含订单详情，也不缓存绑定结论。
    if (url.pathname === "/api/account/products") {
      if (!verificationEnabled)
        throw new HttpError(503, "NOT_CONFIGURED", "购买验证尚未开放，请等待服务配置完成。");
      const afdianUserId = requireString(body, "afdianUserId", /^[a-f0-9]{32}$/i).toLowerCase();
      await limit(env, "account:" + (await digest(ip)), 10, 60);
      await limit(env, "account-buyer:" + (await digest(afdianUserId)), 30, 600);
      const hostId =
        typeof body.hostId === "string" && HOST_INSTALL_PATTERN.test(body.hostId)
          ? body.hostId
          : "";
      if (hostId) await limit(env, "account-host:" + (await digest(hostId)), 40, 600);
      if (isCreator(env, afdianUserId))
        return {
          afdianUserId,
          items: products
            .filter((product) => product.planIds.length && product.productId !== "com.komoridev.watermelon")
            .map((product) => ({
              productId: product.productId,
              productName: productLabel(product, highestEdition(product)),
              boundDeviceId: null,
            })),
        };
      const items = [];
      for (const product of products) {
        if (!product.planIds.length || product.productId === "com.komoridev.watermelon")
          continue;
        const order = await accountOrder(env, api, afdianUserId, product);
        if (!order) continue;
        items.push({
          productId: product.productId,
          productName: productLabel(product, order.edition),
          boundDeviceId: order.device_id,
        });
      }
      return { afdianUserId, items };
    }
    if (url.pathname === "/api/account/activate") {
      if (!signingReady)
        throw new HttpError(503, "NOT_CONFIGURED", "授权签发服务尚未配置完成。");
      const afdianUserId = requireString(body, "afdianUserId", /^[a-f0-9]{32}$/i).toLowerCase();
      const productId = requireString(body, "productId", productIdPattern);
      if (productId === "com.komoridev.watermelon")
        throw new HttpError(
          409,
          "PLUGIN_ENTITLEMENT",
          "合成大西瓜自定义无需手环许可证，请在「合成大西瓜自定义工具」插件中验证当前爱发电账号。",
        );
      const deviceId = requireString(body, "deviceId", /^[a-f0-9]{64}$/);
      const requestId = requireString(body, "requestId", /^[A-Za-z0-9_-]{16,80}$/);
      await limit(env, "account:" + (await digest(ip)), 10, 60);
      await limit(env, "account-buyer:" + (await digest(afdianUserId)), 30, 600);
      const hostId =
        typeof body.hostId === "string" && HOST_INSTALL_PATTERN.test(body.hostId)
          ? body.hostId
          : "";
      if (hostId) await limit(env, "account-host:" + (await digest(hostId)), 40, 600);
      const product = availableProduct(products, productId);
      const order = isCreator(env, afdianUserId)
        ? await creatorEntitlement(env, afdianUserId, product, deviceId)
        : await accountOrder(env, api, afdianUserId, product, deviceId);
      if (!order)
        throw new HttpError(
          404,
          "ACCOUNT_NOT_ELIGIBLE",
          "该爱发电账号没有可用授权：订单未完成、商品不符，或许可证已绑定其他设备。",
        );
      // 这次调用本身就是一次现场核对：为它开一条会话，回执校验与上报沿用
      // 在线激活同一条路径（verified_at 即本次核对时刻）。
      const handoffToken = randomToken();
      const statusToken = randomToken();
      const hash = await digest(handoffToken);
      const time = now();
      await env.DB.prepare(
        "INSERT INTO sessions(handoff_hash,status_hash,license_id,expires_at,status_expires_at,verified_at) VALUES(?,?,?,?,?,?)",
      )
        .bind(
          hash,
          await digest(statusToken),
          order.license_id,
          time + 600,
          time + 3600,
          time,
        )
        .run();
      const receiptToken = await receiptFor(env, hash, requestId, deviceId);
      const claimed = await env.DB.prepare(
        "UPDATE sessions SET device_id=?,request_id=?,receipt_hash=?,receipt_expires_at=? WHERE handoff_hash=? AND expires_at>? AND device_id IS NULL RETURNING handoff_hash",
      )
        .bind(deviceId, requestId, await digest(receiptToken), time + 3600, hash, time)
        .first();
      if (!claimed)
        throw new HttpError(503, "SERVICE_UNAVAILABLE", "暂时无法完成激活，请重试。");
      const bound = await bindLicense(env, product, order, deviceId);
      return {
        licenseId: bound.license_id,
        licenseToken: bound.license_token,
        receiptToken,
        productId: bound.product_id,
        productName: productLabel(product, bound.edition),
        deviceId,
      };
    }
    if (url.pathname === "/api/activate") {
      const token = requireString(body, "handoffToken", /^[a-f0-9]{64}$/);
      const deviceId = requireString(body, "deviceId", /^[a-f0-9]{64}$/);
      const productId = requireString(body, "productId", productIdPattern);
      if (productId === "com.komoridev.watermelon")
        throw new HttpError(409, "PLUGIN_ENTITLEMENT", "合成大西瓜自定义无需手环许可证，请在「合成大西瓜自定义工具」插件中验证当前爱发电账号。");
      const requestId = requireString(
        body,
        "requestId",
        /^[A-Za-z0-9_-]{16,80}$/,
      );
      const hash = await digest(token);
      const session = await env.DB.prepare(
        "SELECT * FROM sessions WHERE handoff_hash=? AND expires_at>?",
      )
        .bind(hash, now())
        .first<Session>();
      if (!session)
        throw new HttpError(
          410,
          "HANDOFF_EXPIRED",
          "激活凭证已过期，请重新查询订单号。",
        );
      if (
        session.device_id &&
        (session.device_id !== deviceId || session.request_id !== requestId)
      )
        throw new HttpError(
          409,
          "HANDOFF_USED",
          "该激活链接已用于另一请求，请重新验证订单。",
        );
      const order = await env.DB.prepare(
        "SELECT e.*,p.buyer_id FROM entitlements e JOIN purchases p USING(order_no) WHERE license_id=?",
      )
        .bind(session.license_id)
        .first<Entitlement>();
      if (!order) throw new HttpError(404, "ORDER_MISSING", "授权订单不存在。");
      if (order.product_id !== productId)
        throw new HttpError(
          409,
          "PRODUCT_MISMATCH",
          "激活链接与目标应用不匹配，请重新验证订单。",
        );
      const product = availableProduct(products, order.product_id);
      // 查询订单时刚核过爱发电：会话还新就沿用那次结论。「签发」这一步
      // 只留 D1，用户不再为一个已知结论多等一次外呼，爱发电抖动也不再
      // 直接把激活打成失败。会话放久了才重新核对付款状态。
      const fresh =
        typeof session.verified_at === "number" &&
        now() - session.verified_at <= VERIFIED_SESSION_SECONDS;
      if (
        !fresh &&
        !matchesProduct(await eligible(api, order.order_no), product)
      )
        throw new HttpError(
          404,
          "ORDER_NOT_ELIGIBLE",
          "此订单不再符合所选应用的授权条件。",
        );
      if (order.device_id && order.device_id !== deviceId)
        throw new HttpError(
          409,
          "DEVICE_BOUND",
          "此订单的应用授权已绑定其他设备，请联系创作者。",
        );
      // 型号规则在占用会话之前检查：被拒的买家先激活普通版后，还能拿同一个
      // 激活凭证直接重试升级，不必重新查询订单。
      await checkEdition(env, product, order, deviceId);
      const receiptToken = await receiptFor(env, hash, requestId, deviceId);
      const claimed = await env.DB.prepare(
        "UPDATE sessions SET device_id=?,request_id=?,receipt_hash=?,receipt_expires_at=? WHERE handoff_hash=? AND expires_at>? AND (device_id IS NULL OR (device_id=? AND request_id=?)) RETURNING handoff_hash",
      )
        .bind(
          deviceId,
          requestId,
          await digest(receiptToken),
          now() + 3600,
          hash,
          now(),
          deviceId,
          requestId,
        )
        .first();
      if (!claimed)
        throw new HttpError(409, "HANDOFF_USED", "该激活链接已被使用。");
      const bound = await bindLicense(env, product, order, deviceId);
      return {
        licenseId: bound.license_id,
        licenseToken: bound.license_token,
        receiptToken,
        productId: bound.product_id,
        deviceId,
      };
    }
    if (url.pathname === "/api/activation/report") {
      const token = requireString(body, "receiptToken", /^[a-f0-9]{64}$/);
      const deviceId = requireString(body, "deviceId", /^[a-f0-9]{64}$/);
      const requestId = requireString(
        body,
        "requestId",
        /^[A-Za-z0-9_-]{16,80}$/,
      );
      const licenseId = requireString(
        body,
        "licenseId",
        /^[A-Za-z0-9_-]{16,80}$/,
      );
      const result = requireString(body, "result", /^(activated|failed)$/);
      const session = await env.DB.prepare(
        "SELECT * FROM sessions WHERE receipt_hash=? AND receipt_expires_at>?",
      )
        .bind(await digest(token), now())
        .first<Session>();
      if (
        !session ||
        session.device_id !== deviceId ||
        session.request_id !== requestId ||
        session.license_id !== licenseId
      )
        throw new HttpError(401, "INVALID_RECEIPT", "激活回执无效或已过期。");
      const order = await env.DB.prepare(
        "SELECT e.*,p.buyer_id FROM entitlements e JOIN purchases p ON p.order_no=e.order_no WHERE e.license_id=? AND e.device_id=?",
      )
        .bind(licenseId, deviceId)
        .first<Entitlement>();
      if (!order)
        throw new HttpError(401, "INVALID_RECEIPT", "激活回执与授权不匹配。");
      // 创作者自用：只更新状态，不给自己发爱发电私信（发不出去会一直重试）。
      if (order.order_no.startsWith(CREATOR_ORDER_PREFIX)) {
        await env.DB.prepare(
          "UPDATE entitlements SET state=CASE WHEN state='activated' THEN state ELSE ? END,updated_at=? WHERE license_id=?",
        ).bind(result, now(), licenseId).run();
        return { notification: "sent" };
      }
      const content = activationNotice({
        result,
        productName: order.product_name,
        orderNo: order.order_no,
        deviceId,
        deviceModel: deviceModelOf(body),
        ip: operatorIp(request),
        activatedAt: now(),
      });
      await env.DB.batch([
        env.DB.prepare(
          "UPDATE entitlements SET state=CASE WHEN state='activated' THEN state ELSE ? END,updated_at=? WHERE license_id=? AND device_id=?",
        ).bind(result, now(), licenseId,deviceId),
        env.DB.prepare(
          "DELETE FROM outbox WHERE license_id=? AND result='failed' AND state='pending' AND ?='activated' AND EXISTS(SELECT 1 FROM entitlements WHERE license_id=? AND device_id=?)",
        ).bind(licenseId,result,licenseId,deviceId),
        env.DB.prepare(`INSERT INTO order_events(order_no,at,event) SELECT order_no,?,product_name||? FROM entitlements WHERE license_id=? AND device_id=?`)
          .bind(now(),result==='activated'?' · 设备安装成功':' · 设备安装失败',licenseId,deviceId),
        env.DB.prepare(
          "INSERT OR IGNORE INTO outbox(id,license_id,result,recipient,content,next_attempt) SELECT ?,?,?,?,?,? FROM entitlements WHERE (?='activated' OR state!='activated') AND license_id=? AND device_id=?",
        ).bind(
          licenseId + ":" + result,
          licenseId,
          result,
          order.buyer_id,
          content,
          now(),
          result,
          licenseId,
          deviceId,
        ),
      ]);
      await flushOutbox(env, api);
      const message = await env.DB.prepare(
        "SELECT state FROM outbox WHERE id=?",
      )
        .bind(
          licenseId +
            ":" +
            (order.state === "activated" ? "activated" : result),
        )
        .first<{ state: string }>();
      return { notification: message?.state === "sent" ? "sent" : "pending" };
    }
    if (url.pathname === "/api/activation/status") {
      const token = requireString(body, "statusToken", /^[a-f0-9]{64}$/);
      const row = await env.DB.prepare(
        "SELECT e.* FROM sessions s JOIN entitlements e ON s.license_id=e.license_id WHERE s.status_hash=? AND s.status_expires_at>?",
      )
        .bind(await digest(token), now())
        .first<Entitlement>();
      if (!row)
        throw new HttpError(
          410,
          "STATUS_EXPIRED",
          "状态查询已过期，请重新验证订单。",
        );
      const message = await env.DB.prepare(
        "SELECT state FROM outbox WHERE id=?",
      )
        .bind(row.license_id + ":" + row.state)
        .first<{ state: string }>();
      return {
        state: row.state,
        deviceId: row.device_id,
        notification: !message
          ? "none"
          : message.state === "sent"
            ? "sent"
            : "pending",
      };
    }
    throw new HttpError(404, "NOT_FOUND", "接口不存在。");
  }
  async function handle(request: Request, env: Env): Promise<Response> {
      const url = new URL(request.url);
      if (!url.pathname.startsWith("/api/"))
        return env.ASSETS
          ? env.ASSETS.fetch(request)
          : new Response("Kovela assets are not built.", { status: 404 });
      const headers = new Headers({
        "Content-Type": "application/json; charset=utf-8",
        "Cache-Control": "no-store",
        "X-Content-Type-Options": "nosniff",
        "Referrer-Policy": "no-referrer",
        Vary: "Origin",
      });
      const origin = request.headers.get("origin");
      if (origin && !allowedOrigin(env, url, origin))
        return Response.json(
          { error: { code: "ORIGIN_REJECTED", message: "请求来源不被允许。" } },
          { status: 403, headers },
        );
      if (origin) headers.set("Access-Control-Allow-Origin", origin);
      const ranking = url.pathname.startsWith(rankPrefix + "/");
      if (request.method === "OPTIONS") {
        headers.set("Access-Control-Allow-Methods", ranking
          ? "GET, POST, PATCH, PUT, DELETE, OPTIONS" : "GET, POST, OPTIONS");
        headers.set("Access-Control-Allow-Headers", "Content-Type, Authorization");
        return new Response(null, { status: 204, headers });
      }
      const ctx = new Context();
      try {
        if (request.method === "GET" && url.pathname.startsWith("/api/sponsors/avatars/"))
          return await sponsorAvatar(env.DB, url.pathname, headers, providerFetch);
        if (ranking) {
          const method = request.method;
          if (method !== "GET") {
            const ip = await digest(request.headers.get("CF-Connecting-IP") ?? "local");
            if (url.pathname === rankPrefix + "/players/me/pairing") {
              await limit(env, "rank-pair:" + ip, 12, 60);
            } else {
              const session = url.pathname === rankPrefix + "/sessions";
              await limit(env, (session ? "rank-session:" : "rank-write:") + ip, session ? 12 : 60, 60);
            }
          }
          const readBody = ["POST", "PATCH", "PUT"].includes(method) ||
            (method === "DELETE" && url.pathname === rankPrefix + "/players/me/pairing");
          const body = readBody ? await bodyOf(request) : {};
          return await rankRequest(request, url, env.DB, headers, body);
        }
        return Response.json(await dispatch(request, env, ctx), { headers });
      } catch (error) {
        const known = error instanceof HttpError;
        const status = known
          ? error.status
          : error instanceof AfdianError
            ? 502
            : 503;
        return Response.json(
          {
            error: {
              code: known
                ? error.code
                : error instanceof AfdianError
                  ? error.code
                  : "SERVICE_UNAVAILABLE",
              message:
                known || error instanceof AfdianError
                  ? error.message
                  : ranking ? "排行榜暂时不可用，请稍后重试。" : "验证服务暂时不可用，请稍后重试。",
            },
          },
          { status, headers },
        );
      } finally {
        await ctx.stop();
      }
  }
  return {
    async fetch(request: Request,env: Env,ctx?:ExecutionContext){
      const start=Date.now();
      const response=await handle(request,env);
      const path = new URL(request.url).pathname;
      if(ctx && path.startsWith('/api/') && path !== '/api/admin/d1Usage' && request.method !== 'OPTIONS')
        ctx.waitUntil(measure(env.DB,request,response.status,Date.now()-start).catch(()=>console.error('Kovela metrics write failed')));
      return response;
    },
    async scheduled(event: ScheduledController, env: Env): Promise<void> {
      if (event.cron === "*/15 * * * *") {
        // 排行榜清理失败不能阻止爱发电补单。
        await pruneRank(env.DB).catch(() => console.error("Kovela Rank receipt cleanup failed"));
      }
      if (
        !env.AFDIAN_TOKEN ||
        !/^[a-f0-9]{32}$/i.test(env.AFDIAN_USER_ID ?? "")
      )
        return;
      const ctx = new Context();
      try {
        const api = provider(env, ctx);
        await flushOutbox(env, api);
        await env.DB.batch([
          env.DB.prepare(
            "DELETE FROM sessions WHERE status_expires_at<? AND (receipt_expires_at IS NULL OR receipt_expires_at<?)",
          ).bind(now(), now()),
          env.DB.prepare("DELETE FROM rate_limits WHERE expires_at<?").bind(
            now(),
          ),
        ]);
        const products = catalog(env);
        if (event.cron === OUTBOX_CRON) {
          await astroboxRelay(env.DB, products, api, providerFetch).flush()
            .catch(() => console.error("AstroBox delivery queue failed"));
        }
        if ((event.cron ?? '').trim() !== OUTBOX_CRON) {
          await reconcileOrders(env, api, products);
          await scheduleImport(env.DB);
        }
        await advanceImport(env, api, products);
      } finally {
        await ctx.stop();
      }
    },
  };
}
export default createWorker();
