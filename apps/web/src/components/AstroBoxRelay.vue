<script setup lang="ts">
import { onMounted, ref } from "vue";
import { stamp, useAdmin } from "../admin";
import Pager from "./ConsolePager.vue";

interface Plan {
  plan_id: string;
  title: string;
  sku_ids: string;
}
interface Data {
  plans: Plan[];
  items: {
    order_no: string;
    title: string;
    received_at: number;
    sent_at: number | null;
    attempts: number;
    last_error: string | null;
    next_attempt: number;
    pending: number;
  }[];
  more: boolean;
}
const { call, run, busy, error, notice, page } = useAdmin();
const data = ref<Data>();
const query = ref("");
const title = ref("");
const plan = ref("");
const skus = ref("");

async function load(n: number) {
  data.value = await call<Data>("relay", { page: n, query: query.value });
  page.value = n;
}
onMounted(() => run(() => load(0)));

function edit(row: Plan) {
  title.value = row.title;
  plan.value = row.plan_id;
  skus.value = row.sku_ids;
}
function save() {
  run(async () => {
    let id = plan.value;
    let list = skus.value;
    if (id.startsWith("https://")) {
      const url = new URL(id);
      if (!/^(www\.)?(afdian\.com|ifdian\.net|afdian\.net)$/.test(url.hostname))
        throw new Error("请粘贴爱发电购买链接。");
      id =
        url.searchParams.get("plan_id") ||
        url.pathname.match(/^\/item\/([a-f0-9]{32})\/?$/)?.[1] ||
        "";
      if (!list && url.searchParams.has("sku")) {
        try {
          const rows = JSON.parse(url.searchParams.get("sku")!);
          if (
            !Array.isArray(rows) ||
            !rows.length ||
            !rows.every(
              (s) =>
                typeof s?.sku_id === "string" &&
                /^[a-f0-9]{32}$/.test(s.sku_id),
            )
          )
            throw new Error();
          list = rows.map((s) => s.sku_id).join(",");
        } catch {
          throw new Error("无法读取链接中的 SKU，请直接填写方案和 SKU ID。");
        }
      }
    }
    if (!/^[a-f0-9]{32}$/.test(id))
      throw new Error("请填写爱发电购买链接或 32 位方案 ID。");
    const existing = data.value?.plans.find((p) => p.plan_id === id);
    if (
      !confirm(
        `${existing ? `覆盖「${existing.title}」` : `启用「${title.value}」`}？\n方案：${id}\nSKU：${list || "全部"}\n匹配的原始订单通知将发送至 AstroBox。`,
      )
    )
      return;
    await call("relaySave", { title: title.value, id, skus: list });
    title.value = plan.value = skus.value = "";
    await load(0);
  });
}
function remove(row: Plan) {
  if (!confirm(`移除「${row.title}」并取消其尚未发送的订单？`)) return;
  run(async () => {
    await call("relayRemove", { id: row.plan_id });
    await load(0);
  }, "已移除转发方案");
}
function retry(orderNo: string) {
  run(async () => {
    await call("relayRetry", { orderNo });
    await load(page.value);
  }, "已重新排队，下一分钟重试。");
}
</script>
<template>
  <div class="stack">
    <p class="alert" role="alert" v-if="error">{{ error }}</p>
    <p class="ok" role="status" v-if="notice">{{ notice }}</p>
    <section class="card stack">
      <h2>原生授权方案</h2>
      <p class="muted">
        爱发电 Webhook 继续指向 Kovela。仅转发下列方案的新订单，由 AstroBox
        处理授权，不发送游戏激活私信。
      </p>
      <form class="stack" @submit.prevent="save">
        <div class="split">
          <label
            >商品名称<input
              v-model.trim="title"
              required
              maxlength="60"
              placeholder="表情球"
          /></label>
          <label
            >爱发电购买链接或方案 ID<input
              v-model.trim="plan"
              required
              placeholder="粘贴购买链接或 plan_id"
          /></label>
        </div>
        <label
          >SKU ID（可选）<input
            v-model.trim="skus"
            placeholder="多个用逗号分隔；留空时从链接提取，无 SKU 则转发整个方案"
        /></label>
        <div class="row">
          <button class="primary" :disabled="busy || !data">保存方案</button>
        </div>
      </form>
      <template v-if="data">
        <div v-if="data.plans.length" class="table-wrap">
          <table>
            <thead>
              <tr>
                <th>商品</th>
                <th>方案 ID</th>
                <th>SKU</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="row in data.plans" :key="row.plan_id">
                <td>{{ row.title }}</td>
                <td>{{ row.plan_id }}</td>
                <td class="wrap">{{ row.sku_ids || "全部" }}</td>
                <td>
                  <button :disabled="busy" @click="edit(row)">编辑</button>
                  <button :disabled="busy" @click="remove(row)">移除</button>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
        <p v-else class="muted">尚未配置方案，不会转发订单。</p>
      </template>
    </section>
    <section class="card stack">
      <h2>转发记录</h2>
      <form class="row" @submit.prevent="run(() => load(0))">
        <input
          v-model.trim="query"
          maxlength="32"
          aria-label="订单号"
          placeholder="订单号"
        />
        <button :disabled="busy">{{ query ? "查询" : "刷新" }}</button>
      </form>
      <template v-if="data">
        <div v-if="data.items.length" class="table-wrap">
          <table>
            <thead>
              <tr>
                <th>商品 / 订单</th>
                <th>收到时间</th>
                <th>尝试</th>
                <th>状态</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="row in data.items" :key="row.order_no">
                <td>{{ row.title }}<br />{{ row.order_no }}</td>
                <td>{{ stamp(row.received_at) }}</td>
                <td>{{ row.attempts }}</td>
                <td class="wrap">
                  {{
                    row.sent_at
                      ? `已接收 · ${stamp(row.sent_at)}`
                      : row.last_error || "处理中"
                  }}
                  <div v-if="row.pending && row.last_error" class="muted">
                    下次重试 {{ stamp(row.next_attempt) }}
                  </div>
                </td>
                <td>
                  <button
                    v-if="row.pending && row.last_error"
                    :disabled="busy"
                    @click="retry(row.order_no)"
                  >
                    重试
                  </button>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
        <p v-else class="muted">暂无转发记录</p>
        <Pager
          :busy="busy"
          :more="data.more"
          :page="page"
          @turn="run(() => load($event))"
        />
      </template>
    </section>
  </div>
</template>
