<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ChevronDown, SlidersHorizontal } from 'lucide-vue-next'
import type { RankSnapshot } from '../rank'

const props = defineProps<{ settings: RankSnapshot['settings']; disabled: boolean }>()
defineEmits<{ save: [settings: { server: string } | { devGames: string }] }>()

const server = ref(props.settings.server)
const packages = computed(() => props.settings.devGames.join(', '))
const devGames = ref(packages.value)
const address = computed(() => server.value.trim().replace(/\/+$/, ''))
// Avatar and score updates replace the snapshot but must not reset an active edit.
watch(() => props.settings.server, next => { server.value = next })
watch(packages, next => { devGames.value = next })
</script>

<template>
  <details class="card">
    <summary class="row">
      <SlidersHorizontal /><strong class="grow">开发者设置</strong>
      <span class="hint">{{ settings.local ? '本地模式' : settings.server === settings.officialServer ? '官方服务' : '自定义服务' }}</span>
      <ChevronDown class="chevron" />
    </summary>
    <div class="stack">
      <div class="stack">
        <label class="field">
          服务地址
          <input v-model="server" class="input" inputmode="url" autocapitalize="off" autocomplete="off" :spellcheck="false"
            :disabled="disabled" placeholder="https://… 或 local" required />
        </label>
        <div class="row actions">
          <button type="button" class="btn compact" :disabled="disabled" @click="server = settings.officialServer">填入官方地址</button>
          <button type="button" class="btn compact" :disabled="disabled" @click="server = 'local'">填入本地模式</button>
        </div>
        <p class="hint">本地模式（local）仅在这台设备保存成绩。切换服务后需要重新授权；自定义服务会接收账号资料和成绩，请仅使用可信地址。</p>
        <button class="btn" :disabled="disabled || !address || address === settings.server" @click="$emit('save', { server: address })">保存服务地址</button>
      </div>
      <div class="divider"></div>
      <div class="stack">
        <label class="field">
          调试包名
          <textarea v-model="devGames" class="input" rows="2" :disabled="disabled" autocapitalize="off" autocomplete="off"
            :spellcheck="false" placeholder="com.example.game"></textarea>
        </label>
        <p class="hint">多个快应用包名用逗号分隔，清空后保存即可移除。首次同步成绩后，本地模式会自动创建榜单。</p>
        <button class="btn" :disabled="disabled || devGames === packages" @click="$emit('save', { devGames })">保存调试包名</button>
      </div>
    </div>
  </details>
</template>

<style scoped>
.actions { gap: 8px; flex-wrap: wrap; }
.actions button { flex: 1 0 auto; }
</style>
