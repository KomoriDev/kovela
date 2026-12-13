// 手环和 Worker 使用同一规则。保留显示用大小写，分组交给 SQLite NOCASE。
const placeholders = [
  "ap", "devproduct", "unknown", "unknownmodel", "unknowndevice", "unknownwatch", "unknownband",
  "na", "none", "null", "undefined", "default", "generic", "device", "model",
  "watch", "band", "smartwatch", "smartband", "wearable", "未识别", "未识别型号",
  "未识别设备", "未知", "未知设备", "未知型号", "未上报", "无", "暂无", "手环", "手表", "设备", "通用",
];

/**
 * 空串表示全部型号。无效筛选不能静默回退成全榜。
 * @param {unknown} raw
 * @param {boolean} [filter]
 * @returns {string | null}
 */
export function normalizeModel(raw, filter = false) {
  if (raw === undefined) return "";
  if (typeof raw !== "string") return null;
  const name = raw.replace(/[ \u00a0\u3000]+/g, " ").replace(/^ | $/g, "");
  if (!name) return "";
  if (name.length > 64 || /[^A-Za-z0-9\u3400-\u9fff ._+()（）/,:，：·&'’#-]/.test(name)) return null;
  const key = name.replace(/[ ._/-]/g, "").toLowerCase();
  if (!/[a-z0-9\u3400-\u9fff]/.test(key) || placeholders.indexOf(key) !== -1) return filter ? null : "";
  return name;
}

// 只映射已确认的完整代号，不能把任意产品 ID 或设备别名当作型号。
// https://github.com/hrk666666/firmware-archives-public#手环
const productNames = {
  "miwear.watch.n66cn": "Xiaomi Smart Band 9",
  "miwear.watch.n66gl": "Xiaomi Smart Band 9",
  "miwear.watch.n66nfc": "Xiaomi Smart Band 9 NFC",
  "miwear.watch.n67cn": "Xiaomi Smart Band 9 Pro",
  "miwear.watch.o66cn": "Xiaomi Smart Band 10",
  "miwear.watch.o66nfc": "Xiaomi Smart Band 10 NFC",
  "miwear.watch.p67cn": "Xiaomi Smart Band 10 Pro",
  "miwear.watch.q66cn": "Xiaomi Smart Band 11",
  "miwear.watch.q66nfc": "Xiaomi Smart Band 11 NFC",
  "lchz.watch.n65": "REDMI Watch 4",
  "miwear.watch.o65": "REDMI Watch 5",
  "miwear.watch.p65": "REDMI Watch 6",
  "mijia.watch.n62": "Xiaomi Watch S3",
  "mijia.watch.o62": "Xiaomi Watch S4",
  "miwear.watch.o63": "Xiaomi Watch S4 41mm",
  "miwear.watch.p62": "Xiaomi Watch S5 46mm",
};

function productName(code) {
  if (typeof code !== "string") return "";
  const name = productNames[code.trim().toLowerCase()];
  return typeof name === "string" ? name : "";
}

// 先保留已有的有效型号，避免固件提供扩展字段后拆榜。
export function watchModel(model, product, deviceModel, miProductId) {
  const name = normalizeModel(model) || normalizeModel(product);
  if (name) return name;
  const extra = normalizeModel(deviceModel);
  return productName(extra) || extra || productName(miProductId);
}

// 缓存在游戏会话中。页面可见时应用级定时器可能挂起，使用页面的定时器。
export function createDeviceReader() {
  let cached;
  return function readDevice(device, schedule, cancel) {
    if (cached) return Promise.resolve(cached);
    if (!device || typeof device.getInfo !== "function") return Promise.resolve({model: ""});
    return new Promise(function (resolve) {
      function attempt(retry) {
        let finished = false;
        const timer = schedule(failed, 2200);
        function done(info) {
          if (finished) return;
          finished = true;
          cancel(timer);
          if (!info) {
            if (retry) return attempt(false);
            return resolve({model: ""});
          }
          const result = {
            model: watchModel(info.model, info.product, info.deviceModel, info.miProductId),
            screenWidth: info.screenWidth,
            screenHeight: info.screenHeight,
            screenShape: info.screenShape,
          };
          if (result.model) cached = result;
          resolve(result);
        }
        function failed() { done(null); }
        try {
          device.getInfo({success: done, fail: failed});
        } catch (error) {
          failed();
        }
      }
      attempt(true);
    });
  };
}
