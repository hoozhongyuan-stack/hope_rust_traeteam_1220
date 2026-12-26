<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { actionDispute, actionStatement, getS3Record } from '@/lib/apiFinanceS3'
import {
  buildConflictComparisonRows,
  buildStatementActionBody,
  isStaleVersionError,
  rowVersionOf,
  type ActionDialogTarget,
  type ActionReceipt,
  type StatementActionSpec,
  type StatementPublishStats,
} from '@/lib/financeS3Rules'
import { formatMoney } from '@/lib/decimal'
import { IdempotencySession } from '@/lib/financeRules'
import { strOrEmpty } from '@/lib/financeRules'
import FinConflictCard from '../FinConflictCard.vue'
import FinErrorAlert from '../FinErrorAlert.vue'

const props = defineProps<{
  modelValue: boolean
  spec: StatementActionSpec | null
  target: ActionDialogTarget | null
  statementStats?: StatementPublishStats | null
}>()

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  done: [receipt: ActionReceipt]
  refresh: []
}>()

const open = computed({
  get: () => props.modelValue,
  set: (v: boolean) => emit('update:modelValue', v),
})

const reason = ref('')
const conclusion = ref('')
const approvalId = ref('')
const ack = ref(false)
const submitting = ref(false)
const error = ref<unknown>(undefined)
const formError = ref('')
const conclusionError = ref('')
const notice = ref('')

const baselineRowVersion = ref(1)
const localSnapshot = ref<Record<string, unknown>>({})
const serverSnapshot = ref<Record<string, unknown> | null>(null)
const showConflict = ref(false)
const loadingConflict = ref(false)
const statusOverride = ref('')

const currentStatus = computed(() => statusOverride.value || props.target?.status || '')

const idem = new IdempotencySession()

watch(
  () => props.modelValue,
  (v) => {
    if (v) resetState()
  },
)

function resetState() {
  reason.value = ''
  conclusion.value = ''
  approvalId.value = ''
  ack.value = false
  submitting.value = false
  error.value = undefined
  formError.value = ''
  conclusionError.value = ''
  notice.value = ''
  showConflict.value = false
  serverSnapshot.value = null
  statusOverride.value = ''
  baselineRowVersion.value = props.target?.rowVersion || 1
  localSnapshot.value = props.target
    ? {
        row_version: props.target.rowVersion,
        status: props.target.status,
        closing: props.target.closing,
        amount: props.target.amount,
        revision: props.target.revision,
      }
    : {}
  idem.rotate()
}

const is412 = computed(() => isStaleVersionError(error.value) || (showConflict.value && !error.value))
const showConclusion = computed(() => Boolean(props.spec?.showConclusion))
const displayFormError = computed(() => formError.value || conclusionError.value)
const showApproval = computed(() => props.spec?.approvalMode === 'optional')

const equationBlocked = computed(() => {
  if (!props.spec || props.spec.code !== 'sm0621-1-a01') return false
  return Boolean(props.statementStats && !props.statementStats.equationBalanced)
})

async function fetchServerSnapshot() {
  if (!props.target) return null
  const resource = props.target.kind === 'statement' ? 'fin_statement' : 'fin_dispute'
  const row = await getS3Record(resource, props.target.id)
  serverSnapshot.value = row
  statusOverride.value = strOrEmpty(row.status)
  return row
}

async function loadConflict() {
  loadingConflict.value = true
  try {
    await fetchServerSnapshot()
    showConflict.value = true
  } catch {
    serverSnapshot.value = null
    showConflict.value = true
  } finally {
    loadingConflict.value = false
  }
}

const conflictRows = computed(() =>
  buildConflictComparisonRows(props.target?.kind || 'statement', { ...localSnapshot.value, row_version: baselineRowVersion.value }, serverSnapshot.value, {
    reason: reason.value,
    ...(showConclusion.value ? { conclusion: conclusion.value } : {}),
  }),
)

async function refreshBaselineKeepForm() {
  try {
    const row = await fetchServerSnapshot()
    const v = rowVersionOf(row)
    if (v > 0) baselineRowVersion.value = v
    error.value = undefined
    notice.value = `已刷新服务端最新 row_version=${baselineRowVersion.value}，表单内容已保留，请核对最新状态后重新确认提交。`
    emit('refresh')
  } catch {
    await loadConflict()
  }
}

function keepLocalWithServerBaseline() {
  const serverV = Number(serverSnapshot.value?.row_version)
  if (!Number.isInteger(serverV) || serverV < 1) {
    notice.value = '尚未成功读取服务端最新 row_version，请先点击「重新读取服务端版本」。'
    return
  }
  baselineRowVersion.value = serverV
  ack.value = false
  showConflict.value = false
  error.value = undefined
  notice.value = `已按您的明确选择保留本次表单内容，并将 If-Match 基线更新为服务端最新 row_version=${serverV}。请核对最新状态并重新勾选确认后手动提交；系统不会自动重发。`
  emit('refresh')
}

function discardLocalAndReload() {
  reason.value = ''
  conclusion.value = ''
  approvalId.value = ''
  ack.value = false
  showConflict.value = false
  error.value = undefined
  open.value = false
  emit('refresh')
}

async function submit() {
  if (submitting.value) return
  formError.value = ''
  conclusionError.value = ''
  if (!props.spec || !props.target) return
  if (!props.spec.fromStates.includes(currentStatus.value)) {
    formError.value = `当前最新状态（${currentStatus.value || '未知'}）不允许执行「${props.spec.shortLabel}」，请刷新详情核对最新状态后再操作。`
    return
  }
  if (equationBlocked.value) {
    formError.value = '账务等式不平（closing ≠ opening + accrued + adjusted − allocated），禁止定版；请先核对原单或生成新版。'
    return
  }
  if (!ack.value) {
    formError.value = '请先勾选确认知悉本次业务影响后再提交。'
    return
  }
  const built = buildStatementActionBody(props.spec, {
    reason: reason.value,
    conclusion: conclusion.value,
    approvalId: approvalId.value,
  })
  if (!built.ok || !built.body) {
    if (built.conclusionError) conclusionError.value = built.conclusionError
    else formError.value = built.error || '表单校验未通过'
    return
  }

  submitting.value = true
  error.value = undefined
  notice.value = ''
  try {
    const res =
      props.target.kind === 'dispute'
        ? await actionDispute(props.target.id, props.spec.code, built.body, baselineRowVersion.value, idem.key)
        : await actionStatement(props.target.id, props.spec.code, built.body, baselineRowVersion.value, idem.key)
    idem.noteOutcome()
    const d = (res.data || {}) as Record<string, unknown>
    const receipt: ActionReceipt = {
      status: strOrEmpty(d.status) || 'ok',
      row_version: Number(d.row_version ?? 0),
      history_id: strOrEmpty(d.history_id) || undefined,
      requestId: res.requestId,
      actionLabel: props.spec.shortLabel,
    }
    open.value = false
    emit('done', receipt)
  } catch (err) {
    idem.noteOutcome(err)
    error.value = err
    if (isStaleVersionError(err)) {
      await loadConflict()
    }
  } finally {
    submitting.value = false
  }
}
</script>

<template>
  <el-dialog
    v-model="open"
    :title="spec ? `${spec.label} · ${target?.label || ''}` : '业务动作'"
    width="640px"
    :close-on-click-modal="false"
    data-testid="statement-action-dialog"
  >
    <template v-if="spec && target">
      <el-alert type="warning" :closable="false" show-icon :title="spec.summary" style="margin-bottom: 12px" />

      <el-descriptions v-if="spec.code === 'sm0621-1-a01' && statementStats" :column="2" border size="small" style="margin-bottom: 12px">
        <el-descriptions-item label="期末未收（closing）">{{ formatMoney(statementStats.closing) }}</el-descriptions-item>
        <el-descriptions-item label="预收余额（advance，不混入未收）">{{ formatMoney(statementStats.advance) }}</el-descriptions-item>
        <el-descriptions-item label="明细行数">{{ statementStats.lineCount }} 行</el-descriptions-item>
        <el-descriptions-item label="未结异议数">{{ statementStats.pendingDisputeCount }} 条</el-descriptions-item>
      </el-descriptions>
      <el-alert
        v-if="equationBlocked"
        type="error"
        :closable="false"
        show-icon
        title="期初至期末账务等式不平，已阻止定版提交"
        style="margin-bottom: 12px"
        data-testid="publish-equation-block"
      />

      <el-form label-position="top" @submit.prevent>
        <el-form-item label="原因 reason（必填，1～500 字）" required>
          <el-input
            v-model="reason"
            type="textarea"
            :rows="3"
            maxlength="500"
            show-word-limit
            placeholder="填写业务原因与依据；系统随 If-Match 与幂等键提交并写入 sys_audit"
            data-testid="action-reason"
          />
        </el-form-item>
        <el-form-item v-if="showConclusion" :label="spec.code === 'sm0623-1-a02' ? '处理结论 conclusion（必填，1～1000 字）' : '解决结论 conclusion（必填，1～1000 字）'" :error="conclusionError" required>
          <el-input
            v-model="conclusion"
            type="textarea"
            :rows="4"
            maxlength="1000"
            show-word-limit
            :placeholder="
              spec.code === 'sm0623-1-a02'
                ? '说明原单凭证核对结果、异议是否成立及处理依据；如涉及金额更正请写明已生成/将生成的替代新版单号'
                : '说明全部异议已如何处理完毕及恢复发布的依据'
            "
            data-testid="action-conclusion"
          />
        </el-form-item>
        <el-form-item v-if="showApproval" label="审批单号 approval_id（选填，原单审批条件核验）">
          <el-input v-model="approvalId" placeholder="选填 UUID；无审批要求可留空" data-testid="action-approval-id" />
        </el-form-item>
        <el-form-item>
          <el-checkbox v-model="ack" data-testid="action-ack">
            我已阅读上方影响说明，确认按当前目标 row_version={{ baselineRowVersion }} 提交（If-Match: "{{ baselineRowVersion }}"）
          </el-checkbox>
        </el-form-item>
      </el-form>

      <el-alert v-if="displayFormError" type="error" :closable="false" show-icon :title="displayFormError" style="margin-bottom: 10px" data-testid="action-form-error" />

      <el-alert v-if="notice" type="info" :closable="false" show-icon :title="notice" style="margin-bottom: 10px" data-testid="action-notice" />

      <div v-if="is412" style="margin-bottom: 12px" data-testid="action-412-panel">
        <FinConflictCard
          :visible="true"
          :local-rows="conflictRows.localRows"
          :server-rows="conflictRows.serverRows"
          :loading="loadingConflict"
          @keep-local="keepLocalWithServerBaseline"
          @reload="discardLocalAndReload"
        />
        <p class="muted-note">对照卡仅展示快照与更新本地基线，绝不自动重提；点击上方保留本地填写后仍须重新勾选确认并手动点击提交。</p>
      </div>

      <FinErrorAlert
        v-if="!is412"
        :error="error"
        title="业务动作被拒绝"
        @clear="error = undefined"
        @retry="submit"
        @refresh="refreshBaselineKeepForm"
      />
    </template>

    <template #footer>
      <el-button data-testid="action-cancel" @click="open = false">取消</el-button>
      <el-button
        :type="spec?.danger ? 'danger' : 'primary'"
        :loading="submitting"
        :disabled="submitting || equationBlocked"
        data-testid="action-submit"
        @click="submit"
      >
        {{ is412 ? '提交（请先按对照卡处理冲突）' : error && ((error as any)?.status === 0 || (error as any)?.status >= 500) ? '重试（沿用原幂等键）' : `确认${spec?.shortLabel || '提交'}` }}
      </el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.muted-note {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin: 6px 0 0;
}
</style>
