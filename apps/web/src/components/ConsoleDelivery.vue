<script setup lang="ts">
import { onMounted, ref } from "vue";
import { useAdmin, stamp, stateNames } from "../admin";
import Pager from "./ConsolePager.vue";
const { run, error, notice, busy, call, page } = useAdmin();
interface Message {
  id: string;
  order_no: string;
  result: string;
  state: string;
  last_error: string;
  attempts: number;
  next_attempt: number;
  sent_at: number;
  content: string;
}
interface Data {
  items: Message[];
  more: boolean;
  template: string;
  history: {
    id: number;
    ran_at: number;
    pages: number;
    seen: number;
    backfilled: number;
    error: string;
  }[];
  mail: { sent: number; waiting: number; failed: number; repeated: number };
}
const data = ref<Data>(),
  query = ref(""),
  filter = ref(""),
  content = ref(""),
  recipient = ref(""),
  guide = ref("");
async function load(n: number) {
  const fresh = await call<Data>("delivery", {
    query: query.value,
    filter: filter.value,
    page: n,
  });
  if (!data.value) content.value = fresh.template;
  data.value = fresh;
  page.value = n;
}
function send(action: string, body: object, label: string) {
  if (!confirm(label + "？")) return;
  run(
    async () => {
      await call(action, body);
      await load(page.value);
    },
    action === "retry" || action === "resend"
      ? "已重新排队，请查看投递状态。"
      : label + "完成",
  );
}
onMounted(() =>
  run(async () => {
    await load(0);
    guide.value = (await call<{ guide: string }>("preview")).guide;
  }),
);
</script>
<template>
  <div class="stack">
    <p class="alert" role="alert" v-if="error">{{ error }}</p>
    <p class="ok" role="status" v-if="notice">{{ notice }}</p>
    <template v-if="data"
      ><div class="metrics">
        <div class="card">
          已发送<strong>{{ data.mail.sent }}</strong>
        </div>
        <div class="card">
          排队 / 发送中<strong>{{ data.mail.waiting }}</strong>
        </div>
        <div class="card">
          失败待重试<strong>{{ data.mail.failed }}</strong>
        </div>
      </div>
      <p v-if="data.mail.repeated" class="alert">
        {{ data.mail.repeated }} 条私信已尝试至少 3 次仍未送达，请检查错误原因。
      </p>
      <details class="card">
        <summary>自动补单与历史记录</summary>
        <div class="stack">
          <div class="row">
            <button :disabled="busy" @click="send('sweep', {}, '手动执行补单')">
              立即补单</button
            ><span class="muted">每 15 分钟自动扫描 · 最近 20 次</span>
          </div>
          <div class="table-wrap">
            <table>
              <thead>
                <tr>
                  <th>执行时间</th>
                  <th>扫描页数</th>
                  <th>订单</th>
                  <th>补录</th>
                  <th>结果</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="s in data.history" :key="s.id">
                  <td>{{ stamp(s.ran_at) }}</td>
                  <td>{{ s.pages }}</td>
                  <td>{{ s.seen }}</td>
                  <td>{{ s.backfilled }}</td>
                  <td class="wrap">{{ s.error || "成功" }}</td>
                </tr>
              </tbody>
            </table>
          </div>
          <p v-if="!data.history.length" class="muted">暂无执行记录</p>
        </div>
      </details>
      <details class="card">
        <summary>激活引导模板</summary>
        <div class="split">
          <div class="stack">
            <label
              >新订单私信 · 保留一个 {引导} 插入商品、订单号及说明<textarea
                maxlength="500"
                v-model="content"
              /></label
            ><input
              v-model.trim="recipient"
              placeholder="测试收件人爱发电 ID"
              aria-label="测试收件人"
            />
            <div class="row">
              <button
                :disabled="busy || !recipient"
                @click="send('test', { recipient, content }, '发送测试私信')"
              >
                测试发送</button
              ><button
                class="primary"
                :disabled="busy"
                @click="send('template', { content }, '保存模板')"
              >
                保存模板
              </button>
            </div>
          </div>
          <div>
            <h3>预览</h3>
            <p style="white-space: pre-wrap">
              {{ content.replace("{引导}", guide) }}
            </p>
          </div>
        </div>
      </details>
      <section class="card">
        <h2>投递队列</h2>
        <form class="row" @submit.prevent="run(() => load(0))">
          <input
            v-model.trim="query"
            placeholder="订单号"
            aria-label="订单号"
          /><select v-model="filter" aria-label="投递状态">
            <option value="">全部消息</option>
            <option value="sent">已发送</option>
            <option value="pending">等待发送</option>
            <option value="error">发送失败</option></select
          ><button :disabled="busy">查询</button
          ><button
            type="button"
            :disabled="busy || !data.mail.failed"
            @click="send('retry', { batch: true }, '重试最多 8 条失败私信')"
          >
            批量重试
          </button>
        </form>
        <div class="table-wrap">
          <table>
            <thead>
              <tr>
                <th>订单 / 消息</th>
                <th>状态</th>
                <th>尝试</th>
                <th>发送 / 下次重试</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="m in data.items" :key="m.id">
                <td>
                  <details>
                    <summary>
                      {{ m.order_no }} · {{ stateNames[m.result] }}
                    </summary>
                    <p style="white-space: pre-wrap; max-width: 360px">
                      {{ m.content }}
                    </p>
                  </details>
                </td>
                <td class="wrap">
                  {{ stateNames[m.state] }} {{ m.last_error }}
                </td>
                <td>{{ m.attempts }}</td>
                <td>{{ stamp(m.sent_at || m.next_attempt) }}</td>
                <td>
                  <button
                    v-if="m.state === 'pending'"
                    :disabled="busy"
                    @click="send('retry', { id: m.id }, '重新投递')"
                  >
                    重试</button
                  ><button
                    v-if="m.state === 'sent' && m.result === 'guide'"
                    :disabled="busy"
                    @click="
                      send('resend', { orderNo: m.order_no }, '补发引导私信')
                    "
                  >
                    补发
                  </button>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
        <p class="muted" v-if="!data.items.length">没有符合条件的私信</p>
        <Pager
          :busy="busy"
          :page="page"
          :more="data.more"
          @turn="(n) => run(() => load(n))"
        /></section
    ></template>
  </div>
</template>
