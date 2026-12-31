<script setup lang="ts">
import { computed } from 'vue'
import {
  ChevronDown, ChevronRight, Gamepad2, ListOrdered, LoaderCircle, RefreshCw,
  Share2, Trophy, UserRound, Watch, WifiOff,
} from 'lucide-vue-next'
import { useRank } from './rank'
import Avatar from './rank/Avatar.vue'
import Consent from './rank/Consent.vue'
import Standings from './rank/Standings.vue'
import Status from './rank/Status.vue'

const { rank, profile, settings, locked, loading, send, navigate, refresh, consent } = useRank('rank')
const game = computed(() => rank.value.games.find(item => item.id === rank.value.selectedGame))
const selected = computed(() => game.value?.boards.find(item => item.id === rank.value.selectedBoard))
const periods: Record<string, string> = { all: '总榜', week: '本周', day: '今日' }
const scope = computed(() => rank.value.period === 'day' ? '今日零点至今'
  : rank.value.period === 'week' ? '本周一至今' : '历年最佳')

function select(event: Event, key: 'game' | 'board' | 'deviceModel') {
  const input = event.target as HTMLSelectElement
  const value = input.value
  // The native picker updates before the host can accept or reject a change.
  input.value = key === 'game' ? rank.value.selectedGame ?? ''
    : key === 'board' ? rank.value.selectedBoard ?? '' : rank.value.deviceModel
  void send('rank.board', { [key]: value })
}
</script>

<template>
  <div class="page">
    <header class="row between">
      <div class="grow">
        <h1>游戏排行榜</h1>
        <p class="row hint device">
          <Watch />
          <span v-if="!rank.devices.length">{{ rank.refreshing ? '正在读取设备…' : '手环未连接' }}</span>
          <span v-else-if="rank.devices.length === 1">已连接 {{ rank.devices[0] || '手环' }}</span>
          <span v-else>已连接 {{ rank.devices.length }} 台设备</span>
        </p>
      </div>
      <button class="icon-btn" aria-label="前往官网分享榜单" title="前往官网分享榜单" :disabled="locked" @click="send('rank.help')"><Share2 /></button>
      <button class="icon-btn" aria-label="刷新排行榜" title="刷新排行榜" :disabled="locked" @click="refresh"><RefreshCw :class="{ spin: loading }" /></button>
    </header>
    <Status :rank="rank" />
    <template v-if="!rank.storageError">
      <Consent v-if="!settings.consent" :rank="rank" :disabled="locked" @consent="consent" />
      <button v-else class="card row identity" @click="navigate('profile')">
        <Avatar v-if="profile" :person="profile" />
        <span v-else class="icon-box"><UserRound /></span>
        <span class="grow">
          <bdi>{{ profile?.name || (loading ? '正在读取账号…' : '未读取到账号') }}</bdi>
          <small v-if="rank.board?.me" class="personal">第 {{ rank.board.me.rank }} 名 · {{ rank.board.me.score }}</small>
          <small v-else class="hint">{{ settings.hidden ? '已隐藏排名' : profile?.playerPrefix && rank.board ? '暂未上榜' : '账号与隐私' }}</small>
        </span>
        <span class="badge" :class="{ warning: settings.hidden }">{{ settings.local ? '本地模式' : settings.hidden ? '已隐藏' : '上传已开启' }}</span>
        <ChevronRight class="muted" />
      </button>

      <div v-if="rank.games.length" class="card stack controls">
        <div class="filters">
          <label class="picker">
            <Gamepad2 />
            <select class="input" aria-label="选择游戏" :value="rank.selectedGame" :disabled="locked" @change="select($event, 'game')">
              <option v-for="item in rank.games" :key="item.id" :value="item.id">{{ item.name || item.id }}</option>
            </select>
            <ChevronDown />
          </label>
          <label v-if="game && game.boards.length > 1" class="picker">
            <ListOrdered />
            <select class="input" aria-label="选择榜单" :value="rank.selectedBoard" :disabled="locked" @change="select($event, 'board')">
              <option v-for="item in game.boards" :key="item.id" :value="item.id">{{ item.name }}</option>
            </select>
            <ChevronDown />
          </label>
          <label v-if="selected" class="picker">
            <Watch />
            <select class="input" aria-label="设备型号" :disabled="locked || !rank.deviceModels.length"
              :title="rank.deviceModel || '全部型号'" :value="rank.deviceModel" @change="select($event, 'deviceModel')">
              <option value="">全部型号</option>
              <option v-for="model in rank.deviceModels" :key="model" :value="model">{{ model }}</option>
            </select>
            <ChevronDown />
          </label>
        </div>
        <div v-if="selected && selected.periods.length > 1" class="segments" role="group" aria-label="榜单周期">
          <button v-for="period in selected.periods" :key="period" :aria-pressed="rank.period === period" :disabled="locked"
            @click="rank.period !== period && send('rank.board', { period })">{{ periods[period] || period }}</button>
        </div>
      </div>

      <section class="card stack board" aria-label="排名与成绩" :aria-busy="loading">
        <div v-if="rank.board || selected" class="row">
          <span class="icon-box"><Trophy /></span>
          <div class="grow">
            <h2>{{ rank.board?.name || selected?.name }}</h2>
            <p class="hint">{{ scope }}<template v-if="rank.board"> · {{ rank.board.total }} 人上榜</template></p>
          </div>
          <span v-if="loading && rank.board" class="hint" role="status">更新中…</span>
        </div>
        <div v-if="loading && !rank.board" class="empty" role="status">
          <span class="hint">{{ rank.games.length ? '正在加载排行榜…' : '正在读取游戏列表…' }}</span>
          <div v-for="n in 3" :key="n" class="skeleton" aria-hidden="true"></div>
        </div>
        <div v-else-if="rank.boardError" class="empty" role="alert">
          <WifiOff /><p>{{ rank.boardError }}</p>
          <button class="btn compact" :disabled="locked" @click="refresh"><RefreshCw />重新加载</button>
        </div>
        <Standings v-else-if="rank.board?.entries.length" :board="rank.board" :show-model="!rank.deviceModel" />
        <div v-else class="empty" role="status">
          <Trophy v-if="!selected" />
          <strong>{{ !rank.games.length ? '暂无可用的游戏榜单' : '还没有人上榜' }}</strong>
          <p v-if="!rank.games.length && settings.local" class="hint">到「我的」添加调试包名，再从手环同步成绩。</p>
          <p v-else-if="rank.deviceModel || rank.period !== 'all'" class="hint">试试其他型号或周期，查看不同范围的成绩。</p>
          <p v-else-if="rank.games.length" class="hint">在手环上玩一局并同步成绩，再来看看。</p>
          <button class="btn compact" :disabled="locked" @click="refresh"><RefreshCw />刷新</button>
        </div>
      </section>
    </template>
  </div>
</template>

<style scoped>
.device { gap: 5px; margin-top: 3px; }
.device svg { width: 15px; height: 15px; flex: none; }
.identity { padding-block: 14px; text-align: left; }
.identity bdi, .identity small { display: block; }
.identity bdi { font-weight: 700; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.personal { font-weight: 650; color: var(--accent); font-variant-numeric: tabular-nums; }
.filters { display: flex; flex-wrap: wrap; gap: 9px; }
.picker { position: relative; min-width: 0; flex: 1 0 140px; }
.picker svg {
  pointer-events: none;
  position: absolute;
  top: 50%;
  transform: translateY(-50%);
  color: var(--accent);
  left: 12px;
  width: 18px;
  height: 18px;
}
.picker svg:last-child { left: auto; right: 10px; width: 16px; color: var(--muted); }
.picker select {
  display: block;
  appearance: none;
  padding: 0 30px 0 37px;
  height: 46px;
  text-overflow: ellipsis;
  font-size: 14px;
  font-weight: 600;
}
.picker select:disabled { opacity: .74; }
.empty {
  display: grid;
  align-content: center;
  justify-items: center;
  text-align: center;
  min-height: 145px;
  padding-block: 14px;
  gap: 10px;
  color: var(--muted);
}
.empty strong { color: var(--text); }
.skeleton {
  width: 100%; height: 36px;
  background: radial-gradient(circle at 18px 18px, var(--line) 17px, transparent 18px),
    linear-gradient(var(--line) 0 0) 48px center / 36% 12px no-repeat,
    linear-gradient(var(--line) 0 0) right center / 18% 12px no-repeat;
}
@media (prefers-reduced-motion: no-preference) {
  .skeleton { animation: pulse 1s ease-in-out infinite alternate; }
  @keyframes pulse { to { opacity: .4; } }
}
.empty > svg { height: 32px; width: 32px; color: var(--accent); }
@media (max-width: 490px) {
  .picker:first-child:not(:nth-last-child(2)) { flex-basis: 100%; }
}
</style>
