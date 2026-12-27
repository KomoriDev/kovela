<script setup lang="ts">
import { onMounted, onBeforeUnmount, ref } from "vue";
import { stamp, useAdmin } from "../admin";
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
  orders: number;
  missing: number;
  estimated: number;
  sponsors: number;
  plans: number;
  webhook: number;
  auto_sync: number;
  last_auto: number;
  tasks: Task[];
}
const info = ref<Info>(),
  connected = ref(false);
let timer: number,
  closed = false;
async function refresh() {
  const result = await call<Info>("syncInfo");
  info.value = result;
  window.clearTimeout(timer);
  if (!closed && result.tasks.some((t) => t.state === "running"))
    timer = window.setTimeout(advance, 1800);
}
function advance() {
  if (closed) return;
  if (busy.value) {
    timer = window.setTimeout(advance, 1800);
    return;
  }
  run(async () => {
    await call("syncStep");
    await refresh();
  });
}
function start(kind: string, resume = false) {
  run(async () => {
    await call("syncStart", { kind, resume });
    await refresh();
  });
}
function pause(kind: string) {
  run(async () => {
    await call("syncPause", { kind });
    await refresh();
  });
}
function probe() {
  connected.value = false;
  run(async () => {
    await call("probe");
    connected.value = true;
  }, "爱发电订单接口连接成功");
}
onMounted(() => run(refresh));
onBeforeUnmount(() => {
  closed = true;
  clearTimeout(timer);
});
</script>
<template>
  <div class="stack" :aria-busy="busy">
    <p v-if="error" class="alert" role="alert">{{ error }}</p>
    <p v-if="notice" class="ok" role="status">{{ notice }}</p>
    <div class="row">
      <button @click="run(refresh)" :disabled="busy">刷新进度</button
      ><button @click="probe" :disabled="busy || !info?.configured">
        检测连接</button
      ><button
        class="primary"
        @click="start('all')"
        :disabled="
          busy ||
          !info?.configured ||
          info.tasks.some((t) => t.state === 'running')
        "
      >
        同步全部数据
      </button>
    </div>
    <template v-if="info"
      ><section class="card">
        <div class="row">
          <h2>爱发电创作者 · {{ info.account || "未配置" }}</h2>
          <span class="badge">{{
            connected ? "已连接" : info.configured ? "凭据已配置" : "缺少凭据"
          }}</span>
        </div>
        <p class="muted">
          使用 Worker 的 AFDIAN_USER_ID 与
          AFDIAN_TOKEN，密钥不返回浏览器。最近收到成功响应的通知：{{
            stamp(info.webhook)
          }}。
        </p>
        <div class="row">
          <label class="check"
            ><input
              type="checkbox"
              :checked="!!info.auto_sync"
              :disabled="busy"
              @change="
                run(async () => {
                  await call('syncSettings', {
                    enabled: info!.auto_sync ? 0 : 1,
                  });
                  await refresh();
                })
              "
            />自动同步</label
          ><small>最近扫描：{{ stamp(info.last_auto) }}</small>
        </div>
        <p class="muted">
          会员开通或续费在收到通知并核单后更新。每 15 分钟扫描近期订单，分批补全历史订单的金额、时间、方案类型和会员月数。赞助者和商品首次同步后每天更新。关闭不影响订单通知、正常发货和已排队的任务。
        </p>
      </section>
      <div class="metrics">
        <div class="card">
          已完成订单<strong>{{ info.orders }}</strong>
        </div>
        <div class="card">
          未知金额<strong>{{ info.missing }}</strong>
        </div>
        <div class="card">
          缺少下单时间<strong>{{ info.estimated }}</strong>
        </div>
        <div class="card">
          赞助者<strong>{{ info.sponsors }}</strong>
        </div>
        <div class="card">
          已识别商品<strong>{{ info.plans }}</strong>
        </div>
      </div>
      <section class="card">
        <h2>数据同步</h2>
        <p class="muted">
          同步全部按订单、赞助者、商品顺序执行。仅更新报表资料，不发私信、不创建授权。页面关闭后由线上定时任务继续。暂停在当前批次结束后生效。
        </p>
        <div v-for="t in info.tasks" :key="t.kind" class="task">
          <div class="row">
            <h2>{{ names[t.kind] }}</h2>
            <span :class="t.error ? 'alert' : 'muted'"
              >{{ states[t.state] }} {{ t.error }}</span
            ><button
              v-if="t.state === 'running'"
              :disabled="busy"
              @click="pause(t.kind)"
            >
              暂停</button
            ><template v-else
              ><button
                v-if="['error', 'paused'].includes(t.state)"
                :disabled="busy"
                @click="start(t.kind, true)"
              >
                继续</button
              ><button
                :disabled="busy || !info.configured"
                @click="start(t.kind)"
              >
                {{ t.kind === "missing" ? "立即补全" : "从头同步" }}
              </button></template
            >
          </div>
          <progress v-if="t.total" :value="t.processed" :max="t.total" /><small
            >已扫描 {{ t.processed }} / {{ t.total ?? '—' }} · 已写入 {{ t.processed - t.skipped }} · 跳过 {{ t.skipped }} · {{ stamp(t.updated_at) }}</small
          >
        </div>
      </section></template
    >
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
