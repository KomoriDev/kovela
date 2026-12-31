<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { CircleAlert, CircleCheck, Info, LoaderCircle } from 'lucide-vue-next'
import { usePlugin } from '../bridge'

const { state } = usePlugin()
const a = computed(() => state.value!.activation)
const feedback = ref<HTMLElement>()
watch(() => a.value.message, () => {
  if (a.value.tone === 'error') feedback.value?.scrollIntoView({ block: 'nearest' })
}, { flush: 'post' })
</script>

<template>
  <div v-if="a.message" ref="feedback" class="row notice" :class="a.tone === 'error' ? 'danger' : a.tone" :role="a.tone === 'error' ? 'alert' : 'status'">
    <CircleAlert v-if="a.tone === 'error'" />
    <CircleCheck v-else-if="a.tone === 'success'" />
    <LoaderCircle v-else-if="a.tone === 'progress' && a.locked" class="spin" />
    <Info v-else />
    <span class="grow">{{ a.message }}</span>
  </div>
</template>

<style scoped>
.notice { align-items: flex-start; white-space: pre-line; overflow-wrap: anywhere; }
</style>
