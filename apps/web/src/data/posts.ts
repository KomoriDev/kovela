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
  | { type: "p"; inlines: Inline[] }
  | { type: "h2"; text: string; id: string; index: number }
  | { type: "h3"; text: string; id: string }
  | { type: "quote"; inlines: Inline[] }
  | { type: "game"; id: string }
  | { type: "image"; src: string; alt: string };

/** A run of paragraph text; `href` makes it a link. */
export interface Inline {
  text: string;
  href?: string;
  /** Whether the link leaves the site (opens in a new tab). */
  external?: boolean;
}

const LINK = /\[([^\]]+)\]\(([^)\s]+)\)/g;

/** Splits `[text](url)` links out of a paragraph; unsafe URLs stay plain text. */
function parseInlines(text: string): Inline[] {
  const inlines: Inline[] = [];
  let last = 0;
  for (const match of text.matchAll(LINK)) {
    const [whole, label, href] = match as unknown as [string, string, string];
    const external = /^https?:\/\//i.test(href);
    if (!external && !/^\/(?!\/)/.test(href) && !href.startsWith("#")) continue;
    if (match.index > last) inlines.push({ text: text.slice(last, match.index) });
    inlines.push({ text: label, href, external });
    last = match.index + whole.length;
  }
  if (last < text.length) inlines.push({ text: text.slice(last) });
  return inlines;
}

/**
 * Parses the small Markdown subset the blog uses: paragraphs, `##`/`###`
 * headings, `>` quotes, `[text](url)` links, `![alt](src)` images and
 * `::game <id>` embeds. Nothing is rendered as raw HTML.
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
      blocks.push({
        type: "quote",
        inlines: parseInlines(chunk.replace(/^>\s?/gm, "").replace(/\n/g, "")),
      });
    else blocks.push({ type: "p", inlines: parseInlines(chunk.replace(/\n/g, "")) });
  }
  return blocks;
}

/** Reading time at roughly 400 CJK characters per minute. */
export function readingMinutes(source: string): number {
  const chars = source
    .replace(/^::.*$/gm, "")
    .replace(LINK, "$1")
    .replace(/[\s#>]/g, "").length;
  return Math.max(1, Math.round(chars / 400));
}
