// Requires the three sibling Vela projects. Run after prepare:rank, not in standalone CI.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { runInNewContext } from "node:vm";
import { build } from "esbuild";

const fixtures = new Map();
async function bundle(game) {
  const src = new URL(`../../${game}/src/`, import.meta.url);
  const ux = await readFile(new URL("pages/rank/rank.ux", src), "utf8");
  const script = ux.match(/<script>([\s\S]*?)<\/script>/)[1];
  const store = game === "angrybirds" ? "../../game/store.js" : "../../settings.js";
  const result = await build({
    stdin: {
      contents: `export {default as rank} from "../../rank.js";
        export {default as store} from "${store}";\n${script}`,
      resolveDir: fileURLToPath(new URL("pages/rank/", src)),
    },
    bundle: true, write: false, format: "cjs", external: ["@system.*"],
  });
  return result.outputFiles[0].text;
}

async function open(game, data, { offline, score, preload = true, boardFailure, holdBoard, status = "accepted", model = "  Band  10 ", product, getInfo, remoteBest = 12 } = {}) {
  if (!fixtures.has(game)) fixtures.set(game, bundle(game));
  const sent = [];
  const connection = {
    send({ data, success }) {
      sent.push(data);
      success();
      if (data.type === "board") {
        if (holdBoard) return;
        const board = boardFailure ? { type: "error", code: "SERVER_UNREACHABLE", message: "读取失败" }
          : { type: "board-result", deviceModel: data.deviceModel, total: data.deviceModel ? 1 : 20, entries: remoteBest ? [{r: 1, n: "星野", s: remoteBest, me: 1, b: 12}] : [], me: remoteBest ? {r: 1, s: remoteBest} : null };
        connection.onmessage({ data: { ar: 1, id: data.id, ...board } });
        return;
      }
      if (!offline && status === "accepted") remoteBest = Math.max(remoteBest || 0, ...data.scores.map(s => s.value));
      const results = data.scores.map(({ cid }) => ({ cid, status, best: remoteBest }));
      const reply = offline
        ? { type: "error", code: "SERVER_UNREACHABLE", message: "连接失败" }
        : { type: "sync-result", results };
      connection.onmessage({ data: { ar: 1, id: data.id, ...reply } });
    },
  };
  const storage = {
    get({ key, default: fallback, success }) { queueMicrotask(() => success(data.get(key) ?? fallback)); },
    set({ key, value, success }) { data.set(key, value); success?.(); },
  };
  const device = { getInfo({success, fail}) {
    if (getInfo) return getInfo({success, fail});
    if (model === null) return fail();
    success({model, product, deviceId: "NOT_FOR_UPLOAD", serial: "NOT_FOR_UPLOAD", brand: "TestBrand"});
  } };
  const system = { "@system.device": device, "@system.storage": storage, "@system.interconnect": { instance: () => connection } };
  const module = {};
  runInNewContext(await fixtures.get(game), {
    module, console, setTimeout, clearTimeout, require: (id) => system[id] ?? {},
  });
  const { rank, store, default: page } = module.exports;
  Object.assign(page, page.private, { $app: { $def: { rank, store, settings: store } } });
  if (preload === "loading") store.load();
  else if (game !== "billiard" && preload) await new Promise(resolve => store.load(resolve));
  if (score) rank.record(score);
  const flush = () => new Promise(resolve => setImmediate(resolve));
  page.onShow();
  await flush();
  assert.equal(page.busy, false);
  assert.equal(sent.length, 0);
  return { page, store, sent, connection, async sync() { page.syncScores(); await flush(); },
    async toggle() { page.toggleScope(); await flush(); } };
}

const oldBirds = () => new Map([["angrybirds-save-v1", JSON.stringify({ stars: [3, 2, 1], best: [5400, 4200, 2700] })]]);
test("old level stars are summed before manual upload, even on a cold start", async () => {
  for (const preload of [true, false]) {
    const data = oldBirds();
    const { page, store, sent, sync } = await open("angrybirds", data, { preload });
    if (preload) assert.equal(store.totalStars(), 6);
    await sync();
    assert.equal(sent[0]?.type, "sync", page.status);
    assert.equal(sent[0].scores[0].value, 6);
    assert.equal(page.best, "6 星");
    const next = await open("angrybirds", data);
    await next.sync();
    assert.deepEqual(next.sent.map(x => x.type), ["board"]);
  }
});

test("space stars update the existing classic best without replaying a level", async () => {
  const data = new Map([["angrybirds-save-v1", JSON.stringify({ stars: Array(40).fill(3) })]]);
  const classic = await open("angrybirds", data);
  await classic.sync();
  assert.equal(classic.sent[0].scores[0].value, 120);

  data.set("angrybirds-save-v1", JSON.stringify({ stars: Array(64).fill(3) }));
  const updated = await open("angrybirds", data, { preload: false, remoteBest: 120 });
  await updated.sync();
  const score = updated.sent[0].scores[0];
  assert.equal(score.board, "stars");
  assert.equal(score.value, 192);
  assert.equal(score.meta.restoreBest, true);
  assert.equal(updated.page.best, "192 星");
});

test("opening the bird board while the main page is reading its save completes", async () => {
  const { page, sent, sync } = await open("angrybirds", oldBirds(), { preload: "loading" });
  await sync();
  assert.equal(sent[0]?.scores[0].value, 6, page.status);
});

test("old watermelon best is queued even without playing a new game", async () => {
  const { sent, sync } = await open("watermelon", new Map([["watermelon_best_v1", "5210"]]));
  await sync();
  assert.equal(sent[0].scores[0].value, 5210);
});

test("old match results never count as solo snooker clearances", async () => {
  const games = ["pvp", "ai", "online"].map(mode => ({ mode, rules: "snooker", scores: [120, 10] }));
  const data = new Map([["billiard_records_v1", JSON.stringify(games)]]);
  const { page, sent, sync } = await open("billiard", data);
  await sync();
  assert.equal(sent.length, 0);
  assert.match(page.status, /单人斯诺克/);
});

for (const [game, board, score] of [["billiard", "snooker", 147], ["angrybirds", "stars", 192], ["watermelon", "classic", 8476]]) {
  test(`${game}: ap must not mask the actual product name`, async () => {
    const run = await open(game, new Map(), { model: "ap", product: "Xiaomi Smart Band 10", score });
    assert.equal(run.page.model, "Xiaomi Smart Band 10");
    await run.sync();
    assert.equal(run.sent[0].deviceModel, "Xiaomi Smart Band 10");
    assert.equal(run.sent[1].deviceModel, "Xiaomi Smart Band 10");
  });
  test(`${game}: restore an already synced local best after upgrading`, async () => {
    const data = new Map([["kovela-rank.v1.best", JSON.stringify({[board]: score})], ["kovela-rank.v1.queue", "[]"]]);
    const run = await open(game, data, {remoteBest: null});
    assert.equal(run.page.pending, 0);
    await run.sync();
    const submissions = run.sent.filter(m => m.type === "sync");
    assert.equal(submissions.length, 1, run.page.status);
    assert.equal(submissions[0].scores[0].value, score);
    assert.equal(submissions[0].scores[0].meta.restoreBest, true);
    assert.equal(run.page.rows[0].score, score);
    await run.sync();
    assert.equal(run.sent.filter(m => m.type === "sync").length, 1);
  });
  test(`${game}: new best survives failed sync, retry, restart and duplicate taps`, async () => {
    const data = game === "angrybirds" ? oldBirds() : new Map();
    const first = await open(game, data, { offline: true, score });
    await first.sync();
    assert.equal(first.page.pending, 1);
    const retry = await open(game, data);
    await retry.sync();
    assert.equal(retry.sent[0].game, "com.komoridev." + game);
    const [item] = retry.sent[0].scores;
    assert.equal(item.cid, first.sent[0].scores[0].cid);
    assert.equal(item.value, score);
    assert.equal(item.board, board);
    await retry.sync();
    assert.deepEqual(retry.sent.map(x => x.type), ["sync", "board", "board"]);
    assert.equal(retry.sent[1].board, board);
    assert.equal(retry.sent[0].deviceModel, "Band 10");
    assert.equal(retry.sent[1].deviceModel, "Band 10");
    assert.doesNotMatch(JSON.stringify(retry.sent), /NOT_FOR_UPLOAD|TestBrand/);
    assert.match(retry.page.heading, /同型号/);
    assert.equal(retry.page.rows[0].name, "星野");
    assert.equal(retry.page.rows[0].badge, 12);
    assert.match(retry.page.mine, /第 1 名/);
    assert.equal(retry.page.pending, 0);
    assert.match(retry.page.status, /云端已有/);
  });
  test(`${game}: browsing all models does not change the score's source`, async () => {
    const data = new Map();
    const run = await open(game, data, {score});
    await run.toggle();
    assert.equal(run.sent[0].deviceModel, undefined);
    await run.sync();
    assert.equal(run.sent[1].deviceModel, "Band 10");
    assert.equal(run.sent[2].deviceModel, undefined);
    assert.match(run.page.heading, /全部型号.*20/);
    await run.toggle();
    assert.match(run.page.heading, /同型号.*1/);
    const reopened = await open(game, data);
    assert.match(reopened.page.heading, /上次同型号.*1/);
    const switched = await open(game, data, {model: "Watch 5"});
    assert.equal(switched.page.rows.length, 0);
  });
  test(`${game}: an empty save never creates a score`, async () => {
    const { page, sent, sync } = await open(game, new Map());
    await sync();
    assert.equal(sent.length, 0);
    assert.equal(page.pending, 0);
    assert.match(page.status, /单人斯诺克|通关|结束一局/);
  });
}

test("firmware placeholders don't split boards or hide a usable model", async () => {
  for (const [info, expected] of [
    [{model: "ap", product: "Dev Product"}, ""],
    [{model: "DEV_Product", product: "Watch 6", deviceModel: "other"}, "Watch 6"],
    [{model: "ap", product: "dev-product", deviceModel: "Band 10"}, "Band 10"],
    [{model: "Band 9", product: "Band 10", deviceModel: "Band 11"}, "Band 9"],
    [{model: "ap", product: "Dev Product", miProductId: "miwear.watch.p65"}, "REDMI Watch 6"],
  ]) {
    const run = await open("watermelon", new Map(), {score: 6153, getInfo({success}) {
      success({miProductId: "987654321", miDeviceAlias: "Private", ...info});
    }});
    await run.sync();
    assert.equal(run.page.sameModel, !!expected);
    assert.equal(run.sent[0].deviceModel, expected || undefined);
    assert.doesNotMatch(JSON.stringify(run.sent), /987654321|Private|miwear\.watch|dev[ _-]product/i);
  }
});

test("a failed read retries once, and re-opening uses the successful session model", async () => {
  let calls = 0;
  const run = await open("watermelon", new Map(), {getInfo({success, fail}) {
    if (++calls === 1) return fail();
    success({model: calls === 2 ? "Band 10" : "unknown"});
  }});
  assert.equal(run.page.model, "Band 10");
  run.page.onHide();
  run.page.onShow();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(run.page.model, "Band 10");
  assert.equal(calls, 2);
});

test("unknown, missing and invalid models gracefully use the global board", async () => {
  for (const model of [null, "ap", "AP", "unknown", "未知设备", "N/A", "", "x".repeat(65), "a\\nb"]) {
    const run = await open("watermelon", new Map(), {model, score: 12});
    await run.sync();
    assert.ok(run.sent.every(message => !message.deviceModel));
    assert.match(run.page.heading, /全部型号/);
    assert.match(run.page.scopeAction, /未识别/);
  }
});

test("manual recovery checks the real model even on the global board and never overwrites a higher score", async () => {
  const data = new Map([["kovela-rank.v1.best", '{"classic":5210}']]);
  const run = await open("watermelon", data, {model:"ap", product:"Xiaomi Smart Band 9", remoteBest:8000});
  await run.toggle();
  await run.sync();
  assert.deepEqual(run.sent.map(m => [m.type, m.deviceModel]), [["board",undefined],["board","Xiaomi Smart Band 9"],["board",undefined]]);
  assert.equal(run.page.rows[0].score,8000);
  assert.match(run.page.heading, /全部型号/);
});

test("if a smaller game result is queued, upload that and then restore the higher local best", async () => {
  const data = new Map([["kovela-rank.v1.best", '{"classic":11879}']]);
  const run = await open("watermelon", data, {score:300,remoteBest:null});
  await run.sync();
  assert.deepEqual(run.sent.map(m => m.type),["sync","sync","board"]);
  assert.equal(run.sent[0].scores[0].value,300);
  assert.equal(run.sent[0].scores[0].meta,undefined);
  assert.equal(run.sent[1].scores[0].value,11879);
  assert.equal(run.sent[1].scores[0].meta.restoreBest,true);
});

test("failed restore retries reuse the same id and do not swallow a later game", async () => {
  const data = new Map([["kovela-rank.v1.best", '{"classic":11879}']]);
  const first = await open("watermelon", data, {remoteBest:null, offline:true});
  await first.sync();
  assert.equal(first.page.pending,1);
  const second = await open("watermelon", data, {score:300});
  await second.sync();
  const scores = second.sent[0].scores;
  assert.equal(scores.length,2);
  assert.equal(scores[0].cid,first.sent[1].scores[0].cid);
  assert.equal(scores[1].value,300);
  assert.equal(second.page.pending,0);
});

test("a failed refresh after upload keeps the saved score and cached board", async () => {
  const data = oldBirds();
  const first = await open("angrybirds", data);
  await first.sync();
  const second = await open("angrybirds", data, {score: 7, boardFailure: true});
  await second.sync();
  assert.equal(second.page.pending, 0);
  assert.equal(second.page.rows[0].name, "星野");
  assert.match(second.page.status, /已同步.*刷新失败/);
  assert.equal(second.page.busy, false);
});

test("leaving during refresh releases the connection, and rejected scores do not fetch a board", async () => {
  const held = await open("angrybirds", oldBirds(), {holdBoard: true, status: "duplicate"});
  await held.sync();
  held.page.onHide();
  assert.deepEqual(held.sent.map(x => x.type), ["sync", "board"]);
  assert.equal(held.connection.onmessage, null);
  assert.equal(held.page.pending, 0);
  for (const status of ["rejected", "retry"]) {
    const failed = await open("angrybirds", oldBirds(), {status});
    await failed.sync();
    assert.deepEqual(failed.sent.map(x => x.type), ["sync"]);
  }
});
