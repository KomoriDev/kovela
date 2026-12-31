<script lang="ts">
export type D1UsageResult =
  | { status: "ok"; rowsRead: number; rowsWritten: number; checkedAt: number }
  | { status: "unconfigured" | "unavailable" };
</script>

<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { stamp, useAdmin } from "../admin";

const props = defineProps<{ initial?: D1UsageResult }>();
const { call, busy, error, run } = useAdmin();
const usage = ref(props.initial);
const format = new Intl.NumberFormat("zh-CN").format;
const quotas = [
  { key: "rowsRead", label: "读取行数", limit: 5_000_000 },
  { key: "rowsWritten", label: "写入行数", limit: 100_000 },
] as const;
const metrics = computed(() => {
  const result = usage.value;
  if (result?.status !== "ok") return [];
  return quotas.map(({ key, label, limit }) => {
    const used = result[key];
    return {
      label,
      limit,
      used,
      remaining: Math.max(0, limit - used),
      percent: used > 0 && used < limit / 1000 ? "<0.1" : Math.floor((used * 1000) / limit) / 10,
      state: used >= limit ? "exhausted" : used >= limit * 0.8 ? "warning" : "normal",
    };
  });
});

function refresh() {
  return run(async () => {
    usage.value = await call<D1UsageResult>("d1Usage");
  });
}
watch(() => props.initial, (value) => {
  usage.value = value;
  error.value = "";
});
onMounted(() => {
  if (!props.initial) refresh();
});
</script>

<template>
  <section class="card" :aria-busy="busy">
    <div class="row">
      <h2>D1 免费额度</h2>
      <button type="button" :disabled="busy" @click="refresh">
        {{ busy ? "查询中…" : "刷新用量" }}
      </button>
    </div>
    <p class="muted">Cloudflare 全账户 · 每天北京时间 08:00 重置（UTC 00:00）</p>
    <small v-if="error || usage?.status !== 'ok'">
      每日限额：读取 {{ format(quotas[0].limit) }} 行 · 写入 {{ format(quotas[1].limit) }} 行
    </small>
    <p v-if="error || usage?.status === 'unavailable'" class="alert" role="alert">
      暂时无法获取 D1 用量。请检查 Cloudflare 账户 ID 和令牌的账户分析读取权限，稍后重试。
    </p>
    <p v-else-if="usage?.status === 'unconfigured'" class="muted">
      尚未配置 D1 监控。请在 Worker 设置 <code>CLOUDFLARE_ACCOUNT_ID</code>，并将具有
      Account Analytics Read 权限的令牌保存为密钥 <code>CLOUDFLARE_ANALYTICS_TOKEN</code>。
    </p>
    <template v-else-if="usage?.status === 'ok'">
      <div class="gauges" aria-live="polite">
        <div v-for="metric in metrics" :key="metric.label" class="gauge" :class="metric.state">
          <div class="row">
            <h3>{{ metric.label }}</h3>
            <b>
              <template v-if="metric.state === 'exhausted'">已耗尽 · </template>
              <template v-else-if="metric.state === 'warning'">预警 · </template>
              {{ metric.percent }}%
            </b>
          </div>
          <div><strong>{{ format(metric.used) }}</strong> <small>/ {{ format(metric.limit) }}</small></div>
          <progress :aria-label="metric.label" :max="metric.limit" :value="Math.min(metric.used, metric.limit)" />
          <span>剩余 {{ format(metric.remaining) }} 行</span>
        </div>
      </div>
      <p v-if="metrics.some((m) => m.state === 'exhausted')" class="alert" role="alert">
        免费额度已耗尽，D1 查询可能失败。请等待额度重置或升级套餐。
      </p>
      <p v-else-if="metrics.some((m) => m.state === 'warning')" class="warning" role="status">
        用量已达免费额度的 80%，系统将暂停历史导入，保留日常业务所需额度。
      </p>
      <small>查询时间：{{ stamp(usage.checkedAt) }}（北京时间） · Cloudflare 统计可能有延迟</small>
    </template>
  </section>
</template>

<style scoped>
.gauges {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(235px, 100%), 1fr));
  gap: 18px;
}
.gauge {
  display: grid;
  gap: 7px;
  border-top: 1px solid var(--line);
  padding-top: 14px;
  --tone: var(--accent);
}
.warning {
  --tone: #f9c972;
}
p.warning {
  color: var(--tone);
}
.exhausted {
  --tone: #ff9d93;
}
b {
  margin-left: auto;
  color: var(--tone);
}
strong {
  font-size: 24px;
}
progress {
  width: 100%;
  height: 8px;
  accent-color: var(--tone);
}
</style>
