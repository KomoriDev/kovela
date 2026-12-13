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
  applications: string[];
  skus: {
    id: string;
    name: string;
    price: number | null;
    stock: number | null;
    matches: { id: string; name: string }[];
  }[];
}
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
        按交易记录与已配置方案识别。当前售价和库存仅供参考，授权档位仍按 Worker
        商品配置生效。
      </p>
    </form>
    <section v-for="p in result?.items" :key="p.plan_id" class="card">
      <div class="row">
        <h2>{{ p.name || "未取得方案名称" }}</h2>
        <span class="badge">{{
          p.applications.join("、") || "未关联应用"
        }}</span>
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
              <td>{{ s.matches.map((m) => m.name).join("、") || "未匹配" }}</td>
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
