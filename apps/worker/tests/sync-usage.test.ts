import assert from 'node:assert/strict';
import { readFile, readdir } from 'node:fs/promises';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { getPlatformProxy } from 'wrangler';
import { createWorker, type Env } from '../src/index';

const origin = 'https://kovela.example';
const adminKey = 'e'.repeat(64);
function request(action: string, body = {}, key = adminKey) {
  return new Request(`${origin}/api/admin/${action}`, {
    method: 'POST', headers: { Authorization: `Bearer ${key}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
}

test('verified admins can inspect the exhausted account without D1, even for request metrics', async () => {
  const env = {
    get DB(): D1Database { throw new Error('D1 daily quota exceeded'); },
    PUBLIC_ORIGIN: origin, ADMIN_KEY: adminKey, PRODUCTS: [],
    CLOUDFLARE_ACCOUNT_ID: 'quota-test', CLOUDFLARE_ANALYTICS_TOKEN: 'read-only',
  } as Env;
  const worker = createWorker(async () => Response.json({ data: { viewer: { accounts: [{
    d1AnalyticsAdaptiveGroups: [{ sum: {rowsRead: 5_000_000, rowsWritten: 99} }],
  }] } } }));
  const response = await worker.fetch(request('d1Usage'), env, {waitUntil() { assert.fail('D1 metrics'); }} as ExecutionContext);
  assert.equal(response.status, 200);
  assert.equal((await response.json()).rowsRead, 5_000_000);
});

test('progress reads stay bounded with 1000 orders and stopping all tasks survives the next tick', async t => {
  const platform = await getPlatformProxy<Env>({
    configPath: fileURLToPath(new URL('./wrangler.jsonc', import.meta.url)),
    persist: false, remoteBindings: false, envFiles: [],
  });
  t.after(() => platform.dispose());
  const db = platform.env.DB;
  const migrations = new URL('../migrations/', import.meta.url);
  for (const name of (await readdir(migrations)).filter(n => n.endsWith('.sql')).sort()) {
    if (name.startsWith('0026_')) {
      await db.prepare("UPDATE afdian_tasks SET state='running',cursor='12',processed=110 WHERE kind='orders'").run();
    }
    const sql = await readFile(new URL(name, migrations), 'utf8');
    await db.batch(sql.split(';').map(s => s.trim()).filter(Boolean).map(s => db.prepare(s)));
  }
  await db.prepare(`WITH RECURSIVE nums(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM nums WHERE i<1000)
    INSERT INTO purchases(order_no,buyer_id,plan_id,payment_status,updated_at,recorded_at)
    SELECT i,'b','p',2,1,1 FROM nums`).run();
  let reads = 0;
  const measured = {
    prepare: (sql: string) => db.prepare(sql),
    async batch(stmts: D1PreparedStatement[]) {
      const results = await db.batch(stmts);
      for (const result of results) reads += result.meta.rows_read;
      return results;
    },
  };
  const env = {
    DB: measured as D1Database, ADMIN_KEY: adminKey, PUBLIC_ORIGIN: origin,
    AFDIAN_TOKEN: 'test', AFDIAN_USER_ID: 'a'.repeat(32), PRODUCTS: [],
  } as Env;
  const worker = createWorker(async input => {
    assert.ok(String(input).endsWith('/query-order'));
    return Response.json({ ec: 200, data: { list: [], total_page: 1 } });
  });
  const admin = async (action: string, body = {}) => {
    const response = await worker.fetch(request(action, body), env);
    const result = await response.json();
    assert.equal(response.status, 200, JSON.stringify(result));
    return result;
  };
  const info = await admin('syncInfo');
  t.diagnostic(`1000 orders: ${reads} rows read by progress queries`);
  assert.ok(reads > 0 && reads < 20, `progress scanned ${reads} rows`);
  const orders = info.tasks.find((task: {kind: string}) => task.kind === 'orders');
  assert.equal(orders.state, 'paused');
  assert.equal(orders.processed, 110);
  assert.equal((await worker.fetch(request('d1Usage', {}, 'f'.repeat(64)), env)).status, 401);
  assert.equal((await admin('syncStats')).orders, 1000);
  await db.prepare("UPDATE afdian_tasks SET state='running' WHERE kind IN ('orders','sponsors')").run();
  await admin('syncPause', {kind: 'all'});
  await worker.scheduled({cron: '*/15 * * * *'} as ScheduledController, {...env, DB: db});
  const stopped = await admin('syncInfo');
  assert.equal(stopped.auto_sync, 0);
  assert.equal(stopped.tasks.filter((task: {state: string}) => task.state === 'paused').length, 2);
  assert.equal(await db.prepare("SELECT cursor FROM afdian_tasks WHERE kind='orders'").first('cursor'), '12');
  env.CLOUDFLARE_ACCOUNT_ID = 'high-usage';
  env.CLOUDFLARE_ANALYTICS_TOKEN = 'read-only';
  const highUsage = createWorker(async input => {
    assert.equal(String(input), 'https://api.cloudflare.com/client/v4/graphql');
    return Response.json({data: {viewer: {accounts: [{d1AnalyticsAdaptiveGroups: [{
      sum: {rowsRead: 4_000_000, rowsWritten: 0},
    }]}]}}});
  });
  const start = await highUsage.fetch(request('syncStart', {kind: 'orders', resume: true}), env);
  assert.equal(start.status, 200);
  assert.deepEqual(await db.prepare("SELECT state,error,cursor FROM afdian_tasks WHERE kind='orders'").first(),
    {state: 'paused', error: 'D1_LIMIT', cursor: '12'});
  assert.equal((await highUsage.fetch(request('syncStats'), env)).status, 429);
});
