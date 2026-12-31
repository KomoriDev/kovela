<script setup lang="ts">
import { computed, onMounted, onBeforeUnmount, ref } from "vue";
import { stamp, useAdmin } from "../admin";

defineEmits<{ usage: [] }>();
const { call, busy, run, error, notice } = useAdmin();
const names: Record<string, string> = {
  orders: "全量订单",
  missing: "补全历史订单与会员月数",
  sponsors: "赞助者资料",
  plans: "商品与型号",
};
const states: Record<string, string> = {
  idle: "未运行",
  done: "完成",
  paused: "已暂停",
  error: "中断",
  running: "排队 / 同步中",
};
const reasons: Record<string, string> = {
  D1_LIMIT: "D1 用量达到保护阈值或监控不可用，请检查用量后再继续。",
  SYNC_DAILY_LIMIT: "已达到当日批次上限，北京时间 08:00 重置后可继续。",
};
interface Task {
  kind: string;
  state: string;
  processed: number;
  skipped: number;
  total: number | null;
  updated_at: number;
  error: string;
}
interface Info {
  account: string;
  configured: boolean;
  auto_sync: number;
  last_auto: number;
  used: number;
  limit: number;
  tasks: Task[];
}
interface Stats {
  orders: number;
  missing: number;
  estimated: number;
  sponsors: number;
  plans: number;
  webhook: number;
}
const info = ref<Info>();
const stats = ref<Stats>();
const running = computed(() => info.value?.tasks.some(t => t.state === "running"));
const canStart = computed(() => !busy.value && info.value?.configured && info.value.used < info.value.limit);
let timer: number;
async function refresh() {
  info.value = await call<Info>("syncInfo");
}
function update(action: string, body?: unknown) {
  run(async () => {
    await call(action, body);
    stats.value = undefined;
    await refresh();
  });
}
function start(kind: string, resume = false) {
  if (!resume && !window.confirm(`将从头扫描${kind === "all" ? "订单、赞助者和商品" : names[kind]}，消耗 D1 读写额度。确认开始？`)) return;
  update("syncStart", { kind, resume });
}
function loadStats() {
  run(async () => {
    stats.value = await call<Stats>("syncStats");
  });
}
onMounted(() => {
  run(refresh);
  timer = window.setInterval(() => {
    if (running.value && !document.hidden) run(refresh);
  }, 30000);
});
onBeforeUnmount(() => window.clearInterval(timer));
</script>

<template>
  <div class="stack" :aria-busy="busy">
    <p v-if="error" class="alert" role="alert">{{ error }}</p>
    <p v-if="notice" class="ok" role="status">{{ notice }}</p>
    <div class="row">
      <button @click="run(refresh)" :disabled="busy">刷新进度</button>
      <button @click="$emit('usage')">查看 D1 用量</button>
      <button v-if="info && (running || info.auto_sync)" :disabled="busy" @click="update('syncPause', { kind: 'all' })">
        暂停全部并关闭自动同步
      </button>
    </div>
    <template v-if="info">
      <section class="card">
        <div class="row">
          <h2>爱发电创作者 · {{ info.account || "未配置" }}</h2>
          <span class="badge">{{ info.configured ? "凭据已配置" : "缺少凭据" }}</span>
          <button @click="run(async () => { await call('probe') }, '爱发电订单接口连接成功')" :disabled="busy || !info.configured">检测连接</button>
        </div>
        <div class="row">
          <label class="check">
            <input type="checkbox" :checked="!!info.auto_sync" :disabled="busy"
              @change="update('syncSettings', { enabled: info.auto_sync ? 0 : 1 })" />自动同步
          </label>
          <small>最近扫描：{{ stamp(info.last_auto) }}</small>
        </div>
        <p class="muted">每 15 分钟更新近期订单，分批补全历史缺项。不再每天重扫赞助者和商品。关闭不影响订单通知、正常补单和已排队的任务。</p>
      </section>
      <section class="card">
        <div class="row">
          <h2>数据同步</h2>
          <span class="badge">今日已用 {{ info.used }} / {{ info.limit }} 批</span>
          <button v-if="running" :disabled="!canStart" @click="update('syncStep')">处理下一批</button>
        </div>
        <p class="muted">北京时间 08:00 重置批次上限。线上定时任务每分钟推进，关闭页面不会停止。暂停在当前批次结束后生效。</p>
        <div v-for="t in info.tasks" :key="t.kind" class="task">
          <div class="row">
            <h2>{{ names[t.kind] }}</h2>
            <span class="badge">{{ states[t.state] }}</span>
            <button v-if="t.state === 'running'" :disabled="busy" @click="update('syncPause', { kind: t.kind })">暂停</button>
            <template v-else>
              <button v-if="['error', 'paused'].includes(t.state)" :disabled="!canStart" @click="start(t.kind, true)">继续</button>
              <button :disabled="!canStart" @click="start(t.kind)">{{ t.kind === 'missing' ? '立即补全' : '从头同步' }}</button>
            </template>
          </div>
          <p v-if="t.error" class="alert">{{ reasons[t.error] ?? t.error }}</p>
          <progress v-if="t.total" :value="t.processed" :max="t.total" />
          <small>已扫描 {{ t.processed }} / {{ t.total ?? '—' }} · 已写入 {{ t.processed - t.skipped }} · 跳过 {{ t.skipped }} · {{ stamp(t.updated_at) }}</small>
        </div>
        <div class="row">
          <button @click="start('all')" :disabled="!canStart || running">同步全部数据</button>
          <small>依次重扫订单、赞助者、商品，不发私信、不创建授权。</small>
        </div>
      </section>
      <section class="card">
        <div class="row">
          <h2>历史统计</h2>
          <small>每次查询都会扫描历史订单</small>
          <button :disabled="busy || running" @click="loadStats">查询历史统计</button>
        </div>
        <template v-if="stats">
          <div class="metrics">
            <div class="card">已完成订单<strong>{{ stats.orders }}</strong></div>
            <div class="card">未知金额<strong>{{ stats.missing }}</strong></div>
            <div class="card">缺少下单时间<strong>{{ stats.estimated }}</strong></div>
            <div class="card">赞助者<strong>{{ stats.sponsors }}</strong></div>
            <div class="card">已识别商品<strong>{{ stats.plans }}</strong></div>
          </div>
          <small>最近收到成功响应的通知：{{ stamp(stats.webhook) }}</small>
        </template>
      </section>
    </template>
  </div>
</template>
<style scoped>
.task {
  border-top: 1px solid var(--line);
  padding-top: 16px;
  display: grid;
  gap: 8px;
}
.task h2 {
  font-size: 14px;
}
progress {
  width: 100%;
  height: 6px;
  accent-color: var(--accent);
}
</style>
