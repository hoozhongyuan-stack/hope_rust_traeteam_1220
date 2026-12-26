<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { formatMoney } from '@/lib/decimal'
import { formatDateTime } from '@/lib/time'
import { minorToMoney, parseMinor, strOrEmpty } from '@/lib/financeRules'
import { useSessionStore } from '@/stores/session'
import { hasPermission, hasResourceAction } from '@/lib/permissions'
import PageHeader from '@/components/PageHeader.vue'
import FinErrorAlert from '@/components/finance/FinErrorAlert.vue'
import S2StatusTag from '@/components/finance/s2/S2StatusTag.vue'
import S2ActionDialog from '@/components/finance/s2/S2ActionDialog.vue'
import InvoiceRegisterDialog from '@/components/finance/s2/InvoiceRegisterDialog.vue'
import AuditTrailPanel from '@/components/finance/s2/AuditTrailPanel.vue'
import {
  actionBillRequest,
  findS2Records,
  getS2Record,
  listS2Page,
  voidInvoice,
  type SmActionBody,
} from '@/lib/apiFinanceS2'
import {
  billRequestActionsFor,
  buildOriginalComparison,
  canRegisterInvoice,
  canVoidInvoice,
  finInvoiceKindLabel,
  finS2StatusLabel,
  type SmActionSpec,
} from '@/lib/financeS2Rules'
import type { FinRow } from '@/lib/apiFinance'

const session = useSessionStore()
const can = (resource: string, action: string) => hasResourceAction(session.me, resource, action)

const activeTab = ref('apply')
const statusFilter = ref('')
const entityIdFilter = ref('')
const customerIdFilter = ref('')

const canListRequests = computed(() => can('fin_bill_request', 'list') || hasPermission(session.me, 'API-06-056'))
const canListInvoices = computed(() => can('fin_invoice', 'list') || hasPermission(session.me, 'API-06-058'))
const canListInvoiceLines = computed(() => can('fin_invoice_line', 'list') || hasPermission(session.me, 'API-06-059'))
const canListItems = computed(() => can('fin_bill_item', 'list') || hasPermission(session.me, 'API-06-057'))

const rows = ref<FinRow[]>([])
const pageInfo = ref({ has_more: false, next_cursor: null as string | null, limit: 10 })
const cursorStack = ref<string[]>([])
const currentCursor = ref<string | null>(null)
const loading = ref(false)
const listError = ref<unknown | null>(null)
const listNotice = ref('')

const displayRows = computed(() => {
  if (activeTab.value !== 'issuing') return rows.value
  return rows.value.filter((r) => ['ready', 'issued', 'delivered'].includes(String(r.status)))
})

async function loadList() {
  if (!canListRequests.value) return
  loading.value = true
  listError.value = null
  try {
    let serverStatus = statusFilter.value
    if (activeTab.value === 'issuing' && serverStatus === 'pending') serverStatus = 'ready'
    const res = await listS2Page('fin_bill_request', {
      limit: pageInfo.value.limit,
      cursor: currentCursor.value,
      hydrateDetails: true,
      filters: {
        ...(serverStatus ? { status: serverStatus } : {}),
        ...(entityIdFilter.value.trim() ? { entity_id: entityIdFilter.value.trim() } : {}),
        ...(customerIdFilter.value.trim() ? { customer_id: customerIdFilter.value.trim() } : {}),
      },
    })
    rows.value = res.items
    pageInfo.value = res.page
    listNotice.value = ''
  } catch (err) {
    rows.value = []
    listError.value = err
    if (err && typeof err === 'object' && (err as { status?: number }).status === 400) {
      currentCursor.value = null
      cursorStack.value = []
      listNotice.value = '游标失效（400），已自动回到第一页。'
      loading.value = false
      await loadList()
      return
    }
  } finally {
    loading.value = false
  }
}

function applyFilters() {
  cursorStack.value = []
  currentCursor.value = null
  void loadList()
}

function switchTab(tab: string | number | boolean) {
  activeTab.value = String(tab)
  statusFilter.value = activeTab.value === 'issuing' ? 'ready' : ''
  applyFilters()
}

function nextPage() {
  if (!pageInfo.value.has_more || !pageInfo.value.next_cursor) return
  cursorStack.value.push(currentCursor.value || '')
  currentCursor.value = pageInfo.value.next_cursor
  void loadList()
}

function prevPage() {
  if (!cursorStack.value.length) return
  currentCursor.value = cursorStack.value.pop() || null
  void loadList()
}

// ---- 详情与作业数据 ----

const drawerOpen = ref(false)
const detailLoading = ref(false)
const detail = ref<FinRow | null>(null)
const detailError = ref<unknown | null>(null)
const items = ref<FinRow[]>([])
const itemsError = ref<unknown | null>(null)
const invoices = ref<FinRow[]>([])
const invoicesError = ref<unknown | null>(null)
const allInvoiceLines = ref<Array<FinRow & { invoice_kind: string }>>([])
const selectedOriginalId = ref('')

interface RestoreNotice {
  redInvoiceNo: string
  redId: string
  originalNo: string
  beforeStatus: string
  afterStatus: string
  beforeRv: number | string
  afterRv: number | string
}
const restoreNotice = ref<RestoreNotice | null>(null)
const auditTick = ref(0)

const positiveInvoices = computed(() => invoices.value.filter((i) => i.kind === 'positive'))
const redInvoices = computed(() => invoices.value.filter((i) => i.kind === 'red'))

const selectedOriginal = computed(
  () => invoices.value.find((i) => String(i.id) === selectedOriginalId.value && i.kind === 'positive') || null,
)

const effectiveRedLinesForSelected = computed(() => {
  if (!selectedOriginal.value) return []
  // 仅保留与原票明细 item_id 相符的非作废红票行（item_id 必须在原票明细集合内）
  const origItemIds = new Set(
    allInvoiceLines.value
      .filter((l) => String(l.invoice_id) === String(selectedOriginal.value!.id))
      .map((l) => String(l.item_id)),
  )
  const nonVoidRedIds = new Set(redInvoices.value.filter((r) => r.status !== 'void').map((r) => String(r.id)))
  return allInvoiceLines.value.filter(
    (l) => nonVoidRedIds.has(String(l.invoice_id)) && origItemIds.has(String(l.item_id)),
  )
})

const originalLinesForSelected = computed(() =>
  selectedOriginal.value
    ? allInvoiceLines.value.filter((l) => String(l.invoice_id) === String(selectedOriginal.value!.id))
    : [],
)

const comparisonRows = computed(() =>
  selectedOriginal.value
    ? buildOriginalComparison(
        originalLinesForSelected.value.map((l) => ({
          item_id: String(l.item_id),
          description: String(l.description || ''),
          net: String(l.net ?? '0'),
          tax: String(l.tax ?? '0'),
          gross: String(l.gross ?? '0'),
        })),
        effectiveRedLinesForSelected.value.map((l) => ({
          item_id: String(l.item_id),
          net: String(l.net ?? '0'),
          tax: String(l.tax ?? '0'),
          gross: String(l.gross ?? '0'),
        })),
      )
    : [],
)

/** 每个申请明细已开具有效正票（kind=positive 且 status≠void）gross 合计（BigInt 分）。 */
function issuedPositiveGrossForItem(itemId: string): bigint {
  const positiveIds = new Set(positiveInvoices.value.filter((i) => i.status !== 'void').map((i) => String(i.id)))
  let sum = 0n
  for (const l of allInvoiceLines.value) {
    if (String(l.item_id) !== itemId || !positiveIds.has(String(l.invoice_id))) continue
    const g = parseMinor(String(l.gross ?? '0'))
    if (g !== null) sum += g
  }
  return sum
}

const totalPositiveIssuedGross = computed(() => {
  let sum = 0n
  for (const it of items.value) sum += issuedPositiveGrossForItem(String(it.id))
  return minorToMoney(sum)
})

const unissuedRemainText = computed(() => {
  const target = parseMinor(String(detail.value?.amount ?? '0')) ?? 0n
  const done = parseMinor(totalPositiveIssuedGross.value) ?? 0n
  return minorToMoney(target > done ? target - done : 0n)
})

async function loadSubData(requestId: string) {
  items.value = []
  itemsError.value = null
  invoices.value = []
  invoicesError.value = null
  allInvoiceLines.value = []

  if (canListItems.value) {
    try {
      items.value = (await findS2Records('fin_bill_item', { request_id: requestId }, { hydrateDetails: true, maxItems: 200 })).items
    } catch (err) {
      itemsError.value = err
    }
  }

  if (canListInvoices.value) {
    try {
      invoices.value = (await findS2Records('fin_invoice', { request_id: requestId }, { hydrateDetails: true, maxItems: 200 })).items
    } catch (err) {
      invoicesError.value = err
    }
  }

  if (canListInvoiceLines.value && invoices.value.length) {
    const results = await Promise.all(
      invoices.value.map(async (inv) => {
        try {
          const r = await findS2Records('fin_invoice_line', { invoice_id: String(inv.id) }, { hydrateDetails: true, maxItems: 200 })
          return r.items.map((l) => ({ ...l, invoice_id: String(inv.id), invoice_kind: String(inv.kind || '') }))
        } catch {
          return []
        }
      }),
    )
    allInvoiceLines.value = results.flat()
  }
}

async function loadDetail(id: string) {
  detailLoading.value = true
  detailError.value = null
  try {
    const d = await getS2Record('fin_bill_request', id)
    detail.value = d
    await loadSubData(id)
  } catch (err) {
    detail.value = null
    detailError.value = err
  } finally {
    detailLoading.value = false
  }
}

async function openDetail(row: FinRow, keepSelection = false) {
  drawerOpen.value = true
  const prevSelected = selectedOriginalId.value
  await loadDetail(strOrEmpty(row.id))
  if (!keepSelection || !invoices.value.some((i) => String(i.id) === prevSelected)) {
    selectedOriginalId.value = String(positiveInvoices.value[0]?.id || '')
  } else {
    selectedOriginalId.value = prevSelected
  }
}

async function refreshDetail(keepSelection = true) {
  if (!detail.value?.id) return
  const prevSelected = selectedOriginalId.value
  await loadDetail(String(detail.value.id))
  if (keepSelection && invoices.value.some((i) => String(i.id) === prevSelected)) {
    selectedOriginalId.value = prevSelected
  } else {
    selectedOriginalId.value = String(positiveInvoices.value[0]?.id || '')
  }
  await loadList()
}

const detailActions = computed(() =>
  detail.value ? billRequestActionsFor(String(detail.value.status), can) : [],
)

function quickRequestActions(row: FinRow): SmActionSpec[] {
  const list = billRequestActionsFor(String(row.status), can)
  return list.filter((s) => ['sm0617-1-a01', 'sm0617-1-a04', 'sm0617-1-a02', 'sm0617-1-a03'].includes(s.code))
}

// ---- 状态机动作弹窗（申请级） ----

const smDialogOpen = ref(false)
const currentSpec = ref<SmActionSpec | null>(null)
const smTargetRequest = ref<FinRow | null>(null)

function openRequestAction(row: FinRow, spec: SmActionSpec) {
  smTargetRequest.value = row
  currentSpec.value = spec
  smDialogOpen.value = true
}

function submitRequestAction(body: SmActionBody, key: string) {
  if (!smTargetRequest.value || !currentSpec.value) return Promise.reject(new Error('缺少申请单'))
  return actionBillRequest(
    String(smTargetRequest.value.id),
    currentSpec.value.code,
    body,
    Number(smTargetRequest.value.row_version),
    key,
  )
}

async function onRequestActionDone() {
  ElMessage.success('申请动作执行成功，已刷新列表与状态')
  if (drawerOpen.value && detail.value && String(detail.value.id) === String(smTargetRequest.value?.id)) {
    auditTick.value += 1
    await refreshDetail()
  } else {
    await loadList()
  }
}

// ---- 登记正票 / 红冲弹窗 ----

const regDialogOpen = ref(false)
const regMode = ref<'positive' | 'red'>('positive')
const regOriginalInvoice = ref<FinRow | null>(null)
const regOriginalLines = ref<FinRow[]>([])

function openPositiveRegister() {
  if (!detail.value) return
  regMode.value = 'positive'
  regOriginalInvoice.value = null
  regOriginalLines.value = []
  regDialogOpen.value = true
}

function openRedFlush(originalInv?: FinRow) {
  const target = originalInv || selectedOriginal.value
  if (!target || !detail.value) {
    ElMessage.warning('请先选择一张有效正票作为红冲原票')
    return
  }
  selectedOriginalId.value = String(target.id)
  regMode.value = 'red'
  regOriginalInvoice.value = target
  regOriginalLines.value = originalLinesForSelected.value.length
    ? originalLinesForSelected.value
    : allInvoiceLines.value.filter((l) => String(l.invoice_id) === String(target.id))
  regDialogOpen.value = true
}

async function onInvoiceRegistered() {
  ElMessage.success(regMode.value === 'red' ? '红票登记成功，原票红冲占用与状态已联动更新' : '正票登记成功')
  auditTick.value += 1
  await refreshDetail(true)
}

// ---- 作废票据（含红票作废恢复原票） ----

const voidDialogOpen = ref(false)
const voidSubmitting = ref(false)
const voidError = ref<unknown | null>(null)
const voidReason = ref('')
const voidTarget = ref<FinRow | null>(null)
const voidOriginalBefore = ref<FinRow | null>(null)

function selectOriginal(inv: FinRow) {
  selectedOriginalId.value = String(inv.id)
}

function openVoidDialog(inv: FinRow) {
  voidTarget.value = inv
  voidReason.value = ''
  voidError.value = null
  if (inv.kind === 'red') {
    // 红票作废时关联当前选中的原票用于展示前后对照；仅在该原票明细与红票匹配时记录
    voidOriginalBefore.value = selectedOriginal.value ? { ...selectedOriginal.value } : null
  } else {
    voidOriginalBefore.value = null
  }
  voidDialogOpen.value = true
}

async function submitVoidInvoice() {
  if (!voidTarget.value || !voidReason.value.trim()) {
    ElMessage.warning('请填写作废原因 reason（服务端必填）')
    return
  }
  voidSubmitting.value = true
  voidError.value = null
  const target = { ...voidTarget.value }
  const origBefore = voidOriginalBefore.value ? { ...voidOriginalBefore.value } : null
  try {
    await voidInvoice(String(target.id), { reason: voidReason.value.trim() }, Number(target.row_version))
    voidDialogOpen.value = false
    if (origBefore && target.kind === 'red') {
      try {
        const origAfter = await getS2Record('fin_invoice', String(origBefore.id))
        restoreNotice.value = {
          redInvoiceNo: String(target.invoice_no || target.id),
          redId: String(target.id),
          originalNo: String(origBefore.invoice_no || origBefore.id),
          beforeStatus: String(origBefore.status),
          afterStatus: String(origAfter.status),
          beforeRv: origBefore.row_version as number | string,
          afterRv: origAfter.row_version as number | string,
        }
      } catch {
        restoreNotice.value = null
      }
    }
    ElMessage.success('票据已作废（status → void），审计留痕已追加')
    auditTick.value += 1
    await refreshDetail(true)
  } catch (err) {
    voidError.value = err
  } finally {
    voidSubmitting.value = false
  }
}

const embeddedTrail = computed(() => {
  const d = detail.value
  if (!d) return []
  return [
    { label: '申请状态', value: `${finS2StatusLabel('bill_request', d.status)}（${strOrEmpty(d.status)}）` },
    { label: '批准审批单号（approval_id）', value: strOrEmpty(d.approval_id) || '（尚未批准消费）' },
    { label: '申请人员（applicant_id）', value: strOrEmpty(d.applicant_id) },
    { label: '当前版本（row_version）', value: strOrEmpty(d.row_version) },
    { label: '创建时间', value: formatDateTime(d.created_at == null ? null : String(d.created_at)) },
    { label: '更新时间', value: formatDateTime(d.updated_at == null ? null : String(d.updated_at)) },
  ]
})

onMounted(() => {
  void loadList()
})
</script>

<template>
  <div class="fin-page" data-testid="page-UI-06-08">
    <PageHeader
      title="开票管理"
      ui-code="UI-06-08"
      description="开票申请池审批、正票开具、红冲与原票占用恢复、确认开齐与交付；审批单号逐动作绑定（REQ-06，API-06-013/032/033/034）"
    />

    <el-alert
      v-if="!canListRequests"
      type="warning"
      :closable="false"
      show-icon
      title="当前账号无开票申请列表权限（fin_bill_request:list，API-06-056）"
      description="请以出纳/财务角色登录（服务端逐对象鉴权）。"
      data-testid="invoice-no-permission-alert"
    />

    <template v-else>
      <el-tabs v-model="activeTab" class="mb12" data-testid="invoice-main-tabs" @tab-change="switchTab">
        <el-tab-pane label="申请与审批池（客户申请）" name="apply" />
        <el-tab-pane label="开具、红冲与交付作业" name="issuing" />
      </el-tabs>

      <el-alert
        v-if="activeTab === 'apply'"
        type="info"
        :closable="false"
        show-icon
        class="mb12"
        title="申请来源说明（TBD-82 A）"
        description="开票申请由客户在客户中心提交（API-06-012，自动占用预留额度 reserved）；员工端不提供代客开票创建入口。本页用于审核（a01 批准 / a04 驳回）、撤销（a05/a06 释放占用）及后续作业。"
        data-testid="apply-source-notice"
      />
      <el-alert
        v-else
        type="info"
        :closable="false"
        show-icon
        class="mb12"
        title="额度与红冲口径说明"
        description="确认开齐（sm0617-1-a02）要求每个明细已登记非作废正票 gross 合计等于申请额，并将预留占用 reserved 清零；红冲只冲减原票票面金额并改变原票状态，红票作废（sm0619-1-a08）恢复原票红冲占用与状态，不增加申请可开票额度。本页不提供导出、附件下载或线下回签入口。"
        data-testid="invoice-scope-notice"
      />

      <el-card shadow="never" class="mb12">
        <template #header>
          <div class="card-head">
            <strong>{{ activeTab === 'apply' ? '申请池（API-06-056）' : '开票作业列表（ready / issued / delivered）' }}</strong>
            <el-button size="small" :loading="loading" data-testid="invoice-refresh-list-btn" @click="loadList">刷新列表</el-button>
          </div>
        </template>

        <el-form inline label-position="top" @submit.prevent>
          <el-form-item label="申请状态（白名单）">
            <el-select v-model="statusFilter" clearable placeholder="全部状态" style="width: 200px" data-testid="bill-status-filter" @change="applyFilters">
              <el-option v-for="s in ['pending', 'ready', 'issued', 'delivered', 'rejected', 'cancelled']" :key="s" :label="finS2StatusLabel('bill_request', s)" :value="s" />
            </el-select>
          </el-form-item>
          <el-form-item label="签约主体 entity_id">
            <el-input v-model="entityIdFilter" clearable placeholder="主体 UUID" style="width: 290px" data-testid="bill-entity-filter" @keyup.enter="applyFilters" />
          </el-form-item>
          <el-form-item label="客户 customer_id">
            <el-input v-model="customerIdFilter" clearable placeholder="客户 UUID" style="width: 290px" data-testid="bill-customer-filter" @keyup.enter="applyFilters" />
          </el-form-item>
          <el-form-item label=" ">
            <el-button type="primary" plain data-testid="bill-apply-filter-btn" @click="applyFilters">查询</el-button>
            <el-button @click="statusFilter = ''; entityIdFilter = ''; customerIdFilter = ''; applyFilters()">重置</el-button>
          </el-form-item>
        </el-form>

        <FinErrorAlert :error="listError" title="申请列表加载失败" @clear="listError = null" @retry="loadList" />
        <el-alert v-if="listNotice" type="info" :closable="true" :title="listNotice" class="mb10" />

        <el-table v-loading="loading" :data="displayRows" border stripe size="small" data-testid="bill-request-table" row-key="id">
          <el-table-column label="申请单号" min-width="175" fixed="left">
            <template #default="{ row }">
              <el-button link type="primary" :data-testid="`open-bill-${row.id}`" @click="openDetail(row)">{{ row.request_no || row.id }}</el-button>
            </template>
          </el-table-column>
          <el-table-column label="申请金额" width="130" align="right">
            <template #default="{ row }"><strong>{{ formatMoney(row.amount) }}</strong></template>
          </el-table-column>
          <el-table-column label="状态" width="130">
            <template #default="{ row }"><S2StatusTag kind="bill_request" :value="row.status" /></template>
          </el-table-column>
          <el-table-column label="发票类型" width="120">
            <template #default="{ row }">
              {{ finInvoiceKindLabel(row.invoice_kind) }}
            </template>
          </el-table-column>
          <el-table-column label="主体 entity_id" min-width="130">
            <template #default="{ row }"><span class="mono small">{{ String(row.entity_id || '').slice(0, 8) }}…</span></template>
          </el-table-column>
          <el-table-column label="客户 customer_id" min-width="130">
            <template #default="{ row }"><span class="mono small">{{ String(row.customer_id || '').slice(0, 8) }}…</span></template>
          </el-table-column>
          <el-table-column label="版本" width="75" align="center">
            <template #default="{ row }">v{{ row.row_version }}</template>
          </el-table-column>
          <el-table-column label="更新时间" width="165">
            <template #default="{ row }">{{ formatDateTime(row.updated_at) }}</template>
          </el-table-column>
          <el-table-column label="操作" min-width="260" fixed="right">
            <template #default="{ row }">
              <el-button link type="primary" size="small" :data-testid="`bill-detail-btn-${row.id}`" @click="openDetail(row)">
                {{ activeTab === 'issuing' ? '开票/红冲作业台' : '详情与全部动作' }}
              </el-button>
              <el-button
                v-for="spec in quickRequestActions(row)"
                :key="spec.code"
                link
                :type="spec.danger ? 'danger' : spec.code === 'sm0617-1-a01' ? 'primary' : 'success'"
                size="small"
                :data-testid="`bill-quick-${spec.code}-${row.id}`"
                @click="openRequestAction(row, spec)"
              >
                {{ spec.shortLabel }}
              </el-button>
            </template>
          </el-table-column>
          <template #empty>
            <el-empty description="暂无符合条件的申请记录" :image-size="60" />
          </template>
        </el-table>

        <div class="pager-bar mt12">
          <span class="muted-sm">游标分页 · 每页 {{ pageInfo.limit }} 条</span>
          <el-space>
            <el-button size="small" :disabled="!cursorStack.length || loading" data-testid="bill-prev-btn" @click="prevPage">上一页</el-button>
            <el-button size="small" :disabled="!pageInfo.has_more || loading" data-testid="bill-next-btn" @click="nextPage">下一页</el-button>
          </el-space>
        </div>
      </el-card>
    </template>

    <!-- 详情与作业抽屉 -->
    <el-drawer v-model="drawerOpen" size="86%" title="开票申请详情与开红票作业台" destroy-on-close data-testid="bill-detail-drawer">
      <div v-loading="detailLoading">
        <FinErrorAlert v-if="detailError" :error="detailError" title="申请详情加载失败" />
        <template v-if="detail">
          <div class="detail-head mb12" data-testid="bill-detail-head">
            <div>
              <h3>{{ detail.request_no || detail.id }}</h3>
              <el-space class="mt4">
                <S2StatusTag kind="bill_request" :value="detail.status" />
                <el-tag size="small" type="info">row_version={{ detail.row_version }}</el-tag>
              </el-space>
            </div>
            <el-space wrap>
              <el-button
                v-if="canRegisterInvoice(String(detail.status), 'positive', can).ok"
                type="primary"
                data-testid="open-positive-register-btn"
                @click="openPositiveRegister"
              >
                登记正票（API-06-013）
              </el-button>
              <el-button
                v-if="canRegisterInvoice(String(detail.status), 'red', can).ok && selectedOriginal"
                type="danger"
                plain
                data-testid="open-red-flush-btn"
                @click="openRedFlush()"
              >
                对选中正票红冲（{{ selectedOriginal.invoice_no }}）
              </el-button>
              <el-button
                v-for="spec in detailActions"
                :key="spec.code"
                :type="spec.danger ? 'danger' : spec.code === 'sm0617-1-a01' ? 'primary' : 'warning'"
                :plain="spec.danger"
                :data-testid="`bill-action-btn-${spec.code}`"
                @click="openRequestAction(detail, spec)"
              >
                {{ spec.label }}（{{ spec.code.slice(-3) }}）
              </el-button>
            </el-space>
          </div>

          <el-descriptions :column="2" border size="small" class="mb12">
            <el-descriptions-item label="申请金额">{{ formatMoney(detail.amount) }}</el-descriptions-item>
            <el-descriptions-item label="发票类型">{{ finInvoiceKindLabel(detail.invoice_kind) }}（{{ detail.invoice_kind || '—' }}，币种 {{ detail.currency || '—' }}）</el-descriptions-item>
            <el-descriptions-item label="主体 entity_id"><span class="mono small">{{ detail.entity_id }}</span></el-descriptions-item>
            <el-descriptions-item label="客户 customer_id"><span class="mono small">{{ detail.customer_id }}</span></el-descriptions-item>
            <el-descriptions-item label="申请人员 applicant_id"><span class="mono small">{{ detail.applicant_id }}</span></el-descriptions-item>
            <el-descriptions-item label="批准审批 approval_id"><span class="mono small">{{ detail.approval_id || '—' }}</span></el-descriptions-item>
          </el-descriptions>

          <!-- 申请明细与额度 -->
          <el-card shadow="never" class="mb12" data-testid="bill-items-card">
            <template #header>
              <div class="card-head">
                <strong>申请明细、预留占用与开票额度勾稽（fin_bill_item）</strong>
                <span class="muted-sm">
                  申请总额 {{ formatMoney(detail.amount) }} · 已登记有效正票合计 {{ formatMoney(totalPositiveIssuedGross) }} ·
                  尚未开齐差额 <strong data-testid="unissued-diff-text">{{ formatMoney(unissuedRemainText) }}</strong>
                </span>
              </div>
            </template>
            <FinErrorAlert v-if="itemsError" :error="itemsError" title="申请明细读取受限" />
            <el-table :data="items" size="small" border data-testid="bill-items-table">
              <el-table-column label="明细 ID（item_id）" width="120">
                <template #default="{ row }"><code :title="row.id">{{ String(row.id).slice(0, 8) }}…</code></template>
              </el-table-column>
              <el-table-column label="合同标的 line_id" width="120">
                <template #default="{ row }"><code :title="row.line_id">{{ String(row.line_id || '').slice(0, 8) }}…</code></template>
              </el-table-column>
              <el-table-column label="基数口径" width="110">
                <template #default="{ row }">{{ row.basis_kind || '—' }}</template>
              </el-table-column>
              <el-table-column label="申请额 amount" width="120" align="right">
                <template #default="{ row }">{{ row.amount }}</template>
              </el-table-column>
              <el-table-column label="当前预留 reserved" width="125" align="right">
                <template #default="{ row }"><strong>{{ row.reserved ?? '—' }}</strong></template>
              </el-table-column>
              <el-table-column label="税率（比例）" width="100" align="right">
                <template #default="{ row }">{{ row.tax_rate }}</template>
              </el-table-column>
              <el-table-column label="已开有效正票 gross" width="140" align="right">
                <template #default="{ row }">
                  <span :data-testid="`item-issued-${row.id}`">{{ minorToMoney(issuedPositiveGrossForItem(String(row.id))) }}</span>
                </template>
              </el-table-column>
            </el-table>
          </el-card>

          <!-- 已登记票据（正票/红票）与原票红冲对照 -->
          <el-card shadow="never" class="mb12" data-testid="invoice-list-card">
            <template #header>
              <div class="card-head">
                <strong>已登记票据列表（正票与红票）</strong>
                <span class="muted-sm">红冲由 API-06-013 内部驱动 SM0619-1 A01～A04；作废红票由 a08 联动 A05～A07 恢复原票</span>
              </div>
            </template>
            <FinErrorAlert v-if="invoicesError" :error="invoicesError" title="票据列表读取失败" />
            <el-table :data="invoices" size="small" border stripe data-testid="invoice-table" row-key="id">
              <el-table-column label="发票号码" min-width="150">
                <template #default="{ row }"><strong>{{ row.invoice_no }}</strong></template>
              </el-table-column>
              <el-table-column label="正/红" width="115">
                <template #default="{ row }"><S2StatusTag kind="invoice_side" :value="row.kind" /></template>
              </el-table-column>
              <el-table-column label="票据状态" width="110">
                <template #default="{ row }"><S2StatusTag kind="invoice" :value="row.status" /></template>
              </el-table-column>
              <el-table-column label="net / tax / gross" min-width="210">
                <template #default="{ row }">
                  <span class="mono small">{{ row.net }} / {{ row.tax }} / <strong>{{ row.gross }}</strong></span>
                </template>
              </el-table-column>
              <el-table-column label="票日 / 交付时间" min-width="175">
                <template #default="{ row }">
                  <div class="small">{{ row.issued_on }}</div>
                  <div class="small muted">{{ row.delivered_at ? formatDateTime(row.delivered_at) : '未交付' }}</div>
                </template>
              </el-table-column>
              <el-table-column label="file_id / 作废时间" min-width="175">
                <template #default="{ row }">
                  <div class="mono small">{{ String(row.file_id || '—').slice(0, 8) }}…</div>
                  <div class="small muted">{{ row.void_at ? formatDateTime(row.void_at) : '' }}</div>
                </template>
              </el-table-column>
              <el-table-column label="操作" width="270" fixed="right">
                <template #default="{ row }">
                  <div class="op-wrap">
                    <el-button
                      v-if="row.kind === 'positive'"
                      link
                      :type="selectedOriginalId === String(row.id) ? 'primary' : 'info'"
                      size="small"
                      :data-testid="`select-orig-btn-${row.id}`"
                      @click="selectOriginal(row)"
                    >
                      {{ selectedOriginalId === String(row.id) ? '当前原票' : '设为原票对照' }}
                    </el-button>
                    <el-button
                      v-if="row.kind === 'positive' && canRegisterInvoice(String(detail.status), 'red', can).ok"
                      link
                      type="danger"
                      size="small"
                      :data-testid="`red-flush-btn-${row.id}`"
                      @click="openRedFlush(row)"
                    >
                      红冲
                    </el-button>
                    <el-button
                      v-if="can('fin_invoice', 'sm0619-1-a08')"
                      link
                      type="warning"
                      size="small"
                      :disabled="!canVoidInvoice(String(row.status), can).ok"
                      :title="canVoidInvoice(String(row.status), can).reason || ''"
                      :data-testid="`void-invoice-btn-${row.id}`"
                      @click="openVoidDialog(row)"
                    >
                      作废{{ row.kind === 'red' ? '（恢复原票）' : '' }}
                    </el-button>
                  </div>
                </template>
              </el-table-column>
              <template #empty>
                <el-empty description="该申请尚未登记发票" :image-size="50" />
              </template>
            </el-table>
            <div v-if="!can('fin_invoice', 'sm0619-1-a08')" class="muted-sm mt4">
              票据作废（sm0619-1-a08）按钮需持有对应权限（默认财务主管/复核角色），出纳角色不显示越权入口或按禁用提示。
            </div>
          </el-card>

          <el-card v-if="selectedOriginal" shadow="never" class="mb12" data-testid="selected-original-compare-card">
            <template #header>
              <div class="card-head">
                <strong>原票红冲累计与原票占用恢复对照（{{ selectedOriginal.invoice_no }}）</strong>
                <S2StatusTag kind="invoice" :value="selectedOriginal.status" />
              </div>
            </template>
            <el-table :data="comparisonRows" size="small" border data-testid="invoice-original-compare-table">
              <el-table-column label="item_id" width="130">
                <template #default="{ row }"><code :title="row.item_id">{{ row.item_id.slice(0, 8) }}…</code></template>
              </el-table-column>
              <el-table-column prop="origGross" label="原票 gross" width="120" align="right" />
              <el-table-column prop="redUsedGross" label="有效红票累计冲销" width="150" align="right" />
              <el-table-column label="剩余可红冲（net/tax/gross）" min-width="230">
                <template #default="{ row }">{{ row.remainNet }} / {{ row.remainTax }} / {{ row.remainGross }}</template>
              </el-table-column>
            </el-table>
          </el-card>

          <el-alert
            v-if="restoreNotice"
            type="success"
            :closable="true"
            show-icon
            class="mb12"
            data-testid="red-restore-result-alert"
            :title="`红冲恢复原票占用成功：红票 ${restoreNotice.redInvoiceNo} 已作废，原票 ${restoreNotice.originalNo} 状态恢复 ${restoreNotice.beforeStatus} → ${restoreNotice.afterStatus}`"
            :description="`服务端返回前后对照：原票 row_version 由 ${restoreNotice.beforeRv} 变为 ${restoreNotice.afterRv}（状态 ${finS2StatusLabel('invoice', restoreNotice.beforeStatus)} → ${finS2StatusLabel('invoice', restoreNotice.afterStatus)}），红票状态为 void（不再出现在客户中心 020 列表）。`"
            @close="restoreNotice = null"
          />

          <AuditTrailPanel
            :key="`${detail.id}:${auditTick}`"
            object-type="fin_bill_request"
            :object-id="String(detail.id)"
            :embedded-trail="embeddedTrail"
          />
        </template>
      </div>
    </el-drawer>

    <!-- 申请状态机动作弹窗 -->
    <S2ActionDialog
      v-model="smDialogOpen"
      :title="currentSpec ? `${currentSpec.label}（${currentSpec.code}）` : '申请状态动作'"
      :spec="currentSpec"
      resource="fin_bill_request"
      :object-id="String(smTargetRequest?.id || '')"
      :object-label="String(smTargetRequest?.request_no || smTargetRequest?.id || '')"
      :row-version="Number(smTargetRequest?.row_version || 1)"
      :prior-approval-id="smTargetRequest?.approval_id ? String(smTargetRequest.approval_id) : null"
      :extra-summary="
        currentSpec?.code === 'sm0617-1-a03'
          ? '交付后，具备合同披露（amount 或 payment_nodes 范围）的客户成员将在客户中心 /portal/invoices 已交付票据中看到该票据（仅 6 个契约字段）。'
          : ''
      "
      :show-evidence-ids="currentSpec?.code === 'sm0617-1-a03' || currentSpec?.code === 'sm0617-1-a02'"
      :submit-action="submitRequestAction"
      @done="onRequestActionDone"
      @refresh="refreshDetail()"
    />

    <!-- 正票 / 红票登记弹窗 -->
    <InvoiceRegisterDialog
      v-model="regDialogOpen"
      :mode="regMode"
      :request="detail"
      :items="items"
      :original-invoice="regOriginalInvoice"
      :original-lines="regOriginalLines"
      :effective-red-lines="effectiveRedLinesForSelected"
      @done="onInvoiceRegistered"
    />

    <!-- 作废票据确认弹窗 -->
    <el-dialog v-model="voidDialogOpen" title="作废票据（SM0619-1-a08）" width="620px" append-to-body destroy-on-close data-testid="void-invoice-dialog">
      <template v-if="voidTarget">
        <el-alert
          :type="voidTarget.kind === 'red' ? 'warning' : 'info'"
          :closable="false"
          show-icon
          class="mb12"
          :title="
            voidTarget.kind === 'red'
              ? '作废红票将恢复原票红冲占用与状态（SM0619-1 A05/A06/A07 联动）'
              : '作废票据将置为 void（终态），不再对外的非作废列表与客户中心展示'
          "
          :description="
            voidTarget.kind === 'red'
              ? '服务端同事务计算剩余非作废红票合计，恢复原票 valid / partial / reversed 状态并重新开放相应可红冲额度（审计字段 original_remaining_gross / remaining_red_gross）；不会增加开票申请额度。'
              : '作废后需由服务端规则判断是否可补开；请确认填写作废原因。'
          "
          data-testid="void-impact-alert"
        />
        <el-descriptions :column="1" border size="small" class="mb12">
          <el-descriptions-item label="发票号码 / 类型">{{ voidTarget.invoice_no }}（{{ voidTarget.kind === 'red' ? '红票' : '正票' }}）</el-descriptions-item>
          <el-descriptions-item label="金额（net/tax/gross）">{{ voidTarget.net }} / {{ voidTarget.tax }} / {{ voidTarget.gross }}</el-descriptions-item>
          <el-descriptions-item label="当前状态与版本">{{ voidTarget.status }} · row_version={{ voidTarget.row_version }}（If-Match）</el-descriptions-item>
          <el-descriptions-item v-if="voidOriginalBefore" label="预计恢复原票">
            {{ voidOriginalBefore.invoice_no }}（作废前原票状态 {{ finS2StatusLabel('invoice', voidOriginalBefore.status) }}）
          </el-descriptions-item>
        </el-descriptions>
        <el-form label-position="top">
          <el-form-item label="作废原因（reason，必填 1～500 字）" required>
            <el-input v-model="voidReason" type="textarea" :rows="3" maxlength="500" show-word-limit data-testid="void-reason-input" />
          </el-form-item>
        </el-form>
        <FinErrorAlert :error="voidError" title="作废票据返回" @clear="voidError = null" />
      </template>
      <template #footer>
        <el-button @click="voidDialogOpen = false">取消</el-button>
        <el-button type="warning" :loading="voidSubmitting" :disabled="!voidReason.trim()" data-testid="submit-void-btn" @click="submitVoidInvoice">
          确认作废
        </el-button>
      </template>
    </el-dialog>
  </div>
</template>

<style scoped>
.fin-page {
  padding: 4px 2px;
}
.mb12 {
  margin-bottom: 12px;
}
.mb10 {
  margin-bottom: 10px;
}
.mt12 {
  margin-top: 12px;
}
.mt4 {
  margin-top: 4px;
}
.card-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 12px;
  flex-wrap: wrap;
}
.muted-sm {
  font-size: 12px;
  color: #909399;
}
.muted {
  color: #909399;
}
.small {
  font-size: 12px;
}
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
}
.pager-bar {
  display: flex;
  justify-content: space-between;
  align-items: center;
}
.detail-head {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 12px;
  flex-wrap: wrap;
}
.detail-head h3 {
  margin: 0;
}
.op-wrap {
  display: flex;
  flex-wrap: wrap;
  gap: 2px;
}
</style>
