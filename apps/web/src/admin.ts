import { inject, ref, type InjectionKey } from "vue";
import type { PublicConfig } from "@kovela/protocol";
export const consoleKey: InjectionKey<{
  readonly products: PublicConfig["products"];
  call<T>(action: string, body?: unknown): Promise<T>;
}> = Symbol("console");
export function useAdmin() {
  const api = inject(consoleKey)!;
  const busy = ref(false),
    error = ref(""),
    notice = ref(""),
    page = ref(0);
  async function run(task: () => Promise<void>, message = "") {
    if (busy.value) return;
    busy.value = true;
    error.value = notice.value = "";
    try {
      await task();
      notice.value = message;
    } catch (e) {
      error.value = e instanceof Error ? e.message : "请求失败";
    } finally {
      busy.value = false;
    }
  }
  return { ...api, busy, error, notice, page, run };
}
export function stamp(time?: number | null) {
  return time
    ? new Date((time + 28800) * 1000)
        .toISOString()
        .slice(0, 19)
        .replace("T", " ")
    : "—";
}
export const money = (cents: number | null) =>
  cents === null ? "未知" : `¥${(cents / 100).toFixed(2)}`;
export const mask = (s?: string) =>
  s ? s.slice(0, 6) + "…" + s.slice(-5) : "—";
export const stateNames: Record<string, string> = {
  issued: "已签发",
  activated: "已激活",
  failed: "安装失败",
  ready: "待签发",
  sent: "已发送",
  pending: "待发送",
  sending: "发送中",
  guide: "激活引导",
};
export function exportCsv(name: string, rows: (string | number | null)[][]) {
  const data = rows
    .map((row) =>
      row
        .map((v) => {
          const s = String(v ?? "");
          return (
            '"' +
            (/^[\s=+@-]|^\d{15}/.test(s) ? "'" : "") +
            s.replaceAll('"', '""') +
            '"'
          );
        })
        .join(","),
    )
    .join("\r\n");
  const a = document.createElement("a");
  a.href = URL.createObjectURL(
    new Blob(["\ufeff", data], { type: "text/csv;charset=utf-8" }),
  );
  a.download = name + ".csv";
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}
