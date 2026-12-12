import { games, type Game } from "./games";

const api = "/api/kovela-rank/v1";
export const periods = { all: "总榜", week: "周榜", day: "日榜" };
export type Period = keyof typeof periods;
export interface Board {
  id: string;
  name: string;
  unit: string;
  periods: Period[];
}
export type RankedGame = Game & { board: Board };
export interface Entry {
  rank: number;
  player: {
    id: string;
    name: string;
    avatar?: { url: string; hash: string } | null;
  };
  value: number;
  achievedAt: number;
}
export interface Ranking {
  entries: Entry[];
  total: number;
  nextCursor: string | null;
}
export interface Poster {
  game: RankedGame;
  period: Period;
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
  const catalog = await read<{ games: { id: string; boards: Board[] }[] }>(
    "/games",
    signal,
  );
  return catalog.games.flatMap(({ id, boards }) => {
    const game = games.find((item) => item.productId === id);
    const board = boards[0];
    return game && board ? [{ ...game, board }] : [];
  });
}

export async function ranking(
  game: RankedGame,
  period: Period,
  cursor: string,
  signal: AbortSignal,
) {
  const query = new URLSearchParams({ period, limit: "10" });
  if (cursor) query.set("cursor", cursor);
  const path = `/games/${encodeURIComponent(game.productId)}/boards/${encodeURIComponent(game.board.id)}/entries?${query}`;
  const result = await read<Ranking>(path, signal);
  if (!Array.isArray(result.entries) || !Number.isInteger(result.total))
    throw new Error("Invalid leaderboard");
  return result;
}
