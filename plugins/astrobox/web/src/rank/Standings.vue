<script setup lang="ts">
import { computed } from 'vue'
import { Crown } from 'lucide-vue-next'
import type { RankSnapshot } from '../rank'
import Avatar from './Avatar.vue'

const props = defineProps<{
  board: NonNullable<RankSnapshot['board']>
  showModel: boolean
}>()
const podium = computed(() => props.board.entries.slice(0, 3))
const rest = computed(() => props.board.entries.slice(3))
</script>

<template>
  <ol aria-label="前三名" class="podium">
    <li v-for="entry in podium" :key="entry.rank" :data-rank="entry.rank" :class="{ mine: entry.me }">
      <div class="medallion">
        <Crown v-if="entry.rank === 1" class="crown" aria-hidden="true" />
        <Avatar :person="entry" />
      </div>
      <div class="step">
        <span class="place"><span class="sr-only">第</span>{{ entry.rank }}<span class="sr-only">名</span></span>
        <div class="player">
          <bdi :title="entry.name">{{ entry.name }}</bdi>
          <span v-if="entry.me" class="me">我</span>
        </div>
        <strong class="score">{{ entry.score }}</strong>
        <bdi v-if="showModel" class="model" :title="entry.deviceModel">{{ entry.deviceModel || '型号未知' }}</bdi>
      </div>
    </li>
  </ol>
  <ol v-if="rest.length" :start="rest[0].rank" aria-label="其他上榜玩家" class="ladder">
    <li v-for="entry in rest" :key="entry.rank" class="row" :class="{ mine: entry.me }">
      <span class="position">{{ entry.rank }}</span>
      <Avatar :person="entry" />
      <div class="grow">
        <div class="player">
          <bdi :title="entry.name">{{ entry.name }}</bdi>
          <span v-if="entry.me" class="me">我</span>
        </div>
        <bdi v-if="showModel" class="model" :title="entry.deviceModel">{{ entry.deviceModel || '型号未知' }}</bdi>
      </div>
      <strong class="score">{{ entry.score }}</strong>
    </li>
  </ol>
  <p v-if="board.total > board.entries.length" class="hint limit">仅展示前 {{ board.entries.length }} 名</p>
</template>

<style scoped>
ol { list-style: none; margin: 0; padding: 0; font-variant-numeric: tabular-nums; }
.podium {
  display: flex;
  justify-content: center;
  align-items: stretch;
  gap: clamp(5px, 1.6vw, 12px);
  padding-top: 25px;
}
.podium li {
  --metal: #dcad8f;
  --medal-ink: #542e18;
  --avatar-size: clamp(42px, 12.7vw, 64px);
  display: flex;
  flex-direction: column;
  align-items: center;
  min-width: 0;
  flex: 1;
  max-width: 240px;
  padding-top: 36px;
  gap: 19px;
}
.podium li[data-rank='2'] {
  --metal: #c5c6cd;
  --medal-ink: #37383d;
  order: -1;
  padding-top: 24px;
}
.podium li[data-rank='1'] {
  --metal: #ebc36a;
  --medal-ink: #553500;
  --avatar-size: clamp(51px, 15vw, 76px);
  padding-top: 0;
}
.medallion {
  position: relative;
  display: flex;
  border-radius: 50%;
  box-shadow: 0 0 0 3px var(--surface), 0 0 0 5px var(--metal);
}
.crown {
  width: 25px;
  height: 25px;
  position: absolute;
  top: -29px;
  left: 50%;
  transform: translateX(-50%);
  color: #d98d0e;
  fill: var(--metal);
}
.step {
  position: relative;
  flex: 1;
  width: 100%;
  min-height: 92px;
  padding: 18px 5px 12px;
  border-radius: 17px 17px 9px 9px;
  background: var(--surface-alt);
  text-align: center;
}
.mine .step { box-shadow: inset 0 0 0 2px var(--accent); }
.place {
  display: grid;
  place-items: center;
  position: absolute;
  top: -10px;
  left: 50%;
  transform: translateX(-50%);
  border-radius: 9px;
  width: 28px;
  height: 21px;
  font-size: 13px;
  font-weight: 800;
  background: var(--metal);
  color: var(--medal-ink);
}
.player { display: flex; align-items: center; gap: 4px; font-size: 14px; font-weight: 650; }
.podium .player { justify-content: center; }
bdi { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.me { flex: none; color: var(--accent); font-size: 12px; font-weight: 750; }
.score { display: block; font-weight: 780; overflow-wrap: anywhere; font-size: clamp(14px, 4vw, 19px); }
.podium .score { margin-block: 4px; line-height: 1.25; letter-spacing: -0.025em; }
.model { color: var(--muted); font-size: 12px; }
.ladder { margin-inline: -8px; }
.ladder li { padding: 11px 8px; }
.ladder li + li { border-top: 1px solid var(--line); }
.ladder li.mine { border-radius: 14px; background: var(--accent-soft); }
.ladder li.mine, .ladder li.mine + li { border-color: transparent; }
.position { width: 22px; flex: none; text-align: center; color: var(--muted); font-size: 14px; font-weight: 650; }
.ladder .score { max-width: 44%; text-align: right; font-size: 16px; }
.limit { text-align: center; }
@media (max-width: 374px) {
  .podium { margin-inline: -9px; }
  .podium .player { font-size: 13px; }
  .ladder .row { --avatar-size: 32px; gap: 7px; }
  .ladder .score { font-size: 14px; }
}
</style>
