<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, shallowRef } from "vue";
import { Download, Share2, X } from "lucide-vue-next";
import { deviceScope, periods, sourceModel, type Poster } from "../data/rank";
import { renderPoster } from "../data/rankPoster";
import { lockScroll } from "../motion/smooth";

const props = defineProps<{ poster: Poster }>();
const emit = defineEmits<{ close: [] }>();
const dialog = ref<HTMLDialogElement>();
const url = ref("");
const file = shallowRef<File>();
const canShare = ref(false);
const error = ref("");
const { game, period, personal, entries, deviceModel } = props.poster;
const heading = `${game.name} · ${periods[period]}${personal ? "个人成绩" : `前 ${entries.length} 名`}`;
const scope = `设备范围：${deviceScope(deviceModel)}`;
const source = personal ? `成绩设备：${sourceModel(entries[0])}` : "";
const title = [heading, scope, source].filter(Boolean).join(" · ");
let closed = false;

async function generate() {
  error.value = "";
  try {
    const png = await renderPoster(props.poster);
    if (closed) return;
    url.value = URL.createObjectURL(png);
    file.value = new File(
      [png],
      `Kovela-${game.id}-${period}-${personal ? entries[0].rank : "top"}.png`,
      { type: "image/png" },
    );
    canShare.value = !!navigator.canShare?.({ files: [file.value] });
  } catch {
    error.value = "图片生成失败，请重试。";
  }
}

async function share() {
  if (!file.value) return;
  try {
    await navigator.share({ files: [file.value], title });
  } catch (reason) {
    if (!(reason instanceof DOMException && reason.name === "AbortError"))
      error.value = "系统分享不可用，请下载图片。";
  }
}

onMounted(() => {
  dialog.value?.showModal();
  lockScroll(true);
  void generate();
});
onBeforeUnmount(() => {
  closed = true;
  dialog.value?.close();
  lockScroll(false);
  if (url.value) URL.revokeObjectURL(url.value);
});
</script>

<template>
  <dialog
    ref="dialog"
    aria-labelledby="share-title"
    aria-describedby="share-scope"
    data-lenis-prevent
    @close="emit('close')"
    @click.self="dialog?.close()"
  >
    <div class="panel">
      <header>
        <div>
          <h2 id="share-title">{{ heading }}</h2>
          <small id="share-scope">{{ scope }}<template v-if="source"> · {{ source }}</template></small>
        </div>
        <button aria-label="关闭预览" title="关闭预览" @click="dialog?.close()">
          <X :size="21" />
        </button>
      </header>
      <img
        v-if="url"
        :src="url"
        :alt="title + '分享图预览'"
        width="1440"
        height="1800"
      />
      <p v-else-if="!error" role="status">正在生成分享图…</p>
      <p v-if="error" role="alert">{{ error }}</p>
      <footer>
        <button v-if="error && !url" @click="generate">重新生成</button>
        <a v-if="url" :href="url" :download="file?.name"
          ><Download :size="18" />下载 PNG</a
        >
        <button v-if="canShare" @click="share">
          <Share2 :size="17" />分享
        </button>
      </footer>
    </div>
  </dialog>
</template>

<style scoped>
dialog {
  padding: 0;
  border: 0;
  border-radius: 26px;
  width: min(92vw, 490px);
  max-height: 94dvh;
  overscroll-behavior: contain;
  color: var(--fg);
}
dialog::backdrop {
  background: #12141999;
  backdrop-filter: blur(8px);
}
.panel {
  padding: 14px 18px 20px;
}
header,
footer,
button,
a {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 9px;
}
header {
  justify-content: space-between;
  margin-bottom: 12px;
}
header small {
  display: block;
  color: var(--fg-2);
  font-size: 12px;
  margin-top: 5px;
  line-height: 1.45;
  overflow-wrap: anywhere;
}
h2 {
  font-size: 16px;
  margin: 0;
}
button,
a {
  border: 0;
  border-radius: 28px;
  color: inherit;
  background: var(--paper);
  height: 44px;
  font-size: 15px;
  font-weight: 600;
}
header button {
  width: 36px;
  height: 36px;
  flex: none;
}
img {
  width: min(100%, 55dvh);
  height: auto;
  border-radius: 12px;
  margin: auto;
  border: 1px solid var(--line);
}
p {
  text-align: center;
  color: var(--fg-2);
  margin: 48px 0;
}
footer {
  margin-top: 16px;
}
footer > * {
  flex: 1;
}
a {
  text-decoration: none;
  background: var(--fg);
  color: white;
}
button:hover,
a:hover {
  background: var(--brand-a);
  color: white;
}
</style>
