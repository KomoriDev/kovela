export interface Post {
  slug: string;
  title: string;
  /** One-line dek printed under the title. */
  subtitle: string;
  excerpt: string;
  author: string;
  /** ISO date (YYYY-MM-DD) of publication. */
  date: string;
  /** 16:9 cover image. */
  cover: string;
  /** Game ids from data/games.ts that the post covers. */
  games: string[];
  /** Lazily loads the Markdown body so post lists stay light. */
  body: () => Promise<string>;
}

export const posts: Post[] = [
  {
    slug: "fangcun-zhijian",
    title: "方寸之间，自由天地",
    subtitle: "四款轻游戏，四种在指尖触摸快乐的方式",
    excerpt:
      "如果游戏不再局限于空间与胜负，而是装进通勤的间隙，承接下班的疲惫——于是，我开始着手做轻量小游戏，只为让人们的快乐可以装进口袋，随身携带。",
    author: "Komorebi",
    date: "2026-12-12",
    cover: "/blog/fangcun-zhijian/cover.webp",
    games: ["angrybirds", "billiard", "projectile", "watermelon"],
    body: () => import("../content/blog/fangcun-zhijian.md?raw").then((m) => m.default),
  },
];

export function postBySlug(slug: string): Post | undefined {
  return posts.find((post) => post.slug === slug);
}

/** Splits a title after each full-width comma so lines break between phrases. */
export function titleSegments(title: string): string[] {
  return title.split(/(?<=，)/);
}

export function formatDate(iso: string): string {
  const [year, month, day] = iso.split("-").map(Number);
  return `${year} 年 ${month} 月 ${day} 日`;
}

export type Block =
  | { type: "p"; text: string }
  | { type: "h2"; text: string; id: string; index: number }
  | { type: "h3"; text: string; id: string }
  | { type: "quote"; text: string }
  | { type: "game"; id: string }
  | { type: "image"; src: string; alt: string };

/**
 * Parses the small Markdown subset the blog uses: paragraphs, `##`/`###`
 * headings, `>` quotes, `![alt](src)` images and `::game <id>` embeds.
 * Text stays plain so nothing is rendered as HTML.
 */
export function parseBody(source: string): Block[] {
  const blocks: Block[] = [];
  let sections = 0;
  let anchors = 0;
  for (const raw of source.replace(/\r\n?/g, "\n").split(/\n{2,}/)) {
    const chunk = raw.trim();
    if (!chunk) continue;
    const heading = /^(#{2,3})\s+(.+)$/.exec(chunk);
    const image = /^!\[([^\]]*)\]\(([^)\s]+)\)$/.exec(chunk);
    const game = /^::game\s+([\w-]+)$/.exec(chunk);
    if (heading) {
      const text = heading[2]!.trim();
      const id = `s${++anchors}`;
      if (heading[1] === "##") blocks.push({ type: "h2", text, id, index: ++sections });
      else blocks.push({ type: "h3", text, id });
    } else if (image) blocks.push({ type: "image", alt: image[1]!, src: image[2]! });
    else if (game) blocks.push({ type: "game", id: game[1]! });
    else if (chunk.startsWith(">"))
      blocks.push({ type: "quote", text: chunk.replace(/^>\s?/gm, "").replace(/\n/g, "") });
    else blocks.push({ type: "p", text: chunk.replace(/\n/g, "") });
  }
  return blocks;
}

/** Reading time at roughly 400 CJK characters per minute. */
export function readingMinutes(source: string): number {
  const chars = source.replace(/^::.*$/gm, "").replace(/[\s#>]/g, "").length;
  return Math.max(1, Math.round(chars / 400));
}
