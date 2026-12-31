<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { CircleAlert, CircleCheck, Info, LoaderCircle, X } from 'lucide-vue-next'
import type { RankSnapshot } from '../rank'

const props = defineProps<{ rank: RankSnapshot; sticky?: boolean }>()
const dismissed = ref(false)
const processing = computed(() => props.rank.busy && !props.rank.loadingBoard && !props.rank.refreshing)
watch([() => props.rank.message, processing], () => { dismissed.value = false })
</script>

<template>
  <p v-if="rank.storageError" class="notice danger row" role="alert"><CircleAlert />{{ rank.storageError }}</p>
  <p v-if="processing" class="notice info row" :class="{ sticky }" role="status"><LoaderCircle class="spin" />正在处理，请稍候…</p>
  <div v-else-if="rank.message && !dismissed" class="notice row" :class="[rank.tone === 'error' ? 'danger' : rank.tone, { sticky }]"
    :role="rank.tone === 'error' ? 'alert' : 'status'">
    <CircleAlert v-if="rank.tone === 'error'" />
    <CircleCheck v-else-if="rank.tone === 'success'" />
    <Info v-else />
    <span class="grow">{{ rank.message }}</span>
    <button class="icon-btn" aria-label="关闭提示" @click="dismissed = true"><X /></button>
  </div>
</template>

<style scoped>
div.notice { padding: 5px 5px 5px 14px; }
.sticky { position: sticky; top: 6px; z-index: 1; max-height: 35vh; overflow-y: auto; box-shadow: var(--shadow); }
.icon-btn { color: inherit; background: transparent; }
</style>
