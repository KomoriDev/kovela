// 测试替身：模拟 @system.storage、@system.file 和互联连接。

export function fakeStorage(initial) {
  const data = Object.assign({}, initial);
  const log = [];
  return {
    data,
    log,
    get({ key, default: fallback, success }) {
      log.push(["get", key]);
      setTimeout(() => success(Object.prototype.hasOwnProperty.call(data, key) ? data[key] : fallback), 0);
    },
    set({ key, value, success }) {
      log.push(["set", key]);
      data[key] = value;
      setTimeout(() => success(), 0);
    },
    delete({ key, success }) {
      log.push(["delete", key]);
      delete data[key];
      setTimeout(() => success(), 0);
    },
  };
}

export function fakeFile() {
  const files = {};
  return {
    files,
    mkdir({ success }) {
      setTimeout(success, 0);
    },
    writeArrayBuffer({ uri, buffer, success }) {
      files[uri] = buffer;
      setTimeout(success, 0);
    },
    delete({ uri, success }) {
      delete files[uri];
      setTimeout(success, 0);
    },
  };
}

/**
 * 一个假的互联连接。`reply(message)` 返回要回给手环的消息数组（字符串或对象），
 * 模拟插件。
 */
export function fakeConnection(reply) {
  const sent = [];
  let markSent;
  const firstMessage = new Promise((resolve) => { markSent = resolve; });
  const connection = {
    sent,
    firstMessage,
    onmessage: null,
    send({ data, success, fail }) {
      if (typeof data !== "object") {
        setTimeout(() => fail("参数错误", 202), 0);
        return;
      }
      sent.push(data);
      markSent(data);
      setTimeout(() => {
        success();
        const replies = reply ? reply(data) : [];
        for (const message of replies || []) {
          setTimeout(() => connection.onmessage && connection.onmessage({ data: message }), 0);
        }
      }, 0);
    },
  };
  return connection;
}

export function wait(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}
