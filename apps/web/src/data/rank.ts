import type { MemberBadge } from "@kovela/protocol";
import { games, type Game } from "./games";

const api = "/api/kovela-rank/v1";
export const periods = { all: "总榜", week: "周榜", day: "日榜" };
export type Period = keyof typeof periods;
export const deviceScope = (model: string) => model || "全部型号";
export const sourceModel = (entry: Entry) => entry.deviceModel || "型号未知";
export interface Board {
  id: string;
  name: string;
  unit: string;
  periods: Period[];
}
export type RankedGame = Pick<Game, "id" | "productId" | "name" | "logo" | "tint"> & {
  cover?: string;
  board: Board;
  multiple: boolean;
};
export interface Entry {
  rank: number;
  player: {
    id: string;
    name: string;
    avatar?: { url: string; hash: string } | null;
    badge?: MemberBadge;
  };
  value: number;
  achievedAt: number;
  deviceModel?: string;
}
export interface Ranking {
  entries: Entry[];
  total: number;
  nextCursor: string | null;
  deviceModel?: string;
  deviceModels?: string[];
}
export interface Poster {
  game: RankedGame;
  period: Period;
  deviceModel: string;
  entries: Entry[];
  personal: boolean;
  date: string;
}

// The production avatar URL may have a different origin from the dev proxy.
// Never send the browser to a host supplied by a player.
export function avatarPath(player: Entry["player"]) {
  const hash = player.avatar?.hash;
  return hash && /^[a-f\d]{64}$/i.test(hash)
    ? `${api}/avatars/${hash}.jpg`
    : undefined;
}
export const initial = (name: string) =>
  Array.from(name.trim())[0]?.toUpperCase() || "?";
const date = new Intl.DateTimeFormat("zh-CN", {
  year: "numeric",
  month: "2-digit",
  day: "2-digit",
  timeZone: "Asia/Shanghai",
});
export const formatDate = (ms: number) => date.format(ms).replaceAll("/", ".");

async function read<T>(path: string, signal: AbortSignal): Promise<T> {
  const response = await fetch(api + path, { signal });
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  return response.json();
}

export async function rankingGames(signal: AbortSignal): Promise<RankedGame[]> {
  const catalog = await read<{ games: { id: string; name: string; boards: Board[] }[] }>(
    "/games",
    signal,
  );
  return catalog.games.flatMap(({ id, name, boards }) => {
    const art = games.find((item) => item.productId === id);
    return boards.map((board) => ({
      id: `${id}-${board.id}`,
      productId: id,
      name,
      board,
      multiple: boards.length > 1,
      logo: art?.logo ?? "/brand/kovela-mark.png",
      tint: art?.tint ?? "#e7f4ed",
      cover: art?.cover,
    }));
  });
}

export async function ranking(
  game: RankedGame,
  period: Period,
  cursor: string,
  signal: AbortSignal,
  deviceModel = "",
) {
  const query = new URLSearchParams({ period, limit: "10" });
  if (deviceModel) query.set("deviceModel", deviceModel);
  if (cursor) query.set("cursor", cursor);
  else query.set("includeModels", "1");
  const path = `/games/${encodeURIComponent(game.productId)}/boards/${encodeURIComponent(game.board.id)}/entries?${query}`;
  const result = await read<Ranking>(path, signal);
  if (!Array.isArray(result.entries) || !Number.isInteger(result.total))
    throw new Error("Invalid leaderboard");
  return result;
}
