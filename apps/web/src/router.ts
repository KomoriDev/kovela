import { createRouter, createWebHistory } from "vue-router";
import { postBySlug } from "./data/posts";

declare module "vue-router" {
  interface RouteMeta {
    /** Navigation label, also shown on the transition curtain. */
    label: string;
    /** Latin caption printed next to the label. */
    caption: string;
  }
}

export const router = createRouter({
  history: createWebHistory(),
  routes: [
    {
      path: "/",
      name: "overview",
      component: () => import("./pages/OverviewPage.vue"),
      meta: { label: "总览", caption: "Overview" },
    },
    {
      path: "/rank",
      name: "rank",
      component: () => import("./pages/RankPage.vue"),
      meta: { label: "排行榜", caption: "Rank" },
    },
    {
      path: "/blog",
      name: "blog",
      component: () => import("./pages/BlogPage.vue"),
      meta: { label: "博客", caption: "Blog" },
    },
    {
      path: "/blog/:slug",
      name: "post",
      component: () => import("./pages/PostPage.vue"),
      meta: { label: "博客", caption: "Blog" },
      beforeEnter: (to) => (postBySlug(String(to.params.slug)) ? true : "/blog"),
    },
    {
      path: "/sponsors",
      name: "sponsors",
      component: () => import("./pages/SponsorsPage.vue"),
      meta: { label: "赞助者鸣谢", caption: "Sponsors" },
    },
    {
      path: "/about",
      name: "about",
      component: () => import("./pages/AboutPage.vue"),
      meta: { label: "关于", caption: "About" },
    },
    {path:'/redeem',name:'redeem',component:()=>import('./pages/RedeemPage.vue'),meta:{label:'兑换授权',caption:'Redeem'}},
    { path: "/:rest(.*)*", redirect: "/" },
  ],
  // The page transition resets scroll while the curtain covers the viewport.
  scrollBehavior: () => false,
});

router.afterEach((to) => {
  const post = to.name === "post" ? postBySlug(String(to.params.slug)) : undefined;
  document.title =
    to.name === "overview" ? "Kovela" : `${post?.title ?? to.meta.label} · Kovela`;
});
