// 成绩显示格式，与服务端 Board.format 对应。

function pad(value, width) {
  let text = String(value);
  while (text.length < width) text = "0" + text;
  return text;
}

/**
 * formatScore(87400) → "87,400"
 * formatScore(83456, "duration_ms") → "1:23.45"
 * formatScore(3.14159, "decimal") → "3.14"
 */
export function formatScore(value, format, unit) {
  if (typeof value !== "number" || !isFinite(value)) return "-";
  let text;
  if (format === "duration_ms") {
    const total = Math.max(0, Math.round(value));
    const hours = Math.floor(total / 3600000);
    const minutes = Math.floor((total % 3600000) / 60000);
    const seconds = Math.floor((total % 60000) / 1000);
    const centis = Math.floor((total % 1000) / 10);
    text =
      (hours > 0 ? hours + ":" + pad(minutes, 2) : String(minutes)) +
      ":" +
      pad(seconds, 2) +
      "." +
      pad(centis, 2);
    return text;
  }
  if (format === "decimal") {
    text = (Math.round(value * 100) / 100).toFixed(2);
  } else {
    const negative = value < 0;
    let digits = String(Math.round(Math.abs(value)));
    let grouped = "";
    while (digits.length > 3) {
      grouped = "," + digits.slice(-3) + grouped;
      digits = digits.slice(0, -3);
    }
    text = (negative ? "-" : "") + digits + grouped;
  }
  return unit ? text + unit : text;
}
