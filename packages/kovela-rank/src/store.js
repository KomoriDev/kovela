// @system.storage 的 Promise 包装。
//
// 真机上多个存储请求并发会把系统服务挤住，所以这里把所有读写排成一条队列，
// 同一时刻只有一个请求在途。同一个键排队中的多次写入只保留最后一次。

export function createStore(storage) {
  let tail = Promise.resolve();
  const pendingWrites = {};

  function run(task) {
    const result = tail.then(task, task);
    tail = result.then(
      function () {},
      function () {},
    );
    return result;
  }

  function call(method, options) {
    return new Promise(function (resolve, reject) {
      try {
        storage[method](
          Object.assign({}, options, {
            success: function (data) {
              resolve(data);
            },
            fail: function (data, code) {
              const error = new Error("存储读写失败");
              error.code = "STORAGE_FAILED";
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

  function get(key) {
    return run(function () {
      // 已排队但还没写下去的值比存储里的新。
      if (Object.prototype.hasOwnProperty.call(pendingWrites, key)) {
        return pendingWrites[key];
      }
      return call("get", { key: key, default: "" }).then(function (text) {
        if (typeof text !== "string" || text === "") return undefined;
        try {
          return JSON.parse(text);
        } catch (failure) {
          return undefined;
        }
      });
    });
  }

  function set(key, value) {
    const queued = Object.prototype.hasOwnProperty.call(pendingWrites, key);
    pendingWrites[key] = value;
    if (queued) return tail;
    return run(function () {
      const latest = pendingWrites[key];
      delete pendingWrites[key];
      if (latest === undefined) return call("delete", { key: key });
      return call("set", { key: key, value: JSON.stringify(latest) });
    });
  }

  function remove(key) {
    return set(key, undefined);
  }

  return { get: get, set: set, remove: remove };
}
