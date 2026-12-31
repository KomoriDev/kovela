import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { readFile, readdir, writeFile, mkdtemp, rm } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { tmpdir } from "node:os";
import path from "node:path";
import { getPlatformProxy } from "wrangler";
import { createWorker, type Env } from "../src/index";
import AfdianService, { type AfdianOrder } from "@kovela/afdian";
import { Context } from "cordis";
import { IMPORT_DAILY_LIMIT, importStep, scheduleImport, startImport, storeOrders } from "../src/afdian-sync";
import type { ProductConfig } from "@kovela/protocol";
import { verifyLicense } from "@kovela/license";
import { signLicense } from "@kovela/license/signing";
import { issueOfflineLicense, main as issueOfflineCommand } from "../../../scripts/issue-offline.mjs";

const origin = "https://kovela.example.com";
const issuer = generateKeyPairSync("ed25519");
const seed = issuer.privateKey
  .export({ format: "der", type: "pkcs8" })
  .subarray(-32)
  .toString("hex");
const publicKey = issuer.publicKey
  .export({ format: "der", type: "spki" })
  .subarray(-32)
  .toString("hex");
const providerKey = generateKeyPairSync("rsa", { modulusLength: 2048 });
const buyer = "b".repeat(32);
const plan = "c".repeat(32);
const products: ProductConfig[] = [
  {
    productId: "com.komoridev.tankturmoil",
    productName: "坦克动荡",
    purchaseUrl: "",
    planIds: [plan],
    skuIds: ["sku-a"],
  },
  {
    productId: "com.komoridev.reader",
    productName: "阅读器",
    purchaseUrl: "",
    planIds: [plan],
    skuIds: ["sku-b"],
  },
];
const orderNo = "202609131234567890123456789";
const bundleNo = "202609131234567890123456790";
const redeemedNo = "202609131234567890123456791";
const unpaidNo = "202609131234567890123456792";
const orders: Record<string, AfdianOrder> = {
  [orderNo]: {
    out_trade_no: orderNo,
    user_id: buyer,
    plan_id: plan,
    total_amount: "5.00",
    status: 2,
    sku_detail: [{ sku_id: "sku-a", count: 1 }],
  },
  [bundleNo]: {
    out_trade_no: bundleNo,
    user_id: buyer,
    plan_id: plan,
    total_amount: "10.00",
    status: 2,
    sku_detail: [
      { sku_id: "sku-a", count: 1 },
      { sku_id: "sku-b", count: 1 },
    ],
  },
  [redeemedNo]: {
    out_trade_no: redeemedNo,
    user_id: buyer,
    plan_id: plan,
    total_amount: "0.00",
    status: 2,
    sku_detail: [{ sku_id: "sku-a", count: 1 }],
  },
  [unpaidNo]: {
    out_trade_no: unpaidNo,
    user_id: buyer,
    plan_id: plan,
    total_amount: "0.00",
    status: 1,
    sku_detail: [{ sku_id: "sku-a", count: 1 }],
  },
};
const hash = (value: string) =>
  createHash("sha256").update(value).digest("hex");

async function migrate(db: D1Database, name: string) {
  const sql = await readFile(
    new URL("../migrations/" + name, import.meta.url),
    "utf8",
  );
  await db.batch(
    sql
      .split(";")
      .map((part) => part.trim())
      .filter(Boolean)
      .map((part) => db.prepare(part)),
  );
}

// 迁移脚本只会增加：测试统一按顺序全量应用，免得每加一条就漏掉一处。
async function migrationNames() {
  const directory = new URL("../migrations/", import.meta.url);
  return (await readdir(directory))
    .filter((name) => name.endsWith(".sql"))
    .sort();
}
async function migrateAll(db: D1Database) {
  for (const name of await migrationNames()) await migrate(db, name);
}
// 升级路径的测试要先写旧数据，再接着应用剩余脚本。
async function migrateAfter(db: D1Database, name: string) {
  for (const item of await migrationNames()) if (item > name) await migrate(db, item);
}

async function fixture(
  t: TestContext,
  queryOrder: (orderNo: string) => unknown = (orderNo) => orders[orderNo],
) {
  const platform = await getPlatformProxy<Env>({
    configPath: fileURLToPath(new URL("./wrangler.jsonc", import.meta.url)),
    persist: false,
    remoteBindings: false,
    envFiles: [],
  });
  t.after(() => platform.dispose());
  const db = platform.env.DB;
  const messages: string[] = [];
  const env: Env = {
    DB: db,
    PUBLIC_ORIGIN: "http://127.0.0.1:5173",
    DEV_MODE: "true",
    PRODUCTS: products,
    AFDIAN_USER_ID: "a".repeat(32),
    AFDIAN_TOKEN: "provider-token",
    LICENSE_SIGNING_SEED: seed,
    WEBHOOK_TOKEN: "w".repeat(32),
    AFDIAN_WEBHOOK_PUBLIC_KEY: providerKey.publicKey
      .export({ format: "pem", type: "spki" })
      .toString(),
  };
  const worker = createWorker(async (input, init) => {
    const params = JSON.parse(JSON.parse(String(init?.body)).params);
    if (String(input).endsWith("/query-order")) {
      const order = queryOrder(params.out_trade_no);
      return Response.json({ ec: 200, data: { list: order ? [order] : [] } });
    }
    assert.ok(String(input).endsWith("/send-msg"));
    assert.equal(params.recipient, buyer);
    messages.push(params.content);
    return Response.json({ ec: 200, data: {} });
  });
  const post = (path: string, body: unknown) =>
    worker.fetch(
      new Request(env.PUBLIC_ORIGIN + path, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body),
      }),
      env,
    );
  const ok = async (path: string, body: unknown) => {
    const response = await post(path, body);
    const value = await response.json();
    assert.equal(response.status, 200, JSON.stringify(value));
    return value;
  };
  return { db, env, worker, post, ok, messages };
}

test('admin accepts loopback aliases only on the configured local development origin', async t => {
  const { db, env, worker } = await fixture(t);
  await migrateAll(db);
  env.ADMIN_KEY = 'e'.repeat(64);
  const login = (origin: string, host = 'http://127.0.0.1:8787') => worker.fetch(
    new Request(host + '/api/admin/session', {
      method: 'POST',
      headers: { Origin: origin, Authorization: `Bearer ${env.ADMIN_KEY}`, 'Content-Type': 'application/json' },
      body: '{}',
    }), env,
  );
  const localhost = 'http://localhost:5173';
  const accepted = await login(localhost);
  assert.equal(accepted.status, 200);
  assert.equal(accepted.headers.get('Access-Control-Allow-Origin'), localhost);
  for (const source of ['http://localhost:5174', 'https://localhost:5173', 'http://localhost.example:5173', 'null']) {
    const blocked = await login(source);
    assert.equal(blocked.status, 403);
    assert.equal(blocked.headers.has('Access-Control-Allow-Origin'), false);
  }
  assert.equal((await login(localhost, origin)).status, 403);
  env.DEV_MODE = 'false';
  assert.equal((await login(localhost)).status, 403);
});

test("public origin verifies an order without Turnstile and then rate-limits that order", async (t) => {
  const { db, env, worker, post, ok } = await fixture(t);
  env.PUBLIC_ORIGIN = origin;
  env.DEV_MODE = "false";
  await migrateAll(db);
  const response = await worker.fetch(new Request(origin + "/api/config"), env);
  assert.equal(response.status, 200);
  const config = await response.json();
  assert.deepEqual(
    config.products.map((p: { productId: string }) => p.productId),
    products.map((p) => p.productId),
  );
  assert.equal(config.verificationEnabled, true);
  assert.equal(config.turnstileSiteKey, "");
  const found = await ok("/api/orders/lookup", { orderNo });
  assert.equal(found.orderNo, orderNo);
  assert.equal(found.items.length, 1);
  assert.equal(found.items[0].productId, products[0].productId);
  assert.equal(found.items[0].productName, products[0].productName);
  assert.match(found.items[0].handoffToken, /^[a-f0-9]{64}$/);
  const bundle = await ok("/api/orders/lookup", { orderNo: bundleNo });
  assert.deepEqual(
    bundle.items.map((item: { productId: string }) => item.productId).sort(),
    products.map((product) => product.productId).sort(),
  );
  for (let attempt = 0; attempt < 3; attempt += 1) {
    const blocked = await post("/api/orders/verify", {
      orderNo,
      productId: products[0].productId,
    });
    assert.equal(blocked.status, 503);
    assert.equal((await blocked.json()).error.code, "NOT_CONFIGURED");
  }
  const limited = await post("/api/orders/lookup", { orderNo });
  assert.equal(limited.status, 429);
  assert.equal((await limited.json()).error.code, "RATE_LIMITED");
});

test("completed zero-price redemptions can activate and notify without admitting unpaid orders", async (t) => {
  const { db, env, worker, post, ok, messages } = await fixture(t);
  await migrateAll(db);
  const product = products[0];
  const unpaid = await post("/api/orders/verify", {
    orderNo: unpaidNo,
    productId: product.productId,
  });
  assert.equal(unpaid.status, 404);
  assert.equal((await unpaid.json()).error.code, "ORDER_NOT_ELIGIBLE");

  const order = orders[redeemedNo];
  await ok("/api/webhooks/afdian?token=" + env.WEBHOOK_TOKEN, {
    ec: 200,
    data: {
      type: "order",
      order,
      sign: sign(
        "sha256",
        Buffer.from(redeemedNo + buyer + plan + order.total_amount),
        providerKey.privateKey,
      ).toString("base64"),
    },
  });
  const persisted = await db
    .prepare("SELECT payment_status FROM purchases WHERE order_no=?")
    .bind(redeemedNo)
    .first<{ payment_status: number }>();
  assert.equal(persisted?.payment_status, 2);

  const wrongProduct = await post("/api/orders/verify", {
    orderNo: redeemedNo,
    productId: products[1].productId,
  });
  assert.equal(wrongProduct.status, 404);
  const session = await ok("/api/orders/verify", {
    orderNo: redeemedNo,
    productId: product.productId,
  });
  const deviceId = "f".repeat(64);
  const requestId = "redeemed-order-activation-0001";
  const issued = await ok("/api/activate", {
    handoffToken: session.handoffToken,
    productId: product.productId,
    deviceId,
    requestId,
  });
  assert.equal(
    verifyLicense(issued.licenseToken, publicKey, product.productId, deviceId)
      ?.licenseId,
    issued.licenseId,
  );
  assert.match(messages[0], /感谢您购买 坦克动荡/);
  assert.match(messages[0], new RegExp(redeemedNo));
  assert.match(messages[0], /请打开 AstroBox 的 Kovela 插件/);
  assert.doesNotMatch(messages[0], /传送门/);
  assert.match(messages[0], /售后群：993666186/);
  const reportedResponse = await worker.fetch(
    new Request(env.PUBLIC_ORIGIN + "/api/activation/report", {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        "CF-Connecting-IP": "203.0.113.10",
      },
      body: JSON.stringify({
        receiptToken: issued.receiptToken,
        licenseId: issued.licenseId,
        requestId,
        deviceId,
        deviceModel: "Xiaomi Smart Band 11",
        result: "activated",
      }),
    }),
    env,
  );
  const reported = await reportedResponse.json();
  assert.equal(reportedResponse.status, 200, JSON.stringify(reported));
  assert.equal(reported.notification, "sent");
  assert.equal(messages.length, 2);
  assert.match(messages[1], /成功激活 坦克动荡/);
  assert.match(messages[1], /软件名称：坦克动荡/);
  assert.match(messages[1], /20\d{2}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}/);
  assert.match(messages[1], /设备型号：Xiaomi Smart Band 11/);
  assert.match(messages[1], new RegExp("设备码：" + deviceId));
  assert.match(messages[1], /操作IP：203\.0\.113\.10/);
  assert.match(messages[1], /温馨提示：若本次操作非本人执行/);
});

test("purchase webhook still sends the guide when query-order is loose or not indexed yet", async (t) => {
  const paid = orders[orderNo];
  const hook = {
    ec: 200,
    data: {
      type: "order",
      order: paid,
      sign: sign(
        "sha256",
        Buffer.from(orderNo + buyer + plan + paid.total_amount),
        providerKey.privateKey,
      ).toString("base64"),
    },
  };
  const loose = await fixture(t, () => ({
    ...paid,
    status: "2",
    total_amount: 5,
  }));
  await migrateAll(loose.db);
  await loose.ok("/api/webhooks/afdian?token=" + loose.env.WEBHOOK_TOKEN, hook);
  assert.match(loose.messages[0], /感谢您购买 坦克动荡/);
  assert.match(loose.messages[0], new RegExp(orderNo));

  const delayed = await fixture(t, () => null);
  await migrateAll(delayed.db);
  delayed.env.PRODUCTS = [{ ...products[0], skuIds: [] }];
  const bare = await delayed.worker.fetch(
    new Request(
      delayed.env.PUBLIC_ORIGIN +
        "/api/webhooks/afdian?token=" +
        delayed.env.WEBHOOK_TOKEN,
      { method: "POST", body: JSON.stringify(hook) },
    ),
    delayed.env,
  );
  assert.equal(bare.status, 200, await bare.clone().text());
  assert.match(delayed.messages[0], new RegExp(orderNo));

  const waiting = await fixture(t, () => null);
  await migrateAll(waiting.db);
  const held = await waiting.post(
    "/api/webhooks/afdian?token=" + waiting.env.WEBHOOK_TOKEN,
    hook,
  );
  assert.equal(held.status, 503);
  assert.equal((await held.json()).error.code, "ORDER_NOT_FOUND");
  assert.equal(waiting.messages.length, 0);
});

test("SKUs, handoffs, signatures, bindings and reports remain isolated for products sharing an order", async (t) => {
  const { db, env, post, ok, messages } = await fixture(t);
  await migrateAll(db);
  const [a, b] = products;
  assert.equal(
    (await post("/api/orders/verify", { orderNo, productId: b.productId }))
      .status,
    404,
  );
  const single = await ok("/api/orders/verify", {
    orderNo,
    productId: a.productId,
  });
  const singleInput = {
    handoffToken: single.handoffToken,
    deviceId: "1".repeat(64),
    requestId: "single-activation-request",
  };
  const mismatch = await post("/api/activate", {
    ...singleInput,
    productId: b.productId,
  });
  assert.equal(mismatch.status, 409);
  assert.equal((await mismatch.json()).error.code, "PRODUCT_MISMATCH");
  const grant = await ok("/api/activate", {
    ...singleInput,
    productId: a.productId,
  });
  assert.equal(
    verifyLicense(
      grant.licenseToken,
      publicKey,
      a.productId,
      singleInput.deviceId,
    )?.licenseId,
    grant.licenseId,
  );
  assert.equal(
    verifyLicense(
      grant.licenseToken,
      publicKey,
      b.productId,
      singleInput.deviceId,
    ),
    null,
  );

  const bundle = orders[bundleNo];
  const hook = {
    ec: 200,
    data: {
      type: "order",
      order: bundle,
      sign: sign(
        "sha256",
        Buffer.from(bundleNo + buyer + plan + bundle.total_amount),
        providerKey.privateKey,
      ).toString("base64"),
    },
  };
  await ok("/api/webhooks/afdian?token=" + env.WEBHOOK_TOKEN, hook);
  const sessions = await Promise.all(
    products.map((product) =>
      ok("/api/orders/verify", {
        orderNo: bundleNo,
        productId: product.productId,
      }),
    ),
  );
  await ok("/api/webhooks/afdian?token=" + env.WEBHOOK_TOKEN, hook);
  const requests = products.map((product, index) => ({
    productId: product.productId,
    handoffToken: sessions[index].handoffToken,
    deviceId: String(index + 2).repeat(64),
    requestId: "bundle-activation-request-" + index,
  }));
  const grants = await Promise.all(
    requests.map((request) => ok("/api/activate", request)),
  );
  assert.notEqual(grants[0].licenseId, grants[1].licenseId);
  for (const [index, issued] of grants.entries()) {
    assert.equal(
      verifyLicense(
        issued.licenseToken,
        publicKey,
        products[index].productId,
        requests[index].deviceId,
      )?.licenseId,
      issued.licenseId,
    );
    assert.equal(
      (await ok("/api/activate", requests[index])).licenseToken,
      issued.licenseToken,
    );
  }
  const reports = grants.map((issued, index) => ({
    receiptToken: issued.receiptToken,
    licenseId: issued.licenseId,
    deviceId: issued.deviceId,
    requestId: requests[index].requestId,
    result: index === 0 ? "failed" : "activated",
  }));
  assert.equal(
    (
      await post("/api/activation/report", {
        ...reports[0],
        licenseId: grants[1].licenseId,
      })
    ).status,
    401,
  );
  await ok("/api/activation/report", reports[0]);
  await ok("/api/activation/report", reports[1]);
  const states = await Promise.all(
    sessions.map((session) =>
      ok("/api/activation/status", { statusToken: session.statusToken }),
    ),
  );
  assert.deepEqual(
    states.map((state) => state.state),
    ["failed", "activated"],
  );
  assert.deepEqual(
    states.map((state) => state.deviceId),
    requests.map((request) => request.deviceId),
  );
  const notices = messages.filter((message) =>
    message.includes("为你分配商品激活订单号"),
  );
  const results = messages.filter((message) => !notices.includes(message));
  assert.ok(
    notices.some((message) => message.includes("感谢您购买 坦克动荡、阅读器")),
  );
  assert.ok(results[0].includes(a.productName));
  assert.ok(results[1].includes(b.productName));
  const rebound = await ok("/api/orders/verify", {
    orderNo: bundleNo,
    productId: a.productId,
  });
  assert.equal(rebound.boundDeviceId, requests[0].deviceId);
  assert.equal(
    (
      await post("/api/activate", {
        ...requests[0],
        handoffToken: rebound.handoffToken,
        deviceId: requests[1].deviceId,
      })
    ).status,
    409,
  );
});

test("upgrading preserves existing licenses, device bindings, status tokens and pending notifications", async (t) => {
  const { db, ok, messages } = await fixture(t);
  await migrate(db, "0001_initial.sql");
  const licenseId = "legacy-license-00000001";
  const deviceId = "4".repeat(64);
  const handoffToken = "5".repeat(64);
  const statusToken = "6".repeat(64);
  const receiptToken = "7".repeat(64);
  const requestId = "legacy-request-00000001";
  const time = Math.floor(Date.now() / 1000);
  const licenseToken = signLicense(
    {
      v: 1,
      licenseId,
      productId: products[0].productId,
      deviceId,
      issuedAt: time,
    },
    seed,
  );
  await db.batch([
    db
      .prepare(
        "INSERT INTO orders(order_no,buyer_id,plan_id,license_id,device_id,license_token,issued_at,state,payment_status,updated_at) VALUES(?,?,?,?,?,?,?,'activated',2,?)",
      )
      .bind(
        orderNo,
        buyer,
        plan,
        licenseId,
        deviceId,
        licenseToken,
        time,
        time,
      ),
    db
      .prepare(
        "INSERT INTO sessions(handoff_hash,status_hash,order_no,expires_at,status_expires_at,device_id,request_id,receipt_hash,receipt_expires_at) VALUES(?,?,?,?,?,?,?,?,?)",
      )
      .bind(
        hash(handoffToken),
        hash(statusToken),
        orderNo,
        time + 600,
        time + 3600,
        deviceId,
        requestId,
        hash(receiptToken),
        time + 3600,
      ),
    db
      .prepare(
        "INSERT INTO outbox(id,order_no,result,recipient,content,next_attempt) VALUES(?,?,'activated',?,?,0)",
      )
      .bind(
        licenseId + ":activated",
        orderNo,
        buyer,
        "existing activation notification",
      ),
  ]);
  await migrateAfter(db, "0001_initial.sql");
  const state = await ok("/api/activation/status", { statusToken });
  assert.deepEqual(state, {
    state: "activated",
    deviceId,
    notification: "pending",
  });
  assert.equal(
    (
      await ok("/api/activation/report", {
        receiptToken,
        deviceId,
        requestId,
        licenseId,
        result: "activated",
      })
    ).notification,
    "sent",
  );
  assert.deepEqual(messages, ["existing activation notification"]);
  const issued = await ok("/api/activate", {
    handoffToken,
    deviceId,
    requestId,
    productId: products[0].productId,
  });
  assert.equal(issued.licenseToken, licenseToken);
  assert.equal(
    verifyLicense(
      issued.licenseToken,
      publicKey,
      products[0].productId,
      deviceId,
    )?.licenseId,
    licenseId,
  );
  const session = await ok("/api/orders/verify", {
    orderNo,
    productId: products[0].productId,
  });
  assert.equal(session.boundDeviceId, deviceId);
});

test("offline issuance shares the online device binding and only exports signed device licenses", async (t) => {
  const { db, env, worker, ok } = await fixture(t);
  env.PUBLIC_ORIGIN = origin;
  env.DEV_MODE = "false";
  await migrateAll(db);
  const deviceId = "a".repeat(64);
  const request = {
    v: 1, type: "kovela-offline-request", orderNo,
    productId: products[0].productId, deviceId,
  };
  let ip = 0;
  const transport: typeof fetch = (input, init) => worker.fetch(
    new Request(String(input), { ...init, headers: { ...init?.headers, "CF-Connecting-IP": `192.0.2.${++ip}` } }), env,
  );
  const options = { origin, transport, verificationKey: publicKey };
  const first = await issueOfflineLicense(request, options);
  const repeated = await issueOfflineLicense(request, options);
  assert.equal(repeated.licenseToken, first.licenseToken);
  assert.deepEqual(Object.keys(first).sort(), ["v", "type", "productId", "productName", "deviceId", "licenseId", "licenseToken"].sort());
  assert.equal(verifyLicense(first.licenseToken, publicKey, request.productId, deviceId)?.licenseId, first.licenseId);
  assert.equal(verifyLicense(first.licenseToken, publicKey, request.productId, "b".repeat(64)), null);
  await assert.rejects(issueOfflineLicense({ ...request, deviceId: "b".repeat(64) }, options), /DEVICE_BOUND/);
  const online = await ok("/api/orders/lookup", { orderNo });
  const blocked = await worker.fetch(new Request(origin + "/api/activate", {
    method: "POST", headers: { "Content-Type": "application/json", "CF-Connecting-IP": "192.0.2.99" },
    body: JSON.stringify({ handoffToken: online.items[0].handoffToken, productId: request.productId, deviceId: "b".repeat(64), requestId: "online-conflict-request-001" }),
  }), env);
  assert.equal(blocked.status, 409);
  assert.equal((await blocked.json()).error.code, "DEVICE_BOUND");
  const bound = await db.prepare("SELECT device_id,license_token,state FROM entitlements WHERE license_id=?").bind(first.licenseId).first();
  assert.deepEqual(bound, { device_id: deviceId, license_token: first.licenseToken, state: "issued" });
});

test("offline issuer rejects unpaid orders, wrong products and an invalid server signature", async (t) => {
  const { db, env, worker } = await fixture(t);
  env.PUBLIC_ORIGIN = origin;
  env.DEV_MODE = "false";
  await migrateAll(db);
  const request = { v: 1, type: "kovela-offline-request", orderNo: unpaidNo, productId: products[0].productId, deviceId: "a".repeat(64) };
  const transport: typeof fetch = (input, init) => worker.fetch(new Request(String(input), init), env);
  const options = { origin, transport, verificationKey: publicKey };
  await assert.rejects(issueOfflineLicense(request, options), /ORDER_NOT_ELIGIBLE/);
  await assert.rejects(issueOfflineLicense({ ...request, orderNo, productId: products[1].productId }, options), /does not include/);
  await assert.rejects(issueOfflineLicense({ ...request, orderNo }, { ...options, verificationKey: "0".repeat(64) }), /failed signature/);
  const state = await db.prepare("SELECT device_id,license_token FROM entitlements WHERE order_no=? AND product_id=?").bind(unpaidNo, products[0].productId).first();
  assert.equal(state, null);
});

test("offline issuance racing an online activation cannot bind one order to two devices", async (t) => {
  const { db, env, worker, ok } = await fixture(t);
  env.PUBLIC_ORIGIN = origin;
  env.DEV_MODE = "false";
  await migrateAll(db);
  const online = await ok("/api/orders/lookup", { orderNo });
  const transport: typeof fetch = (input, init) => worker.fetch(new Request(String(input), init), env);
  const offline = issueOfflineLicense({ v: 1, type: "kovela-offline-request", orderNo, productId: products[0].productId, deviceId: "a".repeat(64) }, { origin, transport, verificationKey: publicKey });
  const competing = worker.fetch(new Request(origin + "/api/activate", {
    method: "POST", headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ handoffToken: online.items[0].handoffToken, productId: products[0].productId, deviceId: "b".repeat(64), requestId: "competing-online-request-001" }),
  }), env);
  const [issued, response] = await Promise.all([offline.then((value) => ({ value, error: null }), (error) => ({ value: null, error })), competing]);
  const successful = Number(issued.value !== null) + Number(response.status === 200);
  assert.equal(successful, 1);
  if (issued.error) assert.match(issued.error.message, /DEVICE_BOUND/);
  if (response.status !== 200) assert.equal((await response.json()).error.code, "DEVICE_BOUND");
  const bound = await db.prepare("SELECT device_id,license_token FROM entitlements WHERE order_no=? AND product_id=?").bind(orderNo, products[0].productId).first<{ device_id: string; license_token: string }>();
  assert.equal(bound?.device_id, issued.value ? "a".repeat(64) : "b".repeat(64));
  assert.equal(verifyLicense(bound?.license_token, publicKey, products[0].productId, bound!.device_id)?.deviceId, bound?.device_id);
});

test("offline CLI exports a verified file and refuses to overwrite or leave a failed output", async (t) => {
  const { db, env, worker } = await fixture(t);
  env.PUBLIC_ORIGIN = origin;
  env.DEV_MODE = "false";
  await migrateAll(db);
  const directory = await mkdtemp(path.join(tmpdir(), "kovela-offline-cli-"));
  t.after(() => rm(directory, { recursive: true, force: true }));
  const inputFile = path.join(directory, "request.json");
  const outputFile = path.join(directory, "license.json");
  const failedFile = path.join(directory, "failed.json");
  const request = { v: 1, type: "kovela-offline-request", orderNo, productId: products[0].productId, deviceId: "a".repeat(64) };
  await writeFile(inputFile, JSON.stringify(request));
  const transport: typeof fetch = (input, init) => worker.fetch(new Request(String(input), init), env);
  const dependencies = { transport, verificationKey: publicKey };
  const args = ["--", "--request", inputFile, "--output", outputFile, "--origin", origin];
  await issueOfflineCommand(args, dependencies);
  const exported = JSON.parse(await readFile(outputFile, "utf8"));
  assert.equal(verifyLicense(exported.licenseToken, publicKey, request.productId, request.deviceId)?.licenseId, exported.licenseId);
  assert.equal(exported.receiptToken, undefined);
  assert.equal(exported.handoffToken, undefined);
  await assert.rejects(issueOfflineCommand(args, dependencies), { code: "EEXIST" });
  await writeFile(inputFile, JSON.stringify({ ...request, orderNo: unpaidNo }));
  await assert.rejects(issueOfflineCommand(["--request", inputFile, "--output", failedFile, "--origin", origin], dependencies), /ORDER_NOT_ELIGIBLE/);
  await assert.rejects(readFile(failedFile), { code: "ENOENT" });
});

test("account activation issues a bound license from a live Afdian check and reuses the receipt flow", async (t) => {
  const { db, env, worker, post, ok, messages } = await fixture(t);
  env.PUBLIC_ORIGIN = origin;
  env.DEV_MODE = "false";
  await migrateAll(db);
  // 订单先入库（正常路径是 webhook）；账号维度只认库里已有的候选订单。
  await ok("/api/webhooks/afdian?token=" + env.WEBHOOK_TOKEN, {
    ec: 200,
    data: {
      type: "order",
      order: orders[orderNo],
      sign: sign(
        "sha256",
        Buffer.from(orderNo + buyer + plan + orders[orderNo].total_amount),
        providerKey.privateKey,
      ).toString("base64"),
    },
  });
  const deviceId = "a".repeat(64);
  const hostId = "ab-install-" + "1".repeat(32);

  const listed = await ok("/api/account/products", { afdianUserId: buyer, hostId });
  assert.deepEqual(listed, {
    afdianUserId: buyer,
    items: [
      {
        productId: products[0].productId,
        productName: products[0].productName,
        boundDeviceId: null,
      },
    ],
  });
  // 别的账号什么都没有；这条路径不返回订单详情。
  assert.deepEqual(
    (await ok("/api/account/products", { afdianUserId: "e".repeat(32) })).items,
    [],
  );

  const requestId = "account-activate-request-01";
  const issued = await ok("/api/account/activate", {
    afdianUserId: buyer,
    productId: products[0].productId,
    deviceId,
    requestId,
    hostId,
  });
  assert.equal(issued.deviceId, deviceId);
  assert.equal(issued.productId, products[0].productId);
  assert.equal(
    verifyLicense(issued.licenseToken, publicKey, products[0].productId, deviceId)?.licenseId,
    issued.licenseId,
  );
  // 同设备重发返回原许可证；换设备则拒绝——同一订单只绑定第一台设备。
  const repeated = await ok("/api/account/activate", {
    afdianUserId: buyer,
    productId: products[0].productId,
    deviceId,
    requestId,
  });
  assert.equal(repeated.licenseToken, issued.licenseToken);
  assert.equal(
    (
      await post("/api/account/activate", {
        afdianUserId: buyer,
        productId: products[0].productId,
        deviceId: "f".repeat(64),
        requestId: "account-activate-request-02",
      })
    ).status,
    404,
  );
  // 回执、状态查询与私信通知沿用在线激活那条路径。
  assert.equal(
    (
      await ok("/api/activation/report", {
        receiptToken: issued.receiptToken,
        requestId,
        deviceId,
        licenseId: issued.licenseId,
        result: "activated",
      })
    ).notification,
    "sent",
  );
  assert.equal(messages.length, 2, "购买引导与激活通知各一条");
  assert.equal(
    (
      await ok("/api/account/products", { afdianUserId: buyer })
    ).items[0].boundDeviceId,
    deviceId,
  );
});

test("creator account activates every product on any device without an Afdian order", async (t) => {
  let queries = 0;
  const { db, env, ok, messages } = await fixture(t, (number) => { queries += 1; return orders[number]; });
  env.PUBLIC_ORIGIN = origin;
  env.DEV_MODE = "false";
  await migrateAll(db);
  const creator = env.AFDIAN_USER_ID.toUpperCase();
  const listed = await ok("/api/account/products", { afdianUserId: creator });
  assert.deepEqual(
    listed.items.map((item: { productId: string }) => item.productId),
    products.map((product) => product.productId),
  );
  for (const [index, deviceId] of ["1".repeat(64), "2".repeat(64)].entries()) {
    const requestId = "creator-activate-request-0" + index;
    const issued = await ok("/api/account/activate", {
      afdianUserId: creator,
      productId: products[0].productId,
      deviceId,
      requestId,
    });
    assert.equal(
      verifyLicense(issued.licenseToken, publicKey, products[0].productId, deviceId)?.licenseId,
      issued.licenseId,
    );
    const again = await ok("/api/account/activate", {
      afdianUserId: creator,
      productId: products[0].productId,
      deviceId,
      requestId,
    });
    assert.equal(again.licenseToken, issued.licenseToken);
    assert.equal(
      (await ok("/api/activation/report", {
        receiptToken: issued.receiptToken,
        requestId,
        deviceId,
        licenseId: issued.licenseId,
        result: "activated",
      })).notification,
      "sent",
    );
  }
  assert.equal(queries, 0, "创作者不查爱发电订单");
  assert.equal(messages.length, 0, "不给自己发私信");
  assert.equal(
    (await db.prepare("SELECT COUNT(*) AS n FROM outbox").first<{ n: number }>())?.n,
    0,
  );
  // 合成记录不会混进普通买家的候选订单。
  assert.deepEqual((await ok("/api/account/products", { afdianUserId: buyer })).items, []);
});

test("admin signing authenticates before orders and shares online device bindings", async (t) => {
  let queries = 0;
  const { db, env, worker, ok } = await fixture(t, (number) => { queries += 1; return orders[number]; });
  env.PUBLIC_ORIGIN = origin;
  env.DEV_MODE = "false";
  env.ADMIN_KEY = "e".repeat(64);
  await migrateAll(db);
  const input = { v: 1, type: "kovela-offline-request", orderNo, productId: products[0].productId, deviceId: "a".repeat(64) };
  const admin = (path: string, value: unknown, key?: string) => worker.fetch(new Request(origin + path, {
    method: "POST", headers: { "Content-Type": "application/json", ...(key ? { Authorization: `Bearer ${key}` } : {}) }, body: JSON.stringify(value),
  }), env);
  for (const key of [undefined, "f".repeat(64)]) assert.equal((await admin("/api/admin/licenses", input, key)).status, 401);
  assert.equal(queries, 0);
  assert.equal(await db.prepare("SELECT COUNT(*) AS total FROM entitlements").first("total"), 0);
  assert.deepEqual(await (await admin("/api/admin/session", {}, env.ADMIN_KEY)).json(), { authenticated: true });
  const response = await admin("/api/admin/licenses", input, env.ADMIN_KEY);
  assert.equal(response.status, 200);
  const license = await response.json();
  assert.equal(verifyLicense(license.licenseToken, publicKey, input.productId, input.deviceId)?.licenseId, license.licenseId);
  assert.deepEqual(Object.keys(license).sort(), ["v", "type", "productId", "productName", "deviceId", "licenseId", "licenseToken"].sort());
  const repeated = await (await admin("/api/admin/licenses", input, env.ADMIN_KEY)).json();
  assert.equal(repeated.licenseToken, license.licenseToken);
  assert.equal((await admin("/api/admin/licenses", { ...input, deviceId: "b".repeat(64) }, env.ADMIN_KEY)).status, 409);
  assert.equal((await admin("/api/admin/licenses", { ...input, orderNo: unpaidNo }, env.ADMIN_KEY)).status, 404);
  assert.equal((await admin("/api/admin/licenses", { ...input, productId: products[1].productId }, env.ADMIN_KEY)).status, 404);
  const online = await ok("/api/orders/lookup", { orderNo });
  const competing = await worker.fetch(new Request(origin + "/api/activate", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ handoffToken: online.items[0].handoffToken, productId: input.productId, deviceId: "b".repeat(64), requestId: "admin-online-conflict-001" }) }), env);
  assert.equal(competing.status, 409);
  assert.deepEqual(await db.prepare("SELECT device_id,state FROM entitlements WHERE license_id=?").bind(license.licenseId).first(), { device_id: input.deviceId, state: "issued" });
  env.ADMIN_KEY = undefined;
  assert.equal((await admin("/api/admin/licenses", input, "e".repeat(64))).status, 503);
});

test("admin issuance racing online activation cannot bind two devices", async (t) => {
  const { db, env, worker, ok } = await fixture(t);
  env.PUBLIC_ORIGIN = origin;
  env.DEV_MODE = "false";
  env.ADMIN_KEY = "e".repeat(64);
  await migrateAll(db);
  const online = await ok("/api/orders/lookup", { orderNo });
  const responses = await Promise.all([
    worker.fetch(new Request(origin + "/api/admin/licenses", { method: "POST", headers: { "Content-Type": "application/json", Authorization: `Bearer ${env.ADMIN_KEY}` }, body: JSON.stringify({ v: 1, type: "kovela-offline-request", orderNo, productId: products[0].productId, deviceId: "a".repeat(64) }) }), env),
    worker.fetch(new Request(origin + "/api/activate", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ handoffToken: online.items[0].handoffToken, productId: products[0].productId, deviceId: "b".repeat(64), requestId: "admin-online-race-001" }) }), env),
  ]);
  assert.deepEqual(responses.map((response) => response.status).sort(), [200, 409]);
  const successful = await responses.find((response) => response.status === 200)!.json();
  const bound = await db.prepare("SELECT device_id,license_token FROM entitlements WHERE order_no=? AND product_id=?").bind(orderNo, products[0].productId).first<{ device_id: string; license_token: string }>();
  assert.equal(bound?.device_id, successful.deviceId);
  assert.equal(verifyLicense(bound?.license_token, publicKey, products[0].productId, successful.deviceId)?.licenseId, successful.licenseId);
});

test("watermelon image entitlement matches its Afdian item without issuing a wearable license", async (t) => {
  const product: ProductConfig = {
    productId: "com.komoridev.watermelon",
    productName: "合成大西瓜图片自定义",
    purchaseUrl: "https://afdian.com/item/3187fe28c08a11f1805c52540025c377",
    planIds: ["3187fe28c08a11f1805c52540025c377"],
    skuIds: [],
  };
  const {db, env, post, ok} = await fixture(t, number => number === orderNo ? {...orders[orderNo], plan_id: product.planIds[0], sku_detail: []} : orders[number]);
  env.PRODUCTS = [product, ...products];
  await migrateAll(db);
  const lookup = await ok("/api/orders/lookup", {orderNo});
  assert.deepEqual(lookup.items.map((item: {productId: string}) => item.productId), [product.productId]);
  assert.equal((await post("/api/orders/verify", {orderNo, productId: products[0].productId})).status, 404);
  const session = await ok("/api/orders/verify", {orderNo, productId: product.productId});
  const deviceId = "a".repeat(64);
  const request = {handoffToken: session.handoffToken, productId: product.productId, deviceId, requestId: "watermelon-entitlement-0001"};
  const rejected = await post("/api/activate", request);
  assert.equal(rejected.status, 409);
  assert.equal((await rejected.json()).error.code, "PLUGIN_ENTITLEMENT");
  const entitlement = await db.prepare("SELECT device_id,license_token FROM entitlements WHERE order_no=? AND product_id=?").bind(orderNo, product.productId).first();
  assert.deepEqual(entitlement, {device_id: null, license_token: null});
  assert.equal((await post("/api/orders/verify", {orderNo: unpaidNo, productId: product.productId})).status, 404);
});

test('console: a transfer invalidates old receipts and never double-counts a sale', async t => {
  const {db, env, worker, ok, post}=await fixture(t);
  await migrateAll(db);
  env.ADMIN_KEY='e'.repeat(64);
  const admin=async (action:string,body:unknown={},status=200)=>{
    const response=await worker.fetch(new Request(env.PUBLIC_ORIGIN+'/api/admin/'+action,{
      method:'POST',headers:{Authorization:`Bearer ${env.ADMIN_KEY}`,'Content-Type':'application/json'},body:JSON.stringify(body),
    }),env);
    const value=await response.json();
    assert.equal(response.status,status,JSON.stringify(value));
    return value;
  };
  const lookup=await ok('/api/orders/lookup',{orderNo});
  const deviceId='a'.repeat(64),requestId='old-activation-request',productId=products[0].productId;
  const first=await ok('/api/activate',{deviceId,requestId,productId,handoffToken:lookup.items[0].handoffToken});
  const transfer={licenseId:first.licenseId,deviceId:'b'.repeat(64),oldDevice:deviceId,confirmed:true,reason:'售后换机'};
  await admin('transfer',transfer);
  await admin('transfer',transfer,409);
  assert.equal((await post('/api/activation/report',{deviceId,requestId,licenseId:first.licenseId,receiptToken:first.receiptToken,result:'activated'})).status,401);
  const detail=await admin('detail',{orderNo});
  assert.equal(detail.items[0].state,'issued');
  assert.equal(detail.items[0].device_id,transfer.deviceId);
  assert.equal(detail.history.length,1);
  assert.equal(JSON.stringify(detail).includes(first.licenseToken),false);
  await admin('recheck',{orderNo});
  const report=await admin('overview');
  assert.deepEqual(report.trend.map(({day,n,cents})=>[Number.isInteger(day),n,cents]),[[true,1,500]]);
  const {codes}=await admin('generate',{product:productId,batch:'gift',capacity:1,count:1,expires:Math.floor(Date.now()/1000)+600});
  const claims=await Promise.all([deviceId,transfer.deviceId].map(deviceId=>post('/api/redeem',{code:codes[0],deviceId})));
  assert.deepEqual(claims.map(r=>r.status).sort(),[200,409]);
  const gift=await claims.find(r=>r.ok)!.json();
  const repeated=await ok('/api/redeem',{code:codes[0],deviceId:gift.deviceId});
  assert.equal(repeated.licenseToken,gift.licenseToken);
  assert.equal((await admin('overview')).sales.find(s=>s.label==='累计').n,1);
  assert.equal(JSON.stringify(await admin('audit')).includes(codes[0]),false);
});

test('verified membership webhooks update the badge immediately without issuing products or replaying relays', async t => {
  const { db, env } = await fixture(t);
  await migrateAll(db);
  const member = {
    ...orders[orderNo], plan_id: 'd'.repeat(32), product_type: 0, month: 2, sku_detail: [],
  };
  const renewal = { ...member, out_trade_no: bundleNo, month: 4 };
  const face = { ...member, out_trade_no: redeemedNo, plan_id: 'f'.repeat(32) };
  const pending = { ...member, out_trade_no: unpaidNo };
  const confirmed = [member, renewal, face];
  const profiles: string[] = [];
  let forwards = 0;
  const worker = createWorker(async (input, init) => {
    if (String(input).includes('astrobox-api.')) {
      forwards++;
      return Response.json({ ec: 200 });
    }
    const params = JSON.parse(JSON.parse(String(init?.body)).params);
    if (String(input).endsWith('/query-sponsor')) {
      profiles.push(params.user_id);
      const user = { user_id: buyer, name: '新会员', avatar: 'https://pic1.afdiancdn.com/user/avatar.png' };
      const current_plan = { plan_id: member.plan_id, expire_time: Math.floor(Date.now()/1000)+86400 };
      return Response.json({ ec: 200, data: { list: [{ user, current_plan }] } });
    }
    assert.ok(String(input).endsWith('/query-order'));
    return Response.json({ ec: 200, data: { list: confirmed.filter(o => o.out_trade_no === params.out_trade_no) } });
  });
  async function notify(order: AfdianOrder) {
    const signature = sign('sha256', Buffer.from(order.out_trade_no + buyer + order.plan_id + order.total_amount), providerKey.privateKey);
    const response = await worker.fetch(new Request(`${env.PUBLIC_ORIGIN}/api/webhooks/afdian?token=${env.WEBHOOK_TOKEN}`, {
      method: 'POST', headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ ec: 200, data: { type: 'order', order: { ...order, month: 24 }, sign: signature.toString('base64') } }),
    }), env);
    assert.equal(response.status, 200);
  }
  async function members() {
    const response = await worker.fetch(new Request(env.PUBLIC_ORIGIN + '/api/sponsors'), env);
    return (await response.json()).members;
  }
  await notify(pending);
  assert.deepEqual(await members(), { items: [], anonymous: 0 }, 'unsigned duration alone cannot create membership');
  await notify(member);
  const first = await members();
  assert.match(first.items[0].avatar, /^\/api\/sponsors\/avatars\//);
  assert.equal(first.items[0].name, '新***员');
  assert.equal(first.items[0].badge, 2);
  await notify(member);
  assert.deepEqual(await members(), first);
  await db.prepare(`UPDATE afdian_sponsors SET plans=json_set(plans,'$[0].expires',unixepoch())`).run();
  assert.deepEqual((await members()).items, [{name:'新***员',avatar:first.items[0].avatar}], 'expiry hides only the badge');
  await notify(renewal);
  assert.equal((await members()).items[0].badge, 6);
  assert.ok(profiles.every(id => id === buyer));
  await db.prepare('INSERT INTO astrobox_plans VALUES(?,?,?)').bind(face.plan_id, '表盘', '').run();
  await notify(face);
  await notify(face);
  assert.equal(forwards, 1);
  assert.equal(await db.prepare('SELECT count(*) n FROM afdian_orders').first('n'), 2);
  for (const table of ['purchases', 'entitlements', 'outbox']) {
    assert.equal(await db.prepare(`SELECT count(*) n FROM ${table}`).first('n'), 0);
  }
});

test('idle scheduling and import steps have bounded reads even across sparse history', async t => {
  const { db } = await fixture(t);
  await migrateAll(db);
  await db.batch([
    db.prepare(`WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n<1000)
      INSERT INTO purchases(order_no,buyer_id,plan_id,payment_status,amount_cents,updated_at)
      SELECT printf('%016d',n),?,CASE WHEN n=1000 THEN ? ELSE ? END,2,500,1 FROM seq`).bind(buyer,'d'.repeat(32),plan),
    db.prepare(`INSERT INTO afdian_orders(order_no,buyer_id,plan_id,payment_status,amount_cents,created_at,buyer_name,title,remark,redeemed,skus,matches,synced_at,product_type)
      SELECT order_no,buyer_id,?,2,500,1,'','','',0,'[]','[]',1,1 FROM purchases`).bind(plan),
  ]);
  let reads = 0;
  const measure = (stmt: D1PreparedStatement) => {
    async function all() {
      const result = await stmt.all<Record<string,unknown>>();
      reads += result.meta.rows_read;
      return result;
    }
    return {
      stmt, all, run: all,
      bind: (...values: unknown[]) => measure(stmt.bind(...values)),
      async first(column?: string) {
        const row = (await all()).results[0];
        return (column ? row?.[column] : row) ?? null;
      },
    };
  };
  const measured = {
    prepare: (sql: string) => measure(db.prepare(sql)),
    async batch(items: {stmt: D1PreparedStatement}[]) {
      const result = await db.batch(items.map(item => item.stmt));
      for (const row of result) reads += row.meta.rows_read;
      return result;
    },
  } as unknown as D1Database;
  const ctx = new Context();
  t.after(() => ctx.stop());
  const queried: string[] = [];
  const api = new AfdianService(ctx, {
    userId: buyer, token: 'provider-token', fetch: async (_, init) => {
      const { plan_id } = JSON.parse(JSON.parse(String(init?.body)).params);
      queried.push(plan_id);
      return Response.json({ec:200,data:{plan:{plan_id}}});
    },
  });
  await scheduleImport(measured);
  assert.ok(reads < 50, `scheduling read ${reads} rows`);
  t.diagnostic(`Scheduling with 1000 paid purchases and 1000 mirror rows: ${reads} rows read`);
  const first = { ...orders[orderNo], out_trade_no: '0000000000000001', product_type: 1, create_time: 1 };
  reads = 0;
  await storeOrders(measured,[first],() => []);
  assert.ok(reads < 50, `one order read ${reads} rows`);
  t.diagnostic(`One recent order: ${reads} rows read`);
  await db.prepare('UPDATE afdian_orders SET synced_at=1 WHERE order_no=?').bind(first.out_trade_no).run();
  await storeOrders(measured,[first],() => []);
  assert.equal(await db.prepare('SELECT synced_at FROM afdian_orders WHERE order_no=?').bind(first.out_trade_no).first('synced_at'),1);
  for (const kind of ['missing', 'plans']) {
    if (kind === 'plans') await startImport(measured, kind);
    let state, peak = 0;
    for (let step=0; step<32; step++) {
      reads = 0;
      await importStep(measured,api,products,() => []);
      assert.ok(reads < 800, `${kind} step ${step} read ${reads} rows`);
      peak = Math.max(peak, reads);
      state = await db.prepare('SELECT state FROM afdian_tasks WHERE kind=?').bind(kind).first('state');
      if (state !== 'running') break;
    }
    assert.equal(state, 'done');
    t.diagnostic(`${kind}: at most ${peak} rows read per step`);
  }
  assert.deepEqual(queried,[plan,'d'.repeat(32)]);
  // A pre-upgrade paused plan task stored only its last completed plan ID.
  await db.prepare(`UPDATE afdian_tasks SET state='paused',cursor=?,processed=1,skipped=0 WHERE kind='plans'`).bind(plan).run();
  await startImport(db,'plans',true);
  for (let i=0; i<10; i++) await importStep(db,api,products,() => []);
  assert.deepEqual(queried,[plan,'d'.repeat(32),'d'.repeat(32)]);
  assert.deepEqual(await db.prepare(`SELECT state,processed,skipped FROM afdian_tasks WHERE kind='plans'`).first(),
    {state:'done',processed:2,skipped:1});
});

test('import protections share the daily allowance across jobs and resume from the same page', async t => {
  const { db } = await fixture(t);
  await migrateAll(db);
  const pages: number[] = [];
  const ctx = new Context();
  t.after(() => ctx.stop());
  const api = new AfdianService(ctx, {
    userId: buyer, token: 'provider-token', fetch: async (_, init) => {
      const { page } = JSON.parse(JSON.parse(String(init?.body)).params);
      pages.push(page);
      return Response.json({ec:200,data:{list:[orders[page===1 ? orderNo : bundleNo]],total_page:2}});
    },
  });
  const step = (guard?: () => Promise<boolean>) => importStep(db,api,products,() => [],guard);
  let checks = 0;
  const stop = async () => { checks++; return false; };
  await step(stop);
  assert.equal(checks,0);
  await startImport(db,'all');
  await db.prepare(`UPDATE afdian_tasks SET budget_day=unixepoch()/86400,budget_used=? WHERE kind='missing'`)
    .bind(IMPORT_DAILY_LIMIT-1).run();
  await step(stop);
  assert.equal(checks,1);
  assert.deepEqual(pages,[]);
  assert.equal(await db.prepare(`SELECT count(*) n FROM afdian_tasks WHERE state='paused' AND error='D1_LIMIT'
    AND processed=0 AND cursor='' AND lease IS NULL AND budget_used=0`).first('n'),3);
  await startImport(db,'all',true);
  await Promise.all([step(),step()]);
  assert.deepEqual(pages,[1]);
  assert.equal(await db.prepare(`SELECT count(*) n FROM afdian_tasks WHERE state='paused' AND error='SYNC_DAILY_LIMIT'`).first('n'),3);
  await assert.rejects(startImport(db,'orders'), {status:429,code:'SYNC_DAILY_LIMIT'});
  await db.prepare('UPDATE afdian_tasks SET budget_day=budget_day-1').run();
  await step();
  assert.deepEqual(pages,[1], 'the UTC reset does not silently restart a paused job');
  await startImport(db,'orders',true);
  await step();
  assert.deepEqual(pages,[1,2]);
  assert.deepEqual(await db.prepare(`SELECT state,processed,budget_used FROM afdian_tasks WHERE kind='orders'`).first(),
    {state:'done',processed:2,budget_used:1});
});

test('scheduled jobs recover recent members and backfill old mirror-only orders across batches', async t => {
  const { db, env } = await fixture(t);
  await migrateAll(db);
  const history = Array.from({ length: 11 }, (_, i) => ({
    ...orders[orderNo], out_trade_no: `2026101312345678${String(i).padStart(2, '0')}`,
    user_name: '老会员', plan_id: 'd'.repeat(32), product_type: 0, month: 1, sku_detail: [],
  }));
  const recent = { ...history[0], out_trade_no: bundleNo, month: 1 };
  const insert = db.prepare(`INSERT INTO afdian_orders
    (order_no,buyer_id,plan_id,payment_status,amount_cents,buyer_name,title,remark,redeemed,skus,matches,synced_at,product_type)
    VALUES (?,?,?,2,500,'老会员','','',0,'[]','[]',1,?)`);
  await db.batch(history.map((o, i) => insert.bind(o.out_trade_no, buyer, o.plan_id, i === 0 ? 0 : null)));
  const batches: string[][] = [];
  const profiles: string[] = [];
  const worker = createWorker(async (url, init) => {
    const params = JSON.parse(JSON.parse(String(init?.body)).params);
    if (String(url).endsWith('/query-sponsor')) {
      profiles.push(params.user_id);
      return Response.json({ ec: 200, data: { list: [{
        user: { user_id: buyer, name: '老会员' }, sponsor_plans: [{plan_id: recent.plan_id, permanent: 1}],
      }], total_page: 1 } });
    }
    assert.ok(String(url).endsWith('/query-order'));
    if (params.page) return Response.json({ ec: 200, data: { list: [recent], total_page: 1 } });
    const ids = params.out_trade_no.split(',');
    batches.push(ids);
    return Response.json({ ec: 200, data: { list: history.filter(o => ids.includes(o.out_trade_no)) } });
  });
  const tick = (cron: string) => worker.scheduled({ cron } as ScheduledController, env);
  await db.prepare('UPDATE afdian_settings SET auto_sync=0').run();
  await tick('*/15 * * * *');
  assert.deepEqual(batches, []);
  await db.prepare('UPDATE afdian_settings SET auto_sync=1').run();
  await tick('*/15 * * * *');
  await tick('* * * * *');
  assert.deepEqual(batches.map(ids => ids.length), [10, 1]);
  assert.deepEqual(batches.flat(), history.map(o => o.out_trade_no));
  await tick('* * * * *');
  const response = await worker.fetch(new Request(env.PUBLIC_ORIGIN + '/api/sponsors'), env);
  assert.deepEqual((await response.json()).members.items, [{ name: '老***员', avatar: null, badge: 12 }]);
  assert.equal(await db.prepare("SELECT state FROM afdian_tasks WHERE kind='sponsors'").first('state'),'idle');
  await db.prepare("UPDATE afdian_tasks SET state='done',updated_at=1 WHERE kind IN ('missing','plans','sponsors')").run();
  await tick('*/15 * * * *');
  assert.equal(batches.length, 2, 'completed orders are not requested again');
  assert.deepEqual(profiles,[buyer], 'only the new member needs an expiry lookup');
  assert.equal(await db.prepare("SELECT count(*) n FROM afdian_tasks WHERE kind IN ('plans','sponsors') AND state='done' AND updated_at=1").first('n'),2);
  assert.equal(await db.prepare('SELECT count(*) n FROM purchases').first('n'), 0);
});

test('public thanks count paid members before app and watch face buyers, without exposing profiles', async t => {
  const { db, env } = await fixture(t);
  await migrateAll(db);
  env.ADMIN_KEY = 'e'.repeat(64);
  const facePlan = 'f'.repeat(32), sku = 'a'.repeat(32);
  await db.prepare('INSERT INTO astrobox_plans VALUES(?,?,?)').bind(facePlan, '表盘', sku).run();
  const member = { plan_id: 'd'.repeat(32), product_type: 0, sku_detail: [] };
  const face = { plan_id: facePlan, product_type: 1, sku_detail: [{ sku_id: sku, count: 1 }] };
  const paid = (id: number, name: string, extra: Partial<AfdianOrder> = {}) => ({
    ...orders[orderNo], user_id: id.toString(16).padStart(32, '0'), user_name: name,
    remark: 'private', product_type: 1, ...extra,
  });
  const history = [
    paid(1, '旧昵称', member), paid(1, '旧昵称', { month: 24 }), paid(2, '蓝天'), paid(2, '蓝天'),
    paid(3, '蓝天', face), paid(4, '', face), paid(5, '阿星星', { ...member, product_type: '0' }),
    paid(6, '未付款', { ...member, status: 1 }), paid(7, '零元', { total_amount: '0' }),
    paid(8, '兑换', { ...face, redeem_id: 'gift' }), paid(9, '自选', { ...member, plan_id: '' }),
    paid(10, '其他商品', { plan_id: 'e'.repeat(32) }), paid(11, '其他型号', { plan_id: facePlan }),
    paid(12, '星', member), paid(13, '类型缺失', { ...member, product_type: undefined }),
    paid(5, '阿星星', { ...member, month: '2' }), paid(5, '阿星星', { ...member, month: 1 }),
    paid(5, '阿星星', { ...member, month: 12, redeem_id: 'gift' }),
  ].map((o, i) => ({ ...o, out_trade_no: `2026122712345678${i}` }));
  const source = `https://pic1.afdiancdn.com/user/${history[0].user_id}/avatar/test.png`;
  const profiles = [
    { user: { user_id: history[0].user_id, name: '新昵称', avatar: source }, sponsor_plans: [{ plan_id: member.plan_id, permanent: 1 }] },
    { user: { user_id: history[6].user_id, name: '阿星星' }, sponsor_plans: [{ plan_id: member.plan_id, expire_time: Math.floor(Date.now()/1000)+3600 }] },
    { user: { user_id: history[2].user_id, name: '蓝天', avatar: 'https://pic.afdiancdn.com.example.org/avatar.png' } },
    { user: { user_id: history[13].user_id, name: '星', avatar: source } },
  ];
  let image = new Response('image bytes', { headers: { 'Content-Type': 'image/png', 'X-Source': source } });
  const worker = createWorker(async (url, init) => {
    if (String(url) === source) {
      assert.equal(init?.redirect, 'manual');
      return image;
    }
    return Response.json({ ec: 200, data: {
      list: String(url).endsWith('/query-sponsor') ? profiles : history, total_page: 1,
    } });
  });
  async function sync(kind: string) {
    const response = await worker.fetch(new Request(env.PUBLIC_ORIGIN + '/api/admin/syncStart', {
      method: 'POST', headers: { Authorization: `Bearer ${env.ADMIN_KEY}`, 'Content-Type': 'application/json' },
      body: JSON.stringify({ kind }),
    }), env);
    assert.equal(response.status, 200);
  }
  async function sponsors() {
    const response = await worker.fetch(new Request(env.PUBLIC_ORIGIN + '/api/sponsors'), env);
    assert.equal(response.status, 200);
    const result = await response.json();
    const { members, buyers } = result;
    const total = await worker.fetch(new Request(env.PUBLIC_ORIGIN + '/api/sponsors/count'), env);
    assert.equal(total.status, 200);
    assert.deepEqual(await total.json(), {
      count: members.items.length + members.anonymous + buyers.items.length + buyers.anonymous,
    });
    return result;
  }
  await sync('sponsors');
  assert.deepEqual(await sponsors(), { members: { items: [], anonymous: 0 }, buyers: { items: [], anonymous: 0 } });
  await sync('orders');
  const list = await sponsors();
  const avatar = list.members.items[0].avatar;
  assert.match(avatar, /^\/api\/sponsors\/avatars\/[a-f0-9]{32}$/);
  assert.ok(!avatar.includes(history[0].user_id));
  const memberProfile = { name: '新***称', avatar };
  const star = { name: '阿***星', avatar: null, badge: 3 }, blue = { name: '蓝***', avatar: null };
  assert.deepEqual(list, {
    members: { items: [{ ...memberProfile, badge: 1 }, star], anonymous: 1 },
    buyers: { items: [blue, blue], anonymous: 1 },
  });
  const getAvatar = () => worker.fetch(new Request(env.PUBLIC_ORIGIN + avatar), env);
  const picture = await getAvatar();
  assert.equal(picture.headers.get('content-type'), 'image/png');
  assert.equal(picture.headers.get('x-source'), null);
  assert.equal(await picture.text(), 'image bytes');
  image = Response.redirect('https://example.com/private');
  const redirect = await getAvatar();
  assert.equal(redirect.status, 502);
  assert.equal(redirect.headers.get('location'), null);
  image = new Response('<svg/>', { headers: { 'Content-Type': 'image/svg+xml' } });
  assert.equal((await getAvatar()).status, 502);
  await sync('sponsors');
  history[0].status = 3;
  await sync('orders');
  assert.deepEqual(await sponsors(), {
    members: { items: [star], anonymous: 1 },
    buyers: { items: [memberProfile, blue, blue], anonymous: 1 },
  });
  history[1].status = 3;
  await sync('orders');
  assert.equal((await getAvatar()).status, 404);
  profiles[0].user.avatar = 'https://pic1.afdiancdn.com/changed.png';
  history[0].status = 2;
  await sync('sponsors');
  await sync('orders');
  assert.notEqual((await sponsors()).members.items[0].avatar, avatar);
  assert.equal((await getAvatar()).status, 404);
});

test('member badges expose only the highest reached milestone, not the exact paid duration', async t => {
  const { db, env, worker } = await fixture(t);
  await migrateAll(db);
  const months = [1, 2, 3, 5, 6, 11, 12, 23, 24, 36];
  const insert = db.prepare(`INSERT INTO afdian_orders
    (order_no,buyer_id,plan_id,payment_status,amount_cents,buyer_name,title,remark,redeemed,skus,matches,synced_at,product_type,member_months)
    VALUES (?1,?1,'member',2,500,?1,'','',0,'[]','[]',unixepoch(),0,?2)`);
  await db.batch(months.map((duration, i) => insert.bind(`${i}号`, duration)));
  const planRow = db.prepare(`INSERT INTO afdian_sponsors(buyer_id,name,avatar,current_plan,plans,synced_at)
    VALUES (?,'','','','[{"id":"member","permanent":true}]',unixepoch())`);
  await db.batch(months.map((_, i) => planRow.bind(`${i}号`)));
  const response = await worker.fetch(new Request(env.PUBLIC_ORIGIN + '/api/sponsors'), env);
  const { members } = await response.json();
  assert.deepEqual(members.items, [1, 2, 3, 3, 6, 6, 12, 12, 24, 24].map((badge, i) => ({
    name: `${i}***`, avatar: null, badge,
  })));
});

test('admin distinguishes AstroBox plans and SKU filters from local licenses and memberships', async t => {
  const { db, env } = await fixture(t);
  await migrateAll(db);
  env.ADMIN_KEY = 'e'.repeat(64);
  const face = '1'.repeat(32), member = '2'.repeat(32), other = '3'.repeat(32);
  const first = '4'.repeat(32), second = '5'.repeat(32);
  const worker = createWorker(async (url, init) => {
    assert.ok(String(url).endsWith('/query-plan'));
    const { plan_id } = JSON.parse(JSON.parse(String(init?.body)).params);
    return Response.json({ ec: 200, data: { plan: {
      plan_id, name: '爱发电商品', product_type: plan_id === member ? '0' : 1,
      skus: (plan_id === plan ? ['sku-a', 'sku-b'] : [first, second]).map(sku_id => ({ sku_id })),
    } } });
  });
  async function admin(action: string, body: object = {}) {
    const response = await worker.fetch(new Request(env.PUBLIC_ORIGIN + '/api/admin/' + action, {
      method: 'POST', headers: { Authorization: `Bearer ${env.ADMIN_KEY}`, 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    }), env);
    assert.equal(response.status, 200);
    return response.json();
  }
  await admin('relaySave', { id: face, title: '表情球', skus: first });
  const findFace = async () => (await admin('plans', { query: '表情球' })).items[0];
  assert.equal((await findFace()).kind, 'astrobox', 'no orders or imported details required');
  await db.prepare(`INSERT INTO purchases(order_no,buyer_id,plan_id,payment_status,updated_at)
    VALUES(?,?,?,2,1),(?,?,?,2,1)`).bind(orderNo, buyer, member, bundleNo, buyer, other).run();
  await admin('syncStart', { kind: 'plans' });
  for (let i = 0; i < 3; i++) await admin('syncStep');
  const plans = (await admin('plans')).items;
  const byId = (id: string) => plans.find((p: { plan_id: string }) => p.plan_id === id);
  assert.equal(byId(member).kind, 'member');
  assert.equal(byId(other).kind, 'none');
  assert.equal(byId(plan).kind, 'kovela');
  assert.deepEqual(byId(plan).skus.map(s => s.matches), [['坦克动荡'], ['阅读器']]);
  assert.deepEqual((await findFace()).applications, ['表情球']);
  assert.deepEqual((await findFace()).skus.map(s => s.matches), [['表情球'], []]);
  await admin('relaySave', { id: face, title: '表情球', skus: '' });
  assert.deepEqual((await findFace()).skus.map(s => s.matches), [['表情球'], ['表情球']]);
  await admin('relayRemove', { id: face });
  assert.equal((await admin('plans', { query: face })).items[0].kind, 'none');
  assert.equal(await db.prepare('SELECT count(*) n FROM entitlements').first('n'), 0);
});
test('history backfill is idempotent, retains zero-price orders and never delivers purchases', async t => {
  const { db, env } = await fixture(t);
  env.ADMIN_KEY = 'e'.repeat(64);
  await migrateAll(db);
  const timestamp = Date.parse('2026-09-13T00:00:00+08:00') / 1000;
  await db.prepare('INSERT INTO purchases(order_no,buyer_id,plan_id,payment_status,updated_at,recorded_at) VALUES(?,?,?,2,1,1)')
    .bind(orderNo, buyer, plan).run();
  const history = [orders[orderNo], orders[bundleNo], orders[redeemedNo]].map(o => ({
    ...o, create_time: timestamp, user_name: '玩家', remark: '测试订单', address_phone: 'private-phone',
  }));
  const sent: string[] = [];
  const worker = createWorker(async (url, init) => {
    const params = JSON.parse(JSON.parse(String(init?.body)).params);
    if (String(url).endsWith('/send-msg')) {
      sent.push(params.recipient);
      return Response.json({ec:200, data:{}});
    }
    const list = params.page === 1 ? history.slice(0, 2) : params.page === 2 ? history.slice(2) : history.slice(0, 1);
    return Response.json({ec:200, data:{list, total_page:2, total_count:3}});
  });
  async function admin(action:string, body:unknown={}, status=200) {
    const response=await worker.fetch(new Request(env.PUBLIC_ORIGIN+'/api/admin/'+action,{
      method:'POST',headers:{Authorization:`Bearer ${env.ADMIN_KEY}`,'Content-Type':'application/json'},body:JSON.stringify(body),
    }),env);
    const result=await response.json();
    assert.equal(response.status,status,JSON.stringify(result));
    return result;
  }
  await admin('syncStart',{kind:'missing'});
  assert.deepEqual(await db.prepare('SELECT amount_cents,recorded_at FROM purchases WHERE order_no=?').bind(orderNo).first(),{amount_cents:500,recorded_at:1});
  await admin('syncStart',{kind:'orders'});
  await admin('syncPause',{kind:'orders'});
  await admin('syncStep');
  assert.equal((await admin('syncStats')).orders,2);
  await admin('syncStart',{kind:'orders',resume:true});
  const report = await admin('revenue',{start:timestamp,end:timestamp+86400});
  assert.equal(report.current.cents,1500);
  assert.equal(report.current.free,1);
  assert.equal(report.current.estimated,0);
  assert.equal(report.cohorts.repeat_buyers,1);
  assert.equal(report.products.reduce((sum,row)=>sum+row.cents,0),1500,'bundle is counted once');
  const detail=await admin('detail',{orderNo});
  assert.equal(detail.purchase.remark,'测试订单');
  assert.equal(JSON.stringify(detail).includes('private-phone'),false);
  for (const table of ['entitlements','outbox']) assert.equal(await db.prepare(`SELECT count(*) n FROM ${table}`).first('n'),0);
  assert.equal(await db.prepare('SELECT count(*) n FROM purchases').first('n'),1);
  assert.deepEqual(sent,[]);
  const message={buyerId:buyer,id:crypto.randomUUID(),content:'售后确认',orderNo,confirmed:true};
  await admin('supportSend',{...message,buyerId:'f'.repeat(32)},404);
  await admin('supportSend',message);
  await admin('supportSend',message,409);
  assert.deepEqual(sent,[buyer]);
});
