<script setup lang="ts">
import { BadgeCheck } from 'lucide-vue-next'
import { useActivation } from '../activation'

defineProps<{ product: string }>()
const { activation: a, locked, act } = useActivation()
</script>

<template>
  <section class="card stack complete" role="status">
    <span class="seal"><BadgeCheck /></span>
    <h1>{{ a.offline ? '离线激活完成' : '激活完成' }}</h1>
    <p>{{ product }} 已经可以在手环上使用了。</p>
    <p v-if="a.message" class="muted">{{ a.message }}</p>
    <button class="btn primary block" :disabled="locked" @click="act(a.offline ? 'offline.leave' : 'activation.reset')">完成</button>
  </section>
</template>

<style scoped>
.complete { text-align: center; overflow-wrap: anywhere; padding-block: 32px 20px; }
.seal { display: grid; place-items: center; margin: 6px auto 12px; width: 80px; height: 80px; border-radius: 50%; background: var(--success-soft); color: var(--success); }
.seal svg { width: 46px; height: 46px; }
.btn { margin-top: 12px; }
@media (prefers-reduced-motion: no-preference) {
  .seal { animation: seal .4s cubic-bezier(.16, 1.5, .5, 1); }
  @keyframes seal { from { opacity: 0; transform: scale(.6); } }
}
</style>
