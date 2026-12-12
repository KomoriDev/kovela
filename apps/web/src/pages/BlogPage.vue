<script setup lang="ts">
import { onMounted, reactive, ref } from "vue";
import { RouterLink } from "vue-router";
import { gameById } from "../data/games";
import { formatDate, posts, readingMinutes, titleSegments } from "../data/posts";
import { vSpotlight } from "../motion/directives";
import { gsap, MEDIA, prefersReducedMotion } from "../motion/gsap";
import { revealOnScroll, tintOnScroll } from "../motion/reveal";
import { useGsap } from "../motion/useGsap";
import { revealGate } from "../stores/ui";

const root = ref<HTMLElement>();
const [featured, ...rest] = posts;
const minutes = reactive<Record<string, number>>({});

onMounted(() => {
  for (const post of posts)
    void post.body().then((body) => (minutes[post.slug] = readingMinutes(body)));
});

useGsap(root, (context) => {
  const el = root.value;
  if (!el) return;
  tintOnScroll(el, prefersReducedMotion());
  const mm = gsap.matchMedia();
  mm.add(MEDIA.motion, () => {
    gsap.set(".blog-hero .line > span", { yPercent: 115 });
    gsap.set(".blog-fade", { opacity: 0, y: 34 });
    void revealGate().then(() =>
      context.add(() => {
        gsap
          .timeline()
          .to(".blog-hero .line > span", { yPercent: 0, duration: 1.6, stagger: 0.12 })
          .to(".blog-fade", { opacity: 1, y: 0, duration: 1.4, stagger: 0.1 }, 0.35);
      }),
    );
    gsap.fromTo(
      ".feature-cover img",
      { scale: 1.12 },
      {
        scale: 1,
        ease: "none",
        scrollTrigger: { trigger: ".feature", start: "top bottom", end: "bottom top", scrub: true },
      },
    );
    revealOnScroll(el);
  });
});
</script>

<template>
  <div ref="root" class="blog">
    <section class="blog-hero shell" data-tint="#f6f4ef">
      <div class="blog-glow" aria-hidden="true" />
      <p class="eyebrow blog-fade"><span class="eyebrow-dot" />Blog · 轻游戏手记</p>
      <h1 class="display">
        <span class="line"><span>写给手腕的</span></span>
        <span class="line"><span class="grad-text">轻游戏手记。</span></span>
      </h1>
      <p class="lede blog-lede blog-fade">
        关于设计、打磨，与那些日常里细碎的快乐。这里是 Kovela 游戏背后的开发笔记。
      </p>
    </section>

    <section v-if="featured" class="shell feature-wrap" data-tint="#f6f4ef" aria-label="最新文章">
      <p class="section-index blog-fade"><b>{{ String(posts.length).padStart(2, "0") }}</b><i />LATEST</p>
      <RouterLink v-spotlight :to="`/blog/${featured.slug}`" class="feature blog-fade">
        <figure class="feature-cover">
          <img :src="featured.cover" :alt="`${featured.title} 封面`" width="1920" height="1080" />
        </figure>
        <div class="feature-copy">
          <p class="post-meta">
            <time :datetime="featured.date">{{ formatDate(featured.date) }}</time>
            <template v-if="minutes[featured.slug]">
              <i />{{ minutes[featured.slug] }} 分钟阅读
            </template>
          </p>
          <h2>
            <span v-for="seg in titleSegments(featured.title)" :key="seg" class="seg">{{ seg }}</span>
          </h2>
          <p class="feature-sub">{{ featured.subtitle }}</p>
          <p class="feature-excerpt">{{ featured.excerpt }}</p>
          <div class="feature-foot">
            <ul class="post-games" aria-label="文中游戏">
              <li v-for="id in featured.games" :key="id">
                <img :src="gameById(id).logo" :alt="gameById(id).name" :title="gameById(id).name" width="40" height="40" />
              </li>
            </ul>
            <span class="read-more">
              阅读全文
              <span class="read-icon" aria-hidden="true">
                <svg width="16" height="16" viewBox="0 0 24 24" fill="none">
                  <path d="M5 12h14m0 0-6-6m6 6-6 6" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
                </svg>
              </span>
            </span>
          </div>
        </div>
      </RouterLink>
    </section>

    <section v-if="rest.length" class="shell post-grid" data-tint="#f6f4ef" aria-label="更多文章">
      <RouterLink
        v-for="post in rest"
        :key="post.slug"
        v-spotlight
        :to="`/blog/${post.slug}`"
        class="post-card"
        data-reveal
      >
        <figure class="post-card-cover">
          <img :src="post.cover" :alt="`${post.title} 封面`" width="1920" height="1080" loading="lazy" />
        </figure>
        <p class="post-meta">
          <time :datetime="post.date">{{ formatDate(post.date) }}</time>
          <template v-if="minutes[post.slug]"><i />{{ minutes[post.slug] }} 分钟阅读</template>
        </p>
        <h3>
          <span v-for="seg in titleSegments(post.title)" :key="seg" class="seg">{{ seg }}</span>
        </h3>
        <p class="feature-sub">{{ post.subtitle }}</p>
      </RouterLink>
    </section>
  </div>
</template>

<style scoped>
.blog {
  padding-bottom: clamp(100px, 14vw, 180px);
  overflow-x: clip;
}
.blog-hero {
  position: relative;
  display: grid;
  justify-items: start;
  gap: 28px;
  padding-block: clamp(150px, 22vh, 230px) clamp(60px, 8vw, 100px);
}
.blog-glow {
  position: absolute;
  z-index: -1;
  top: -30%;
  right: -12%;
  width: 60vw;
  height: 60vw;
  border-radius: 50%;
  background:
    radial-gradient(circle at 40% 40%, rgba(47, 125, 255, 0.18), transparent 60%),
    radial-gradient(circle at 70% 60%, rgba(22, 184, 136, 0.12), transparent 55%);
  filter: blur(60px);
  pointer-events: none;
}
.blog-lede {
  max-width: 30em;
}

/* ---------- featured ---------- */

.feature {
  position: relative;
  display: grid;
  grid-template-columns: minmax(0, 1.45fr) minmax(0, 1fr);
  overflow: hidden;
  border: 1px solid var(--line);
  border-radius: 32px;
  background: rgba(255, 255, 255, 0.72);
  box-shadow: 0 40px 80px -56px var(--shadow);
  color: var(--fg);
  text-decoration: none;
  isolation: isolate;
  transition: border-color 0.5s var(--ease-out);
}
.feature::before,
.post-card::before {
  content: "";
  position: absolute;
  z-index: -1;
  inset: 0;
  background: radial-gradient(
    460px circle at var(--mx, 50%) var(--my, 0%),
    rgba(55, 214, 240, 0.12),
    transparent 60%
  );
  opacity: 0;
  transition: opacity 0.5s var(--ease-out);
}
.feature:hover,
.post-card:hover {
  border-color: var(--line-2);
}
.feature:hover::before,
.post-card:hover::before {
  opacity: 1;
}
.feature-cover,
.post-card-cover {
  margin: 0;
  overflow: hidden;
  aspect-ratio: 16 / 9;
  background: #dfe9f6;
}
.feature {
  align-items: center;
  padding: 12px;
}
.feature-cover {
  border-radius: 22px;
}
.feature-cover img,
.post-card-cover img {
  width: 100%;
  height: 100%;
  object-fit: cover;
  transition: transform 1.2s var(--ease-out);
}
.post-card:hover .post-card-cover img {
  transform: scale(1.04);
}
.feature-copy {
  display: grid;
  align-content: start;
  gap: 16px;
  padding: clamp(28px, 3.4vw, 52px);
}
.post-meta {
  display: flex;
  align-items: center;
  gap: 12px;
  margin: 0;
  color: var(--fg-3);
  font-size: 12.5px;
  font-weight: 600;
  letter-spacing: 0.12em;
}
.post-meta i {
  width: 4px;
  height: 4px;
  border-radius: 50%;
  background: currentColor;
}
.feature h2 {
  margin: 8px 0 0;
  font-size: clamp(32px, 3.6vw, 54px);
  font-weight: 800;
  letter-spacing: -0.03em;
  line-height: 1.12;
}
.seg {
  display: inline-block;
}
.feature-sub {
  margin: 0;
  color: var(--fg-2);
  font-size: clamp(15px, 1.2vw, 17px);
  font-weight: 560;
}
.feature-excerpt {
  margin: 8px 0 0;
  color: var(--fg-2);
  font-size: 15px;
  line-height: 1.9;
}
.feature-foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 18px;
  margin-top: 18px;
  padding-top: 24px;
  border-top: 1px solid var(--line);
}
.post-games {
  display: flex;
  margin: 0;
  padding: 0;
  list-style: none;
}
.post-games li + li {
  margin-left: -10px;
}
.post-games img {
  width: 40px;
  height: 40px;
  border: 3px solid #fff;
  border-radius: 50%;
  box-shadow: 0 6px 14px -8px var(--shadow);
}
.read-more {
  display: inline-flex;
  align-items: center;
  gap: 12px;
  font-size: 14.5px;
  font-weight: 620;
  letter-spacing: 0.04em;
}
.read-icon {
  display: grid;
  place-items: center;
  width: 42px;
  height: 42px;
  border-radius: 50%;
  background: var(--fg);
  color: var(--paper);
  transition:
    transform 0.6s var(--ease-out),
    background 0.4s;
}
.feature:hover .read-icon {
  background: var(--brand-a);
  transform: translateX(4px);
}

/* ---------- more posts ---------- */

.post-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 16px;
  margin-top: 16px;
}
.post-card {
  position: relative;
  display: grid;
  align-content: start;
  gap: 12px;
  padding: 12px 12px 26px;
  overflow: hidden;
  border: 1px solid var(--line);
  border-radius: 28px;
  background: rgba(255, 255, 255, 0.72);
  color: var(--fg);
  text-decoration: none;
  isolation: isolate;
  transition: border-color 0.5s var(--ease-out);
}
.post-card-cover {
  margin-bottom: 8px;
  border-radius: 18px;
}
.post-card .post-meta,
.post-card h3,
.post-card .feature-sub {
  padding-inline: 14px;
}
.post-card h3 {
  margin: 0;
  font-size: 24px;
  font-weight: 750;
  letter-spacing: -0.02em;
}

@media (max-width: 960px) {
  .feature {
    grid-template-columns: 1fr;
  }
  .feature-copy {
    padding: 24px 14px 14px;
  }
  .post-grid {
    grid-template-columns: 1fr;
  }
}
</style>
