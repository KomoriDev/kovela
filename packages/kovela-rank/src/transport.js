// 互联通道传输层。
//
// interconnect.instance() 是单例，onmessage 全局只有一个。同一个应用里的其他
// 模块（例如 Kovela 激活）也可能挂自己的 onmessage，而且可能比我们晚挂。
// 所以每次发送前都检查一遍：如果 onmessage 不是我们的包装函数，就把当前的
// 处理函数存为「上一个」，再挂上包装函数。不认识的消息原样交给上一个处理函数。
//
// 不要在应用启动时调用 instance()：对端不在时，部分固件会把 JS 线程同步卡到
// 连接超时（约半分钟）。这里只在第一次 send 时才创建连接。

const SEND_RETRIES = 2;
const RETRY_DELAY_MS = 500;

// 互联 send 的 fail 回调，按官方文档第一个参数是字符串，示例却当对象读，
// 异常路径又是 Error。三种形态都取出原文。
function failureText(value) {
  if (typeof value === "string") return value;
  if (!value || typeof value !== "object") return "";
  if (typeof value.data === "string") return value.data;
  if (typeof value.message === "string") return value.message;
  return "";
}

function sendError(data, code) {
  if (code === undefined && data && typeof data === "object") code = data.code;
  const labels = {
    202: "请在 AstroBox 打开 Kovela 插件的排行榜并刷新",
    204: "连接手机超时，请让手环靠近手机后重试",
    1006: "与手机的连接已断开",
  };
  const error = new Error(labels[code] || "发送到手机失败");
  error.code = "SEND_FAILED";
  error.detail = code === undefined ? failureText(data) : code;
  return error;
}

export function interconnectTransport(options) {
  const interconnect = options.interconnect;
  let connection = options.connection || null;
  let handler = null;
  let previous = null;
  let closed = false;

  function wrapper(event) {
    if (handler && handler(event)) return;
    if (typeof previous === "function") previous.call(connection, event);
  }

  function attach() {
    if (!connection) {
      if (!interconnect || typeof interconnect.instance !== "function") {
        const error = new Error("当前设备不支持与手机通信");
        error.code = "NO_CONNECTION";
        throw error;
      }
      connection = interconnect.instance();
    }
    if (connection.onmessage !== wrapper) {
      previous = connection.onmessage || null;
      connection.onmessage = wrapper;
    }
  }

  function send(message) {
    return new Promise(function (resolve, reject) {
      let attempt = 0;
      function deliver() {
        // 玩家退出榜单后，退避中的重试不能再抢回互联回调。
        if (closed) {
          reject(sendError("排行榜连接已关闭"));
          return;
        }
        try {
          attach();
        } catch (failure) {
          reject(failure);
          return;
        }
        try {
          connection.send({
            data: message,
            success: function () {
              resolve();
            },
            fail: function (data, code) {
              if (attempt < SEND_RETRIES) {
                attempt += 1;
                setTimeout(deliver, RETRY_DELAY_MS);
                return;
              }
              reject(sendError(data, code));
            },
          });
        } catch (failure) {
          if (attempt < SEND_RETRIES) {
            attempt += 1;
            setTimeout(deliver, RETRY_DELAY_MS);
            return;
          }
          reject(sendError(failure));
        }
      }
      deliver();
    });
  }

  function onMessage(fn) {
    handler = fn;
  }

  function close() {
    closed = true;
    if (connection && connection.onmessage === wrapper) {
      connection.onmessage = previous;
    }
    handler = null;
    previous = null;
  }

  return { send: send, onMessage: onMessage, close: close };
}
