<script setup lang="ts">
import { ref, onMounted } from "vue";
import { useAdmin, stamp, money } from "../admin";
import Pager from "./ConsolePager.vue";
defineEmits<{ sync: [] }>();
interface Plan {
  plan_id: string;
  name: string;
  description: string;
  price_cents: number | null;
  synced_at: number;
  orders: number;
  cents: number | null;
  kind: "kovela" | "astrobox" | "member" | "none";
  applications: string[];
  skus: {
    id: string;
    name: string;
    price: number | null;
    stock: number | null;
    matches: string[];
  }[];
}
const labels = {
  kovela: "Kovela 授权",
  astrobox: "AstroBox 授权",
  member: "会员赞助方案",
  none: "未关联应用",
};
const { busy, error, page, run, call } = useAdmin();
const query = ref(""),
  result = ref<{ items: Plan[]; more: boolean }>();
function load(n = 0) {
  run(async () => {
    result.value = await call("plans", { page: n, query: query.value });
    page.value = n;
  });
}
onMounted(() => load());
</script>
<template>
  <div class="stack">
    <p class="alert" v-if="error">{{ error }}</p>
    <form class="card" @submit.prevent="load()">
      <div class="row">
        <input
          v-model.trim="query"
          aria-label="搜索商品"
          placeholder="方案名称、方案 ID 或 SKU"
        /><button class="primary" :disabled="busy">查询</button
        ><button type="button" @click="$emit('sync')">前往同步</button>
      </div>
      <p class="muted">
        按 Kovela 商品配置和 AstroBox 转发规则识别授权。会员方案不签发应用授权。售价和库存仅供参考。
      </p>
    </form>
    <section v-for="p in result?.items" :key="p.plan_id" class="card">
      <div class="row">
        <h2>{{ p.name || "未取得方案名称" }}</h2>
        <span :class="p.kind === 'none' ? 'muted' : 'badge'">
          {{ labels[p.kind] }}<template v-if="p.applications.length"> · {{ p.applications.join("、") }}</template>
        </span>
      </div>
      <p class="mono">{{ p.plan_id }}</p>
      <p v-if="p.description">{{ p.description }}</p>
      <div class="row">
        <b>方案价 {{ money(p.price_cents) }}</b
        ><small
          >累计 {{ p.orders }} 单 · 已知实付 {{ money(p.cents) }} ·
          {{
            p.synced_at ? "同步于 " + stamp(p.synced_at) : "尚无商品详情"
          }}</small
        >
      </div>
      <div v-if="p.skus.length" class="table-wrap">
        <table>
          <thead>
            <tr>
              <th>型号 / SKU ID</th>
              <th>售价</th>
              <th>库存字段</th>
              <th>识别结果</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="s in p.skus" :key="s.id">
              <td>
                {{ s.name }}<br /><small class="mono">{{ s.id }}</small>
              </td>
              <td>{{ money(s.price) }}</td>
              <td>{{ s.stock ?? "—" }}</td>
              <td v-if="s.matches.length">{{ labels[p.kind] }} · {{ s.matches.join("、") }}</td>
              <td v-else class="muted">{{ p.kind === 'member' ? labels.member : '未匹配' }}</td>
            </tr>
          </tbody>
        </table>
      </div>
    </section>
    <p v-if="result && !result.items.length" class="muted">
      未找到商品，请先同步订单与商品。
    </p>
    <Pager
      v-if="result"
      :page="page"
      :busy="busy"
      :more="result.more"
      @turn="load"
    />
  </div>
</template>
