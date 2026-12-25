<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import ErrorBanner from './ErrorBanner.vue'
import { confirmDiscardIfDirty } from '@/lib/dialogs'

export interface ReasonSubmitPayload {
  reason: string
  approval_id?: string
}

const props = withDefaults(
  defineProps<{
    modelValue: boolean
    title: string
    actionLabel?: string
    targetSummary?: string
    impactText?: string
    danger?: boolean
    requireReason?: boolean
    reasonMax?: number
    showApproval?: boolean
    approvalRequired?: boolean
    approvalHint?: string
    submit: (payload: ReasonSubmitPayload) => Promise<void>
  }>(),
  {
    actionLabel: '确认提交',
    targetSummary: '',
    impactText: '',
    danger: false,
    requireReason: true,
    reasonMax: 300,
    showApproval: false,
    approvalRequired: false,
    approvalHint: '',
  },
)

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  success: []
}>()

const reason = ref('')
const approvalId = ref('')
const submitting = ref(false)
const error = ref<unknown>(null)
const titleRef = ref<HTMLElement | null>(null)
const initialDirty = ref('')

const visible = computed({
  get: () => props.modelValue,
  set: (v) => emit('update:modelValue', v),
})

watch(
  () => props.modelValue,
  (open) => {
    if (open) {
      reason.value = ''
      approvalId.value = ''
      error.value = null
      initialDirty.value = ''
    }
  },
)

const dirty = computed(() => reason.value.trim() !== '' || approvalId.value.trim() !== '' || initialDirty.value !== '')

function focusTitle() {
  titleRef.value?.focus()
}

async function beforeClose(done: () => void) {
  if (submitting.value) return
  if (await confirmDiscardIfDirty(dirty.value)) done()
}

async function cancel() {
  if (submitting.value) return
  if (await confirmDiscardIfDirty(dirty.value)) {
    visible.value = false
  }
}

async function onConfirm() {
  error.value = null
  if (props.requireReason) {
    const len = Array.from(reason.value.trim()).length
    if (len < 1 || len > props.reasonMax) {
      error.value = new Error(`请填写办理原因（1~${props.reasonMax} 字）`)
      return
    }
  }
  if (props.approvalRequired && !approvalId.value.trim()) {
    error.value = new Error('该操作属敏感/重大事项，须填写已通过的复核审批单 UUID。')
    return
  }
  submitting.value = true
  try {
    await props.submit({
      reason: reason.value.trim(),
      approval_id: approvalId.value.trim() || undefined,
    })
    initialDirty.value = ''
    visible.value = false
    ElMessage.success(`${props.title}已提交成功`)
    emit('success')
  } catch (err) {
    error.value = err
  } finally {
    submitting.value = false
  }
}
</script>

<template>
  <el-dialog
    v-model="visible"
    width="440px"
    style="max-width: calc(100vw - 32px); max-height: 85vh"
    :close-on-click-modal="false"
    :close-on-press-escape="!submitting"
    :before-close="beforeClose"
    @opened="focusTitle"
  >
    <template #header>
      <h2 ref="titleRef" tabindex="-1" style="font-size: 18px; line-height: 28px; margin: 0; outline: none">
        {{ title }}
      </h2>
    </template>

    <ErrorBanner :error="error" closable @close="error = null" />

    <div v-if="targetSummary" style="margin-bottom: 12px">
      <div class="muted" style="font-size: 12px">操作对象</div>
      <div style="font-weight: 600; word-break: break-all">{{ targetSummary }}</div>
    </div>

    <el-alert
      v-if="impactText"
      :type="danger ? 'error' : 'info'"
      :closable="false"
      :title="impactText"
      style="margin-bottom: 16px"
      show-icon
    />

    <slot />

    <el-form label-position="top" @submit.prevent="onConfirm">
      <el-form-item
        :label="requireReason ? '办理原因（必填）' : '办理原因'"
        :required="requireReason"
      >
        <el-input
          v-model="reason"
          type="textarea"
          :rows="3"
          :maxlength="reasonMax"
          show-word-limit
          :disabled="submitting"
          :placeholder="`说明依据或业务原因（不超过 ${reasonMax} 字）`"
          data-test="reason-input"
        />
      </el-form-item>

      <el-form-item v-if="showApproval" :label="approvalRequired ? '复核审批单 UUID（必填）' : '复核审批单 UUID（可选）'" :required="approvalRequired">
        <el-input
          v-model="approvalId"
          class="mono"
          :disabled="submitting"
          placeholder="填写已通过且未消费的审批单 UUID"
          data-test="approval-input"
        />
        <div v-if="approvalHint" class="muted" style="font-size: 12px; line-height: 18px; margin-top: 6px">
          {{ approvalHint }}
        </div>
      </el-form-item>
    </el-form>

    <template #footer>
      <el-button :disabled="submitting" @click="cancel">取消</el-button>
      <el-button
        :type="danger ? 'danger' : 'primary'"
        :loading="submitting"
        :disabled="submitting"
        data-test="confirm-submit"
        @click="onConfirm"
      >
        {{ submitting ? '提交中…' : actionLabel }}
      </el-button>
    </template>
  </el-dialog>
</template>
