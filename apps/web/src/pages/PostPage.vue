<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import { RouterLink, useRoute } from "vue-router";
import { astroboxUrl, gameById, type Game } from "../data/games";
import {
  formatDate,
  parseBody,
  postBySlug,
  readingMinutes,
  titleSegments,
  type Block,
} from "../data/posts";
import { vMagnetic } from "../motion/directives";
import { gsap, MEDIA, prefersReducedMotion, ScrollTrigger } from "../motion/gsap";
import { revealOnScroll, tintOnScroll } from "../motion/reveal";
import { scrollToTarget } from "../motion/smooth";
import { useGsap } from "../motion/useGsap";
import { revealGate } from "../stores/ui";

const PAPER = "#f6f4ef";

// The route guard only admits known slugs.
const post = postBySlug(String(useRoute().params.slug))!;
const titleLines = titleSegments(post.title);

const root = ref<HTMLElement>();
const blocks = ref<Block[]>([]);
const minutes = ref(0);
const active = ref("");

interface Section {
  heading?: Extract<Block, { type: "h2" | "h3" }>;
  game?: Game;
  blocks: Block[];
}

/** Splits the flat block list at each heading so every section can carry its own tint. */
const sections = computed(() => {
  const list: Section[] = [{ blocks: [] }];
  for (const block of blocks.value) {
    if (block.type === "h2" || block.type === "h3") list.push({ heading: block, blocks: [] });
    else {
      const current = list[list.length - 1]!;
      if (block.type === "game") current.game ??= gameById(block.id);
      current.blocks.push(block);
    }
  }
  return list.filter((section) => section.heading || section.blocks.length);
});
const toc = computed(() =>
  sections.value.flatMap((section) => (section.heading ? [section.heading] : [])),
);

function jump(id: string) {
  scrollToTarget(`#${id}`, { offset: -110 });
}

let context: gsap.Context | undefined;
let alive = true;

function setupArticle(el: HTMLElement) {
  tintOnScroll(el, prefersReducedMotion());
  gsap.utils.toArray<HTMLElement>(".post-section[data-anchor]", el).forEach((section) => {
    ScrollTrigger.create({
      trigger: section,
      start: "top 45%",
      end: "bottom 45%",
      onToggle: (self) => {
        if (self.isActive) active.value = section.dataset.anchor!;
        else if (self.direction < 0 && section === el.querySelector(".post-section[data-anchor]"))
          active.value = "";
      },
    });
  });
  const mm = gsap.matchMedia();
  mm.add(MEDIA.motion, () => {
    revealOnScroll(el.querySelector(".post-body")!);
    gsap.utils.toArray<HTMLElement>(".game-fig-cover img", el).forEach((img) => {
      gsap.fromTo(
        img,
        { scale: 1.16, yPercent: -5 },
        {
          scale: 1.04,
          yPercent: 5,
          ease: "none",
          scrollTrigger: { trigger: img, start: "top bottom", end: "bottom top", scrub: true },
        },
      );
    });
  });
}

useGsap(root, (ctx) => {
  context = ctx;
  const mm = gsap.matchMedia();
  mm.add(MEDIA.motion, () => {
    gsap.set(".post-hero .line > span", { yPercent: 115 });
    gsap.set(".post-fade", { opacity: 0, y: 34 });
    gsap.set(".post-cover", { clipPath: "inset(8% 6% 0% 6% round 48px)" });
    void revealGate().then(() =>
      ctx.add(() => {
        gsap
          .timeline()
          .to(".post-hero .line > span", { yPercent: 0, duration: 1.6, stagger: 0.12 })
          .to(".post-fade", { opacity: 1, y: 0, duration: 1.4, stagger: 0.08 }, 0.3)
          .to(".post-cover", { clipPath: "inset(0% 0% 0% 0% round 32px)", duration: 1.8 }, 0.4);
      }),
    );
    gsap.fromTo(
      ".post-cover img",
      { yPercent: 0 },
      {
        yPercent: 8,
        ease: "none",
        scrollTrigger: { trigger: ".post-cover", start: "top top", end: "bottom top", scrub: true },
      },
    );
  });
});

onMounted(async () => {
  const source = await post.body();
  if (!alive) return;
  blocks.value = parseBody(source);
  minutes.value = readingMinutes(source);
  await nextTick();
  const el = root.value;
  if (!alive || !el || !context) return;
  context.add(() => setupArticle(el));
  ScrollTrigger.refresh();
});
onBeforeUnmount(() => (alive = false));
</script>

<template>
  <article ref="root" class="post">
    <header class="post-hero shell" :data-tint="PAPER">
      <div class="post-glow" aria-hidden="true" />
      <RouterLink to="/blog" class="back post-fade">
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true">
          <path d="M19 12H5m0 0 6 6m-6-6 6-6" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
        </svg>
        全部文章
      </RouterLink>
      <p class="eyebrow post-fade">
        <span class="eyebrow-dot" />
        <time :datetime="post.date">{{ formatDate(post.date) }}</time>
        <template v-if="minutes"> · {{ minutes }} 分钟阅读</template>
      </p>
      <h1 class="post-title">
        <span v-for="(line, index) in titleLines" :key="line" class="line"
          ><span :class="{ 'grad-text': index === titleLines.length - 1 && titleLines.length > 1 }">{{ line }}</span></span
        >
      </h1>
      <p class="post-dek post-fade">{{ post.subtitle }}</p>
      <p class="byline post-fade">
        <img src="/brand/kovela-mark.png" alt="" width="36" height="36" />
        <span>文 / <b>{{ post.author }}</b></span>
      </p>
    </header>

    <div class="shell post-cover-wrap" :data-tint="PAPER">
      <figure class="post-cover">
        <img :src="post.cover" :alt="`${post.title} 封面`" width="1920" height="1080" />
      </figure>
    </div>

    <div class="post-body shell">
      <aside class="toc" aria-label="目录">
        <div class="toc-sticky">
          <p class="toc-label">目录 · Contents</p>
          <ol>
            <li v-for="heading in toc" :key="heading.id">
              <a
                :href="`#${heading.id}`"
                :class="{ 'is-active': active === heading.id }"
                @click.prevent="jump(heading.id)"
              >
                <span class="latin">{{ heading.type === "h2" ? String(heading.index).padStart(2, "0") : "—" }}</span>
                {{ heading.text }}
              </a>
            </li>
          </ol>
        </div>
      </aside>

      <div class="prose">
        <section
          v-for="(section, sIndex) in sections"
          :key="section.heading?.id ?? 'intro'"
          class="post-section"
          :class="{ 'is-intro': !section.heading, 'is-coda': section.heading?.type === 'h3' }"
          :data-anchor="section.heading?.id"
          :data-tint="section.game?.tint ?? PAPER"
          :style="section.game ? { '--accent': section.game.accent, '--accent-2': section.game.accent2 } : undefined"
        >
          <template v-if="section.heading">
            <div v-if="section.heading.type === 'h2'" :id="section.heading.id" class="h2-wrap">
              <p class="section-index">
                <b>{{ String(section.heading.index).padStart(2, "0") }}</b><i />{{ section.game?.word ?? "CHAPTER" }}
              </p>
              <h2>{{ section.heading.text }}</h2>
            </div>
            <h3 v-else :id="section.heading.id" class="coda-title"><i />{{ section.heading.text }}<i /></h3>
          </template>

          <template v-for="(block, bIndex) in section.blocks" :key="`${sIndex}-${bIndex}`">
            <p v-if="block.type === 'p'" :class="{ lead: sIndex === 0 && bIndex === 0 }">
              <template v-for="(run, rIndex) in block.inlines" :key="rIndex">
                <a v-if="run.external" :href="run.href" target="_blank" rel="noopener noreferrer">{{ run.text }}</a>
                <RouterLink v-else-if="run.href" :to="run.href">{{ run.text }}</RouterLink>
                <template v-else>{{ run.text }}</template>
              </template>
            </p>
            <blockquote v-else-if="block.type === 'quote'" class="pull" data-reveal>
              <p>
                <template v-for="(run, rIndex) in block.inlines" :key="rIndex">
                  <a v-if="run.external" :href="run.href" target="_blank" rel="noopener noreferrer">{{ run.text }}</a>
                  <RouterLink v-else-if="run.href" :to="run.href">{{ run.text }}</RouterLink>
                  <template v-else>{{ run.text }}</template>
                </template>
              </p>
            </blockquote>
            <figure v-else-if="block.type === 'image'" class="img-fig" data-reveal>
              <img :src="block.src" :alt="block.alt" loading="lazy" />
              <figcaption v-if="block.alt">{{ block.alt }}</figcaption>
            </figure>
            <figure v-else-if="block.type === 'game'" class="game-fig" data-reveal>
              <div class="game-fig-cover">
                <img :src="gameById(block.id).cover" :alt="`${gameById(block.id).name} 封面`" width="1200" height="800" loading="lazy" />
              </div>
              <figcaption>
                <img :src="gameById(block.id).logo" alt="" width="48" height="48" />
                <span class="game-fig-name">
                  <strong>{{ gameById(block.id).name }}</strong>
                  <span>{{ gameById(block.id).tagline }}</span>
                </span>
                <a
                  class="game-fig-link"
                  :href="astroboxUrl(gameById(block.id).productId)"
                  target="_blank"
                  rel="noopener noreferrer"
                  :aria-label="`在 AstroBox 获取 ${gameById(block.id).name}`"
                >
                  <span>AstroBox</span>
                  <svg width="12" height="12" viewBox="0 0 24 24" fill="none" aria-hidden="true">
                    <path d="M7 17 17 7M9 7h8v8" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
                  </svg>
                </a>
              </figcaption>
            </figure>
          </template>
        </section>

        <p v-if="blocks.length" class="signature">{{ post.author }}.</p>
      </div>
    </div>

    <section v-if="blocks.length" class="post-end shell" :data-tint="PAPER" aria-label="继续浏览">
      <div class="end-card" data-reveal>
        <p class="section-index"><b>FIN</b><i />THANKS FOR READING</p>
        <p class="end-title">读完了？<br />抬起手腕，来一局。</p>
        <div class="end-actions">
          <RouterLink v-magnetic="0.2" to="/" class="btn btn-primary">
            探索全部游戏
            <span class="btn-icon" aria-hidden="true">
              <svg width="16" height="16" viewBox="0 0 24 24" fill="none">
                <path d="M5 12h14m0 0-6-6m6 6-6 6" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
              </svg>
            </span>
          </RouterLink>
          <RouterLink v-magnetic="0.2" to="/blog" class="btn no-icon">返回博客</RouterLink>
        </div>
      </div>
    </section>
  </article>
</template>

<style scoped>
/* Glows bleed past the gutter; clip (not hidden) keeps the TOC sticky. */
.post {
  overflow-x: clip;
}

/* ---------- hero ---------- */

.post-hero {
  position: relative;
  display: grid;
  justify-items: start;
  gap: 24px;
  padding-block: clamp(130px, 18vh, 190px) clamp(44px, 6vw, 72px);
}
.post-glow {
  position: absolute;
  z-index: -1;
  top: -30%;
  right: -10%;
  width: 56vw;
  height: 56vw;
  border-radius: 50%;
  background:
    radial-gradient(circle at 40% 40%, rgba(47, 125, 255, 0.2), transparent 60%),
    radial-gradient(circle at 70% 60%, rgba(22, 184, 136, 0.14), transparent 55%);
  filter: blur(60px);
  pointer-events: none;
}
.back {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  height: 38px;
  margin-bottom: 18px;
  padding: 0 16px 0 12px;
  border: 1px solid var(--line-2);
  border-radius: 999px;
  color: var(--fg-2);
  font-size: 13px;
  font-weight: 560;
  text-decoration: none;
  transition:
    background 0.3s,
    color 0.3s,
    border-color 0.3s;
}
.back:hover {
  border-color: transparent;
  background: var(--fg);
  color: var(--paper);
}
.post-title {
  margin: 0;
  font-family: "Noto Serif SC", "Source Han Serif SC", "Songti SC", "STSong", var(--font-ui);
  font-size: clamp(44px, 7.4vw, 116px);
  font-weight: 900;
  letter-spacing: 0.01em;
  line-height: 1.16;
}
.post-title .line:nth-child(2) {
  padding-left: 0.5em;
}
.post-dek {
  display: flex;
  align-items: center;
  gap: 16px;
  margin: 8px 0 0;
  color: var(--fg-2);
  font-size: clamp(17px, 1.6vw, 22px);
  font-weight: 500;
  letter-spacing: 0.06em;
}
.post-dek::before {
  content: "";
  flex: none;
  width: 40px;
  height: 1px;
  background: var(--line-2);
}
.byline {
  display: inline-flex;
  align-items: center;
  gap: 12px;
  margin: 10px 0 0;
  color: var(--fg-3);
  font-size: 14px;
}
.byline b {
  color: var(--fg);
  font-weight: 650;
}

.post-cover {
  margin: 0;
  overflow: hidden;
  aspect-ratio: 16 / 9;
  border-radius: 32px;
  background: #dfe9f6;
  box-shadow: 0 60px 100px -70px rgba(28, 38, 58, 0.6);
}
.post-cover img {
  width: 100%;
  height: 100%;
  object-fit: cover;
}

/* ---------- body ---------- */

.post-body {
  display: grid;
  grid-template-columns: 250px minmax(0, 700px);
  justify-content: center;
  gap: clamp(48px, 7vw, 110px);
  padding-block: clamp(70px, 9vw, 130px) 40px;
}
.toc-sticky {
  position: sticky;
  top: 120px;
}
.toc-label {
  margin: 0 0 18px;
  color: var(--fg-3);
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.24em;
  text-transform: uppercase;
}
.toc ol {
  display: grid;
  gap: 4px;
  margin: 0;
  padding: 0 0 0 14px;
  border-left: 1px solid var(--line-2);
  list-style: none;
}
.toc a {
  position: relative;
  display: grid;
  grid-template-columns: 26px 1fr;
  padding: 8px 0;
  color: var(--fg-3);
  font-size: 13.5px;
  line-height: 1.6;
  text-decoration: none;
  transition: color 0.4s var(--ease-out);
}
.toc a::before {
  content: "";
  position: absolute;
  top: 10px;
  bottom: 10px;
  left: -15px;
  width: 2px;
  border-radius: 2px;
  background: var(--grad);
  transform: scaleY(0);
  transition: transform 0.5s var(--ease-out);
}
.toc a .latin {
  font-size: 13px;
  opacity: 0.7;
}
.toc a:hover {
  color: var(--fg-2);
}
.toc a.is-active {
  color: var(--fg);
  font-weight: 600;
}
.toc a.is-active::before {
  transform: none;
}

.prose {
  min-width: 0;
  color: rgba(18, 20, 25, 0.84);
  font-size: 17px;
  line-height: 2.05;
  letter-spacing: 0.02em;
}
.prose p {
  margin: 0 0 1.35em;
  text-align: justify;
}
.prose p a {
  color: var(--fg);
  font-weight: 600;
  text-decoration: underline;
  text-decoration-color: color-mix(in srgb, var(--accent, var(--brand-a)) 55%, transparent);
  text-decoration-thickness: 2px;
  text-underline-offset: 0.28em;
  transition:
    color 0.3s,
    text-decoration-color 0.3s;
}
.prose p a:hover {
  color: var(--accent, var(--brand-a));
  text-decoration-color: currentColor;
}
.prose p.lead {
  color: var(--fg);
  font-size: clamp(19px, 1.6vw, 21px);
  font-weight: 500;
  line-height: 1.95;
}
.post-section {
  padding-top: 0.2em;
}
.post-section + .post-section {
  margin-top: clamp(56px, 7vw, 96px);
}
.h2-wrap {
  margin-bottom: 36px;
  scroll-margin-top: 110px;
}
.h2-wrap .section-index {
  margin-bottom: 18px;
}
.h2-wrap .section-index b {
  color: var(--accent, var(--fg));
}
.prose h2 {
  margin: 0;
  color: var(--fg);
  font-size: clamp(26px, 2.8vw, 38px);
  font-weight: 800;
  letter-spacing: -0.02em;
  line-height: 1.3;
}

.game-fig {
  margin: 0 0 44px;
  overflow: hidden;
  border: 1px solid var(--line);
  border-radius: 26px;
  background: rgba(255, 255, 255, 0.76);
  box-shadow: 0 40px 70px -50px var(--shadow);
}
.game-fig-cover {
  overflow: hidden;
  aspect-ratio: 3 / 2;
}
.game-fig-cover img {
  width: 100%;
  height: 100%;
  object-fit: cover;
}
.game-fig figcaption {
  display: flex;
  align-items: center;
  gap: 14px;
  padding: 14px 16px;
}
.game-fig figcaption > img {
  flex: none;
  width: 48px;
  height: 48px;
  border-radius: 50%;
}
.game-fig-name {
  display: grid;
  flex: 1;
  min-width: 0;
  line-height: 1.5;
}
.game-fig-name strong {
  color: var(--fg);
  font-size: 16px;
  font-weight: 700;
}
.game-fig-name span {
  overflow: hidden;
  color: var(--fg-3);
  font-size: 13.5px;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.game-fig-link {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 6px;
  height: 38px;
  padding: 0 16px;
  border-radius: 999px;
  background: var(--fg);
  color: var(--paper);
  font-size: 13px;
  font-weight: 600;
  letter-spacing: 0.04em;
  text-decoration: none;
  transition: background 0.4s var(--ease-out);
}
.game-fig-link:hover {
  background: var(--accent, var(--brand-a));
}

.img-fig {
  margin: 0 0 40px;
}
.img-fig img {
  width: 100%;
  border-radius: 22px;
}
.img-fig figcaption {
  margin-top: 12px;
  color: var(--fg-3);
  font-size: 13px;
  text-align: center;
}

.pull {
  position: relative;
  margin: 52px 0;
  padding: 6px 0 6px 30px;
}
.pull::before {
  content: "";
  position: absolute;
  top: 0;
  bottom: 0;
  left: 0;
  width: 3px;
  border-radius: 3px;
  background: linear-gradient(180deg, var(--accent, var(--brand-a)), var(--accent-2, var(--brand-c)));
}
.prose .pull p {
  margin: 0;
  color: var(--fg);
  font-family: "Noto Serif SC", "Source Han Serif SC", "Songti SC", "STSong", var(--font-ui);
  font-size: clamp(22px, 2.2vw, 30px);
  font-weight: 700;
  line-height: 1.6;
  letter-spacing: 0.01em;
  text-align: left;
}

.coda-title {
  display: flex;
  align-items: center;
  gap: 18px;
  margin: 0 0 40px;
  color: var(--fg);
  font-size: 15px;
  font-weight: 700;
  letter-spacing: 0.5em;
  scroll-margin-top: 110px;
}
.coda-title i {
  flex: 1;
  height: 1px;
  background: var(--line-2);
}
.prose .signature {
  margin: 48px 0 0;
  color: var(--fg);
  font-family: "Noto Serif SC", "Source Han Serif SC", Georgia, serif;
  font-size: 26px;
  font-style: italic;
  font-weight: 700;
  text-align: right;
}

/* ---------- end ---------- */

.post-end {
  padding-block: clamp(60px, 8vw, 110px) clamp(100px, 14vw, 180px);
}
.end-card {
  display: grid;
  justify-items: start;
  gap: 8px;
  max-width: 1030px;
  margin-inline: auto;
  padding: clamp(32px, 5vw, 64px);
  border-radius: 32px;
  background:
    radial-gradient(60% 90% at 100% 0%, rgba(47, 125, 255, 0.16), transparent 70%),
    radial-gradient(50% 80% at 0% 100%, rgba(22, 184, 136, 0.12), transparent 70%),
    rgba(255, 255, 255, 0.72);
  border: 1px solid var(--line);
}
.end-title {
  margin: 0 0 28px;
  font-size: clamp(30px, 4vw, 54px);
  font-weight: 800;
  letter-spacing: -0.03em;
  line-height: 1.2;
}
.end-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
}

@media (max-width: 1100px) {
  .post-body {
    grid-template-columns: minmax(0, 1fr);
    max-width: 700px;
  }
  .toc {
    display: none;
  }
}
@media (max-width: 600px) {
  .post-title .line:nth-child(2) {
    padding-left: 0;
  }
  .post-cover {
    border-radius: 20px;
  }
  .prose {
    font-size: 16.5px;
  }
  .game-fig-name span {
    display: none;
  }
}
</style>
