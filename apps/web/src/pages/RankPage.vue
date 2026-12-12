<script setup lang="ts">
import {
  computed,
  onBeforeUnmount,
  onMounted,
  ref,
  shallowRef,
} from "vue";
import {
  ArrowUpRight,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ImageDown,
  LoaderCircle,
  RefreshCw,
  Share2,
  Trophy,
  Watch,
  WifiOff,
} from "lucide-vue-next";
import { astroboxUrl } from "../data/games";
import {
  avatarPath,
  deviceScope,
  formatDate,
  initial,
  periods,
  ranking,
  rankingGames,
  sourceModel,
  type Entry,
  type Period,
  type Poster,
  type RankedGame,
  type Ranking,
} from "../data/rank";
import { scrollToTarget } from "../motion/smooth";
import RankShare from "../components/RankShare.vue";

const games = shallowRef<RankedGame[]>([]);
const game = shallowRef<RankedGame>();
const period = ref<Period>("all");
const deviceModel = ref("");
const deviceModels = shallowRef<string[]>([]);
const result = shallowRef<Ranking>();
const podium = shallowRef<Entry[]>([]);
const cursors = ref([""]);
const loading = ref(true);
const failed = ref(false);
const poster = shallowRef<Poster>();
const table = ref<HTMLElement>();
const page = computed(() => cursors.value.length);
const range = computed(
  () =>
    ({ all: "历年最佳", week: "本周一至今", day: "今日 00:00 至今" })[
      period.value
    ],
);
let request: AbortController | undefined;
let snapshot = "";

async function load() {
  request?.abort();
  const active = (request = new AbortController());
  const timeout = window.setTimeout(() => active.abort(), 15000);
  failed.value = false;
  loading.value = true;
  result.value = undefined;
  try {
    if (!game.value) {
      const catalog = await rankingGames(active.signal);
      if (active.signal.aborted) return;
      games.value = catalog;
      game.value = catalog[0];
      if (!game.value) return;
    }
    const cursor = cursors.value[page.value - 1];
    const model = deviceModel.value;
    const data = await ranking(game.value, period.value, cursor, active.signal, model);
    if (request !== active || active.signal.aborted) return;
    // Options cover the whole board, including on empty daily/weekly pages.
    if (!cursor) {
      deviceModels.value = Array.isArray(data.deviceModels)
        ? [...new Set(data.deviceModels.filter((m) => typeof m === "string" && m.trim()))]
        : [];
    }
    // A retired model or an older API must never label global results as filtered.
    if (model && (data.deviceModel !== model || !deviceModels.value.includes(model))) {
      select(game.value, period.value, "");
      return;
    }
    if (data.deviceModel && data.deviceModel !== model) throw new Error("Unexpected device scope");
    result.value = data;
    if (!cursor) {
      podium.value = data.entries.slice(0, 5);
      snapshot = formatDate(Date.now());
    }
  } catch {
    if (request === active) failed.value = true;
  } finally {
    clearTimeout(timeout);
    if (request === active) {
      failed.value ||= active.signal.aborted;
      loading.value = false;
    }
  }
}

function select(selected: RankedGame, next: Period, model = deviceModel.value) {
  if (game.value?.productId !== selected.productId || game.value.board.id !== selected.board.id) {
    deviceModels.value = [];
    model = "";
  }
  deviceModel.value = model;
  game.value = selected;
  period.value = selected.board.periods.includes(next)
    ? next
    : selected.board.periods[0];
  cursors.value = [""];
  podium.value = [];
  void load();
}

function changeModel(event: Event) {
  if (game.value) select(game.value, period.value, (event.target as HTMLSelectElement).value);
}

function turn(forward: boolean) {
  if (loading.value) return;
  if (forward && result.value?.nextCursor)
    cursors.value.push(result.value.nextCursor);
  else if (!forward && page.value > 1) cursors.value.pop();
  else return;
  if (table.value)
    scrollToTarget(table.value, { offset: -90, immediate: true });
  void load();
}

function share(entry?: Entry) {
  if (!game.value || !result.value || loading.value || failed.value) return;
  poster.value = {
    game: game.value,
    period: period.value,
    deviceModel: deviceModel.value,
    personal: !!entry,
    entries: entry ? [entry] : podium.value,
    date: entry ? formatDate(entry.achievedAt) : snapshot,
  };
}

onMounted(load);
onBeforeUnmount(() => {
  request?.abort();
  request = undefined;
});
</script>

<template>
  <div class="rank-page shell">
    <header class="rank-head">
      <div>
        <p class="eyebrow"><span class="eyebrow-dot" />Kovela Rank</p>
        <h1>游戏<span class="grad-text">排行榜</span></h1>
      </div>
      <button
        class="action"
        :disabled="loading || failed || !podium.length"
        @click="share()"
      >
        <Share2 :size="17" />分享榜单
      </button>
    </header>

    <div v-if="game" class="content" :style="{ '--game-tint': game.tint }">
      <aside>
        <div class="game-picker" role="group" aria-label="选择游戏">
          <button
            v-for="item in games"
            :key="item.id"
            :aria-pressed="game.id === item.id"
            @click="select(item, period)"
          >
            <img :src="item.logo" alt="" width="48" height="48" />
            <span
              >{{ item.name }}<small :class="{ multiple: item.multiple }">{{ item.board.name }}</small></span
            >
            <ChevronRight :size="18" />
          </button>
        </div>
        <a
          v-if="game.cover"
          class="game-link"
          :href="astroboxUrl(game.productId)"
          target="_blank"
          rel="noopener noreferrer"
        >
          <img :src="game.cover" :alt="game.name" width="1200" height="800" />
          在 AstroBox 获取 <ArrowUpRight :size="18" />
        </a>
      </aside>
      <section ref="table" aria-label="成绩榜" :aria-busy="loading">
        <div class="toolbar">
          <div>
            <h2>{{ game.board.name }}</h2>
            <p>
              {{ range
              }}<template v-if="result">
                · {{ result.total.toLocaleString() }} 人上榜</template
              >
            </p>
          </div>
          <label class="model-filter">
            <Watch :size="16" aria-hidden="true" />
            <select
              id="rank-device-model"
              name="deviceModel"
              aria-label="设备型号"
              :value="deviceModel"
              :title="deviceScope(deviceModel)"
              :disabled="!deviceModels.length"
              @change="changeModel"
            >
              <option value="">{{ deviceScope("") }}</option>
              <option v-for="model in deviceModels" :key="model" :value="model">{{ model }}</option>
            </select>
            <ChevronDown :size="15" aria-hidden="true" />
          </label>
          <div class="tools">
            <div class="period" role="group" aria-label="榜单周期">
              <button
                v-for="p in game.board.periods"
                :key="p"
                :aria-pressed="period === p"
                @click="select(game, p)"
              >
                {{ periods[p] }}
              </button>
            </div>
            <button
              class="icon"
              :disabled="loading"
              title="刷新榜单"
              aria-label="刷新榜单"
              @click="select(game, period)"
            >
              <RefreshCw :size="17" />
            </button>
          </div>
        </div>
        <template v-if="result?.entries.length">
          <div class="columns labels" aria-hidden="true">
            <span>名次</span><span>玩家</span><span class="date">达成日期</span
            ><span>成绩</span><span>分享</span>
          </div>
          <ol :start="result.entries[0].rank">
            <li
              v-for="entry in result.entries"
              :key="entry.player.id"
              class="columns"
              :data-position="entry.rank"
            >
              <span class="number latin">{{
                String(entry.rank).padStart(2, "0")
              }}</span>
              <div class="player">
                <span class="avatar" aria-hidden="true">
                  {{ initial(entry.player.name) }}
                  <img
                    v-if="avatarPath(entry.player)"
                    :key="avatarPath(entry.player)"
                    :src="avatarPath(entry.player)"
                    alt=""
                    @error="($event.target as HTMLImageElement).hidden = true"
                  />
                </span>
                <div class="identity">
                  <bdi :title="entry.player.name">{{ entry.player.name }}</bdi>
                  <bdi class="device-model" :title="sourceModel(entry)">{{ sourceModel(entry) }}</bdi>
                </div>
              </div>
              <span class="date">{{ formatDate(entry.achievedAt) }}</span>
              <span class="score"
                >{{ entry.value.toLocaleString() }}
                <small>{{ game.board.unit }}</small></span
              >
              <button
                class="icon"
                :aria-label="`分享 ${entry.player.name} 的成绩`"
                title="分享个人成绩"
                @click="share(entry)"
              >
                <ImageDown :size="18" />
              </button>
            </li>
          </ol>
        </template>
        <div v-else-if="!loading && !failed" class="state" role="status">
          <Trophy :size="42" /><strong>{{
            page === 1 ? "还没有玩家上榜" : "这一页没有成绩了"
          }}</strong>
          <p v-if="page === 1">在手环的排行榜页同步成绩，争当第一名。</p>
        </div>
        <div v-if="loading || failed" class="state" role="status">
          <template v-if="loading"
            ><LoaderCircle class="spin" :size="30" />正在加载排行榜…</template
          >
          <template v-else
            ><WifiOff :size="32" /><strong>榜单暂时无法加载</strong
            ><button class="action" @click="load">重新加载</button></template
          >
        </div>
        <div class="foot">
          <small>北京时间 · 同分按先后排序</small>
          <nav v-if="page > 1 || result?.nextCursor" aria-label="排行榜分页">
            <button
              class="icon"
              title="上一页"
              aria-label="上一页"
              :disabled="loading || page === 1"
              @click="turn(false)"
            >
              <ChevronLeft :size="18" />
            </button>
            <span>第 {{ page }} 页</span>
            <button
              class="icon"
              title="下一页"
              aria-label="下一页"
              :disabled="loading || !result?.nextCursor"
              @click="turn(true)"
            >
              <ChevronRight :size="18" />
            </button>
          </nav>
        </div>
      </section>
    </div>
    <div v-else class="state" role="status">
      <template v-if="loading"
        ><LoaderCircle class="spin" :size="30" />正在加载游戏…</template
      >
      <template v-else
        ><strong>{{
          failed ? "游戏列表暂时无法加载" : "目前没有开放的榜单"
        }}</strong
        ><button class="action" @click="load">重新加载</button></template
      >
    </div>
    <RankShare v-if="poster" :poster="poster" @close="poster = undefined" />
  </div>
</template>

<style scoped>
.rank-page {
  max-width: 1140px;
  padding-block: 140px 120px;
}
.rank-page :is(h1, h2, p, ol) {
  margin: 0;
  letter-spacing: 0;
}
.rank-head,
.toolbar,
.foot,
.tools,
nav,
button,
.player,
.game-link {
  display: flex;
  align-items: center;
  gap: 12px;
}
.rank-head,
.toolbar,
.foot {
  justify-content: space-between;
}
.rank-head {
  align-items: flex-end;
  padding-bottom: 44px;
}
.rank-head h1 {
  margin-top: 14px;
  font-size: 68px;
  line-height: 1.1;
  font-weight: 800;
}
button {
  justify-content: center;
  background: none;
  border: 0;
  padding: 0;
  transition:
    background 0.2s,
    color 0.2s;
}
button:disabled {
  cursor: default;
  opacity: 0.38;
}
.action {
  color: white;
  background: var(--fg);
  padding: 0 24px;
  border-radius: 28px;
  height: 50px;
  font-weight: 600;
  font-size: 15px;
}
.action:hover:not(:disabled) {
  background: #235cca;
}
.content {
  display: grid;
  grid-template-columns: 28% minmax(0, 1fr);
  gap: 6%;
}
aside {
  min-width: 0;
}
.game-picker {
  display: grid;
  gap: 6px;
}
.game-picker span, .toolbar h2 {
  min-width: 0;
  overflow-wrap: anywhere;
}
.game-picker button {
  min-width: 0;
  padding: 16px;
  border-radius: 20px;
  justify-content: flex-start;
  text-align: left;
  font-size: 17px;
  font-weight: 650;
}
.game-picker button[aria-pressed="true"] {
  background: white;
  box-shadow: 0 15px 35px -26px var(--shadow);
}
.game-picker button:hover {
  background: #ffffffaa;
}
.game-picker img {
  border-radius: 14px;
}
.game-picker small {
  display: block;
  margin-top: 4px;
  color: var(--fg-2);
  font-size: 13px;
  font-weight: 450;
}
.game-picker svg {
  margin-left: auto;
  visibility: hidden;
}
.game-picker [aria-pressed="true"] svg {
  visibility: visible;
}
.game-link {
  margin-top: 30px;
  text-decoration: none;
  color: var(--fg-2);
  font-size: 14px;
  font-weight: 600;
  flex-wrap: wrap;
  justify-content: space-between;
}
.game-link img {
  width: 100%;
  height: auto;
  border-radius: 20px;
}
.game-link:hover {
  color: var(--brand-a);
}
.toolbar {
  min-height: 80px;
}
.toolbar h2 {
  font-size: 26px;
}
.toolbar p {
  color: var(--fg-2);
  font-size: 13px;
  margin-top: 6px;
}
.model-filter {
  position: relative;
  flex: 1;
  min-width: 0;
  max-width: 224px;
  margin-left: auto;
}
.model-filter select {
  display: block;
  appearance: none;
  width: 100%;
  height: 46px;
  padding: 0 32px 0 38px;
  font-size: 14px;
  text-overflow: ellipsis;
  border-radius: 24px;
  border: 1px solid var(--line);
  background: #fff9;
  cursor: pointer;
}
.model-filter select:hover:not(:disabled) {
  background: white;
  border-color: var(--line-2);
}
.model-filter select:disabled {
  cursor: default;
  color: var(--fg-2);
  opacity: 1;
}
.model-filter svg {
  position: absolute;
  top: 50%;
  transform: translateY(-50%);
  color: var(--fg-2);
  pointer-events: none;
}
.model-filter svg:first-child { left: 14px; }
.model-filter svg:last-child { right: 12px; }
.period {
  display: flex;
  padding: 4px;
  border-radius: 30px;
  background: #fff9;
  border: 1px solid var(--line);
}
.period button {
  height: 36px;
  width: 64px;
  font-size: 14px;
  border-radius: 24px;
}
.period button[aria-pressed="true"] {
  background: var(--fg);
  color: white;
}
.icon {
  width: 40px;
  height: 40px;
  border-radius: 50%;
  color: var(--fg-2);
}
.icon:hover:not(:disabled),
.period button[aria-pressed="false"]:hover {
  background: white;
  color: var(--brand-a);
}
.columns {
  display: grid;
  grid-template-columns: 64px minmax(0, 1fr) 126px 132px 40px;
  align-items: center;
  gap: 8px;
}
.labels {
  padding-block: 24px 14px;
  border-bottom: 1px solid var(--line-2);
  color: var(--fg-2);
  font-size: 13px;
}
.labels :last-child {
  text-align: center;
}
ol {
  list-style: none;
  padding: 0;
}
li {
  min-height: 74px;
  border-bottom: 1px solid var(--line);
}
.number {
  font-size: 21px;
  color: var(--fg-2);
  font-variant-numeric: tabular-nums;
}
[data-position="1"] {
  --medal: #ffda75;
}
[data-position="2"] {
  --medal: #d7e1eb;
}
[data-position="3"] {
  --medal: #fac09c;
}
li:is([data-position="1"], [data-position="2"], [data-position="3"]) .number {
  display: grid;
  place-items: center;
  width: 36px;
  height: 36px;
  background: var(--medal);
  color: var(--fg);
  border-radius: 50%;
  font-size: 18px;
}
.player {
  min-width: 0;
  font-weight: 600;
}
.avatar {
  position: relative;
  display: grid;
  place-items: center;
  flex: none;
  width: 40px;
  height: 40px;
  background: var(--game-tint);
  border: 1px solid var(--line);
  border-radius: 50%;
  overflow: hidden;
}
.avatar img {
  position: absolute;
  width: 100%;
  height: 100%;
  object-fit: cover;
}
.avatar img[hidden] {
  display: none;
}
.identity {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  min-width: 0;
  gap: 3px;
}
.identity bdi {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.device-model {
  font-size: 12px;
  font-weight: 450;
  color: var(--fg-2);
}
.date {
  color: var(--fg-2);
  font-size: 13px;
}
.score,
.labels :nth-child(4) {
  text-align: right;
  padding-right: 20px;
}
.score {
  font-size: 19px;
  font-weight: 700;
  font-variant-numeric: tabular-nums;
}
.score small,
.foot small {
  font-size: 12px;
  color: var(--fg-2);
  font-weight: 500;
}
.foot {
  margin-top: 24px;
  font-size: 14px;
  flex-wrap: wrap;
}
nav .icon,
.tools .icon {
  border: 1px solid var(--line-2);
}
.state {
  min-height: 340px;
  display: grid;
  gap: 16px;
  align-content: center;
  justify-items: center;
  text-align: center;
  font-size: 15px;
  color: var(--fg-2);
  border-block: 1px solid var(--line);
  margin-top: 16px;
}
.state strong {
  font-size: 21px;
  color: var(--fg);
}
@media (prefers-reduced-motion: no-preference) {
  .spin {
    animation: rotate 1.2s linear infinite;
  }
  @keyframes rotate {
    to {
      transform: rotate(360deg);
    }
  }
}
@media (min-width: 941px) and (max-width: 1090px) {
  .period button { width: 48px; }
  .toolbar h2 { font-size: 22px; }
  .tools { gap: 6px; }
}
@media (max-width: 940px) {
  .rank-page {
    max-width: 760px;
    padding-block: 108px 80px;
  }
  .rank-head h1 {
    font-size: 52px;
  }
  .rank-head {
    padding-bottom: 30px;
  }
  .content {
    grid-template-columns: 100%;
    gap: 24px;
  }
  .game-picker {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
  .game-picker button {
    justify-content: center;
  }
  .game-link,
  .game-picker svg {
    display: none;
  }
}
@media (max-width: 680px) {
  .rank-page {
    padding-block: 94px 62px;
  }
  .rank-head h1 {
    font-size: 36px;
    margin-top: 10px;
  }
  .action {
    padding-inline: 15px;
    font-size: 13px;
    height: 42px;
    gap: 7px;
  }
  .game-picker button {
    font-size: 14px;
    flex-direction: column;
    gap: 7px;
    padding: 10px 0;
    border-radius: 15px;
  }
  .game-picker img {
    width: 42px;
    height: 42px;
  }
  .game-picker small:not(.multiple),
  .date {
    display: none;
  }
  .toolbar {
    min-height: 52px;
    flex-wrap: wrap;
    gap: 12px 4px;
  }
  .toolbar h2 {
    font-size: 18px;
  }
  .toolbar p {
    font-size: 12px;
  }
  .tools {
    gap: 4px;
    margin-left: auto;
  }
  .model-filter {
    order: 1;
    flex: 0 0 100%;
    max-width: none;
  }
  .model-filter select {
    height: 40px;
  }
  .period button {
    width: 44px;
    height: 32px;
    font-size: 13px;
  }
  .columns {
    grid-template-columns: 38px minmax(0, 1fr) auto 36px;
    gap: 5px;
  }
  .number {
    font-size: 17px;
  }
  li {
    min-height: 64px;
  }
  .player {
    font-size: 14px;
    gap: 7px;
  }
  .avatar {
    width: 33px;
    height: 33px;
  }
  .score,
  .labels :nth-child(4) {
    padding-right: 3px;
  }
  .score {
    font-size: 16px;
  }
  .icon {
    width: 36px;
    height: 36px;
  }
  .foot {
    gap: 8px;
  }
  nav {
    gap: 8px;
    margin-left: auto;
  }
}
@media (max-width: 500px) {
  /* Give the source model the score column too, without losing the avatar. */
  li.columns {
    grid-template-columns: 38px 33px minmax(0, 1fr) auto 36px;
    grid-template-areas:
      "position avatar player score share"
      "position avatar model model share";
    align-content: center;
    row-gap: 2px;
  }
  .player, .identity { display: contents; }
  .number { grid-area: position; }
  .avatar { grid-area: avatar; }
  .identity bdi:first-child { grid-area: player; }
  .device-model { grid-area: model; }
  .score { grid-area: score; white-space: nowrap; }
  li .icon { grid-area: share; }
}
@media (max-width: 370px) {
  .rank-head h1 {
    font-size: 30px;
  }
  .toolbar {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
  }
  .model-filter { margin-left: 0; }
  .tools {
    margin-left: 0;
  }
  .action {
    padding-inline: 11px;
  }
}
</style>
