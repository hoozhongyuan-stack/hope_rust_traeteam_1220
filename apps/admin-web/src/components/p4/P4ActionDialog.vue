<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { localInputToRfc3339 } from '@/lib/time'
import { isUuid } from '@/lib/ids'
import { buildProjectActionBody, isIsoDate, describeProjectError, type ApprovalNeed } from '@/lib/projectLogic'
import { parseUuidList } from '@/lib/b3Logic'
import { ApiClientError } from '@/lib/http'

export interface P4ActionPayload {
  reason: string
  evidence_ids: string[]
  approval_id?: string
  until?: string
  conclusion?: string
  owner_id?: string
  due_on?: string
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
    needsApproval?: ApprovalNeed
    approvalHint?: string
    needsUntil?: boolean
    needsConclusion?: boolean
    conclusionHint?: string
    needsOwner?: boolean
    needsDueOn?: boolean
    submit: (payload: P4ActionPayload) => Promise<void>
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
    needsApproval: 'none',
    approvalHint: '',
    needsUntil: false,
    needsConclusion: false,
    conclusionHint: '',
    needsOwner: false,
    needsDueOn: false,
  },
)

const emit = defineEmits<{ 'update:modelValue': [value: boolean]; success: [] }>()

const reason = ref('')
const approvalId = ref('')
const evidenceText = ref('')
const until = ref('')
const conclusion = ref('')
const ownerId = ref('')
const dueOn = ref('')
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
      ownerId.value = ''
      dueOn.value = ''
      error.value = null
    }
  },
)

const parsedEvidence = computed(() => parseUuidList(evidenceText.value))
const hasEvidence = computed(() => parsedEvidence.value.ok && parsedEvidence.value.ids.length > 0)
const hasConclusion = computed(() => conclusion.value.trim().length > 0)

const disabledReason = computed(() => {
  if (reason.value.trim().length < 1) return '办理原因必填（1~500 字）'
  if (props.needsApproval === 'required' && !approvalId.value.trim()) return props.approvalHint || '缺少已通过审批单，暂不能办理'
  if (props.needsApproval !== 'none' && approvalId.value.trim() && !isUuid(approvalId.value.trim())) return '审批单 UUID 格式无效'
  if (props.needsEvidence && !parsedEvidence.value.ok) return `凭据文件：${parsedEvidence.value.error}`
  if (props.needsEvidence && !hasEvidence.value) return props.evidenceHint || '须提供凭据文件 UUID（evidence_ids）'
  if (props.needsConclusion && !hasConclusion.value) return props.conclusionHint || '办理结论与依据必填（≤1000 字）'
  if (props.needsOwner && !ownerId.value.trim()) return '阻塞责任人 owner_id 必填（有效在职员工 UUID）'
  if (props.needsOwner && ownerId.value.trim() && !isUuid(ownerId.value.trim())) return '阻塞责任人 owner_id 须为 UUID'
  if (props.needsDueOn && !dueOn.value.trim()) return '预计解除日期 due_on 必填（YYYY-MM-DD）'
  if (props.needsDueOn && dueOn.value.trim() && !isIsoDate(dueOn.value)) return '预计解除日期 due_on 须为 YYYY-MM-DD'
  return ''
})

const errorText = computed(() => {
  if (!error.value) return ''
  if (error.value instanceof ApiClientError) {
    return describeProjectError({ status: error.value.status, code: error.value.code, message: error.value.message })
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
  const built = buildProjectActionBody({
    reason: reason.value,
    evidenceText: evidenceText.value,
    approvalId: approvalId.value,
    until: localInputToRfc3339(until.value),
    conclusion: conclusion.value,
    ownerId: ownerId.value,
    dueOn: dueOn.value,
    maxReason: props.reasonMax,
  })
  if (!built.ok) {
    error.value = new Error(built.error || '表单校验未通过')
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
      owner_id: typeof built.body.owner_id === 'string' ? built.body.owner_id : undefined,
      due_on: typeof built.body.due_on === 'string' ? built.body.due_on : undefined,
    })
    visible.value = false
    ElMessage.success(`${props.title}已提交成功`)
    emit('success')
  } catch (err) {
    if (err instanceof Error && err.message === '__P4_VERSION_HANDLED__') {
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

    <el-alert v-if="error" type="error" :closable="false" show-icon style="margin-bottom: 12px" data-test="p4-dialog-error">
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
          data-test="p4-reason"
        />
      </el-form-item>

      <el-form-item
        v-if="needsApproval !== 'none'"
        :label="needsApproval === 'required' ? '已通过审批单 UUID（必填）' : '已通过审批单 UUID（可选）'"
        :required="needsApproval === 'required'"
      >
        <el-input
          v-model="approvalId"
          class="mono"
          :disabled="submitting"
          placeholder="填写已通过且未消费的审批单 UUID（审批中心 B5 提供）"
          data-test="p4-approval"
        />
        <div v-if="approvalHint" class="muted" style="font-size: 12px; line-height: 18px; margin-top: 6px" data-test="p4-approval-hint">
          {{ approvalHint }}
        </div>
      </el-form-item>

      <el-form-item v-if="needsEvidence" label="凭据文件 UUID（evidence_ids，可多行/逗号分隔）">
        <el-input
          v-model="evidenceText"
          type="textarea"
          :rows="2"
          :disabled="submitting"
          class="mono"
          placeholder="sys_file 已就绪文件的 UUID"
          data-test="p4-evidence"
        />
        <div v-if="evidenceHint" class="muted" style="font-size: 12px; line-height: 18px; margin-top: 6px">{{ evidenceHint }}</div>
      </el-form-item>

      <el-form-item v-if="needsOwner" label="阻塞责任人 owner_id（必填）" required>
        <el-input v-model="ownerId" class="mono" :disabled="submitting" placeholder="有效在职员工 UUID" data-test="p4-owner" />
      </el-form-item>

      <el-form-item v-if="needsDueOn" label="预计解除日期 due_on（必填，YYYY-MM-DD）" required>
        <el-input v-model="dueOn" :disabled="submitting" placeholder="2026-01-20" data-test="p4-due-on" />
      </el-form-item>

      <el-form-item v-if="needsUntil" label="约定恢复或新截止时间（可选）">
        <el-input v-model="until" type="datetime-local" :disabled="submitting" data-test="p4-until" />
      </el-form-item>

      <el-form-item v-if="needsConclusion" :label="conclusionHint || '办理结论与依据（必填，≤1000 字）'" required>
        <el-input
          v-model="conclusion"
          type="textarea"
          :rows="3"
          :maxlength="1000"
          show-word-limit
          :disabled="submitting"
          placeholder="办理结论与核对依据"
          data-test="p4-conclusion"
        />
      </el-form-item>
    </el-form>

    <div v-if="disabledReason" class="b3-inline-reason" data-test="p4-confirm-disabled-reason" style="color: var(--el-color-warning); font-size: 13px; line-height: 20px">
      {{ disabledReason }}
    </div>

    <template #footer>
      <el-button :disabled="submitting" @click="visible = false">取消</el-button>
      <el-button
        :type="danger ? 'danger' : 'primary'"
        :loading="submitting"
        :disabled="submitting || Boolean(disabledReason)"
        data-test="p4-confirm-submit"
        @click="onConfirm"
      >
        {{ submitting ? '提交中…' : actionLabel }}
      </el-button>
    </template>
  </el-dialog>
</template>
