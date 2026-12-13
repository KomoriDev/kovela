<script setup lang="ts">
defineProps<{ page: number; more: boolean; busy: boolean }>();
defineEmits<{ turn: [page: number] }>();
</script>
<template>
  <div class="row">
    <button :disabled="busy || !page" @click="$emit('turn', page - 1)">
      上一页</button
    ><span class="muted">第 {{ page + 1 }} 页</span
    ><button :disabled="busy || !more" @click="$emit('turn', page + 1)">
      下一页
    </button>
  </div>
</template>
