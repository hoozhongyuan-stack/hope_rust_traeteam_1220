<script setup lang="ts">
import { computed } from 'vue'
import { isMaskedValue } from '@/lib/mask'

const props = defineProps<{
  value: unknown
  label?: string
}>()

const hidden = computed(() => props.value === undefined)
const masked = computed(() => isMaskedValue(props.value))
const text = computed(() => {
  if (hidden.value) return '无查看权限'
  if (props.value === null || props.value === '') return '—'
  if (typeof props.value === 'object') return JSON.stringify(props.value)
  return String(props.value)
})
</script>

<template>
  <span
    class="masked-inline"
    :title="hidden ? `${label || '字段'}已被字段权限隐藏` : masked ? `${label || '字段'}按字段权限掩码展示，不返回明文` : undefined"
  >
    <el-tooltip
      v-if="hidden || masked"
      effect="light"
      :content="hidden ? '字段权限为 hidden：服务端已移除该字段，前端不尝试还原' : '字段权限为掩码（默认策略）：仅展示脱敏文本'"
      placement="top"
    >
      <span class="lock-dot" aria-label="字段已受权限保护">[锁]</span>
    </el-tooltip>
    <span>{{ text }}</span>
  </span>
</template>
