<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { KovelaError } from "@kovela/client";
import type { RankBoardConfig, RankGameConfig } from "@kovela/protocol";
import { useContext } from "../context";

const props = defineProps<{ adminKey: string }>();
const emit = defineEmits<{ unauthorized: [] }>();
const client = useContext().kovela;
const request = new AbortController();
const { signal } = request;
const games = ref<RankGameConfig[]>([]);
const draft = ref<RankGameConfig>();
const busy = ref(false);
const error = ref("");
const notice = ref("");
const original = ref("");
const savedCount = ref(0);
const changed = computed(() => JSON.stringify(draft.value) !== original.value);
const freshBoard = (): RankBoardConfig => ({
  id: "",
  name: "",
  unit: "分",
  min: 1,
  max: 9999999,
  enabled: true,
});

function edit(game?: RankGameConfig) {
  draft.value = game
    ? { ...game, boards: game.boards.map((board) => ({ ...board })) }
    : { id: "", name: "", revision: 0, enabled: true, boards: [freshBoard()] };
  original.value = JSON.stringify(draft.value);
  savedCount.value = game?.boards.length ?? 0;
  error.value = notice.value = "";
}
function discard() {
  return (
    !draft.value || !changed.value || window.confirm("放弃尚未保存的榜单修改？")
  );
}
function failure(e: unknown) {
  if (signal.aborted) return;
  if (e instanceof KovelaError && e.status === 401) return emit("unauthorized");
  error.value = e instanceof Error ? e.message : "操作失败，请重试。";
}
async function load() {
  if (busy.value || !discard()) return;
  busy.value = true;
  error.value = notice.value = "";
  try {
    const result = await client.rankGames(props.adminKey, signal);
    games.value = result.games;
    edit(
      games.value.find((game) => game.id === draft.value?.id) ?? games.value[0],
    );
  } catch (e) {
    failure(e);
  } finally {
    busy.value = false;
  }
}
async function save() {
  if (!draft.value || busy.value) return;
  busy.value = true;
  error.value = notice.value = "";
  try {
    const saved = await client.saveRankGame(
      draft.value,
      props.adminKey,
      signal,
    );
    const index = games.value.findIndex((game) => game.id === saved.id);
    if (index < 0) games.value.push(saved);
    else games.value[index] = saved;
    edit(saved);
    notice.value = saved.enabled
      ? "已保存。刷新官网排行榜和 Kovela 插件即可查看。"
      : "已停用，历史成绩仍保留。";
  } catch (e) {
    failure(e);
  } finally {
    busy.value = false;
  }
}
onMounted(load);
onBeforeUnmount(() => request.abort());
</script>

<template>
  <div class="admin-grid catalog" :aria-busy="busy">
    <section class="card" aria-label="排行榜游戏">
      <div class="row">
        <h2>接入游戏 · {{ games.length }}</h2>
        <button type="button" :disabled="busy" @click="load">刷新</button>
        <button
          type="button"
          :disabled="busy || !draft"
          @click="discard() && edit()"
        >
          新增游戏
        </button>
      </div>
      <p class="muted">
        只管理排行榜，不会修改商品或激活授权。停用后不再展示或接收成绩，重新启用可恢复原榜单。
      </p>
      <button
        v-for="game in games"
        :key="game.id"
        class="game"
        type="button"
        :aria-pressed="!!draft?.revision && game.id === draft.id"
        :disabled="busy"
        @click="discard() && edit(game)"
      >
        <span
          >{{ game.name }}<small class="mono">{{ game.id }}</small></span
        >
        <span class="muted">{{
          game.enabled
            ? `${game.boards.filter((b) => b.enabled).length} 个榜单`
            : "已停用"
        }}</span>
      </button>
      <p v-if="!draft && busy" class="muted">正在读取游戏列表…</p>
      <p v-if="!draft && error" class="alert" role="alert">{{ error }}</p>
    </section>
    <section v-if="draft" class="card" aria-label="编辑排行榜">
      <h2>{{ draft.revision ? "编辑游戏" : "新增游戏" }}</h2>
      <form @submit.prevent="save">
        <fieldset :disabled="busy">
          <label
            >游戏名称<input
              v-model.trim="draft.name"
              required
              maxlength="32"
              placeholder="例如：方块挑战"
          /></label>
          <label
            >应用包名<input
              v-model.trim="draft.id"
              class="mono"
              required
              maxlength="128"
              :readonly="!!draft.revision"
              placeholder="com.example.game"
              spellcheck="false"
          /></label>
          <label class="check"
            ><input
              v-model="draft.enabled"
              type="checkbox"
            />启用游戏排行榜</label
          >
          <p class="muted">
            包名和榜单 ID 须与游戏 SDK
            一致，保存后不可修改。按个人最高分降序排名，自动生成总榜、周榜和日榜。分数范围只校验新提交。
          </p>
          <div
            v-for="(board, index) in draft.boards"
            :key="index"
            class="board"
          >
            <div class="row">
              <h2>榜单 {{ index + 1 }}</h2>
              <label class="check"
                ><input v-model="board.enabled" type="checkbox" />启用</label
              >
              <button
                v-if="index >= savedCount && draft.boards.length > 1"
                type="button"
                @click="draft.boards.splice(index, 1)"
              >
                移除
              </button>
            </div>
            <label
              >榜单 ID<input
                v-model.trim="board.id"
                class="mono"
                :readonly="index < savedCount"
                required
                maxlength="32"
                pattern="[a-z0-9_\-]+"
                placeholder="classic"
                spellcheck="false"
            /></label>
            <div class="pair">
              <label
                >榜单名称<input
                  v-model.trim="board.name"
                  required
                  maxlength="32"
                  placeholder="经典模式"
              /></label>
              <label
                >单位<input v-model.trim="board.unit" required maxlength="8"
              /></label>
              <label
                >最低分<input
                  v-model.number="board.min"
                  required
                  min="1"
                  step="1"
                  type="number"
              /></label>
              <label
                >最高分<input
                  v-model.number="board.max"
                  required
                  :min="board.min || 1"
                  step="1"
                  type="number"
              /></label>
            </div>
          </div>
          <button
            type="button"
            :disabled="draft.boards.length >= 16"
            @click="draft.boards.push(freshBoard())"
          >
            + 添加榜单
          </button>
          <p v-if="error" class="alert" role="alert">{{ error }}</p>
          <p v-if="notice && !changed" class="ok" role="status">{{ notice }}</p>
          <button type="submit" class="primary" :disabled="!changed">
            {{ busy ? "处理中…" : "保存配置" }}
          </button>
        </fieldset>
      </form>
    </section>
  </div>
</template>

<style scoped>
.catalog fieldset,
.board,
.pair {
  display: grid;
  gap: 14px;
  min-width: 0;
}
.catalog fieldset {
  padding: 0;
  border: none;
  margin: 0;
}
.catalog label,
.catalog input {
  min-width: 0;
}
.catalog input[readonly] {
  color: var(--muted);
  background: var(--field);
}
.board {
  border-top: 1px solid var(--line);
  padding-top: 16px;
}
.pair {
  grid-template-columns: repeat(2, minmax(0, 1fr));
}
.catalog .game {
  justify-content: space-between;
  gap: 12px;
  height: auto;
  padding: 14px;
  text-align: left;
  min-width: 0;
}
.game span:first-child {
  min-width: 0;
  overflow-wrap: anywhere;
}
.game small {
  display: block;
  margin-top: 4px;
}
.game span:last-child {
  flex-shrink: 0;
}
.catalog .game[aria-pressed="true"] {
  background: #15392b;
  border-color: #34b27d;
}
.catalog .row h2 {
  margin-right: auto;
}
</style>
