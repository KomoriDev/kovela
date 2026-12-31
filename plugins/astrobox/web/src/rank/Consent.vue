<script setup lang="ts">
import { Image, ShieldCheck, UserRound } from 'lucide-vue-next'
import type { RankSnapshot } from '../rank'

defineProps<{ rank: RankSnapshot; disabled: boolean }>()
defineEmits<{ consent: [shareAvatar: boolean] }>()
</script>

<template>
  <section class="card stack">
    <div class="row">
      <span class="icon-box"><ShieldCheck /></span>
      <div class="grow">
        <h2>{{ rank.settings.local ? '开启本地排行' : '加入排行榜' }}</h2>
        <p class="hint">{{ rank.settings.local ? '成绩只保存在这台设备' : '不开启上传也能查看公开榜单' }}</p>
      </div>
    </div>
    <p v-if="rank.consentAskedBy" class="notice info" role="status">「{{ rank.consentAskedBy }}」正在等待同步成绩。</p>
    <p v-if="rank.settings.local" class="hint">使用 AstroBox 账号在本机记录昵称、手环型号、成绩和可选头像，不会上传到排行榜服务。</p>
    <template v-else>
      <p v-if="rank.settings.server !== rank.settings.officialServer" class="notice warning">正在使用自定义服务，请确认你信任此地址：{{ rank.settings.server }}</p>
      <p v-else class="hint">开启后，Kovela 会向官方服务提交 AstroBox 已绑定的爱发电账号 ID，自动展示有效会员徽章。账号 ID 不公开，可在「我的」隐藏徽章。</p>
      <p class="hint">同一 AstroBox 账号在不同设备上共用排名。开启后将上传账号标识、终端摘要、昵称、型号和成绩。榜单公开昵称、型号、成绩和你选择提供的头像。卸载或清除数据前请备份管理凭据。</p>
    </template>
    <div class="choices">
      <button class="btn primary" :disabled="disabled" @click="$emit('consent', true)"><Image />昵称和头像</button>
      <button class="btn" :disabled="disabled" @click="$emit('consent', false)"><UserRound />仅昵称</button>
    </div>
  </section>
</template>

<style scoped>
.choices { display: flex; flex-wrap: wrap; gap: 8px; }
.choices .btn { flex: 1 0 auto; padding-inline: 10px; }
</style>
