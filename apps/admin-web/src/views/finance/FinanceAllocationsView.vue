<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import FinErrorAlert from '@/components/finance/FinErrorAlert.vue'
import ClaimAllocatePanel from '@/components/finance/ClaimAllocatePanel.vue'
import ReverseAllocationDialog from '@/components/finance/ReverseAllocationDialog.vue'
import {
  findManyFinRecords,
  getFinRecord,
  type FinRow,
} from '@/lib/apiFinance'
import { cmpDecimal, sumDecimals } from '@/lib/decimal'
import {
  allocationKind,
  claimAvailableText,
  formatBeijingTime,
  isOriginalPositiveAllocation,
  isUuid,
  reversalDerivedState,
  strOrEmpty,
  textOrDash,
} from '@/lib/financeRules'
import { useSessionStore } from '@/stores/session'
import { useCursorList } from '@/composables/useCursorList'
import { useLookups } from '@/composables/useLookups'

const route = useRoute()
const session = useSessionStore()
const lookups = useLookups()

const canClaimList = computed(() => session.can('API-06-051') || session.canResource('fin_claim', 'list'))
const canClaimRead = computed(() => session.can('API-06-076') || session.canResource('fin_claim', 'read'))
const canReceiptRead = computed(() => session.can('API-06-075') || session.canResource('fin_receipt', 'read'))
const canAllocate = computed(() => session.can('API-06-008') || session.canResource('fin_allocation', 'allocate'))
const canAllocList = computed(() => session.can('API-06-052') || session.canResource('fin_allocation', 'list'))
const canAllocRead = computed(() => session.can('API-06-077') || session.canResource('fin_allocation', 'read'))
const canLineList = computed(() => session.can('API-06-053') || session.canResource('fin_allocation_line', 'list'))
const canLineRead = computed(() => session.can('API-06-078') || session.canResource('fin_allocation_line', 'read'))
const canReverse = computed(() => session.can('API-06-009') || session.canResource('fin_allocation', 'reverse_apply'))
const canPeriodList = computed(() => session.can('API-06-040') || session.canResource('fin_period', 'list'))

function replaceUrlQuery(patch: Record<string, string | null>) {
  if (typeof window === 'undefined') return
  const url = new URL(window.location.href)
  for (const [k, v] of Object.entries(patch)) {
    if (v === null || v === '') url.searchParams.delete(k)
    else url.searchParams.set(k, v)
  }
  window.history.replaceState(window.history.state, '', `${url.pathname}${url.search}${url.hash}`)
}

function shortId(id: unknown): string {
  const s = strOrEmpty(id)
  return s ? `${s.slice(0, 8)}…` : '—'
}

// ---------------------------------------------------------------------------
// 左栏：可用款（已确认认领 status=approved，API-06-051）
// ---------------------------------------------------------------------------
const approvedClaimsList = useCursorList('fin_claim', 20, true)
const claimCustomerFilter = ref('')
const claimCustomerFilterHint = ref('')
const currencyClientFilter = ref('')
const receiptCurrencyMap = ref<Record<string, string>>({})
const selectedClaimId = ref('')
const preselectArId = ref('')
const selectedClaimRow = ref<FinRow | null>(null)
const directClaimIdInput = ref('')
const urlClaimWarning = ref('')
const urlClaimError = ref<unknown | null>(null)

async function applyCustomerFilter(reset = true) {
  claimCustomerFilterHint.value = ''
  const raw = claimCustomerFilter.value.trim()
  if (raw && !isUuid(raw)) {
    claimCustomerFilterHint.value = 'customer_id 须为合法 UUID（服务端 051 仅接受 UUID 参数）'
    return
  }
  await approvedClaimsList.reload({ status: 'approved', ...(raw ? { customer_id: raw } : {}) }, reset)
}

async function loadCurrenciesForRows() {
  const rids = Array.from(new Set(approvedClaimsList.rows.value.map((r) => strOrEmpty(r.receipt_id)).filter(Boolean)))
  await Promise.all(
    rids.map(async (rid) => {
      if (receiptCurrencyMap.value[rid]) return
      if (!canReceiptRead.value) {
        receiptCurrencyMap.value = { ...receiptCurrencyMap.value, [rid]: '未授权查看' }
        return
      }
      try {
        const r = await getFinRecord('fin_receipt', rid)
        receiptCurrencyMap.value = { ...receiptCurrencyMap.value, [rid]: strOrEmpty(r.currency) || '—' }
      } catch {
        receiptCurrencyMap.value = { ...receiptCurrencyMap.value, [rid]: '—' }
      }
    }),
  )
}

async function reloadApprovedClaims(reset = true) {
  if (!canClaimList.value) return
  await applyCustomerFilter(reset)
  await loadCurrenciesForRows()
}

const displayedApprovedClaims = computed(() => {
  const cur = currencyClientFilter.value.trim().toUpperCase()
  if (!cur) return approvedClaimsList.rows.value
  return approvedClaimsList.rows.value.filter((r) => (receiptCurrencyMap.value[strOrEmpty(r.receipt_id)] || '').toUpperCase() === cur)
})

const pageAvailableSum = computed(() =>
  sumDecimals(approvedClaimsList.rows.value.map((r) => claimAvailableText(r))),
)

const panelKey = computed(() => `${selectedClaimId.value}:${preselectArId.value}`)

function selectClaim(row: FinRow) {
  if (cmpDecimal(claimAvailableText(row), '0') <= 0) {
    ElMessage.warning('该认领可用余额为 0（或已被冻结/退完），不可选择用于核销')
    return
  }
  urlClaimWarning.value = ''
  urlClaimError.value = null
  selectedClaimId.value = strOrEmpty(row.id)
  selectedClaimRow.value = row
  preselectArId.value = ''
  replaceUrlQuery({ claim_id: selectedClaimId.value, ar_id: null })
}

function clearSelectedClaim() {
  selectedClaimId.value = ''
  selectedClaimRow.value = null
  preselectArId.value = ''
  replaceUrlQuery({ claim_id: null, ar_id: null })
}

async function loadClaimById(cid: string, fromUrl: boolean) {
  urlClaimWarning.value = ''
  urlClaimError.value = null
  if (!isUuid(cid)) {
    urlClaimWarning.value = `认领 ID 格式非法（非 UUID）：${cid}`
    selectedClaimId.value = ''
    return
  }
  try {
    const c = await getFinRecord('fin_claim', cid)
    if (strOrEmpty(c.status) !== 'approved') {
      urlClaimWarning.value = `指定认领 ${shortId(cid)} 当前状态为 ${strOrEmpty(c.status)}，非已核实（approved）状态，不可执行核销（已取消自动预选）`
      selectedClaimId.value = ''
      selectedClaimRow.value = null
      return
    }
    if (cmpDecimal(claimAvailableText(c), '0') <= 0) {
      urlClaimWarning.value = `指定认领 ${shortId(cid)} 可用未冻结金额为 ${claimAvailableText(c)}（≤0），不可再核销`
      selectedClaimId.value = ''
      selectedClaimRow.value = null
      return
    }
    selectedClaimId.value = cid
    selectedClaimRow.value = c
    directClaimIdInput.value = cid
    if (fromUrl) {
      const arQ = typeof route.query.ar_id === 'string' ? route.query.ar_id : ''
      preselectArId.value = isUuid(arQ) ? arQ : ''
    } else {
      preselectArId.value = ''
      replaceUrlQuery({ claim_id: cid, ar_id: null })
    }
  } catch (err) {
    urlClaimError.value = err
    selectedClaimId.value = ''
    selectedClaimRow.value = null
  }
}

function focusLedgerForClaim(claimId: string) {
  activeTab.value = 'allocations'
  ledgerClaimFilter.value = claimId
  ledgerArFilter.value = ''
  void applyLedgerFilters(true)
  void nextTickScrollToLedger()
}

async function nextTickScrollToLedger() {
  if (typeof document === 'undefined') return
  setTimeout(() => {
    document.querySelector('[data-testid="allocations-ledger-table"]')?.scrollIntoView({ behavior: 'smooth', block: 'nearest' })
  }, 120)
}

// ---------------------------------------------------------------------------
// 下方页签：allocations「资金核销单台账」 / lines「核销分摊明细」
// ---------------------------------------------------------------------------
const VALID_TABS = ['allocations', 'lines'] as const
type AllocTab = (typeof VALID_TABS)[number]
const activeTab = ref<AllocTab>('allocations')

const ledgerList = useCursorList('fin_allocation', 20, true)
const ledgerClaimFilter = ref('')
const ledgerArFilter = ref('')
const ledgerFilterHint = ref('')
const kindClientFilter = ref<'all' | 'positive' | 'reversal'>('all')
const periodMap = ref<Record<string, string>>({})

const linesList = useCursorList('fin_allocation_line', 20, true)
const lineAllocFilter = ref('')
const lineArLineFilter = ref('')
const lineFilterHint = ref('')
let linesLoadedOnce = false

function serverLedgerFilters(): Record<string, string> {
  const f: Record<string, string> = {}
  if (ledgerClaimFilter.value.trim()) f.claim_id = ledgerClaimFilter.value.trim()
  if (ledgerArFilter.value.trim()) f.ar_id = ledgerArFilter.value.trim()
  return f
}

async function applyLedgerFilters(reset = true) {
  if (!canAllocList.value) return
  const bad: string[] = []
  if (ledgerClaimFilter.value.trim() && !isUuid(ledgerClaimFilter.value.trim())) bad.push('claim_id')
  if (ledgerArFilter.value.trim() && !isUuid(ledgerArFilter.value.trim())) bad.push('ar_id')
  if (bad.length) {
    ledgerFilterHint.value = `${bad.join('、')} 须为合法 UUID，未发送非法筛选请求（避免 422 06_052_FILTER）`
    return
  }
  ledgerFilterHint.value = ''
  await ledgerList.reload(serverLedgerFilters(), reset)
}

async function loadPeriodMap() {
  if (!canPeriodList.value) return
  try {
    const res = await findManyFinRecords('fin_period', {}, { maxItems: 100, hydrateDetails: true })
    const m: Record<string, string> = {}
    for (const p of res.items) {
      m[strOrEmpty(p.id)] = `${strOrEmpty(p.starts_on)} ～ ${strOrEmpty(p.ends_on)}`
    }
    periodMap.value = m
  } catch {
    periodMap.value = {}
  }
}

function periodText(id: unknown): string {
  const s = strOrEmpty(id)
  return periodMap.value[s] ? `${periodMap.value[s]}` : shortId(s)
}

const displayedLedgerRows = computed(() => {
  if (kindClientFilter.value === 'all') return ledgerList.rows.value
  return ledgerList.rows.value.filter((r) => allocationKind(r) === kindClientFilter.value)
})

function derivedInfo(row: FinRow) {
  return reversalDerivedState(row, ledgerList.rows.value)
}

function derivedLabel(row: FinRow): string {
  const st = derivedInfo(row).state
  return st === 'valid' ? '有效' : st === 'partial' ? '部分冲回' : '全冲回'
}

function derivedTone(row: FinRow): 'success' | 'warning' | 'info' {
  const st = derivedInfo(row).state
  return st === 'valid' ? 'success' : st === 'partial' ? 'warning' : 'info'
}

function canReverseRow(row: FinRow): boolean {
  return isOriginalPositiveAllocation(row)
}

function reverseDisabledReason(row: FinRow): string {
  if (!canReverseRow(row)) return ''
  if (derivedInfo(row).state === 'reversed') return '该正向核销在当前已加载台账中已显示全额冲回（服务端仍会精确复核剩余可冲额）'
  return ''
}

function serverLineFilters(): Record<string, string> {
  const f: Record<string, string> = {}
  if (lineAllocFilter.value.trim()) f.allocation_id = lineAllocFilter.value.trim()
  if (lineArLineFilter.value.trim()) f.ar_line_id = lineArLineFilter.value.trim()
  return f
}

async function applyLineFilters(reset = true) {
  if (!canLineList.value) return
  const bad: string[] = []
  if (lineAllocFilter.value.trim() && !isUuid(lineAllocFilter.value.trim())) bad.push('allocation_id')
  if (lineArLineFilter.value.trim() && !isUuid(lineArLineFilter.value.trim())) bad.push('ar_line_id')
  if (bad.length) {
    lineFilterHint.value = `${bad.join('、')} 须为合法 UUID`
    return
  }
  lineFilterHint.value = ''
  await linesList.reload(serverLineFilters(), reset)
}

watch(activeTab, (t) => {
  replaceUrlQuery({ tab: t === 'allocations' ? null : t })
  if (t === 'lines' && !linesLoadedOnce) {
    linesLoadedOnce = true
    void applyLineFilters(true)
  }
})

// ---------------------------------------------------------------------------
// 核销单详情抽屉（077）+ 明细行（053）+ 明细行详情（078）+ 反核销（009）
// ---------------------------------------------------------------------------
const allocDrawer = ref(false)
const allocDetailLoading = ref(false)
const allocDetailError = ref<unknown | null>(null)
const allocDetail = ref<FinRow | null>(null)
const allocLines = ref<FinRow[]>([])
const allocLinesLoading = ref(false)
const allocLinesError = ref<unknown | null>(null)
const allocLinesTruncated = ref(false)
const lineDetail = ref<FinRow | null>(null)
const lineDetailLoading = ref(false)
const lineDetailError = ref<unknown | null>(null)
let allocDetailSeq = 0

async function openAllocationDetail(row: FinRow) {
  const id = strOrEmpty(row.id)
  if (!id || !canAllocRead.value) {
    if (!canAllocRead.value) ElMessage.warning('当前角色无核销单详情权限（API-06-077）')
    return
  }
  const mySeq = ++allocDetailSeq
  allocDrawer.value = true
  allocDetail.value = null
  allocLines.value = []
  allocLinesError.value = null
  lineDetail.value = null
  lineDetailError.value = null
  allocDetailError.value = null
  allocDetailLoading.value = true
  try {
    const d = await getFinRecord('fin_allocation', id)
    if (mySeq !== allocDetailSeq) return
    allocDetail.value = d
    allocDetailLoading.value = false
    if (canLineList.value) {
      allocLinesLoading.value = true
      try {
        const res = await findManyFinRecords('fin_allocation_line', { allocation_id: id }, { maxItems: 100, hydrateDetails: true })
        if (mySeq !== allocDetailSeq) return
        allocLines.value = res.items
        allocLinesTruncated.value = res.truncated
      } catch (err) {
        if (mySeq === allocDetailSeq) allocLinesError.value = err
      } finally {
        if (mySeq === allocDetailSeq) allocLinesLoading.value = false
      }
    }
  } catch (err) {
    if (mySeq === allocDetailSeq) allocDetailError.value = err
  } finally {
    if (mySeq === allocDetailSeq) allocDetailLoading.value = false
  }
}

async function openLineDetailInDrawer(row: FinRow) {
  const id = strOrEmpty(row.id)
  if (!id) return
  lineDetail.value = null
  lineDetailError.value = null
  if (!canLineRead.value) {
    lineDetailError.value = new Error('当前角色无核销明细行详情权限（API-06-078）')
    return
  }
  lineDetailLoading.value = true
  try {
    lineDetail.value = await getFinRecord('fin_allocation_line', id)
  } catch (err) {
    lineDetailError.value = err
  } finally {
    lineDetailLoading.value = false
  }
}

const standaloneLineDrawer = ref(false)
const standaloneLine = ref<FinRow | null>(null)
const standaloneLineLoading = ref(false)
const standaloneLineError = ref<unknown | null>(null)

async function openStandaloneLine(row: FinRow) {
  const id = strOrEmpty(row.id)
  standaloneLineDrawer.value = true
  standaloneLine.value = null
  standaloneLineError.value = null
  standaloneLineLoading.value = true
  try {
    standaloneLine.value = await getFinRecord('fin_allocation_line', id)
  } catch (err) {
    standaloneLineError.value = err
  } finally {
    standaloneLineLoading.value = false
  }
}

// 认领详情抽屉（左栏 076）
const claimDrawer = ref(false)
const claimDrawerLoading = ref(false)
const claimDrawerError = ref<unknown | null>(null)
const claimDrawerRow = ref<FinRow | null>(null)

async function openClaimDetail(row: FinRow) {
  if (!canClaimRead.value) {
    ElMessage.warning('当前角色无认领详情权限（API-06-076）')
    return
  }
  claimDrawer.value = true
  claimDrawerRow.value = null
  claimDrawerError.value = null
  claimDrawerLoading.value = true
  try {
    claimDrawerRow.value = await getFinRecord('fin_claim', strOrEmpty(row.id))
  } catch (err) {
    claimDrawerError.value = err
  } finally {
    claimDrawerLoading.value = false
  }
}

const reverseVisible = ref(false)
const reverseTarget = ref<FinRow | null>(null)

function openReverse(row: FinRow) {
  reverseTarget.value = row
  reverseVisible.value = true
}

async function onReversed() {
  await Promise.all([applyLedgerFilters(false), reloadApprovedClaims(false)])
  if (canLineList.value && linesLoadedOnce) await applyLineFilters(false)
  if (allocDrawer.value && allocDetail.value) {
    await openAllocationDetail(allocDetail.value)
  }
}

async function onAllocated() {
  await Promise.all([applyLedgerFilters(true), reloadApprovedClaims(true), loadPeriodMap()])
  if (canLineList.value && linesLoadedOnce) await applyLineFilters(true)
  if (selectedClaimId.value) {
    try {
      selectedClaimRow.value = await getFinRecord('fin_claim', selectedClaimId.value)
      if (cmpDecimal(claimAvailableText(selectedClaimRow.value), '0') <= 0) {
        // 全部核销完毕后保留成功提示面板展示结果，但提示可用额已为 0
        ElMessage.info('本次认领可用余额已全部核销，右侧可刷新查看结果或选择下一笔认领')
      }
    } catch {
      // 忽略刷新详情异常
    }
  }
}

function copyText(text: string) {
  if (!text) return
  void navigator.clipboard?.writeText(text)
  ElMessage.success('已复制')
}

function basisSummary(b: unknown): string {
  if (b === null || b === undefined) return '—'
  if (typeof b === 'string') return b
  try {
    const s = JSON.stringify(b)
    return s.length > 60 ? `${s.slice(0, 60)}…` : s
  } catch {
    return String(b)
  }
}

function onPopState() {
  const q = new URLSearchParams(window.location.search)
  const tabParam = q.get('tab') || 'allocations'
  if ((VALID_TABS as readonly string[]).includes(tabParam)) activeTab.value = tabParam as AllocTab
  const cid = q.get('claim_id') || ''
  if (cid && cid !== selectedClaimId.value) {
    void loadClaimById(cid, true)
  } else if (!cid && selectedClaimId.value) {
    clearSelectedClaim()
  }
}

watch(
  () => session.contextEpoch,
  () => {
    approvedClaimsList.clear()
    ledgerList.clear()
    linesList.clear()
    selectedClaimId.value = ''
    selectedClaimRow.value = null
    preselectArId.value = ''
    allocDrawer.value = false
    allocDetail.value = null
    claimDrawer.value = false
    claimDrawerRow.value = null
    standaloneLineDrawer.value = false
    reverseVisible.value = false
    urlClaimWarning.value = ''
    urlClaimError.value = null
    ledgerClaimFilter.value = ''
    ledgerArFilter.value = ''
    lineAllocFilter.value = ''
    lineArLineFilter.value = ''
    linesLoadedOnce = false
    activeTab.value = 'allocations'
    void Promise.all([reloadApprovedClaims(true), applyLedgerFilters(true), loadPeriodMap()])
  },
)

onBeforeUnmount(() => {
  if (typeof window !== 'undefined') window.removeEventListener('popstate', onPopState)
})

onMounted(async () => {
  if (typeof window !== 'undefined') window.addEventListener('popstate', onPopState)
  await Promise.all([
    lookups.loadCustomers(),
    lookups.loadContracts(),
    lookups.loadEmployees(),
    loadPeriodMap(),
  ])

  const q = new URLSearchParams(window.location.search)
  const tabQ = q.get('tab') || (typeof route.query.tab === 'string' ? route.query.tab : '')
  if ((VALID_TABS as readonly string[]).includes(tabQ)) activeTab.value = tabQ as AllocTab

  if (canClaimList.value) await reloadApprovedClaims(true)
  if (canAllocList.value) await applyLedgerFilters(true)

  const cidQ = q.get('claim_id') || (typeof route.query.claim_id === 'string' ? route.query.claim_id : '')
  const arQ = q.get('ar_id') || (typeof route.query.ar_id === 'string' ? route.query.ar_id : '')
  if (arQ && isUuid(arQ)) preselectArId.value = arQ
  if (cidQ && isUuid(cidQ)) await loadClaimById(cidQ, true)

  const ledgerClaimQ = q.get('ledger_claim_id') || ''
  if (ledgerClaimQ && isUuid(ledgerClaimQ)) {
    ledgerClaimFilter.value = ledgerClaimQ
    await applyLedgerFilters(true)
  }
  if (activeTab.value === 'lines') {
    linesLoadedOnce = true
    await applyLineFilters(true)
  }
})
</script>

<template>
  <div class="fin-page" data-testid="page-UI-06-06">
    <PageHeader
      title="核销分配与冲正"
      ui-code="UI-06-06"
      description="左侧已确认可用认领，右侧应收勾选与分配，下方资金核销单台账与反核销（REQ-06）"
    >
      <template #actions>
        <el-button v-if="canAllocList" plain data-testid="refresh-ledger-btn" @click="applyLedgerFilters(true)">刷新台账</el-button>
      </template>
    </PageHeader>

    <el-row :gutter="16" class="mb12">
      <!-- 左栏：可用款（已确认认领） -->
      <el-col :xs="24" :lg="9">
        <el-card shadow="never" class="full-card" data-testid="available-claims-panel">
          <template #header>
            <div class="card-head">
              <strong>可用款（已确认认领）</strong>
              <span class="muted-sm">API-06-051 · status=approved</span>
            </div>
          </template>

          <el-alert
            v-if="!canClaimList"
            type="warning"
            :closable="false"
            show-icon
            title="您无认领查询权限，请联系管理员授予只读权限（API-06-051）"
            description="服务端 API-06-008 仍会独立执行权限校验；此处不会以空列表伪装无权限结果。"
            data-testid="no-claim-read-alert"
          />

          <template v-else>
            <el-form label-position="top" @submit.prevent="applyCustomerFilter(true)">
              <div class="filter-grid">
                <el-form-item label="客户筛选（customer_id 服务端过滤）" :error="claimCustomerFilterHint">
                  <el-input v-model="claimCustomerFilter" clearable placeholder="客户 UUID（留空全部）" class="mono-input" @keyup.enter="applyCustomerFilter(true)" />
                </el-form-item>
                <el-form-item label="币种（仅筛选当前已加载数据）">
                  <el-input v-model="currencyClientFilter" clearable placeholder="如 CNY" style="width: 100%" />
                </el-form-item>
              </div>
              <div class="mb10">
                <el-space>
                  <el-button size="small" type="primary" plain :loading="approvedClaimsList.loading.value" @click="applyCustomerFilter(true)">查询</el-button>
                  <el-button size="small" link @click="claimCustomerFilter = ''; currencyClientFilter = ''; applyCustomerFilter(true)">重置</el-button>
                </el-space>
              </div>
            </el-form>

            <div class="direct-load mb10">
              <el-input v-model="directClaimIdInput" size="small" placeholder="或直接输入认领 ID 定位可用认领" class="mono-input" data-testid="direct-claim-input" />
              <el-button size="small" :disabled="!directClaimIdInput.trim()" data-testid="direct-claim-load" @click="loadClaimById(directClaimIdInput.trim(), false)">载入</el-button>
            </div>

            <el-alert v-if="urlClaimWarning" type="warning" :closable="true" show-icon :title="urlClaimWarning" class="mb10" data-testid="url-claim-warning" @close="urlClaimWarning = ''" />
            <FinErrorAlert v-if="urlClaimError" :error="urlClaimError" title="指定认领加载失败" @clear="urlClaimError = null" />
            <FinErrorAlert :error="approvedClaimsList.error.value" title="可用认领列表加载失败" @clear="approvedClaimsList.error.value = null" />

            <div class="sum-bar mb10" data-testid="approved-sum-bar">
              <span>当前页已加载可用未冻结余额合计（仅统计本页行）：</span>
              <strong class="mono text-primary">{{ pageAvailableSum }}</strong>
            </div>

            <el-table
              :data="displayedApprovedClaims"
              size="small"
              border
              max-height="460"
              highlight-current-row
              v-loading="approvedClaimsList.loading.value"
              empty-text="暂无已核实的可用认领"
              row-key="id"
              data-testid="approved-claims-table"
              @row-click="(row: FinRow) => selectClaim(row)"
            >
              <el-table-column label="认领编号" width="102">
                <template #default="{ row }">
                  <el-tooltip :content="`完整 ID：${strOrEmpty(row.id)}（点击复制）`" placement="top">
                    <span class="mono link-like" @click.stop="copyText(strOrEmpty(row.id))">{{ shortId(row.id) }}</span>
                  </el-tooltip>
                </template>
              </el-table-column>
              <el-table-column label="客户" min-width="120" show-overflow-tooltip>
                <template #default="{ row }">{{ lookups.customerLabel(row.customer_id) }}</template>
              </el-table-column>
              <el-table-column label="合同" min-width="110" show-overflow-tooltip>
                <template #default="{ row }">{{ row.contract_id ? lookups.contractLabel(row.contract_id) : '客户预收' }}</template>
              </el-table-column>
              <el-table-column label="币种" width="74">
                <template #default="{ row }">{{ receiptCurrencyMap[strOrEmpty(row.receipt_id)] || '…' }}</template>
              </el-table-column>
              <el-table-column label="可用未冻结金额" width="118">
                <template #default="{ row }">
                  <strong class="mono" :class="{ 'text-primary': cmpDecimal(claimAvailableText(row), '0') > 0 }">{{ claimAvailableText(row) }}</strong>
                </template>
              </el-table-column>
              <el-table-column label="核实 / 入账时间" min-width="132">
                <template #default="{ row }">
                  <div class="muted-xs">核实：{{ formatBeijingTime(row.verified_at) }}</div>
                  <div class="muted-xs">申请：{{ formatBeijingTime(row.created_at) }}</div>
                </template>
              </el-table-column>
              <el-table-column label="操作" width="124" fixed="right">
                <template #default="{ row }">
                  <el-button
                    size="small"
                    :type="strOrEmpty(row.id) === selectedClaimId ? 'primary' : 'default'"
                    :plain="strOrEmpty(row.id) !== selectedClaimId"
                    :disabled="cmpDecimal(claimAvailableText(row), '0') <= 0"
                    :title="cmpDecimal(claimAvailableText(row), '0') <= 0 ? '可用余额为 0，不可选择' : ''"
                    data-testid="claim-select-btn"
                    @click.stop="selectClaim(row as FinRow)"
                  >
                    选择
                  </el-button>
                  <el-button size="small" link type="primary" @click.stop="openClaimDetail(row as FinRow)">详情</el-button>
                </template>
              </el-table-column>
            </el-table>

            <div class="pager-bar mt10">
              <span class="muted-sm">第 {{ approvedClaimsList.pageIndex.value }} 页 · 本页 {{ approvedClaimsList.rows.value.length }} 条（接口不返回总数）</span>
              <el-space>
                <el-button size="small" :disabled="approvedClaimsList.cursorStack.value.length === 0 || approvedClaimsList.loading.value" data-testid="claims-prev-btn" @click="approvedClaimsList.prev({ status: 'approved', ...(claimCustomerFilter.trim() ? { customer_id: claimCustomerFilter.trim() } : {}) }).then(loadCurrenciesForRows)">上一页</el-button>
                <el-button size="small" :disabled="!approvedClaimsList.hasMore.value || approvedClaimsList.loading.value" data-testid="claims-next-btn" @click="approvedClaimsList.next({ status: 'approved', ...(claimCustomerFilter.trim() ? { customer_id: claimCustomerFilter.trim() } : {}) }).then(loadCurrenciesForRows)">下一页</el-button>
              </el-space>
            </div>
          </template>
        </el-card>
      </el-col>

      <!-- 右栏：应收勾选及分配表 -->
      <el-col :xs="24" :lg="15">
        <el-card shadow="never" class="full-card" data-testid="allocate-right-panel">
          <template #header>
            <div class="card-head">
              <strong>应收勾选及分配表</strong>
              <el-space v-if="selectedClaimId">
                <el-button size="small" plain type="primary" @click="focusLedgerForClaim(selectedClaimId)">查看该认领核销台账</el-button>
                <el-button size="small" link @click="clearSelectedClaim">取消选择</el-button>
              </el-space>
            </div>
          </template>

          <el-alert
            v-if="!canAllocate"
            type="warning"
            :closable="false"
            show-icon
            title="当前角色无核销分配权限（API-06-008 / fin_allocation:allocate）"
            description="下方仅展示台账只读信息（若具权限），核销提交按钮已隐藏。"
            class="mb10"
            data-testid="no-allocate-perm-alert"
          />

          <el-empty
            v-if="!selectedClaimId"
            description="请在左侧选择一笔“可用未冻结金额 > 0”的已核实认领，或通过 URL /finance/allocations?claim_id=…&ar_id=… 进入"
            :image-size="86"
            data-testid="allocation-empty-select"
          />
          <ClaimAllocatePanel
            v-else-if="canAllocate"
            :key="panelKey"
            :claim-id="selectedClaimId"
            :preselect-ar-id="preselectArId || undefined"
            @submitted="onAllocated"
          />
        </el-card>
      </el-col>
    </el-row>

    <!-- 下方台账与分摊明细 -->
    <el-card shadow="never" data-testid="allocations-bottom-card">
      <el-tabs v-model="activeTab" data-testid="allocations-tabs">
        <el-tab-pane label="资金核销单台账（API-06-052）" name="allocations">
          <el-alert
            v-if="!canAllocList"
            type="warning"
            :closable="false"
            show-icon
            title="当前角色无资金核销单列表权限（API-06-052）"
          />
          <template v-else>
            <el-form inline label-position="top" class="mb6" @submit.prevent="applyLedgerFilters(true)">
              <el-form-item label="认领 ID（claim_id 服务端过滤）">
                <el-input v-model="ledgerClaimFilter" clearable placeholder="认领 UUID" style="width: 270px" class="mono-input" data-testid="ledger-claim-filter" @keyup.enter="applyLedgerFilters(true)" />
              </el-form-item>
              <el-form-item label="应收单头 ID（ar_id 服务端过滤）">
                <el-input v-model="ledgerArFilter" clearable placeholder="应收单头 UUID（非 ar_line_id）" style="width: 270px" class="mono-input" @keyup.enter="applyLedgerFilters(true)" />
              </el-form-item>
              <el-form-item label="类型标识（仅筛选当前已加载数据）">
                <el-select v-model="kindClientFilter" style="width: 210px" data-testid="ledger-kind-filter">
                  <el-option label="全部（正向 + 反核销）" value="all" />
                  <el-option label="正向核销" value="positive" />
                  <el-option label="反核销（冲回）" value="reversal" />
                </el-select>
              </el-form-item>
              <el-form-item>
                <el-button type="primary" plain :loading="ledgerList.loading.value" data-testid="ledger-search-btn" @click="applyLedgerFilters(true)">查询台账</el-button>
              </el-form-item>
            </el-form>
            <el-alert v-if="ledgerFilterHint" type="warning" :closable="true" show-icon :title="ledgerFilterHint" class="mb10" @close="ledgerFilterHint = ''" />
            <p class="muted-sm mb8">
              反核销派生态（有效 / 部分冲回 / 全冲回）按当前已加载本页台账行中的负向冲回行计算；点击“反核销”后弹窗将按同认领同应收全量拉取已冲回额做精确上限校验。反核销只写财务冲正，不生成银行退款。
            </p>

            <FinErrorAlert :error="ledgerList.error.value" title="核销台账加载失败" @clear="ledgerList.error.value = null" />

            <el-table
              :data="displayedLedgerRows"
              size="small"
              border
              stripe
              v-loading="ledgerList.loading.value"
              empty-text="暂无核销单台账记录"
              row-key="id"
              data-testid="allocations-ledger-table"
              @row-click="(row: FinRow) => openAllocationDetail(row)"
            >
              <el-table-column label="核销单号 allocation_no" min-width="150" show-overflow-tooltip>
                <template #default="{ row }"><strong class="mono">{{ strOrEmpty(row.allocation_no) || shortId(row.id) }}</strong></template>
              </el-table-column>
              <el-table-column label="类型标识" width="132">
                <template #default="{ row }">
                  <el-tag v-if="allocationKind(row) === 'positive'" type="success" size="small">正向核销</el-tag>
                  <el-tag v-else-if="allocationKind(row) === 'reversal'" type="danger" size="small">反核销（冲回）</el-tag>
                  <el-tag v-else type="info" size="small">其他标识</el-tag>
                </template>
              </el-table-column>
              <el-table-column label="认领 / 应收" min-width="132">
                <template #default="{ row }">
                  <div class="muted-xs mono">认领：{{ shortId(row.claim_id) }}</div>
                  <div class="muted-xs mono">应收：{{ shortId(row.ar_id) }}</div>
                </template>
              </el-table-column>
              <el-table-column label="金额" width="112" align="right">
                <template #default="{ row }">
                  <strong class="mono" :class="{ 'neg-amount': cmpDecimal(strOrEmpty(row.amount) || '0', '0') < 0 }">{{ strOrEmpty(row.amount) }}</strong>
                </template>
              </el-table-column>
              <el-table-column label="入账开放期" min-width="132">
                <template #default="{ row }">{{ periodText(row.period_id) }}</template>
              </el-table-column>
              <el-table-column label="核销时间" min-width="140">
                <template #default="{ row }">{{ formatBeijingTime(row.booked_at) }}</template>
              </el-table-column>
              <el-table-column label="核销人" width="100">
                <template #default="{ row }">{{ lookups.employeeName(row.operator_id) }}</template>
              </el-table-column>
              <el-table-column label="反核销派生态" width="138">
                <template #default="{ row }">
                  <template v-if="allocationKind(row) === 'positive'">
                    <el-tooltip :content="`按当前已加载本页台账派生：累计已冲回 ${derivedInfo(row).reversedAmount}；完整判定以服务端为准`" placement="top">
                      <el-tag :type="derivedTone(row)" size="small">{{ derivedLabel(row) }}</el-tag>
                    </el-tooltip>
                    <div v-if="derivedInfo(row).state !== 'valid'" class="muted-xs">已冲 {{ derivedInfo(row).reversedAmount }}</div>
                  </template>
                  <span v-else-if="allocationKind(row) === 'reversal'" class="muted-xs">冲回原单 {{ shortId(row.original_id) }}</span>
                  <span v-else>—</span>
                </template>
              </el-table-column>
              <el-table-column label="审批依据" min-width="106">
                <template #default="{ row }">
                  <el-tooltip v-if="row.approval_id" :content="strOrEmpty(row.approval_id)" placement="top">
                    <span class="mono link-like" @click.stop="copyText(strOrEmpty(row.approval_id))">{{ shortId(row.approval_id) }}</span>
                  </el-tooltip>
                  <span v-else>—</span>
                </template>
              </el-table-column>
              <el-table-column label="操作" width="156" fixed="right">
                <template #default="{ row }">
                  <el-button size="small" link type="primary" data-testid="alloc-detail-btn" @click.stop="openAllocationDetail(row as FinRow)">明细</el-button>
                  <template v-if="canReverse && canReverseRow(row as FinRow)">
                    <el-tooltip :disabled="!reverseDisabledReason(row as FinRow)" :content="reverseDisabledReason(row as FinRow)" placement="top">
                      <span>
                        <el-button
                          size="small"
                          type="warning"
                          link
                          :disabled="Boolean(reverseDisabledReason(row as FinRow))"
                          data-testid="reverse-open-btn"
                          @click.stop="openReverse(row as FinRow)"
                        >
                          反核销
                        </el-button>
                      </span>
                    </el-tooltip>
                  </template>
                </template>
              </el-table-column>
            </el-table>

            <div class="pager-bar mt10">
              <span class="muted-sm">游标分页：第 {{ ledgerList.pageIndex.value }} 页 · 本页 {{ ledgerList.rows.value.length }} 条 · {{ ledgerList.hasMore.value ? '还有下一页' : '已到末页' }}（接口不返回总数）</span>
              <el-space>
                <el-button size="small" :disabled="ledgerList.cursorStack.value.length === 0 || ledgerList.loading.value" data-testid="ledger-prev-btn" @click="ledgerList.prev(serverLedgerFilters())">上一页</el-button>
                <el-button size="small" :disabled="!ledgerList.hasMore.value || ledgerList.loading.value" data-testid="ledger-next-btn" @click="ledgerList.next(serverLedgerFilters())">下一页</el-button>
              </el-space>
            </div>
          </template>
        </el-tab-pane>

        <el-tab-pane label="核销分摊明细（API-06-053）" name="lines">
          <el-alert
            v-if="!canLineList"
            type="warning"
            :closable="false"
            show-icon
            title="当前角色无核销分摊明细列表权限（API-06-053）"
            data-testid="no-line-list-alert"
          />
          <template v-else>
            <el-form inline label-position="top" class="mb6" @submit.prevent="applyLineFilters(true)">
              <el-form-item label="核销单 ID（allocation_id 服务端过滤）">
                <el-input v-model="lineAllocFilter" clearable placeholder="fin_allocation.id（UUID）" style="width: 280px" class="mono-input" @keyup.enter="applyLineFilters(true)" />
              </el-form-item>
              <el-form-item label="合同分摊行 ID（ar_line_id 服务端过滤）">
                <el-input v-model="lineArLineFilter" clearable placeholder="fin_ar_line.id（UUID）" style="width: 280px" class="mono-input" @keyup.enter="applyLineFilters(true)" />
              </el-form-item>
              <el-form-item>
                <el-button type="primary" plain :loading="linesList.loading.value" @click="applyLineFilters(true)">查询明细</el-button>
              </el-form-item>
            </el-form>
            <el-alert v-if="lineFilterHint" type="warning" :closable="true" show-icon :title="lineFilterHint" class="mb10" @close="lineFilterHint = ''" />
            <FinErrorAlert :error="linesList.error.value" title="核销分摊明细加载失败" @clear="linesList.error.value = null" />

            <el-table
              :data="linesList.rows.value"
              size="small"
              border
              stripe
              v-loading="linesList.loading.value"
              empty-text="暂无核销分摊明细"
              row-key="id"
              data-testid="allocation-lines-table"
              @row-click="(row: FinRow) => openStandaloneLine(row)"
            >
              <el-table-column label="明细 ID" min-width="106">
                <template #default="{ row }"><span class="mono">{{ shortId(row.id) }}</span></template>
              </el-table-column>
              <el-table-column label="核销单 allocation_id" min-width="120">
                <template #default="{ row }"><span class="mono">{{ shortId(row.allocation_id) }}</span></template>
              </el-table-column>
              <el-table-column label="分摊行 ar_line_id" min-width="120">
                <template #default="{ row }"><span class="mono">{{ shortId(row.ar_line_id) }}</span></template>
              </el-table-column>
              <el-table-column label="关联原明细 original_id" min-width="126">
                <template #default="{ row }"><span class="mono">{{ row.original_id ? shortId(row.original_id) : '—' }}</span></template>
              </el-table-column>
              <el-table-column label="金额 amount" width="112" align="right">
                <template #default="{ row }"><span class="mono" :class="{ 'neg-amount': cmpDecimal(strOrEmpty(row.amount) || '0', '0') < 0 }">{{ strOrEmpty(row.amount) }}</span></template>
              </el-table-column>
              <el-table-column label="税额 tax_amount" width="104" align="right">
                <template #default="{ row }"><span class="mono">{{ textOrDash(row.tax_amount) }}</span></template>
              </el-table-column>
              <el-table-column label="basis 依据" min-width="180" show-overflow-tooltip>
                <template #default="{ row }"><span class="muted-xs">{{ basisSummary(row.basis) }}</span></template>
              </el-table-column>
              <el-table-column label="操作" width="84" fixed="right">
                <template #default="{ row }">
                  <el-button size="small" link type="primary" @click.stop="openStandaloneLine(row as FinRow)">078 详情</el-button>
                </template>
              </el-table-column>
            </el-table>

            <div class="pager-bar mt10">
              <span class="muted-sm">第 {{ linesList.pageIndex.value }} 页 · 本页 {{ linesList.rows.value.length }} 条 · {{ linesList.hasMore.value ? '还有下一页' : '已到末页' }}</span>
              <el-space>
                <el-button size="small" :disabled="linesList.cursorStack.value.length === 0 || linesList.loading.value" @click="linesList.prev(serverLineFilters())">上一页</el-button>
                <el-button size="small" :disabled="!linesList.hasMore.value || linesList.loading.value" @click="linesList.next(serverLineFilters())">下一页</el-button>
              </el-space>
            </div>
          </template>
        </el-tab-pane>
      </el-tabs>
    </el-card>

    <!-- 核销单详情抽屉（077 + 053 + 078） -->
    <el-drawer v-model="allocDrawer" title="资金核销单详情（API-06-077）" size="720px" data-testid="allocation-detail-drawer">
      <div v-loading="allocDetailLoading" class="drawer-body">
        <FinErrorAlert v-if="allocDetailError" :error="allocDetailError" title="核销单详情加载失败" />
        <template v-if="allocDetail">
          <el-descriptions :column="2" border size="small" class="mb12">
            <el-descriptions-item label="核销单号 allocation_no">{{ textOrDash(allocDetail.allocation_no) }}</el-descriptions-item>
            <el-descriptions-item label="row_version">{{ strOrEmpty(allocDetail.row_version) }}</el-descriptions-item>
            <el-descriptions-item label="类型标识">
              <el-tag v-if="allocationKind(allocDetail) === 'positive'" type="success" size="small">正向核销</el-tag>
              <el-tag v-else-if="allocationKind(allocDetail) === 'reversal'" type="danger" size="small">反核销（冲回）</el-tag>
              <el-tag v-else type="info" size="small">其他标识</el-tag>
            </el-descriptions-item>
            <el-descriptions-item label="金额 amount"><strong class="mono" :class="{ 'neg-amount': cmpDecimal(strOrEmpty(allocDetail.amount) || '0', '0') < 0 }">{{ strOrEmpty(allocDetail.amount) }}</strong></el-descriptions-item>
            <el-descriptions-item label="认领 claim_id" :span="2"><span class="mono">{{ strOrEmpty(allocDetail.claim_id) }}</span></el-descriptions-item>
            <el-descriptions-item label="应收 ar_id" :span="2"><span class="mono">{{ strOrEmpty(allocDetail.ar_id) }}</span></el-descriptions-item>
            <el-descriptions-item label="入账开放期">{{ periodText(allocDetail.period_id) }}</el-descriptions-item>
            <el-descriptions-item label="关联原单 original_id"><span class="mono">{{ allocDetail.original_id ? shortId(allocDetail.original_id) : '—' }}</span></el-descriptions-item>
            <el-descriptions-item label="核销时间 booked_at">{{ formatBeijingTime(allocDetail.booked_at) }}</el-descriptions-item>
            <el-descriptions-item label="核销人 operator_id">{{ lookups.employeeName(allocDetail.operator_id) }}</el-descriptions-item>
            <el-descriptions-item label="复核人 reviewer_id">{{ allocDetail.reviewer_id ? lookups.employeeName(allocDetail.reviewer_id) : '—' }}</el-descriptions-item>
            <el-descriptions-item label="审批单 approval_id"><span class="mono">{{ strOrEmpty(allocDetail.approval_id) || '—' }}</span></el-descriptions-item>
            <el-descriptions-item label="冲回原因 reason" :span="2">{{ textOrDash(allocDetail.reason) }}</el-descriptions-item>
            <el-descriptions-item label="创建时间">{{ formatBeijingTime(allocDetail.created_at) }}</el-descriptions-item>
            <el-descriptions-item label="更新时间">{{ formatBeijingTime(allocDetail.updated_at) }}</el-descriptions-item>
            <el-descriptions-item label="核销单 UUID" :span="2"><span class="mono">{{ strOrEmpty(allocDetail.id) }}</span></el-descriptions-item>
          </el-descriptions>

          <el-alert
            v-if="allocationKind(allocDetail) === 'reversal' || allocationKind(allocDetail) === 'positive'"
            type="info"
            :closable="false"
            class="mb10"
            title="财务冲正与提成口径说明"
            description="反核销仅记录财务冲正事实并恢复原认领可用额/原应收未收，不代表发生银行退款、不生成退款记录；原提成方案差额将在业绩提成模块启用后按其原时序规则重算（本批不直接修改提成台账）。"
          />

          <div class="section-title">核销分摊明细（API-06-053 · fin_allocation_line）</div>
          <el-alert v-if="!canLineList" type="warning" :closable="false" title="当前角色无分摊明细查询权限（API-06-053）" class="mb8" />
          <FinErrorAlert v-if="allocLinesError" :error="allocLinesError" title="分摊明细加载失败" />
          <el-table v-else :data="allocLines" size="small" border v-loading="allocLinesLoading" empty-text="暂无分摊明细" data-testid="drawer-alloc-lines-table" @row-click="(r: FinRow) => openLineDetailInDrawer(r)">
            <el-table-column label="明细 ID" width="104">
              <template #default="{ row }"><span class="mono">{{ shortId(row.id) }}</span></template>
            </el-table-column>
            <el-table-column label="ar_line_id" min-width="110">
              <template #default="{ row }"><span class="mono">{{ shortId(row.ar_line_id) }}</span></template>
            </el-table-column>
            <el-table-column label="金额" width="96" align="right">
              <template #default="{ row }"><span class="mono">{{ strOrEmpty(row.amount) }}</span></template>
            </el-table-column>
            <el-table-column label="税额" width="88" align="right">
              <template #default="{ row }"><span class="mono">{{ textOrDash(row.tax_amount) }}</span></template>
            </el-table-column>
            <el-table-column label="原明细 original_id" width="110">
              <template #default="{ row }"><span class="mono">{{ row.original_id ? shortId(row.original_id) : '—' }}</span></template>
            </el-table-column>
            <el-table-column label="basis">
              <template #default="{ row }"><span class="muted-xs">{{ basisSummary(row.basis) }}</span></template>
            </el-table-column>
          </el-table>
          <p v-if="allocLinesTruncated" class="muted-xs mt6">分摊明细超过 100 条加载上限，请前往下方「核销分摊明细」页签按核销单 ID 分页查看。</p>

          <div v-if="lineDetail || lineDetailError || lineDetailLoading" class="mt12" v-loading="lineDetailLoading" data-testid="line-detail-box">
            <div class="section-title">分摊明细行详情（API-06-078）</div>
            <FinErrorAlert v-if="lineDetailError" :error="lineDetailError" title="明细行详情失败" />
            <el-descriptions v-if="lineDetail" :column="2" border size="small">
              <el-descriptions-item label="明细 ID" :span="2"><span class="mono">{{ strOrEmpty(lineDetail.id) }}</span></el-descriptions-item>
              <el-descriptions-item label="allocation_id"><span class="mono">{{ shortId(lineDetail.allocation_id) }}</span></el-descriptions-item>
              <el-descriptions-item label="ar_line_id"><span class="mono">{{ shortId(lineDetail.ar_line_id) }}</span></el-descriptions-item>
              <el-descriptions-item label="金额">{{ strOrEmpty(lineDetail.amount) }}</el-descriptions-item>
              <el-descriptions-item label="税额">{{ textOrDash(lineDetail.tax_amount) }}</el-descriptions-item>
              <el-descriptions-item label="original_id"><span class="mono">{{ lineDetail.original_id ? shortId(lineDetail.original_id) : '—' }}</span></el-descriptions-item>
              <el-descriptions-item label="row_version">{{ strOrEmpty(lineDetail.row_version) }}</el-descriptions-item>
              <el-descriptions-item label="basis" :span="2"><pre class="basis-pre">{{ JSON.stringify(lineDetail.basis, null, 2) }}</pre></el-descriptions-item>
            </el-descriptions>
          </div>

          <div class="mt12 drawer-actions">
            <el-button
              v-if="canReverse && canReverseRow(allocDetail) && derivedInfo(allocDetail).state !== 'reversed'"
              type="warning"
              data-testid="drawer-reverse-btn"
              @click="openReverse(allocDetail)"
            >
              反核销（API-06-009）
            </el-button>
          </div>
        </template>
      </div>
    </el-drawer>

    <!-- 认领详情抽屉（076） -->
    <el-drawer v-model="claimDrawer" title="认领详情（API-06-076）" size="600px" data-testid="alloc-claim-detail-drawer">
      <div v-loading="claimDrawerLoading">
        <FinErrorAlert v-if="claimDrawerError" :error="claimDrawerError" title="认领详情加载失败" />
        <el-descriptions v-if="claimDrawerRow" :column="2" border size="small">
          <el-descriptions-item label="认领 ID" :span="2"><span class="mono">{{ strOrEmpty(claimDrawerRow.id) }}</span></el-descriptions-item>
          <el-descriptions-item label="认领金额">{{ strOrEmpty(claimDrawerRow.amount) }}</el-descriptions-item>
          <el-descriptions-item label="可用未冻结金额"><strong class="mono text-primary">{{ claimAvailableText(claimDrawerRow) }}</strong></el-descriptions-item>
          <el-descriptions-item label="已核销 allocated">{{ strOrEmpty(claimDrawerRow.allocated) }}</el-descriptions-item>
          <el-descriptions-item label="冻结 frozen / 已退 refunded">{{ strOrEmpty(claimDrawerRow.frozen) }} / {{ strOrEmpty(claimDrawerRow.refunded) }}</el-descriptions-item>
          <el-descriptions-item label="客户">{{ lookups.customerLabel(claimDrawerRow.customer_id) }}</el-descriptions-item>
          <el-descriptions-item label="合同">{{ claimDrawerRow.contract_id ? lookups.contractLabel(claimDrawerRow.contract_id) : '客户预收' }}</el-descriptions-item>
          <el-descriptions-item label="核实人">{{ claimDrawerRow.reviewer_id ? lookups.employeeName(claimDrawerRow.reviewer_id) : '—' }}</el-descriptions-item>
          <el-descriptions-item label="核实时间">{{ formatBeijingTime(claimDrawerRow.verified_at) }}</el-descriptions-item>
          <el-descriptions-item label="row_version">{{ strOrEmpty(claimDrawerRow.row_version) }}</el-descriptions-item>
        </el-descriptions>
        <div v-if="claimDrawerRow && cmpDecimal(claimAvailableText(claimDrawerRow), '0') > 0" class="mt12">
          <el-button type="primary" @click="selectClaim(claimDrawerRow); claimDrawer = false">选择该认领进行核销</el-button>
        </div>
      </div>
    </el-drawer>

    <!-- 独立明细行详情抽屉（078） -->
    <el-drawer v-model="standaloneLineDrawer" title="核销分摊明细详情（API-06-078）" size="600px" data-testid="standalone-line-drawer">
      <div v-loading="standaloneLineLoading">
        <FinErrorAlert v-if="standaloneLineError" :error="standaloneLineError" title="明细行详情加载失败" />
        <el-descriptions v-if="standaloneLine" :column="2" border size="small">
          <el-descriptions-item label="明细 ID" :span="2"><span class="mono">{{ strOrEmpty(standaloneLine.id) }}</span></el-descriptions-item>
          <el-descriptions-item label="allocation_id" :span="2"><span class="mono">{{ strOrEmpty(standaloneLine.allocation_id) }}</span></el-descriptions-item>
          <el-descriptions-item label="ar_line_id" :span="2"><span class="mono">{{ strOrEmpty(standaloneLine.ar_line_id) }}</span></el-descriptions-item>
          <el-descriptions-item label="金额 amount">{{ strOrEmpty(standaloneLine.amount) }}</el-descriptions-item>
          <el-descriptions-item label="税额 tax_amount">{{ textOrDash(standaloneLine.tax_amount) }}</el-descriptions-item>
          <el-descriptions-item label="关联原明细 original_id" :span="2"><span class="mono">{{ strOrEmpty(standaloneLine.original_id) || '—' }}</span></el-descriptions-item>
          <el-descriptions-item label="row_version">{{ strOrEmpty(standaloneLine.row_version) }}</el-descriptions-item>
          <el-descriptions-item label="basis" :span="2"><pre class="basis-pre">{{ JSON.stringify(standaloneLine.basis, null, 2) }}</pre></el-descriptions-item>
        </el-descriptions>
      </div>
    </el-drawer>

    <ReverseAllocationDialog v-model="reverseVisible" :allocation="reverseTarget" @done="onReversed" />
  </div>
</template>

<style scoped>
.mb12 {
  margin-bottom: 12px;
}
.mb10 {
  margin-bottom: 10px;
}
.mb8 {
  margin-bottom: 8px;
}
.mb6 {
  margin-bottom: 6px;
}
.mt6 {
  margin-top: 6px;
}
.mt10 {
  margin-top: 10px;
}
.mt12 {
  margin-top: 12px;
}
.full-card {
  height: 100%;
}
.card-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}
.muted-sm {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.muted-xs {
  font-size: 11px;
  color: var(--el-text-color-secondary);
}
.mono {
  font-family: var(--hope-font-mono, monospace);
}
.mono-input :deep(input) {
  font-family: var(--hope-font-mono, monospace);
}
.filter-grid {
  display: grid;
  grid-template-columns: 1fr 130px;
  gap: 8px;
}
.direct-load {
  display: flex;
  gap: 6px;
}
.sum-bar {
  background: var(--el-fill-color-light);
  padding: 6px 10px;
  border-radius: 4px;
  font-size: 12px;
}
.text-primary {
  color: var(--el-color-primary);
}
.neg-amount {
  color: var(--el-color-danger);
}
.link-like {
  cursor: pointer;
  text-decoration: underline dotted;
}
.pager-bar {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}
.section-title {
  font-weight: 600;
  margin-bottom: 8px;
  font-size: 13px;
}
.drawer-actions {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}
.basis-pre {
  margin: 0;
  font-size: 11px;
  white-space: pre-wrap;
  word-break: break-all;
}
</style>
