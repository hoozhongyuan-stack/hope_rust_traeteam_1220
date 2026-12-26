<script setup lang="ts">
import { computed } from 'vue'
import { finStatusMeta } from '@/lib/financeRules'

const props = defineProps<{
  kind: string
  value?: unknown
  label?: string
}>()

const meta = computed(() => finStatusMeta(props.kind, props.value))
</script>

<template>
  <el-tag :type="meta.tone === 'processing' ? 'primary' : meta.tone" size="small" effect="light" disable-transitions>
    {{ label || meta.label }}
  </el-tag>
</template>
