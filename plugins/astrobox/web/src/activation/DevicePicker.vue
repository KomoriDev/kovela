<script setup lang="ts">
import { Bluetooth, BluetoothOff, CircleCheck, LoaderCircle, RefreshCw, Watch } from 'lucide-vue-next'
import { useActivation } from '../activation'

const { activation: a, locked, act } = useActivation()
</script>

<template>
  <section class="card stack" aria-label="选择手环" :aria-busy="a.scanning">
    <div class="row between">
      <h2 class="row"><Watch />写入到这台手环</h2>
      <button class="icon-btn" aria-label="刷新设备" title="刷新设备" :disabled="locked || a.scanning" @click="act('devices.list')">
        <RefreshCw :class="{ spin: a.scanning }" />
      </button>
    </div>
    <div v-if="!a.devices.length" class="empty" role="status">
      <template v-if="a.scanning"><LoaderCircle class="spin" />正在读取设备列表…</template>
      <template v-else>
        <BluetoothOff />
        <strong>{{ a.deviceNote || '还没有读取到手环' }}</strong>
        <p class="hint">在 AstroBox 首页连接手环，再点右上角刷新。</p>
      </template>
    </div>
    <template v-else>
      <button
        v-for="(device, index) in a.devices" :key="index" class="row device"
        :aria-pressed="a.selected === index" :disabled="locked || a.scanning || device.history"
        @click="a.selected !== index && act('devices.select', { index, scanId: a.scanId })"
      >
        <BluetoothOff v-if="device.history" class="history" />
        <Bluetooth v-else />
        <span class="grow">
          <strong>{{ device.name }}</strong>
          <small :class="{ history: device.history }">{{ device.history ? '历史设备 · 请先连接手环' : '已连接' }}</small>
        </span>
        <CircleCheck v-if="a.selected === index" />
      </button>
      <small v-if="a.scanning || (a.devices.length > 1 && a.deviceNote)" class="hint" role="status">
        {{ a.scanning ? '正在刷新…' : a.deviceNote }}
      </small>
    </template>
  </section>
</template>

<style scoped>
h2 svg { color: var(--accent); }
.empty { display: grid; justify-items: center; gap: 6px; padding: 12px 0; color: var(--muted); text-align: center; }
.device {
  padding: 13px; border: 1px solid var(--line); border-radius: 14px; text-align: left;
  color: var(--muted); background: var(--surface-alt); overflow-wrap: anywhere;
}
.device[aria-pressed='true'] { border-color: var(--accent); color: var(--accent); background: var(--accent-soft); }
.device strong { display: block; color: var(--text); }
.history { color: var(--warning); }
</style>
