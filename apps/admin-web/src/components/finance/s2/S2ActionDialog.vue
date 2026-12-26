<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { isUuid } from '@/lib/financeRules'
import { formatMoney } from '@/lib/decimal'
import { IdempotencySession } from '@/lib/financeRules'
import { parseEvidenceIds, type SmActionBody } from '@/lib/apiFinanceS2'
import type { SmActionSpec } from '@/lib/financeS2Rules'
import FinApprovalField from '@/components/finance/FinApprovalField.vue'
import FinErrorAlert from '@/components/finance/FinErrorAlert.vue'

const props = withDefaults(
  defineProps<{
    modelValue: boolean
    title: string
    spec: SmActionSpec | null
    resource: string
    objectId: string
    objectLabel: string
    rowVersion: number
    priorApprovalId?: string | null
    showEvidenceIds?: boolean
    unfreezeAmount?: string | null
    extraSummary?: string
    submitAction: (body: SmActionBody, idempotencyKey: string) => Promise<unknown>
  }>(),
  {
    priorApprovalId: null,
    showEvidenceIds: false,
    unfreezeAmount: null,
    extraSummary: '',
  },
)

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  done: []
  refresh: []
}>()

const visible = computed({
  get: () => props.modelValue,
  set: (v: boolean) => emit('update:modelValue', v),
})

const idem = new IdempotencySession()
const reason = ref('')
const approvalId = ref('')
const evidenceRaw = ref('')
const confirmed = ref(false)
const submitting = ref(false)
const error = ref<unknown | null>(null)

const approvalBinding = computed(() => ({
  resource: props.resource,
  action: props.spec?.code || '',
  object_id: props.objectId,
  source_version: props.rowVersion,
}))

const isUnfreeze = computed(() => Boolean(props.spec?.code && ['sm0615-1-a06', 'sm0615-1-a07', 'sm0615-1-a08'].includes(props.spec.code)))

const evidenceParsed = computed(() => parseEvidenceIds(evidenceRaw.value))
const reasonError = computed(() => {
  const t = reason.value.trim()
  if (!t) return ''
  return t.length > 500 ? '原因长度须不超过 500 字' : ''
})

const clientBlocked = computed(() => {
  const r = reason.value.trim()
  if (!r || r.length > 500) return true
  if (!confirmed.value) return true
  if (props.spec?.approvalMode === 'required' && !isUuid(approvalId.value.trim())) return true
  if (evidenceParsed.value.error) return true
  return false
})

watch(
  () => props.modelValue,
  (open) => {
    if (!open || !props.spec) return
    idem.rotate()
    reason.value = ''
    approvalId.value = props.spec.approvalMode === 'prior' && props.priorApprovalId ? props.priorApprovalId : ''
    evidenceRaw.value = ''
    confirmed.value = false
    error.value = null
  },
)

async function submit() {
  if (!props.spec || clientBlocked.value || submitting.value) return
  submitting.value = true
  error.value = null
  const body: SmActionBody = { reason: reason.value.trim() }
  if (props.spec.approvalMode === 'required') {
    body.approval_id = approvalId.value.trim()
  } else if (approvalId.value.trim()) {
    body.approval_id = approvalId.value.trim()
  }
  if (props.showEvidenceIds && evidenceParsed.value.ids?.length) {
    body.evidence_ids = evidenceParsed.value.ids
  }
  try {
    await props.submitAction(body, idem.key)
    idem.noteOutcome()
    visible.value = false
    emit('done')
  } catch (err) {
    idem.noteOutcome(err)
    error.value = err
  } finally {
    submitting.value = false
  }
}
</script>

<template>
  <el-dialog v-model="visible" :title="title" width="680px" destroy-on-close append-to-body data-testid="s2-action-dialog">
    <template v-if="spec">
      <el-descriptions :column="1" border size="small" class="meta-box">
        <el-descriptions-item label="目标单据">
          {{ objectLabel }} <code class="mono">{{ objectId }}</code>
        </el-descriptions-item>
        <el-descriptions-item label="动作编码">{{ spec.code }}（{{ spec.label }}）</el-descriptions-item>
        <el-descriptions-item label="乐观锁版本">If-Match: {{ rowVersion }}（当前 row_version）</el-descriptions-item>
        <el-descriptions-item v-if="unfreezeAmount !== null" label="冻结/解冻影响">
          <span class="unfreeze-amt">{{ formatMoney(unfreezeAmount) }}</span>
          {{ isUnfreeze ? '（取消并解冻：本金额将从认领冻结额 frozen 中释放回可退余额）' : '' }}
        </el-descriptions-item>
      </el-descriptions>

      <el-alert type="info" :closable="false" show-icon class="block-gap" data-testid="s2-action-summary" :title="spec.summary" />
      <p v-if="extraSummary" class="extra-summary">{{ extraSummary }}</p>

      <el-form label-position="top" class="block-gap">
        <el-form-item label="原因说明（reason，必填 1～500 字）" :error="reasonError" required>
          <el-input v-model="reason" type="textarea" :rows="3" maxlength="500" show-word-limit data-testid="action-reason-input" placeholder="请填写业务原因或核查结论摘要" />
        </el-form-item>

        <template v-if="spec.approvalMode === 'required'">
          <FinApprovalField
            v-model="approvalId"
            :binding="approvalBinding"
            :required="true"
            data-testid="action-approval-field"
          />
        </template>
        <template v-else>
          <el-form-item label="审批依据（沿用原单批准）">
            <el-input
              v-model="approvalId"
              readonly
              data-testid="prior-approval-display"
              :placeholder="priorApprovalId ? '' : '留空：由服务端自动沿用原单已消费批准记录'"
            />
            <div class="field-tip">
              {{ priorApprovalId ? '已自动带入原单 approval_id，提交时服务端核验已批准且已消费。' : '未读取到原单 approval_id，留空提交由服务端按规则核验。' }}
            </div>
          </el-form-item>
        </template>

        <el-form-item v-if="showEvidenceIds" label="佐证凭据 UUID（evidence_ids，可选，多个以逗号或空格分隔）" :error="evidenceParsed.error || ''">
          <el-input v-model="evidenceRaw" data-testid="action-evidence-input" placeholder="可选：已就绪凭据的 UUID；不输入则不附凭据列表（无附件上传入口）" />
        </el-form-item>

        <el-form-item>
          <el-checkbox v-model="confirmed" data-testid="action-confirm-checkbox">
            我已核对当前状态（row_version={{ rowVersion }}）、审批绑定与资金/占用影响，确认执行本次操作
          </el-checkbox>
        </el-form-item>
      </el-form>

      <FinErrorAlert :error="error" title="动作执行失败" @clear="error = null" @refresh="emit('refresh')" />
    </template>

    <template #footer>
      <el-button @click="visible = false">关闭</el-button>
      <el-button
        :type="spec?.danger ? 'danger' : 'primary'"
        :loading="submitting"
        :disabled="clientBlocked"
        data-testid="action-submit-btn"
        @click="submit"
      >
        提交{{ spec?.shortLabel || '操作' }}
      </el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.meta-box {
  margin-bottom: 12px;
}
.block-gap {
  margin-top: 12px;
  margin-bottom: 12px;
}
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-size: 12px;
}
.extra-summary {
  margin: 4px 0 8px;
  color: #606266;
  font-size: 13px;
}
.field-tip {
  color: #909399;
  font-size: 12px;
  line-height: 1.5;
}
.unfreeze-amt {
  font-weight: 600;
  margin-right: 6px;
}
</style>
