// 不依赖宿主全局对象（快应用里没有 atob / TextEncoder）的小工具。

const ALPHABET =
  "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const LOOKUP = {};
for (let i = 0; i < ALPHABET.length; i += 1) LOOKUP[ALPHABET[i]] = i;
// 也接受 URL 安全字母表。
LOOKUP["-"] = 62;
LOOKUP["_"] = 63;

/** base64 → Uint8Array。遇到非法字符返回 null。 */
export function decodeBase64(text) {
  if (typeof text !== "string") return null;
  const clean = text.replace(/[\s=]/g, "");
  if (clean.length % 4 === 1) return null;
  const out = new Uint8Array(Math.floor((clean.length * 3) / 4));
  let buffer = 0;
  let bits = 0;
  let index = 0;
  for (let i = 0; i < clean.length; i += 1) {
    const value = LOOKUP[clean[i]];
    if (value === undefined) return null;
    buffer = (buffer << 6) | value;
    bits += 6;
    if (bits >= 8) {
      bits -= 8;
      out[index] = (buffer >> bits) & 0xff;
      index += 1;
    }
  }
  return out;
}

/** 字符串按 UTF-8 编码后的字节数。 */
export function utf8Length(text) {
  let length = 0;
  for (let i = 0; i < text.length; i += 1) {
    const code = text.charCodeAt(i);
    if (code < 0x80) length += 1;
    else if (code < 0x800) length += 2;
    else if (code >= 0xd800 && code <= 0xdbff && i + 1 < text.length) {
      length += 4;
      i += 1;
    } else length += 3;
  }
  return length;
}

const ID_CHARS =
  "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";

/** 时间前缀 + 随机后缀。手环没有安全随机源，这里只求不撞车，不求不可猜。 */
export function makeId(randomLength) {
  let id = Date.now().toString(36);
  for (let i = 0; i < randomLength; i += 1) {
    id += ID_CHARS[Math.floor(Math.random() * ID_CHARS.length)];
  }
  return id;
}

export function isPlainObject(value) {
  return !!value && typeof value === "object" && !Array.isArray(value);
}
