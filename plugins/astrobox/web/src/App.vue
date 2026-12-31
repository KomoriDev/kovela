<script setup lang="ts">
import { computed, nextTick, onUnmounted, ref, watch } from 'vue'
import {
  ArrowLeft, CircleAlert, CircleUserRound, LoaderCircle, RefreshCw,
  ShieldCheck, Trophy, Unplug, X,
} from 'lucide-vue-next'
import { openPlugin, usePlugin } from './bridge'
import Activation from './Activation.vue'
import Rank from './Rank.vue'
import Profile from './Profile.vue'
import Offline from './activation/Offline.vue'

const close = openPlugin()
if (close) onUnmounted(close)
const {
  state, route, navigate, back, tabs, leaving,
  connectionError, syncError, actionError, refresh,
} = usePlugin()
const pages = { activation: Activation, rank: Rank, profile: Profile, offline: Offline }
const icons = { activation: ShieldCheck, rank: Trophy, profile: CircleUserRound }
const initialError = computed(() => connectionError.value || syncError.value)
const retrying = ref(false)
async function retry() {
  retrying.value = true
  await refresh()
  retrying.value = false
}

const viewport = ref<HTMLElement>()
const positions = new Map<string, number>()
watch(route, async (current, previous) => {
  if (previous !== 'offline') positions.set(previous, viewport.value?.scrollTop ?? 0)
  await nextTick()
  if (viewport.value) {
    viewport.value.scrollTop = positions.get(current) ?? 0
    viewport.value.focus({ preventScroll: true })
  }
})
</script>

<template>
  <div class="shell">
    <template v-if="state">
      <div v-if="syncError || actionError" class="shell-alert row" role="alert">
        <CircleAlert />
        <span class="grow">{{ syncError || actionError }}</span>
        <button v-if="syncError" class="btn compact danger" :disabled="retrying" @click="retry">
          <RefreshCw :class="{ spin: retrying }" />重试
        </button>
        <button v-else class="icon-btn" aria-label="关闭提示" @click="actionError = ''"><X /></button>
      </div>
      <main ref="viewport" class="viewport" tabindex="-1" :aria-label="route === 'offline' ? '离线激活' : tabs.find(t => t.name === route)?.label">
        <div class="content">
          <button v-if="route === 'offline'" class="btn ghost back" :disabled="state.activation.locked || leaving" @click="back">
            <ArrowLeft />返回在线激活
          </button>
          <Transition name="view">
            <KeepAlive exclude="Offline">
              <component :is="pages[route]" :key="route" />
            </KeepAlive>
          </Transition>
        </div>
      </main>
      <nav v-if="route !== 'offline'" class="dock" aria-label="主导航">
        <template v-for="tab in tabs" :key="tab.name">
          <button v-if="tab.name !== 'offline'" :aria-current="tab.name === route ? 'page' : undefined"
            :disabled="state.activation.locked && route === 'activation' && tab.name !== route"
            @click="navigate(tab.name)">
            <component :is="icons[tab.name]" aria-hidden="true" />
            {{ tab.label }}
            <span v-if="tab.name === 'profile' && state.rank.consentAskedBy && !state.rank.storageError" class="dot">
              <span class="sr-only">有待处理事项</span>
            </span>
          </button>
        </template>
      </nav>
    </template>
    <main v-else class="startup">
      <section v-if="initialError" role="alert" class="card stack">
        <div class="icon-box"><Unplug /></div>
        <h1>{{ connectionError ? '无法连接 Kovela' : '未能载入 Kovela' }}</h1>
        <p class="muted">{{ initialError }}</p>
        <button v-if="!connectionError" class="btn primary" :disabled="retrying" @click="retry">
          <RefreshCw :class="{ spin: retrying }" />重新加载
        </button>
      </section>
      <div v-else class="stack connecting" role="status">
        <div class="brand"><ShieldCheck /></div>
        <h1>Kovela</h1>
        <p class="hint row"><LoaderCircle class="spin" />正在同步插件状态…</p>
      </div>
    </main>
  </div>
</template>

<style scoped>
.shell {
  --gutter: clamp(16px, 4.8vw, 24px);
  --width: 640px;
  display: flex;
  flex-direction: column;
  height: 100%;
  padding: var(--astrobox-safe-area-top, 0px) var(--astrobox-safe-area-right, 0px)
    var(--astrobox-safe-area-bottom, 0px) var(--astrobox-safe-area-left, 0px);
}
.viewport, .startup {
  flex: 1;
  min-height: 0;
  overflow: auto;
  overscroll-behavior: contain;
  scrollbar-color: var(--line) transparent;
  scrollbar-width: thin;
  scroll-padding-block: 16px;
  outline: none;
}
.content {
  width: min(100% - 2 * var(--gutter), var(--width));
  margin-inline: auto;
  padding-block: 20px 26px;
}
.back { margin: -8px 0 8px -12px; }
.shell-alert {
  width: min(100% - 2 * var(--gutter), var(--width));
  max-height: 30%;
  overflow: auto;
  margin: 10px auto 0;
  padding: 6px 8px 6px 14px;
  border-radius: 16px;
  color: var(--danger);
  background: var(--danger-soft);
  font-size: 14px;
}
.shell-alert .icon-btn { color: inherit; background: transparent; }
.dock {
  display: flex;
  flex: none;
  width: min(100% - 2 * var(--gutter), 460px);
  padding: 6px;
  margin: 4px auto 12px;
  gap: 4px;
  background: var(--surface);
  border: 1px solid var(--line);
  box-shadow: var(--dock-shadow);
  border-radius: 19px;
}
.dock button {
  display: flex;
  flex: 1;
  position: relative;
  justify-content: center;
  align-items: center;
  gap: 7px;
  min-height: 48px;
  padding: 0;
  border-radius: 13px;
  color: var(--muted);
  font-weight: 600;
  font-size: 14px;
  transition: color .2s, background-color .2s, transform .16s;
}
.dock button[aria-current] {
  color: var(--accent);
  background-color: var(--accent-soft);
}
.dock button[aria-current] :deep(.lucide) { stroke-width: 2.25; }
.dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  position: absolute;
  top: 7px;
  right: 10%;
  background: var(--warning);
}
.startup { display: flex; padding: var(--gutter); }
.startup > * { margin: auto; max-width: 360px; align-items: center; text-align: center; }
.brand {
  display: grid;
  place-items: center;
  width: 68px;
  height: 68px;
  border-radius: 24px;
  background: var(--text);
  color: var(--surface);
}
.brand .lucide { width: 36px; height: 36px; }
.view-enter-active { transition: opacity .2s, transform .24s cubic-bezier(.22, .75, .3, 1); }
.view-enter-from { opacity: 0; transform: translateY(6px); }
@media (max-width: 340px) {
  .dock button { flex-direction: column; gap: 2px; font-size: 12px; }
}
</style>
