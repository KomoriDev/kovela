// 头像缓存：插件把 48×48 PNG 分片发下来，收齐后写进应用私有目录，
// 页面用 <image src="internal://files/kovela-rank/avatars/<指纹>.png"> 显示。

import { decodeBase64 } from "./codec.js";

const DIRECTORY = "internal://files/kovela-rank/avatars";
const INDEX_KEY = "kovela-rank.v1.avatars";
const MAX_AVATARS = 64;
const MAX_BYTES = 8 * 1024;
const MAX_CHUNKS = 8;
const HASH = /^[0-9a-f]{8}$/;
const PNG_MAGIC = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

export function avatarUri(hash) {
  return DIRECTORY + "/" + hash + ".png";
}

function promisify(file, method, options) {
  return new Promise(function (resolve, reject) {
    try {
      file[method](
        Object.assign({}, options, {
          success: resolve,
          fail: function (data, code) {
            const error = new Error("头像文件读写失败");
            error.code = "FILE_FAILED";
            error.detail = code;
            reject(error);
          },
        }),
      );
    } catch (failure) {
      reject(failure);
    }
  });
}

export function createAvatarStore(file, store) {
  // 最近使用的排在最后。
  let known = [];
  let loaded = null;
  let directoryReady = null;
  const partial = {};

  function load() {
    if (!loaded) {
      loaded = store.get(INDEX_KEY).then(function (value) {
        if (Array.isArray(value)) {
          known = value.filter(function (hash) {
            return typeof hash === "string" && HASH.test(hash);
          });
        }
      });
    }
    return loaded;
  }

  function has(hash) {
    return known.indexOf(hash) >= 0;
  }

  function uri(hash) {
    return typeof hash === "string" && has(hash) ? avatarUri(hash) : "";
  }

  function have() {
    return known.slice(-MAX_AVATARS);
  }

  function touch(hash) {
    const index = known.indexOf(hash);
    if (index >= 0) known.splice(index, 1);
    known.push(hash);
    const evicted = known.length > MAX_AVATARS ? known.splice(0, known.length - MAX_AVATARS) : [];
    evicted.forEach(function (old) {
      promisify(file, "delete", { uri: avatarUri(old) }).catch(function () {});
    });
    store.set(INDEX_KEY, known.slice());
  }

  function ensureDirectory() {
    if (!directoryReady) {
      directoryReady = promisify(file, "mkdir", { uri: DIRECTORY, recursive: true }).catch(
        function () {
          // 目录已存在时部分固件也会走 fail，交给后面的写入来判断。
        },
      );
    }
    return directoryReady;
  }

  function write(hash, bytes) {
    return ensureDirectory()
      .then(function () {
        return promisify(file, "writeArrayBuffer", { uri: avatarUri(hash), buffer: bytes });
      })
      .then(function () {
        touch(hash);
        return avatarUri(hash);
      });
  }

  /**
   * 收一片头像。收齐并写好后返回 Promise<指纹>，还没收齐返回 null，
   * 分片不合法时丢弃这张头像并返回 null。
   */
  function accept(message) {
    const hash = message.h;
    const index = message.i;
    const count = message.c;
    if (
      typeof hash !== "string" ||
      !HASH.test(hash) ||
      typeof index !== "number" ||
      typeof count !== "number" ||
      count < 1 ||
      count > MAX_CHUNKS ||
      index < 0 ||
      index >= count ||
      typeof message.d !== "string"
    ) {
      return null;
    }
    let slot = partial[hash];
    if (!slot || slot.count !== count) {
      slot = partial[hash] = { count: count, parts: [], received: 0, started: Date.now() };
    }
    if (slot.parts[index] === undefined) {
      slot.parts[index] = message.d;
      slot.received += 1;
    }
    if (slot.received < count) return null;
    delete partial[hash];
    const bytes = decodeBase64(slot.parts.join(""));
    if (!bytes || bytes.length > MAX_BYTES || bytes.length < PNG_MAGIC.length) return null;
    for (let i = 0; i < PNG_MAGIC.length; i += 1) {
      if (bytes[i] !== PNG_MAGIC[i]) return null;
    }
    return write(hash, bytes).then(function () {
      return hash;
    });
  }

  /** 丢掉超过一分钟还没收齐的分片。 */
  function sweep() {
    const now = Date.now();
    Object.keys(partial).forEach(function (hash) {
      if (now - partial[hash].started > 60000) delete partial[hash];
    });
  }

  return { load: load, uri: uri, have: have, accept: accept, sweep: sweep };
}
