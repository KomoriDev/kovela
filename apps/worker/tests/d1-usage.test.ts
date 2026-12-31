import { test } from "node:test";
import assert from "node:assert/strict";
import { canImport, d1Usage } from "../src/d1-usage";
import type { Env } from "../src/index";

function environment(account: string, token = "analytics-token"): Env {
  return {
    get DB(): D1Database {
      throw new Error("D1 is unavailable");
    },
    PUBLIC_ORIGIN: "https://example.invalid",
    AFDIAN_USER_ID: "",
    AFDIAN_TOKEN: "",
    LICENSE_SIGNING_SEED: "",
    WEBHOOK_TOKEN: "",
    CLOUDFLARE_ACCOUNT_ID: account,
    CLOUDFLARE_ANALYTICS_TOKEN: token,
  };
}

function analytics(groups: unknown, errors: unknown = null) {
  return Response.json({
    data: { viewer: { accounts: [{ d1AnalyticsAdaptiveGroups: groups }] } },
    errors,
  });
}

test("usage requests one account-wide UTC day, without returning credentials or clamping overages", async (t) => {
  const time = Date.parse("2027-01-01T07:59:59+08:00");
  t.mock.method(Date, "now", () => time);
  const env = environment("account-a");
  const result = await d1Usage(env, async (input, init) => {
    assert.equal(String(input), "https://api.cloudflare.com/client/v4/graphql");
    assert.equal(init?.method, "POST");
    assert.equal(init?.redirect, "manual");
    assert.equal(new Headers(init?.headers).get("Authorization"), "Bearer analytics-token");
    const { query, variables } = JSON.parse(String(init?.body));
    assert.deepEqual(variables, { accountTag: "account-a", day: "2026-12-31" });
    assert.match(query, /date_geq:\s*\$day/);
    assert.match(query, /date_leq:\s*\$day/);
    assert.doesNotMatch(query, /databaseId|dimensions|analytics-token/);
    return analytics([{ sum: { rowsRead: 5_001_230, rowsWritten: 100_000, extra: "private" } }]);
  });
  assert.deepEqual(result, {
    status: "ok",
    checkedAt: time / 1000,
    rowsRead: 5_001_230,
    rowsWritten: 100_000,
  });
});

test("a visible account with no activity has zero usage", async () => {
  const result = await d1Usage(environment("empty"), async () => analytics([], []));
  assert.equal(result.status, "ok");
  assert.equal(result.rowsRead, 0);
  assert.equal(result.rowsWritten, 0);
});

test("missing configuration bypasses analytics and never seeds an import decision", async () => {
  let calls = 0;
  const transport: typeof fetch = async () => {
    calls++;
    return analytics([{ sum: { rowsRead: 5_000_000, rowsWritten: 0 } }]);
  };
  for (const env of [environment("  "), environment("setup", "")]) {
    assert.deepEqual(await d1Usage(env, transport), { status: "unconfigured" });
    assert.equal(await canImport(env, transport), true);
  }
  assert.equal(calls, 0);
  assert.equal(await canImport(environment("setup"), transport), false);
  assert.equal(await canImport(environment("setup", ""), transport), true);
  assert.equal(calls, 1);
});

test("failed, partial or malformed analytics never disclose upstream details or allow imports", async () => {
  const env = environment("private-account");
  const failures: (typeof fetch)[] = [
    async () => { throw new Error("analytics-token"); },
    async () => new Response("private-account", { status: 403 }),
    async () => new Response("not JSON"),
    async () => Response.json({ data: { viewer: { accounts: [] } } }),
    async () => analytics([{ sum: { rowsRead: 1, rowsWritten: 2 } }], [{ message: "private-account" }]),
    async () => analytics(null),
    async () => analytics([{ sum: { rowsRead: 1 } }]),
    async () => analytics([{ sum: { rowsRead: -1, rowsWritten: 2 } }]),
    async () => analytics([{ sum: { rowsRead: 1, rowsWritten: "2" } }]),
  ];
  for (const transport of failures) {
    assert.deepEqual(await d1Usage(env, transport), { status: "unavailable" });
    assert.equal(await canImport(env, transport), false);
  }
  assert.equal(await canImport(env, async () => analytics([])), true);
});

test("the 80% gate is inclusive on either metric; explicit refresh overrides cached decisions", async (t) => {
  t.mock.method(Date, "now", () => Date.UTC(2026, 11, 31, 12));
  const env = environment("threshold");
  let calls = 0;
  const sum = { rowsRead: 3_999_999, rowsWritten: 79_999 };
  const transport: typeof fetch = async () => {
    calls++;
    return analytics([{ sum }]);
  };
  assert.equal(await canImport(env, transport), true);
  sum.rowsRead++;
  await d1Usage(env, transport);
  assert.equal(await canImport(env, transport), false);
  sum.rowsRead = 0;
  sum.rowsWritten++;
  await d1Usage(env, transport);
  assert.equal(await canImport(env, transport), false);
  assert.equal(calls, 3);
  sum.rowsWritten = 0;
  await d1Usage(env, transport);
  assert.equal(await canImport(env, transport), true);
  await d1Usage(env, async () => new Response(null, { status: 503 }));
  sum.rowsRead = 5_000_000;
  assert.equal(await canImport(env, transport), false);
  assert.equal(calls, 5);
});

test("import decisions expire after one minute or at UTC rollover, independently per account", async (t) => {
  let time = Date.parse("2026-12-31T23:58:59Z");
  t.mock.method(Date, "now", () => time);
  const first = environment("first");
  const second = environment("second");
  const low: typeof fetch = async () => analytics([]);
  const high: typeof fetch = async () => analytics([{ sum: { rowsRead: 0, rowsWritten: 90_000 } }]);
  assert.equal(await canImport(first, low), true);
  assert.equal(await canImport(second, high), false);
  time += 59_000;
  assert.equal(await canImport(first, high), true);
  assert.equal(await canImport(second, low), false);
  time += 1000;
  assert.equal(await canImport(first, high), false);
  time += 1000;
  assert.equal(await canImport(first, low), true);
});
