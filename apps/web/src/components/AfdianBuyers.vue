<script setup lang="ts">
import { onMounted, ref, reactive } from "vue";
import { useAdmin, money, mask, stamp, stateNames } from "../admin";
import Pager from "./ConsolePager.vue";
interface Buyer {
  buyer_id: string;
  name: string;
  avatar: string;
  orders: number;
  known: number;
  paid: number;
  cents: number | null;
  nominal_cents: number | null;
  first_order: number;
  last_order: number;
  first_pay: number;
  last_pay: number;
  current_plan: string;
  plans: string;
  apps: number;
  devices: number;
  unissued: number;
  note: string;
}
interface Reply {
  id: number;
  title: string;
  content: string;
}
interface Profile {
  profile: Buyer;
  orders: {
    order_no: string;
    title: string;
    amount_cents: number | null;
    sale_at: number;
    remark: string;
  }[];
  licenses: {
    license_id: string;
    device_id: string;
    product_name: string;
    state: string;
    issued_at: number;
    order_no: string;
  }[];
  messages: {
    id: string;
    state: string;
    content: string;
    created_at: number;
    order_no: string;
    error: string;
  }[];
  replies: Reply[];
  more: boolean;
}
const { busy, run, error, notice, page, call } = useAdmin();
const query = ref(""),
  filter = ref(""),
  sort = ref("latest");
const groups: Record<string, string> = {
  sponsor: "爱发电赞助者",
  new: "近 30 天新买家",
  repeat: "多次付费",
  high: "实付满 100 元",
  multiple: "多设备",
  unissued: "含未签发授权",
  redeem: "仅零元订单",
  inactive: "90 天未下单",
};
const result = ref<{ items: Buyer[]; more: boolean }>(),
  detail = ref<Profile>(),
  index = ref(0);
const order = ref(""),
  body = ref(""),
  draft = reactive<Reply>({ id: 0, title: "", content: "" });
function list(n = 0) {
  run(async () => {
    const data = await call<{ items: Buyer[]; more: boolean }>("buyers", {
      query: query.value,
      filter: filter.value,
      sort: sort.value,
      page: n,
    });
    result.value = data;
    page.value = n;
    detail.value = undefined;
  });
}
async function open(buyerId: string, n = 0) {
  const data = await call<Profile>("buyer", { buyerId, page: n });
  if (detail.value?.profile.buyer_id !== buyerId) {
    body.value = order.value = "";
    resetReply();
  }
  detail.value = data;
  index.value = n;
}
function update(action: string, input: object, msg: string) {
  const buyerId = detail.value!.profile.buyer_id;
  run(async () => {
    await call(action, { ...input, buyerId });
    resetReply();
    await open(buyerId, index.value);
  }, msg);
}
function resetReply() {
  draft.title = draft.content = "";
  draft.id = 0;
}
function remove(id: number) {
  if (confirm("删除这条快捷回复？")) update("replyRemove", { id }, "已删除");
}
function insert(r: Reply) {
  const name = detail.value!.profile.name || "您好";
  if (r.content.includes("{订单号}") && !order.value) {
    error.value = "请先选择关联订单。";
    return;
  }
  error.value = "";
  body.value = r.content
    .replaceAll("{昵称}", () => name)
    .replaceAll("{订单号}", () => order.value);
}
function send() {
  const buyer = detail.value!.profile;
  const content = body.value.trim();
  if (
    !content ||
    busy.value ||
    !confirm(
      `确认向 ${buyer.name || "买家"}（${mask(buyer.buyer_id)}）发送以下私信？\n\n${content}`,
    )
  )
    return;
  const id = crypto.randomUUID();
  run(async () => {
    try {
      await call("supportSend", {
        id,
        buyerId: buyer.buyer_id,
        orderNo: order.value,
        content,
        confirmed: true,
      });
      body.value = "";
    } finally {
      await open(buyer.buyer_id);
    }
  }, "私信已发送");
}
onMounted(() => list());
</script>
<template>
  <div class="stack" :aria-busy="busy">
    <p class="alert" role="alert" v-if="error">{{ error }}</p>
    <p class="ok" role="status" v-if="notice">{{ notice }}</p>
    <template v-if="!detail"
      ><form class="card" @submit.prevent="list()">
        <div class="row">
          <input
            aria-label="搜索买家"
            v-model.trim="query"
            placeholder="昵称 / 买家 ID / 方案 / 备注"
          /><select aria-label="买家分组" v-model="filter">
            <option value="">全部买家与赞助者</option>
            <option v-for="(label, key) in groups" :key="key" :value="key">
              {{ label }}
            </option></select
          ><select v-model="sort" aria-label="排序">
            <option value="latest">最近下单</option>
            <option value="paid">累计实付</option></select
          ><button :disabled="busy" class="primary">查询</button>
        </div>
        <p class="muted">
          以爱发电买家 ID
          关联，按已同步的订单统计实付。头像和赞助方案来自赞助者同步。
        </p>
      </form>
      <section v-if="result" class="card">
        <div class="table-wrap">
          <table>
            <thead>
              <tr>
                <th>买家</th>
                <th>订单 / 实付</th>
                <th>当前方案</th>
                <th>应用 / 设备</th>
                <th>最近购买</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="p in result.items" :key="p.buyer_id">
                <td>
                  <div class="row">
                    <img
                      v-if="p.avatar"
                      :src="p.avatar"
                      referrerpolicy="no-referrer"
                      loading="lazy"
                      width="34"
                      height="34"
                      alt=""
                    />
                    <div>
                      {{ p.name || "昵称未同步" }}<br /><small class="mono">{{
                        mask(p.buyer_id)
                      }}</small>
                    </div>
                  </div>
                </td>
                <td>
                  {{ p.orders }} 单 · {{ money(p.cents)
                  }}<small v-if="p.known < p.orders">（不全）</small>
                </td>
                <td>{{ p.current_plan || "—" }}</td>
                <td>{{ p.apps }} 款 / {{ p.devices }} 台</td>
                <td>{{ stamp(p.last_order) }}</td>
                <td>
                  <button :disabled="busy" @click="run(() => open(p.buyer_id))">
                    买家档案
                  </button>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
        <p v-if="!result.items.length" class="muted">
          无匹配记录，可在「账号与同步」同步历史订单及赞助者。
        </p>
        <Pager
          :page="page"
          :more="result.more"
          :busy="busy"
          @turn="list"
        /></section
    ></template>
    <template v-else
      ><div class="row">
        <button :disabled="busy" @click="list(page)">返回买家列表</button
        ><button
          @click="run(() => open(detail!.profile.buyer_id, index))"
          :disabled="busy"
        >
          刷新档案
        </button>
      </div>
      <section class="card">
        <div class="row">
          <img
            v-if="detail.profile.avatar"
            :src="detail.profile.avatar"
            width="50"
            height="50"
            referrerpolicy="no-referrer"
            alt=""
          />
          <h2>{{ detail.profile.name || "未同步昵称" }}</h2>
          <code>{{ detail.profile.buyer_id }}</code>
        </div>
        <div class="metrics">
          <div>
            累计实付<br /><strong>{{ money(detail.profile.cents) }}</strong
            ><small v-if="detail.profile.orders > detail.profile.known">
              有未补齐金额</small
            >
          </div>
          <div>
            订单数<br /><strong>{{ detail.profile.orders }}</strong>
          </div>
          <div>
            已购应用<br /><strong>{{ detail.profile.apps }}</strong>
          </div>
          <div>
            绑定设备<br /><strong>{{ detail.profile.devices }}</strong>
          </div>
        </div>
        <p>
          首单 {{ stamp(detail.profile.first_order) }} · 最近下单
          {{ stamp(detail.profile.last_order) }}
        </p>
        <p class="muted">
          平台累计赞助
          {{ money(detail.profile.nominal_cents) }}（折扣前，可能含兑换） ·
          当前方案 {{ detail.profile.current_plan || "—" }}<br />首次赞助
          {{ stamp(detail.profile.first_pay) }} · 最近赞助
          {{ stamp(detail.profile.last_pay) }}
        </p>
        <div class="row">
          <span
            v-for="plan in JSON.parse(detail.profile.plans || '[]')"
            :key="plan.id"
            class="badge"
            >{{ plan.name }} ·
            {{ plan.permanent ? "永久" : stamp(plan.expires) }}</span
          >
        </div>
        <form
          class="row"
          @submit.prevent="
            update('buyerNote', { note: detail!.profile.note }, '备注已保存')
          "
        >
          <input
            v-model="detail.profile.note"
            placeholder="内部备注，仅后台可见"
            maxlength="500"
          /><button :disabled="busy">保存备注</button>
        </form>
      </section>
      <section class="card">
        <h2>购买与授权</h2>
        <div class="table-wrap">
          <table>
            <thead>
              <tr>
                <th>商品 / 订单号</th>
                <th>下单时间</th>
                <th>实付</th>
                <th>订单留言</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="o in detail.orders" :key="o.order_no">
                <td>
                  {{ o.title }}<br /><small class="mono">{{
                    o.order_no
                  }}</small>
                </td>
                <td>{{ stamp(o.sale_at) }}</td>
                <td>{{ money(o.amount_cents) }}</td>
                <td class="wrap">{{ o.remark || "—" }}</td>
              </tr>
            </tbody>
          </table>
        </div>
        <p class="muted" v-if="!detail.orders.length">本页无购买记录</p>
        <div v-for="l in detail.licenses" :key="l.license_id">
          <b>{{ l.product_name }} · {{ stateNames[l.state] }}</b>
          <p class="mono">
            {{ l.order_no }} · 设备 {{ mask(l.device_id) }} · 签发
            {{ stamp(l.issued_at) }}
          </p>
        </div>
      </section>
      <section class="card">
        <h2>售后私信</h2>
        <p class="muted">
          只向当前买家发送，未接入收件箱。快捷回复支持 {昵称} 和
          {订单号}，插入后请核对正文。
        </p>
        <select v-model="order" aria-label="关联订单">
          <option value="">不关联订单</option>
          <option
            v-for="o in detail.orders"
            :key="o.order_no"
            :value="o.order_no"
          >
            {{ o.title }} · {{ o.order_no }}
          </option>
        </select>
        <div v-for="r in detail.replies" :key="r.id" class="row">
          <button @click="insert(r)">插入 · {{ r.title }}</button
          ><button @click="Object.assign(draft, r)">编辑</button
          ><button class="danger" :disabled="busy" @click="remove(r.id)">
            删除
          </button>
        </div>
        <details :open="!!draft.id">
          <summary>管理快捷回复</summary>
          <form @submit.prevent="update('replySave', draft, '快捷回复已保存')">
            <input
              v-model.trim="draft.title"
              maxlength="48"
              placeholder="快捷回复名称"
              required
            /><textarea
              v-model="draft.content"
              maxlength="500"
              placeholder="模板正文"
              required
            />
            <div class="row">
              <button :disabled="busy">保存快捷回复</button
              ><button type="button" @click="resetReply">清空</button>
            </div>
          </form>
        </details>
        <textarea
          v-model="body"
          maxlength="500"
          :disabled="busy"
          placeholder="发给当前买家的私信正文"
        />
        <div class="row">
          <button
            class="primary"
            :disabled="busy || !body.trim()"
            @click="send"
          >
            确认并发送</button
          ><small>{{ body.length }} / 500</small>
        </div>
      </section>
      <section class="card">
        <h2>历史发送记录</h2>
        <details v-for="m in detail.messages" :key="m.id">
          <summary>
            {{ stamp(m.created_at) }} ·
            {{ m.state === "failed" ? "未确认送达" : stateNames[m.state] }} ·
            {{ m.order_no || "售后消息" }}
          </summary>
          <p style="white-space: pre-wrap">{{ m.content }}</p>
          <small>{{ m.error }}</small>
        </details>
        <p v-if="!detail.messages.length" class="muted">本页暂无私信记录</p>
      </section>
      <Pager
        :page="index"
        :more="detail.more"
        :busy="busy"
        @turn="(n) => run(() => open(detail!.profile.buyer_id, n))"
    /></template>
  </div>
</template>
<style scoped>
img {
  border-radius: 50%;
  object-fit: cover;
  background: var(--field);
}
.metrics strong {
  font-size: 22px;
}
</style>
