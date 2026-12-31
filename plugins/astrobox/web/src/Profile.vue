<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import {
  Award, ChevronDown, CloudOff, Eye, EyeOff, FileKey2, History, ImagePlus,
  ImageOff, KeyRound, LoaderCircle, RefreshCw, ShieldCheck, Trash2, UserRound,
} from 'lucide-vue-next'
import { badges, useRank } from './rank'
import Avatar from './rank/Avatar.vue'
import Consent from './rank/Consent.vue'
import DeveloperSettings from './rank/DeveloperSettings.vue'
import Status from './rank/Status.vue'

const { rank, profile, settings, busy, locked, loading, refresh, consent, send } = useRank('profile')
const member = computed(() => profile.value?.badge ? badges.value?.[profile.value.badge] : undefined)
const official = computed(() => settings.value.server === settings.value.officialServer)
const pairing = computed(() => profile.value?.pairingCode)
const expired = ref(false)
watch(pairing, (value, _, cleanup) => {
  if (!value) return
  const remaining = value.expiresAt - Date.now()
  expired.value = remaining <= 0
  if (!expired.value) {
    const timer = setTimeout(() => { expired.value = true }, remaining)
    cleanup(() => clearTimeout(timer))
  }
}, { immediate: true })
</script>

<template>
  <div class="page profile">
    <header class="row between">
      <div>
        <h1>我的</h1>
        <p class="hint">排行榜账号与数据</p>
      </div>
      <button class="icon-btn" :disabled="locked" aria-label="刷新排行榜资料" title="刷新排行榜资料" @click="refresh">
        <RefreshCw :class="{ spin: loading }" />
      </button>
    </header>
    <Status :rank="rank" sticky />

    <template v-if="!rank.storageError">
      <Consent v-if="!settings.consent" :rank="rank" :disabled="locked" @consent="consent" />
      <template v-else>
        <section class="card stack account" aria-label="排行榜账号">
          <div class="row owner">
            <Avatar v-if="profile" :person="profile" />
            <span v-else class="icon-box"><LoaderCircle v-if="busy" class="spin" /><UserRound v-else /></span>
            <div class="grow stack">
              <h2><bdi>{{ profile?.name || (busy ? '正在读取账号…' : '未读取到账号') }}</bdi></h2>
              <div class="row labels">
                <span v-if="settings.local" class="badge info">本地模式</span>
                <span v-else-if="profile?.playerPrefix" class="badge info">{{ profile.paired ? '已配对管理设备' : profile.canManage ? '管理终端' : '同步终端' }}</span>
                <span v-if="settings.hidden" class="badge warning"><EyeOff />排名已隐藏</span>
                <span v-else class="badge success">{{ settings.local ? '记录已开启' : '上传已开启' }}</span>
              </div>
              <p v-if="profile?.playerPrefix && !settings.local" class="hint">玩家标识前缀 <code>{{ profile.playerPrefix }}</code></p>
            </div>
          </div>
          <p v-if="!settings.local && settings.server !== settings.officialServer" class="notice warning">当前使用自定义服务：{{ settings.server }}</p>
          <template v-if="!profile?.playerPrefix && !busy">
            <p v-if="rank.boardError && rank.message !== rank.boardError" class="notice danger" role="alert">{{ rank.boardError }}</p>
            <p class="hint">请确认已登录 AstroBox 并允许 Kovela 读取账号资料。</p>
            <button class="btn" :disabled="locked" @click="refresh"><RefreshCw />重新读取账号</button>
          </template>
          <template v-if="profile?.canManage">
            <div class="divider"></div>
            <h3>{{ settings.local ? '本地头像' : '排行榜头像' }}</h3>
            <p v-if="!settings.local" class="hint">使用 AstroBox 头像的缩略图。移除后昵称和成绩不受影响。</p>
            <div class="row actions">
              <button class="btn" :disabled="locked" @click="send('rank.avatar.update')">
                <ImagePlus />{{ settings.shareAvatar || profile.hasAvatar ? '更新头像' : settings.local ? '使用头像' : '公开头像' }}
              </button>
              <button v-if="settings.shareAvatar || profile.hasAvatar || settings.hidden" class="btn" :disabled="locked" @click="send('rank.avatar.remove')">
                <ImageOff />移除头像
              </button>
            </div>
          </template>
        </section>

        <section v-if="profile?.canManageBadge" class="card stack">
          <h2 class="row"><Award />会员徽章</h2>
          <div v-if="member" class="row worn">
            <img :src="member.source" alt="" width="36" height="36" />
            <strong>{{ member.label }}</strong>
          </div>
          <p v-if="profile.afdianStatus === 'unavailable'" class="notice warning">暂时无法确认爱发电绑定，已保留上次关联。请稍后刷新。</p>
          <p v-else-if="profile.afdianStatus === 'unlinked'" class="hint">在 AstroBox 账号设置中绑定爱发电，回到这里刷新即可自动识别会员。</p>
          <p v-else-if="settings.hidden" class="hint">排名隐藏期间不展示徽章。</p>
          <p v-else-if="profile.badgeHidden" class="hint">已单独隐藏徽章，排名不受影响。</p>
          <p v-else-if="!profile.badge && profile.badgeLinked" class="hint">已保留会员关联。到期后自动摘下徽章，续费同步后恢复。</p>
          <p v-else-if="!profile.badge" class="hint">暂未匹配到可展示的会员。若刚开通，请稍后刷新；同一会员只能关联一个玩家。</p>
          <p class="hint">有效期内自动展示，等级按累计实付月数计算。</p>
          <button class="btn" :disabled="locked" @click="send('rank.badge.hide', { hidden: !profile.badgeHidden })">
            <Eye v-if="profile.badgeHidden" /><EyeOff v-else />{{ profile.badgeHidden ? '允许展示会员徽章' : '隐藏会员徽章' }}
          </button>
        </section>

        <section v-if="profile?.playerPrefix && !settings.local" class="card stack">
          <h2 class="row"><KeyRound />{{ profile.canManage ? '管理权限' : '获取管理权限' }}</h2>
          <template v-if="profile.canManage">
            <p v-if="profile.paired" class="hint">本机已获授权，可管理资料和云进度。授权其他设备需要原管理凭据。</p>
            <template v-else-if="official">
              <p class="hint">凭据已保存在本机。换机时，在新设备登录同一账号并生成配对码，再回到这里授权。</p>
              <button class="btn" :disabled="locked" @click="send('rank.pairing.approve')">输入配对码，授权新设备</button>
            </template>
          </template>
          <template v-else>
            <p class="hint">本机可同步公开成绩。管理资料、读取云进度或删除数据需要原设备授权。</p>
            <template v-if="official">
              <template v-if="pairing && !expired">
                <div class="notice" role="status">
                  <strong class="pairing">{{ pairing.code.slice(0, 5) }} {{ pairing.code.slice(5) }}</strong>
                  5 分钟内，在原设备的「我的 → 管理权限」输入此码。授权成功后再刷新，刷新会让本次配对码失效。
                </div>
                <button class="btn primary" :disabled="locked" @click="refresh"><RefreshCw />已授权，刷新管理权限</button>
              </template>
              <template v-else>
                <p v-if="expired && pairing" class="hint">配对码已过期，请重新生成。</p>
                <button class="btn primary" :disabled="locked" @click="send('rank.pairing.request')">生成本机配对码</button>
              </template>
            </template>
          </template>
          <details class="card">
            <summary class="row"><FileKey2 /><strong class="grow">管理凭据{{ profile.canManage ? '与备份' : '恢复' }}</strong><ChevronDown class="chevron" /></summary>
            <div class="stack">
              <p class="hint">旧设备不在身边时，可用同一账号和服务的备份恢复。文件包含未加密密钥，请勿分享。</p>
              <button v-if="profile.canManage" class="btn" :disabled="locked" @click="send('rank.management.export')">备份管理凭据</button>
              <button v-if="!profile.canManage || profile.paired" class="btn" :disabled="locked" @click="send('rank.management.restore')">恢复管理凭据</button>
              <button v-if="official && profile.canManage && !profile.paired" class="btn danger" :disabled="locked" @click="send('rank.pairing.reset')">撤销全部配对</button>
            </div>
          </details>
        </section>

        <section class="card stack">
          <h2 class="row"><ShieldCheck />隐私与同步</h2>
          <template v-if="profile?.canManage">
            <p class="hint">{{ settings.hidden ? '目前所有榜单都不会显示你的排名。恢复后会重新展示已保存的成绩。' : '隐藏后，所有榜单都不再显示你的排名，但仍会保存成绩。' }}</p>
            <button class="btn" :disabled="locked" @click="send('rank.hide', { hidden: !settings.hidden })">
              <Eye v-if="settings.hidden" /><EyeOff v-else />{{ settings.hidden ? '恢复上榜' : '隐藏排名' }}
            </button>
            <div class="divider"></div>
          </template>
          <p class="hint">{{ settings.local ? '停止后保留已同步的本地成绩。' : '停止本机上传不会撤下已上传的成绩，也不会影响其他设备。' }}</p>
          <button class="btn" :disabled="locked" @click="send('rank.revoke')"><CloudOff />{{ settings.local ? '停止本机同步' : '停止本机上传' }}</button>
          <button v-if="profile?.canManage" class="btn danger" :disabled="locked" @click="send('rank.delete')"><Trash2 />删除我的排行榜数据</button>
        </section>
      </template>

      <section v-if="rank.activity.length" class="card stack">
        <h2 class="row"><History />最近同步</h2>
        <ol class="history">
          <li v-for="(line, index) in rank.activity" :key="index">{{ line }}</li>
        </ol>
      </section>
      <DeveloperSettings :settings="settings" :disabled="locked" @save="send('rank.settings.update', $event)" />
    </template>
  </div>
</template>

<style scoped>
.owner { --avatar-size: clamp(52px, 16vw, 74px); gap: 18px; padding-block: 5px; }
.owner h2 { font-size: 20px; }
.pairing { display: block; text-align: center; font: 700 clamp(18px, 5vw, 24px)/1.8 monospace; letter-spacing: .07em; }
.owner .stack { gap: 6px; }
.owner .icon-box { width: var(--avatar-size); height: var(--avatar-size); border-radius: 50%; }
.labels, .actions { flex-wrap: wrap; gap: 8px; }
.actions .btn { flex: 1 0 auto; padding-inline: 12px; }
h2 svg { color: var(--accent); }
.worn { padding: 12px; border-radius: 14px; background: var(--surface-alt); }
.history { margin: 0; padding: 0; list-style: none; font-size: 14px; }
.history li { padding: 0 0 12px 19px; position: relative; }
.history li:last-child { padding-bottom: 0; }
.history li::before, .history li:not(:last-child)::after { position: absolute; content: ''; background: var(--line); }
.history li::before { width: 8px; height: 8px; top: 6px; left: 0; border-radius: 50%; }
.history li:first-child::before { background: var(--accent); }
.history li:not(:last-child)::after { width: 2px; left: 3px; top: 17px; bottom: -3px; }
</style>
