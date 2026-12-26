<script setup lang="ts">
import { computed } from 'vue'
import { finS2StatusMeta } from '@/lib/financeS2Rules'

const props = defineProps<{
  kind: string
  value?: unknown
  label?: string
}>()

const meta = computed(() => finS2StatusMeta(props.kind, props.value))
</script>

<template>
  <el-tag :type="meta.type" size="small" effect="light" disable-transitions>{{ label || meta.label }}</el-tag>
</template>
