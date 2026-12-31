<script setup lang="ts">
import { ChevronDown, ExternalLink, Smartphone } from 'lucide-vue-next'
import { usePlugin } from '../bridge'

const { run } = usePlugin()
const links = [
  { target: 'purchase', title: '爱发电' },
  { target: 'website', title: 'Kovela 官网' },
  { target: 'community', title: '官方群' },
]
</script>

<template>
  <footer class="stack">
    <details>
      <summary class="row"><Smartphone /><span class="grow">用 iPhone 连不上手环？</span><ChevronDown /></summary>
      <p class="hint">小米运动健康可能会占用手环的蓝牙连接。打开 iPhone「设置」，找到「小米运动健康」，关闭它的「蓝牙」权限。在后台划掉小米运动健康，再回到 AstroBox 连接手环。</p>
    </details>
    <nav class="links" aria-label="购买与帮助">
      <button v-for="link in links" :key="link.target" class="btn ghost compact" @click="run('activation.openLink', { target: link.target })">
        {{ link.title }}<ExternalLink />
      </button>
    </nav>
  </footer>
</template>

<style scoped>
details { color: var(--muted); font-size: 14px; }
summary { cursor: pointer; min-height: 44px; list-style: none; padding-inline: 4px; }
summary::-webkit-details-marker { display: none; }
details[open] summary svg:last-child { transform: rotate(180deg); }
.hint { padding: 0 10px 8px 34px; line-height: 1.7; }
.links { display: flex; justify-content: center; flex-wrap: wrap; border-top: 1px solid var(--line); padding-top: 10px; }
.links .btn { color: var(--muted); font-size: 13px; padding-inline: clamp(5px, 2vw, 14px); gap: 4px; }
.links svg { width: 14px; height: 14px; }
</style>
