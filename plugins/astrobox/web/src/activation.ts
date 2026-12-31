import { computed, ref, watch } from 'vue'
import { usePlugin } from './bridge'

interface Product {
  productId: string
  productName: string
}

export interface ActivationSnapshot {
  locked: boolean
  orderNo: string
  message: string
  tone: 'info' | 'progress' | 'success' | 'error'
  task: {
    id: string
    method: string
    status: 'queued' | 'running' | 'succeeded' | 'failed'
  } | null
  service: {
    status: 'checking' | 'healthy' | 'unstable' | 'unavailable'
    checking: boolean
    reason: string
    visible: boolean
    notices: { title: string; content: string; category: string; product: string }[]
  }
  devices: { name: string; history: boolean }[]
  selected: number | null
  scanId: number
  scanning: boolean
  deviceNote: string
  source: 'account' | 'order' | null
  offers: (Product & { binding: string })[]
  productId: string | null
  phase: 'hello' | 'awaitingLicense' | 'issuing' | 'installing' | 'reporting' | 'retry' | 'complete' | null
  step: number
  offline: {
    productId: string
    products: Product[]
    importing: boolean
    hasLicense: boolean
    request: string | null
    deviceName: string | null
  } | null
}

// 从点击到第一份锁定快照之间，设备选择和提交也不能交错。
const submitting = ref<string | null>(null)

export function useActivation() {
  const { state, run } = usePlugin()
  const activation = computed(() => state.value!.activation)
  const locked = computed(() => submitting.value !== null || activation.value.locked)
  const working = computed(() => {
    const task = activation.value.task
    return task?.status === 'running' || task?.status === 'queued' ? task.method : submitting.value
  })

  async function act(method: string, payload?: unknown) {
    if (locked.value) return
    submitting.value = method
    try {
      return await run(method, payload)
    } finally {
      submitting.value = null
    }
  }

  return { activation, locked, working, act, run }
}

// 只接受后端订单号的实际变化，设备扫描、公告等刷新不能覆盖正在输入的内容。
export function useOrderDraft() {
  const { state } = usePlugin()
  const draft = ref('')
  watch(
    [() => state.value!.activation.orderNo, () => !!state.value!.activation.offline],
    ([order]) => { draft.value = order },
    { immediate: true },
  )
  return draft
}
