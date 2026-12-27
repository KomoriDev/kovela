import { test } from "node:test";
import assert from "node:assert/strict";
import { createKovelaRank, formatScore, interconnectTransport } from "../src/index.js";
import { fakeConnection, fakeFile, fakeStorage, wait } from "./fakes.js";

const GAME = "com.example.game";

function setup(reply, extra) {
  const storage = fakeStorage();
  const connection = fakeConnection(reply);
  const rank = createKovelaRank(
    Object.assign({ game: GAME, storage, connection, timeoutMs: 500 }, extra),
  );
  return { storage, connection, rank };
}

test("createKovelaRank 不碰互联通道", async () => {
  const { connection, rank } = setup();
  await rank.ready();
  await rank.submit("classic", 10);
  assert.equal(connection.sent.length, 0);
  assert.equal(connection.onmessage, null);
});

test("启动时的多个 storage 请求逐个执行", async () => {
  let active = 0;
  let peak = 0;
  const storage = fakeStorage();
  const get = storage.get;
  storage.get = (opts) => {
    peak = Math.max(peak, ++active);
    get({ ...opts, success(data) { active--; opts.success(data); } });
  };
  await createKovelaRank({ game: GAME, storage }).ready();
  assert.equal(peak, 1);
});

test("关闭后不因发送重试重新抢占互联回调", async () => {
  let attempts = 0;
  const original = () => {};
  const connection = { onmessage: original, send({ fail }) { attempts++; fail("offline", 202); } };
  const transport = interconnectTransport({connection});
  const sent = transport.send({});
  transport.close();
  await assert.rejects(sent, { code: "SEND_FAILED" });
  assert.equal(attempts, 1);
  assert.equal(connection.onmessage, original);
});

test("取消上传不会丢掉离线成绩，也不影响下一次记分", async () => {
  const { rank, connection } = setup();
  await rank.submit("classic", 10);
  const sync = rank.sync();
  await connection.firstMessage;
  assert.equal(connection.sent.length, 1);
  rank.cancelRequests();
  await assert.rejects(sync, { code: "CANCELLED" });
  assert.equal(rank.pending(), 1);
  assert.equal((await rank.submit("classic", 20)).best, 20);
  rank.dispose();
});

test("拒绝不合法的参数", async () => {
  assert.throws(() => createKovelaRank({ game: "bad", storage: fakeStorage() }), /包名/);
  const { rank } = setup();
  await assert.rejects(rank.submit("Classic!", 1), { code: "BAD_ARGUMENT" });
  await assert.rejects(rank.submit("classic", NaN), { code: "BAD_ARGUMENT" });
  await assert.rejects(rank.submit("classic", 1, { meta: { x: "a".repeat(200) } }), {
    code: "BAD_ARGUMENT",
  });
});

test("本地最好成绩与队列压缩", async () => {
  const { rank, storage } = setup(null, {
    boards: { speed: { order: "asc" }, total: { aggregate: "sum" } },
  });
  assert.equal((await rank.submit("classic", 100)).improved, true);
  assert.equal((await rank.submit("classic", 80)).improved, false);
  await rank.submit("classic", 120);
  await rank.submit("speed", 5000);
  await rank.submit("speed", 4000);
  await rank.submit("total", 3);
  await rank.submit("total", 4);
  assert.equal(rank.best("classic"), 120);
  assert.equal(rank.best("speed"), 4000);
  assert.equal(rank.best("total"), 7);
  // classic、speed 各保留一条最好成绩，total 两条都要传。
  assert.equal(rank.pending(), 4);
  await wait(10);
  const queue = JSON.parse(storage.data["kovela-rank.v1.queue"]);
  assert.deepEqual(
    queue.map((item) => [item.board, item.value]),
    [["classic", 120], ["speed", 4000], ["total", 3], ["total", 4]],
  );
});

test("重启后从存储恢复", async () => {
  const storage = fakeStorage();
  const first = createKovelaRank({ game: GAME, storage, connection: fakeConnection() });
  await first.submit("classic", 42);
  await first.saveProgress({ level: 3 });
  await wait(10);
  const second = createKovelaRank({ game: GAME, storage, connection: fakeConnection() });
  await second.ready();
  assert.equal(second.best("classic"), 42);
  assert.equal(second.pending(), 1);
  assert.deepEqual(second.progress(), { level: 3 });
});

test("sync 上传成绩并按结果出队", async () => {
  const { rank, connection } = setup((message) => {
    if (message.type !== "sync") return [];
    return [
      JSON.stringify({
        ar: 1,
        id: message.id,
        type: "sync-result",
        results: message.scores.map((score, index) =>
          index === 0
            ? { cid: score.cid, status: "accepted", best: score.value, rank: 3 }
            : index === 1
              ? { cid: score.cid, status: "rejected", reason: "OUT_OF_RANGE" }
              : { cid: score.cid, status: "retry" },
        ),
        player: { name: "Komorebi", avatar: "9f2c4e1a" },
      }),
    ];
  });
  await rank.submit("a", 1);
  await rank.submit("b", 2);
  await rank.submit("c", 3);
  const rejected = [];
  rank.on("rejected", (item) => rejected.push(item));
  const report = await rank.sync();
  assert.equal(report.accepted, 1);
  assert.equal(report.rejected.length, 1);
  assert.equal(rejected[0].reason, "OUT_OF_RANGE");
  assert.equal(report.remaining, 1);
  assert.deepEqual(report.boards.a, { best: 1, rank: 3 });
  assert.equal(report.player.name, "Komorebi");
  // 同一次 sync 里不会重发已经回过 retry 的成绩。
  assert.equal(connection.sent.length, 1);
  const message = connection.sent[0];
  assert.equal(message.ar, 1);
  assert.equal(message.game, GAME);
  assert.equal(message.type, "sync");
});

test("按榜同步只处理指定榜的批次、重试和剩余数，默认仍可同步全部", async () => {
  const { rank, connection } = setup((message) => [{
    ar: 1, id: message.id, type: "sync-result",
    results: message.scores.map((s) => ({ cid: s.cid, status: s.value === 2 ? "retry" : "accepted" })),
  }], { batchSize: 1 });
  await rank.submit("classic", 10);
  await rank.submit("volley", 2);
  await rank.submit("volley", 9, { meta: { restoreBest: true } });
  assert.equal(rank.pending("volley"), 2);
  const upload = rank.sync({ board: "volley" });
  await assert.rejects(rank.sync({ board: "classic" }), { code: "SYNC_BUSY" });
  assert.equal((await upload).remaining, 1);
  assert.deepEqual(connection.sent.map((m) => m.scores[0].board), ["volley", "volley"]);
  assert.equal(rank.pending("classic"), 1);
  assert.equal(rank.pending(), 2);
  assert.equal((await rank.sync({ board: "classic" })).remaining, 0);
  assert.equal(rank.pending("volley"), 1);
  await rank.sync();
  assert.equal(connection.sent.at(-1).scores[0].value, 2);
});

test("同时调用 sync 只发一次", async () => {
  const { rank, connection } = setup((message) => [
    { ar: 1, id: message.id, type: "sync-result", results: message.scores.map((s) => ({ cid: s.cid, status: "accepted" })) },
  ]);
  await rank.submit("a", 1);
  const [one, two] = await Promise.all([rank.sync(), rank.sync()]);
  assert.equal(one, two);
  assert.equal(connection.sent.length, 1);
});

test("批量上限 8 条，分多轮上传", async () => {
  const { rank, connection } = setup(
    (message) => [
      { ar: 1, id: message.id, type: "sync-result", results: message.scores.map((s) => ({ cid: s.cid, status: "accepted" })) },
    ],
    { boards: { total: { aggregate: "sum" } } },
  );
  for (let i = 0; i < 20; i += 1) await rank.submit("total", i);
  const report = await rank.sync();
  assert.equal(report.accepted, 20);
  assert.deepEqual(
    connection.sent.map((message) => message.scores.length),
    [8, 8, 4],
  );
});

test("服务端错误码原样抛给游戏", async () => {
  const { rank } = setup((message) => [
    { ar: 1, id: message.id, type: "error", code: "NOT_SIGNED_IN", message: "请在 AstroBox 中登录账号" },
  ]);
  await rank.submit("a", 1);
  await assert.rejects(rank.sync(), { code: "NOT_SIGNED_IN", message: "请在 AstroBox 中登录账号" });
  assert.equal(rank.pending(), 1);
});

test("没有回复时超时，wait 消息会延长等待", async () => {
  const { rank } = setup(() => []);
  await rank.submit("a", 1);
  await assert.rejects(rank.sync(), { code: "TIMEOUT" });

  let id = "";
  const { rank: patient, connection } = setup((message) => {
    id = message.id;
    return [{ ar: 1, id: message.id, type: "wait", reason: "AUTHORIZING" }];
  });
  await patient.submit("a", 1);
  const syncing = patient.sync();
  await wait(700); // 超过 timeoutMs（500），但 wait 已经把期限延后
  connection.onmessage({
    data: { ar: 1, id, type: "sync-result", results: [] },
  });
  const report = await syncing;
  assert.equal(report.remaining, 1);
});

test("固件包了一层 payloadText 也能解出来", async () => {
  const { rank, connection } = setup(() => []);
  const hello = rank.hello();
  const { id } = await connection.firstMessage;
  connection.onmessage({
    data: {
      payloadText: JSON.stringify({ ar: 1, id, type: "welcome", ready: false, code: "CONSENT_REQUIRED" }),
    },
  });
  const result = await hello;
  assert.equal(result.ready, false);
  assert.equal(result.code, "CONSENT_REQUIRED");
});

test("不认识的消息交给原来的 onmessage", async () => {
  const connection = fakeConnection(() => []);
  const others = [];
  connection.onmessage = (event) => others.push(event.data);
  const rank = createKovelaRank({ game: GAME, storage: fakeStorage(), connection, timeoutMs: 200 });
  const hello = rank.hello().catch(() => {});
  await connection.firstMessage;
  connection.onmessage({ data: '{"v":1,"type":"install-license"}' });
  connection.onmessage({ data: { ar: 1, id: "zzzzzzzzzz", type: "welcome" } });
  assert.deepEqual(others, ['{"v":1,"type":"install-license"}']);
  await hello;
  rank.dispose();
  assert.notEqual(connection.onmessage, null);
  connection.onmessage({ data: "x" });
  assert.equal(others.at(-1), "x");
});

test("进度：保存、冲突合并后重新上传", async () => {
  let round = 0;
  const { rank, connection } = setup((message) => {
    round += 1;
    if (round === 1) {
      return [
        {
          ar: 1,
          id: message.id,
          type: "sync-result",
          results: [],
          progress: { status: "conflict", rev: 5, data: { level: 9, coins: 100 }, at: 1 },
        },
      ];
    }
    return [{ ar: 1, id: message.id, type: "sync-result", results: [], progress: { status: "saved", rev: 6 } }];
  }, {
    resolveProgress: (local, remote) => ({ level: Math.max(local.data.level, remote.data.level), coins: remote.data.coins }),
  });
  await rank.saveProgress({ level: 12 });
  const report = await rank.sync();
  assert.equal(report.progress, "saved");
  assert.deepEqual(rank.progress(), { level: 12, coins: 100 });
  assert.equal(connection.sent[0].progress.base, 0);
  assert.equal(connection.sent[1].progress.base, 5);
  assert.deepEqual(connection.sent[1].progress.data, { level: 12, coins: 100 });
});

test("进度：没有本地修改时直接采用服务端版本", async () => {
  const { rank } = setup(
    (message) => [
      {
        ar: 1,
        id: message.id,
        type: "sync-result",
        results: [],
        progress: { status: "updated", rev: 2, data: { level: 7 }, at: 5 },
      },
    ],
    { progress: true },
  );
  const seen = [];
  rank.on("progress", (data) => seen.push(data));
  await rank.sync();
  assert.deepEqual(rank.progress(), { level: 7 });
  assert.deepEqual(seen, [{ level: 7 }]);
});

test("同型号榜不复用全榜或其他型号的缓存，旧插件回包不会标为同型号", async () => {
  const { rank } = setup((message) => [{
    ar: 1, id: message.id, type: "board-result", entries: [],
    deviceModel: message.deviceModel === "旧插件" ? undefined : message.deviceModel,
    total: message.deviceModel ? 7 : 18,
  }]);
  await rank.leaderboard("classic");
  await rank.leaderboard("classic", {deviceModel: "Band 10"});
  assert.equal((await rank.cachedLeaderboard("classic")).total, 18);
  assert.equal((await rank.cachedLeaderboard("classic", "all", "band 10")).total, 7);
  assert.equal(await rank.cachedLeaderboard("classic", "all", "Band 9"), null);
  await assert.rejects(rank.leaderboard("classic", {deviceModel: "旧插件"}), {code: "MODEL_UNSUPPORTED"});
  assert.equal((await rank.cachedLeaderboard("classic", "all", "Band 10")).total, 7);
});

test("只更换徽章也刷新本人资料，旧插件不带徽章时清除缓存", async () => {
  let badge = 2;
  const { rank } = setup(message => [{
    ar: 1, id: message.id, type: "welcome", ready: true, player: { name: "玩家", badge },
  }]);
  const changes = [];
  rank.on("player", player => changes.push(player.badge));
  await rank.hello();
  badge = 12;
  await rank.hello();
  badge = undefined;
  await rank.hello();
  assert.deepEqual(changes, [2, 12, undefined]);
});

test("排行榜与头像分片", { timeout: 5000 }, async () => {
  // 一个最小的合法 PNG 头部 + 填充。
  const png = Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), Buffer.alloc(40, 7)]);
  const base64 = png.toString("base64");
  const half = Math.ceil(base64.length / 2);
  const file = fakeFile();
  const { rank, connection } = setup(
    (message) => [
      {
        ar: 1,
        id: message.id,
        type: "board-result",
        board: "classic",
        total: 2,
        entries: [
          { r: 1, n: "西瓜大王", s: 98120, a: "03bd77e0", b: 6 },
          { r: 2, n: "Komorebi", s: 87400, a: "", me: 1, b: 13 },
        ],
        me: { r: 2, s: 87400 },
        avatars: 1,
      },
      // 乱序到达
      { ar: 1, id: message.id, type: "avatar", h: "03bd77e0", i: 1, c: 2, d: base64.slice(half) },
      { ar: 1, id: message.id, type: "avatar", h: "03bd77e0", i: 0, c: 2, d: base64.slice(0, half) },
    ],
    { file },
  );
  const updates = [];
  const update = Promise.withResolvers();
  const board = await rank.leaderboard("classic", { limit: 5, onUpdate(next) {
    updates.push(next);
    update.resolve();
  } });
  assert.equal(board.entries.length, 2);
  assert.equal(board.entries[0].avatar, "");
  assert.equal(board.entries[1].me, true);
  assert.deepEqual(board.entries.map(row => row.badge), [6, undefined]);
  assert.deepEqual(board.me, { rank: 2, score: 87400 });
  assert.equal(connection.sent[0].limit, 5);
  assert.deepEqual(connection.sent[0].have, []);
  await update.promise;
  assert.equal(updates.length, 1);
  assert.equal(updates[0].entries[0].avatar, "internal://files/kovela-rank/avatars/03bd77e0.png");
  assert.deepEqual(Buffer.from(file.files["internal://files/kovela-rank/avatars/03bd77e0.png"]), png);

  const cached = await rank.cachedLeaderboard("classic");
  assert.equal(cached.entries[0].avatar, "internal://files/kovela-rank/avatars/03bd77e0.png");
  assert.equal(cached.entries[0].badge, 6);
  await rank.leaderboard("classic");
  assert.deepEqual(connection.sent[1].have, ["03bd77e0"]);
});

test("不是 PNG 的头像被丢弃", async () => {
  const file = fakeFile();
  const { rank, connection } = setup(() => [], { file });
  await rank.ready();
  connection.onmessage = connection.onmessage || (() => {});
  rank.handle({ data: { ar: 1, id: "abcdefgh12", type: "avatar", h: "deadbeef", i: 0, c: 1, d: "aGVsbG8=" } });
  await wait(10);
  assert.deepEqual(Object.keys(file.files), []);
});

test("formatScore", () => {
  assert.equal(formatScore(87400), "87,400");
  assert.equal(formatScore(-1234567), "-1,234,567");
  assert.equal(formatScore(83456, "duration_ms"), "1:23.45");
  assert.equal(formatScore(3723000, "duration_ms"), "1:02:03.00");
  assert.equal(formatScore(3.14159, "decimal"), "3.14");
  assert.equal(formatScore(12, "integer", "分"), "12分");
});
