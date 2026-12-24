<script setup lang="ts">
defineProps<{
  title: string
  uiCode: string
  description?: string
  extraMeta?: string
}>()
</script>

<template>
  <div class="page-header">
    <div>
      <div class="muted" style="font-size: 12px; margin-bottom: 4px">
        <slot name="breadcrumb">经营管理平台</slot>
      </div>
      <h1>{{ title }}</h1>
      <div class="page-meta">
        <span class="mono">{{ uiCode }}</span>
        <span v-if="description">{{ description }}</span>
        <span v-if="extraMeta">{{ extraMeta }}</span>
      </div>
    </div>
    <div class="actions-row">
      <slot name="actions" />
    </div>
  </div>
</template>
