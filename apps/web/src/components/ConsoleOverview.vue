<script setup lang="ts">
import { onMounted, ref, computed } from "vue";
import { RefreshCw, ArrowUpRight } from "lucide-vue-next";
import { useAdmin, stamp, money } from "../admin";
import Pager from "./ConsolePager.vue";
const props = defineProps<{ mode: string }>();
defineEmits<{ go: [id: string] }>();
const { run, busy, error, notice, call, page } = useAdmin();
type Mail = { failed: number; waiting: number; repeated: number };
type Sales = {
  label: string;
  n: number;
  known: number;
  active: number;
  cents: number;
};
interface Summary {
  start: number;
  days: number;
  sales: Sales[];
  trend: (Sales & { day: number })[];
  licenses: { issued: number; players: number; devices: number };
  mail: Mail;
  top: { product_name: string; n: number; active: number }[];
  recent: {
    order_no: string;
    recorded_at: number;
    amount_cents: number | null;
  }[];
}
interface Health {
  ready: boolean;
  mail: Mail;
  games: number;
  sweep?: { ran_at: number; error: string; backfilled: number };
  metrics: {
    route: string;
    n: number;
    failed: number;
    ms: number;
    last: number;
  }[];
  errors: {
    route: string;
    status: number;
    requests: number;
    last_at: number;
  }[];
}
interface Log {
  items: {
    id: number;
    at: number;
    action: string;
    target: string;
    detail: string;
    outcome: string;
  }[];
  more: boolean;
}
const summary = ref<Summary>(),
  health = ref<Health>(),
  log = ref<Log>(),
  days = ref(7),
  query = ref("");
const sales = computed(() =>
  ["今日", "昨日", "本月", "累计"].map((k) =>
    summary.value!.sales.find((s) => s.label === k)!,
  ),
);
const bars = computed(() => {
  const s = summary.value!;
  const max = Math.max(1, ...s.trend.map((t) => t.n));
  return Array.from({ length: s.days }, (_, day) => {
    const t = s.trend.find((r) => r.day === day);
    return {
      label: stamp(s.start + day * 86400).slice(5, 10),
      n: t?.n ?? 0,
      height: ((t?.n ?? 0) * 100) / max,
      cents: t ? (t.known === t.n ? money(t.cents) : "金额不全") : money(0),
    };
  });
});
function load(n = 0) {
  run(async () => {
    if (props.mode === "overview")
      summary.value = await call<Summary>("overview", { days: days.value });
    else if (props.mode === "health")
      health.value = await call<Health>("health");
    else log.value = await call<Log>("audit", { page: n, query: query.value });
    page.value = n;
  });
}
onMounted(() => load());
</script>
<template>
  <div class="stack" :aria-busy="busy">
    <div class="row">
      <template v-if="mode === 'overview'"
        ><button
          v-for="n in [7, 30, 90]"
          :key="n"
          :class="{ primary: days === n }"
          :disabled="busy"
          @click="
            days = n;
            load();
          "
        >
          近 {{ n }} 天
        </button></template
      ><template v-if="mode === 'audit'"
        ><input
          v-model.trim="query"
          placeholder="操作、对象或原因"
          aria-label="搜索日志"
          @keyup.enter="load()" /></template
      ><button :disabled="busy" @click="load()">
        <RefreshCw :size="14" />{{
          busy ? "加载中…" : mode === "audit" ? "查询" : "刷新"
        }}</button
      ><small>北京时间</small>
    </div>
    <p v-if="error" role="alert" class="alert">{{ error }}</p>
    <p class="ok" v-if="notice" role="status">{{ notice }}</p>
    <template v-if="summary">
      <div class="metrics">
        <div class="card" v-for="s in sales" :key="s.label">
          <span class="muted">{{ s.label }}实付 · {{ s.n }} 单</span
          ><strong>{{ s.n && !s.known ? "未知" : money(s.cents) }}</strong
          ><small v-if="s.known !== s.n"
            >另有 {{ s.n - s.known }} 单金额未知</small
          ><small v-else
            >订单激活率
            {{ s.n ? ((s.active / s.n) * 100).toFixed(1) + "%" : "—" }}</small
          >
        </div>
      </div>
      <div class="card">
        <div class="row">
          <h2>订单趋势</h2>
          <small
            >近 {{ summary.days }} 天 ·
            {{ bars.reduce((n, b) => n + b.n, 0) }} 单</small
          >
        </div>
        <div class="chart">
          <div
            v-for="b in bars"
            :key="b.label"
            :title="`${b.label} · ${b.n} 单 · ${b.cents}`"
          >
            <small v-if="summary.days === 7">{{ b.n }}</small
            ><i :style="{ height: b.height + '%' }" />
          </div>
        </div>
        <div class="axis">
          <span>{{ bars[0].label }}</span
          ><span>{{ bars.at(-1)?.label }}</span>
        </div>
        <p class="muted">
          按爱发电订单创建时间统计，未同步时间的记录按入库时间估算。实付不含未知金额、自用和赠送，不代表税后到账。
        </p>
      </div>
      <div class="metrics">
        <div class="card">
          今日首次签发<strong>{{ summary.licenses.issued }}</strong>
        </div>
        <div class="card">
          今日新增设备<strong>{{ summary.licenses.devices }}</strong>
        </div>
        <div class="card">
          累计上榜玩家<strong>{{ summary.licenses.players }}</strong>
        </div>
        <div class="card">
          私信失败待重试<strong :class="{ ok: !summary.mail.failed }">{{
            summary.mail.failed
          }}</strong>
        </div>
      </div>
      <div class="row" v-if="summary.mail.failed">
        <span class="alert"
          >{{ summary.mail.repeated }} 条消息已尝试至少三次</span
        ><button @click="$emit('go', 'delivery')">处理投递</button>
      </div>
      <div class="split">
        <section class="card">
          <h2>应用与档位销量</h2>
          <p v-if="!summary.top.length" class="muted">此期间没有销售记录</p>
          <div v-for="p in summary.top" :key="p.product_name">
            <div class="row">
              <b>{{ p.product_name }}</b
              ><small>{{ p.n }} 份 · 已激活 {{ p.active }}</small>
            </div>
            <meter min="0" :max="summary.top[0].n" :value="p.n" />
          </div>
        </section>
        <section class="card">
          <div class="row">
            <h2>最近订单</h2>
            <button @click="$emit('go', 'orders')">
              全部订单<ArrowUpRight :size="14" />
            </button>
          </div>
          <p class="muted" v-if="!summary.recent.length">尚未收到订单</p>
          <div v-for="o in summary.recent" :key="o.order_no">
            <p class="mono">{{ o.order_no }}</p>
            <small
              >{{ stamp(o.recorded_at) }} · {{ money(o.amount_cents) }}</small
            >
          </div>
        </section>
      </div>
    </template>
    <template v-if="health">
      <div class="metrics">
        <div class="card">D1 数据库<b class="ok">查询成功</b></div>
        <div class="card">
          签发配置<b>{{ health.ready ? "已就绪" : "未就绪" }}</b>
        </div>
        <div class="card">
          已启用排行游戏<b>{{ health.games }} 款</b>
        </div>
        <div class="card">
          消息队列<b
            >排队 {{ health.mail.waiting }} · 失败 {{ health.mail.failed }}</b
          >
        </div>
      </div>
      <section class="card">
        <div class="row">
          <h2>爱发电</h2>
          <button
            :disabled="busy"
            @click="
              run(async () => {
                await call('probe');
              }, '爱发电订单查询成功')
            "
          >
            检测连通性
          </button>
        </div>
        <p>
          最近补单：{{ stamp(health.sweep?.ran_at) }} ·
          {{
            health.sweep?.error ||
            (!health.sweep
              ? "未运行"
              : Date.now() / 1000 - health.sweep.ran_at > 1800
                ? "超过 30 分钟未运行"
                : `已补 ${health.sweep.backfilled} 单`)
          }}
        </p>
        <p>
          最近收到 Webhook：{{
            stamp(health.metrics.find((m) => m.route === "爱发电通知")?.last)
          }}
        </p>
      </section>
      <section class="card">
        <h2>接口监控 · 最近 24 个自然小时</h2>
        <div class="table-wrap">
          <table>
            <thead>
              <tr>
                <th>接口</th>
                <th>请求</th>
                <th>HTTP 失败</th>
                <th>成功率</th>
                <th>平均耗时</th>
                <th>最近请求</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="m in health.metrics" :key="m.route">
                <td>{{ m.route }}</td>
                <td>{{ m.n }}</td>
                <td>{{ m.failed }}</td>
                <td>{{ (((m.n - m.failed) * 100) / m.n).toFixed(1) }}%</td>
                <td>{{ m.ms }} ms</td>
                <td>{{ stamp(m.last) }}</td>
              </tr>
            </tbody>
          </table>
        </div>
        <p class="muted" v-if="!health.metrics.length">暂无请求统计</p>
      </section>
      <section class="card">
        <h2>近期异常 · 按小时汇总</h2>
        <p v-if="!health.errors.length" class="muted">暂无异常</p>
        <p v-for="e in health.errors" :key="e.last_at + e.route + e.status">
          {{ stamp(e.last_at) }} · {{ e.route }} · HTTP {{ e.status }} ·
          {{ e.requests }} 次
        </p>
      </section>
    </template>
    <section v-if="log" class="card">
      <div class="table-wrap">
        <table>
          <thead>
            <tr>
              <th>时间</th>
              <th>操作</th>
              <th>对象</th>
              <th>详情</th>
              <th>结果</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="l in log.items" :key="l.id">
              <td>{{ stamp(l.at) }}</td>
              <td>{{ l.action }}</td>
              <td class="wrap mono">{{ l.target || "—" }}</td>
              <td class="wrap">{{ l.detail || "—" }}</td>
              <td :class="{ ok: l.outcome === '成功' }">{{ l.outcome }}</td>
            </tr>
          </tbody>
        </table>
      </div>
      <p class="muted" v-if="!log.items.length">没有匹配的记录</p>
      <Pager :busy="busy" :page="page" :more="log.more" @turn="load" />
    </section>
  </div>
</template>
<style scoped>
.chart {
  height: 180px;
  display: flex;
  gap: clamp(1px, 0.5vw, 9px);
  background: repeating-linear-gradient(
    0deg,
    var(--line) 0 1px,
    transparent 1px 45px
  );
  padding-top: 22px;
}
.chart div {
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: end;
  flex-direction: column;
  min-width: 0;
}
.chart i {
  min-height: 2px;
  flex-shrink: 0;
  width: 100%;
  max-width: 62px;
  background: linear-gradient(#69e9b9, #267f64);
  border-radius: 5px 5px 0 0;
}
.chart div:hover {
  background: #ffffff0b;
}
.axis {
  display: flex;
  justify-content: space-between;
  color: var(--muted);
  font-size: 12px;
}
meter {
  width: 100%;
  accent-color: var(--accent);
}
</style>
