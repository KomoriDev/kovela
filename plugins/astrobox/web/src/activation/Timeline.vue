<script setup lang="ts">
import { computed } from 'vue'
import { Check, CircleAlert, LoaderCircle } from 'lucide-vue-next'
import { usePlugin } from '../bridge'

const { state } = usePlugin()
const activation = computed(() => state.value!.activation)
const failed = computed(() => activation.value.phase === 'retry')
const steps = ['连接手环', '签发许可证', '写入手环', '同步激活结果']
</script>

<template>
  <section class="card stack" :class="{ failed }" aria-label="激活进度">
    <div class="row between">
      <h2>{{ failed ? '激活未完成' : '正在激活' }}</h2>
      <span class="count">{{ activation.step + 1 }} / {{ steps.length }}</span>
    </div>
    <div class="track" aria-hidden="true">
      <div :style="{ width: `${Math.max(5, (activation.step + (failed ? 0 : 0.5)) / steps.length * 100)}%` }" />
    </div>
    <ol>
      <li v-for="(label, index) in steps" :key="label" class="row"
        :class="{ done: index < activation.step }" :aria-current="index === activation.step ? 'step' : undefined">
        <span class="node" aria-hidden="true">
          <Check v-if="index < activation.step" />
          <CircleAlert v-else-if="index === activation.step && failed" />
          <LoaderCircle v-else-if="index === activation.step" class="spin" />
          <template v-else>{{ index + 1 }}</template>
        </span>
        {{ label }}
        <span class="sr-only">{{ index < activation.step ? '已完成' : index > activation.step ? '未开始' : failed ? '未完成' : '进行中' }}</span>
      </li>
    </ol>
  </section>
</template>

<style scoped>
section { --current: var(--accent); }
.failed { --current: var(--danger); }
.count { color: var(--current); font-variant-numeric: tabular-nums; font-weight: 650; }
.track { height: 5px; background: var(--surface-alt); border-radius: 5px; overflow: hidden; }
.track > div { background: var(--current); height: 100%; border-radius: inherit; }
ol { list-style: none; padding: 0; margin: 0; }
li { position: relative; color: var(--muted); padding: 8px 0; }
li:not(:last-child)::after { content: ''; position: absolute; left: 12px; top: 34px; height: 16px; width: 2px; background: var(--line); }
li.done::after { background: var(--accent); }
.node { display: grid; place-items: center; width: 26px; height: 26px; border-radius: 50%; background: var(--surface-alt); font-size: 13px; }
.done .node { background: var(--accent-soft); color: var(--accent); }
li[aria-current] { color: var(--current); font-weight: 650; }
li[aria-current] .node { background: none; }
@media (prefers-reduced-motion: no-preference) {
  .track > div { transition: width .35s ease; }
  .done .node { animation: appear .28s ease-out; }
  @keyframes appear { from { opacity: 0; transform: scale(.7); } }
}
</style>
