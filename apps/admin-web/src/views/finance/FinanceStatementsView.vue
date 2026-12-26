<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import { formatMoney } from '@/lib/decimal'
import { formatDateTime } from '@/lib/time'
import { isUuid, strOrEmpty } from '@/lib/financeRules'
import {
  actionSpecWithTarget,
  computeStatementEquation,
  dispute087FieldView,
  disputeStatusMeta,
  filterLoadedStatements,
  findHigherActiveVersion,
  groupStatementVersions,
  isPendingDisputeStatus,
  isReplaceableStatementStatus,
  replaceTailCodeForStatus,
  rowVersionOf,
  sumPendingDisputeAmount,
  statementActionLabel,
  statementLineKindLabel,
  statementStatusMeta,
  type ActionDialogTarget,
  type ActionReceipt,
  type S3ActionSpecKey,
  type StatementActionSpec,
  type StatementPublishStats,
} from '@/lib/financeS3Rules'
import { findS3Records, getS3Record, listS3Lookup, listS3Page, type FinRow } from '@/lib/apiFinanceS3'
import FinErrorAlert from '@/components/finance/FinErrorAlert.vue'
import AuditTrailPanel from '@/components/finance/s2/AuditTrailPanel.vue'
import StatementCreateDialog from '@/components/finance/s3/StatementCreateDialog.vue'
import StatementActionDialog from '@/components/finance/s3/StatementActionDialog.vue'
import StatementReplaceDialog from '@/components/finance/s3/StatementReplaceDialog.vue'

const route = useRoute()
const router = useRouter()
const session = useSessionStore()

// ---------- 左栏：060 服务端筛选（status / entity_id） + 显式客户端筛选 ----------
const statusFilter = ref('')
const entityIdFilter = ref('')
const pageSize = ref(20)
const cursor = ref<string | null>(null)
const cursorStack = ref<Array<string | null>>([])
const listLoading = ref(false)
const listError = ref<unknown>(null)
const loadedRows = ref<FinRow[]>([])
const nextCursor = ref<string | null>(null)
const hasMore = ref(false)
const pageNotice = ref('')
const entityFilterError = ref('')

const customerFilter = ref('')
const periodStartFilter = ref('')
const periodEndFilter = ref('')
const statementNoKw = ref('')
const hideDraft = ref(false)

const listForbidden = computed(() => Boolean((listError.value as { status?: unknown } | null)?.status === 403))

async function loadList(resetPage = false) {
  if (resetPage) {
    cursor.value = null
    cursorStack.value = []
  }
  entityFilterError.value = ''
  pageNotice.value = ''
  const filters: Record<string, string> = {}
  if (statusFilter.value) filters.status = statusFilter.value
  const eid = entityIdFilter.value.trim()
  if (eid) {
    if (!isUuid(eid)) {
      entityFilterError.value = '主体 entity_id 服务端筛选须为合法 UUID；也可清除后在左栏使用仅加载数据筛选。'
      return
    }
    filters.entity_id = eid
  }

  listLoading.value = true
  listError.value = null
  try {
    let res
    try {
      res = await listS3Page('fin_statement', { filters, limit: pageSize.value, cursor: cursor.value, hydrateDetails: true })
    } catch (err) {
      const code = strOrEmpty((err as { code?: unknown })?.code)
      if (code.endsWith('_CURSOR')) {
        cursor.value = null
        cursorStack.value = []
        pageNotice.value = '分页游标已过期或非法（*_CURSOR），已清除游标并回到第一页。'
        res = await listS3Page('fin_statement', { filters, limit: pageSize.value, cursor: null, hydrateDetails: true })
      } else {
        throw err
      }
    }
    loadedRows.value = res.items
    nextCursor.value = res.page.next_cursor
    hasMore.value = Boolean(res.page.has_more && res.page.next_cursor)
  } catch (err) {
    loadedRows.value = []
    nextCursor.value = null
    hasMore.value = false
    listError.value = err
  } finally {
    listLoading.value = false
  }
}

function goNextPage() {
  if (!hasMore.value || !nextCursor.value || listLoading.value) return
  cursorStack.value.push(cursor.value)
  cursor.value = nextCursor.value
  void loadList(false)
}

function goPrevPage() {
  if (!cursorStack.value.length || listLoading.value) return
  cursor.value = cursorStack.value.pop() || null
  void loadList(false)
}

const loadedCustomerOptions = computed(() => {
  const ids = Array.from(new Set(loadedRows.value.map((r) => strOrEmpty(r.customer_id)).filter(Boolean)))
  return ids
})

const visibleRows = computed(() =>
  filterLoadedStatements(loadedRows.value, {
    customerId: customerFilter.value,
    statementNo: statementNoKw.value,
    startsOn: periodStartFilter.value,
    endsOn: periodEndFilter.value,
    hideDraft: hideDraft.value,
  }),
)

const versionGroups = computed(() => groupStatementVersions(visibleRows.value))

// ---------- 选中详情与 URL 深链（仅 id 与 tab，不存敏感信息） ----------
const selectedId = ref('')
const detail = ref<FinRow | null>(null)
const detailLoading = ref(false)
const detailError = ref<unknown>(null)
const deepLinkNotice = ref('')

const lines = ref<FinRow[]>([])
const linesLoading = ref(false)
const linesError = ref<unknown>(null)
const linesTruncated = ref(false)

const allDisputes = ref<FinRow[]>([])
const disputesLoading = ref(false)
const disputesError = ref<unknown>(null)
const disputeStatusFilter = ref('')
const disputeLineFilter = ref('')
/** 087 详情返回的异议行（含按权限裁剪后的 reason/decision）；绝不从 062 列表行或 sys_audit 取 reason/decision */
const dispute087Rows = ref<Record<string, FinRow>>({})
const dispute087Errors = ref<Record<string, string>>({})
const dispute087Loading = ref(false)

const actionRows = ref<FinRow[]>([])
const actionsLoading = ref(false)
const actionsError = ref<unknown>(null)

const rightTab = ref<'disputes' | 'actions'>('disputes')
const auditReloadKey = ref(0)
const ownerNames = ref<Record<string, string>>({})
const highlightLineId = ref('')

let detailEpoch = 0

async function loadStatementChildren(id: string, epoch: number) {
  linesLoading.value = true
  disputesLoading.value = true
  actionsLoading.value = true
  linesError.value = null
  disputesError.value = null
  actionsError.value = null
  dispute087Rows.value = {}
  dispute087Errors.value = {}
  dispute087Loading.value = true

  const linePromise = findS3Records('fin_statement_line', { statement_id: id }, { maxItems: 500, pageSize: 100, hydrateDetails: true })
    .then((r) => {
      if (epoch !== detailEpoch) return
      lines.value = r.items
      linesTruncated.value = r.truncated
    })
    .catch((err) => {
      if (epoch !== detailEpoch) return
      lines.value = []
      linesError.value = err
    })
    .finally(() => {
      if (epoch === detailEpoch) linesLoading.value = false
    })

  // 062 列表无 statement_id 过滤参数且不含 reason/decision 列：按本版 line_id 归集后，仅对本版异议逐条读取 087 详情
  const disputePromise = findS3Records('fin_dispute', {}, { maxItems: 500, pageSize: 100, hydrateDetails: false })
    .then((r) => {
      if (epoch !== detailEpoch) return
      allDisputes.value = r.items
    })
    .catch((err) => {
      if (epoch !== detailEpoch) return
      allDisputes.value = []
      disputesError.value = err
    })
    .finally(() => {
      if (epoch === detailEpoch) disputesLoading.value = false
    })

  const actionPromise = findS3Records('fin_statement_action', { statement_id: id }, { maxItems: 200, pageSize: 100, hydrateDetails: true })
    .then((r) => {
      if (epoch !== detailEpoch) return
      actionRows.value = [...r.items].sort((a, b) => strOrEmpty(b.acted_at).localeCompare(strOrEmpty(a.acted_at)))
    })
    .catch((err) => {
      if (epoch !== detailEpoch) return
      actionRows.value = []
      actionsError.value = err
    })
    .finally(() => {
      if (epoch === detailEpoch) actionsLoading.value = false
    })

  await Promise.all([linePromise, disputePromise, actionPromise])
  if (epoch !== detailEpoch) return

  const lineIds = new Set(lines.value.map((l) => strOrEmpty(l.id)).filter(Boolean))
  const ownDisputes = allDisputes.value.filter((d) => lineIds.has(strOrEmpty(d.line_id)))
  await loadDispute087Details(ownDisputes, epoch)
}

/** 仅对本页（本版对账单）关联异议调用 087 详情接口读取 reason/decision；单条失败独立记录，不影响其他卡片。 */
async function loadDispute087Details(ownDisputes: FinRow[], epoch: number) {
  const list = ownDisputes.filter((d) => Boolean(strOrEmpty(d.id)))
  dispute087Loading.value = true
  let cursor = 0
  const concurrency = Math.min(6, Math.max(1, list.length))
  const lanes = Array.from({ length: concurrency }, async () => {
    while (cursor < list.length) {
      const idx = cursor
      cursor += 1
      const did = strOrEmpty(list[idx].id)
      try {
        const detailRow = await getS3Record('fin_dispute', did)
        if (epoch !== detailEpoch) return
        dispute087Rows.value[did] = detailRow
      } catch (err) {
        if (epoch !== detailEpoch) return
        const msg = (err as { message?: unknown })?.message
        dispute087Errors.value[did] = typeof msg === 'string' && msg ? msg : '087 请求失败'
      }
    }
  })
  await Promise.all(lanes)
  if (epoch === detailEpoch) dispute087Loading.value = false
}

async function selectStatement(id: string, opts: { syncUrl?: boolean } = {}) {
  if (!id) return
  const epoch = ++detailEpoch
  selectedId.value = id
  detailLoading.value = true
  detailError.value = null
  deepLinkNotice.value = ''
  disputeLineFilter.value = ''
  highlightLineId.value = ''

  if (opts.syncUrl !== false && route.query.id !== id) {
    void router.replace({ query: { ...route.query, id } })
  }

  try {
    const row = await getS3Record('fin_statement', id)
    if (epoch !== detailEpoch) return
    detail.value = row
  } catch (err) {
    if (epoch !== detailEpoch) return
    detail.value = null
    detailError.value = err
    detailLoading.value = false
    lines.value = []
    allDisputes.value = []
    actionRows.value = []
    dispute087Rows.value = {}
    dispute087Errors.value = {}
    dispute087Loading.value = false
    return
  }
  detailLoading.value = false
  await loadStatementChildren(id, epoch)
}

watch(
  () => route.query.id,
  (val) => {
    const id = typeof val === 'string' ? val.trim() : ''
    if (id && isUuid(id) && id !== selectedId.value) {
      void selectStatement(id, { syncUrl: false })
    }
  },
)

watch(
  () => route.query.tab,
  (val) => {
    if (val === 'disputes' || val === 'actions') rightTab.value = val
  },
)

watch(
  () => session.contextEpoch,
  () => {
    ++detailEpoch
    selectedId.value = ''
    detail.value = null
    lines.value = []
    allDisputes.value = []
    actionRows.value = []
    dispute087Rows.value = {}
    dispute087Errors.value = {}
    dispute087Loading.value = false
    void router.replace({ path: '/finance/statements' })
    void loadList(true)
  },
)

// ---------- 计算属性：等式、并行指标、版本冲突、明细与异议 ----------
const equation = computed(() => computeStatementEquation(detail.value))

const openDisputesOnStatement = computed(() => {
  const lineIds = new Set(lines.value.map((l) => strOrEmpty(l.id)).filter(Boolean))
  return allDisputes.value.filter((d) => lineIds.has(strOrEmpty(d.line_id)))
})

const pendingDisputesOnStatement = computed(() => openDisputesOnStatement.value.filter((d) => isPendingDisputeStatus(d.status)))

const filteredStatementDisputes = computed(() =>
  openDisputesOnStatement.value
    .filter((d) => !disputeStatusFilter.value || d.status === disputeStatusFilter.value)
    .filter((d) => !disputeLineFilter.value || strOrEmpty(d.line_id) === disputeLineFilter.value)
    .sort((a, b) => strOrEmpty(b.created_at).localeCompare(strOrEmpty(a.created_at))),
)

const disputedLineIds = computed(() => new Set(pendingDisputesOnStatement.value.map((d) => strOrEmpty(d.line_id))))

const lineKindFilter = ref<'all' | 'ar' | 'fund' | 'invoice'>('all')
const onlyDisputedLines = ref(false)

const visibleLines = computed(() =>
  lines.value.filter((l) => {
    if (lineKindFilter.value !== 'all' && l.kind !== lineKindFilter.value) return false
    if (onlyDisputedLines.value && !disputedLineIds.value.has(strOrEmpty(l.id))) return false
    return true
  }),
)

const higherActiveVersion = computed(() => findHigherActiveVersion(loadedRows.value, detail.value))

const showConflictBanner = computed(() => {
  const st = strOrEmpty(detail.value?.status)
  return Boolean(detail.value && (st === 'replaced' || higherActiveVersion.value))
})

const embeddedTrail = computed(() => {
  const d = detail.value
  if (!d) return []
  return [
    { label: 'issued_at（发布时间）', value: d.issued_at ? formatDateTime(strOrEmpty(d.issued_at)) : '—' },
    { label: 'confirm_by（确认截止）', value: d.confirm_by ? formatDateTime(strOrEmpty(d.confirm_by)) : '—' },
    { label: 'reviewer_id（最后确认账号）', value: strOrEmpty(d.reviewer_id) || '—' },
    { label: 'previous_id（上一版）', value: strOrEmpty(d.previous_id) || '—' },
    { label: 'created_at / updated_at', value: `${formatDateTime(strOrEmpty(d.created_at))} / ${formatDateTime(strOrEmpty(d.updated_at))}` },
    { label: '当前 row_version', value: strOrEmpty(d.row_version) },
  ]
})

const publishStats = computed<StatementPublishStats | null>(() => {
  if (!detail.value) return null
  return {
    closing: strOrEmpty(detail.value.closing),
    advance: strOrEmpty(detail.value.advance),
    lineCount: lines.value.length,
    pendingDisputeCount: pendingDisputesOnStatement.value.length,
    equationBalanced: equation.value.balanced,
  }
})

// ---------- 权限驱动按钮（无权限不渲染） ----------
const canCreateStatement = computed(() => session.can('API-06-014'))
const canPublishStatement = computed(() => session.can('API-06-035') && detail.value?.status === 'draft')
const canResolveStatement = computed(() => session.can('API-06-036') && detail.value?.status === 'disputed')
const replaceTailForDetail = computed(() => replaceTailCodeForStatus(detail.value?.status))
const canReplaceStatement = computed(
  () => isReplaceableStatementStatus(detail.value?.status) && Boolean(replaceTailForDetail.value) && session.canResource('fin_statement', strOrEmpty(replaceTailForDetail.value)),
)

function canAcceptDispute(row: FinRow): boolean {
  return row.status === 'open' && session.can('API-06-038')
}

function canResolveDispute(row: FinRow): boolean {
  return row.status === 'processing' && session.can('API-06-039')
}

// ---------- 对话框状态 ----------
const createDialogVisible = ref(false)
const replaceDialogVisible = ref(false)
const actionDialogVisible = ref(false)
const currentSpec = ref<StatementActionSpec | null>(null)
const actionTarget = ref<ActionDialogTarget | null>(null)

const lastReceipt = ref<{ title: string; detail: string; requestId?: string; historyId?: string } | null>(null)

function openPublish() {
  if (!detail.value) return
  currentSpec.value = actionSpecWithTarget('publish', strOrEmpty(detail.value.status))
  actionTarget.value = {
    kind: 'statement',
    id: strOrEmpty(detail.value.id),
    rowVersion: rowVersionOf(detail.value),
    status: strOrEmpty(detail.value.status),
    label: `${strOrEmpty(detail.value.statement_no)} V${strOrEmpty(detail.value.revision)}`,
    closing: strOrEmpty(detail.value.closing),
    revision: detail.value.revision as number | string,
  }
  actionDialogVisible.value = true
}

function openResolve() {
  if (!detail.value) return
  currentSpec.value = actionSpecWithTarget('resolve', strOrEmpty(detail.value.status))
  actionTarget.value = {
    kind: 'statement',
    id: strOrEmpty(detail.value.id),
    rowVersion: rowVersionOf(detail.value),
    status: strOrEmpty(detail.value.status),
    label: `${strOrEmpty(detail.value.statement_no)} V${strOrEmpty(detail.value.revision)}`,
    closing: strOrEmpty(detail.value.closing),
    revision: detail.value.revision as number | string,
  }
  actionDialogVisible.value = true
}

function openDisputeAction(key: S3ActionSpecKey, row: FinRow) {
  const spec = actionSpecWithTarget(key, strOrEmpty(row.status))
  if (!spec) return
  currentSpec.value = spec
  actionTarget.value = {
    kind: 'dispute',
    id: strOrEmpty(row.id),
    rowVersion: rowVersionOf(row),
    status: strOrEmpty(row.status),
    label: `异议 ${strOrEmpty(row.id).slice(0, 8)}… · ${formatMoney(row.amount)}`,
    amount: strOrEmpty(row.amount),
  }
  actionDialogVisible.value = true
}

async function refreshSelectedSilently() {
  if (!selectedId.value) return
  const id = selectedId.value
  const epoch = detailEpoch
  try {
    const row = await getS3Record('fin_statement', id)
    if (epoch === detailEpoch) detail.value = row
  } catch {
    // 已由主详情错误流处理
  }
  await Promise.all([loadList(false), loadStatementChildren(id, detailEpoch)])
  auditReloadKey.value += 1
}

async function onActionDone(receipt: ActionReceipt) {
  const idemInfo = receipt.history_id ? `history_id=${receipt.history_id}` : `row_version=${receipt.row_version}`
  const tips: Record<string, string> = {
    定版发布: '账单已发布（published），客户中心已可查看并可提交异议。',
    解决恢复发布: '全部异议已解决，账单已恢复 published 状态（明细快照未改动）。',
    替代旧版: '旧版已进入 replaced 终态，历史确认与异议凭据保留；新版承担后续客户确认。',
    接办: '异议已接办（processing），处理人已记为当前员工。请先核对原单凭证与银行/核销记录，再点击「答复」填写结论。',
    答复: '本条异议已解决（resolved）。父账单仍为 disputed 时不会自动恢复确认，请核实全部异议均 resolved 后执行「解决对账异议」，或走「替代」生成更正新版。',
  }
  lastReceipt.value = {
    title: `${receipt.actionLabel}成功（${receipt.status}）`,
    detail: tips[receipt.actionLabel] || '业务动作已完成并写入审计。',
    requestId: receipt.requestId,
    historyId: receipt.history_id,
  }
  ElMessage.success(`${receipt.actionLabel}成功（${idemInfo}）`)
  await refreshSelectedSilently()
}

async function onCreated(statementId: string) {
  ElMessage.success(`替代/新建对账单草稿已生成（${statementId.slice(0, 8)}…）`)
  await loadList(true)
  if (statementId) await selectStatement(statementId)
}

function focusLineFromDispute(row: FinRow) {
  const lineId = strOrEmpty(row.line_id)
  highlightLineId.value = lineId
  const target = lines.value.find((l) => strOrEmpty(l.id) === lineId)
  if (target && lineKindFilter.value !== 'all' && target.kind !== lineKindFilter.value) {
    lineKindFilter.value = 'all'
  }
  if (target && onlyDisputedLines.value && !disputedLineIds.value.has(lineId)) {
    onlyDisputedLines.value = false
  }
}

function filterDisputesByLine(lineId: string) {
  disputeLineFilter.value = lineId
  rightTab.value = 'disputes'
}

function lineById(lineId: string): FinRow | undefined {
  return lines.value.find((l) => strOrEmpty(l.id) === lineId)
}

/** 动作按钮与状态判断使用 087 已加载的最新状态与 row_version（未加载完成前回退 062 行，但 reason/decision 绝不用 062 行）。 */
function effectiveDisputeRow(row: FinRow): FinRow {
  const d087 = dispute087Rows.value[strOrEmpty(row.id)]
  return d087 ? { ...row, ...d087 } : row
}

function reasonViewOf(row: FinRow) {
  const id = strOrEmpty(row.id)
  return dispute087FieldView({
    field: 'reason',
    loading: dispute087Loading.value,
    row: dispute087Rows.value[id],
    error: dispute087Errors.value[id],
  })
}

function decisionViewOf(row: FinRow) {
  const id = strOrEmpty(row.id)
  return dispute087FieldView({
    field: 'decision',
    loading: dispute087Loading.value,
    row: dispute087Rows.value[id],
    error: dispute087Errors.value[id],
  })
}

function ownerLabel(row: FinRow): string {
  const oid = strOrEmpty(row.owner_id)
  if (!oid) return '待接办'
  const name = ownerNames.value[oid]
  return name ? `${name}（${oid.slice(0, 8)}…）` : `${oid.slice(0, 8)}…`
}

function rowClassName({ row }: { row: FinRow }): string {
  return strOrEmpty(row.id) === highlightLineId.value ? 'line-highlight-row' : ''
}

async function loadOwnerNames() {
  try {
    const items = await listS3Lookup('org-employee', { limit: 100 })
    const map: Record<string, string> = {}
    for (const it of items) {
      const id = strOrEmpty(it.id)
      const name = strOrEmpty(it.name) || strOrEmpty(it.real_name)
      if (id && name) map[id] = name
    }
    ownerNames.value = map
  } catch {
    ownerNames.value = {}
  }
}

onMounted(async () => {
  void loadOwnerNames()
  const qtab = route.query.tab
  if (qtab === 'disputes' || qtab === 'actions') rightTab.value = qtab
  await loadList(true)

  const qid = typeof route.query.id === 'string' ? route.query.id.trim() : ''
  if (qid && !isUuid(qid)) {
    if (!selectedId.value && loadedRows.value.length) {
      await selectStatement(strOrEmpty(loadedRows.value[0].id), { syncUrl: false })
    }
    await router.replace({ path: '/finance/statements' })
    deepLinkNotice.value = '深链参数 id 不是合法 UUID，已忽略该参数并展示列表首条。'
    return
  }
  if (qid && isUuid(qid)) {
    await selectStatement(qid, { syncUrl: false })
    return
  }
  if (!selectedId.value && loadedRows.value.length) {
    await selectStatement(strOrEmpty(loadedRows.value[0].id), { syncUrl: true })
  }
})
</script>

<template>
  <div class="finance-statements-page" data-testid="finance-statements-page">
    <div class="page-header">
      <div>
        <h2>对账版本与异议办理 <small>UI-06-09</small></h2>
        <p class="subtitle">
          期初—期末对账版本链、冻结明细核对与客户异议处理；严格遵循「先发布新版再替代旧版」，replaced 终态不改写原单凭据。
        </p>
      </div>
      <el-space wrap>
        <el-button :loading="listLoading" data-testid="btn-refresh-list" @click="loadList(false)">刷新列表</el-button>
        <el-button v-if="canCreateStatement" type="primary" data-testid="btn-create-statement" @click="createDialogVisible = true">
          生成对账单
        </el-button>
      </el-space>
    </div>

    <el-alert
      v-if="lastReceipt"
      type="success"
      show-icon
      closable
      style="margin-bottom: 12px"
      data-testid="last-action-receipt"
      @close="lastReceipt = null"
    >
      <template #title>{{ lastReceipt.title }}</template>
      <div>{{ lastReceipt.detail }}</div>
      <div v-if="lastReceipt.historyId || lastReceipt.requestId" class="small muted">
        <span v-if="lastReceipt.historyId">history_id：<code class="mono">{{ lastReceipt.historyId }}</code> </span>
        <span v-if="lastReceipt.requestId">request_id：<code class="mono">{{ lastReceipt.requestId }}</code></span>
      </div>
    </el-alert>

    <!-- 筛选区 -->
    <el-card shadow="never" style="margin-bottom: 12px">
      <div class="filter-row">
        <span class="filter-label">服务端筛选（060）</span>
        <el-select v-model="statusFilter" placeholder="全部状态" clearable style="width: 150px" data-testid="filter-status" @change="loadList(true)">
          <el-option label="草稿 draft" value="draft" />
          <el-option label="已发布 published" value="published" />
          <el-option label="异议中 disputed" value="disputed" />
          <el-option label="已确认 confirmed" value="confirmed" />
          <el-option label="已替代 replaced" value="replaced" />
        </el-select>
        <el-input
          v-model="entityIdFilter"
          placeholder="主体 entity_id（UUID，服务端筛选）"
          clearable
          style="width: 290px"
          data-testid="filter-entity"
          @keyup.enter="loadList(true)"
          @clear="loadList(true)"
        />
        <el-button size="small" data-testid="btn-apply-server-filter" @click="loadList(true)">应用服务端筛选</el-button>
        <el-select v-model="pageSize" style="width: 105px" @change="loadList(true)">
          <el-option label="20 条/页" :value="20" />
          <el-option label="50 条/页" :value="50" />
          <el-option label="100 条/页" :value="100" />
        </el-select>
        <span class="filter-sep">|</span>
        <span class="filter-label warn">仅筛选当前已加载数据</span>
        <el-select v-model="customerFilter" placeholder="客户（加载项内）" clearable filterable style="width: 240px" data-testid="filter-customer-client">
          <el-option v-for="cid in loadedCustomerOptions" :key="cid" :label="`客户 ${cid.slice(0, 8)}…`" :value="cid" />
        </el-select>
        <el-date-picker v-model="periodStartFilter" type="date" value-format="YYYY-MM-DD" placeholder="账期不早于" style="width: 140px" />
        <el-date-picker v-model="periodEndFilter" type="date" value-format="YYYY-MM-DD" placeholder="账期不晚于" style="width: 140px" />
        <el-input v-model="statementNoKw" placeholder="单号关键字（加载项内）" clearable style="width: 170px" />
        <el-checkbox v-model="hideDraft">隐藏草稿（客户端视图）</el-checkbox>
      </div>
      <p v-if="entityFilterError" class="error-text">{{ entityFilterError }}</p>
    </el-card>

    <!-- 初始 403 权限拦截：绝不伪装成空态 -->
    <el-card v-if="listForbidden" shadow="never" data-testid="list-forbidden-card">
      <el-result
        icon="warning"
        title="无对账单列表访问权限（HTTP 403）"
        sub-title="服务端逐对象鉴权拒绝当前账号读取 fin_statement（060）。您可能没有 API-06-060 / fin_statement:list 权限点，或不属于 finance / finance_lead / admin / auditor 等允许角色。这里不是“暂无数据”。"
      >
        <template #extra>
          <FinErrorAlert :error="listError" @clear="listError = null" />
        </template>
      </el-result>
    </el-card>

    <template v-else>
      <FinErrorAlert v-if="listError" :error="listError" title="加载对账单列表失败" @clear="listError = null" @retry="loadList(false)" />

      <div class="statements-grid">
        <!-- 左栏：版本链 -->
        <el-card shadow="never" class="col-left" body-style="padding: 10px">
          <template #header>
            <div class="card-head">
              <strong>版本链（statement_no）</strong>
              <span class="small muted">已加载 {{ loadedRows.length }} 版 / 视图 {{ visibleRows.length }} 版</span>
            </div>
          </template>
          <p v-if="pageNotice" class="small muted">{{ pageNotice }}</p>
          <div v-loading="listLoading" class="version-chain">
            <el-empty v-if="!versionGroups.length && !listLoading" description="当前已加载数据无匹配对账单（可调整服务端筛选或分页）" :image-size="60" />
            <div v-for="g in versionGroups" :key="g.statementNo" class="version-group" :data-testid="`version-group-${g.statementNo}`">
              <div class="group-title mono">{{ g.statementNo }}</div>
              <button
                v-for="row in g.versions"
                :key="String(row.id)"
                type="button"
                class="version-node"
                :class="{
                  active: selectedId === row.id,
                  replaced: row.status === 'replaced',
                }"
                :data-testid="`version-node-${row.id}`"
                @click="selectStatement(String(row.id))"
              >
                <div class="node-line1">
                  <strong>V{{ row.revision }}</strong>
                  <el-tag size="small" :type="statementStatusMeta(row.status).type">{{ statementStatusMeta(row.status).label }}</el-tag>
                  <el-tag v-if="row.status === 'draft'" size="small" type="info" effect="plain">客户不可见</el-tag>
                  <el-tag v-else-if="row.status === 'replaced'" size="small" type="info" effect="plain">被替代历史</el-tag>
                  <el-tag v-else-if="row.status === 'published'" size="small" type="success" effect="plain">可确认</el-tag>
                </div>
                <div class="node-meta small">
                  {{ row.starts_on || '—' }} ~ {{ row.ends_on || '—' }} · {{ row.currency || '' }}
                </div>
                <div class="node-meta small muted mono">row_version={{ row.row_version }} · {{ String(row.closing ?? '—') }}</div>
                <div v-if="row.previous_id" class="node-meta small">
                  <el-button size="small" link type="primary" class="mono" @click.stop="selectStatement(strOrEmpty(row.previous_id))">
                    上一版 previous_id（{{ strOrEmpty(row.previous_id).slice(0, 8) }}…）
                  </el-button>
                </div>
              </button>
            </div>
          </div>
          <div class="pager-bar">
            <el-button size="small" :disabled="!cursorStack.length || listLoading" data-testid="page-prev" @click="goPrevPage">上一页</el-button>
            <el-button size="small" :disabled="!hasMore || listLoading" data-testid="page-next" @click="goNextPage">下一页</el-button>
          </div>
        </el-card>

        <!-- 中栏：期初至期末明细 -->
        <el-card shadow="never" class="col-middle" body-style="padding: 12px">
          <template #header>
            <div class="card-head">
              <strong>期初至期末明细</strong>
              <span v-if="detail" class="small mono muted">{{ detail.statement_no }} · V{{ detail.revision }} · row_version={{ detail.row_version }}</span>
            </div>
          </template>

          <el-alert v-if="deepLinkNotice" type="warning" :closable="true" show-icon :title="deepLinkNotice" style="margin-bottom: 8px" @close="deepLinkNotice = ''" />
          <FinErrorAlert
            v-if="detailError"
            :error="detailError"
            title="读取对账单详情失败（085）"
            @clear="detailError = null"
            @refresh="selectStatement(selectedId)"
          />
          <div v-if="detailLoading" v-loading="true" style="min-height: 160px"></div>
          <el-empty v-else-if="!detail && !detailError" description="请选择左栏版本节点查看详情" :image-size="70" />

          <template v-else-if="detail">
            <el-alert
              v-if="showConflictBanner && detail.status === 'replaced'"
              type="info"
              :closable="false"
              show-icon
              title="本版已被替代（replaced 终态）"
              description="仅供历史追溯与审计：金额与明细快照不可修改，不再作为客户确认基准；历史确认与异议凭据保留在原版上。"
              style="margin-bottom: 10px"
              data-testid="replaced-history-banner"
            />
            <el-alert
              v-if="higherActiveVersion"
              type="warning"
              :closable="false"
              show-icon
              title="旧版 / 更高已发布版本冲突提示"
              style="margin-bottom: 10px"
              data-testid="higher-version-banner"
            >
              <div>
                当前选中 <strong>V{{ detail.revision }}</strong>（{{ statementStatusMeta(detail.status).label }}），同一 statement_no 下已存在更高有效版本
                <strong>V{{ higherActiveVersion.revision }}</strong>（{{ statementStatusMeta(higherActiveVersion.status).label }}）。
                请勿将本版作为客户确认或收款催收基准：客户确认须以最新可确认版本为准；如需更正请对当前有效版本走「替代」流程。
              </div>
              <el-button
                size="small"
                type="primary"
                link
                style="margin-top: 4px"
                data-testid="jump-higher-version"
                @click="selectStatement(strOrEmpty(higherActiveVersion.id))"
              >
                切换查看 V{{ higherActiveVersion.revision }}
              </el-button>
            </el-alert>

            <div class="action-bar">
              <el-button v-if="canPublishStatement" type="primary" data-testid="btn-publish-statement" @click="openPublish">定版</el-button>
              <el-button v-if="canResolveStatement" type="warning" data-testid="btn-resolve-statement" @click="openResolve">解决</el-button>
              <el-button
                v-if="canReplaceStatement"
                type="danger"
                plain
                data-testid="btn-replace-statement"
                @click="replaceDialogVisible = true"
              >
                替代
              </el-button>
              <el-button size="small" :loading="detailLoading" data-testid="btn-refresh-detail" @click="selectStatement(String(detail.id), { syncUrl: false })">
                刷新详情
              </el-button>
            </div>

            <el-descriptions :column="2" border size="small" style="margin-bottom: 10px">
              <el-descriptions-item label="主体 / 客户">
                <span class="mono small">{{ detail.entity_id }}<br />{{ detail.customer_id }}</span>
              </el-descriptions-item>
              <el-descriptions-item label="对账期间 / 币种">{{ detail.starts_on }} ~ {{ detail.ends_on }}（{{ detail.currency }}）</el-descriptions-item>
              <el-descriptions-item label="合同 contract_id">{{ detail.contract_id || '跨合同汇总（未指定单合同）' }}</el-descriptions-item>
              <el-descriptions-item label="状态 / 版本">
                <el-tag size="small" :type="statementStatusMeta(detail.status).type">{{ statementStatusMeta(detail.status).label }}</el-tag>
                <span class="ml-6">V{{ detail.revision }}（row_version={{ detail.row_version }}）</span>
              </el-descriptions-item>
              <el-descriptions-item label="issued_at / confirm_by">
                <span class="small">{{ detail.issued_at ? formatDateTime(strOrEmpty(detail.issued_at)) : '—' }}<br />{{ detail.confirm_by ? formatDateTime(strOrEmpty(detail.confirm_by)) : '—' }}</span>
              </el-descriptions-item>
              <el-descriptions-item label="previous_id">
                <el-button v-if="detail.previous_id" size="small" link type="primary" class="mono" data-testid="link-previous-id" @click="selectStatement(strOrEmpty(detail.previous_id))">
                  {{ detail.previous_id }}
                </el-button>
                <span v-else>—</span>
              </el-descriptions-item>
            </el-descriptions>

            <!-- 账务等式与并行指标 -->
            <div class="equation-box" :class="{ unbalanced: equation.ready && !equation.balanced }" data-testid="statement-equation-box">
              <div class="equation-line mono">
                期初未收 {{ formatMoney(detail.opening) }} + 本期新增 {{ formatMoney(detail.accrued) }} + 调整 {{ formatMoney(detail.adjusted) }} − 净核销 {{ formatMoney(detail.allocated) }}
                = 期末未收 <strong>{{ formatMoney(detail.closing) }}</strong>
              </div>
              <div class="small" :style="{ color: equation.ready && equation.balanced ? 'var(--el-color-success)' : equation.ready ? 'var(--el-color-danger)' : 'var(--el-text-color-secondary)' }">
                {{
                  equation.ready
                    ? equation.balanced
                      ? '✓ 等式平衡（closing = opening + accrued + adjusted − allocated）'
                      : `等式不平：期望 closing ${equation.expectedClosing}，差额 ${equation.diff}，服务端定版也会拒绝`
                    : '等式数据尚未完整加载'
                }}
              </div>
            </div>

            <div class="metric-grid">
              <div class="metric-card">
                <div class="metric-title">预收余额（并行指标，不混入未收）</div>
                <div class="metric-value" data-testid="metric-advance">{{ formatMoney(detail.advance) }}</div>
              </div>
              <div class="metric-card">
                <div class="metric-title">期末未收（其中逾期为子集，不重复相加）</div>
                <div class="metric-value" data-testid="metric-closing">{{ formatMoney(detail.closing) }}</div>
                <div class="small muted">其中逾期 overdue：{{ formatMoney(detail.overdue) }}</div>
              </div>
              <div class="metric-card">
                <div class="metric-title">争议金额（本版未结异议合计）</div>
                <div class="metric-value warn-text" data-testid="metric-disputed-amount">
                  {{ sumPendingDisputeAmount(pendingDisputesOnStatement) }}
                </div>
                <div class="small muted">open / processing 共 {{ pendingDisputesOnStatement.length }} 条</div>
              </div>
            </div>

            <!-- 明细过滤 tabs：ar / fund / invoice -->
            <div class="line-toolbar">
              <el-radio-group v-model="lineKindFilter" size="small" data-testid="line-kind-tabs">
                <el-radio-button value="all">全部（{{ lines.length }}）</el-radio-button>
                <el-radio-button value="ar">应收明细 ar（{{ lines.filter((l) => l.kind === 'ar').length }}）</el-radio-button>
                <el-radio-button value="fund">资金明细 fund（{{ lines.filter((l) => l.kind === 'fund').length }}）</el-radio-button>
                <el-radio-button value="invoice">发票明细 invoice（{{ lines.filter((l) => l.kind === 'invoice').length }}）</el-radio-button>
              </el-radio-group>
              <el-checkbox v-model="onlyDisputedLines" data-testid="only-disputed-lines">仅看异议行</el-checkbox>
            </div>
            <p class="small muted">
              明细读取自 fin_statement_line 冻结快照记录（061/086 契约列）；fund 正向核销为负、反核销为正，与原单后续变动隔离。点击争议标记可在右栏过滤对应异议。
            </p>
            <p v-if="linesTruncated" class="small warn-text">明细行数超过 500 行上限，当前仅加载前 500 行用于展示与归属判断。</p>
            <FinErrorAlert v-if="linesError" :error="linesError" title="读取明细行失败（061/086）" @clear="linesError = null" />

            <el-table v-loading="linesLoading" :data="visibleLines" size="small" border :row-class-name="rowClassName" data-testid="statement-lines-table">
              <el-table-column label="序号" width="70">
                <template #default="{ row }">{{ row.seq ?? '—' }}</template>
              </el-table-column>
              <el-table-column label="类别" width="100">
                <template #default="{ row }">{{ statementLineKindLabel(row.kind) }}</template>
              </el-table-column>
              <el-table-column label="来源单号 source_no" min-width="150">
                <template #default="{ row }">
                  <span class="mono small">{{ row.source_no || '—' }}</span>
                </template>
              </el-table-column>
              <el-table-column label="冻结金额" width="130" align="right">
                <template #default="{ row }"><span class="mono">{{ formatMoney(row.amount) }}</span></template>
              </el-table-column>
              <el-table-column label="争议状态 / 操作" min-width="150">
                <template #default="{ row }">
                  <el-button
                    v-if="disputedLineIds.has(String(row.id))"
                    size="small"
                    type="warning"
                    link
                    :data-testid="`line-dispute-badge-${row.id}`"
                    @click="filterDisputesByLine(String(row.id))"
                  >
                    异议中 · 查看异议
                  </el-button>
                  <el-button v-else size="small" link type="primary" @click="filterDisputesByLine(String(row.id))">本行异议</el-button>
                </template>
              </el-table-column>
              <template #empty>暂无符合当前过滤条件的明细行</template>
            </el-table>
          </template>
        </el-card>

        <!-- 右栏：双页签（异议处理 / 操作凭据与审计） -->
        <el-card shadow="never" class="col-right" body-style="padding: 10px">
          <el-tabs v-model="rightTab" data-testid="right-panel-tabs">
            <el-tab-pane label="异议处理" name="disputes" />
            <el-tab-pane label="操作凭据与审计" name="actions" />
          </el-tabs>

          <!-- 页签 1：异议处理 -->
          <div v-show="rightTab === 'disputes'" data-testid="tab-disputes">
            <template v-if="detail">
              <div class="dispute-filter-bar">
                <el-select v-model="disputeStatusFilter" size="small" placeholder="全部异议状态（视图）" clearable style="width: 165px" data-testid="dispute-status-filter">
                  <el-option label="待处理 open" value="open" />
                  <el-option label="处理中 processing" value="processing" />
                  <el-option label="已解决 resolved" value="resolved" />
                </el-select>
                <el-button v-if="disputeLineFilter" size="small" link type="warning" data-testid="clear-line-filter" @click="disputeLineFilter = ''">
                  已限单明细行，点击清除
                </el-button>
              </div>
              <p class="small muted">
                说明：062 查询参数不含 statement_id，本列表按本版明细行 line_id 归集（仅筛选当前已加载数据，最多 500 条）；异议原因与处理结论直接读取自 087 详情接口，按服务端字段权限展示全文、掩码值或权限省略，掩码值不冒充原文，不借用审计日志拼凑文案。
              </p>
              <FinErrorAlert v-if="disputesError" :error="disputesError" title="读取异议失败（062/087）" @clear="disputesError = null" />
              <div v-loading="disputesLoading">
                <el-empty v-if="!filteredStatementDisputes.length && !disputesLoading" description="本版当前无匹配异议记录" :image-size="55" />
                <el-card
                  v-for="d in filteredStatementDisputes"
                  :key="String(d.id)"
                  shadow="never"
                  class="dispute-card"
                  :class="{ resolved: d.status === 'resolved' }"
                  :data-testid="`dispute-card-${d.id}`"
                >
                  <div class="dispute-head">
                    <el-tag size="small" :type="disputeStatusMeta(effectiveDisputeRow(d).status).type">{{ disputeStatusMeta(effectiveDisputeRow(d).status).label }}（{{ effectiveDisputeRow(d).status }}）</el-tag>
                    <strong class="mono">{{ formatMoney(d.amount) }}</strong>
                  </div>
                  <div class="small" style="margin-top: 6px">
                    <span class="muted">关联明细：</span>
                    <template v-if="lineById(strOrEmpty(d.line_id))">
                      <span class="mono">{{ lineById(strOrEmpty(d.line_id))?.source_no }}</span>（{{ statementLineKindLabel(lineById(strOrEmpty(d.line_id))?.kind) }}）
                    </template>
                    <span v-else class="mono">line_id {{ strOrEmpty(d.line_id).slice(0, 8) }}…</span>
                    <el-button size="small" link type="primary" :data-testid="`locate-line-${d.id}`" @click="focusLineFromDispute(d)">定位</el-button>
                  </div>
                  <div class="small"><span class="muted">处理人：</span>{{ ownerLabel(d) }}</div>
                  <div class="small"><span class="muted">申请人：</span><span class="mono">{{ strOrEmpty(d.applicant_id).slice(0, 8) || '—' }}…</span> · 提出于 {{ formatDateTime(strOrEmpty(d.created_at)) }}</div>

                  <div class="dispute-text">
                    <div
                      class="dispute-field-line"
                      :data-testid="`dispute-reason-${d.id}`"
                      :data-field-mode="reasonViewOf(d).mode"
                    >
                      <span class="muted">异议原因 reason：</span>
                      <el-tag size="small" :type="reasonViewOf(d).tagType" style="margin-right: 4px">{{ reasonViewOf(d).tagText }}</el-tag>
                      <span :class="{ 'muted': !reasonViewOf(d).isOriginal }" :data-is-original="reasonViewOf(d).isOriginal">{{ reasonViewOf(d).text }}</span>
                    </div>
                    <div
                      class="dispute-field-line"
                      style="margin-top: 4px"
                      :data-testid="`dispute-decision-${d.id}`"
                      :data-field-mode="decisionViewOf(d).mode"
                    >
                      <span class="muted">处理结论 decision：</span>
                      <el-tag size="small" :type="decisionViewOf(d).tagType" style="margin-right: 4px">{{ decisionViewOf(d).tagText }}</el-tag>
                      <span :class="{ 'muted': !decisionViewOf(d).isOriginal }" :data-is-original="decisionViewOf(d).isOriginal">{{ decisionViewOf(d).text }}</span>
                    </div>
                    <div v-if="effectiveDisputeRow(d).resolved_at" class="small muted" style="margin-top: 2px">解决时间：{{ formatDateTime(strOrEmpty(effectiveDisputeRow(d).resolved_at)) }}</div>
                    <div class="small muted mono" style="margin-top: 2px">dispute id={{ d.id }} · row_version={{ effectiveDisputeRow(d).row_version }}</div>
                  </div>

                  <div class="dispute-actions">
                    <el-button
                      v-if="canAcceptDispute(effectiveDisputeRow(d))"
                      size="small"
                      type="primary"
                      plain
                      :data-testid="`btn-accept-dispute-${d.id}`"
                      @click="openDisputeAction('disputeAccept', effectiveDisputeRow(d))"
                    >
                      接办
                    </el-button>
                    <el-button
                      v-if="canResolveDispute(effectiveDisputeRow(d))"
                      size="small"
                      type="success"
                      plain
                      :data-testid="`btn-resolve-dispute-${d.id}`"
                      @click="openDisputeAction('disputeResolve', effectiveDisputeRow(d))"
                    >
                      答复
                    </el-button>
                  </div>
                </el-card>
              </div>
            </template>
            <el-empty v-else description="请先在左栏选择对账单版本" :image-size="60" />
          </div>

          <!-- 页签 2：操作凭据与审计（无线下回签、无附件下载入口） -->
          <div v-show="rightTab === 'actions'" data-testid="tab-actions">
            <template v-if="detail">
              <h4 class="section-sub-title">操作凭据时间线（API-06-063 fin_statement_action）</h4>
              <p class="small muted">记录服务端每次受控状态流转凭据（publish / resolve / confirm / replace），按 acted_at 倒序展示；不加载附件预览，也不提供线下回签入口。</p>
              <FinErrorAlert v-if="actionsError" :error="actionsError" title="读取操作凭据失败（063/088）" @clear="actionsError = null" />
              <div v-loading="actionsLoading">
                <el-empty v-if="!actionRows.length && !actionsLoading" description="草稿尚未产生定版/流转凭据；定版或流转后将在此展示" :image-size="55" />
                <el-timeline v-else style="padding-left: 4px">
                  <el-timeline-item
                    v-for="a in actionRows"
                    :key="String(a.id)"
                    :timestamp="formatDateTime(strOrEmpty(a.acted_at))"
                    placement="top"
                    :type="a.action === 'replace' ? 'danger' : a.action === 'publish' ? 'success' : 'primary'"
                    :data-testid="`statement-action-item-${a.id}`"
                  >
                    <div>
                      <el-tag size="small" :type="a.action === 'replace' ? 'danger' : a.action === 'publish' ? 'success' : 'primary'">
                        {{ statementActionLabel(a.action) }}（{{ a.action }}）
                      </el-tag>
                    </div>
                    <div class="small" style="margin-top: 4px">操作账号：<span class="mono">{{ a.actor_id }}</span></div>
                    <div v-if="a.recipient" class="small">接收方：{{ a.recipient }}</div>
                    <div class="small muted">凭据 ID：<span class="mono">{{ a.id }}</span> · row_version={{ a.row_version }}</div>
                  </el-timeline-item>
                </el-timeline>
              </div>

              <el-divider />
              <h4 class="section-sub-title">sys_audit 审计留痕</h4>
              <AuditTrailPanel
                :key="`${selectedId}:${auditReloadKey}`"
                object-type="fin_statement"
                :object-id="selectedId"
                :embedded-trail="embeddedTrail"
              />
            </template>
            <el-empty v-else description="请选择对账单版本后查看审计" :image-size="60" />
          </div>
        </el-card>
      </div>
    </template>

    <StatementCreateDialog v-model="createDialogVisible" @created="onCreated" />
    <StatementActionDialog
      v-model="actionDialogVisible"
      :spec="currentSpec"
      :target="actionTarget"
      :statement-stats="publishStats"
      @done="onActionDone"
      @refresh="refreshSelectedSilently"
    />
    <StatementReplaceDialog
      v-model="replaceDialogVisible"
      :old-statement="detail"
      @changed="loadList(false)"
      @select="(id) => selectStatement(id)"
    />
  </div>
</template>

<style scoped>
.finance-statements-page {
  padding: 4px 2px 20px;
}
.page-header {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 12px;
  flex-wrap: wrap;
  margin-bottom: 12px;
}
h2 {
  margin: 0 0 4px;
  font-size: 20px;
}
h2 small {
  font-size: 13px;
  font-weight: 400;
  color: var(--el-text-color-secondary);
}
.subtitle {
  margin: 0;
  font-size: 13px;
  color: var(--el-text-color-secondary);
}
.filter-row {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.filter-label {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  white-space: nowrap;
}
.filter-label.warn {
  color: var(--el-color-warning);
  font-weight: 600;
}
.filter-sep {
  color: var(--el-border-color);
  margin: 0 4px;
}
.error-text {
  color: var(--el-color-danger);
  font-size: 12px;
  margin: 8px 0 0;
}
.statements-grid {
  display: grid;
  grid-template-columns: 290px minmax(0, 1fr) 430px;
  gap: 12px;
  align-items: start;
}
@media (max-width: 1680px) {
  .statements-grid {
    grid-template-columns: 260px minmax(0, 1fr) 390px;
  }
}
@media (max-width: 1260px) {
  .statements-grid {
    grid-template-columns: 1fr;
  }
}
.card-head {
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.small {
  font-size: 12px;
}
.muted {
  color: var(--el-text-color-secondary);
}
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}
.ml-6 {
  margin-left: 6px;
}
.version-chain {
  max-height: 75vh;
  overflow-y: auto;
}
.version-group {
  margin-bottom: 10px;
}
.group-title {
  font-size: 12px;
  font-weight: 600;
  padding: 4px 2px;
  color: var(--el-text-color-primary);
  word-break: break-all;
}
.version-node {
  width: 100%;
  text-align: left;
  border: 1px solid var(--el-border-color-lighter);
  background: var(--el-bg-color);
  border-radius: 6px;
  padding: 8px;
  margin-bottom: 6px;
  cursor: pointer;
  transition: border-color 0.15s, background-color 0.15s;
}
.version-node:hover {
  border-color: var(--el-color-primary-light-5);
}
.version-node.active {
  border-color: var(--el-color-primary);
  background: var(--el-color-primary-light-9);
}
.version-node.replaced {
  background: var(--el-fill-color-light);
  color: var(--el-text-color-secondary);
}
.node-line1 {
  display: flex;
  align-items: center;
  gap: 4px;
  flex-wrap: wrap;
}
.node-meta {
  margin-top: 4px;
}
.prev-link {
  margin: 2px 0 8px;
}
.pager-bar {
  display: flex;
  justify-content: space-between;
  border-top: 1px solid var(--el-border-color-lighter);
  padding-top: 8px;
  margin-top: 8px;
}
.action-bar {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  margin-bottom: 10px;
}
.equation-box {
  background: var(--el-fill-color-light);
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 6px;
  padding: 10px;
  margin-bottom: 10px;
}
.equation-box.unbalanced {
  border-color: var(--el-color-danger);
  background: var(--el-color-danger-light-9);
}
.equation-line {
  font-size: 13px;
  margin-bottom: 4px;
  word-break: break-all;
}
.metric-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 8px;
  margin-bottom: 12px;
}
@media (max-width: 900px) {
  .metric-grid {
    grid-template-columns: 1fr;
  }
}
.metric-card {
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 6px;
  padding: 8px;
}
.metric-title {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.metric-value {
  font-size: 18px;
  font-weight: 700;
  margin: 4px 0;
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}
.warn-text {
  color: var(--el-color-warning-dark-2, #b88230);
}
.line-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
}
:deep(.line-highlight-row) {
  background-color: var(--el-color-warning-light-8) !important;
}
.dispute-filter-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  flex-wrap: wrap;
}
.dispute-card {
  margin-bottom: 8px;
  border-color: var(--el-color-warning-light-5);
}
.dispute-card.resolved {
  border-color: var(--el-border-color-lighter);
  opacity: 0.9;
}
.dispute-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
}
.dispute-text {
  background: var(--el-fill-color-light);
  border-radius: 4px;
  padding: 6px 8px;
  margin-top: 6px;
  font-size: 12px;
  word-break: break-word;
}
.dispute-actions {
  display: flex;
  justify-content: flex-end;
  gap: 6px;
  margin-top: 8px;
}
.section-sub-title {
  margin: 4px 0 6px;
  font-size: 14px;
}
</style>
