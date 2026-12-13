import { digest, HttpError } from "./http";

const maxBytes = 10 * 1024;

// Accept the phone's 8-bit baseline/progressive thumbnails, not arbitrary
// APP/COM payloads, embedded thumbnails or data appended after EOI.
function isThumbnail(bytes: Uint8Array) {
  const word = (i: number) => (bytes[i] << 8) | bytes[i + 1];
  if (word(0) !== 0xffd8) return false;
  let components = 0;
  let quantization = false;
  let huffman = false;
  let scanned = false;
  let i = 2;
  while (i < bytes.length) {
    if (bytes[i++] !== 0xff) return false;
    while (bytes[i] === 0xff) i++;
    const marker = bytes[i++];
    if (marker === 0xd9) return scanned && i === bytes.length;
    const length = word(i);
    const end = i + length;
    if (length < 2 || end > bytes.length) return false;
    i += 2;
    switch (marker) {
      case 0xe0: // JFIF, no embedded thumbnail
        if (length !== 16 || word(i) !== 0x4a46 || word(i + 2) !== 0x4946 ||
            bytes[i + 4] !== 0 || word(end - 2) !== 0) return false;
        break;
      case 0xdb: // DQT
        if (length < 67) return false;
        while (i < end) {
          if (bytes[i++] > 3) return false;
          i += 64;
        }
        if (i !== end) return false;
        quantization = true;
        break;
      case 0xc4: // DHT
        if (length < 20) return false;
        while (i < end) {
          if (i + 17 > end || (bytes[i++] & 0xec) !== 0) return false;
          let symbols = 0;
          for (let n = 0; n < 16; n++) symbols += bytes[i++];
          if (symbols === 0 || symbols > 256) return false;
          i += symbols;
        }
        if (i !== end) return false;
        huffman = true;
        break;
      case 0xc0:
      case 0xc2:
        if (components || bytes[i] !== 8 || word(i + 1) !== 96 || word(i + 3) !== 96)
          return false;
        components = bytes[i + 5];
        if ((components !== 1 && components !== 3) || length !== 8 + 3 * components)
          return false;
        break;
      case 0xdd: // DRI
        if (length !== 4) return false;
        break;
      case 0xda: { // SOS: skip byte-stuffed entropy data and restart markers
        const count = bytes[i];
        if (!quantization || !huffman || !count || count > components || length !== 6 + 2 * count)
          return false;
        i = end;
        while (i < bytes.length) {
          if (bytes[i] !== 0xff) i++;
          else if (bytes[i + 1] === 0 || (bytes[i + 1] & 0xf8) === 0xd0) i += 2;
          else break;
        }
        if (i === end) return false;
        scanned = true;
        continue;
      }
      default:
        return false;
    }
    i = end;
  }
  return false;
}

function decode(input: unknown) {
  if (typeof input !== "string" || input.length > Math.ceil(maxBytes / 3) * 4)
    return;
  const binary = atob(input);
  if (binary.length > maxBytes || btoa(binary) !== input) return;
  const bytes = Uint8Array.from(binary, c => c.charCodeAt(0));
  return isThumbnail(bytes) ? bytes.buffer : undefined;
}

export async function updateAvatar(
  db: D1Database,
  player: { id: string; avatar_hash: string | null },
  tokenHash: string,
  input: unknown,
) {
  if (input === undefined) return;
  try {
    const jpeg = input === null ? null : decode(input);
    if (jpeg === undefined) return;
    const hash = jpeg === null ? null : await digest(jpeg);
    if (hash === player.avatar_hash) return;

    // Update the public pointer and the private bytes together. A newer login
    // wins even if this request was still validating its image when it arrived.
    const current = "SELECT id FROM rank_players WHERE id=? AND token_hash=?";
    const [updated] = await db.batch([
      db.prepare("UPDATE rank_players SET avatar_hash=? WHERE id=? AND token_hash=?")
        .bind(hash, player.id, tokenHash),
      jpeg === null
        ? db.prepare(`DELETE FROM rank_avatars WHERE player IN (${current})`)
            .bind(player.id, tokenHash)
        : db.prepare(`INSERT INTO rank_avatars(player,jpeg)
            SELECT id,? FROM rank_players WHERE id=? AND token_hash=?
            ON CONFLICT(player) DO UPDATE SET jpeg=excluded.jpeg`)
            .bind(jpeg, player.id, tokenHash),
    ]);
    if (updated.meta.changes) player.avatar_hash = hash;
  } catch {
    // A malformed optional thumbnail or storage failure must not break login.
  }
}

export async function serveAvatar(db: D1Database, hash: string, headers: Headers) {
  const image = await db.prepare(`SELECT a.jpeg FROM rank_players p
    JOIN rank_avatars a ON a.player=p.id WHERE p.avatar_hash=? AND p.hidden=0 AND p.mask_avatar=0 LIMIT 1`)
    .bind(hash).first<{ jpeg: number[] }>();
  if (!image) throw new HttpError(404, "NOT_FOUND", "头像不存在。");
  headers.set("Content-Type", "image/jpeg");
  headers.set("Cache-Control", "no-store");
  return new Response(new Uint8Array(image.jpeg), { headers });
}
