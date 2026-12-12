import { digest, HttpError, randomToken } from "./http";
import { serveAvatar, updateAvatar } from "./rank-avatar";

export const rankPrefix = "/api/kovela-rank/v1";
const day = 86_400_000;
const periods = ["all", "week", "day"];
const board = (id: string, name: string, unit: string, max: number) => ({
  id,
  name,
  unit,
  periods,
  order: "desc",
  format: "integer",
  aggregate: "best",
  limits: { min: 1, max },
});
const games = [
  {
    id: "com.komoridev.billiard",
    name: "口袋台球",
    boards: [board("snooker", "单人斯诺克清台", "分", 147)],
  },
  {
    id: "com.komoridev.angrybirds",
    name: "愤怒的小鸟",
    boards: [board("stars", "总星数", "星", 120)],
  },
  {
    id: "com.komoridev.watermelon",
    name: "合成大西瓜",
    boards: [board("classic", "单局最高分", "分", 9999999)],
  },
];
type Game = (typeof games)[number];
type Body = Record<string, unknown>;
type Player = { id: string; name: string; hidden: number; avatar_hash: string | null };

function publicPlayer(player: Player, origin: string) {
  const { id, name, hidden, avatar_hash: hash } = player;
  const avatar = !hidden && hash
    ? { url: `${origin}${rankPrefix}/avatars/${hash}.jpg`, hash }
    : undefined;
  return { id, name, avatar };
}
const object = (v: unknown): v is Body =>
  !!v && typeof v === "object" && !Array.isArray(v);
const integer = (v: unknown): v is number => Number.isSafeInteger(v);
function bad(): never {
  throw new HttpError(400, "BAD_REQUEST", "排行榜请求格式不正确。");
}
function loginRequired(): never {
  throw new HttpError(401, "UNAUTHENTICATED", "请在排行榜插件中重新登录。");
}

// The watch may be offline. Only server receipt time decides the Shanghai day/week.
export function buckets(ms: number) {
  const today = Math.floor((ms + 8 * 3600000) / day);
  return { all: 0, day: today, week: Math.floor((today + 3) / 7) };
}

export async function pruneRank(db: D1Database) {
  await db
    .prepare(
      `DELETE FROM rank_receipts WHERE seq IN
    (SELECT seq FROM rank_receipts WHERE received_at < ? ORDER BY received_at LIMIT 500)`,
    )
    .bind(Date.now() - 31 * day)
    .run();
}

async function session(db: D1Database, body: Body, origin: string) {
  const { profile, ownerKey } = body;
  if (
    !object(profile) ||
    typeof profile.name !== "string" ||
    typeof profile.id !== "string" ||
    !profile.id.trim() ||
    profile.id.length > 128 ||
    typeof profile.source !== "string" ||
    !profile.source.trim() ||
    profile.source.length > 64 ||
    typeof ownerKey !== "string" ||
    !/^[a-f0-9]{64}$/.test(ownerKey)
  )
    bad();
  const name = Array.from(
    profile.name
      .replace(/[\u0000-\u001f\u007f\u202a-\u202e\u2066-\u2069]/g, " ")
      .trim(),
  )
    .slice(0, 16)
    .join("");
  if (!name) bad();
  // AstroBox provides no signed proof. A public account id alone must never grant write access.
  const owner = await digest(
    JSON.stringify([profile.source, profile.id, ownerKey]),
  );
  const token = randomToken();
  const tokenHash = await digest(token);
  const expiresAt = Date.now() + 30 * day;
  const player = await db
    .prepare(
      `INSERT INTO rank_players(id,owner_hash,name,token_hash,expires_at)
    VALUES(?,?,?,?,?) ON CONFLICT(owner_hash) DO UPDATE SET name=excluded.name,
    token_hash=excluded.token_hash, expires_at=excluded.expires_at RETURNING id,name,hidden,avatar_hash`,
    )
    .bind(crypto.randomUUID(), owner, name, tokenHash, expiresAt)
    .first<Player>();
  if (!player) throw new HttpError(503, "SERVICE_UNAVAILABLE", "无法创建排行榜会话。");
  await updateAvatar(db, player, tokenHash, profile.avatarJpeg);
  return { token, expiresAt, player: publicPlayer(player, origin), trust: "claimed" };
}

async function authenticate(db: D1Database, request: Request) {
  const token = /^Bearer ([a-f0-9]{64})$/.exec(
    request.headers.get("Authorization") ?? "",
  )?.[1];
  if (!token) loginRequired();
  const player = await db
    .prepare(
      "SELECT id,name,hidden,avatar_hash FROM rank_players WHERE token_hash=? AND expires_at>?",
    )
    .bind(await digest(token), Date.now())
    .first<Player>();
  return player ?? loginRequired();
}

async function progress(
  db: D1Database,
  player: string,
  game: string,
  body: Body | null,
  headers: Headers,
) {
  if (body) {
    const { baseRev, data, updatedAt } = body;
    if (
      !integer(baseRev) ||
      baseRev < 0 ||
      !integer(updatedAt) ||
      updatedAt < 0 ||
      !object(data)
    )
      bad();
    const json = JSON.stringify(data);
    if (new TextEncoder().encode(json).length > 2048)
      throw new HttpError(413, "TOO_LARGE", "游戏进度超过 2 KiB。");
    const saved =
      baseRev === 0
        ? await db
            .prepare(
              `INSERT INTO rank_progress(player,game,rev,data,updated_at) VALUES(?,?,1,?,?)
          ON CONFLICT(player,game) DO NOTHING RETURNING rev`,
            )
            .bind(player, game, json, updatedAt)
            .first()
        : await db
            .prepare(
              `UPDATE rank_progress SET rev=rev+1,data=?,updated_at=?
          WHERE player=? AND game=? AND rev=? RETURNING rev`,
            )
            .bind(json, updatedAt, player, game, baseRev)
            .first();
    if (saved) return Response.json(saved, { headers });
  }
  const row = await db
    .prepare(
      "SELECT rev,data,updated_at AS updatedAt FROM rank_progress WHERE player=? AND game=?",
    )
    .bind(player, game)
    .first<{ rev: number; data: string; updatedAt: number }>();
  const current = row
    ? { ...row, data: JSON.parse(row.data) }
    : { rev: 0, data: null, updatedAt: 0 };
  return body
    ? Response.json(
        { ...current, error: { code: "CONFLICT", message: "进度已更新。" } },
        { headers, status: 409 },
      )
    : Response.json(current, { headers });
}

type Mine = { value: number; achievedAt: number; rank: number | null };
function personalBest(
  db: D1Database,
  player: string,
  game: string,
  board: string,
  period: string,
  bucket: number,
) {
  return db
    .prepare(
      `SELECT b.value, b.achieved_at AS achievedAt, CASE WHEN b.hidden=0 THEN
    (SELECT 1+count(*) FROM rank_bests r WHERE r.game=b.game AND r.board=b.board
      AND r.period=b.period AND r.bucket=b.bucket AND r.hidden=0 AND r.value>=b.value
      AND (r.value>b.value OR r.seq<b.seq)) END AS rank
    FROM rank_bests b WHERE b.player=? AND b.game=? AND b.board=? AND b.period=? AND b.bucket=?`,
    )
    .bind(player, game, board, period, bucket);
}

async function submit(
  db: D1Database,
  player: string,
  game: Game,
  scores: unknown,
) {
  if (!Array.isArray(scores) || !scores.length || scores.length > 20) bad();
  const now = Date.now();
  const seen = new Set<string>();
  const valid: {
    clientId: string;
    board: string;
    value: number;
    at: number;
  }[] = [];
  const results = scores.map((score: unknown) => {
    if (
      !object(score) ||
      typeof score.clientId !== "string" ||
      !/^[\w-]{16,40}$/.test(score.clientId)
    )
      bad();
    const { clientId, board, value, achievedAt } = score;
    const reject = (reason: string) => ({
      clientId,
      status: "rejected",
      reason,
    });
    const def = game.boards.find((b) => b.id === board);
    if (!def) return reject("UNKNOWN_BOARD");
    if (!integer(value) || !integer(achievedAt)) return reject("INVALID_VALUE");
    if (
      value < def.limits.min ||
      value > def.limits.max ||
      achievedAt < now - 30 * day
    )
      return reject("OUT_OF_RANGE");
    if (seen.has(clientId)) return { clientId, status: "duplicate" };
    seen.add(clientId);
    valid.push({
      clientId,
      board: def.id,
      value,
      at: achievedAt > now + 300000 ? now : achievedAt,
    });
    return { clientId, status: "pending" };
  });
  if (!valid.length) return { results };

  // In one D1 transaction, only receipts inserted by this batch can change the three bests.
  // A retry after midnight cannot accidentally re-enter yesterday's score into today's board.
  const batch = crypto.randomUUID();
  const payload = JSON.stringify(valid);
  const boards = [...new Set(valid.map((s) => s.board))];
  const [receipts, , ...bests] = await db.batch<Record<string, unknown>>([
    db
      .prepare(
        `INSERT INTO rank_receipts(player,game,client_id,batch,received_at)
      SELECT ?,?,json_extract(value,'$.clientId'),?,? FROM json_each(?) WHERE true
      ON CONFLICT(player,game,client_id) DO NOTHING RETURNING client_id`,
      )
      .bind(player, game.id, batch, now, payload),
    db
      .prepare(
        `WITH fresh AS (
      SELECT r.seq, json_extract(s.value,'$.board') AS board, json_extract(s.value,'$.value') AS score,
        json_extract(s.value,'$.at') AS at, p.hidden
      FROM json_each(?) s CROSS JOIN rank_receipts r JOIN rank_players p ON p.id=r.player
      WHERE r.player=? AND r.game=? AND r.client_id=json_extract(s.value,'$.clientId') AND r.batch=?
    ), winners AS (SELECT *,row_number() OVER (PARTITION BY board ORDER BY score DESC,seq) AS n FROM fresh)
    INSERT INTO rank_bests(player,game,board,period,bucket,value,achieved_at,seq,hidden)
      SELECT ?,?,w.board,t.key,t.value,w.score,w.at,w.seq,w.hidden FROM winners w CROSS JOIN json_each(?) t WHERE n=1
      ON CONFLICT(player,game,board,period) DO UPDATE SET bucket=excluded.bucket,
        value=excluded.value, achieved_at=excluded.achieved_at,seq=excluded.seq
      WHERE excluded.bucket>rank_bests.bucket OR
        (excluded.bucket=rank_bests.bucket AND excluded.value>rank_bests.value)`,
      )
      .bind(
        payload,
        player,
        game.id,
        batch,
        player,
        game.id,
        JSON.stringify(buckets(now)),
      ),
    ...boards.map((board) =>
      personalBest(db, player, game.id, board, "all", 0),
    ),
  ]);
  const accepted = new Set(receipts.results.map((row) => row.client_id));
  return {
    results: results.map((item) => {
      if (item.status !== "pending") return item;
      if (!accepted.has(item.clientId)) return { ...item, status: "duplicate" };
      const score = valid.find((s) => s.clientId === item.clientId)!;
      const mine = bests[boards.indexOf(score.board)].results[0];
      return { ...item, status: "accepted", best: mine.value, rank: mine.rank };
    }),
  };
}

async function entries(
  db: D1Database,
  player: string | undefined,
  game: Game,
  id: string,
  url: URL,
) {
  const query = url.searchParams;
  const board = game.boards.find((b) => b.id === id);
  if (!board) throw new HttpError(404, "UNKNOWN_BOARD", "该排行榜不存在。");
  const period = query.get("period") ?? "all";
  const limit = Number(query.get("limit") ?? 20);
  const around = query.get("around") === "true";
  if (
    !board.periods.includes(period) ||
    !integer(limit) ||
    limit < 1 ||
    limit > 100
  )
    bad();
  if (around && !player) loginRequired();
  const bucket = buckets(Date.now())[
    period as keyof ReturnType<typeof buckets>
  ];
  const mine = player
    ? await personalBest(db, player, game.id, id, period, bucket).first<Mine>()
    : null;
  const me = mine?.rank ? mine : null;
  const offset = around
    ? Math.max(0, (me?.rank ?? 1) - 1 - Math.floor(limit / 2))
    : Number(query.get("cursor") ?? 0);
  if (!integer(offset) || offset < 0) bad();
  const scope =
    "b.game=? AND b.board=? AND b.period=? AND b.bucket=? AND b.hidden=0";
  const params = [game.id, id, period, bucket];
  const [count, page] = await db.batch<Player & { total: number; value: number; achievedAt: number }>([
    db
      .prepare(`SELECT count(*) AS total FROM rank_bests b WHERE ${scope}`)
      .bind(...params),
    db
      .prepare(
        `SELECT p.id,p.name,p.hidden,p.avatar_hash,b.value,b.achieved_at AS achievedAt FROM rank_bests b
      JOIN rank_players p ON p.id=b.player WHERE ${scope} ORDER BY b.value DESC,b.seq LIMIT ? OFFSET ?`,
      )
      .bind(...params, limit, offset),
  ]);
  const total = Number(count.results[0].total);
  const entries = page.results.map((r, i) => ({
    rank: offset + i + 1,
    player: publicPlayer(r, url.origin),
    value: r.value,
    achievedAt: r.achievedAt,
    me: r.id === player,
  }));
  return {
    board,
    period,
    total,
    entries,
    me,
    nextCursor: offset + limit < total ? String(offset + limit) : null,
  };
}

export async function rankRequest(
  request: Request,
  url: URL,
  db: D1Database,
  headers: Headers,
  body: Body,
) {
  const { method } = request;
  const path = url.pathname.slice(rankPrefix.length);
  const json = (data: unknown, status = 200) =>
    Response.json(data, { headers, status });
  const image = /^\/avatars\/([a-f0-9]{64})\.jpg$/.exec(path);
  if (method === "GET" && image) return serveAvatar(db, image[1], headers);
  if (method === "GET" && path === "/games") {
    const packages = url.searchParams.get("packages")?.split(",").slice(0, 50);
    return json({
      games: packages ? games.filter((g) => packages.includes(g.id)) : games,
    });
  }
  if (method === "POST" && path === "/sessions")
    return json(await session(db, body, url.origin), 201);
  if (path === "/players/me") {
    const player = await authenticate(db, request);
    if (method === "GET") return json({ ...publicPlayer(player, url.origin), hidden: !!player.hidden });
    if (method === "DELETE") {
      await db
        .prepare("DELETE FROM rank_players WHERE id=?")
        .bind(player.id)
        .run();
      return new Response(null, { status: 204, headers });
    }
    if (method === "PATCH") {
      if (typeof body.hidden !== "boolean") bad();
      const hidden = Number(body.hidden);
      await db.batch([
        db
          .prepare("UPDATE rank_players SET hidden=? WHERE id=?")
          .bind(hidden, player.id),
        db
          .prepare(
            "UPDATE rank_bests SET hidden=? WHERE player=? AND hidden<>?",
          )
          .bind(hidden, player.id, hidden),
      ]);
      return json({ ...publicPlayer({ ...player, hidden }, url.origin), hidden: body.hidden });
    }
  }
  const match = /^\/games\/([^/]+)(.*)$/.exec(path);
  if (match) {
    const game = games.find((g) => g.id === match[1]);
    if (!game) throw new HttpError(404, "UNKNOWN_GAME", "该游戏未接入排行榜。");
    const route = match[2];
    if (method === "GET" && !route) return json(game);
    const listing = /^\/boards\/([^/]+)\/entries$/.exec(route);
    if (method === "GET" && listing) {
      const player = request.headers.has("Authorization")
        ? await authenticate(db, request)
        : null;
      return json(
        await entries(db, player?.id, game, listing[1], url),
      );
    }
    if (method === "POST" && route === "/scores:batch") {
      const player = await authenticate(db, request);
      return json(await submit(db, player.id, game, body.scores));
    }
    if ((method === "PUT" || method === "GET") && route === "/progress/me") {
      const player = await authenticate(db, request);
      return progress(
        db,
        player.id,
        game.id,
        method === "PUT" ? body : null,
        headers,
      );
    }
  }
  throw new HttpError(404, "NOT_FOUND", "排行榜接口不存在。");
}
