<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import {
  ArrowLeft, ArrowRight, ChevronRight, CircleUserRound, CloudOff, KeyRound, LoaderCircle,
  Megaphone, ReceiptText, RefreshCw, RotateCcw, Watch,
} from 'lucide-vue-next'
import { useActivation, useOrderDraft } from './activation'
import ActivationHelp from './activation/ActivationHelp.vue'
import Complete from './activation/Complete.vue'
import DevicePicker from './activation/DevicePicker.vue'
import Feedback from './activation/Feedback.vue'
import Timeline from './activation/Timeline.vue'

const { activation: a, locked, working, act, run } = useActivation()
const order = useOrderDraft()
const status = {
  checking: { label: '检查中', tone: 'info' },
  healthy: { label: '服务正常', tone: 'success' },
  unstable: { label: '连接不稳', tone: 'warning' },
  unavailable: { label: '服务异常', tone: 'danger' },
}
const service = computed(() => a.value.service)
const badge = computed(() => status[service.value.status])
const product = computed(() => a.value.offers.find(offer => offer.productId === a.value.productId))
const home = computed(() => !a.value.offers.length)
const page = ref<HTMLElement>()

// The V5 iframe allows scripts but not HTML form submission, including submit events.
function lookupOrder() {
  if (order.value.trim()) void act('activation.lookupOrder', { orderNo: order.value })
}

function enterOffline() {
  // 草稿尚未填完时也能切换到兑换、直接导入等不需要订单号的流程。
  const digits = order.value.replace(/\D/g, '')
  void act('offline.enter', { orderNo: digits.length >= 16 && digits.length <= 32 ? digits : '' })
}

watch([home, () => a.value.productId, () => a.value.phase === 'complete'], () => {
  page.value?.closest('main')?.scrollTo(0, 0)
}, { flush: 'post' })
</script>

<template>
  <div ref="page" class="page activation">
    <header class="row between">
      <strong v-if="home || a.phase === 'complete'" class="row brand"><span><Watch /></span>Kovela</strong>
      <button v-else class="btn compact ghost" :disabled="locked" @click="act('activation.reset')"><ArrowLeft />重新开始</button>
      <button class="service" :aria-expanded="service.visible" @click="run('service.toggle')">
        <span class="badge" :class="badge.tone">
          <LoaderCircle v-if="service.status === 'checking'" class="spin" /><span v-else class="dot" />{{ badge.label }}
        </span>
      </button>
    </header>
    <aside v-if="service.visible" class="notice row between reason" :class="badge.tone">
      <span class="grow">{{ service.reason }}<template v-if="service.status === 'unstable'">。可以继续尝试在线激活，或换个网络再试。</template></span>
      <button class="btn compact ghost" :disabled="locked || service.checking" @click="run('service.check')">
        <RefreshCw :class="{ spin: service.checking }" />{{ service.checking ? '检测中…' : '重新检测' }}
      </button>
    </aside>
    <aside v-for="(notice, index) in service.notices" :key="index" class="notice info">
      <strong class="row"><Megaphone /><span>{{ notice.category }} · {{ notice.title }}</span></strong>
      <p class="announcement">{{ notice.content.replaceAll('**', '') }}</p>
    </aside>

    <Complete v-if="a.phase === 'complete' && product" :product="product.productName" />
    <template v-else>
      <template v-if="home">
        <div>
          <div class="row between">
            <h1>激活应用</h1>
            <button v-if="a.message && !locked" class="btn compact ghost" @click="act('activation.reset')"><RotateCcw />重新开始</button>
          </div>
          <p class="muted subtitle">验证购买，解锁手环上的完整体验。</p>
        </div>
        <Feedback />
        <section class="card stack account">
          <div class="row">
            <span class="icon-box"><CircleUserRound /></span>
            <h2 class="grow">AstroBox 账号</h2>
            <span class="badge">推荐</span>
          </div>
          <p class="muted">通过已绑定的爱发电账号查找已购应用。</p>
          <button class="btn primary block" :disabled="locked" @click="act('activation.lookupAccount')">
            <template v-if="working === 'activation.lookupAccount'"><LoaderCircle class="spin" />正在读取账号…</template>
            <template v-else>一键激活<ArrowRight /></template>
          </button>
        </section>
        <section class="card stack order">
          <h2 class="row"><ReceiptText /><label for="order-number">爱发电订单号</label></h2>
          <div class="row order-row">
            <input id="order-number" v-model="order" class="input grow" type="text" inputmode="numeric" enterkeyhint="search"
              autocomplete="off" :spellcheck="false" placeholder="输入或粘贴 16～32 位数字" :disabled="locked" @keydown.enter.prevent="lookupOrder" />
            <button class="btn" type="button" :disabled="locked || !order.trim()" @click="lookupOrder">
              <LoaderCircle v-if="working === 'activation.lookupOrder'" class="spin" />
              {{ working === 'activation.lookupOrder' ? '查询中…' : '查询订单' }}
            </button>
          </div>
        </section>
      </template>

      <template v-else>
        <div class="row stage" aria-label="激活步骤"><span class="muted">已验证购买</span><ChevronRight />{{ product ? '写入手环' : '选择应用' }}</div>
        <template v-if="!product">
          <div>
            <h1>选择要激活的应用</h1>
            <p class="muted subtitle">{{ a.source === 'order' ? `订单 ${a.orderNo}` : '该账号' }} 有 {{ a.offers.length }} 个可激活的应用。</p>
          </div>
          <Feedback />
          <button v-for="offer in a.offers" :key="offer.productId" class="row card offer" :disabled="locked"
            @click="act('activation.select', { productId: offer.productId })">
            <span class="icon-box"><KeyRound /></span>
            <span class="grow"><strong>{{ offer.productName }}</strong><small class="muted">{{ offer.binding }}</small></span>
            <ChevronRight />
          </button>
        </template>
        <template v-else>
          <div>
            <div class="row product"><h1>{{ product.productName }}</h1><span class="badge">{{ product.binding }}</span></div>
            <p v-if="a.phase === 'retry'" class="muted subtitle">重试会从未完成的步骤继续。</p>
            <p v-else-if="a.phase" class="muted subtitle">请保持手环亮屏，不要关闭手环上的应用。</p>
            <p v-else class="muted subtitle">请确认目标手环。开始激活后，手环会自动打开应用。</p>
          </div>
          <Feedback />
          <Timeline v-if="a.phase" />
          <DevicePicker v-else />
          <button class="btn primary block" :disabled="locked || (!a.phase && (a.selected === null || a.devices[a.selected]?.history || a.scanning))" @click="act('activation.start')">
            <template v-if="working === 'activation.start'"><LoaderCircle class="spin" />激活中…</template>
            <template v-else-if="a.phase === 'retry'"><RotateCcw />重试</template>
            <template v-else><Watch />激活到手环</template>
          </button>
        </template>
      </template>
      <button class="row offline" :disabled="locked" @click="enterOffline">
        <CloudOff /><span class="grow">离线激活<small v-if="home" class="hint">兑换码、许可证或手动申请</small></span><ChevronRight />
      </button>
    </template>
    <ActivationHelp />
  </div>
</template>

<style scoped>
.brand { font-size: 18px; letter-spacing: -.5px; }
.brand span { display: grid; place-items: center; width: 32px; height: 32px; border-radius: 10px; background: var(--text); color: var(--surface); }
.service { min-height: 42px; background: none; padding: 0; border: none; }
.service .badge { gap: 7px; min-height: 28px; }
.service .badge.success { background: none; color: var(--muted); padding-right: 0; }
.service .success .dot { color: var(--success); }
.service svg { width: 14px; height: 14px; }
.dot { width: 7px; height: 7px; border-radius: 50%; background: currentColor; }
.reason, .product { flex-wrap: wrap; }
.reason .grow { flex-basis: 140px; }
.announcement { margin-top: 5px; white-space: pre-line; }
.subtitle { margin-top: 4px; font-size: 14px; }
.account .icon-box { width: 24px; height: 24px; color: var(--text); background: none; }
.account .icon-box svg { width: 23px; height: 23px; }
.account h2 { min-width: 6em; }
.account .row { flex-wrap: wrap; }
.account p { font-size: 14px; }
.stage { color: var(--accent); }
.offline > svg { color: var(--muted); }
.order-row { flex-wrap: wrap; }
.order-row .input { flex: 8 1 204px; }
.order-row .btn { flex: 1 0 auto; color: var(--accent); background: var(--accent-soft); }
.order-row .btn:disabled { color: var(--muted); background: var(--surface-alt); opacity: .8; }
.stage { font-size: 13px; font-weight: 600; }
.offer, .offline { text-align: left; }
.offer strong { font-size: 17px; }
.offer small, .offline small { display: block; font-weight: 400; margin-top: 2px; }
.offer > svg { color: var(--muted); }
.offline { padding: 8px 4px; border: none; background: none; font-weight: 650; }
.activation footer { margin-top: -8px; }
@media (hover: hover) {
  .offer:enabled:hover { border-color: var(--accent); }
  .offline:enabled:hover { color: var(--accent); }
}
</style>
