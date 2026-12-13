<script setup lang="ts">
defineProps<{ content: string }>();
</script>
<template>
  <div style="white-space: pre-wrap; overflow-wrap: anywhere">
    <template v-for="(chunk, i) in content.split(/(\*\*[^*\n]+\*\*)/g)" :key="i"
      ><strong v-if="i % 2">{{ chunk.slice(2, -2) }}</strong
      ><template v-else>{{ chunk }}</template></template
    >
  </div>
</template>
