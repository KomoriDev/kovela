<script setup lang="ts">
import { computed } from 'vue'
import { UserRound } from 'lucide-vue-next'
import { badges, portraits, type Person } from '../rank'

const props = defineProps<{ person: Person }>()
const portrait = computed(() => props.person.avatar && portraits.get(props.person.avatar))
const badge = computed(() => props.person.badge && badges.value?.[props.person.badge])
const initial = computed(() => props.person.name.trim().match(/^./u)?.[0])
</script>

<template>
  <span class="portrait">
    <bdi v-if="initial" aria-hidden="true">{{ initial }}</bdi>
    <UserRound v-else aria-hidden="true" />
    <img v-if="portrait" :key="portrait" class="photo" :src="portrait" alt="" decoding="async"
      @error="($event.target as HTMLImageElement).hidden = true" />
    <img v-if="badge" class="emblem" :src="badge.source" :title="badge.label" :alt="badge.label" />
  </span>
</template>

<style scoped>
.portrait {
  width: var(--avatar-size, 38px);
  height: var(--avatar-size, 38px);
  position: relative;
  display: inline-grid;
  flex: none;
  place-items: center;
  border-radius: 50%;
  background: var(--surface-alt);
  color: var(--text);
  font-size: calc(var(--avatar-size, 38px) * 0.42);
  line-height: 1;
  font-weight: 750;
}
.photo, .emblem { position: absolute; border-radius: 50%; }
.photo { inset: 0; width: 100%; height: 100%; object-fit: cover; background: inherit; }
.photo[hidden] { display: none; }
.emblem {
  width: 46%;
  height: 46%;
  right: -6%;
  bottom: -4%;
  box-shadow: 0 0 0 1.5px var(--surface), 0 2px 5px #0b253733;
}
</style>
