<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import {
  ArrowRight, Check, Circle, CircleCheck, ClipboardPaste, Copy, ExternalLink, FileUp, Fingerprint,
  KeyRound, LoaderCircle, RotateCcw, Send, Watch,
} from 'lucide-vue-next'
import { useActivation, useOrderDraft } from '../activation'
import ActivationHelp from './ActivationHelp.vue'
import Complete from './Complete.vue'
import DevicePicker from './DevicePicker.vue'
import Feedback from './Feedback.vue'

const { activation: a, locked, working, act, run } = useActivation()
const local = computed(() => a.value.offline)
const product = computed(() => {
  const offline = local.value
  return offline?.products.find(item => item.productId === offline.productId)?.productName
})
const order = useOrderDraft()
const redeem = computed(() => !a.value.orderNo)
const deviceReady = computed(() => !!local.value?.request)
const needsDevice = computed(() => a.value.selected === null || a.value.devices[a.value.selected]?.history || a.value.scanning)
const page = ref<HTMLElement>()
const license = ref('')
const licenseLimit = 8192
const tooLong = computed(() => {
  // UTF-8 每个 UTF-16 码元最多占三个字节，常见的短授权串无需转码。
  const size = license.value.length
  return size > licenseLimit || (size * 3 > licenseLimit && new TextEncoder().encode(license.value).length > licenseLimit)
})

// 返回申请再进来仍可使用手填内容。换应用、重置、主动载入新许可证时才清空。
watch(() => local.value?.productId, () => { license.value = '' })
watch([() => local.value?.importing, deviceReady, () => a.value.phase === 'complete'], () => {
  page.value?.closest('main')?.scrollTo(0, 0)
}, { flush: 'post' })

async function replaceLicense(method: 'offline.file' | 'offline.paste' | 'activation.reset') {
  if (await act(method) !== undefined) license.value = ''
}
</script>

<template>
  <div v-if="local" ref="page" class="page offline">
    <Complete v-if="a.phase === 'complete'" :product="product ?? local.productId" />
    <template v-else>
      <header class="row between">
        <h1>离线激活</h1>
        <button class="btn ghost compact" :disabled="locked" @click="replaceLicense('activation.reset')"><RotateCcw />重新开始</button>
      </header>
      <ol class="steps" aria-label="离线激活步骤">
        <li class="row" :aria-current="local.importing ? undefined : 'step'"><Check v-if="local.importing" /> <span v-else>1</span>生成申请</li>
        <li class="row" :aria-current="local.importing ? 'step' : undefined"><span>2</span>导入许可证</li>
      </ol>
      <Feedback />

      <template v-if="!local.importing && local.request">
        <section class="card stack">
          <h2 class="row">
            <template v-if="redeem"><Fingerprint />兑换授权</template>
            <template v-else><Send />把申请发给创作者</template>
          </h2>
          <p v-if="redeem">复制设备码，在官网填写兑换码和设备码。兑换成功后，回到这里导入授权串。</p>
          <p v-else>复制申请，通过爱发电私信发给创作者。核对订单后，你会收到一份许可证。</p>
          <small class="muted">{{ product }}<template v-if="local.deviceName"> · {{ local.deviceName }}</template></small>
          <label class="field">
            {{ redeem ? '设备码' : '激活申请' }}
            <textarea class="input code" readonly :rows="redeem ? 3 : 6" :value="local.request" />
          </label>
          <button class="btn primary block" :disabled="locked" @click="act('offline.copy')">
            <LoaderCircle v-if="working === 'offline.copy'" class="spin" /><Copy v-else />{{ redeem ? '复制设备码' : '复制申请' }}
          </button>
          <button class="btn ghost block" @click="run('activation.openLink', { target: redeem ? 'redeem' : 'purchase' })">
            {{ redeem ? '打开官网兑换页' : '前往爱发电' }}<ExternalLink />
          </button>
        </section>
        <button class="btn block" :disabled="locked" @click="act('offline.next')">
          {{ redeem ? '已兑换，去导入' : '已收到许可证，去导入' }}<ArrowRight />
        </button>
      </template>

      <template v-else>
        <section class="card stack">
          <h2 class="row">
            <template v-if="local.importing"><KeyRound />导入许可证</template>
            <template v-else><Fingerprint />生成离线申请</template>
          </h2>
          <p v-if="local.importing" class="muted">选择创作者发来的许可证文件，或粘贴许可证内容、KV1 授权串。</p>
          <template v-else>
            <p class="muted">通过爱发电购买的应用，请填写订单号。使用兑换码时请留空，读取设备码后到官网兑换。</p>
            <label class="field">
              爱发电订单号（选填）
              <input v-model="order" class="input" type="text" inputmode="numeric" autocomplete="off" :spellcheck="false"
                placeholder="16～32 位数字" :disabled="locked" />
            </label>
          </template>
          <div class="field">
            <span id="offline-product-label">{{ local.importing ? '许可证对应的应用' : '要激活的应用' }}</span>
            <div class="products" role="group" aria-labelledby="offline-product-label">
              <button v-for="item in local.products" :key="item.productId" class="btn" :disabled="locked"
                :aria-pressed="local.productId === item.productId"
                @click="local.productId !== item.productId && act('offline.select', { productId: item.productId })">
                <CircleCheck v-if="local.productId === item.productId" /><Circle v-else />
                <span>{{ item.productName }}</span>
              </button>
            </div>
          </div>
          <template v-if="local.importing">
            <div class="row tools">
              <button class="btn compact" :disabled="locked" @click="replaceLicense('offline.paste')">
                <LoaderCircle v-if="working === 'offline.paste'" class="spin" /><ClipboardPaste v-else />粘贴许可证
              </button>
              <button class="btn compact" :disabled="locked" @click="replaceLicense('offline.file')">
                <LoaderCircle v-if="working === 'offline.file'" class="spin" /><FileUp v-else />选择文件
              </button>
            </div>
            <p v-if="local.hasLicense" class="notice success" role="status">已载入许可证，可直接导入或粘贴新内容替换。</p>
            <textarea v-model="license" class="input code" :rows="4" aria-label="许可证内容" :aria-invalid="tooLong"
              :disabled="locked" autocapitalize="off" autocomplete="off" autocorrect="off" :spellcheck="false"
              placeholder="粘贴 KV1 授权串或许可证 JSON" />
            <small v-if="tooLong" role="alert">许可证内容过长，请使用不超过 8 KB 的许可证。</small>
          </template>
        </section>
        <div v-if="deviceReady" class="card row">
          <span class="icon-box"><Watch /></span>
          <div class="grow"><strong>{{ local.deviceName || '当前手环' }}</strong><p class="hint">已读取设备码，将写入这台手环。</p></div>
        </div>
        <DevicePicker v-else />

        <template v-if="local.importing">
          <button class="btn primary block" :disabled="locked || (!deviceReady && needsDevice) || tooLong || (!license.trim() && !local.hasLicense)"
            @click="act('offline.import', license.trim() ? { license } : {})">
            <template v-if="working === 'offline.import'"><LoaderCircle class="spin" />{{ a.phase === 'hello' ? '正在连接手环…' : '正在写入…' }}</template>
            <template v-else-if="a.phase === 'retry'"><RotateCcw />重试导入</template>
            <template v-else><KeyRound />导入并激活</template>
          </button>
          <button class="btn ghost block" :disabled="locked" @click="act('offline.back')">返回申请</button>
        </template>
        <template v-else>
          <button class="btn primary block" :disabled="locked || needsDevice" @click="act('offline.generate', { orderNo: order.trim() })">
            <template v-if="working === 'offline.generate'"><LoaderCircle class="spin" />正在读取设备码…</template>
            <template v-else><Fingerprint />{{ order.trim() ? '读取设备码并生成申请' : '读取设备码' }}</template>
          </button>
          <button class="btn ghost block" :disabled="locked" @click="act('offline.next')">已有许可证？直接导入<ArrowRight /></button>
        </template>
      </template>
    </template>
    <ActivationHelp />
  </div>
</template>

<style scoped>
header, .tools { flex-wrap: wrap; }
.steps { display: flex; gap: 10px; list-style: none; margin: 0; padding: 0; color: var(--muted); }
.steps li { flex: 1; border-top: 4px solid var(--line); padding-top: 8px; font-size: 13px; gap: 6px; }
.steps li:first-child, .steps li[aria-current] { border-color: var(--accent); }
.steps li[aria-current] { color: var(--accent); font-weight: 650; }
.steps span, .steps svg { display: grid; place-items: center; width: 20px; height: 20px; background: var(--surface-alt); border-radius: 50%; }
.steps [aria-current] span, .steps svg { color: var(--accent); background: var(--accent-soft); }
h2 svg { color: var(--accent); }
.tools .btn { flex: 1 0 auto; }
.products { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; }
.products .btn { justify-content: flex-start; gap: 6px; padding: 8px 10px; text-align: left; border: 1px solid var(--line); }
.products svg { width: 16px; height: 16px; color: var(--muted); }
.products [aria-pressed='true'] { color: var(--accent); background: var(--accent-soft); border-color: var(--accent); }
.products [aria-pressed='true'] svg { color: inherit; }
@media (min-width: 580px) {
  .products { grid-template-columns: repeat(3, minmax(0, 1fr)); }
}
.code { min-height: 6em; height: auto; font-family: ui-monospace, monospace; resize: vertical; word-break: break-all; }
.code[readonly] { font-size: 14px; }
[role='alert'] { color: var(--danger); }
</style>
