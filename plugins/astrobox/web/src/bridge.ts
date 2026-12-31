import { createRouter } from '@astrobox/plugin-v5/navigation'
import { connectAstroboxWeb, type AstroboxWebClient, type JsonValue } from '@astrobox/plugin-v5/web'
import { ref, shallowRef } from 'vue'
import type { ActivationSnapshot } from './activation'
import type { RankSnapshot } from './rank'

export interface Snapshot {
  revision: number
  version: string
  activation: ActivationSnapshot
  rank: RankSnapshot
}

const router = createRouter({
  initialRoute: 'activation',
  routes: {
    activation: { title: 'Kovela', tab: '激活' },
    rank: { title: '排行榜', tab: '排行榜' },
    profile: { title: '我的', tab: '我的' },
    offline: { title: '离线激活' },
  },
})

const route = ref(router.getSnapshot().current.name)
const state = shallowRef<Snapshot>()
const connectionError = ref('')
const syncError = ref('')
const actionError = ref('')
const leaving = ref(false)
let web: AstroboxWebClient

function navigate(name: string) {
  if (name === route.value) return
  if (route.value === 'offline') {
    if (name === 'activation') back()
    return
  }
  if (name === 'offline') {
    void run('offline.enter')
    return
  }
  const tab = router.tabs.find(tab => tab.name === name)
  if (tab) router.switchTab(tab.name)
}

// Both host back and the in-page button must wait for Rust to release the offline task.
function back(): boolean {
  if (route.value !== 'offline' || leaving.value) return false
  if (state.value?.activation.locked) {
    actionError.value = '激活任务正在进行，请稍后返回。'
    return false
  }
  leaving.value = true
  void run('offline.leave').finally(() => { leaving.value = false })
  return true
}

function applySnapshot(next: Snapshot) {
  state.value = next
  if (next.activation.offline !== null && route.value !== 'offline') {
    router.switchTab('activation')
    router.navigateTo('offline')
  } else if (next.activation.offline === null && route.value === 'offline') {
    router.navigateBack()
  }
}

let inFlight: Promise<void> | undefined
let scheduled: number | undefined
let wantedRevision = -1
let readAgain = false

function invalidate({ revision }: { revision: number }) {
  if (revision <= (state.value?.revision ?? -1) || revision <= wantedRevision) return
  wantedRevision = revision
  // A single frame of work (e.g. avatar downloads) can emit many invalidations.
  if (!inFlight && scheduled === undefined) {
    scheduled = window.setTimeout(refresh, 80)
  }
}

async function readSnapshots() {
  try {
    do {
      readAgain = false
      const required = Math.max(wantedRevision, state.value?.revision ?? -1)
      const next = await web.request<Snapshot>('app.snapshot')
      if (!next?.activation || !next.rank || !Number.isSafeInteger(next.revision) || next.revision < required) {
        syncError.value = '插件状态不完整，请重新同步。'
        return
      }
      syncError.value = ''
      applySnapshot(next)
      // An event covered by this response is already satisfied, even if it arrived later.
    } while (readAgain || wantedRevision > state.value!.revision)
  } catch {
    syncError.value = '无法同步最新状态，请重试。若仍无响应，请重新打开插件。'
  } finally {
    inFlight = undefined
  }
}

function refresh(): Promise<void> {
  window.clearTimeout(scheduled)
  scheduled = undefined
  // An explicit refresh after a write must not rely on a read issued before the write.
  if (inFlight) readAgain = true
  else inFlight = readSnapshots()
  return inFlight
}

async function query(method: string, payload?: unknown): Promise<unknown> {
  try {
    return await web.request(method, payload as JsonValue)
  } catch (error) {
    const message = error instanceof Error ? error.message : ''
    if (/timed out|timeout/i.test(message)) {
      actionError.value = '请求超时，请先核对当前状态，避免重复操作。'
    } else if (/[\u4e00-\u9fff]/.test(message)) {
      actionError.value = message
    } else {
      actionError.value = '操作未完成，请检查插件连接后重试。'
    }
    return undefined
  }
}

async function run(method: string, payload?: unknown): Promise<unknown> {
  actionError.value = ''
  const result = await query(method, payload)
  // Even a timeout can mean the operation succeeded. Read state, never replay the write.
  await refresh()
  return result
}

function bindAppearance() {
  const media = window.matchMedia('(prefers-color-scheme: dark)')
  let mode = window.__ASTROBOX_WEB_APPEARANCE__
  function update() {
    document.documentElement.dataset.appearance = mode === 'light' || mode === 'dark'
      ? mode : media.matches ? 'dark' : 'light'
  }
  const off = web.on('astrobox.appearance', value => {
    if (value !== 'light' && value !== 'dark') return
    mode = value
    update()
  })
  media.addEventListener('change', update)
  update()
  return () => {
    off()
    media.removeEventListener('change', update)
  }
}

export function openPlugin() {
  try {
    web = connectAstroboxWeb()
  } catch {
    connectionError.value = '请在支持插件新版界面的 AstroBox 中打开 Kovela。'
    return
  }
  const unbindAppearance = bindAppearance()
  const offChanges = web.on('app.changed', invalidate)
  const unsubscribe = router.subscribe(() => {
    route.value = router.getSnapshot().current.name
    actionError.value = ''
  })
  const unbindNavigation = web.bindNavigation({ ...router, navigateBack: back })
  const resume = () => {
    if (document.visibilityState === 'visible') void refresh()
  }
  document.addEventListener('visibilitychange', resume)
  void web.ready.then(refresh, () => {
    connectionError.value = '连接 AstroBox 失败，请关闭插件后重新打开。'
  })
  return () => {
    window.clearTimeout(scheduled)
    document.removeEventListener('visibilitychange', resume)
    unbindNavigation()
    unsubscribe()
    offChanges()
    unbindAppearance()
    web.close()
  }
}

const plugin = {
  state, query, run, route, navigate, back,
  tabs: router.tabs, leaving, connectionError, syncError, actionError, refresh,
}

export function usePlugin() {
  return plugin
}
