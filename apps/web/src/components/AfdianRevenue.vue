<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { useAdmin, stamp, money, exportCsv } from "../admin";
const { run, busy, error, call } = useAdmin();
type Period = {
  label: string;
  n: number;
  known: number;
  cents: number;
  sku?: string;
  units?: number;
};
type Stats = Period & {
  paid: number;
  free: number;
  redeemed: number;
  estimated: number;
  discounts: number;
};
interface Report {
  periods: Period[];
  current: Stats;
  previous: Stats;
  cohorts: {
    buyers: number;
    repeat_buyers: number;
    newcomers: number;
    new_cents: number;
  };
  days: Period[];
  hours: Period[];
  months: Period[];
  products: Period[];
  skus: Period[];
}
const labels = {
  days: "每日趋势",
  months: "月度报表",
  hours: "小时分布",
  products: "应用与版本",
  skus: "商品型号",
};
const mode = ref<keyof typeof labels>("days"),
  report = ref<Report>();
const today = stamp(Date.now() / 1000).slice(0, 10);
const start = ref(today.slice(0, 8) + "01"),
  end = ref(today),
  range = ref("");
const lines = computed(() => report.value?.[mode.value] ?? []);
const max = computed(() => Math.max(1, ...lines.value.map((l) => l.cents)));
const periods = computed(() =>
  ["今日", "昨日", "本周", "本月", "今年", "累计"].map((label) =>
    report.value!.periods.find((p) => p.label === label)!,
  ),
);
const change = computed(() => {
  const { previous: p, current: c } = report.value!;
  return !p.cents || p.n !== p.known || c.known !== c.n
    ? "—"
    : ((c.cents / p.cents - 1) * 100).toFixed(1) + "%";
});
function load() {
  const from = start.value,
    to = end.value;
  run(async () => {
    report.value = await call<Report>("revenue", {
      start: Date.parse(from + "T00:00:00+08:00") / 1000,
      end: Date.parse(to + "T00:00:00+08:00") / 1000 + 86400,
    });
    range.value = from + " 至 " + to;
  });
}
function download() {
  exportCsv("爱发电 " + labels[mode.value] + " " + range.value, [
    [
      labels[mode.value],
      "SKU",
      "订单数",
      "未知金额单数",
      "已知实付（元）",
      "件数",
    ],
    ...lines.value.map((p) => [
      p.label,
      p.sku ?? "",
      p.n,
      p.n - p.known,
      p.known ? (p.cents / 100).toFixed(2) : "",
      p.units ?? "",
    ]),
  ]);
}
onMounted(load);
</script>
<template>
  <div class="stack" :aria-busy="busy">
    <p class="alert" v-if="error" role="alert">{{ error }}</p>
    <div class="metrics" v-if="report">
      <section class="card" v-for="p in periods" :key="p.label">
        <span>{{ p.label }}实付</span
        ><strong>{{ p.n && !p.known ? "未知" : money(p.cents) }}</strong
        ><small
          >{{ p.n }} 单
          {{ p.known !== p.n ? `· ${p.n - p.known} 单待补` : "" }}</small
        >
      </section>
    </div>
    <form class="row card" @submit.prevent="load">
      <label
        >开始日期<input
          type="date"
          required
          v-model="start"
          :max="end" /></label
      ><label
        >结束日期<input
          type="date"
          required
          v-model="end"
          :max="today" /></label
      ><button
        type="button"
        @click="
          start = today.slice(0, 4) + '-01-01';
          end = today;
          load();
        "
        :disabled="busy"
      >
        今年</button
      ><button class="primary" :disabled="busy">分析区间</button>
    </form>
    <template v-if="report"
      ><section class="card">
        <h2>{{ range }} · 北京时间</h2>
        <div class="metrics">
          <div>
            区间已知实付<strong>{{
              report.current.n && !report.current.known
                ? "未知"
                : money(report.current.cents)
            }}</strong
            ><small>较上一等长区间 {{ change }}</small>
          </div>
          <div>
            付费买家<strong>{{ report.cohorts.buyers }}</strong
            ><small>其中新客 {{ report.cohorts.newcomers }} 人</small>
          </div>
          <div>
            客单价<strong>{{
              report.cohorts.buyers
                ? money(
                    Math.round(report.current.cents / report.cohorts.buyers),
                  )
                : "—"
            }}</strong
            ><small>区间实付 / 付费人数</small>
          </div>
          <div>
            区间复购率<strong>{{
              report.cohorts.buyers
                ? (
                    (report.cohorts.repeat_buyers * 100) /
                    report.cohorts.buyers
                  ).toFixed(1) + "%"
                : "—"
            }}</strong
            ><small>至少两次付费的买家占比</small>
          </div>
        </div>
        <p>
          付费 {{ report.current.paid }} 单 · 零元 {{ report.current.free }} 单
          · 含兑换标记 {{ report.current.redeemed }} 单 · 已知折扣
          {{ money(report.current.discounts) }}
        </p>
        <p>
          新客实付 {{ money(report.cohorts.new_cents) }} · 老客实付
          {{ money(report.current.cents - report.cohorts.new_cents) }} ·
          新客按首次已知付费订单计算
        </p>
        <p class="muted">
          按已同步的爱发电成功订单统计，实付不是税后到账。{{
            report.current.estimated
          }}
          单按入库时间估算，{{
            report.current.n - report.current.known
          }}
          单金额未知，未计入实付。组合订单仅计一次。
        </p>
      </section>
      <section class="card">
        <div class="row">
          <button
            v-for="(label, key) in labels"
            :key="key"
            :class="{ primary: mode === key }"
            @click="mode = key"
          >
            {{ label }}</button
          ><button :disabled="!lines.length" @click="download">导出 CSV</button>
        </div>
        <div class="table-wrap">
          <table>
            <thead>
              <tr>
                <th>{{ labels[mode] }}</th>
                <th>订单数</th>
                <th v-if="mode === 'skus'">件数</th>
                <th>实付金额</th>
                <th>相对最高值</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="l in lines" :key="l.label + l.sku">
                <td class="wrap">
                  {{ l.label }}{{ mode === "hours" ? " 时" : ""
                  }}<br v-if="l.sku" /><small v-if="l.sku">{{ l.sku }}</small>
                </td>
                <td>{{ l.n }}</td>
                <td v-if="mode === 'skus'">{{ l.units ?? "—" }}</td>
                <td>
                  {{ l.known ? money(l.cents) : "未知" }}
                  <small v-if="l.known !== l.n"
                    >（缺 {{ l.n - l.known }} 单）</small
                  >
                </td>
                <td><meter min="0" :max="max" :value="l.cents" /></td>
              </tr>
            </tbody>
          </table>
        </div>
        <p class="muted" v-if="!lines.length">该区间暂无交易</p>
      </section></template
    >
  </div>
</template>
<style scoped>
.metrics strong {
  display: block;
  font-size: 21px;
}
meter {
  width: clamp(110px, 22vw, 400px);
  accent-color: var(--accent);
}
</style>
