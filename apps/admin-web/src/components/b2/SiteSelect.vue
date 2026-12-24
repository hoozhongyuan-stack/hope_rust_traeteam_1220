<script setup lang="ts">
import { enumLabel, str, type Row } from '@/lib/b2Types'

defineProps<{
  modelValue: string
  sites: Row[]
  placeholder?: string
}>()

defineEmits<{ 'update:modelValue': [value: string]; change: [value: string] }>()
</script>

<template>
  <el-select
    :model-value="modelValue"
    filterable
    clearable
    :placeholder="placeholder || '选择获授权站点'"
    style="min-width: 260px"
    data-test="site-select"
    @update:model-value="$emit('update:modelValue', String($event || '')); $emit('change', String($event || ''))"
  >
    <el-option v-for="s in sites" :key="str(s, 'id')" :value="str(s, 'id')" :label="`${str(s, 'name')}（${str(s, 'code')}）`">
      <span>{{ str(s, 'name') }}（{{ str(s, 'code') }}）</span>
      <el-tag size="small" style="float: right; margin-top: 6px">{{ enumLabel(s.status) }}</el-tag>
    </el-option>
  </el-select>
</template>
