<script setup lang="ts">
import { computed } from "vue";
import { UserRound } from "lucide-vue-next";
import type { MemberBadge } from "@kovela/protocol";
import { memberBadge } from "../data/memberBadge";

const props = defineProps<{
  src?: string | null;
  badge?: MemberBadge;
  size?: number;
}>();
const emblem = computed(() => memberBadge(props.badge));
</script>

<template>
  <span class="member-avatar" :style="size ? { width: `${size}px`, height: `${size}px` } : undefined">
    <span class="fallback" aria-hidden="true"><slot><UserRound /></slot></span>
    <img
      v-if="src"
      :key="src"
      class="portrait"
      :src="src"
      loading="lazy"
      decoding="async"
      referrerpolicy="no-referrer"
      alt=""
      @error="($event.target as HTMLImageElement).hidden = true"
    />
    <img v-if="emblem" class="member-badge" :src="emblem.image" :alt="emblem.label" :title="emblem.label" />
  </span>
</template>

<style scoped>
.member-avatar {
  display: inline-grid;
  position: relative;
  flex: none;
  border-radius: 50%;
  background: var(--avatar-background, var(--field));
}
.fallback {
  position: absolute;
  inset: 0;
  display: grid;
  place-items: center;
}
.fallback svg { width: 52%; height: 52%; }
.portrait {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: cover;
  border-radius: 50%;
  background: inherit;
}
.portrait[hidden] { display: none; }
.member-badge {
  position: absolute;
  width: max(14px, 44%);
  height: max(14px, 44%);
  right: -6%;
  bottom: -5%;
  border-radius: 50%;
  background: #203b46;
  box-shadow: 0 1px 4px #0004;
}
</style>
