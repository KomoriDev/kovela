// kovela-rank：小米 Vela 快应用里的排行榜客户端。
//
// 成绩先记在本地（最好成绩 + 待上传队列），由游戏在合适的时机调用 sync()
// 经互联通道交给手机上的 Kovela 插件上传。协议见 plugins/astrobox/rank-docs/protocol.md。
//
// createKovelaRank() 本身不碰互联通道：只有 sync() / hello() / leaderboard()
// 被调用时才建立连接。

import { createStore } from "./store.js";
import { interconnectTransport } from "./transport.js";
import { createAvatarStore } from "./avatars.js";
import { isPlainObject, makeId, utf8Length } from "./codec.js";

export { interconnectTransport } from "./transport.js";
export { formatScore } from "./format.js";

export const VERSION = "0.1.0";
export const PROTOCOL = 1;

const KEY = "kovela-rank.v1.";
const PACKAGE = /^[A-Za-z][A-Za-z0-9_]*(\.[A-Za-z0-9_]+)+$/;
const BOARD = /^[a-z0-9_-]{1,32}$/;
const REQUEST_ID = /^[A-Za-z0-9_-]{8,40}$/;
const PERIODS = ["all", "week", "day"];
const BADGES = [1, 2, 3, 6, 12, 24];

function badge(value) {
  return BADGES.indexOf(value) < 0 ? undefined : value;
}

const MAX_MESSAGE_BYTES = 6 * 1024;
const MAX_INCOMING_CHARS = 8 * 1024;
const MAX_PROGRESS_BYTES = 2 * 1024;
const MAX_META_BYTES = 128;
const WAIT_EXTEND_MS = 30000;
const MAX_WAIT_MS = 120000;
const AVATAR_STREAM_MS = 60000;
const MAX_SYNC_ROUNDS = 8;

const DEFAULT_BOARD = { order: "desc", aggregate: "best" };

function rankError(code, message) {
  const error = new Error(message);
  error.code = code;
  return error;
}

function better(order, a, b) {
  return order === "asc" ? a < b : a > b;
}

/** 默认的进度冲突合并：谁最后修改谁赢。 */
function newestWins(local, remote) {
  return local.at >= remote.at ? local.data : remote.data;
}

export function createKovelaRank(options) {
  if (!options || typeof options.game !== "string" || !PACKAGE.test(options.game)) {
    throw rankError("BAD_OPTIONS", "game 必须是快应用包名，例如 com.example.game");
  }
  if (!options.storage) throw rankError("BAD_OPTIONS", "缺少 storage（@system.storage）");

  const game = options.game;
  const timeoutMs = options.timeoutMs || 15000;
  const batchSize = Math.max(1, Math.min(8, options.batchSize || 8));
  const maxQueue = Math.max(1, options.maxQueue || 50);
  const boardOptions = isPlainObject(options.boards) ? options.boards : {};
  const resolveProgress =
    typeof options.resolveProgress === "function" ? options.resolveProgress : newestWins;

  const store = createStore(options.storage);
  const avatars = options.file ? createAvatarStore(options.file, store) : null;
  const transport =
    options.transport ||
    interconnectTransport({ interconnect: options.interconnect, connection: options.connection });

  let loading = null;
  let syncing = null;
  let syncingBoard;
  let disposed = false;
  let queue = [];
  let best = {};
  let progress = { data: null, rev: 0, at: 0, dirty: false };
  let player = null;
  const pending = {};
  const streams = {};
  const listeners = { progress: [], rejected: [], player: [], avatar: [] };

  transport.onMessage(handle);

  function boardConfig(board) {
    return Object.assign({}, DEFAULT_BOARD, boardOptions[board]);
  }

  function emit(name, value) {
    listeners[name].slice().forEach(function (listener) {
      try {
        listener(value);
      } catch (failure) {
        // 游戏的回调出错不影响库的状态。
      }
    });
  }

  function on(name, listener) {
    if (!listeners[name]) throw rankError("BAD_ARGUMENT", "未知事件：" + name);
    listeners[name].push(listener);
    return function () {
      const index = listeners[name].indexOf(listener);
      if (index >= 0) listeners[name].splice(index, 1);
    };
  }

  // ---------------------------------------------------------------- 本地状态

  function ready() {
    if (!loading) {
      loading = Promise.all([
        store.get(KEY + "queue"),
        store.get(KEY + "best"),
        store.get(KEY + "progress"),
        store.get(KEY + "player"),
        avatars ? avatars.load() : null,
      ]).then(function (values) {
        if (Array.isArray(values[0])) queue = values[0];
        if (isPlainObject(values[1])) best = values[1];
        if (isPlainObject(values[2])) progress = Object.assign(progress, values[2]);
        if (isPlainObject(values[3])) player = values[3];
      });
    }
    return loading;
  }

  function saveQueue() {
    return store.set(KEY + "queue", queue.slice());
  }

  function saveProgressRecord() {
    return store.set(KEY + "progress", Object.assign({}, progress));
  }

  function submit(board, value, extra) {
    if (typeof board !== "string" || !BOARD.test(board)) {
      return Promise.reject(rankError("BAD_ARGUMENT", "榜单 id 只能包含小写字母、数字、- 和 _"));
    }
    if (typeof value !== "number" || !isFinite(value)) {
      return Promise.reject(rankError("BAD_ARGUMENT", "成绩必须是有限数值"));
    }
    extra = extra || {};
    let meta;
    if (extra.meta !== undefined) {
      if (!isPlainObject(extra.meta) || utf8Length(JSON.stringify(extra.meta)) > MAX_META_BYTES) {
        return Promise.reject(rankError("BAD_ARGUMENT", "meta 必须是对象，序列化后不超过 128 字节"));
      }
      meta = extra.meta;
    }
    return ready().then(function () {
      const config = boardConfig(board);
      const entry = { cid: makeId(12), board: board, value: value, at: Date.now() };
      if (typeof extra.duration === "number" && extra.duration >= 0) {
        entry.dur = Math.round(extra.duration);
      }
      if (meta) entry.meta = meta;

      const previous = best[board];
      let improved = false;
      if (config.aggregate === "sum") {
        best[board] = (typeof previous === "number" ? previous : 0) + value;
        improved = true;
      } else if (config.aggregate === "latest") {
        best[board] = value;
        improved = previous !== value;
      } else if (typeof previous !== "number" || better(config.order, value, previous)) {
        best[board] = value;
        improved = true;
      }

      // 队列压缩：服务端按收到的时间归档周榜、日榜，所以同一批里只有最好
      // （best）或最新（latest）的那条有意义；sum 每条都要传。
      if (config.aggregate === "sum") {
        queue.push(entry);
      } else {
        const index = queue.findIndex(function (item) {
          // 总榜补录不能吞掉一局要参与日榜和周榜的新成绩，反之亦然。
          return item.board === board && !!(item.meta && item.meta.restoreBest) === !!(meta && meta.restoreBest);
        });
        if (index < 0) queue.push(entry);
        else if (config.aggregate === "latest" || better(config.order, value, queue[index].value)) {
          queue.splice(index, 1);
          queue.push(entry);
        }
      }
      if (queue.length > maxQueue) queue.splice(0, queue.length - maxQueue);

      store.set(KEY + "best", Object.assign({}, best));
      return saveQueue().then(function () {
        return { cid: entry.cid, best: best[board], improved: improved };
      });
    });
  }

  function bestOf(board) {
    return best[board];
  }

  function pendingCount(board) {
    if (board === undefined) return queue.length;
    return queue.filter(function (item) { return item.board === board; }).length;
  }

  function getProgress() {
    return progress.data;
  }

  function saveProgress(data) {
    if (!isPlainObject(data)) {
      return Promise.reject(rankError("BAD_ARGUMENT", "进度必须是对象"));
    }
    const text = JSON.stringify(data);
    if (utf8Length(text) > MAX_PROGRESS_BYTES) {
      return Promise.reject(rankError("BAD_ARGUMENT", "进度序列化后不能超过 2 KiB"));
    }
    return ready().then(function () {
      progress.data = JSON.parse(text);
      progress.at = Date.now();
      progress.dirty = true;
      return saveProgressRecord();
    });
  }

  // ---------------------------------------------------------------- 请求

  function settle(id) {
    const request = pending[id];
    if (!request) return null;
    clearTimeout(request.timer);
    delete pending[id];
    return request;
  }

  function arm(id, delay) {
    const request = pending[id];
    if (!request) return;
    clearTimeout(request.timer);
    request.timer = setTimeout(function () {
      const expired = settle(id);
      if (expired) expired.reject(rankError("TIMEOUT", "手机没有响应，请确认 AstroBox 已打开"));
    }, delay);
  }

  function request(type, body) {
    if (disposed) return Promise.reject(rankError("DISPOSED", "排行榜客户端已关闭"));
    const id = makeId(8);
    const message = Object.assign({ ar: PROTOCOL, id: id, type: type, game: game }, body);
    if (utf8Length(JSON.stringify(message)) > MAX_MESSAGE_BYTES) {
      return Promise.reject(rankError("TOO_LARGE", "要发送的数据太大"));
    }
    return new Promise(function (resolve, reject) {
      pending[id] = { type: type, resolve: resolve, reject: reject, started: Date.now(), timer: null };
      arm(id, timeoutMs);
      transport.send(message).catch(function (failure) {
        const request = settle(id);
        if (request) request.reject(failure);
      });
    });
  }

  function parse(event) {
    let value = event && Object.prototype.hasOwnProperty.call(event, "data") ? event.data : event;
    if (typeof value === "string") {
      if (value.length > MAX_INCOMING_CHARS) return null;
      try {
        value = JSON.parse(value);
      } catch (failure) {
        return null;
      }
    }
    if (isPlainObject(value) && typeof value.payloadText === "string" && value.ar === undefined) {
      try {
        value = JSON.parse(value.payloadText);
      } catch (failure) {
        return null;
      }
    }
    return isPlainObject(value) ? value : null;
  }

  /**
   * 处理一条互联消息。是 kovela-rank 的消息就返回 true（即使已经过期），
   * 否则返回 false，交给应用里的其他模块。
   */
  function handle(event) {
    const message = parse(event);
    if (!message || message.ar !== PROTOCOL) return false;
    if (typeof message.id !== "string" || !REQUEST_ID.test(message.id)) return true;

    if (message.type === "avatar") {
      receiveAvatar(message);
      return true;
    }
    const request = pending[message.id];
    if (!request) return true;
    if (message.type === "wait") {
      const elapsed = Date.now() - request.started;
      arm(message.id, Math.max(0, Math.min(WAIT_EXTEND_MS, MAX_WAIT_MS - elapsed)));
      return true;
    }
    settle(message.id);
    if (message.type === "error") {
      request.reject(
        rankError(
          typeof message.code === "string" ? message.code : "SERVER_ERROR",
          typeof message.message === "string" && message.message ? message.message : "请求失败",
        ),
      );
    } else {
      request.resolve(message);
    }
    return true;
  }

  function rememberPlayer(value) {
    if (!isPlainObject(value) || typeof value.name !== "string") return;
    const next = {
      name: value.name.slice(0, 16),
      avatar: typeof value.avatar === "string" ? value.avatar : "",
      badge: badge(value.badge),
    };
    if (player && player.name === next.name && player.avatar === next.avatar && player.badge === next.badge) return;
    player = next;
    store.set(KEY + "player", next);
    emit("player", currentPlayer());
  }

  function currentPlayer() {
    if (!player) return null;
    return {
      name: player.name,
      avatarHash: player.avatar,
      badge: player.badge,
      avatar: avatars ? avatars.uri(player.avatar) : "",
    };
  }

  // ---------------------------------------------------------------- hello

  function hello() {
    return ready()
      .then(function () {
        return request("hello", { sdk: VERSION });
      })
      .then(function (reply) {
        rememberPlayer(reply.player);
        return {
          ready: reply.ready === true,
          code: typeof reply.code === "string" ? reply.code : "",
          message: typeof reply.message === "string" ? reply.message : "",
          player: currentPlayer(),
          boards: Array.isArray(reply.boards) ? reply.boards : [],
        };
      });
  }

  // ---------------------------------------------------------------- sync

  function progressSection(allowData) {
    const syncProgress = options.progress === true || progress.rev > 0 || progress.dirty;
    if (!syncProgress) return null;
    const section = { base: progress.rev };
    if (allowData && progress.dirty && progress.data) {
      section.data = progress.data;
      section.at = progress.at;
    }
    return section;
  }

  function applyProgress(reply, sent, report) {
    if (!isPlainObject(reply)) return false;
    report.progress = reply.status;
    if (reply.status === "saved" && typeof reply.rev === "number") {
      progress.rev = reply.rev;
      // 发送之后又改过的话，仍然保持「待上传」。
      if (sent && sent.at === progress.at) progress.dirty = false;
      saveProgressRecord();
      return false;
    }
    if (
      (reply.status === "updated" || reply.status === "conflict") &&
      typeof reply.rev === "number" &&
      isPlainObject(reply.data)
    ) {
      const remote = { data: reply.data, at: typeof reply.at === "number" ? reply.at : 0 };
      if (reply.status === "updated" && !progress.dirty) {
        progress = { data: remote.data, rev: reply.rev, at: remote.at, dirty: false };
        saveProgressRecord();
        emit("progress", progress.data);
        return false;
      }
      // 冲突（或者本地在等回复期间改过）：交给游戏合并，以服务端版本为基线重新上传。
      const merged = resolveProgress({ data: progress.data, at: progress.at }, remote);
      progress = {
        data: isPlainObject(merged) ? merged : remote.data,
        rev: reply.rev,
        at: Date.now(),
        dirty: true,
      };
      saveProgressRecord();
      emit("progress", progress.data);
      return true;
    }
    return false;
  }

  function batchMessage(progressPart, fresh, deviceModel) {
    let count = Math.min(batchSize, fresh.length);
    for (;;) {
      const body = { scores: fresh.slice(0, count) };
      if (deviceModel) body.deviceModel = deviceModel;
      if (progressPart) body.progress = progressPart;
      const size = utf8Length(JSON.stringify(body)) + 160;
      if (size <= MAX_MESSAGE_BYTES || count === 0) return body;
      count -= 1;
    }
  }

  function syncOnce(deviceModel, board) {
    const report = {
      accepted: 0,
      duplicate: 0,
      rejected: [],
      remaining: 0,
      boards: {},
      progress: "",
      player: null,
    };
    let round = 0;
    let progressAllowed = true;
    // 这次 sync 已经发过的成绩：回了 retry 的不在同一次 sync 里重发。
    const attempted = {};
    function untried(item) {
      return (board === undefined || item.board === board) && !attempted[item.cid];
    }

    function step() {
      const progressPart = progressAllowed ? progressSection(true) : null;
      progressAllowed = false;
      const body = batchMessage(progressPart, queue.filter(untried), deviceModel);
      if (round > 0 && body.scores.length === 0 && !progressPart) return finish();
      round += 1;
      return request("sync", body).then(function (reply) {
        rememberPlayer(reply.player);
        const sent = {};
        body.scores.forEach(function (item) {
          sent[item.cid] = item;
          attempted[item.cid] = true;
        });
        const done = {};
        let progressed = false;
        (Array.isArray(reply.results) ? reply.results : []).forEach(function (result) {
          if (!isPlainObject(result) || !sent[result.cid]) return;
          const item = sent[result.cid];
          if (result.status === "accepted" || result.status === "duplicate") {
            done[result.cid] = true;
            progressed = true;
            report[result.status] += 1;
            if (typeof result.best === "number") {
              report.boards[item.board] = {
                best: result.best,
                rank: typeof result.rank === "number" ? result.rank : null,
              };
            }
          } else if (result.status === "rejected") {
            done[result.cid] = true;
            progressed = true;
            const rejected = {
              cid: item.cid,
              board: item.board,
              value: item.value,
              reason: typeof result.reason === "string" ? result.reason : "REJECTED",
            };
            report.rejected.push(rejected);
            emit("rejected", rejected);
          }
        });
        if (progressed) {
          queue = queue.filter(function (item) {
            return !done[item.cid];
          });
          saveQueue();
        }
        if (progressPart && applyProgress(reply.progress, progressPart.data ? progressPart : null, report)) {
          progressAllowed = true;
        }
        if (!progressAllowed && !queue.some(untried)) return finish();
        if (round >= MAX_SYNC_ROUNDS) return finish();
        return step();
      });
    }

    function finish() {
      report.remaining = pendingCount(board);
      report.player = currentPlayer();
      return report;
    }

    return step();
  }

  function sync(opts) {
    const board = opts ? opts.board : undefined;
    if (board !== undefined && (typeof board !== "string" || !BOARD.test(board))) {
      return Promise.reject(rankError("BAD_ARGUMENT", "榜单 id 不合法"));
    }
    if (syncing && syncingBoard !== board) {
      return Promise.reject(rankError("SYNC_BUSY", "另一个榜单正在同步"));
    }
    if (!syncing) {
      syncingBoard = board;
      syncing = ready()
        .then(function () { return syncOnce(opts && opts.deviceModel, board); })
        .then(
          function (report) {
            syncing = null;
            return report;
          },
          function (failure) {
            syncing = null;
            throw failure;
          },
        );
    }
    return syncing;
  }

  // ---------------------------------------------------------------- 排行榜

  function decorate(board) {
    return Object.assign({}, board, {
      entries: board.entries.map(function (entry) {
        return Object.assign({}, entry, { avatar: avatars ? avatars.uri(entry.avatarHash) : "" });
      }),
    });
  }

  function normalizeBoard(reply, board, period) {
    const entries = (Array.isArray(reply.entries) ? reply.entries : [])
      .filter(function (entry) {
        return isPlainObject(entry) && typeof entry.r === "number" && typeof entry.s === "number";
      })
      .map(function (entry) {
        return {
          rank: entry.r,
          name: typeof entry.n === "string" ? entry.n.slice(0, 16) : "",
          score: entry.s,
          avatarHash: typeof entry.a === "string" ? entry.a : "",
          badge: badge(entry.b),
          me: entry.me === 1 || entry.me === true,
        };
      });
    const me =
      isPlainObject(reply.me) && typeof reply.me.r === "number"
        ? { rank: reply.me.r, score: reply.me.s }
        : null;
    return {
      board: board,
      period: period,
      deviceModel: typeof reply.deviceModel === "string" ? reply.deviceModel : "",
      total: typeof reply.total === "number" ? reply.total : entries.length,
      entries: entries,
      me: me,
      updatedAt: Date.now(),
    };
  }

  // 一个全榜和一个同型号缓存，不把型号字符串放入存储键。
  function boardKey(board, period, model) {
    return KEY + "board." + board + "." + (period || "all") + (model ? ".model" : "");
  }

  function matchesModel(value, model) {
    return String(value.deviceModel || "").toLowerCase() === String(model || "").toLowerCase();
  }

  function leaderboard(board, opts) {
    opts = opts || {};
    const period = opts.period || "all";
    if (typeof board !== "string" || !BOARD.test(board)) {
      return Promise.reject(rankError("BAD_ARGUMENT", "榜单 id 不合法"));
    }
    if (PERIODS.indexOf(period) < 0) {
      return Promise.reject(rankError("BAD_ARGUMENT", "period 只能是 all、week 或 day"));
    }
    const limit = Math.max(1, Math.min(20, opts.limit || 10));
    return ready()
      .then(function () {
        return request("board", {
          board: board,
          period: period,
          deviceModel: opts.deviceModel || undefined,
          limit: limit,
          around: opts.around === true,
          avatars: !!avatars,
          have: avatars ? avatars.have() : [],
        });
      })
      .then(function (reply) {
        const result = normalizeBoard(reply, board, period);
        if (!matchesModel(result, opts.deviceModel)) {
          throw rankError("MODEL_UNSUPPORTED", "未能获取同型号榜，请更新 Kovela 或切换全部型号");
        }
        store.set(boardKey(board, period, opts.deviceModel), result);
        if (avatars && typeof reply.avatars === "number" && reply.avatars > 0) {
          avatars.sweep();
          const id = reply.id;
          const stream = (streams[id] = {
            board: result,
            remaining: reply.avatars,
            onUpdate: typeof opts.onUpdate === "function" ? opts.onUpdate : null,
            timer: setTimeout(function () {
              delete streams[id];
            }, AVATAR_STREAM_MS),
          });
          stream.id = id;
        }
        return decorate(result);
      });
  }

  function receiveAvatar(message) {
    if (!avatars) return;
    const done = avatars.accept(message);
    if (!done) return;
    done.then(
      function (hash) {
        emit("avatar", hash);
        if (player && player.avatar === hash) emit("player", currentPlayer());
        const stream = streams[message.id];
        if (!stream) return;
        stream.remaining -= 1;
        if (stream.onUpdate) {
          try {
            stream.onUpdate(decorate(stream.board));
          } catch (failure) {
            // 忽略页面回调里的错误。
          }
        }
        if (stream.remaining <= 0) {
          clearTimeout(stream.timer);
          delete streams[message.id];
        }
      },
      function () {},
    );
  }

  function cachedLeaderboard(board, period, deviceModel) {
    return ready()
      .then(function () {
        return store.get(boardKey(board, period, deviceModel));
      })
      .then(function (value) {
        return isPlainObject(value) && Array.isArray(value.entries) && matchesModel(value, deviceModel) ? decorate(value) : null;
      });
  }

  // ---------------------------------------------------------------- 收尾

  function cancelRequests() {
    Object.keys(pending).forEach(function (id) {
      const request = settle(id);
      if (request) request.reject(disposed ? rankError("DISPOSED", "排行榜客户端已关闭") : rankError("CANCELLED", "排行榜请求已取消"));
    });
    Object.keys(streams).forEach(function (id) {
      clearTimeout(streams[id].timer);
      delete streams[id];
    });
  }

  function dispose() {
    disposed = true;
    cancelRequests();
    Object.keys(listeners).forEach(function (name) {
      listeners[name].splice(0);
    });
    transport.close();
  }

  return {
    ready: ready,
    submit: submit,
    best: bestOf,
    pending: pendingCount,
    progress: getProgress,
    saveProgress: saveProgress,
    player: currentPlayer,
    hello: hello,
    sync: sync,
    leaderboard: leaderboard,
    cachedLeaderboard: cachedLeaderboard,
    handle: handle,
    on: on,
    cancelRequests: cancelRequests,
    dispose: dispose,
  };
}
