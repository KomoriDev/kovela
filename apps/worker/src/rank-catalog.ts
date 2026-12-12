import type { RankBoardConfig, RankGameConfig } from "@kovela/protocol";
import { HttpError } from "./http";

type Row = Omit<RankGameConfig, "enabled" | "boards"> & {
  enabled: number;
  boards: string;
};

function config(row: Row): RankGameConfig {
  return { ...row, enabled: !!row.enabled, boards: JSON.parse(row.boards) };
}

function published({ id, name, boards }: RankGameConfig) {
  return {
    id,
    name,
    boards: boards
      .filter((b) => b.enabled)
      .map(({ id, name, unit, min, max }) => ({
        id,
        name,
        unit,
        periods: ["all", "week", "day"],
        order: "desc",
        format: "integer",
        aggregate: "best",
        limits: { min, max },
      })),
  };
}
export type Game = ReturnType<typeof published>;

const select = "SELECT id, name, enabled, boards, revision FROM rank_games";

export async function rankGames(db: D1Database, packages?: string[]) {
  const stmt = packages
    ? db
        .prepare(
          `${select} WHERE enabled=1 AND id IN (SELECT value FROM json_each(?)) ORDER BY rowid`,
        )
        .bind(JSON.stringify(packages))
    : db.prepare(`${select} WHERE enabled=1 ORDER BY rowid`);
  const { results } = await stmt.all<Row>();
  return results.map((row) => published(config(row)));
}

export async function rankGame(db: D1Database, id: string) {
  const row = await db
    .prepare(`${select} WHERE id=? AND enabled=1`)
    .bind(id)
    .first<Row>();
  if (!row) throw new HttpError(404, "UNKNOWN_GAME", "该游戏未接入排行榜。");
  return published(config(row));
}

export async function adminRankGames(db: D1Database) {
  const { results } = await db.prepare(`${select} ORDER BY rowid`).all<Row>();
  return { games: results.map(config) };
}

function invalid(message: string): never {
  throw new HttpError(400, "INVALID_RANK_GAME", message);
}

function label(value: unknown, max: number, field: string) {
  if (
    typeof value !== "string" ||
    !value.trim() ||
    [...value.trim()].length > max ||
    /[\u0000-\u001f\u007f]/.test(value)
  )
    invalid(`${field}须为 1 至 ${max} 个可见字符。`);
  return value.trim();
}

function parseGame(input: Record<string, unknown>): RankGameConfig {
  const { id, enabled, revision } = input;
  if (
    typeof id !== "string" ||
    id.length > 128 ||
    !/^[a-zA-Z]\w*(?:\.\w+)+$/.test(id)
  )
    invalid("请填写与手环应用一致的包名，例如 com.example.game。");
  if (
    typeof enabled !== "boolean" ||
    typeof revision !== "number" ||
    !Number.isSafeInteger(revision) ||
    revision < 0
  )
    invalid("启用状态或配置版本不正确。");
  if (
    !Array.isArray(input.boards) ||
    !input.boards.length ||
    input.boards.length > 16
  )
    invalid("每款游戏须配置 1 至 16 个榜单。");
  const ids = new Set<string>();
  const boards = input.boards.map((item): RankBoardConfig => {
    if (!item || typeof item !== "object") invalid("榜单配置不正确。");
    const { id, enabled, min, max } = item;
    if (typeof id !== "string" || !/^[a-z0-9_-]{1,32}$/.test(id) || ids.has(id))
      invalid(
        "榜单 ID 须唯一，只能包含小写字母、数字、下划线或短横线，最多 32 位。",
      );
    ids.add(id);
    if (
      typeof enabled !== "boolean" ||
      !Number.isSafeInteger(min) ||
      !Number.isSafeInteger(max) ||
      min < 1 ||
      max < min
    )
      invalid(
        "请检查榜单开关和分数范围，最低分和最高分须为正整数，最低分不能大于最高分。",
      );
    return {
      id,
      name: label(item.name, 32, "榜单名称"),
      unit: label(item.unit, 8, "单位"),
      min,
      max,
      enabled,
    };
  });
  if (enabled && !boards.some((b) => b.enabled))
    invalid("请至少启用一个榜单，或停用整个游戏。");
  return {
    id,
    name: label(input.name, 32, "游戏名称"),
    enabled,
    boards,
    revision,
  };
}

function conflict(): never {
  throw new HttpError(
    409,
    "RANK_GAME_CONFLICT",
    "包名已存在或配置已被修改，请刷新后重试。",
  );
}

export async function saveRankGame(
  db: D1Database,
  input: Record<string, unknown>,
) {
  const { id, name, enabled, boards, revision } = parseGame(input);
  const values = [name, Number(enabled), JSON.stringify(boards), id];
  if (revision > 0) {
    const old = await db
      .prepare(`${select} WHERE id=? AND revision=?`)
      .bind(id, revision)
      .first<Row>();
    if (!old) conflict();
    if (
      config(old).boards.some((prev) => !boards.some((b) => b.id === prev.id))
    )
      invalid("已保存的榜单不能删除或修改 ID，请停用旧榜后新增榜单。");
  }
  // Compare-and-swap prevents stale admin tabs from replacing a newer board list.
  const row = await (
    revision === 0
      ? db
          .prepare(
            `INSERT INTO rank_games(name, enabled, boards, id) VALUES (?, ?, ?, ?)
        ON CONFLICT(id) DO NOTHING RETURNING *`,
          )
          .bind(...values)
      : db
          .prepare(
            `UPDATE rank_games SET name=?, enabled=?, boards=?, revision=revision+1
        WHERE id=? AND revision=? RETURNING *`,
          )
          .bind(...values, revision)
  ).first<Row>();
  if (!row) conflict();
  return config(row);
}
