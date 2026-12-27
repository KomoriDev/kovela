import { avatarPath, deviceScope, initial, periods, sourceModel, type Poster } from "./rank";
import { memberBadge } from "./memberBadge";

// Use the proxy even for production avatar URLs. Only raster images fetched from
// this origin can enter the canvas, and a failed image never blocks a scorecard.
async function loadImage(path?: string) {
  if (!path) return;
  const controller = new AbortController();
  const timer = window.setTimeout(() => controller.abort(), 6000);
  let url = "";
  try {
    const response = await fetch(path, {
      mode: "same-origin",
      redirect: "error",
      signal: controller.signal,
    });
    if (!response.ok) return;
    const body = await response.blob();
    if (!/^image\/(jpeg|png|webp)$/i.test(body.type)) return;
    const image = new Image();
    url = URL.createObjectURL(body);
    image.src = url;
    await image.decode();
    return image;
  } catch {
    return;
  } finally {
    clearTimeout(timer);
    if (url) URL.revokeObjectURL(url);
  }
}

const ink = "#121419";
const muted = "#555d68";
const font =
  '"Inter", "Segoe UI", "PingFang SC", "Microsoft YaHei", sans-serif';
const display = '"Anton", Impact, sans-serif';

export async function renderPoster({
  game,
  period,
  deviceModel,
  entries,
  date,
  personal,
}: Poster) {
  const badgeImages = new Map<string, Promise<HTMLImageElement | undefined>>();
  const badgeLoads = entries.map(({ player }) => {
    const path = memberBadge(player.badge)?.image;
    if (!path) return;
    let image = badgeImages.get(path);
    if (!image) {
      image = loadImage(path);
      badgeImages.set(path, image);
    }
    return image;
  });
  const [logo, mark, avatars, badges] = await Promise.all([
    loadImage(game.logo),
    loadImage("/brand/kovela-mark.png"),
    Promise.all(entries.map(({ player }) => loadImage(avatarPath(player)))),
    Promise.all(badgeLoads),
    document.fonts.load('48px "Anton"').catch(() => []),
  ]);
  const canvas = document.createElement("canvas");
  canvas.width = 1440;
  canvas.height = 1800;
  const context = canvas.getContext("2d");
  if (!context) throw new Error("Canvas unavailable");
  const ctx = context;
  ctx.scale(2, 2);
  ctx.imageSmoothingQuality = "high";
  ctx.textBaseline = "middle";

  function box(
    x: number,
    y: number,
    w: number,
    h: number,
    r: number,
    color: string | CanvasGradient,
  ) {
    ctx.beginPath();
    ctx.roundRect(x, y, w, h, r);
    ctx.fillStyle = color;
    ctx.fill();
  }
  function text(
    label: string,
    x: number,
    y: number,
    size: number,
    color: string | CanvasGradient = ink,
    width = 630,
    align: CanvasTextAlign = "left",
    latin = false,
  ) {
    ctx.fillStyle = color;
    ctx.textAlign = align;
    ctx.font = latin ? `${size}px ${display}` : `bold ${size}px ${font}`;
    const chars = Array.from(label);
    while (chars.length && ctx.measureText(label).width > width) {
      chars.pop();
      label = chars.join("") + "…";
    }
    ctx.fillText(label, x, y, width);
  }
  function portrait(index: number, x: number, y: number, d: number) {
    const image = avatars[index];
    ctx.save();
    box(x, y, d, d, d / 2, game.tint);
    ctx.clip();
    if (image) ctx.drawImage(image, x, y, d, d);
    else
      text(
        initial(entries[index].player.name),
        x + d / 2,
        y + d / 2,
        d * 0.48,
        ink,
        d,
        "center",
      );
    ctx.restore();
    const badge = badges[index];
    if (badge) {
      const size = d * 0.44;
      const left = x + d * 0.62;
      const top = y + d * 0.61;
      box(left, top, size, size, size / 2, "#203b46");
      ctx.drawImage(badge, left, top, size, size);
    }
  }

  const brand = ctx.createLinearGradient(40, 0, 680, 0);
  brand.addColorStop(0, "#2f7dff");
  brand.addColorStop(0.5, "#12a9d6");
  brand.addColorStop(1, "#19c18f");
  const paper = ctx.createLinearGradient(80, 60, 630, 840);
  paper.addColorStop(0, game.tint);
  paper.addColorStop(0.62, "#f6f4ef");
  paper.addColorStop(1, "#ffffff");
  box(0, 0, 720, 900, 0, paper);
  if (mark) ctx.drawImage(mark, 42, 36, 44, 44);
  text("Kovela", mark ? 98 : 44, 59, 28);
  text("RANK  /  " + periods[period], 674, 59, 20, ink, 320, "right");
  box(44, 100, 632, 5, 3, brand);
  text(game.name, 44, 149, 44, ink, 480);
  text(game.board.name, 46, 197, 22, muted, 480);
  text(`设备范围 · ${deviceScope(deviceModel)}`, 46, 234, 19, ink, 480);
  if (logo) {
    ctx.save();
    ctx.translate(609, 179);
    ctx.rotate(0.12);
    box(-58, -58, 116, 116, 30, "white");
    ctx.clip();
    ctx.drawImage(logo, -58, -58, 116, 116);
    ctx.restore();
  }

  if (personal) {
    const entry = entries[0];
    box(42, 273, 636, 524, 32, ink);
    portrait(0, 80, 314, 80);
    text(entry.player.name, 184, 334, 32, "white", 450);
    text(`成绩设备 · ${sourceModel(entry)}`, 184, 379, 19, "#bac5ce", 450);
    box(80, 431, 560, 1, 0, "#41464d");
    text("排名", 82, 493, 22, "#bac5ce");
    text(`#${entry.rank}`, 638, 493, 46, "white", 410, "right", true);
    const score = entry.value.toLocaleString("zh-CN");
    const size = Math.min(168, Math.floor(810 / score.length));
    text(score, 77, 657, size, brand, 480, "left", true);
    text(game.board.unit, 638, 687, 36, "white", 60, "right");
  } else {
    const count = entries.length;
    text(
      "TOP " + String(count).padStart(2, "0"),
      44,
      300,
      48,
      ink,
      240,
      "left",
      true,
    );
    text("玩家成绩", 676, 310, 19, muted, 220, "right");
    const step = 462 / count;
    entries.forEach((entry, i) => {
      const y = 342 + step * (i + 0.5);
      const h = Math.min(126, step - 10);
      const color = i === 0 ? "white" : ink;
      box(42, y - h / 2, 636, h, 20, i === 0 ? ink : "#ffffff");
      text(
        String(entry.rank).padStart(2, "0"),
        66,
        y,
        29,
        i === 0 ? "#ffda75" : muted,
        48,
        "left",
        true,
      );
      portrait(i, 119, y - 24, 48);
      text(entry.player.name, 184, y - 12, 23, color, 273);
      text(sourceModel(entry), 184, y + 16, 16, i === 0 ? "#bac5ce" : muted, 273);
      text(
        entry.value.toLocaleString("zh-CN"),
        617,
        y,
        28,
        color,
        154,
        "right",
        true,
      );
      text(game.board.unit, 629, y, 18, color, 42);
    });
  }
  box(44, 829, 632, 1, 0, "#c8cdd0");
  text((personal ? "达成于 " : "截至 ") + date, 44, 861, 17, muted);
  text("kovela.komoridevs.icu/rank", 676, 861, 17, muted, 330, "right");
  return new Promise<Blob>((resolve, reject) => {
    canvas.toBlob(
      (blob) => (blob ? resolve(blob) : reject(new Error("PNG unavailable"))),
      "image/png",
    );
  });
}
