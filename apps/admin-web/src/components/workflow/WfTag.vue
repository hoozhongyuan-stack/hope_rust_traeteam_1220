<script setup lang="ts">
withDefaults(defineProps<{
  label: string
  type?: 'success' | 'warning' | 'info' | 'primary' | 'danger'
  code?: string
  dot?: boolean
}>(), {
  type: 'info',
  code: '',
  dot: true,
})
</script>

<template>
  <el-tag :type="type" size="small" effect="light" class="wf-tag" disable-transitions>
    <span v-if="dot" class="wf-tag-dot" :class="`dot-${type}`" aria-hidden="true" />
    <span>{{ label }}</span>
    <span v-if="code" class="wf-tag-code">{{ code }}</span>
  </el-tag>
</template>

<style scoped>
.wf-tag { display: inline-flex; align-items: center; gap: 4px; max-width: 100%; }
.wf-tag-dot { width: 6px; height: 6px; border-radius: 50%; display: inline-block; flex: none; background: currentColor; }
.dot-success { background: var(--el-color-success); }
.dot-warning { background: var(--el-color-warning); }
.dot-danger { background: var(--el-color-danger); }
.dot-primary { background: var(--el-color-primary); }
.dot-info { background: var(--el-text-color-secondary); }
.wf-tag-code { font-size: 11px; opacity: 0.78; font-family: ui-monospace, monospace; }
</style>
