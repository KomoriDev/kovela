import type { Env } from "./index";

// 不按 databaseId 分组：免费额度由账户下所有 D1 数据库共享。
const query = `query D1Usage($accountTag: string!, $day: Date!) {
  viewer {
    accounts(filter: { accountTag: $accountTag }) {
      d1AnalyticsAdaptiveGroups(limit: 1, filter: { date_geq: $day, date_leq: $day }) {
        sum { rowsRead rowsWritten }
      }
    }
  }
}`;

interface AnalyticsResponse {
  errors?: unknown[] | null;
  data?: {
    viewer?: {
      accounts?: {
        d1AnalyticsAdaptiveGroups?: { sum?: { rowsRead: number; rowsWritten: number } }[];
      }[];
    };
  };
}

// 只在当前 Worker 实例内短暂复用导入判断，不保存密钥或请求对象。
const decisions = new Map<string, { checkedAt: number; allowed: boolean }>();
const belowThreshold = (rowsRead: number, rowsWritten: number) =>
  rowsRead < 5_000_000 * 0.8 && rowsWritten < 100_000 * 0.8;

async function getTotals(accountTag: string, token: string, day: string, transport: typeof fetch) {
  let result: AnalyticsResponse;
  try {
    const response = await transport("https://api.cloudflare.com/client/v4/graphql", {
      method: "POST",
      redirect: "manual",
      signal: AbortSignal.timeout(6000),
      headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
      body: JSON.stringify({ query, variables: { accountTag, day } }),
    });
    if (!response.ok) return;
    result = await response.json();
  } catch {
    // 上游错误可能带有凭据或账户信息，不能透传。
    return;
  }
  const accounts = result?.data?.viewer?.accounts;
  if (result?.errors != null && (!Array.isArray(result.errors) || result.errors.length)) return;
  if (!Array.isArray(accounts) || accounts.length !== 1) return;
  const groups = accounts[0]?.d1AnalyticsAdaptiveGroups;
  if (!Array.isArray(groups) || groups.length > 1) return;
  // 仅合法的空分组表示当日无记录；账户不可见或缺失字段不能当作零用量。
  if (!groups.length) return { rowsRead: 0, rowsWritten: 0 };
  const sum = groups[0]?.sum;
  if (!sum) return;
  const { rowsRead, rowsWritten } = sum;
  if (
    !Number.isSafeInteger(rowsRead) || rowsRead < 0 ||
    !Number.isSafeInteger(rowsWritten) || rowsWritten < 0
  ) return;
  return { rowsRead, rowsWritten };
}

export async function d1Usage(env: Env, transport: typeof fetch) {
  const account = env.CLOUDFLARE_ACCOUNT_ID?.trim();
  const token = env.CLOUDFLARE_ANALYTICS_TOKEN?.trim();
  if (!account || !token) return { status: "unconfigured" } as const;

  const checkedAt = Math.floor(Date.now() / 1000);
  const day = new Date(checkedAt * 1000).toISOString().slice(0, 10);
  const totals = await getTotals(account, token, day, transport);
  if (!totals) {
    decisions.delete(account);
    return { status: "unavailable" } as const;
  }
  decisions.set(account, {
    checkedAt,
    allowed: belowThreshold(totals.rowsRead, totals.rowsWritten),
  });
  return { status: "ok", checkedAt, ...totals } as const;
}

export async function canImport(env: Env, transport: typeof fetch): Promise<boolean> {
  const account = env.CLOUDFLARE_ACCOUNT_ID?.trim();
  if (!account || !env.CLOUDFLARE_ANALYTICS_TOKEN?.trim()) return true;
  const cached = decisions.get(account);
  const time = Math.floor(Date.now() / 1000);
  if (
    cached &&
    time - cached.checkedAt < 60 &&
    Math.floor(time / 86400) === Math.floor(cached.checkedAt / 86400)
  ) {
    return cached.allowed;
  }
  const usage = await d1Usage(env, transport);
  return usage.status === "ok" && belowThreshold(usage.rowsRead, usage.rowsWritten);
}
