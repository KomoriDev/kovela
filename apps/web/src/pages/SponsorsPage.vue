<script setup lang="ts">
import { onMounted, reactive, ref } from "vue";
import { Crown, Heart, UserRound, Watch } from "lucide-vue-next";
import type { MemberBadge, SponsorGroup } from "@kovela/protocol";
import original from "../../../../assets/emotion-badges/01-new.png";
import heartbeat from "../../../../assets/emotion-badges/02-months.png";
import energy from "../../../../assets/emotion-badges/03-months.png";
import sparkle from "../../../../assets/emotion-badges/06-months.png";
import sunshine from "../../../../assets/emotion-badges/12-months.png";
import cosmos from "../../../../assets/emotion-badges/24-months.png";

const badges = {
  1: { label: "新会员 · 原味球", image: original },
  2: { label: "会员 2 个月 · 心动球", image: heartbeat },
  3: { label: "会员 3 个月 · 能量球", image: energy },
  6: { label: "会员 6 个月 · 闪耀球", image: sparkle },
  12: { label: "会员 1 年 · 太阳球", image: sunshine },
  24: { label: "会员 2 年 · 宇宙球", image: cosmos },
} satisfies Record<MemberBadge, { label: string; image: string }>;
const tiers = [
  { key: "members", title: "会员赞助者", caption: "Members", icon: Crown },
  { key: "buyers", title: "表盘与快应用支持者", caption: "Watch faces & apps", icon: Watch },
] as const;
const sponsors = ref<Record<"members" | "buyers", SponsorGroup>>();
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
            <span class="count"><b class="latin">{{ sponsors[key].items.length + sponsors[key].anonymous }}</b> 位</span>
          </div>
          <ul v-if="sponsors[key].items.length">
            <li v-for="(person, index) in sponsors[key].items.slice(0, visible[key])" :key="index">
              <span class="avatar">
                <img v-if="person.avatar" class="portrait" :src="person.avatar" loading="lazy" decoding="async"
                  alt="" referrerpolicy="no-referrer" @error="person.avatar = null" />
                <UserRound v-else aria-hidden="true" />
                <img v-if="person.badge" class="member-badge" :src="badges[person.badge].image"
                  :alt="badges[person.badge].label" :title="badges[person.badge].label" width="28" height="28" />
              </span>
              <bdi>{{ person.name }}</bdi>
            </li>
          </ul>
          <p v-if="sponsors[key].anonymous" class="note">
            感谢 {{ sponsors[key].anonymous }} 位匿名支持者。
          </p>
          <p v-else-if="!sponsors[key].items.length" class="note">暂时还没有可展示的名字。</p>
          <button v-if="visible[key] < sponsors[key].items.length" type="button" @click="visible[key] += batch">
            显示更多（剩余 {{ sponsors[key].items.length - visible[key] }} 位）
          </button>
        </section>
        <p class="note">头像和名单随爱发电资料与订单同步更新，昵称已脱敏，排名不分先后。同一账号只显示一次，购买过会员的朋友列在会员组。</p>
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
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(126px, 1fr));
  gap: 16px 12px;
  list-style: none;
  padding: 0;
  margin: 28px 0 0;
}
li {
  display: flex;
  align-items: center;
  gap: 10px;
  font-size: 15px;
}
.members ul { grid-template-columns: repeat(auto-fill, minmax(144px, 1fr)); }
.members li {
  flex-direction: column;
  padding: 20px 8px;
  border: 1px solid #ffffff26;
  border-radius: 20px;
  background: #ffffff0d;
  font-weight: 700;
  font-size: 17px;
}
.avatar {
  display: grid;
  place-items: center;
  flex: none;
  width: 40px;
  height: 40px;
  position: relative;
  border-radius: 50%;
  background: #def0f1;
  color: #287684;
}
.members .avatar {
  width: 64px;
  height: 64px;
  background: #253c49;
  color: #d0e2e4;
}
.portrait { width: 100%; height: 100%; object-fit: cover; border-radius: 50%; }
.member-badge {
  position: absolute;
  right: -4px;
  bottom: -3px;
  border-radius: 50%;
  background: #203b46;
  box-shadow: 0 1px 4px #0004;
}
.avatar svg { width: 52%; height: 52%; }
.note { margin: 22px 0 0; color: var(--fg-2); font-size: 14px; line-height: 1.8; }
.members .note { color: #d0e2e4; }
button {
  padding: 10px 18px;
  border-radius: 999px;
  font-size: 15px;
  background: transparent;
  border: 1px solid currentColor;
}
section button { margin-top: 24px; }
button:hover { text-decoration: underline; }
@media (max-width: 720px) {
  .intro { gap: 18px; }
  .display { font-size: clamp(40px, 12vw, 70px); }
  .stamp { display: none; }
  .lede { max-width: none; }
  section { border-radius: 22px; padding: 22px 16px; }
  .heading .eyebrow { letter-spacing: 0.12em; }
  ul, .members ul { grid-template-columns: repeat(auto-fill, minmax(116px, 1fr)); gap: 12px 8px; margin-top: 20px; }
  li { gap: 8px; font-size: 14px; }
  .members li { padding: 16px 6px; }
}
</style>
