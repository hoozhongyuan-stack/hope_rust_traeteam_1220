<script setup lang="ts">
import { computed } from 'vue'
import { ApiClientError, describeApiError } from '@/lib/http'

const props = withDefaults(
  defineProps<{
    error: unknown
    title?: string
    type?: 'error' | 'warning' | 'info'
    closable?: boolean
    retryLabel?: string
  }>(),
  { closable: true, type: 'error', retryLabel: '刷新最新数据' },
)

defineEmits<{ close: []; retry: [] }>()

const text = computed(() => describeApiError(props.error))
const showRetry = computed(
  () => props.retryLabel && props.error instanceof ApiClientError && (props.error.status === 412 || props.error.status === 428),
)
const requestId = computed(() => (props.error instanceof ApiClientError ? props.error.requestId : undefined))
const code = computed(() => (props.error instanceof ApiClientError ? props.error.code : ''))
</script>

<template>
  <el-alert
    v-if="error"
    :type="type"
    :closable="closable"
    show-icon
    style="margin-bottom: 12px; align-items: flex-start"
    role="alert"
    @close="$emit('close')"
  >
    <template #title>
      <div style="font-weight: 600">
        {{ title || '操作未完成' }}
        <span v-if="code" class="mono" style="font-weight: 400; margin-left: 8px">{{ code }}</span>
      </div>
    </template>
    <div style="margin-top: 4px; white-space: pre-wrap">{{ text }}</div>
    <div v-if="requestId" class="mono muted" style="margin-top: 4px">请求标识：{{ requestId }}</div>
    <div style="margin-top: 8px" class="actions-row">
      <slot name="actions" />
      <el-button v-if="showRetry" size="small" type="primary" plain @click="$emit('retry')">{{ retryLabel }}</el-button>
    </div>
  </el-alert>
</template>
