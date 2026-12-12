import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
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

async function ranking(t: TestContext) {
  const platform = await getPlatformProxy<Env>({
    configPath: fileURLToPath(new URL("./wrangler.jsonc", import.meta.url)),
    persist: false,
    remoteBindings: false,
    envFiles: [],
  });
  t.after(() => platform.dispose());
  const env = platform.env;
  const db = env.DB;
  for (const name of ["0001_initial.sql", "0008_kovela_rank.sql", "0009_rank_avatars.sql"]) {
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

test("Kovela Rank: plugin contract on real local D1", async (t) => {
  const { env, db, worker, call } = await ranking(t);
  const { games } = await call("/games");
  assert.deepEqual(games.map((g) => g.id).sort(), [
    "com.komoridev.angrybirds",
    "com.komoridev.billiard",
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
      { profile, ownerKey: char.repeat(64) },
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
    ["angrybirds", "stars", 120],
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
  assert.deepEqual(me, { ...renewed.player, hidden: false });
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
