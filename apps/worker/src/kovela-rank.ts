import type { MemberBadge } from "@kovela/protocol";
import { rankBadge, syncRankMembership } from "./sponsors";
import { digest, HttpError, randomToken } from "./http";
import { serveAvatar, updateAvatar } from "./rank-avatar";
import { rankGame, rankGames, type Game } from "./rank-catalog";
import { normalizeModel } from "../../../packages/kovela-rank/src/model.js";

export const rankPrefix = "/api/kovela-rank/v1";
const day = 86_400_000;

type Body = Record<string, unknown>;
type Player = { id: string; name: string; hidden: number; avatar_hash: string | null; badge?: MemberBadge | null };
type SignedIn = Player & { can_manage: number; banned_until: number };

function requireManager(player: SignedIn) {
  if (!player.can_manage)
    throw new HttpError(403, "MANAGEMENT_REQUIRED", "请使用原管理终端，或在排行榜设置中恢复管理凭据。");
}

function publicPlayer(player: Player, origin: string) {
  const { id, name, hidden, avatar_hash: hash } = player;
  const avatar = !hidden && hash
    ? { url: `${origin}${rankPrefix}/avatars/${hash}.jpg`, hash }
    : undefined;
  return { id, name, avatar, badge: hidden ? undefined : player.badge ?? undefined };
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
  await db.batch([
    db.prepare(
      `DELETE FROM rank_receipts WHERE seq IN
    (SELECT seq FROM rank_receipts WHERE received_at < ? ORDER BY received_at LIMIT 500)`,
    ).bind(Date.now() - 31 * day),
    db.prepare(`DELETE FROM rank_sessions WHERE rowid IN
      (SELECT rowid FROM rank_sessions WHERE expires_at<=? ORDER BY expires_at LIMIT 500)`).bind(Date.now()),
  ]);
}

// ?1 is always the account-scoped proof, never the public terminal id.
const manages = `(p.owner_hash=?1 OR EXISTS (
  SELECT 1 FROM rank_managers m WHERE m.player=p.id AND m.owner_hash=?1
))`;

async function session(db: D1Database, body: Body, origin: string) {
  const { profile, ownerKey, terminalId } = body;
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
    !/^[a-f0-9]{64}$/.test(ownerKey) ||
    (terminalId !== undefined && (typeof terminalId !== "string" || !/^[a-f0-9]{64}$/.test(terminalId)))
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
  // Account details are claimed, not authenticated. They identify a public
  // leaderboard slot only. Neither a host id nor a nickname grants management.
  const account = await digest(JSON.stringify(["kovela-rank/account/v1", profile.source, profile.id]));
  const owner = await digest(JSON.stringify([profile.source, profile.id, ownerKey]));
  // Include the owner proof so another installation cannot revoke a session by
  // guessing its public terminal id. Old clients use their original owner hash.
  const terminal = terminalId ? await digest(JSON.stringify([owner, terminalId])) : owner;
  const token = randomToken();
  const tokenHash = await digest(token);
  const expiresAt = Date.now() + 30 * day;
  // D1 serializes the claim and the session insert in a single transaction.
  // A second terminal may compete and see `me`, but cannot replace the first
  // terminal's name, avatar, privacy settings or private game progress.
  const results = await db.batch<SignedIn & { secondary: number; linked: number; badge_hidden: number }>([
    db.prepare(`UPDATE rank_players SET account_hash=? WHERE owner_hash=? AND account_hash IS NULL
        AND NOT EXISTS (SELECT 1 FROM rank_players WHERE account_hash=?)`)
      .bind(account, owner, account),
    db.prepare(`INSERT INTO rank_players(id,account_hash,owner_hash,name,token_hash,expires_at)
        VALUES(?,?,?,?,?,?) ON CONFLICT DO NOTHING`)
      .bind(crypto.randomUUID(), account, owner, name, tokenHash, expiresAt),
    db.prepare(`UPDATE rank_players AS p SET name=?2,token_hash=?3,expires_at=?4
        WHERE account_hash=?5 AND ${manages} AND token_hash<>?3`)
      .bind(owner, name, tokenHash, expiresAt, account),
    db.prepare(`INSERT INTO rank_sessions(player,terminal_hash,token_hash,expires_at,can_manage,owner_hash)
        SELECT id,?2,?3,?4,${manages},?1 FROM rank_players p WHERE account_hash=?5
        ON CONFLICT(player,terminal_hash) DO UPDATE SET token_hash=excluded.token_hash,
          expires_at=excluded.expires_at,can_manage=excluded.can_manage,owner_hash=excluded.owner_hash,
          pairing_hash=NULL,pairing_until=NULL`)
      .bind(owner, terminal, tokenHash, expiresAt, account),
    ...syncRankMembership(db, tokenHash, profile.afdianUserId),
    db.prepare(`SELECT id,name,hidden,badge_hidden,avatar_hash,${rankBadge} AS badge,${manages} AS can_manage,
        p.owner_hash<>?1 AS secondary, EXISTS(SELECT 1 FROM rank_memberships WHERE player=p.id) AS linked
        FROM rank_players p WHERE account_hash=?2`)
      .bind(owner, account),
  ]);
  const player = results.at(-1)!.results[0];
  if (!player) throw new HttpError(503, "SERVICE_UNAVAILABLE", "无法创建排行榜会话。");
  if (player.can_manage) await updateAvatar(db, player, tokenHash, profile.avatarJpeg);
  return {
    token, expiresAt, player: publicPlayer(player, origin), trust: "claimed",
    canManage: !!player.can_manage, paired: !!player.can_manage && !!player.secondary, hidden: !!player.hidden,
    badgeLinked: player.can_manage ? !!player.linked : undefined,
    badgeHidden: player.can_manage ? !!player.badge_hidden : undefined,
  };
}

async function tokenHash(request: Request) {
  const token = /^Bearer ([a-f0-9]{64})$/.exec(request.headers.get("Authorization") ?? "")?.[1];
  return token ? digest(token) : loginRequired();
}

async function authenticate(db: D1Database, request: Request, includeBadge = false) {
  const player = await db
    .prepare(
      `SELECT p.id,p.name,p.hidden,p.avatar_hash,p.banned_until,s.can_manage
       ${includeBadge ? `,${rankBadge} AS badge` : ""} FROM rank_sessions s
       JOIN rank_players p ON p.id=s.player WHERE s.token_hash=? AND s.expires_at>?`,
    )
    .bind(await tokenHash(request), Date.now())
    .first<SignedIn>();
  return player ?? loginRequired();
}

async function ownerProof({ source, id, ownerKey }: Body) {
  if (typeof source !== "string" || typeof id !== "string" ||
      typeof ownerKey !== "string" || !/^[a-f0-9]{64}$/.test(ownerKey)) bad();
  return digest(JSON.stringify([source, id, ownerKey]));
}

// A code locates an unprivileged session; it never authenticates a caller. The
// new device has to prove possession of its own key again after approval.
async function pairDevice(db: D1Database, request: Request, body: Body, headers: Headers) {
  const caller = await tokenHash(request);
  const now = Date.now();
  if (request.method === "POST") {
    const code = randomToken().slice(0, 10).toUpperCase();
    const result = await db.prepare(`UPDATE rank_sessions SET pairing_hash=?,pairing_until=?
      WHERE token_hash=? AND can_manage=0 AND expires_at>? AND owner_hash IS NOT NULL`)
      .bind(await digest(code), now + 300_000, caller, now).run();
    if (!result.meta.changes) loginRequired();
    return Response.json({ code }, { headers });
  }
  // A bearer session by itself must never be exchangeable for permanent authority.
  const proof = await ownerProof(body);
  const player = await db.prepare(`SELECT p.id FROM rank_players p JOIN rank_sessions s ON p.id=s.player
      WHERE p.owner_hash=? AND s.token_hash=? AND s.can_manage=1 AND s.expires_at>?
      AND (s.owner_hash IS NULL OR s.owner_hash=p.owner_hash)`).bind(proof, caller, now).first<{ id: string }>();
  if (!player) throw new HttpError(403, "PRIMARY_REQUIRED", "请在持有原始管理凭据的设备上操作。");
  if (request.method === "DELETE") {
    await db.batch([
      db.prepare("DELETE FROM rank_managers WHERE player=?").bind(player.id),
      db.prepare(`DELETE FROM rank_sessions WHERE player=? AND can_manage=1 AND owner_hash<>?`).bind(player.id, proof),
      db.prepare(`UPDATE rank_sessions SET pairing_hash=NULL,pairing_until=NULL WHERE player=? AND pairing_hash IS NOT NULL`).bind(player.id),
    ]);
  } else {
    if (typeof body.code !== "string" || !/^[A-F0-9]{10}$/.test(body.code)) bad();
    const lookup = await digest(body.code);
    const [grant] = await db.batch([
      db.prepare(`INSERT INTO rank_managers(player,owner_hash)
          SELECT player,owner_hash FROM rank_sessions WHERE player=? AND pairing_hash=? AND pairing_until>?
          AND expires_at>? AND can_manage=0 AND owner_hash IS NOT NULL
          ON CONFLICT DO NOTHING`).bind(player.id, lookup, now, now),
      db.prepare(`UPDATE rank_sessions SET pairing_hash=NULL,pairing_until=NULL
          WHERE player=? AND pairing_hash=?`).bind(player.id, lookup),
    ]);
    if (!grant.meta.changes) throw new HttpError(409, "INVALID_PAIRING", "配对码无效、已使用或已过期，请在新设备上重新生成。");
  }
  return new Response(null, { status: 204, headers });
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
  deviceModel: string,
) {
  const table = deviceModel ? "rank_model_bests" : "rank_bests";
  return db
    .prepare(
      `SELECT b.value, b.achieved_at AS achievedAt, CASE WHEN b.hidden=0 AND b.suppressed=0 THEN
    (SELECT 1+count(*) FROM ${table} r WHERE r.game=b.game AND r.board=b.board
      ${deviceModel ? "AND r.device_model=b.device_model" : ""}
      AND r.period=b.period AND r.bucket=b.bucket AND r.hidden=0 AND r.suppressed=0 AND r.value>=b.value
      AND (r.value>b.value OR r.seq<b.seq)) END AS rank
    FROM ${table} b WHERE b.player=? AND b.game=? AND b.board=? AND b.period=? AND b.bucket=?
      ${deviceModel ? "AND b.device_model=?" : ""}`,
    )
    .bind(player, game, board, period, bucket, ...(deviceModel ? [deviceModel] : []));
}

// Both leaderboards use the exact same receipt sequence and per-period winner.
// In particular, a duplicate must not enter a different model or a new bucket.
function writeBests(db: D1Database, byModel: boolean) {
  const table = byModel ? "rank_model_bests" : "rank_bests";
  const partition = byModel ? "board, model COLLATE NOCASE" : "board";
  return db.prepare(`WITH fresh AS (
    SELECT r.seq, json_extract(s.value,'$.board') AS board, json_extract(s.value,'$.value') AS score,
      json_extract(s.value,'$.at') AS at, json_extract(s.value,'$.deviceModel') AS model,
      json_extract(s.value,'$.restoreBest') AS historical, p.hidden
    FROM json_each(?) s CROSS JOIN rank_receipts r JOIN rank_players p ON p.id=r.player
    WHERE r.player=? AND r.game=? AND r.client_id=json_extract(s.value,'$.clientId') AND r.batch=?
  ), winners AS (
    SELECT fresh.*,t.key AS period,t.value AS bucket,
      row_number() OVER (PARTITION BY ${partition},t.key ORDER BY score DESC,seq) AS n
    FROM fresh CROSS JOIN json_each(?) t
    WHERE (t.key='all' OR historical=0) ${byModel ? "AND model<>''" : ""}
  )
  INSERT INTO ${table}(player,game,board,period,bucket,value,achieved_at,seq,hidden,device_model)
    SELECT ?,?,board,period,bucket,score,at,seq,hidden,model FROM winners WHERE n=1
    ON CONFLICT(player,game,board,period${byModel ? ",device_model" : ""})
    DO UPDATE SET bucket=excluded.bucket,value=excluded.value,achieved_at=excluded.achieved_at,
      seq=excluded.seq,device_model=excluded.device_model,suppressed=0
    WHERE excluded.bucket>${table}.bucket OR
      (excluded.bucket=${table}.bucket AND excluded.value>${table}.value)`);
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
    deviceModel: string;
    restoreBest: boolean;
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
    const deviceModel = normalizeModel(score.deviceModel);
    if (deviceModel === null) return reject("INVALID_DEVICE_MODEL");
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
      deviceModel,
      restoreBest: object(score.meta) && score.meta.restoreBest === true,
      at: achievedAt > now + 300000 ? now : achievedAt,
    });
    return { clientId, status: "pending" };
  });
  if (!valid.length) return { results };

  // In one D1 transaction, only receipts inserted by this batch can change the three bests.
  // A retry after midnight cannot accidentally re-enter yesterday's score into today's board.
  const batch = crypto.randomUUID();
  const payload = JSON.stringify(valid);
  // One personal-rank count per distinct (board, model) in the batch.
  const scopeKey = (s: (typeof valid)[number]) => `${s.board}/${s.deviceModel.toLowerCase()}`;
  const scopes = [...new Map(valid.map((s) => [scopeKey(s), s])).values()];
  const writes = [writeBests(db, false)];
  if (valid.some((s) => s.deviceModel)) writes.push(writeBests(db, true));
  // Only a fresh explicit restore may label a tied, unidentified all-time best.
  // Preserve the original receipt order and achievement time, even across devices.
  const repairs = valid.filter(s => s.restoreBest && s.deviceModel).map(s =>
    db.prepare(`UPDATE rank_bests SET device_model=?
      WHERE player=? AND game=? AND board=? AND period='all' AND value=? AND device_model=''
        AND EXISTS (SELECT 1 FROM rank_receipts
          WHERE player=? AND game=? AND client_id=? AND batch=?)`)
      .bind(s.deviceModel, player, game.id, s.board, s.value, player, game.id, s.clientId, batch),
  );
  const [receipts, ...responses] = await db.batch<Record<string, unknown>>([
    db
      .prepare(
        `INSERT INTO rank_receipts(player,game,client_id,batch,received_at)
      SELECT ?,?,json_extract(value,'$.clientId'),?,? FROM json_each(?) WHERE true
      ON CONFLICT(player,game,client_id) DO NOTHING RETURNING client_id`,
      )
      .bind(player, game.id, batch, now, payload),
    ...writes.map((stmt) =>
      stmt.bind(payload, player, game.id, batch, JSON.stringify(buckets(now)), player, game.id),
    ),
    ...repairs,
    ...scopes.map(({ board, deviceModel }) =>
      personalBest(db, player, game.id, board, "all", 0, deviceModel),
    ),
  ]);
  const bests = new Map(scopes.map((scope, i) => [scopeKey(scope), responses[writes.length + repairs.length + i].results[0]]));
  const accepted = new Set(receipts.results.map((row) => row.client_id));
  return {
    results: results.map((item) => {
      if (item.status !== "pending") return item;
      if (!accepted.has(item.clientId)) return { ...item, status: "duplicate" };
      const score = valid.find((s) => s.clientId === item.clientId)!;
      const mine = bests.get(scopeKey(score))!;
      return { ...item, status: "accepted", best: mine.value, rank: mine.rank };
    }),
  };
}

// Seek past the entire previous NOCASE group rather than scanning every player's
// row for DISTINCT. The first row is the highest public all-time score per model.
function modelDirectory(db: D1Database, game: string, board: string) {
  const visible = `game=? AND board=? AND period='all' AND bucket=0 AND hidden=0 AND suppressed=0`;
  const order = `ORDER BY device_model, value DESC, seq LIMIT 1`;
  return db.prepare(`WITH RECURSIVE models(name) AS (
    SELECT (SELECT device_model FROM rank_model_bests WHERE ${visible} ${order})
    UNION ALL
    SELECT (SELECT device_model FROM rank_model_bests WHERE ${visible} AND device_model>models.name ${order})
    FROM models WHERE name IS NOT NULL
  ) SELECT name AS deviceModel FROM models WHERE name IS NOT NULL`)
    .bind(game, board, game, board);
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
  const deviceModel = normalizeModel(query.get("deviceModel") ?? "", true);
  const includeModels = query.get("includeModels") === "1";
  if (
    deviceModel === null ||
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
    ? await personalBest(db, player, game.id, id, period, bucket, deviceModel).first<Mine>()
    : null;
  const me = mine?.rank ? mine : null;
  const offset = around
    ? Math.max(0, (me?.rank ?? 1) - 1 - Math.floor(limit / 2))
    : Number(query.get("cursor") ?? 0);
  if (!integer(offset) || offset < 0) bad();
  const table = deviceModel ? "rank_model_bests" : "rank_bests";
  const scope = "b.game=? AND b.board=? AND b.period=? AND b.bucket=? AND b.hidden=0 AND b.suppressed=0" +
    (deviceModel ? " AND b.device_model=?" : "");
  const params = [game.id, id, period, bucket, ...(deviceModel ? [deviceModel] : [])];
  const [count, page, models] = await db.batch<Player & { total: number; value: number; achievedAt: number; deviceModel: string }>([
    db
      .prepare(`SELECT count(*) AS total FROM ${table} b WHERE ${scope}`)
      .bind(...params),
    db
      .prepare(
        `SELECT p.id,CASE WHEN p.mask_name THEN '匿名玩家' ELSE p.name END AS name,p.hidden,
            ${rankBadge} AS badge,
            CASE WHEN p.mask_avatar=0 THEN p.avatar_hash END AS avatar_hash,b.value,b.achieved_at AS achievedAt,b.device_model AS deviceModel FROM ${table} b
      JOIN rank_players p ON p.id=b.player WHERE ${scope} ORDER BY b.value DESC,b.seq LIMIT ? OFFSET ?`,
      )
      .bind(...params, limit, offset),
    ...(includeModels ? [modelDirectory(db, game.id, id)] : []),
  ]);
  const total = Number(count.results[0].total);
  const entries = page.results.map((r, i) => ({
    rank: offset + i + 1,
    player: publicPlayer(r, url.origin),
    value: r.value,
    achievedAt: r.achievedAt,
    deviceModel: r.deviceModel,
    me: r.id === player,
  }));
  return {
    board,
    period,
    deviceModel,
    deviceModels: models?.results.map((row) => row.deviceModel),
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
    return json({ games: await rankGames(db, packages) });
  }
  if (method === "POST" && path === "/sessions")
    return json(await session(db, body, url.origin), 201);
  if (path === "/players/me/pairing" && (method === "POST" || method === "PUT" || method === "DELETE"))
    return pairDevice(db, request, body, headers);
  // Check a scoped backup before the plugin saves it. Verification alone must
  // not promote the current session, create a player, or change their profile.
  if (method === "POST" && path === "/players/me/verify-key") {
    const player = await authenticate(db, request);
    const proof = await ownerProof(body);
    const found = await db.prepare(`SELECT 1 FROM rank_players p WHERE p.id=?2 AND ${manages}`)
      .bind(proof, player.id).first();
    if (!found) throw new HttpError(403, "INVALID_BACKUP", "管理凭据不匹配。");
    return new Response(null, { status: 204, headers });
  }
  if (path === "/players/me") {
    const player = await authenticate(db, request);
    requireManager(player);
    if (method === "DELETE") {
      await db
        .prepare("DELETE FROM rank_players WHERE id=?")
        .bind(player.id)
        .run();
      return new Response(null, { status: 204, headers });
    } else if (method === "PATCH" && body.afdianUserId !== undefined) {
      await db.batch(syncRankMembership(db, await tokenHash(request), body.afdianUserId));
    } else if (method === "PATCH" && typeof body.badgeHidden === "boolean") {
      await db.prepare("UPDATE rank_players SET badge_hidden=? WHERE id=?")
        .bind(Number(body.badgeHidden), player.id).run();
    } else if (method === "PATCH") {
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
        db
          .prepare(
            "UPDATE rank_model_bests SET hidden=? WHERE player=? AND hidden<>?",
          )
          .bind(hidden, player.id, hidden),
      ]);
      player.hidden = hidden;
    } else if (method !== "GET") bad();
    const status = await db.prepare(`SELECT ${rankBadge} AS badge, p.badge_hidden,
      EXISTS(SELECT 1 FROM rank_memberships WHERE player=p.id) AS linked FROM rank_players p WHERE p.id=?`)
      .bind(player.id).first<{ badge: MemberBadge | null; linked: number; badge_hidden: number }>();
    if (!status) loginRequired();
    player.badge = status.badge;
    return json({ ...publicPlayer(player, url.origin), hidden: !!player.hidden,
      badgeLinked: !!status.linked, badgeHidden: !!status.badge_hidden });
  }
  const match = /^\/games\/([^/]+)(.*)$/.exec(path);
  if (match) {
    const game = await rankGame(db, match[1]);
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
      const player = await authenticate(db, request, true);
      if (player.banned_until > Date.now() / 1000)
        throw new HttpError(403, 'SCORES_BLOCKED', '该账号已暂停提交排行榜成绩。');
      // A hidden player's private best must not leak through a score receipt.
      if (player.hidden) requireManager(player);
      const receipt = await submit(db, player.id, game, body.scores);
      return json({ ...receipt, badge: player.hidden ? undefined : player.badge ?? undefined });
    }
    if ((method === "PUT" || method === "GET") && route === "/progress/me") {
      const player = await authenticate(db, request);
      requireManager(player);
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
