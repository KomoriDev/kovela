<script setup lang="ts">
import { ref, onMounted, onUnmounted } from "vue";
import { games, watchFaces } from "../data/games";
import NoticeText from "./NoticeText.vue";
const items = ref<
    { title: string; content: string; category: string; product: string }[]
  >([]),
  closed = ref(false);
const catalog = [...games, ...watchFaces];
let timer: number;
async function load() {
  try {
    const response = await fetch("/api/notices");
    if (response.ok) items.value = await response.json();
  } catch {
    /* Optional notices must not block page navigation. */
  }
}
onMounted(() => {
  load();
  timer = window.setInterval(load, 60000);
});
onUnmounted(() => clearInterval(timer));
</script>
<template>
  <aside
    class="bulletin"
    v-if="items.length && !closed"
    aria-label="公告"
    data-lenis-prevent
  >
    <button @click="closed = true" aria-label="关闭公告">×</button>
    <details v-for="(n, i) in items" :key="i">
      <summary>
        {{ n.category }} ·
        {{
          n.product
            ? (catalog.find((p) => p.productId === n.product)?.name ||
                n.product) + " · "
            : ""
        }}{{ n.title }}
      </summary>
      <NoticeText :content="n.content" />
    </details>
  </aside>
</template>
<style scoped>
.bulletin {
  position: fixed;
  bottom: 20px;
  right: 20px;
  width: min(420px, calc(100vw - 40px));
  max-height: 44vh;
  overflow: auto;
  z-index: 40;
  background: #143c32;
  color: white;
  border-radius: 18px;
  padding: 16px 40px 16px 20px;
  box-shadow: 0 10px 40px #1234;
  font-size: 14px;
  line-height: 1.7;
  overflow-wrap: anywhere;
}
.bulletin button {
  position: absolute;
  top: 10px;
  right: 10px;
  background: none;
  border: none;
  font-size: 20px;
}
.bulletin summary {
  cursor: pointer;
  font-weight: 600;
}
</style>
