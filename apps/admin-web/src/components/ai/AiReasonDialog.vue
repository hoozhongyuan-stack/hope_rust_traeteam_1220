<script setup lang="ts">
import { ref, watch } from 'vue'
import { AiLocalValidationError, validateReason } from '@/lib/aiRules'
import AiErrorAlert from './AiErrorAlert.vue'

const props = withDefaults(defineProps<{
  modelValue: boolean
  title: string
  impactNote?: string
  confirmLabel?: string
  loading?: boolean
  maxLength?: number
  externalError?: unknown | null
}>(), {
  impactNote: '',
  confirmLabel: '确认提交',
  loading: false,
  maxLength: 500,
})

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  confirm: [reason: string]
  clearError: []
}>()

const reason = ref('')
const error = ref('')

watch(
  () => props.modelValue,
  (open) => {
    if (open) {
      error.value = ''
    }
  },
)

function onConfirm() {
  error.value = ''
  try {
    const r = validateReason(reason.value, { max: props.maxLength })
    emit('confirm', r)
  } catch (e) {
    error.value = e instanceof AiLocalValidationError ? e.message : (e as Error).message
  }
}

function onClose() {
  if (props.loading) return
  emit('update:modelValue', false)
}
</script>

<template>
  <el-dialog
    :model-value="modelValue"
    :title="title"
    width="540px"
    :close-on-click-modal="false"
    data-test="ai-reason-dialog"
    @close="onClose"
    @update:model-value="(v: boolean) => emit('update:modelValue', v)"
  >
    <AiErrorAlert v-if="externalError" :error="externalError" :show-actions="false" @close="emit('clearError')" />
    <p v-if="impactNote" class="ai-reason-dialog__impact" data-test="ai-reason-impact">{{ impactNote }}</p>
    <el-form label-position="top" @submit.prevent>
      <el-form-item label="操作原因（reason，1–500 字符）" :error="error" required>
        <el-input
          v-model="reason"
          type="textarea"
          :rows="3"
          :maxlength="maxLength"
          show-word-limit
          placeholder="请填写本次业务操作依据或说明"
          data-test="ai-reason-input"
          @input="error = ''"
        />
      </el-form-item>
    </el-form>
    <template #footer>
      <el-button :disabled="loading" @click="onClose">取消</el-button>
      <el-button type="primary" :loading="loading" data-test="ai-reason-confirm" @click="onConfirm">
        {{ confirmLabel }}
      </el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.ai-reason-dialog__impact {
  margin: 0 0 12px;
  padding: 8px 10px;
  border-radius: 6px;
  background: var(--el-fill-color-light);
  font-size: 13px;
  color: var(--el-text-color-regular);
  line-height: 1.5;
}
</style>
