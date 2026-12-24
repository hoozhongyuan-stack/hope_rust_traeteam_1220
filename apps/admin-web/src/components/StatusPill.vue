<script setup lang="ts">
import { computed } from 'vue'
import { statusLabel, statusTone, type TagTone } from '@/lib/stateMachine'

const props = defineProps<{
  value: unknown
  context?: string
  label?: string
  tone?: TagTone
}>()

const text = computed(() => props.label ?? statusLabel(props.value, props.context))
const toneClass = computed(() => `status-${props.tone || statusTone(props.value)}`)
</script>

<template>
  <span class="status-pill" :class="toneClass" :aria-label="`状态：${text}`">{{ text }}</span>
</template>
