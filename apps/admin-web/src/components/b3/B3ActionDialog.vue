<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { localInputToRfc3339 } from '@/lib/time'
import { buildActionBody, parseUuidList, describeB3Error, type ApprovalNeed } from '@/lib/b3Logic'
import { ApiClientError } from '@/lib/http'

export interface B3ActionPayload {
  reason: string
  evidence_ids: string[]
  approval_id?: string
  until?: string
  conclusion?: string
}

const props = withDefaults(
  defineProps<{
    modelValue: boolean
    title: string
    actionLabel?: string
    targetSummary?: string
    impactText?: string
    danger?: boolean
    reasonDefault?: string
    reasonMax?: number
    needsEvidence?: boolean
    evidenceHint?: string
    needsEvidenceOrConclusion?: boolean
    needsApproval?: ApprovalNeed
    approvalHint?: string
    needsUntil?: boolean
    needsConclusion?: boolean
    submit: (payload: B3ActionPayload) => Promise<void>
  }>(),
  {
    actionLabel: '确认提交',
    targetSummary: '',
    impactText: '',
    danger: false,
    reasonDefault: '',
    reasonMax: 500,
    needsEvidence: false,
    evidenceHint: '',
    needsEvidenceOrConclusion: false,
    needsApproval: 'none',
    approvalHint: '',
    needsUntil: false,
    needsConclusion: false,
  },
)

const emit = defineEmits<{ 'update:modelValue': [value: boolean]; success: [] }>()

const reason = ref('')
const approvalId = ref('')
const evidenceText = ref('')
const until = ref('')
const conclusion = ref('')
const submitting = ref(false)
const error = ref<unknown>(null)

const visible = computed({
  get: () => props.modelValue,
  set: (v) => emit('update:modelValue', v),
})

watch(
  () => props.modelValue,
  (open) => {
    if (open) {
      reason.value = props.reasonDefault || ''
      approvalId.value = ''
      evidenceText.value = ''
      until.value = ''
      conclusion.value = ''
      error.value = null
    }
  },
)

const parsedEvidence = computed(() => parseUuidList(evidenceText.value))
const hasEvidence = computed(() => parsedEvidence.value.ok && parsedEvidence.value.ids.length > 0)
const hasConclusion = computed(() => conclusion.value.trim().length > 0)

const disabledReason = computed(() => {
  if (props.needsApproval === 'required' && !approvalId.value.trim()) return props.approvalHint || '缺少已通过审批单，暂不能办理'
  if (props.needsEvidence && !parsedEvidence.value.ok) return `凭据文件：${parsedEvidence.value.error}`
  if (props.needsEvidence && !hasEvidence.value) return props.evidenceHint || '须提供凭据文件 UUID（evidence_ids）'
  if (props.needsEvidenceOrConclusion && !hasEvidence.value && !hasConclusion.value) {
    return props.evidenceHint || '须提供成功凭据文件 UUID 或填写办理结论'
  }
  if (props.needsConclusion && !hasConclusion.value) return '办理结论与依据必填（≤1000 字）'
  return ''
})

const errorText = computed(() => {
  if (!error.value) return ''
  if (error.value instanceof ApiClientError) {
    return describeB3Error({ status: error.value.status, code: error.value.code, message: error.value.message })
  }
  if (error.value instanceof Error) return error.value.message
  return String(error.value)
})

async function onConfirm() {
  error.value = null
  if (disabledReason.value) {
    error.value = new Error(disabledReason.value)
    return
  }
  const built = buildActionBody({
    reason: reason.value,
    evidenceText: evidenceText.value,
    approvalId: approvalId.value,
    until: localInputToRfc3339(until.value),
    conclusion: conclusion.value,
    maxReason: props.reasonMax,
  })
  if (!built.ok) {
    error.value = new Error(built.error || '表单校验未通过')
    return
  }
  if (props.needsUntil && until.value.trim() && !built.body.until) {
    return
  }
  submitting.value = true
  try {
    await props.submit({
      reason: String(built.body.reason || ''),
      evidence_ids: Array.isArray(built.body.evidence_ids) ? (built.body.evidence_ids as string[]) : [],
      approval_id: typeof built.body.approval_id === 'string' ? built.body.approval_id : undefined,
      until: typeof built.body.until === 'string' ? built.body.until : undefined,
      conclusion: typeof built.body.conclusion === 'string' ? built.body.conclusion : undefined,
    })
    visible.value = false
    ElMessage.success(`${props.title}已提交成功`)
    emit('success')
  } catch (err) {
    if (err instanceof Error && err.message === '__B3_VERSION_HANDLED__') {
      // 412/428 已由页面双栏对照/刷新卡片接管，关闭弹窗避免误导为“已提交成功”
      visible.value = false
      return
    }
    error.value = err
  } finally {
    submitting.value = false
  }
}
</script>

<template>
  <el-dialog
    v-model="visible"
    width="560px"
    style="max-width: calc(100vw - 32px); max-height: 88vh"
    :close-on-click-modal="false"
    :close-on-press-escape="!submitting"
  >
    <template #header>
      <h2 style="font-size: 18px; line-height: 28px; margin: 0">{{ title }}</h2>
    </template>

    <el-alert v-if="error" type="error" :closable="false" show-icon style="margin-bottom: 12px" data-test="b3-dialog-error">
      <template #title>操作未完成</template>
      <div style="white-space: pre-wrap">{{ errorText }}</div>
    </el-alert>

    <div v-if="targetSummary" style="margin-bottom: 10px">
      <div class="muted" style="font-size: 12px">操作对象</div>
      <div style="font-weight: 600; word-break: break-all">{{ targetSummary }}</div>
    </div>

    <el-alert
      v-if="impactText"
      :type="danger ? 'error' : 'info'"
      :closable="false"
      :title="impactText"
      style="margin-bottom: 12px"
      show-icon
    />

    <el-form label-position="top" @submit.prevent="onConfirm">
      <el-form-item :label="`办理原因（必填，≤${reasonMax} 字）`" required>
        <el-input
          v-model="reason"
          type="textarea"
          :rows="3"
          :maxlength="reasonMax"
          show-word-limit
          :disabled="submitting"
          placeholder="说明依据或业务原因"
          data-test="b3-reason"
        />
      </el-form-item>

      <el-form-item v-if="needsApproval !== 'none'" :label="needsApproval === 'required' ? '已通过审批单 UUID（必填）' : '已通过审批单 UUID（可选）'" :required="needsApproval === 'required'">
        <el-input
          v-model="approvalId"
          class="mono"
          :disabled="submitting"
          placeholder="填写已通过且未消费的审批单 UUID（审批中心 B5 提供）"
          data-test="b3-approval"
        />
        <div v-if="approvalHint" class="muted" style="font-size: 12px; line-height: 18px; margin-top: 6px" data-test="b3-approval-hint">
          {{ approvalHint }}
        </div>
      </el-form-item>

      <el-form-item v-if="needsEvidence || needsEvidenceOrConclusion" label="凭据文件 UUID（evidence_ids，可多行/逗号分隔）">
        <el-input
          v-model="evidenceText"
          type="textarea"
          :rows="2"
          :disabled="submitting"
          class="mono"
          placeholder="sys_file 已就绪文件的 UUID"
          data-test="b3-evidence"
        />
        <div v-if="evidenceHint" class="muted" style="font-size: 12px; line-height: 18px; margin-top: 6px">{{ evidenceHint }}</div>
      </el-form-item>

      <el-form-item v-if="needsUntil" label="约定恢复或新截止时间（可选）">
        <el-input v-model="until" type="datetime-local" :disabled="submitting" data-test="b3-until" />
      </el-form-item>

      <el-form-item v-if="needsConclusion || needsEvidenceOrConclusion" :label="needsConclusion ? '办理结论与依据（必填，≤1000 字）' : '办理结论（免立项理由等，≤1000 字）'">
        <el-input
          v-model="conclusion"
          type="textarea"
          :rows="3"
          :maxlength="1000"
          show-word-limit
          :disabled="submitting"
          placeholder="办理结论、核对依据或免立项理由"
          data-test="b3-conclusion"
        />
      </el-form-item>
    </el-form>

    <div v-if="disabledReason" class="b3-inline-reason" data-test="b3-confirm-disabled-reason" style="color: var(--el-color-warning); font-size: 13px; line-height: 20px">
      {{ disabledReason }}
    </div>

    <template #footer>
      <el-button :disabled="submitting" @click="visible = false">取消</el-button>
      <el-button
        :type="danger ? 'danger' : 'primary'"
        :loading="submitting"
        :disabled="submitting || Boolean(disabledReason)"
        data-test="b3-confirm-submit"
        @click="onConfirm"
      >
        {{ submitting ? '提交中…' : actionLabel }}
      </el-button>
    </template>
  </el-dialog>
</template>
