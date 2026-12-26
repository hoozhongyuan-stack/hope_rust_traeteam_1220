<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { useSessionStore } from '@/stores/session'
import { actionStatement, createStatement, findS3Records, getS3Record, type FinRow } from '@/lib/apiFinanceS3'
import { formatMoney } from '@/lib/decimal'
import { IdempotencySession, strOrEmpty } from '@/lib/financeRules'
import {
  actionSpecWithTarget,
  buildConflictComparisonRows,
  buildStatementActionBody,
  computeStatementEquation,
  isReplaceableStatementStatus,
  isStaleVersionError,
  replaceTailCodeForStatus,
  rowVersionOf,
  statementStatusMeta,
  validateCreateStatement,
} from '@/lib/financeS3Rules'
import FinConflictCard from '../FinConflictCard.vue'
import FinErrorAlert from '../FinErrorAlert.vue'

const props = defineProps<{
  modelValue: boolean
  oldStatement: FinRow | null
}>()

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  changed: []
  select: [id: string]
}>()

const session = useSessionStore()
const open = computed({
  get: () => props.modelValue,
  set: (v: boolean) => emit('update:modelValue', v),
})

const createForm = reactive({
  entity_id: '',
  customer_id: '',
  currency: 'CNY',
  starts_on: '',
  ends_on: '',
  contract_id: '',
  previous_id: '',
})

const freshOld = ref<FinRow | null>(null)
const newRow = ref<FinRow | null>(null)
const loadingInit = ref(false)
const busyStep = ref<'' | 'create' | 'publish' | 'replace'>('')
const stepNotice = ref('')

const stepErrors = reactive<Record<'create' | 'publish' | 'replace', unknown>>({
  create: undefined,
  publish: undefined,
  replace: undefined,
})

const receipts = reactive({ create: '', publish: '', replace: '' })

const publishReason = ref('')
const publishAck = ref(false)
const publishBaselineV = ref(0)
const publishServerRow = ref<FinRow | null>(null)
const publishConflictShow = ref(false)

const replaceReason = ref('')
const replaceApprovalId = ref('')
const replaceAck = ref(false)
const replaceBaselineV = ref(0)
const replaceServerRow = ref<FinRow | null>(null)
const replaceConflictShow = ref(false)

const createIdem = new IdempotencySession()
const publishIdem = new IdempotencySession()
const replaceIdem = new IdempotencySession()

watch(
  () => props.modelValue,
  (v) => {
    if (v) void initWizard()
  },
)

async function initWizard() {
  loadingInit.value = true
  stepNotice.value = ''
  stepErrors.create = undefined
  stepErrors.publish = undefined
  stepErrors.replace = undefined
  receipts.create = ''
  receipts.publish = ''
  receipts.replace = ''
  newRow.value = null
  freshOld.value = props.oldStatement
  publishReason.value = ''
  publishAck.value = false
  publishConflictShow.value = false
  publishServerRow.value = null
  replaceReason.value = ''
  replaceApprovalId.value = ''
  replaceAck.value = false
  replaceConflictShow.value = false
  replaceServerRow.value = null
  createIdem.rotate()
  publishIdem.rotate()
  replaceIdem.rotate()

  const old = props.oldStatement
  if (!old) {
    loadingInit.value = false
    return
  }
  createForm.entity_id = strOrEmpty(old.entity_id)
  createForm.customer_id = strOrEmpty(old.customer_id)
  createForm.currency = strOrEmpty(old.currency) || 'CNY'
  createForm.starts_on = strOrEmpty(old.starts_on)
  createForm.ends_on = strOrEmpty(old.ends_on)
  createForm.contract_id = strOrEmpty(old.contract_id)
  createForm.previous_id = strOrEmpty(old.id)

  try {
    const latestOld = await getS3Record('fin_statement', strOrEmpty(old.id))
    freshOld.value = latestOld
    // 恢复中断的替代向导：查找 previous_id 指向本版的更高 revision 版本
    const found = await findS3Records(
      'fin_statement',
      { previous_id: strOrEmpty(old.id) },
      { maxItems: 10, pageSize: 10, hydrateDetails: true },
    )
    const candidates = found.items
      .filter((r) => Number(r.revision ?? 0) > Number(latestOld.revision ?? 0))
      .sort((a, b) => Number(b.revision ?? 0) - Number(a.revision ?? 0))
    if (candidates.length) {
      newRow.value = candidates[0]
      publishBaselineV.value = rowVersionOf(newRow.value)
      replaceBaselineV.value = rowVersionOf(latestOld)
      stepNotice.value = `已找到关联新版 V${strOrEmpty(newRow.value.revision)}（当前状态 ${statementStatusMeta(newRow.value.status).label}），已自动带入对应步骤，可直接继续未完成环节。`
    } else {
      replaceBaselineV.value = rowVersionOf(latestOld)
    }
  } catch (err) {
    stepErrors.create = err
  } finally {
    loadingInit.value = false
  }
}

const oldTailCode = computed(() => replaceTailCodeForStatus(freshOld.value?.status))
const canCreate = computed(() => session.can('API-06-014'))
const canPublish = computed(() => session.can('API-06-035'))
const canReplaceTail = computed(() => (oldTailCode.value ? session.canResource('fin_statement', oldTailCode.value) : false))

const newEquation = computed(() => computeStatementEquation(newRow.value))
const newIsPublished = computed(() => ['published', 'disputed', 'confirmed'].includes(strOrEmpty(newRow.value?.status)))
const oldIsReplaceable = computed(() => isReplaceableStatementStatus(freshOld.value?.status))

const activeStep = computed(() => {
  if (!newRow.value) return 0
  if (!newIsPublished.value) return 1
  if (freshOld.value?.status !== 'replaced') return 2
  return 3
})

function formatReceipt(prefix: string, requestId: string | undefined, historyId?: string): string {
  return `${prefix}成功 · request_id=${requestId || '—'}${historyId ? ` · history_id=${historyId}` : ''}`
}

async function createStep1() {
  if (busyStep.value) return
  stepErrors.create = undefined
  if (!canCreate.value) {
    stepNotice.value = '当前角色无 API-06-014 生成对账单权限。'
    return
  }
  const validated = validateCreateStatement(createForm)
  if (!validated.ok || !validated.body) {
    stepErrors.create = new Error(Object.values(validated.errors).join('；'))
    return
  }
  busyStep.value = 'create'
  try {
    const res = await createStatement(validated.body, createIdem.key)
    createIdem.noteOutcome()
    const id = strOrEmpty(res.data?.statement_id)
    receipts.create = formatReceipt('步骤①生成替代草稿', res.requestId)
    if (id) {
      newRow.value = await getS3Record('fin_statement', id)
      publishBaselineV.value = rowVersionOf(newRow.value)
      publishIdem.rotate()
    }
    emit('changed')
  } catch (err) {
    createIdem.noteOutcome(err)
    stepErrors.create = err
  } finally {
    busyStep.value = ''
  }
}

async function refreshNewRow() {
  if (newRow.value?.id) {
    newRow.value = await getS3Record('fin_statement', strOrEmpty(newRow.value.id))
  }
}

async function refreshOldRow() {
  if (freshOld.value?.id) {
    freshOld.value = await getS3Record('fin_statement', strOrEmpty(freshOld.value.id))
    replaceBaselineV.value = rowVersionOf(freshOld.value)
  }
}

async function publishStep2() {
  if (busyStep.value || !newRow.value) return
  stepErrors.publish = undefined
  stepNotice.value = ''
  if (!canPublish.value) {
    stepErrors.publish = new Error('当前角色无 API-06-035 定版发布权限。')
    return
  }
  if (newRow.value.status !== 'draft') {
    stepErrors.publish = new Error('仅草稿状态的新版可定版发布，请刷新新版状态。')
    return
  }
  if (!newEquation.value.balanced) {
    stepErrors.publish = new Error('新版账务等式不平，已阻止定版提交。')
    return
  }
  if (!publishAck.value) {
    stepErrors.publish = new Error('请先勾选确认“发布后客户立即可见且旧版不可再被确认”。')
    return
  }
  const spec = actionSpecWithTarget('publish', 'draft')!
  const built = buildStatementActionBody(spec, { reason: publishReason.value })
  if (!built.ok || !built.body) {
    stepErrors.publish = new Error(built.error || '发布原因不合法')
    return
  }
  busyStep.value = 'publish'
  try {
    const v = publishBaselineV.value || rowVersionOf(newRow.value)
    const res = await actionStatement(strOrEmpty(newRow.value.id), 'sm0621-1-a01', built.body, v, publishIdem.key)
    publishIdem.noteOutcome()
    const d = (res.data || {}) as Record<string, unknown>
    receipts.publish = formatReceipt('步骤②定版发布新版', res.requestId, strOrEmpty(d.history_id))
    publishAck.value = false
    publishConflictShow.value = false
    await Promise.all([refreshNewRow(), refreshOldRow()])
    emit('changed')
  } catch (err) {
    publishIdem.noteOutcome(err)
    stepErrors.publish = err
    if (isStaleVersionError(err) && newRow.value) {
      try {
        publishServerRow.value = await getS3Record('fin_statement', strOrEmpty(newRow.value.id))
      } catch {
        publishServerRow.value = null
      }
      publishConflictShow.value = true
    }
  } finally {
    busyStep.value = ''
  }
}

function keepPublishBaseline() {
  const v = rowVersionOf(publishServerRow.value)
  if (v < 1) {
    stepNotice.value = '尚未读取到新版服务端最新 row_version，请重新拉取对照。'
    return
  }
  publishBaselineV.value = v
  if (publishServerRow.value) newRow.value = publishServerRow.value
  publishAck.value = false
  publishConflictShow.value = false
  stepErrors.publish = undefined
  stepNotice.value = `已保留新版发布原因，并将步骤② If-Match 基线更新为 row_version=${v}；请核对最新状态并重新勾选确认后手动提交。`
  emit('changed')
}

async function discardPublishDraft() {
  publishReason.value = ''
  publishAck.value = false
  publishConflictShow.value = false
  stepErrors.publish = undefined
  await refreshNewRow()
}

const replaceConflictRows = computed(() =>
  buildConflictComparisonRows(
    'statement',
    {
      row_version: replaceBaselineV.value,
      status: freshOld.value?.status,
      closing: freshOld.value?.closing,
      revision: freshOld.value?.revision,
    },
    replaceServerRow.value,
    { reason: replaceReason.value },
  ),
)

const publishConflictRows = computed(() =>
  buildConflictComparisonRows(
    'statement',
    {
      row_version: publishBaselineV.value,
      status: newRow.value?.status,
      closing: newRow.value?.closing,
      revision: newRow.value?.revision,
    },
    publishServerRow.value,
    { reason: publishReason.value },
  ),
)

async function replaceStep3() {
  if (busyStep.value || !freshOld.value || !newRow.value) return
  stepErrors.replace = undefined
  stepNotice.value = ''
  // 硬门禁：先发布新版再替代旧版
  if (!newIsPublished.value) {
    stepErrors.replace = new Error('必须先完成步骤②定版发布新版（新版处于 published 等已发布状态）后才能执行替代旧版。')
    return
  }
  if (!oldIsReplaceable.value || !oldTailCode.value) {
    stepErrors.replace = new Error('旧版当前状态不可替代（须为 published / disputed / confirmed），请刷新最新状态。')
    return
  }
  if (!canReplaceTail.value) {
    stepErrors.replace = new Error(`当前角色无旧版状态对应替代尾码权限（${oldTailCode.value}），请联系具备该权限的财务人员执行。`)
    return
  }
  if (!replaceAck.value) {
    stepErrors.replace = new Error('请勾选确认旧版将进入 replaced 终态且不可撤销。')
    return
  }
  const spec = actionSpecWithTarget('replace', strOrEmpty(freshOld.value.status))!
  const built = buildStatementActionBody(spec, { reason: replaceReason.value, approvalId: replaceApprovalId.value })
  if (!built.ok || !built.body) {
    stepErrors.replace = new Error(built.error || '替代原因不合法')
    return
  }
  busyStep.value = 'replace'
  try {
    const v = replaceBaselineV.value || rowVersionOf(freshOld.value)
    const res = await actionStatement(strOrEmpty(freshOld.value.id), spec.code, built.body, v, replaceIdem.key)
    replaceIdem.noteOutcome()
    const d = (res.data || {}) as Record<string, unknown>
    receipts.replace = formatReceipt('步骤③替代旧版', res.requestId, strOrEmpty(d.history_id))
    replaceAck.value = false
    replaceConflictShow.value = false
    await Promise.all([refreshOldRow(), refreshNewRow()])
    emit('changed')
  } catch (err) {
    replaceIdem.noteOutcome(err)
    stepErrors.replace = err
    if (isStaleVersionError(err) && freshOld.value) {
      try {
        replaceServerRow.value = await getS3Record('fin_statement', strOrEmpty(freshOld.value.id))
      } catch {
        replaceServerRow.value = null
      }
      replaceConflictShow.value = true
    }
  } finally {
    busyStep.value = ''
  }
}

function keepReplaceBaseline() {
  const v = rowVersionOf(replaceServerRow.value)
  if (v < 1) {
    stepNotice.value = '尚未读取到旧版服务端最新 row_version，请重新拉取对照。'
    return
  }
  replaceBaselineV.value = v
  freshOld.value = replaceServerRow.value
  replaceAck.value = false
  replaceConflictShow.value = false
  stepErrors.replace = undefined
  stepNotice.value = `已保留替代原因，并将步骤③ If-Match 基线更新为 row_version=${v}；请核对最新状态并重新勾选确认后手动提交。`
  emit('changed')
}

function discardReplaceDraft() {
  replaceReason.value = ''
  replaceApprovalId.value = ''
  replaceAck.value = false
  replaceConflictShow.value = false
  stepErrors.replace = undefined
  void refreshOldRow()
}

function selectAndClose(id: string) {
  emit('select', id)
  open.value = false
}
</script>

<template>
  <el-dialog
    v-model="open"
    title="替代旧版三步向导（先发布新版再替代旧版）"
    width="860px"
    :close-on-click-modal="false"
    data-testid="statement-replace-dialog"
  >
    <el-alert
      type="error"
      :closable="false"
      show-icon
      title="顺序铁律：① 生成替代草稿 → ② 定版发布新版 → ③ 替代旧版"
      description="本向导不模拟原子事务，每一步独立调用正式接口并写入业务凭据与审计。第②步发布后新版立即对客户可见；若跳过第②步直接替代旧版，服务端将以 409 06_037_GUARD 拒绝。禁止撤销旧版或删除历史凭据。"
      style="margin-bottom: 12px"
    />

    <el-steps :active="activeStep" align-center finish-status="success" style="margin-bottom: 16px">
      <el-step title="① 生成替代草稿" description="API-06-014 带 previous_id" />
      <el-step title="② 定版发布新版" description="API-06-035 客户立即可见" />
      <el-step title="③ 替代旧版" description="API-06-037 旧版转 replaced" />
    </el-steps>

    <div v-loading="loadingInit">
      <el-alert v-if="stepNotice" type="info" :closable="false" show-icon :title="stepNotice" style="margin-bottom: 12px" data-testid="replace-step-notice" />

      <!-- 步骤 ① -->
      <el-card shadow="never" style="margin-bottom: 12px">
        <template #header>
          <div class="step-head">
            <strong>步骤 ① 生成替代草稿</strong>
            <el-tag v-if="newRow" size="small" :type="statementStatusMeta(newRow.status).type">
              已关联新版 V{{ newRow.revision }}（{{ statementStatusMeta(newRow.status).label }}）
            </el-tag>
            <el-tag v-else size="small" type="info">未生成</el-tag>
          </div>
        </template>
        <el-descriptions :column="3" border size="small">
          <el-descriptions-item label="旧版单号 / 版本">{{ freshOld?.statement_no }} / V{{ freshOld?.revision }}</el-descriptions-item>
          <el-descriptions-item label="期间（锁定）">{{ createForm.starts_on }} ~ {{ createForm.ends_on }}</el-descriptions-item>
          <el-descriptions-item label="币种（锁定）">{{ createForm.currency }}</el-descriptions-item>
          <el-descriptions-item label="主体 entity_id（锁定）">
            <span class="mono small">{{ createForm.entity_id }}</span>
          </el-descriptions-item>
          <el-descriptions-item label="客户 customer_id（锁定）">
            <span class="mono small">{{ createForm.customer_id }}</span>
          </el-descriptions-item>
          <el-descriptions-item label="previous_id（自动带入）">
            <span class="mono small">{{ createForm.previous_id }}</span>
          </el-descriptions-item>
        </el-descriptions>
        <p class="muted-note">替代草稿自动沿用旧版的主体、客户、币种、起止日期与合同范围，保证同账期、revision 递增且沿用同一 statement_no。</p>
        <FinErrorAlert :error="stepErrors.create" title="步骤①失败" @clear="stepErrors.create = undefined" @retry="createStep1" @refresh="createStep1" />
        <div class="step-actions">
          <el-button
            v-if="!newRow && canCreate"
            type="primary"
            plain
            :loading="busyStep === 'create'"
            :disabled="Boolean(busyStep)"
            data-testid="replace-step1-btn"
            @click="createStep1"
          >
            ① 生成替代草稿（{{ createForm.starts_on }} ~ {{ createForm.ends_on }}，previous_id 已带）
          </el-button>
          <span v-else-if="!canCreate && !newRow" class="muted-note">当前角色无 API-06-014 生成权限</span>
          <el-button v-if="newRow" size="small" link type="primary" data-testid="replace-select-new-from-1" @click="selectAndClose(String(newRow.id))">
            在列表中查看新版
          </el-button>
        </div>
        <p v-if="receipts.create" class="receipt-line">{{ receipts.create }}</p>
      </el-card>

      <!-- 步骤 ② -->
      <el-card shadow="never" style="margin-bottom: 12px" :class="{ 'step-dimmed': !newRow }">
        <template #header>
          <div class="step-head">
            <strong>步骤 ② 定版发布新版</strong>
            <el-tag v-if="newRow" size="small" :type="statementStatusMeta(newRow.status).type">
              新版状态：{{ statementStatusMeta(newRow.status).label }}
            </el-tag>
            <el-tag v-else size="small" type="info">请先完成步骤①</el-tag>
          </div>
        </template>

        <template v-if="newRow">
          <el-descriptions :column="3" border size="small" style="margin-bottom: 10px">
            <el-descriptions-item label="新版版本">V{{ newRow.revision }}（row_version={{ newRow.row_version }}）</el-descriptions-item>
            <el-descriptions-item label="期末未收 closing">{{ formatMoney(newRow.closing) }}</el-descriptions-item>
            <el-descriptions-item label="等式校验">
              <span :style="{ color: newEquation.balanced ? 'var(--el-color-success)' : 'var(--el-color-danger)' }">
                {{ newEquation.ready ? (newEquation.balanced ? '平衡' : `不平（差额 ${newEquation.diff}）`) : '数据未齐' }}
              </span>
            </el-descriptions-item>
            <el-descriptions-item label="issued_at">{{ newRow.issued_at || '—' }}</el-descriptions-item>
            <el-descriptions-item label="confirm_by（确认截止）">{{ newRow.confirm_by || '—' }}</el-descriptions-item>
            <el-descriptions-item label="新版 ID">
              <span class="mono small">{{ newRow.id }}</span>
            </el-descriptions-item>
          </el-descriptions>

          <template v-if="newRow.status === 'draft'">
            <el-alert
              type="warning"
              :closable="false"
              show-icon
              title="发布后客户立即可以查看新版并提交异议；完成步骤③后旧版不可再被确认。"
              style="margin-bottom: 8px"
            />
            <el-form label-position="top" @submit.prevent>
              <el-form-item label="定版原因 reason（必填，1～500 字）" required>
                <el-input v-model="publishReason" type="textarea" :rows="2" maxlength="500" show-word-limit placeholder="例如：因 12 月原单调整生成替代新版，金额核对无误" data-testid="replace-publish-reason" />
              </el-form-item>
              <el-checkbox v-model="publishAck" data-testid="replace-publish-ack">我已核对新版明细与等式，知悉发布后客户立即可见</el-checkbox>
            </el-form>
            <FinErrorAlert v-if="!publishConflictShow" :error="stepErrors.publish" title="步骤②失败" @clear="stepErrors.publish = undefined" @retry="publishStep2" @refresh="publishStep2" />
            <div v-if="publishConflictShow" data-testid="replace-publish-conflict">
              <FinConflictCard
                :visible="true"
                :local-rows="publishConflictRows.localRows"
                :server-rows="publishConflictRows.serverRows"
                @keep-local="keepPublishBaseline"
                @reload="discardPublishDraft"
              />
            </div>
            <div class="step-actions">
              <el-button
                v-if="canPublish"
                type="primary"
                :loading="busyStep === 'publish'"
                :disabled="Boolean(busyStep) || !newEquation.balanced"
                data-testid="replace-step2-btn"
                @click="publishStep2"
              >
                ② 定版发布新版（API-06-035）
              </el-button>
              <span v-else class="muted-note">当前角色无 API-06-035 定版权限，请联系财务人员定版</span>
            </div>
          </template>
          <el-alert
            v-else-if="newIsPublished"
            type="success"
            :closable="false"
            show-icon
            title="新版已完成定版发布（含服务端 publish 凭据），可继续执行步骤③替代旧版"
          />
          <el-alert v-else type="warning" :closable="false" show-icon :title="`新版当前状态为 ${newRow.status}，不在本步骤可定版范围`" />
          <p v-if="receipts.publish" class="receipt-line">{{ receipts.publish }}</p>
        </template>
        <p v-else class="muted-note">生成关联替代草稿后，此处将显示新版等式与定版确认表单。</p>
      </el-card>

      <!-- 步骤 ③ -->
      <el-card shadow="never" :class="{ 'step-dimmed': !newIsPublished }">
        <template #header>
          <div class="step-head">
            <strong>步骤 ③ 替代旧版（须先发布新版）</strong>
            <el-tag size="small" :type="oldTailCode ? 'warning' : 'info'">
              动作尾码：{{ oldTailCode || '当前旧版状态不可替代' }}
            </el-tag>
            <el-tag v-if="freshOld" size="small" :type="statementStatusMeta(freshOld.status).type">
              旧版当前：{{ statementStatusMeta(freshOld.status).label }}
            </el-tag>
          </div>
        </template>

        <template v-if="freshOld">
          <el-descriptions :column="3" border size="small" style="margin-bottom: 10px">
            <el-descriptions-item label="旧版当前 row_version">{{ freshOld.row_version }}</el-descriptions-item>
            <el-descriptions-item label="旧版期末未收">{{ formatMoney(freshOld.closing) }}</el-descriptions-item>
            <el-descriptions-item label="替代权限">
              <span v-if="canReplaceTail" style="color: var(--el-color-success)">具备 {{ oldTailCode }}</span>
              <span v-else style="color: var(--el-color-danger)">无 {{ oldTailCode || '对应' }} 权限</span>
            </el-descriptions-item>
          </el-descriptions>

          <el-alert
            v-if="!newIsPublished"
            type="warning"
            :closable="false"
            show-icon
            title="硬门禁未满足：新版尚未发布，步骤③已锁定（先发布新版再替代旧版）"
            data-testid="replace-step3-locked"
            style="margin-bottom: 10px"
          />
          <template v-else>
            <el-form label-position="top" @submit.prevent>
              <el-form-item label="替代原因 reason（必填，1～500 字）" required>
                <el-input v-model="replaceReason" type="textarea" :rows="2" maxlength="500" show-word-limit placeholder="说明替代旧版原因及新版单号" data-testid="replace-old-reason" />
              </el-form-item>
              <el-form-item label="审批单号 approval_id（选填；原单审批条件核验）">
                <el-input v-model="replaceApprovalId" placeholder="选填 UUID，如原单审批条件要求则填写有效审批单" data-testid="replace-approval-id" />
              </el-form-item>
              <el-checkbox v-model="replaceAck" data-testid="replace-old-ack">
                我确认旧版执行后将进入 replaced 终态不可撤销，历史确认与异议凭据保留不改写
              </el-checkbox>
            </el-form>
            <FinErrorAlert v-if="!replaceConflictShow" :error="stepErrors.replace" title="步骤③失败" @clear="stepErrors.replace = undefined" @retry="replaceStep3" @refresh="replaceStep3" />
            <div v-if="replaceConflictShow" data-testid="replace-old-conflict">
              <FinConflictCard
                :visible="true"
                :local-rows="replaceConflictRows.localRows"
                :server-rows="replaceConflictRows.serverRows"
                @keep-local="keepReplaceBaseline"
                @reload="discardReplaceDraft"
              />
            </div>
            <div class="step-actions">
              <el-button
                type="danger"
                :loading="busyStep === 'replace'"
                :disabled="Boolean(busyStep) || !canReplaceTail || freshOld.status === 'replaced'"
                data-testid="replace-step3-btn"
                @click="replaceStep3"
              >
                ③ 执行替代旧版（{{ oldTailCode }}）
              </el-button>
            </div>
          </template>

          <el-alert
            v-if="freshOld.status === 'replaced'"
            type="success"
            :closable="false"
            show-icon
            title="替代流程已全部完成：旧版已转 replaced 终态，新版承担后续确认"
            data-testid="replace-all-done"
            style="margin-top: 10px"
          />
          <p v-if="receipts.replace" class="receipt-line">{{ receipts.replace }}</p>
          <div class="step-actions" style="justify-content: flex-end">
            <el-button size="small" link type="primary" data-testid="replace-view-new-final" @click="selectAndClose(String(newRow?.id || ''))">查看新版</el-button>
          </div>
        </template>
      </el-card>
    </div>

    <template #footer>
      <el-button data-testid="replace-close" @click="open = false">关闭向导</el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.step-head {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.step-dimmed {
  opacity: 0.78;
}
.step-actions {
  margin-top: 10px;
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}
.muted-note {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin: 6px 0;
}
.small {
  font-size: 12px;
}
.receipt-line {
  margin: 8px 0 0;
  font-size: 12px;
  color: var(--el-color-success);
  word-break: break-all;
}
</style>
