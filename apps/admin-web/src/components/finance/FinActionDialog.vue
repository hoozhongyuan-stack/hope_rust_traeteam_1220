<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { confirmDiscardIfDirty } from '@/lib/dialogs'
import { ApiClientError } from '@/lib/http'
import { finApi, getFinRecord, uploadFinanceFile, validateUploadFile, type FinRow, type FinWriteResult } from '@/lib/apiFinance'
import { evidenceIdsError, isUuid, parseEvidenceIdsInput, type FinResourceKey } from '@/lib/financeRules'
import { useSessionStore } from '@/stores/session'
import FinErrorAlert from './FinErrorAlert.vue'
import FinApprovalField from './FinApprovalField.vue'

export type FinActionKind =
  | 'plan-book'
  | 'plan-cancel'
  | 'period-close'
  | 'bank-disable'
  | 'bank-enable'
  | 'import-run'
  | 'claim-approve'
  | 'claim-reject'
  | 'claim-revoke'

export interface FinActionTarget {
  id: string
  label: string
  rowVersion: number
  subtitle?: string
  meta?: Record<string, unknown>
}

interface ItemResult {
  id: string
  label: string
  status: 'pending' | 'running' | 'success' | 'failed'
  httpStatus?: number
  code?: string
  message?: string
  requestId?: string
  rowVersion: number
}

const props = withDefaults(
  defineProps<{
    modelValue: boolean
    kind: FinActionKind
    title?: string
    items: FinActionTarget[]
    resource?: string
    warnings?: string[]
  }>(),
  { title: '', resource: '' },
)

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  done: [summary: { succeeded: number; failed: number; results: ItemResult[] }]
}>()

const session = useSessionStore()

const TITLE_MAP: Record<FinActionKind, string> = {
  'plan-book': '计划入账',
  'plan-cancel': '计划取消',
  'period-close': '期间关账',
  'bank-disable': '停用资金账户',
  'bank-enable': '启用资金账户',
  'import-run': '执行导入 / 补导',
  'claim-approve': '认领核实通过',
  'claim-reject': '认领驳回',
  'claim-revoke': '撤销认领',
}

const dialogTitle = computed(() => props.title || `${TITLE_MAP[props.kind]}（${props.items.length} 项）`)
const isBatch = computed(() => props.items.length > 1)
const showConclusion = computed(() => props.kind === 'claim-approve')
const showApproval = computed(() => props.kind === 'period-close')
const isImport = computed(() => props.kind === 'import-run')

const form = reactive({
  reason: '',
  conclusion: '',
  approval_id: '',
  evidenceText: '',
  uploadedEvidence: [] as string[],
})

const open = computed({
  get: () => props.modelValue,
  set: (v) => emit('update:modelValue', v),
})

const submitting = ref(false)
const formError = ref('')
const lastError = ref<unknown | null>(null)
const results = ref<ItemResult[]>([])
const conflictVisible = ref(false)
const refreshingVersions = ref(false)

// 每个目标项的幂等会话键：弹窗打开生成一次，结果未知（网络/5xx）重试沿用原键，明确 4xx 拒绝后轮换。
const itemIdemKeys = new Map<string, string>()
let uuidCounter = 0

function nextKey(seed: string) {
  uuidCounter += 1
  return globalThis.crypto?.randomUUID ? globalThis.crypto.randomUUID() : `${Date.now()}-${uuidCounter}-${seed.slice(0, 8)}`
}

function defaultReasonFor(kind: FinActionKind): string {
  switch (kind) {
    case 'plan-book':
      return ''
    case 'import-run':
      return ''
    default:
      return ''
  }
}

watch(
  () => props.modelValue,
  (v) => {
    if (v) {
      form.reason = defaultReasonFor(props.kind)
      form.conclusion = ''
      form.approval_id = ''
      form.evidenceText = ''
      form.uploadedEvidence = []
      formError.value = ''
      lastError.value = null
      conflictVisible.value = false
      results.value = props.items.map((t) => ({
        id: t.id,
        label: t.label,
        status: 'pending',
        rowVersion: t.rowVersion,
      }))
      itemIdemKeys.clear()
      for (const t of props.items) {
        itemIdemKeys.set(t.id, nextKey(t.id))
      }
    }
  },
  { immediate: true },
)

const isDirty = computed(
  () =>
    form.reason.trim().length > 0 ||
    form.conclusion.trim().length > 0 ||
    form.approval_id.trim().length > 0 ||
    form.evidenceText.trim().length > 0 ||
    form.uploadedEvidence.length > 0,
)

async function requestClose() {
  if (submitting.value) return
  const can = await confirmDiscardIfDirty(isDirty.value)
  if (can) open.value = false
}

async function handleBeforeClose(done: () => void) {
  if (submitting.value) return
  if (await confirmDiscardIfDirty(isDirty.value)) done()
}

const evidenceUploading = ref(false)
async function onEvidenceFile(e: Event) {
  const input = e.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file) return
  const problem = validateUploadFile(file)
  if (problem) {
    formError.value = problem
    return
  }
  evidenceUploading.value = true
  formError.value = ''
  try {
    const { fileId } = await uploadFinanceFile(file, 'fin_evidence')
    form.uploadedEvidence = Array.from(new Set([...form.uploadedEvidence, fileId]))
    form.evidenceText = Array.from(new Set([...parseEvidenceIdsInput(form.evidenceText), fileId])).join(', ')
    ElMessage.success('凭据已上传并加入 evidence_ids')
  } catch (err) {
    formError.value = err instanceof Error ? err.message : String(err)
  } finally {
    evidenceUploading.value = false
  }
}

function selfReviewBlockedIds(): string[] {
  // 自审/自驳拦截仅适用核实（028）与驳回（029）；撤销（030）按后端规则不拦截申请人本人
  if (props.kind !== 'claim-approve' && props.kind !== 'claim-reject') return []
  const myEmployee = session.me?.employee_id || ''
  if (!myEmployee) return []
  return props.items.filter((t) => t.meta?.applicant_id && String(t.meta.applicant_id) === String(myEmployee)).map((t) => t.id)
}

const selfBlocked = computed(() => selfReviewBlockedIds())

function validateForm(): boolean {
  formError.value = ''
  const r = form.reason.trim()
  if (!r || r.length > 500) {
    formError.value = '操作说明 / 原因（reason）必填，长度 1～500 字符。'
    return false
  }
  if (showConclusion.value) {
    const c = form.conclusion.trim()
    if (!c || c.length > 1000) {
      formError.value = '核实结论（conclusion）必填，长度 1～1000 字符。'
      return false
    }
  }
  if (form.approval_id.trim() && !isUuid(form.approval_id)) {
    formError.value = '审批单号（approval_id）须为合法 UUID。'
    return false
  }
  const eidErr = evidenceIdsError(form.evidenceText)
  if (eidErr) {
    formError.value = eidErr
    return false
  }
  if (selfBlocked.value.length > 0) {
    formError.value = `申请人不得自审/自行驳回（${props.kind === 'claim-approve' ? '06_028_GUARD' : '06_029_GUARD'}）：以下认领的申请人即当前登录人，请切换复核人办理：${selfBlocked.value.map((x) => x.slice(0, 8)).join('、')}`
    return false
  }
  return true
}

function dispatchOne(target: FinActionTarget, rv: number, idemKey: string): Promise<FinWriteResult> {
  const reason = form.reason.trim()
  const evidence = Array.from(new Set([...parseEvidenceIdsInput(form.evidenceText), ...form.uploadedEvidence]))
  const ev = evidence.length ? { evidence_ids: evidence } : {}
  switch (props.kind) {
    case 'plan-book':
      return finApi.bookPlan(target.id, { reason, ...ev }, rv, idemKey)
    case 'plan-cancel':
      return finApi.cancelPlan(target.id, { reason, ...ev }, rv, idemKey)
    case 'period-close':
      return finApi.closePeriod(
        target.id,
        { reason, ...(form.approval_id.trim() ? { approval_id: form.approval_id.trim() } : {}), ...ev },
        rv,
        idemKey,
      )
    case 'bank-disable':
      return finApi.bankAccountAction(target.id, 'sm0609-1-a01', { reason }, rv, idemKey)
    case 'bank-enable':
      return finApi.bankAccountAction(target.id, 'sm0609-1-a02', { reason }, rv, idemKey)
    case 'import-run': {
      const status = String(target.meta?.status ?? '')
      const actionCode = status === 'failed' ? 'sm0610-1-a02' : 'sm0610-1-a01'
      return finApi.importAction(target.id, actionCode, { reason }, rv, idemKey)
    }
    case 'claim-approve':
      return finApi.claimAction(target.id, 'sm0612-1-a01', { reason, conclusion: form.conclusion.trim(), ...ev }, rv, idemKey)
    case 'claim-reject':
      // 契约明确：API-06-029 官方 Body 无 conclusion 入参，前端不传
      return finApi.claimAction(target.id, 'sm0612-1-a02', { reason, ...ev }, rv, idemKey)
    case 'claim-revoke':
      return finApi.claimAction(target.id, 'sm0612-1-a03', { reason, ...ev }, rv, idemKey)
  }
}

async function execute(onlyFailed = false) {
  lastError.value = null
  if (!validateForm()) return
  submitting.value = true
  // 已成功项在任何重试/再点确认场景下均绝不重发（AGENTS §4 防重复记账）
  const pending = results.value.filter((r) => r.status !== 'success' && (onlyFailed || r.status !== 'running'))
  let hasStale = false
  for (const r of pending) {
    r.status = 'running'
    const target: FinActionTarget = {
      id: r.id,
      label: r.label,
      rowVersion: r.rowVersion,
      meta: props.items.find((t) => t.id === r.id)?.meta,
    }
    const idemKey = itemIdemKeys.get(r.id) || nextKey(r.id)
    itemIdemKeys.set(r.id, idemKey)
    try {
      const res = await dispatchOne(target, r.rowVersion, idemKey)
      r.status = 'success'
      r.httpStatus = 200
      r.requestId = res.requestId
      r.code = 'OK'
      r.message = successMessage(props.kind, res.data)
    } catch (err) {
      r.status = 'failed'
      if (err instanceof ApiClientError) {
        r.httpStatus = err.status
        r.code = err.code
        r.message = err.message
        r.requestId = err.requestId
        if (err.status === 412 || err.code === 'STALE_VERSION') hasStale = true
        // 4xx 明确拒绝后，下一次用户主动重试该失败项换新幂等键（已成功项绝不重发）
        if (err.status >= 400 && err.status < 500) {
          itemIdemKeys.set(r.id, nextKey(r.id))
        }
      } else {
        r.httpStatus = 0
        r.code = 'NETWORK_ERROR'
        r.message = err instanceof Error ? err.message : '网络异常'
      }
    }
  }
  submitting.value = false
  if (hasStale) conflictVisible.value = true
  if (!lastError.value) {
    const firstFail = results.value.find((r) => r.status === 'failed')
    if (firstFail) {
      const httpStatus =
        typeof firstFail.httpStatus === 'number' && firstFail.httpStatus > 0
          ? firstFail.httpStatus
          : firstFail.code === 'NETWORK_ERROR'
            ? 0
            : 400
      lastError.value = new ApiClientError(
        httpStatus,
        firstFail.code || 'FAILED',
        firstFail.message || '',
        firstFail.requestId,
      )
    }
  }
  const succeeded = results.value.filter((r) => r.status === 'success').length
  const failed = results.value.filter((r) => r.status === 'failed').length
  emit('done', { succeeded, failed, results: results.value })
  if (failed === 0 && succeeded > 0) {
    const okMsg: Record<FinActionKind, string> = {
      'plan-book': isBatch.value ? `批量入账完成：${succeeded} 期已入账` : '计划已入账',
      'plan-cancel': isBatch.value ? `批量取消完成：${succeeded} 项` : '计划已取消',
      'period-close': '期间已关闭并锁定，后续只能查询历史凭证，纠错请在开放期办理调整',
      'bank-disable': '账户已停用，历史凭证不受影响',
      'bank-enable': '账户已恢复启用',
      'import-run': isBatch.value ? `导入批次已处理：${succeeded} 个` : '导入已执行（详见批次状态与差异清单）',
      'claim-approve': '认领核实已通过',
      'claim-reject': '认领已驳回',
      'claim-revoke': '认领已撤销',
    }
    ElMessage.success(okMsg[props.kind])
    open.value = false
  }
}

function successMessage(kind: FinActionKind, data: FinRow): string {
  if (kind === 'import-run' && data.status) return `导入完成，批次状态：${String(data.status)}`
  if (kind === 'claim-approve') return '认领已核实通过'
  if (kind === 'claim-reject') return '认领已驳回'
  if (kind === 'claim-revoke') return '认领已撤销'
  return '已执行'
}

async function refreshFailedVersions() {
  refreshingVersions.value = true
  for (const r of results.value) {
    if (r.status === 'success') continue
    try {
      let res: FinRow
      const resource = (props.resource || defaultResource(props.kind)) as FinResourceKey
      res = await getFinRecord(resource, r.id)
      const rv = Number(res.row_version)
      if (Number.isInteger(rv) && rv > 0) {
        r.rowVersion = rv
        r.message = `已刷新至最新 row_version=${rv}（原失败原因：${r.code || '—'}）`
        // 保留 failed 状态，使底部按钮继续处于“重试未成功项”模式，避免误触全量重发
      }
    } catch (err) {
      r.message = `版本刷新失败：${err instanceof Error ? err.message : String(err)}`
    }
  }
  refreshingVersions.value = false
}

function defaultResource(kind: FinActionKind): string {
  switch (kind) {
    case 'plan-book':
    case 'plan-cancel':
      return 'fin_plan'
    case 'period-close':
      return 'fin_period'
    case 'bank-disable':
    case 'bank-enable':
      return 'fin_bank_account'
    case 'import-run':
      return 'fin_import'
    default:
      return 'fin_claim'
  }
}

async function applyKeepLocal() {
  await refreshFailedVersions()
  conflictVisible.value = false
}

async function applyReloadDiscard() {
  await refreshFailedVersions()
  conflictVisible.value = false
}

function rotateAllKeys() {
  for (const r of results.value) {
    if (r.status !== 'success') itemIdemKeys.set(r.id, nextKey(r.id))
  }
  ElMessage.info('已为未成功项生成新的幂等键（已成功项不会重发）')
}

const succeededCount = computed(() => results.value.filter((r) => r.status === 'success').length)
const failedCount = computed(() => results.value.filter((r) => r.status === 'failed').length)
</script>

<template>
  <el-dialog
    v-model="open"
    :title="dialogTitle"
    width="760px"
    :close-on-click-modal="false"
    :before-close="handleBeforeClose"
    destroy-on-close
    class="fin-action-dialog"
    data-testid="fin-action-dialog"
  >
    <el-alert
      v-for="(w, wi) in warnings || []"
      :key="`warn-${wi}`"
      type="warning"
      :closable="false"
      show-icon
      :title="w"
      class="mb10"
    />
    <el-alert
      v-if="kind === 'plan-cancel'"
      type="warning"
      :closable="false"
      show-icon
      title="取消前提：合同变更已生效或合同已终止，且计划未生成应收"
      description="仅待触发（waiting）计划可取消（SM0602-1-A02，API-06-024 仅财务主管有权限；已入账 booked 取消返回 422 06_024_STATE）。须存在更高修订号且状态为 active/replaced 的已生效版本（locked/draft 不算已生效），或合同已终止/作废（terminated/void）；已生成应收的计划不可取消（409 06_024_GUARD）。"
      class="mb10"
    />
    <el-alert
      v-else-if="kind === 'import-run'"
      type="info"
      :closable="false"
      show-icon
      title="导入确认（非预检）"
      description="服务端将在单个事务内按行查重（账户+交易号及行摘要）并生成未认领流水（关联 import_id）。有失败行时批次记为 failed 并生成错误清单；pending 走 sm0610-1-a01，failed 走补导边 sm0610-1-a02。"
      class="mb10"
    />
    <el-alert
      v-else-if="kind === 'bank-disable'"
      type="warning"
      :closable="false"
      show-icon
      title="停用后不可再登记/认领使用此账户的新流水或付款"
      description="历史凭证与既有单据不受影响；账户可由启用操作恢复（非终态）。"
      class="mb10"
    />
    <el-alert
      v-else-if="kind === 'bank-enable'"
      type="info"
      :closable="false"
      show-icon
      title="启用账户"
      description="将复核账户资料与币种一致性后恢复登记。"
      class="mb10"
    />
    <el-alert
      v-else-if="kind === 'period-close'"
      type="warning"
      :closable="false"
      show-icon
      title="关账前核对清单"
      description="关账前服务端将扫描未认领余额、未结退款、未清差异。未清事项为空时 approval_id 可选；存在异常事项需结转时 approval_id 必填。期间关闭后不可重开（终态），不提供重开按钮。"
      class="mb10"
    />
    <el-alert
      v-else-if="kind === 'claim-revoke'"
      type="warning"
      :closable="false"
      show-icon
      title="撤销后将恢复到账未认领余额，已用于抵减的合同首款依据将失效"
      description="仅净核销 allocated=0、frozen=0、refunded=0 且无未结退款的已核实认领可撤销（不满足返回 06_030_GUARD）。撤销为状态留痕，不物理删行。"
      class="mb10"
    />

    <div class="targets">
      <div class="targets-head">目标对象（{{ items.length }} 项）<span v-if="isBatch"> — 逐项串行提交，各自携带对应版本的 If-Match 与独立幂等键</span></div>
      <el-table :data="items" size="small" border max-height="170">
        <el-table-column type="index" width="46" />
        <el-table-column prop="label" label="标识" min-width="150" show-overflow-tooltip />
        <el-table-column prop="subtitle" label="摘要" min-width="150" show-overflow-tooltip />
        <el-table-column label="基线 row_version" width="110">
          <template #default="{ row }">{{ row.rowVersion }}</template>
        </el-table-column>
      </el-table>
    </div>

    <el-form label-position="top" class="mt12" @submit.prevent>
      <el-form-item label="操作原因 / 说明（reason，必填 1～500 字）" required>
        <el-input v-model="form.reason" type="textarea" :rows="2" maxlength="500" show-word-limit placeholder="填写业务依据与原因（写入审计）" />
      </el-form-item>
      <el-form-item v-if="showConclusion" label="核实结论（conclusion，必填 1～1000 字，记入审计详情）" required>
        <el-input v-model="form.conclusion" type="textarea" :rows="3" maxlength="1000" show-word-limit placeholder="填写银行回单、合同归属、金额核对结论（fin_claim 表无 conclusion 列，服务端写入 sys_audit）" />
      </el-form-item>
      <el-form-item label="凭据文件 UUID 列表（evidence_ids，逗号分隔多个，可选）">
        <el-input v-model="form.evidenceText" placeholder="可选：逗号分隔多个文件 UUID" class="mono-input" />
        <div class="ev-upload">
          <label class="upload-label">
            <el-button size="small" plain :loading="evidenceUploading">上传凭据文件并追加 ID</el-button>
            <input type="file" class="hidden-file" accept=".csv,.txt,.pdf,.png,.jpg,.jpeg,.json" @change="onEvidenceFile" />
          </label>
          <span class="muted-sm">可多次上传追加，已选 {{ form.uploadedEvidence.length }} 个本次上传文件</span>
        </div>
      </el-form-item>

      <FinApprovalField
        v-if="showApproval"
        v-model="form.approval_id"
        :required="false"
        label="关账审批单（approval_id，存在异常事项需结转时必填）"
        :binding="{
          resource: 'fin_period',
          action: 'sm0601-1-a01',
          object_id: items[0]?.id || '',
          source_version: items[0]?.rowVersion || 1,
        }"
      />

      <FinErrorAlert :error="lastError" :title="kind === 'plan-cancel' ? '计划取消' : ''" @clear="lastError = null" />
      <el-alert v-if="formError" type="error" :title="formError" :closable="false" show-icon class="mb10" data-testid="action-form-error" />

      <el-card v-if="isBatch && results.length && (succeededCount > 0 || failedCount > 0)" shadow="never" class="mt10" data-testid="batch-result-summary">
        <template #header>
          <div class="res-head">
            <span>逐项执行结果：成功 {{ succeededCount }} / 失败 {{ failedCount }} / 共 {{ results.length }}（不做部分成功后的自动回滚；重试仅提交未成功项）</span>
            <el-space>
              <el-button v-if="failedCount > 0" size="small" :loading="refreshingVersions" @click="refreshFailedVersions">刷新未成功项版本</el-button>
              <el-button v-if="failedCount > 0" size="small" @click="rotateAllKeys">新起一单（重置未成功项幂等键）</el-button>
            </el-space>
          </div>
        </template>
        <el-table :data="results" size="small" max-height="180">
          <el-table-column prop="label" label="对象" min-width="120" show-overflow-tooltip />
          <el-table-column label="结果" width="90">
            <template #default="{ row }">
              <el-tag size="small" :type="row.status === 'success' ? 'success' : row.status === 'failed' ? 'danger' : row.status === 'running' ? 'primary' : 'info'">
                {{ row.status === 'success' ? '成功' : row.status === 'failed' ? '失败' : row.status === 'running' ? '执行中' : '待执行' }}
              </el-tag>
            </template>
          </el-table-column>
          <el-table-column prop="code" label="状态码" width="130" show-overflow-tooltip />
          <el-table-column prop="message" label="说明" min-width="160" show-overflow-tooltip />
          <el-table-column prop="requestId" label="request_id" min-width="150" show-overflow-tooltip />
        </el-table>
      </el-card>

      <el-alert
        v-if="conflictVisible"
        type="warning"
        show-icon
        :closable="false"
        title="检测到 If-Match 412 版本冲突：已成功项已保留结果不会重发；请点击“刷新未成功项版本”后再手动重试未成功项"
        class="mt10"
      />
    </el-form>

    <template #footer>
      <el-button :disabled="submitting" @click="requestClose">关闭</el-button>
      <el-button v-if="isBatch && failedCount > 0 && succeededCount > 0" :disabled="submitting" type="warning" plain @click="applyKeepLocal">保留进度并刷新失败项</el-button>
      <el-button v-if="isBatch && failedCount > 0 && succeededCount > 0" :disabled="submitting" plain @click="applyReloadDiscard">刷新失败项基线</el-button>
      <el-button
        v-if="failedCount > 0 && !submitting"
        type="primary"
        data-testid="action-submit-btn"
        @click="execute(true)"
      >
        重试未成功项（{{ results.filter((r) => r.status !== 'success').length }}）
      </el-button>
      <el-button v-else type="primary" :loading="submitting" data-testid="action-submit-btn" @click="execute(false)">
        确认{{ isBatch ? `批量执行（${items.length} 项）` : '执行' }}
      </el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.ev-upload {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-top: 4px;
}
.upload-label {
  display: inline-flex;
}
.hidden-file {
  display: none;
}
.muted-sm {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.mb10 {
  margin-bottom: 10px;
}
.mt10 {
  margin-top: 10px;
}
.mt12 {
  margin-top: 12px;
}
.targets-head {
  font-size: 13px;
  font-weight: 600;
  margin-bottom: 6px;
}
.res-head {
  display: flex;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  font-size: 12px;
}
.mono-input :deep(input) {
  font-family: var(--hope-font-mono, monospace);
}
</style>
