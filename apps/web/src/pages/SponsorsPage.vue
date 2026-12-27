<script setup lang="ts">
import { onMounted, reactive, ref, shallowRef } from "vue";
import { Crown, Heart, Watch } from "lucide-vue-next";

type Group = { names: string[]; anonymous: number };
const tiers = [
  { key: "members", title: "会员赞助者", caption: "Members", icon: Crown },
  { key: "buyers", title: "表盘与快应用支持者", caption: "Watch faces & apps", icon: Watch },
] as const;
const sponsors = shallowRef<Record<"members" | "buyers", Group>>();
const failed = ref(false);
const batch = 24;
const visible = reactive({ members: batch, buyers: batch });

async function load() {
  failed.value = false;
  try {
    const response = await fetch("/api/sponsors");
    if (!response.ok) throw new Error();
    sponsors.value = await response.json();
  } catch {
    failed.value = true;
  }
}
onMounted(load);
</script>

<template>
  <div class="thanks">
    <header class="shell intro">
      <p class="eyebrow"><span class="eyebrow-dot" />Kovela · Sponsors</p>
      <h1 class="display">赞助者<span class="grad-text">鸣谢。</span></h1>
      <p class="lede">感谢每一位购买会员、表盘或快应用的朋友。你们的支持，让我能继续为手腕上的小屏幕做有趣的作品。</p>
      <div class="stamp" aria-hidden="true"><Heart fill="currentColor" /><span>THANK YOU</span></div>
    </header>

    <div class="shell" aria-live="polite">
      <div v-if="failed" class="status">
        暂时无法加载鸣谢名单。<button type="button" @click="load">重新加载</button>
      </div>
      <p v-else-if="!sponsors" class="status">正在加载鸣谢名单…</p>
      <template v-else>
        <section v-for="{ key, title, caption, icon } in tiers" :key="key" :class="key" :aria-label="title">
          <div class="heading">
            <span class="symbol"><component :is="icon" aria-hidden="true" /></span>
            <div>
              <p class="eyebrow">{{ caption }}</p>
              <h2>{{ title }}</h2>
            </div>
            <span class="count"><b class="latin">{{ sponsors[key].names.length + sponsors[key].anonymous }}</b> 位</span>
          </div>
          <ul v-if="sponsors[key].names.length">
            <li v-for="n in Math.min(visible[key], sponsors[key].names.length)" :key="n">
              <bdi>{{ sponsors[key].names[n - 1] }}</bdi>
            </li>
          </ul>
          <p v-if="sponsors[key].anonymous" class="note">
            感谢 {{ sponsors[key].anonymous }} 位匿名支持者。
          </p>
          <p v-else-if="!sponsors[key].names.length" class="note">暂时还没有可展示的名字。</p>
          <button v-if="visible[key] < sponsors[key].names.length" type="button" @click="visible[key] += batch">
            显示更多（剩余 {{ sponsors[key].names.length - visible[key] }} 位）
          </button>
        </section>
        <p class="note">名单随爱发电订单同步更新，昵称已脱敏，排名不分先后。同一账号只显示一次，购买过会员的朋友列在会员组。</p>
      </template>
    </div>
  </div>
</template>

<style scoped>
.thanks {
  padding-block: clamp(128px, 17vh, 200px) clamp(80px, 10vw, 150px);
  background: radial-gradient(ellipse at 78% 12%, #ccece9a6, transparent 36%);
}
.intro {
  position: relative;
  display: grid;
  gap: 24px;
  margin-bottom: clamp(40px, 5vw, 72px);
}
.lede { max-width: min(33em, 70%); }
.stamp {
  position: absolute;
  right: 7%;
  top: 46%;
  transform: translateY(-50%) rotate(12deg);
  display: grid;
  place-items: center;
  align-content: center;
  gap: 0.8em;
  width: 13em;
  aspect-ratio: 1;
  border-radius: 50%;
  outline: 2px dashed var(--brand-b);
  outline-offset: 6px;
  color: white;
  background: var(--grad);
  font-size: clamp(10px, 1vw, 16px);
  font-weight: 700;
  letter-spacing: 0.16em;
}
.stamp svg { width: 4.5em; height: 4.5em; }
section, .status {
  margin-bottom: 22px;
  padding: clamp(22px, 3.5vw, 50px);
  border: 1px solid var(--line);
  border-radius: 32px;
  background: #ffffffa6;
}
.members {
  background: linear-gradient(115deg, #162339, #124247);
  color: var(--paper);
}
.heading, .count {
  display: flex;
  align-items: center;
  gap: clamp(10px, 1.5vw, 20px);
}
.symbol {
  display: grid;
  flex: none;
  place-items: center;
  width: clamp(40px, 5vw, 64px);
  aspect-ratio: 1;
  background: var(--grad);
  color: white;
  border-radius: 50%;
}
.members .symbol { background: #ffe3a1; color: #37270e; }
.heading .eyebrow { color: inherit; opacity: 0.68; font-size: 10px; }
h2 { margin: 4px 0 0; font-size: clamp(18px, 2.5vw, 34px); }
.count { margin-left: auto; gap: 6px; white-space: nowrap; font-size: 14px; }
.count b { font-size: clamp(28px, 4vw, 48px); }
ul {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  list-style: none;
  padding: 0;
  margin: 28px 0 0;
}
li, button {
  padding: 10px 18px;
  border-radius: 999px;
  border: 1px solid var(--line);
  background: var(--paper);
  font-size: 15px;
}
.members li { background: #ffffff12; border-color: #ffffff26; }
.note { margin: 22px 0 0; color: var(--fg-2); font-size: 14px; line-height: 1.8; }
.members .note { color: #d0e2e4; }
button { background: transparent; border-color: currentColor; }
section button { margin-top: 24px; }
button:hover { text-decoration: underline; }
@media (max-width: 720px) {
  .intro { gap: 18px; }
  .display { font-size: clamp(40px, 12vw, 70px); }
  .stamp { display: none; }
  .lede { max-width: none; }
  section { border-radius: 22px; padding: 22px 16px; }
  .heading .eyebrow { letter-spacing: 0.12em; }
  ul { gap: 8px; margin-top: 20px; }
  li { padding: 8px 12px; font-size: 14px; }
}
</style>
