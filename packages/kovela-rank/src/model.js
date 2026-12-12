// 手环和 Worker 使用同一规则。保留显示用大小写，分组交给 SQLite NOCASE。
const placeholders = [
  "ap", "unknown", "unknownmodel", "unknowndevice", "unknownwatch", "unknownband",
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

// 部分固件的 model 只是 ap，实际商品名在 product。保留原先可用的型号，避免拆榜。
export function watchModel(model, product) {
  return normalizeModel(model) || normalizeModel(product) || "";
}
