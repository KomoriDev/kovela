import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFile, readdir } from "node:fs/promises";
import { test, type TestContext } from "node:test";
import { fileURLToPath } from "node:url";
import sharp from "sharp";
import { getPlatformProxy } from "wrangler";
import { createWorker, type Env } from "../src/index";
import { buckets, rankPrefix } from "../src/kovela-rank";

test("ranking periods start at Shanghai midnight and Monday", () => {
  const monday = Date.parse("2026-12-14T00:00:00+08:00");
  assert.equal(buckets(monday).day, buckets(monday - 1).day + 1);
  assert.equal(buckets(monday).week, buckets(monday - 1).week + 1);
  assert.equal(buckets(monday).week, buckets(monday + 86400000).week);
});

async function ranking(t: TestContext, beforeModels?: (db: D1Database) => Promise<void>) {
  const platform = await getPlatformProxy<Env>({
    configPath: fileURLToPath(new URL("./wrangler.jsonc", import.meta.url)),
    persist: false,
    remoteBindings: false,
    envFiles: [],
  });
  t.after(() => platform.dispose());
  const env = platform.env;
  const db = env.DB;
  const migrations = await readdir(new URL("../migrations/", import.meta.url));
  for (const name of migrations.filter(name => name.endsWith(".sql")).sort()) {
    if (name === "0010_rank_device_models.sql") await beforeModels?.(db);
    const sql = await readFile(
      new URL("../migrations/" + name, import.meta.url),
      "utf8",
    );
    await db.batch(
      sql
        .split(";")
        .map((s) => s.trim())
        .filter(Boolean)
        .map((s) => db.prepare(s)),
    );
  }
  const worker = createWorker();
  async function call(
    path: string,
    method = "GET",
    body?: unknown,
    token?: string,
    status = 200,
  ) {
    const headers = new Headers({ "Content-Type": "application/json" });
    if (token) headers.set("Authorization", "Bearer " + token);
    const response = await worker.fetch(
      new Request("https://kovela.example" + rankPrefix + path, {
        method,
        headers,
        body: JSON.stringify(body),
      }),
      env,
    );
    const result = response.status === 204 ? null : await response.json();
    assert.equal(response.status, status, `${path} ${JSON.stringify(result)}`);
    return result;
  }
  return { env, db, worker, call };
}

test("admin publishes multiple boards, enforces limits and can pause without losing scores", async (t) => {
  const { env, worker, call } = await ranking(t);
  const key = "c".repeat(64);
  env.PUBLIC_ORIGIN = "https://kovela.example";
  env.ADMIN_KEY = key;
  async function admin(input?: unknown, status = 200, token = key) {
    const url = "https://kovela.example/api/admin/rank/games" + (input ? "/save" : "");
    const response = await worker.fetch(new Request(url, {
      method: "POST",
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${token}` },
      body: JSON.stringify(input ?? {}),
    }), env);
    const data = await response.json();
    assert.equal(response.status, status, JSON.stringify(data));
    return data;
  }
  const board = { id: "solo", name: "单人", unit: "分", min: 2, max: 10, enabled: true };
  const draft = { id: "org.example.newgame", name: "新游戏", enabled: true, revision: 0,
    boards: [board, { ...board, id: "extra", name: "挑战" }] };
  await admin(undefined, 401, "");
  await admin(draft, 401, "d".repeat(64));
  const initial = (await call("/games")).games;
  for (const change of [{ id: "invalid" }, { boards: [board, board] },
    { boards: [{ ...board, id: "../" }] }, { boards: [{ ...board, min: 11 }] },
    { boards: [{ ...board, max: 2.5 }] }, { boards: [{ ...board, enabled: false }] }]) {
    await admin({ ...draft, ...change }, 400);
  }
  const game = await admin(draft);
  assert.deepEqual(game, { ...draft, revision: 1 });
  await admin(draft, 409);
  await admin({ ...game, boards: [board] }, 400);
  const base = "/games/" + game.id;
  const list = base + "/boards/extra/entries";
  const published = await call(base);
  assert.equal(published.boards.length, 2);
  assert.deepEqual(published.boards[1].limits, { min: 2, max: 10 });
  assert.equal(published.revision, undefined);
  assert.deepEqual((await call("/games?packages=" + game.id)).games, [published]);
  const { token } = await call("/sessions", "POST", {
    profile: { source: "host", id: "test", name: "玩家" }, ownerKey: "a".repeat(64),
  }, undefined, 201);
  const submit = () => call(base + "/scores:batch", "POST", {
    scores: [1, 10, 11].map((value) => ({ clientId: crypto.randomUUID(), board: "extra", value, achievedAt: Date.now() })),
  }, token);
  assert.deepEqual((await submit()).results.map((r) => r.status), ["rejected", "accepted", "rejected"]);
  const edited = await admin({ ...game, name: "改名", boards: [board, { ...game.boards[1], enabled: false }] });
  await admin(game, 409);
  assert.equal((await call(base)).boards.length, 1);
  await call(list, "GET", undefined, undefined, 404);
  assert.equal((await submit()).results[1].reason, "UNKNOWN_BOARD");
  const paused = await admin({ ...edited, enabled: false });
  assert.deepEqual((await call("/games")).games, initial);
  await call(base + "/scores:batch", "POST", {}, token, 404);
  assert.deepEqual((await admin()).games.at(-1), paused);
  await admin({ ...paused, enabled: true, boards: game.boards });
  assert.equal((await call(base)).name, "改名");
  assert.equal((await call(list)).entries[0].value, 10);
});

test("Kovela Rank: plugin contract on real local D1", async (t) => {
  const { env, db, worker, call } = await ranking(t);
  const { games } = await call("/games");
  assert.deepEqual(games.map((g) => g.id).sort(), [
    "com.komoridev.angrybirds",
    "com.komoridev.billiard",
    "com.komoridev.skyherd",
    "com.komoridev.watermelon",
  ]);
  const game = "/games/com.komoridev.watermelon";
  const list = game + "/boards/classic/entries";
  assert.equal(
    (await call("/games?packages=com.komoridev.watermelon,unknown")).games
      .length,
    1,
  );
  await call("/games/unknown", "GET", undefined, undefined, 404);
  await call(list + "?limit=-1", "GET", undefined, undefined, 400);
  await call(list + "?period=year", "GET", undefined, undefined, 400);
  const profile = { source: "host", id: "not-public", name: "玩家" };
  const login = (char: string) =>
    call(
      "/sessions",
      "POST",
      { profile: { ...profile, id: profile.id + char }, ownerKey: char.repeat(64) },
      undefined,
      201,
    );
  await call("/sessions", "POST", { profile }, undefined, 400);
  const a = await login("a"),
    b = await login("b");
  assert.notEqual(a.player.id, b.player.id);
  const score = (id: string, value: number, board = "classic") => ({
    clientId: id.repeat(16),
    board,
    value,
    achievedAt: Date.now(),
  });
  for (const [pkg, board, max] of [
    ["billiard", "snooker", 147],
    ["angrybirds", "stars", 192],
    ["skyherd", "distance", 999999999],
  ] as const) {
    const base = "/games/com.komoridev." + pkg;
    const posted = await call(
      base + "/scores:batch",
      "POST",
      { scores: [score("a", max, board), score("z", max + 1, board)] },
      a.token,
    );
    assert.equal(posted.results[0].best, max);
    assert.equal(posted.results[1].reason, "OUT_OF_RANGE");
    assert.equal(
      (await call(base + "/boards/" + board + "/entries")).entries[0].value,
      max,
    );
  }
  const submit = (token: string, scores: unknown[]) =>
    call(game + "/scores:batch", "POST", { scores }, token);
  await call(game + "/scores:batch", "POST", { scores: [] }, undefined, 401);
  const { results } = await submit(a.token, [
    score("a", 90),
    score("b", 100),
    score("b", 999),
    score("c", 1, "invalid"),
    score("d", -1),
    score("e", 1.5),
  ]);
  assert.deepEqual(
    results.map((r) => r.status),
    ["accepted", "accepted", "duplicate", "rejected", "rejected", "rejected"],
  );
  assert.equal(results[1].best, 100);
  assert.equal((await submit(b.token, [score("a", 100)])).results[0].rank, 2);
  assert.equal(
    (await submit(a.token, [score("a", 900)])).results[0].status,
    "duplicate",
  );
  const top = await call(list + "?limit=1", "GET", undefined, b.token);
  assert.equal(top.entries[0].player.id, a.player.id);
  assert.equal(top.me.rank, 2);
  assert.equal(top.total, 2);
  assert.ok(!JSON.stringify(top).includes(profile.id));
  assert.equal(
    (await call(list + "?cursor=" + top.nextCursor)).entries[0].rank,
    2,
  );
  assert.equal(
    (await call(list + "?limit=1&around=true", "GET", undefined, b.token))
      .entries[0].me,
    true,
  );
  await db
    .prepare("UPDATE rank_bests SET bucket=bucket-1 WHERE period='day'")
    .run();
  await submit(a.token, [score("a", 99)]);
  assert.equal((await call(list + "?period=day")).total, 0);
  await submit(a.token, [score("f", 40)]);
  assert.equal((await call(list + "?period=day")).entries[0].value, 40);
  assert.equal((await call(list + "?period=week")).entries[0].value, 100);
  await call("/players/me", "PATCH", { hidden: true }, a.token);
  await submit(a.token, [score("g", 110)]);
  assert.equal((await call(list)).total, 1);
  await call("/players/me", "PATCH", { hidden: false }, a.token);
  assert.equal((await call(list)).entries[0].value, 110);
  const path = game + "/progress/me";
  const data = { baseRev: 0, data: { level: 2 }, updatedAt: Date.now() };
  assert.equal((await call(path, "PUT", data, a.token)).rev, 1);
  assert.equal((await call(path, "PUT", data, a.token, 409)).data.level, 2);
  assert.equal(
    (await call(path, "PUT", { ...data, baseRev: 1 }, a.token)).rev,
    2,
  );
  assert.equal((await call(path, "GET", undefined, b.token)).rev, 0);
  await call(
    path,
    "PUT",
    { ...data, data: { x: "中".repeat(700) } },
    a.token,
    413,
  );
  const renewed = await login("a");
  assert.equal(a.player.id, renewed.player.id);
  await call(path, "GET", undefined, a.token, 401);
  await call("/players/me", "DELETE", undefined, renewed.token, 204);
  await call(path, "GET", undefined, renewed.token, 401);
  assert.equal((await call(list)).total, 1);
  assert.equal(
    await db.prepare("SELECT count(*) FROM rank_progress").first("count(*)"),
    0,
  );
  await db.prepare("UPDATE rank_receipts SET received_at=0").run();
  await worker.scheduled({ cron: "*/15 * * * *" } as ScheduledController, env);
  assert.equal(
    await db.prepare("SELECT count(*) FROM rank_receipts").first("count(*)"),
    0,
  );
  assert.equal((await call(list)).total, 1);

  // Check the same indexed plan used by the plugin on a non-trivial board.
  await db.batch([
    db.prepare(`WITH RECURSIVE players(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM players WHERE n<999)
      INSERT INTO rank_players(id,owner_hash,token_hash,name,expires_at)
      SELECT n,n,n,'guest',0 FROM players`),
    db.prepare(`INSERT INTO rank_bests(player,game,board,period,bucket,value,achieved_at,seq,hidden)
      SELECT id,'com.komoridev.watermelon','classic','all',0,CAST(id AS INTEGER),1,100+id,0
      FROM rank_players WHERE name='guest'`),
  ]);
  const large = await call(list + "?limit=10", "GET", undefined, b.token);
  assert.equal(large.total, 1000);
  assert.equal(large.entries[0].value, 999);
  assert.equal(large.me.rank, 900);
  assert.equal(large.entries.length, 10);
  // Observe the actual HTTP handler's reads, including the session lookup.
  const costs: number[] = [];
  const measured = {
    prepare(sql: string) {
      return {
        bind(...params: unknown[]) {
          const stmt = db.prepare(sql).bind(...params);
          return {
            stmt,
            async first() {
              const result = await stmt.all();
              costs.push(result.meta.rows_read);
              return result.results[0] ?? null;
            },
          };
        },
      };
    },
    async batch(queries: {stmt: D1PreparedStatement}[]) {
      const result = await db.batch(queries.map(q => q.stmt));
      costs.push(...result.map(row => row.meta.rows_read));
      return result;
    },
  };
  const measuredEnv = { ...env, DB: measured as unknown as D1Database };
  const response = await worker.fetch(new Request("https://kovela.example" + rankPrefix + list + "?limit=10", {
    headers: { Authorization: "Bearer " + b.token },
  }), measuredEnv);
  assert.deepEqual(await response.json(), large);
  t.diagnostic(`1000 players, rank 900, top 10: ${costs.join(" + ")} = ${costs.reduce((a,b)=>a+b,0)} rows read`);
  assert.equal(costs.length, 5); // Catalog, session, personal rank, count and page.
  assert.equal(costs[0], 1); // One indexed package lookup, not a scan of the catalog.
  await db.prepare(`INSERT INTO rank_model_bests(player,game,board,period,bucket,value,achieved_at,seq,hidden,device_model)
    SELECT player,game,board,period,bucket,value,achieved_at,seq,hidden,
      CASE WHEN value=999 THEN 'Band Pro' WHEN value%2 THEN 'Band 9' ELSE 'band 9' END
    FROM rank_bests WHERE period='all'`).run();
  costs.length = 0;
  const filtered = await worker.fetch(new Request("https://kovela.example" + rankPrefix + list + "?deviceModel=band+pro&includeModels=1"), measuredEnv);
  const tiny = await filtered.json();
  assert.equal(tiny.total, 1);
  assert.equal(tiny.entries[0].deviceModel, "Band Pro");
  assert.deepEqual(tiny.deviceModels, ["band 9", "Band Pro"]);
  t.diagnostic(`1000 model rows, 2 models, 1 match: ${costs.join(" + ")} rows read (catalog, count, page, directory)`);
  assert.equal(costs.length, 4);
  assert.ok(costs.every(n => n < 30), `model lookup must seek rather than scan: ${costs}`);
});

const melon = "/games/com.komoridev.watermelon";
const melonList = melon + "/boards/classic/entries";
const record = (id: string, value: number, deviceModel?: unknown) => ({
  clientId: id.padEnd(16, "_"), board: "classic", value, achievedAt: Date.now(), deviceModel,
});

function sponsorPlan(db: D1Database, buyer: string, plans: unknown[]) {
  return db.prepare(`INSERT INTO afdian_sponsors(buyer_id,name,avatar,current_plan,plans,synced_at)
    VALUES(?,'会员','','',?,unixepoch()) ON CONFLICT(buyer_id) DO UPDATE SET plans=excluded.plans`)
    .bind(buyer, JSON.stringify(plans)).run();
}

test("automatic membership distinguishes an unavailable binding from unlinked, changed and non-member accounts", async t => {
  const { db, call } = await ranking(t);
  const buyer = "f".repeat(32), other = "b".repeat(32), app = "c".repeat(32);
  const order = db.prepare(`INSERT INTO afdian_orders
    (order_no,buyer_id,plan_id,payment_status,amount_cents,buyer_name,title,remark,redeemed,skus,matches,synced_at,product_type,member_months)
    VALUES (?1,?1,'plan',2,500,'同名玩家','','',0,'[]','[]',unixepoch(),?2,?3)`);
  await db.batch([order.bind(buyer,0,12),order.bind(other,0,3),order.bind(app,1,24)]);
  for (const id of [buyer, other, app]) await sponsorPlan(db, id, [{ id:'plan', permanent:true }]);
  const login = (afdianUserId?: string | null, key='a') => call('/sessions', 'POST', {
    profile: { id:'first', name:'玩家', source:'host', afdianUserId }, ownerKey:key.repeat(64),
  }, undefined, 201);
  assert.equal((await login(app)).player.badge, undefined);
  const first = await login(buyer.toUpperCase());
  assert.equal(first.player.badge, 12);
  assert.ok(!JSON.stringify(first).includes(buyer));
  const unavailable = await login();
  assert.equal(unavailable.player.badge, 12);
  const sync = await login(other, 'b');
  assert.equal(sync.canManage, false);
  assert.equal(sync.player.badge, 12);
  assert.equal(sync.badgeLinked, undefined);
  await call('/players/me', 'PATCH', { afdianUserId:null }, sync.token, 403);
  await call('/players/me', 'PATCH', { badgeHidden:true }, sync.token, 403);
  await call('/players/me', 'PATCH', { afdianUserId:'invalid' }, unavailable.token, 400);
  assert.equal((await call('/players/me', 'GET', undefined, unavailable.token)).badge, 12);
  assert.equal((await call('/players/me', 'PATCH', { afdianUserId:other }, unavailable.token)).badge, 3);
  assert.equal((await login(null)).player.badge, undefined);
  assert.equal((await login()).badgeLinked, false);
  assert.equal((await login(buyer)).player.badge, 12);
});

test("membership is automatic, private, independently hideable and never grants management", async t => {
  const { db, call, worker, env } = await ranking(t);
  const buyer = "7".repeat(32);
  const login = (id: string, key: string) => call("/sessions", "POST", {
    profile: { source: "host", id, name: "同名玩家", badge: 24, afdianUserId: buyer }, ownerKey: key.repeat(64),
  }, undefined, 201);
  const orderNo = "20261227000000001", renewal = "20261227000000002", app = "20261227000000003";
  const order = db.prepare(`INSERT INTO afdian_orders
    (order_no,buyer_id,plan_id,payment_status,amount_cents,buyer_name,title,remark,redeemed,skus,matches,synced_at,product_type,member_months)
    VALUES (?,?,'plan',2,500,'同名玩家','','',0,'[]','[]',unixepoch(),?,?)`);
  await db.batch([order.bind(orderNo, buyer, 0, 2), order.bind(app, buyer, 1, 24)]);
  assert.equal((await login('first','a')).player.badge, undefined);
  await sponsorPlan(db, buyer, [{ id: 'plan', expires: Math.floor(Date.now()/1000) + 86400 }]);
  const owner = await login("first", "a");
  const other = await login("other", "c");
  assert.equal(owner.player.badge, 2);
  assert.equal(other.player.badge, undefined);
  assert.equal(other.badgeLinked, false);
  const upload = () => call(melon + "/scores:batch", "POST", { scores: [record("a", 60, "Band 10")] }, owner.token);
  assert.equal((await upload()).badge, 2);
  await call(melon + "/scores:batch", "POST", { scores: [record("b", 50, "Band 10")] }, other.token);
  const visibility = (badgeHidden: boolean) => call('/players/me','PATCH',{badgeHidden},owner.token);
  const hidden = await visibility(true);
  assert.equal(hidden.hidden, false);
  assert.equal(hidden.badgeHidden, true);
  assert.equal(hidden.badge, undefined);
  assert.equal((await upload()).badge, undefined);
  const visibleScores = await call(melonList);
  assert.equal(visibleScores.total, 2);
  assert.equal(visibleScores.entries[0].player.badge, undefined);
  assert.equal((await call('/players/me','PATCH',{afdianUserId:buyer},owner.token)).badgeHidden, true);
  assert.equal((await visibility(false)).badge, 2);
  await sponsorPlan(db, buyer, [{id:'plan',expires:1}, {id:'other',permanent:true}]);
  const expired = await call('/players/me', 'GET', undefined, owner.token);
  assert.equal(expired.badge, undefined);
  assert.equal(expired.badgeLinked, true);
  assert.equal((await upload()).badge, undefined);
  assert.equal((await call(melonList)).entries[0].player.badge, undefined);
  const syncLogin = await login('first', 'd');
  assert.equal(syncLogin.badgeLinked, undefined);
  assert.equal(syncLogin.player.badge, undefined);
  await sponsorPlan(db, buyer, [{id:'plan',expires: Math.floor(Date.now()/1000) + 86400}]);
  await order.bind(renewal, buyer, 0, 4).run();
  assert.equal((await upload()).badge, 6);
  const page = await call(melonList);
  assert.deepEqual(page.entries.map(e => e.player), [{ ...owner.player, badge: 6 }, other.player]);
  assert.equal((await call(melonList + "?deviceModel=Band+10&period=day")).entries[0].player.badge, 6);
  assert.equal((await call("/players/me", "GET", undefined, owner.token)).badge, 6);
  assert.equal((await login("first", "d")).player.badge, 6);
  env.PUBLIC_ORIGIN = "https://kovela.example";
  env.ADMIN_KEY = "e".repeat(64);
  async function admin(action: string, body = {}) {
    const response = await worker.fetch(new Request(`${env.PUBLIC_ORIGIN}/api/admin/${action}`, {
      method: "POST", headers: { Authorization: `Bearer ${env.ADMIN_KEY}`, "Content-Type": "application/json" },
      body: JSON.stringify(body),
    }), env);
    assert.equal(response.status, 200);
    return response.json();
  }
  assert.equal((await admin("buyers")).items[0].badge, 6);
  assert.equal((await admin("buyer", { buyerId: buyer })).profile.badge, 6);
  assert.equal((await admin("scores")).items[0].badge, 6);
  await db.prepare("UPDATE afdian_orders SET payment_status=3 WHERE order_no=?").bind(renewal).run();
  assert.equal((await call(melonList)).entries[0].player.badge, 2);
  await db.prepare("UPDATE rank_players SET mask_avatar=1 WHERE id=?").bind(owner.player.id).run();
  assert.equal((await call(melonList)).entries[0].player.badge, undefined);
  await db.prepare("UPDATE rank_players SET mask_avatar=0 WHERE id=?").bind(owner.player.id).run();
  assert.equal((await call("/players/me", "PATCH", {hidden:true}, owner.token)).badge, undefined);
  assert.equal((await call(melonList)).total, 1);
  await call('/players/me', 'PATCH', {afdianUserId:null}, owner.token);
  assert.equal((await call("/players/me", "PATCH", {hidden:false}, owner.token)).badge, undefined);
  assert.equal((await call('/players/me','PATCH',{afdianUserId:buyer},other.token)).badge,2);
  await call("/players/me", "DELETE", undefined, other.token, 204);
  assert.equal(await db.prepare("SELECT count(*) n FROM rank_memberships").first("n"), 0);
});

test("one account across terminals: shared ranks, independent sessions, separate management", async (t) => {
  const {call, db, worker, env} = await ranking(t);
  const profile = {source: "casAstralsight", id: "same-account", name: "KomoriDev"};
  const login = (key: string, terminal: string, fields = {}) => call("/sessions", "POST", {
    profile: {...profile, ...fields}, ownerKey: key.repeat(64), terminalId: terminal.repeat(64),
  }, undefined, 201);
  const photo = (await jpeg("#557700")).toString("base64");
  const a = await login("a", "1", {avatarJpeg: photo});
  assert.ok(a.canManage && a.player.avatar);
  const b = await login("b", "2", {name:"different", avatarJpeg:null});
  assert.equal(b.canManage, false);
  assert.deepEqual(b.player, a.player);
  const send = (token: string, id: string, model: string, value: number) =>
    call(melon + "/scores:batch", "POST", {scores:[record(id,value,model)]}, token);
  await send(a.token, "band", "Band 9", 11879);
  await send(b.token, "watch", "Watch 5", 8000);
  for (const token of [a.token, b.token]) {
    for (const model of ["", "Band 9", "Watch 5"]) {
      const board = await call(melonList + "?deviceModel=" + encodeURIComponent(model), "GET", undefined, token);
      assert.equal(board.total, 1);
      assert.equal(board.me.value, model === "Watch 5" ? 8000 : 11879);
      assert.equal(board.entries[0].me, true);
    }
  }
  const progress = melon + "/progress/me";
  const save = {baseRev:0,data:{private:true},updatedAt:Date.now()};
  await call(progress,"PUT",save,a.token);
  await call(progress,"GET",undefined,b.token,403);
  await call(progress,"PUT",save,b.token,403);
  await call("/players/me","DELETE",undefined,b.token,403);
  const verify = (key: string, expected: number) => call("/players/me/verify-key", "POST", {
    source: profile.source, id: profile.id, ownerKey: key.repeat(64),
  }, b.token, expected);
  await verify("b",403);
  await verify("a",204);
  await call("/players/me","PATCH",{hidden:true},b.token,403);
  const upgrade = await login("c", "1", {avatarJpeg:null});
  assert.equal(upgrade.canManage, false);
  assert.deepEqual(upgrade.player, a.player);
  assert.equal((await call(melonList,"GET",undefined,upgrade.token)).entries[0].me, true);
  assert.equal((await worker.fetch(new Request(a.player.avatar.url),env)).status,200);
  const renewed = await login("b", "2");
  await call(melonList, "GET", undefined, b.token, 401);
  assert.equal((await call(progress, "GET", undefined, a.token)).data.private,true);
  const restored = await login("a", "2");
  assert.equal(restored.canManage, true);
  assert.equal((await call(progress, "GET", undefined, restored.token)).data.private,true);
  assert.notEqual((await login("a","1",{id:"different"})).player.id,a.player.id);
  assert.notEqual((await login("a","1",{source:"waterFlames"})).player.id,a.player.id);
  await call("/players/me","PATCH",{hidden:true},a.token);
  assert.equal((await call(melonList,"GET",undefined,renewed.token)).total,0);
  await call(melon+"/scores:batch","POST",{scores:[record("hidden",1)]},renewed.token,403);
  await call("/players/me","DELETE",undefined,restored.token,204);
  for (const token of [a.token,renewed.token,upgrade.token,restored.token]) await call(melonList,"GET",undefined,token,401);
  assert.equal(await db.prepare("SELECT count(*) AS n FROM rank_sessions WHERE player=?").bind(a.player.id).first("n"),0);
});

const pairing = "/players/me/pairing";
const ownerProof = (digit: string, id = "pair") => ({ source: "host", id, ownerKey: digit.repeat(64) });

async function pairingClient(t: TestContext) {
  const { call, db } = await ranking(t);
  const login = (key: string, id = "pair", terminal = key) => call("/sessions", "POST", {
    profile: { source: "host", id, name: "同一昵称" },
    ownerKey: key.repeat(64), terminalId: terminal.repeat(64),
  }, undefined, 201);
  const owner = await login("a");
  const next = await login("b");
  const request = async () => (await call(pairing, "POST", {}, next.token)).code as string;
  const approve = (code: string, expected = 204) =>
    call(pairing, "PUT", { ...ownerProof("a"), code }, owner.token, expected);
  return { call, db, login, owner, next, request, approve };
}

test("pairing grants one installation after fresh proof, revocation also invalidates its backups", async t => {
  const { call, db, login, owner, next, request, approve } = await pairingClient(t);
  const progress = melon + "/progress/me";
  await call(progress, "PUT", { baseRev: 0, data: { level: 5 }, updatedAt: 1 }, owner.token);
  const code = await request();
  assert.match(code, /^[A-F0-9]{10}$/);
  await approve(code);
  await approve(code, 409);
  await call(progress, "GET", undefined, next.token, 403);
  const fresh = await login("b");
  assert.equal(fresh.canManage, true);
  assert.equal(fresh.paired, true);
  assert.equal((await call(progress, "GET", undefined, fresh.token)).data.level, 5);
  const other = await login("c");
  assert.equal(other.canManage, false);
  const pending = (await call(pairing, "POST", {}, other.token)).code;
  await call(pairing, "PUT", { ...ownerProof("b"), code: pending }, fresh.token, 403);
  await call(pairing, "DELETE", ownerProof("b"), fresh.token, 403);
  await call("/players/me/verify-key", "POST", ownerProof("b"), other.token, 204);
  const fromBackup = await login("b", "pair", "d");
  assert.equal(fromBackup.canManage, true);
  await call(pairing, "DELETE", ownerProof("a"), owner.token, 204);
  await approve(pending, 409);
  for (const token of [fresh.token, fromBackup.token]) await call(progress, "GET", undefined, token, 401);
  await call("/players/me/verify-key", "POST", ownerProof("b"), other.token, 403);
  assert.equal((await login("b")).canManage, false);
  assert.equal((await call(progress, "GET", undefined, owner.token)).data.level, 5);
  const second = (await call(pairing, "POST", {}, other.token)).code;
  await approve(second);
  await call("/players/me", "DELETE", undefined, owner.token, 204);
  assert.equal(await db.prepare("SELECT count(*) n FROM rank_managers").first("n"), 0);
});

test("pairing requires both original key and session, never a nickname or another account's code", async t => {
  const { call, owner, next, login, request, approve } = await pairingClient(t);
  const stranger = await login("a", "different");
  const code = await request();
  await call(pairing, "POST", {}, undefined, 401);
  await call(pairing, "PUT", { ...ownerProof("a", "different"), code }, stranger.token, 409);
  await call(pairing, "PUT", { ...ownerProof("a"), code }, next.token, 403);
  await call(pairing, "PUT", { ...ownerProof("b"), code }, owner.token, 403);
  await approve("BAD", 400);
  await approve(code);
  assert.equal((await login("b")).canManage, true);
  assert.equal((await login("b", "different")).canManage, false);
});

test("expired, replaced and signed-out pairing requests cannot be authorized", async t => {
  const { db, request, login, approve } = await pairingClient(t);
  const old = await request();
  const current = await request();
  await approve(old, 409);
  await db.prepare("UPDATE rank_sessions SET pairing_until=1 WHERE pairing_hash IS NOT NULL").run();
  await approve(current, 409);
  const last = await request();
  assert.equal((await login("b")).canManage, false);
  await approve(last, 409);
  assert.equal((await login("b")).canManage, false);
});

test("an existing owner can claim their old record but a namesake cannot", async (t) => {
  const profile = {source:"host",id:"original",name:"guest"};
  const ownerKey = "c".repeat(64);
  const owner = createHash("sha256").update(JSON.stringify([profile.source,profile.id,ownerKey])).digest("hex");
  const {call} = await ranking(t, async old => {
    await old.prepare(`INSERT INTO rank_players(id,owner_hash,token_hash,expires_at,name) VALUES('legacy',?,'old-token',0,'guest')`).bind(owner).run();
  });
  const other = await call("/sessions","POST",{profile:{...profile,id:"other"},ownerKey},undefined,201);
  assert.notEqual(other.player.id,"legacy");
  const claimed = await call("/sessions","POST",{profile,ownerKey},undefined,201);
  assert.equal(claimed.player.id,"legacy");
  assert.equal(claimed.canManage,true);
});

test("0010 preserves old scores and receipts without inferring a model", async (t) => {
  const token = "b".repeat(64);
  const { call, db } = await ranking(t, async (old) => {
    const game = "com.komoridev.watermelon";
    await old.batch([
      old.prepare(`INSERT INTO rank_players(id,owner_hash,token_hash,expires_at,name) VALUES('old','owner',?,?, '旧玩家')`)
        .bind(createHash("sha256").update(token).digest("hex"), Date.now() + 3600000),
      old.prepare(`INSERT INTO rank_receipts(player,game,client_id,batch,received_at) VALUES('old',?,?,'first',?)`)
        .bind(game, record("old", 100).clientId, Date.now()),
      ...Object.entries(buckets(Date.now())).map(([period, bucket]) =>
        old.prepare(`INSERT INTO rank_bests VALUES('old',?,'classic',?,?,100,1234,1,0)`).bind(game, period, bucket)),
    ]);
  });
  for (const period of ["all", "day", "week"]) {
    const page = await call(melonList + "?includeModels=1&period=" + period);
    assert.deepEqual(page.deviceModels, []);
    assert.equal(page.deviceModel, "");
    assert.equal(page.total, 1);
    assert.equal(page.entries[0].deviceModel, "");
    assert.equal(page.entries[0].achievedAt, 1234);
  }
  const {results} = await call(melon + "/scores:batch", "POST", {scores: [
    record("old", 999, "Never"), record("new", 75, "Band 8"), record("other", 100, "Band 9"),
  ]}, token);
  assert.equal(results[0].status, "duplicate");
  assert.equal(results[1].best, 75);
  assert.equal((await call(melonList + "?deviceModel=Never")).total, 0);
  const tied = await call(melonList + "?deviceModel=&includeModels=1");
  assert.deepEqual(tied.deviceModels, ["Band 8", "Band 9"]);
  assert.equal(tied.entries[0].deviceModel, "");
  await call(melon + "/scores:batch", "POST", {scores: [record("higher", 120, "Band 9")]}, token);
  assert.equal((await call(melonList)).entries[0].deviceModel, "Band 9");
  await call(melon + "/scores:batch", "POST", {scores: [record("legacy", 150)]}, token);
  assert.equal((await call(melonList)).entries[0].deviceModel, "");
  assert.equal(await db.prepare("SELECT count(*) AS n FROM rank_model_bests").first("n"), 6);
});

test("0011 clears only the original pre-model test scores and keeps replay protection", async (t) => {
  const { db } = await ranking(t);
  const birds = "f8eba5f1-bd9d-48bc-86d0-aa05658abc63";
  const fruit = "97a7a4e7-e140-4a48-8fa5-bc91ffbaa9b7";
  const game = "com.komoridev.watermelon";
  const insert = (player: string, period: string, at: number, model = "") =>
    db.prepare(`INSERT INTO rank_bests(player,game,board,period,bucket,value,achieved_at,seq,hidden,device_model)
      VALUES(?,?,?,?,0,?,?,1,0,?)`).bind(player, player === birds ? "com.komoridev.angrybirds" : game,
        player === birds ? "stars" : "classic", period, player === birds ? 83 : 11879, at, model);
  await db.batch([
    ...[birds, fruit, "other"].map(id => db.prepare(`INSERT INTO rank_players(id,owner_hash,token_hash,expires_at,name)
      VALUES(?,?,?,0,'KomoriDev')`).bind(id,id,id)),
    db.prepare(`INSERT INTO rank_receipts(player,game,client_id,batch,received_at) VALUES(?,?,'cid','test',1)`).bind(fruit,game),
    ...["all", "week", "day"].flatMap(period => [
      insert(birds, period, 1797080101710), insert(fruit, period, 1797076835298),
    ]),
    insert("other", "all", 1797076835298),
  ]);
  const sql = await readFile(new URL("../migrations/0011_remove_pre_model_test_scores.sql", import.meta.url), "utf8");
  assert.equal((await db.prepare(sql).run()).meta.changes, 6);
  assert.equal(await db.prepare("SELECT player FROM rank_bests").first("player"), "other");
  assert.equal(await db.prepare("SELECT count(*) AS n FROM rank_players").first("n"), 3);
  assert.equal(await db.prepare("SELECT player FROM rank_receipts").first("player"), fruit);
  await db.batch([insert(fruit, "all", 1797076835298, "Band 10"), insert(birds, "day", 1797080101711)]);
  assert.equal((await db.prepare(sql).run()).meta.changes, 0);
});

test("model bests are independent, case-insensitive and use the winning spelling", async (t) => {
  const { call, db } = await ranking(t);
  const login = (id: string) => call("/sessions", "POST", {
    profile: {source: "host", id, name: id}, ownerKey: id.repeat(64),
  }, undefined, 201);
  const a = await login("a"), b = await login("b"), c = await login("c");
  const submit = async (token: string, ...scores: ReturnType<typeof record>[]) =>
    (await call(melon + "/scores:batch", "POST", {scores}, token)).results;
  const list = (query: string, token?: string) => call(melonList + "?" + query, "GET", undefined, token);
  const band = "deviceModel=+band++9+";
  const model2 = "小米手环 10 Pro（NFC）+ A-1.2/B";
  await submit(b.token, record("b1", 100, "Band 9"));
  const results = await submit(a.token,
    record("a1", 30, "Band 9"), record("a2", 100, " BAND　 9 "),
    record("a3", 500, model2), record("a4", 140), record("a3", 800, "Invalid 1"));
  assert.deepEqual(results.map((r) => [r.status, r.best, r.rank]), [
    ["accepted",100,2], ["accepted",100,2], ["accepted",500,1], ["accepted",500,1], ["duplicate",undefined,undefined],
  ]);
  await submit(c.token, record("c1", 20, "band 9"), record("c2", 300, "Watch S1"));
  const all = await list("includeModels=1&limit=1", a.token);
  assert.equal(all.total, 3);
  assert.equal(all.entries[0].deviceModel, model2);
  assert.deepEqual(all.deviceModels, ["Band 9", "Watch S1", model2]);
  const scoped = await list(band + "&limit=1", a.token);
  assert.equal(scoped.deviceModel, "band 9");
  assert.equal(scoped.deviceModels, undefined);
  assert.equal(scoped.total, 3);
  assert.equal(scoped.me.rank, 2);
  assert.equal(scoped.me.value, 100);
  assert.equal(scoped.entries[0].player.id, b.player.id);
  assert.equal(scoped.entries[0].me, false);
  const second = await list(band + "&limit=1&cursor=" + scoped.nextCursor, a.token);
  assert.equal(second.entries[0].deviceModel, "BAND 9");
  assert.equal(second.entries[0].me, true);
  assert.equal(second.entries[0].rank, 2);
  assert.equal((await list(band + "&limit=1&around=true", a.token)).entries[0].rank, 2);
  assert.equal((await list("deviceModel=" + encodeURIComponent(model2), b.token)).me, null);
  assert.equal((await list("deviceModel=No+Such+Model")).total, 0);
  await call("/games/com.komoridev.angrybirds/scores:batch", "POST", { scores: [{...record("a1", 5, "Watch 3"), board: "stars"}] }, a.token);
  assert.equal((await list("includeModels=1")).deviceModels.includes("Watch 3"), false);

  // Expire the period buckets, never the receipts. Delayed retries must stay out.
  await db.batch(["rank_bests", "rank_model_bests"].map(table =>
    db.prepare(`UPDATE ${table} SET bucket=bucket-1 WHERE period<>'all'`)));
  assert.equal((await submit(a.token, record("a2", 777, "New 1")))[0].status, "duplicate");
  const empty = await list(band + "&period=day&includeModels=1", a.token);
  assert.equal(empty.total, 0);
  assert.equal(empty.me, null);
  assert.deepEqual(empty.deviceModels, all.deviceModels);
  await submit(a.token, record("a5", 10, "Band 9"));
  for (const period of ["week", "day"]) {
    const page = await list(band + "&period=" + period, a.token);
    assert.equal(page.me.rank, 1);
    assert.equal(page.me.value, 10);
    assert.equal(page.entries[0].deviceModel, "Band 9");
    assert.equal((await list("period=" + period)).entries[0].deviceModel, "Band 9");
  }
  assert.equal((await list(band, a.token)).me.rank, 2);
  await call("/players/me", "PATCH", {hidden: true}, a.token);
  const hidden = await submit(a.token, record("a6", 150, "band 9"), record("a7", 999, "Private 1"));
  assert.equal(hidden[0].rank, null);
  assert.equal((await list(band, a.token)).me, null);
  assert.equal((await list(band, c.token)).me.rank, 2);
  assert.deepEqual((await list("includeModels=1")).deviceModels, ["Band 9", "Watch S1"]);
  await call("/players/me", "PATCH", {hidden: false}, a.token);
  assert.equal((await list(band, a.token)).me.rank, 1);
  assert.equal((await list("deviceModel=Private+1")).total, 1);
  await call("/players/me", "DELETE", undefined, a.token, 204);
  assert.equal((await list(band)).total, 2);
  assert.deepEqual((await list("includeModels=1")).deviceModels, ["Band 9", "Watch S1"]);
  assert.equal(await db.prepare("SELECT count(*) AS n FROM rank_model_bests WHERE player=?").bind(a.player.id).first("n"), 0);
});

test("historical best only affects all-time boards, including in a mixed batch", async t => {
  const {call} = await ranking(t);
  const {token} = await call("/sessions", "POST", {
    profile: {source: "host", id: "returning", name: "玩家"}, ownerKey: "a".repeat(64),
  }, undefined, 201);
  const history = { ...record("restore", 11879, "Band 10"), meta: {restoreBest: true} };
  const send = (scores: unknown[]) => call(melon + "/scores:batch", "POST", {scores}, token);
  const list = (period: string, model: string) => call(melonList + "?period=" + period + model, "GET", undefined, token);
  await send([history]);
  for (const model of ["", "&deviceModel=Band+10"]) {
    assert.equal((await list("all", model)).me.value,11879);
    assert.equal((await list("week", model)).total,0);
    assert.equal((await list("day", model)).total,0);
  }
  const mixed = await send([history, { ...history, clientId: "b".repeat(16), value: 12000 }, record("today", 300, "Band 10")]);
  assert.equal(mixed.results[0].status,"duplicate");
  for (const model of ["", "&deviceModel=Band+10"]) {
    assert.equal((await list("all", model)).me.value,12000);
    assert.equal((await list("week", model)).me.value,300);
    assert.equal((await list("day", model)).me.value,300);
  }
});

test("retiring Dev Product keeps scores and allows an explicit same-best restore without reordering", async t => {
  const {call, db} = await ranking(t);
  const {token} = await call("/sessions", "POST", {
    profile: {source: "host", id: "returning", name: "玩家"}, ownerKey: "d".repeat(64),
  }, undefined, 201);
  const send = (scores: unknown[]) => call(melon + "/scores:batch", "POST", {scores}, token);
  const list = () => call(melonList + "?includeModels=1");
  const original = record("old", 6153, "Legacy");
  await send([original, record("other", 42, "Dev Product Pro")]);
  const rows = db.prepare("SELECT period,bucket,value,seq,achieved_at,hidden FROM rank_bests ORDER BY period");
  const before = (await rows.all()).results;
  await db.batch(["rank_bests", "rank_model_bests"].map(table =>
    db.prepare(`UPDATE ${table} SET device_model='DEV_Product' WHERE device_model='Legacy'`)));
  const sql = await readFile(new URL("../migrations/0014_rank_dev_product.sql", import.meta.url), "utf8");
  await db.batch(sql.split(";").filter(s => s.trim()).map(s => db.prepare(s)));
  assert.deepEqual((await list()).deviceModels, ["Dev Product Pro"]);
  assert.equal((await list()).entries[0].deviceModel, "");
  assert.equal(await db.prepare("SELECT count(*) AS n FROM rank_model_bests").first("n"), 3);
  const restore = {...record("fix", 6153, "Band 10"), meta: {restoreBest: true}};
  await send([{...restore, clientId: original.clientId}]);
  assert.equal((await list()).entries[0].deviceModel, "");
  await send([restore]);
  assert.equal((await list()).entries[0].deviceModel, "Band 10");
  assert.equal((await call(melonList + "?period=day")).entries[0].deviceModel, "");
  await send([{...restore, deviceModel: "Band 11", clientId: record("again", 1).clientId}]);
  assert.equal((await list()).entries[0].deviceModel, "Band 10");
  assert.deepEqual((await rows.all()).results, before);
});

test("model validation keeps placeholders out and rejects invalid filters", async t => {
  const {call} = await ranking(t);
  const {token} = await call("/sessions", "POST", {
    profile: {source: "host", id: "user", name: "玩家"}, ownerKey: "b".repeat(64),
  }, undefined, 201);
  const unknown = [undefined,"", " ", "UNKNOWN", "unknown device", "N/A", "--", "未识别", "未知设备", "手表", "watch", "null", "ap", "AP", "Dev Product", "DEV_product"];
  const invalid = [null, 123, {}, [], "x".repeat(65), "X\n", "X\t2", "x\0", "<img>", "x\u200b", "a\u202e", "😘"];
  const submit = async (models: unknown[], prefix: string) => (await call(melon + "/scores:batch", "POST", {
    scores: models.map((m,i) => record(prefix + i, 10 + i, m)),
  }, token)).results;
  assert.ok((await submit(unknown, "u")).every(r => r.status === "accepted"));
  assert.ok((await submit(invalid, "i")).every(r => r.reason === "INVALID_DEVICE_MODEL"));
  const blank = await call(melonList + "?deviceModel=++&includeModels=1");
  assert.deepEqual(blank.deviceModels, []);
  assert.equal(blank.deviceModel, "");
  assert.equal(blank.entries[0].deviceModel, "");
  const valid = ["中".repeat(64), " A.B_3+ (Gen 2), SX: 5/4 ", "Watch\u00a0 Pro", "乐·享：表（1），Pro"];
  assert.ok((await submit(valid, "v")).every(r => r.status === "accepted"));
  assert.equal((await call(melonList + "?deviceModel=watch+pro")).entries[0].deviceModel, "Watch Pro");
  for (const filter of ["Unknown", "Dev Product", "X\t", "x".repeat(65), "<?>"]) {
    await call(melonList + "?deviceModel=" + encodeURIComponent(filter), "GET", undefined, undefined, 400);
  }
});

function jpeg(background: string, width = 96, progressive = false) {
  return sharp({ create: { width, height: 96, channels: 3, background } })
    .jpeg({ progressive }).toBuffer();
}

test("rank avatars: session, public board, privacy, replacement and removal", async (t) => {
  const { worker, db, env, call } = await ranking(t);
  const account = { source: "app", id: "1", name: "player" };
  const login = (avatarJpeg?: string | null) => call("/sessions", "POST", {
    ownerKey: "e".repeat(64), profile: { ...account, avatarJpeg },
  }, undefined, 201);
  const image = (url: string) => worker.fetch(new Request(url), env);
  const count = () => db.prepare("SELECT count(*) AS n FROM rank_avatars").first("n");
  const first = await jpeg("#4285f4");
  const hash = createHash("sha256").update(first).digest("hex");
  const url = `https://kovela.example${rankPrefix}/avatars/${hash}.jpg`;
  const avatar = { hash, url };
  const session = await login(first.toString("base64"));
  assert.deepEqual(session.player.avatar, avatar);
  assert.equal(await count(), 1);
  const response = await image(url);
  assert.equal(response.status, 200);
  assert.equal(response.headers.get("content-type"), "image/jpeg");
  assert.equal(response.headers.get("cache-control"), "no-store");
  assert.equal(response.headers.get("x-content-type-options"), "nosniff");
  assert.deepEqual(Buffer.from(await response.arrayBuffer()), first);
  assert.equal((await image(url.replace(hash, hash.slice(0, 8)))).status, 404);
  const renewed = await login();
  assert.deepEqual(renewed.player.avatar, avatar);
  const me = await call("/players/me", "GET", undefined, renewed.token);
  assert.deepEqual(me, { ...renewed.player, hidden: false, badgeLinked: false, badgeHidden: false });
  const game = "/games/com.komoridev.watermelon";
  await call(game + "/scores:batch", "POST", { scores: [{
    clientId: "clientID12345678", board: "classic", value: 11, achievedAt: Date.now(),
  }] }, renewed.token);
  const list = game + "/boards/classic/entries";
  assert.deepEqual((await call(list)).entries[0].player, renewed.player);
  const alternate = await worker.fetch(new Request("http://localhost:8787" + rankPrefix + list), env);
  const page = await alternate.json();
  assert.equal(page.entries[0].player.avatar.url, url.replace("https://kovela.example", "http://localhost:8787"));

  const hide = (hidden: boolean) => call("/players/me", "PATCH", { hidden }, renewed.token);
  assert.equal((await hide(true)).avatar, undefined);
  assert.equal((await image(url)).status, 404);
  assert.equal((await call(list)).total, 0);
  assert.deepEqual((await hide(false)).avatar, avatar);
  assert.equal((await image(url)).status, 200);

  const second = await jpeg("#cc3344", 96, true);
  const replaced = await login(second.toString("base64"));
  const newUrl = replaced.player.avatar.url;
  assert.notEqual(newUrl, url);
  assert.equal(await count(), 1);
  assert.equal((await image(url)).status, 404);
  assert.deepEqual(Buffer.from(await (await image(newUrl)).arrayBuffer()), second);
  assert.equal((await login(null)).player.avatar, undefined);
  assert.equal((await image(newUrl)).status, 404);
  assert.equal(await count(), 0);
  const restored = await login(first.toString("base64"));
  await call("/players/me", "DELETE", undefined, restored.token, 204);
  assert.equal((await image(url)).status, 404);
  assert.equal(await count(), 0);
});

test("rank avatars: bad uploads preserve existing thumbnails and never block sessions", async (t) => {
  const { call, db } = await ranking(t);
  const login = (avatarJpeg: unknown, status = 201) => call("/sessions", "POST", {
    ownerKey: "b".repeat(64), profile: { source: "host", id: "2", name: "guest", avatarJpeg },
  }, undefined, status);
  const good = await jpeg("#345678");
  const original = await login(good.toString("base64"));
  assert.ok(original.player.avatar);
  for (const invalid of [
    "%%%", "data:image/jpeg;base64," + good.toString("base64"), {},
    (await jpeg("#345678", 95)).toString("base64"),
    Buffer.from([0xff, 0xd8, 0xff, 0xd9]).toString("base64"),
    good.subarray(0, -1).toString("base64"),
    Buffer.concat([good, Buffer.from("extra")]).toString("base64"),
    Buffer.alloc(10241).toString("base64"),
  ]) {
    assert.deepEqual((await login(invalid)).player, original.player);
  }
  await login("A".repeat(16384), 413);
  // A failed blob write must roll back the hash but not the new session.
  await db.prepare("CREATE TRIGGER fail_upload BEFORE UPDATE ON rank_avatars BEGIN SELECT RAISE(ABORT,'full'); END").run();
  const session = await login((await jpeg("#444444")).toString("base64"));
  assert.deepEqual(session.player, original.player);
  const me = await call("/players/me", "GET", undefined, session.token);
  assert.deepEqual(me.avatar, original.player.avatar);
});

test('rank moderation and player privacy independently hide a score on all boards', async t=>{
  const {env,worker,call}=await ranking(t);
  env.ADMIN_KEY='d'.repeat(64);
  env.PUBLIC_ORIGIN='https://kovela.example';
  const admin=async (action:string,body:unknown={})=>{
    const response=await worker.fetch(new Request(env.PUBLIC_ORIGIN+'/api/admin/'+action,{
      method:'POST',headers:{Authorization:`Bearer ${env.ADMIN_KEY}`,'Content-Type':'application/json'},body:JSON.stringify(body),
    }),env);
    assert.equal(response.status,200);
    return response.json();
  };
  const {token}=await call('/sessions','POST',{profile:{source:'host',id:'moderation',name:'玩家'},ownerKey:'a'.repeat(64)},undefined,201);
  const game='/games/com.komoridev.watermelon',list=game+'/boards/classic/entries';
  const scores=[{clientId:crypto.randomUUID(),board:'classic',value:100,achievedAt:Date.now(),deviceModel:'Band 9'}];
  await call(game+'/scores:batch','POST',{scores},token);
  const {seq,player}=(await admin('scores')).items[0];
  const moderate=(change:string)=>admin('moderate',{seq,player,change,reason:'复核'});
  await moderate('隐藏成绩');
  assert.equal((await call(list+'?period=day')).total,0);
  assert.deepEqual((await call(list+'?includeModels=1')).deviceModels,[]);
  await call('/players/me','PATCH',{hidden:true},token);
  await moderate('恢复成绩');
  assert.equal((await call(list+'?deviceModel=Band%209')).total,0);
  await call('/players/me','PATCH',{hidden:false},token);
  assert.equal((await call(list+'?deviceModel=Band%209')).total,1);
  await moderate('封禁七天');
  await call(game+'/scores:batch','POST',{scores},token,403);
});
