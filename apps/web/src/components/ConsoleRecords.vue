<script setup lang="ts">
import { onMounted, ref, reactive } from "vue";
import { useAdmin, stamp, money, mask, stateNames, exportCsv } from "../admin";
import Pager from "./ConsolePager.vue";
const props = defineProps<{ mode: string }>();
const { call, products, busy, run, error, page, notice } = useAdmin();
interface Order {
  order_no: string;
  products: string;
  payment_status: number;
  buyer_id: string;
  recorded_at: number;
  updated_at: number;
  amount_cents: number | null;
}
interface License {
  license_id: string;
  state: string;
  device_id: string;
  product_name: string;
  issued_at: number;
  first_issued: number;
  updated_at: number;
  edition: string;
  upgrade: number;
  note: string;
  flagged: number;
}
interface Detail {
  purchase: Order;
  events: { at: number; event: string }[];
  items: License[];
  messages: {
    id: string;
    result: string;
    state: string;
    sent_at: number;
    last_error: string;
  }[];
  history: {
    id: number;
    reason: string;
    new_device: string;
    old_device: string;
    at: number;
    product_name: string;
  }[];
}
interface Results {
  items: (Order & License)[];
  more: boolean;
  editions: { id: string; name: string }[];
}
const result = ref<Results>(),
  detail = ref<Detail>(),
  diagnosis = ref<{ name: string; message: string }[]>();
const form = reactive({
  query: "",
  filter: "",
  edition: "",
  state: "",
  from: "",
  to: "",
});
const orderNo = ref(""),
  deviceId = ref(""),
  reason = ref(""),
  transfer = ref("");
const orders = props.mode === "orders";
function params(n: number) {
  return {
    ...form,
    page: n,
    from: form.from ? Date.parse(form.from + "T00:00:00+08:00") / 1000 : 0,
    to: form.to
      ? Date.parse(form.to + "T00:00:00+08:00") / 1000 + 86400
      : 9999999999,
  };
}
async function load(n = 0) {
  result.value = await call<Results>(props.mode, params(n));
  page.value = n;
}
function search(n = 0) {
  detail.value = undefined;
  run(() => load(n));
}
async function show(orderNo: string) {
  detail.value = await call<Detail>("detail", { orderNo });
  transfer.value = deviceId.value = reason.value = "";
  window.scrollTo(0, 0);
}
function act(action: string, data: object, msg: string) {
  const order = detail.value?.purchase.order_no ?? orderNo.value.trim();
  run(async () => {
    await call(action, { orderNo: order, ...data });
    await show(order);
    await load(page.value);
  }, msg);
}
function confirmResend() {
  if (confirm("确认再次发送激活引导私信？"))
    act("resend", {}, "已重新排队，请查看投递状态。");
}
function recheck(no: string) {
  if (!/^\d{16,32}$/.test(no)) {
    error.value = "请填写完整订单号。";
    return;
  }
  if (!confirm("向爱发电重新核单？缺失的授权与引导私信会自动补录。")) return;
  orderNo.value = no;
  act("recheck", {}, "已核验并同步订单");
}
function move(item: License) {
  if (
    !confirm(
      "已核实申请人是买家，确认将授权转到新设备？旧设备已安装的许可证不会失效。",
    )
  )
    return;
  act(
    "transfer",
    {
      licenseId: item.license_id,
      oldDevice: item.device_id,
      deviceId: deviceId.value,
      reason: reason.value,
      confirmed: true,
    },
    "已改绑。请买家在新设备重新激活。",
  );
}
function csv() {
  run(async () => {
    const rows = [
      ["订单号", "买家 ID", "商品", "金额（元）", "入库时间", "付款状态"],
    ];
    const filters = params(0);
    for (let n = 0; ; n++) {
      const data = await call<Results>("orders", { ...filters, page: n });
      for (const o of data.items)
        rows.push([
          o.order_no,
          o.buyer_id,
          o.products,
          o.amount_cents === null ? "" : (o.amount_cents / 100).toFixed(2),
          stamp(o.recorded_at),
          o.payment_status === 2 ? "已付款" : "未完成",
        ]);
      if (!data.more) break;
    }
    exportCsv("Kovela 订单", rows);
  });
}
onMounted(() => {
  if (props.mode !== "diagnosis") search();
});
</script>
<template>
  <div class="stack" :aria-busy="busy">
    <p v-if="error" class="alert" role="alert">{{ error }}</p>
    <p v-if="notice" role="status" class="ok">{{ notice }}</p>
    <template v-if="mode === 'diagnosis'">
      <form
        class="card"
        @submit.prevent="
          diagnosis = undefined;
          run(async () => {
            diagnosis = await call('diagnosis', { orderNo, deviceId });
          });
        "
      >
        <h2>检查订单与设备</h2>
        <p class="muted">
          实时核实付款、商品档位、绑定冲突与升级条件。不会签发许可证或占用设备名额。
        </p>
        <label
          >爱发电订单号<input
            v-model.trim="orderNo"
            required
            pattern="[0-9]{16,32}" /></label
        ><label
          >设备码<input
            v-model.trim="deviceId"
            required
            pattern="[a-f0-9]{64}" /></label
        ><button class="primary" :disabled="busy">开始诊断</button>
      </form>
      <section v-for="d in diagnosis" :key="d.name" class="card">
        <h2>{{ d.name }}</h2>
        {{ d.message }}
      </section>
    </template>
    <template v-else-if="detail">
      <div class="row">
        <button @click="detail = undefined" :disabled="busy">返回列表</button
        ><template v-if="!detail.purchase.order_no.includes(':')"
          ><button :disabled="busy" @click="recheck(detail.purchase.order_no)">
            重新核单</button
          ><button
            v-if="
              detail.messages.some(
                (m) => m.result === 'guide' && m.state === 'sent',
              )
            "
            :disabled="busy"
            @click="confirmResend"
          >
            补发引导私信
          </button></template
        >
      </div>
      <section class="card">
        <h2>
          {{
            detail.purchase.order_no.startsWith("creator:")
              ? "创作者自用"
              : detail.purchase.order_no
          }}
        </h2>
        <p>
          买家 {{ detail.purchase.buyer_id }} ·
          {{
            detail.purchase.payment_status === 2
              ? "已付款 " + money(detail.purchase.amount_cents)
              : detail.purchase.order_no.includes(":")
                ? "非销售授权"
                : "未完成"
          }}
        </p>
        <p class="muted">
          入库 {{ stamp(detail.purchase.recorded_at) }} · 最近更新
          {{ stamp(detail.purchase.updated_at) }}
        </p>
        <p
          v-for="m in detail.messages.filter((m) => m.state !== 'sent')"
          :key="m.id"
        >
          {{ stateNames[m.result] }}私信 · {{ stateNames[m.state] }}
          {{ stamp(m.sent_at) }} {{ m.last_error }}
        </p>
        <details v-if="detail.events.length" open>
          <summary>订单时间线 · 最近 100 条</summary>
          <p v-for="(event, i) in detail.events" :key="i">
            <small>{{ stamp(event.at) }}</small> · {{ event.event }}
          </p>
        </details>
      </section>
      <section class="card" v-for="item in detail.items" :key="item.license_id">
        <div class="row">
          <h2>
            {{ item.product_name }}
            {{ item.edition ? "· " + item.edition : "" }}
            {{ item.upgrade ? "· 升级" : "" }}
          </h2>
          <span class="badge">{{ stateNames[item.state] }}</span>
        </div>
        <p class="mono">
          许可证 {{ item.license_id }}<br />设备码
          {{ item.device_id || "未绑定" }}
        </p>
        <p class="muted">
          首次签发 {{ stamp(item.first_issued) }} · 当前签发
          {{ stamp(item.issued_at) }} · 状态更新 {{ stamp(item.updated_at) }}
        </p>
        <label>内部备注<input v-model="item.note" maxlength="500" /></label>
        <div class="row">
          <label class="check"
            ><input
              type="checkbox"
              v-model="item.flagged"
              :true-value="1"
              :false-value="0"
            />异常授权</label
          ><button
            :disabled="busy"
            @click="
              act(
                'annotate',
                {
                  licenseId: item.license_id,
                  note: item.note,
                  flagged: item.flagged,
                },
                '已保存备注与标记',
              )
            "
          >
            保存备注</button
          ><button
            v-if="item.device_id && detail.purchase.payment_status === 2"
            :disabled="busy"
            @click="
              transfer = transfer === item.license_id ? '' : item.license_id;
              deviceId = reason = '';
            "
          >
            办理换机
          </button>
        </div>
        <form v-if="transfer === item.license_id" @submit.prevent="move(item)">
          <p class="alert">
            此操作无法撤销已安装的离线许可证。升级授权需先在新机绑定基础版本。
          </p>
          <label
            >新设备码<input
              v-model.trim="deviceId"
              required
              pattern="[a-f0-9]{64}" /></label
          ><label
            >换机原因<input
              v-model.trim="reason"
              required
              maxlength="180" /></label
          ><button class="danger" :disabled="busy">核单并确认换机</button>
        </form>
      </section>
      <section class="card" v-if="detail.history.length">
        <h2>换机记录</h2>
        <p v-for="h in detail.history" :key="h.id">
          {{ stamp(h.at) }} · {{ h.product_name }} · {{ mask(h.old_device) }} →
          {{ mask(h.new_device) }} · {{ h.reason }}
        </p>
      </section>
    </template>
    <template v-else>
      <form class="card" @submit.prevent="search()">
        <div class="row">
          <input
            v-model.trim="form.query"
            aria-label="搜索"
            placeholder="订单号 / 买家 ID / 设备码 / 许可证编号"
          /><select
            v-model="form.filter"
            aria-label="商品"
            @change="
              form.edition = '';
              search();
            "
          >
            <option value="">全部商品</option>
            <option
              v-for="p in products"
              :key="p.productId"
              :value="p.productId"
            >
              {{ p.productName }}
            </option></select
          ><select v-model="form.edition" aria-label="档位">
            <option value="">全部档位</option>
            <option v-for="e in result?.editions" :key="e.id" :value="e.id">
              {{ e.name }}
            </option>
          </select>
        </div>
        <div class="row">
          <label>入库起始<input type="date" v-model="form.from" /></label
          ><label>入库截止<input type="date" v-model="form.to" /></label
          ><label
            >授权状态<select v-model="form.state">
              <option value="">全部</option>
              <option
                v-for="k in [
                  'ready',
                  'issued',
                  'activated',
                  'failed',
                  'flagged',
                ]"
                :key="k"
                :value="k"
              >
                {{ stateNames[k] || "异常标记" }}
              </option>
            </select></label
          >
        </div>
        <div class="row">
          <button class="primary" :disabled="busy">查询</button
          ><button v-if="orders" type="button" :disabled="busy" @click="csv">
            导出筛选结果</button
          ><button
            v-if="orders"
            type="button"
            :disabled="busy"
            @click="recheck(form.query)"
          >
            按订单号核单补录
          </button>
        </div>
      </form>
      <section class="card" v-if="result">
        <div class="table-wrap">
          <table>
            <thead>
              <tr>
                <template v-if="orders"
                  ><th>订单号 / 买家</th>
                  <th>商品</th>
                  <th>金额</th>
                  <th>入库时间</th></template
                ><template v-else
                  ><th>授权应用</th>
                  <th>设备</th>
                  <th>状态</th>
                  <th>签发时间</th></template
                >
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="o in result.items" :key="o.license_id || o.order_no">
                <template v-if="orders"
                  ><td>
                    {{ o.order_no }}<br /><small>{{ mask(o.buyer_id) }}</small>
                  </td>
                  <td class="wrap">{{ o.products }}</td>
                  <td>
                    {{
                      o.payment_status === 2 ? money(o.amount_cents) : "未完成"
                    }}
                  </td>
                  <td>{{ stamp(o.recorded_at) }}</td></template
                ><template v-else
                  ><td>{{ o.product_name }} {{ o.flagged ? "· 异常" : "" }}</td>
                  <td class="mono">{{ mask(o.device_id) }}</td>
                  <td>{{ stateNames[o.state] }}</td>
                  <td>{{ stamp(o.issued_at) }}</td></template
                >
                <td>
                  <button :disabled="busy" @click="run(() => show(o.order_no))">
                    详情
                  </button>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
        <p class="muted" v-if="!result.items.length">没有符合条件的记录</p>
        <Pager :busy="busy" :more="result.more" :page="page" @turn="search" />
      </section>
    </template>
  </div>
</template>
