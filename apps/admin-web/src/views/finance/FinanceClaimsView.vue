<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import FinStatusPill from '@/components/finance/FinStatusPill.vue'
import FinErrorAlert from '@/components/finance/FinErrorAlert.vue'
import FinConflictCard from '@/components/finance/FinConflictCard.vue'
import FinFileField from '@/components/finance/FinFileField.vue'
import FinActionDialog, { type FinActionKind, type FinActionTarget } from '@/components/finance/FinActionDialog.vue'
import {
  finApi,
  fetchLookup,
  findManyFinRecords,
  getFinRecord,
  downloadFinanceFile,
  saveBlobDownload,
  type FinRow,
} from '@/lib/apiFinance'
import { addDecimal, cmpDecimal, sumDecimals } from '@/lib/decimal'
import {
  IdempotencySession,
  claimAvailableText,
  formatBeijingTime,
  isUuid,
  payerDiffersFromCustomer,
  receiptFundSummary,
  strOrEmpty,
  validateClaimDraft,
} from '@/lib/financeRules'
import { ApiClientError } from '@/lib/http'
import { confirmDiscardIfDirty } from '@/lib/dialogs'
import { useSessionStore } from '@/stores/session'
import { useCursorList } from '@/composables/useCursorList'
import { useLookups } from '@/composables/useLookups'

const router = useRouter()
const session = useSessionStore()
const lookups = useLookups()

const canReceiptList = computed(() => session.can('API-06-050') || session.canResource('fin_receipt', 'list'))
const canReceiptRead = computed(() => session.can('API-06-075') || session.canResource('fin_receipt', 'read'))
const canAccountList = computed(() => session.can('API-06-048') || session.canResource('fin_bank_account', 'list'))
const canClaimList = computed(() => session.can('API-06-051') || session.canResource('fin_claim', 'list'))
const canClaimRead = computed(() => session.can('API-06-076') || session.canResource('fin_claim', 'read'))
const canCreateClaim = computed(() => session.can('API-06-007') || session.canResource('fin_claim', 'create'))
const canApprove = computed(() => session.can('API-06-028') || session.canResource('fin_claim', 'sm0612-1-a01'))
const canReject = computed(() => session.can('API-06-029') || session.canResource('fin_claim', 'sm0612-1-a02'))
const canRevoke = computed(() => session.can('API-06-030') || session.canResource('fin_claim', 'sm0612-1-a03'))
const canOpenAllocPage = computed(() => session.can('API-06-052') || session.canResource('fin_allocation', 'list'))

// AdminLayout 的 viewKey 绑定 route.fullPath：若用 router.replace 改 query 会整页重挂载并丢失草稿，
// 因此页内选择同步地址栏使用原生 history.replaceState，并通过 popstate 响应浏览器前进后退。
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

function receiptRowClassName({ row }: { row: FinRow }): string {
  return strOrEmpty(row.id) === strOrEmpty(selectedReceipt.value?.id) ? 'selected-receipt-row' : ''
}

// ---------------------------------------------------------------------------
// 左栏：到账记录（API-06-050 fin_receipt）
// ---------------------------------------------------------------------------
type QueueMode = 'active' | 'unclaimed' | 'partial' | 'claimed' | 'all'
const queueMode = ref<QueueMode>('active')
const accountFilter = ref('')
const tradeNoLocal = ref('')
const accounts = ref<FinRow[]>([])
const accountsError = ref<unknown | null>(null)

const unclaimedList = useCursorList('fin_receipt', 20, true)
const partialList = useCursorList('fin_receipt', 20, true)
const singleReceiptList = useCursorList('fin_receipt', 20, true)

const receiptClaimStats = ref<Record<string, { approved: string; pending: string; remaining: string }>>({})

function serverAccountFilter(): Record<string, string> {
  return accountFilter.value ? { account_id: accountFilter.value } : {}
}

async function loadUnclaimed(cursorReset = true) {
  if (!canReceiptList.value) return
  await unclaimedList.reload({ ...serverAccountFilter(), status: 'unclaimed' }, cursorReset)
}

async function loadPartial(cursorReset = true) {
  if (!canReceiptList.value) return
  await partialList.reload({ ...serverAccountFilter(), status: 'partial' }, cursorReset)
}

async function loadSingleReceipts(cursorReset = true) {
  if (!canReceiptList.value) return
  const f: Record<string, string> = { ...serverAccountFilter() }
  if (queueMode.value !== 'all') f.status = queueMode.value
  await singleReceiptList.reload(f, cursorReset)
}

const rawLeftRows = computed<FinRow[]>(() => {
  if (queueMode.value === 'active') return [...unclaimedList.rows.value, ...partialList.rows.value]
  return singleReceiptList.rows.value
})

const leftReceiptRows = computed<FinRow[]>(() => {
  const q = tradeNoLocal.value.trim()
  const filtered = q ? rawLeftRows.value.filter((r) => strOrEmpty(r.trade_no).includes(q)) : rawLeftRows.value
  return [...filtered].sort((a, b) => strOrEmpty(b.received_at).localeCompare(strOrEmpty(a.received_at)))
})

const leftLoading = computed(() =>
  queueMode.value === 'active'
    ? unclaimedList.loading.value || partialList.loading.value
    : singleReceiptList.loading.value,
)

const leftErrors = computed(() => {
  if (queueMode.value === 'active') return unclaimedList.error.value || partialList.error.value
  return singleReceiptList.error.value
})

async function loadLeftStats() {
  if (!canClaimList.value) {
    receiptClaimStats.value = {}
    return
  }
  const out: Record<string, { approved: string; pending: string; remaining: string }> = {}
  await Promise.all(
    rawLeftRows.value.map(async (r) => {
      const rid = strOrEmpty(r.id)
      if (!rid) return
      try {
        const res = await findManyFinRecords('fin_claim', { receipt_id: rid }, { maxItems: 200, hydrateDetails: false })
        const s = receiptFundSummary(strOrEmpty(r.amount) || '0', res.items)
        out[rid] = { approved: s.approved, pending: s.pending, remaining: s.remaining }
      } catch {
        out[rid] = { approved: '—', pending: '—', remaining: '—' }
      }
    }),
  )
  receiptClaimStats.value = out
}

async function reloadLeftAll(reset = false) {
  if (!canReceiptList.value) return
  if (queueMode.value === 'active') {
    await Promise.all([loadUnclaimed(reset), loadPartial(reset)])
  } else {
    await loadSingleReceipts(reset)
  }
  await loadLeftStats()
}

const poolSummary = computed(() => {
  const rows = leftReceiptRows.value
  const totalAmount = sumDecimals(rows.map((r) => strOrEmpty(r.amount) || '0'))
  let remainingSum = '0'
  let hasRemain = false
  for (const r of rows) {
    const s = receiptClaimStats.value[strOrEmpty(r.id)]
    if (s && isFiniteDecimal(s.remaining)) {
      remainingSum = addDecimal(remainingSum, s.remaining)
      hasRemain = true
    }
  }
  return { count: rows.length, totalAmount, remainingSum, hasRemain }
})

function isFiniteDecimal(v: string): boolean {
  return /^-?\d+(\.\d+)?$/.test(v)
}

function claimStatText(r: FinRow, key: 'approved' | 'pending' | 'remaining'): string {
  if (!canClaimList.value) return '—'
  const s = receiptClaimStats.value[strOrEmpty(r.id)]
  return s ? s[key] : '加载中'
}

async function loadAccounts() {
  if (!canAccountList.value) return
  try {
    const res = await findManyFinRecords('fin_bank_account', {}, { maxItems: 100, hydrateDetails: true })
    accounts.value = res.items
  } catch (err) {
    accountsError.value = err
  }
}

function accountLabel(aid: unknown): string {
  const s = strOrEmpty(aid)
  const found = accounts.value.find((a) => strOrEmpty(a.id) === s)
  if (!found) return s ? shortId(s) : '—'
  return `${strOrEmpty(found.code)} · ${strOrEmpty(found.institution)}`
}

// ---------------------------------------------------------------------------
// 选中到账 + 认领申请
// ---------------------------------------------------------------------------
const selectedReceipt = ref<FinRow | null>(null)
const selectedReceiptLoading = ref(false)
const selectedReceiptError = ref<unknown | null>(null)

const receiptClaims = ref<FinRow[]>([])
const receiptClaimsTruncated = ref(false)
const receiptClaimsLoading = ref(false)
const receiptClaimsError = ref<unknown | null>(null)

const fundSummary = computed(() =>
  receiptFundSummary(strOrEmpty(selectedReceipt.value?.amount) || '0', receiptClaims.value),
)

const claimForm = reactive({
  customer_id: '',
  contract_id: '',
  amount: '',
  proof_id: '',
  proxyChecked: false,
})

const customerNameManual = ref('')
const manualCustomerMode = ref(false)
const manualContractMode = ref(false)
const contractOptions = ref<FinRow[]>([])
const contractLookupLoading = ref(false)
const contractLookupForbidden = ref(false)
const contractLookupNote = ref('')

const claimErr = ref<unknown | null>(null)
const claimLocalError = ref('')
const claimWarnings = ref<string[]>([])
const claimFieldErrors = ref<Record<string, string>>({})
const submitting = ref(false)
const idem = new IdempotencySession()

const conflictVisible = ref(false)
const conflictRows = ref<{ local: Array<{ label: string; value: string }>; server: Array<{ label: string; value: string }> }>({
  local: [],
  server: [],
})

const isFormDirty = computed(
  () =>
    Boolean(claimForm.customer_id.trim() || claimForm.contract_id.trim() || claimForm.proof_id.trim() || claimForm.proxyChecked) ||
    (claimForm.amount.trim() !== '' && claimForm.amount.trim() !== fundSummary.value.remaining),
)

const selectedAccountEntityId = computed(() => {
  if (!selectedReceipt.value) return ''
  const aid = strOrEmpty(selectedReceipt.value.account_id)
  const acc = accounts.value.find((a) => strOrEmpty(a.id) === aid)
  return strOrEmpty(acc?.entity_id)
})

watch(selectedAccountEntityId, () => {
  void loadContractOptions()
})

const customerNameFromList = computed(() => {
  const cid = claimForm.customer_id.trim()
  return lookups.customerNameMap.value.get(cid) || ''
})

const effectiveCustomerName = computed(() => customerNameManual.value.trim() || customerNameFromList.value)

const payerDiffers = computed(() => {
  if (!selectedReceipt.value) return false
  const name = effectiveCustomerName.value
  if (!name) return false
  return payerDiffersFromCustomer(strOrEmpty(selectedReceipt.value.payer), name)
})

const isProxyRequired = computed(() => claimForm.proxyChecked || payerDiffers.value)

watch(
  () => claimForm.customer_id,
  (cid) => {
    const mapped = lookups.customerNameMap.value.get(cid.trim())
    customerNameManual.value = mapped || ''
    claimForm.contract_id = ''
    void loadContractOptions()
  },
)

async function loadContractOptions() {
  contractOptions.value = []
  contractLookupForbidden.value = false
  contractLookupNote.value = ''
  const cid = claimForm.customer_id.trim()
  if (!isUuid(cid)) return
  contractLookupLoading.value = true
  try {
    const res = await fetchLookup('ct-contract', { customer_id: cid, ...(selectedAccountEntityId.value ? { entity_id: selectedAccountEntityId.value } : {}) })
    if (res.forbidden) {
      contractLookupForbidden.value = true
      manualContractMode.value = true
      contractLookupNote.value = '当前角色无合同台账列表权限，请手工填写该客户名下合同 UUID（或留空归属客户预收），服务端将独立校验客户、主体与币种一致性。'
      return
    }
    contractLookupNote.value = ''
    // ct-contract list_cols 若返回 currency 则前端先隐藏币种不符项；未返回时展示由服务端终检。
    const currency = strOrEmpty(selectedReceipt.value?.currency).toUpperCase()
    contractOptions.value = res.items.filter((c) => {
      const cc = strOrEmpty(c.currency).toUpperCase()
      return !cc || !currency || cc === currency
    })
  } finally {
    contractLookupLoading.value = false
  }
}

function contractOptionLabel(c: FinRow): string {
  const no = strOrEmpty(c.contract_no || c.title || c.id)
  const cc = strOrEmpty(c.currency)
  const ss = strOrEmpty(c.sign_state)
  return `${no}${cc ? ` · ${cc}` : ''}${ss ? ` · ${ss}` : ''}（${shortId(c.id)}）`
}

async function loadReceiptClaims() {
  const rid = strOrEmpty(selectedReceipt.value?.id)
  receiptClaims.value = []
  receiptClaimsTruncated.value = false
  receiptClaimsError.value = null
  if (!rid || !canClaimList.value) return
  receiptClaimsLoading.value = true
  try {
    const res = await findManyFinRecords('fin_claim', { receipt_id: rid }, { maxItems: 200, hydrateDetails: true })
    receiptClaims.value = res.items
    receiptClaimsTruncated.value = res.truncated
  } catch (err) {
    receiptClaimsError.value = err
  } finally {
    receiptClaimsLoading.value = false
  }
}

async function refreshSelectedReceiptDetail() {
  const rid = strOrEmpty(selectedReceipt.value?.id)
  if (!rid) return
  try {
    selectedReceipt.value = await getFinRecord('fin_receipt', rid)
  } catch {
    // 保留当前视图，由后续显式操作报错
  }
}

async function applyReceiptDetail(r: FinRow, resetForm: boolean) {
  selectedReceipt.value = r
  selectedReceiptError.value = null
  claimErr.value = null
  conflictVisible.value = false
  claimLocalError.value = ''
  claimFieldErrors.value = {}
  claimWarnings.value = []
  if (resetForm) {
    claimForm.customer_id = ''
    claimForm.contract_id = ''
    claimForm.proof_id = ''
    claimForm.proxyChecked = false
    customerNameManual.value = ''
    idem.rotate()
  }
  await loadReceiptClaims()
  if (resetForm || !claimForm.amount.trim()) {
    claimForm.amount = fundSummary.value.remaining === '0' ? '' : fundSummary.value.remaining
  }
  // 默认右下认领列表按当前到账 receipt_id 过滤（服务端 051 支持 receipt_id Query）
  claimScope.value = 'receipt'
  claimStatusFilter.value = ''
  await claimsList.reload(buildClaimListFilters(), true)
}

async function selectReceipt(row: FinRow) {
  const rid = strOrEmpty(row.id)
  if (!rid) return
  if (rid === strOrEmpty(selectedReceipt.value?.id)) return
  if (!(await confirmDiscardIfDirty(isFormDirty.value))) return
  await loadReceiptById(rid)
}

async function loadReceiptById(rid: string) {
  selectedReceiptLoading.value = true
  selectedReceiptError.value = null
  try {
    const r = await getFinRecord('fin_receipt', rid)
    await applyReceiptDetail(r, true)
    replaceUrlQuery({ receipt_id: rid })
  } catch (err) {
    selectedReceipt.value = null
    selectedReceiptError.value = err
    receiptClaims.value = []
    claimScope.value = 'all'
    await claimsList.reload(buildClaimListFilters(), true)
  } finally {
    selectedReceiptLoading.value = false
  }
}

function clearSelection() {
  selectedReceipt.value = null
  receiptClaims.value = []
  claimForm.customer_id = ''
  claimForm.contract_id = ''
  claimForm.amount = ''
  claimForm.proof_id = ''
  claimForm.proxyChecked = false
  conflictVisible.value = false
  replaceUrlQuery({ receipt_id: null })
}

async function submitClaim() {
  claimLocalError.value = ''
  claimWarnings.value = []
  claimFieldErrors.value = {}
  claimErr.value = null
  conflictVisible.value = false
  if (submitting.value || !selectedReceipt.value) return

  const validation = validateClaimDraft(
    {
      customer_id: claimForm.customer_id,
      contract_id: claimForm.contract_id,
      amount: claimForm.amount,
      proof_id: claimForm.proof_id,
      proxyChecked: claimForm.proxyChecked,
    },
    {
      payer: strOrEmpty(selectedReceipt.value.payer),
      customerName: effectiveCustomerName.value || undefined,
      receiptAmount: strOrEmpty(selectedReceipt.value.amount) || undefined,
      remainingClaimable: receiptClaimsTruncated.value ? undefined : fundSummary.value.remaining,
    },
  )
  claimWarnings.value = validation.warnings
  claimFieldErrors.value = validation.errors
  if (!validation.ok || !validation.body) {
    claimLocalError.value = Object.values(validation.errors)[0] || '请修正认领表单后重试'
    return
  }

  const receiptId = strOrEmpty(selectedReceipt.value.id)
  const rv = Number(selectedReceipt.value.row_version) || 1
  submitting.value = true
  try {
    await finApi.createClaim(receiptId, validation.body, rv, idem.key)
    idem.noteOutcome()
    ElMessage.success('认领申请已提交（pending 待核实），申请金额已计入待核实申请占用')
    await refreshSelectedReceiptDetail()
    await loadReceiptClaims()
    claimForm.amount = fundSummary.value.remaining === '0' ? '' : fundSummary.value.remaining
    claimForm.proof_id = ''
    claimForm.proxyChecked = false
    claimForm.contract_id = ''
    claimScope.value = 'receipt'
    await Promise.all([claimsList.reload(buildClaimListFilters(), true), loadLeftStats(), reloadLeftSoft()])
  } catch (err) {
    claimErr.value = err
    idem.noteOutcome(err)
    if (err instanceof ApiClientError && err.status === 412) {
      await showClaimConflict()
    }
  } finally {
    submitting.value = false
  }
}

async function reloadLeftSoft() {
  if (!canReceiptList.value) return
  if (queueMode.value === 'active') {
    await Promise.all([unclaimedList.reload({ ...serverAccountFilter(), status: 'unclaimed' }, false), partialList.reload({ ...serverAccountFilter(), status: 'partial' }, false)])
  } else {
    await singleReceiptList.reload({ ...serverAccountFilter(), ...(queueMode.value !== 'all' ? { status: queueMode.value } : {}) }, false)
  }
}

async function showClaimConflict() {
  conflictVisible.value = true
  conflictRows.value = {
    local: [
      { label: '本地 If-Match 版本（fin_receipt）', value: String(selectedReceipt.value?.row_version ?? '—') },
      { label: '本次申请认领金额', value: claimForm.amount || '—' },
      { label: '归属客户 customer_id', value: claimForm.customer_id || '—' },
      { label: '指定合同 contract_id', value: claimForm.contract_id || '客户预收（留空）' },
      { label: '代付标记 / 关系证明', value: `${claimForm.proxyChecked ? '已勾选代付' : '未勾选代付'} / ${claimForm.proof_id || '无文件'}` },
    ],
    server: [],
  }
  try {
    const fresh = await getFinRecord('fin_receipt', strOrEmpty(selectedReceipt.value?.id))
    conflictRows.value.server = [
      { label: '服务端最新 row_version', value: String(fresh.row_version) },
      { label: '最新状态 status', value: strOrEmpty(fresh.status) },
      { label: '到账金额 amount', value: strOrEmpty(fresh.amount) },
      { label: '付款人 payer', value: strOrEmpty(fresh.payer) },
    ]
  } catch (err) {
    conflictRows.value.server = [{ label: '读取服务端最新到账失败', value: err instanceof Error ? err.message : String(err) }]
  }
}

async function onConflictReload() {
  conflictVisible.value = false
  if (!selectedReceipt.value) return
  await loadReceiptById(strOrEmpty(selectedReceipt.value.id))
  ElMessage.info('已放弃本次未提交修改并加载服务端最新到账版本')
}

async function onConflictKeepLocal() {
  if (!selectedReceipt.value) return
  try {
    const fresh = await getFinRecord('fin_receipt', strOrEmpty(selectedReceipt.value.id))
    selectedReceipt.value = fresh
    conflictVisible.value = false
    claimErr.value = null
    ElMessage.info(`已将 If-Match 基线刷新为最新 row_version=${String(fresh.row_version)}，表单草稿已完整保留，请核对后手动再次提交`)
  } catch (err) {
    claimErr.value = err
  }
}

// ---------------------------------------------------------------------------
// 下方「已认领及剩余」：资金条 + 认领申请列表（API-06-051）+ 详情（API-06-076）
// ---------------------------------------------------------------------------
const claimScope = ref<'receipt' | 'all'>('all')
const claimStatusFilter = ref('')
const claimsList = useCursorList('fin_claim', 20, true)

function buildClaimListFilters(): Record<string, string> {
  const f: Record<string, string> = {}
  if (claimScope.value === 'receipt' && selectedReceipt.value) f.receipt_id = strOrEmpty(selectedReceipt.value.id)
  if (claimStatusFilter.value) f.status = claimStatusFilter.value
  return f
}

async function reloadClaimsTable(reset = true) {
  if (!canClaimList.value) return
  if (claimScope.value === 'receipt' && !selectedReceipt.value) {
    claimScope.value = 'all'
  }
  await claimsList.reload(buildClaimListFilters(), reset)
}

watch([claimScope, claimStatusFilter], () => {
  void reloadClaimsTable(true)
})

async function downloadProof(fileId: string) {
  if (!isUuid(fileId)) {
    ElMessage.warning('凭证文件 ID 不是合法 UUID')
    return
  }
  try {
    const { blob, filename } = await downloadFinanceFile(fileId)
    saveBlobDownload(blob, filename)
    ElMessage.success('凭据已通过服务端受控下载')
  } catch (err) {
    ElMessage.error(`凭据下载失败：${err instanceof Error ? err.message : String(err)}`)
  }
}

// 详情抽屉
const detailDrawer = ref(false)
const detailLoading = ref(false)
const detailError = ref<unknown | null>(null)
const claimDetail = ref<FinRow | null>(null)
let detailSeq = 0

async function openClaimDetail(row: FinRow) {
  const id = strOrEmpty(row.id)
  if (!id || !canClaimRead.value) {
    if (!canClaimRead.value) ElMessage.warning('当前角色无认领详情权限（API-06-076）')
    return
  }
  const mySeq = ++detailSeq
  detailDrawer.value = true
  claimDetail.value = null // 立即清空旧详情，防串行展示上一条记录
  detailError.value = null
  detailLoading.value = true
  try {
    const d = await getFinRecord('fin_claim', id)
    if (mySeq !== detailSeq) return
    claimDetail.value = d
  } catch (err) {
    if (mySeq === detailSeq) detailError.value = err
  } finally {
    if (mySeq === detailSeq) detailLoading.value = false
  }
}

// 状态流转动作（核实/驳回/撤销）
const actionDialog = reactive({
  visible: false,
  kind: 'claim-approve' as FinActionKind,
  items: [] as FinActionTarget[],
  title: '',
})

function openClaimAction(kind: FinActionKind, row: FinRow) {
  actionDialog.kind = kind
  actionDialog.title =
    kind === 'claim-approve' ? '认领核实通过（API-06-028 / sm0612-1-a01）' : kind === 'claim-reject' ? '认领驳回（API-06-029 / sm0612-1-a02）' : '撤销认领（API-06-030 / sm0612-1-a03）'
  actionDialog.items = [
    {
      id: strOrEmpty(row.id),
      label: `${strOrEmpty(row.amount)} · ${lookups.customerLabel(row.customer_id)}`,
      rowVersion: Number(row.row_version) || 1,
      subtitle: `认领 ${shortId(row.id)} · 当前状态 ${strOrEmpty(row.status)}`,
      meta: row,
    },
  ]
  actionDialog.visible = true
}

async function onClaimActionDone() {
  await refreshSelectedReceiptDetail()
  await loadReceiptClaims()
  await Promise.all([reloadClaimsTable(false), reloadLeftSoft(), loadLeftStats()])
  if (detailDrawer.value && claimDetail.value?.id) {
    const id = strOrEmpty(claimDetail.value.id)
    try {
      claimDetail.value = await getFinRecord('fin_claim', id)
    } catch {
      claimDetail.value = null
    }
  }
}

function goAllocate(row: FinRow) {
  void router.push({ path: '/finance/allocations', query: { claim_id: strOrEmpty(row.id) } })
}

async function openFromReceiptDetail(receiptId: string) {
  detailDrawer.value = false
  if (canReceiptList.value || canReceiptRead.value) await loadReceiptById(receiptId)
}

function onPopState() {
  const q = new URLSearchParams(window.location.search).get('receipt_id') || ''
  if (q && isUuid(q) && q !== strOrEmpty(selectedReceipt.value?.id)) {
    void loadReceiptById(q)
  } else if (!q && selectedReceipt.value) {
    clearSelection()
  }
}

watch(
  () => session.contextEpoch,
  () => {
    claimsList.clear()
    unclaimedList.clear()
    partialList.clear()
    singleReceiptList.clear()
    clearSelection()
    selectedReceiptError.value = null
    detailDrawer.value = false
    claimDetail.value = null
    actionDialog.visible = false
    tradeNoLocal.value = ''
    accountFilter.value = ''
    void Promise.all([reloadLeftAll(true), reloadClaimsTable(true), loadAccounts()])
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
    loadAccounts(),
  ])
  if (lookups.customersForbidden.value) manualCustomerMode.value = true
  if (canReceiptList.value) await reloadLeftAll(true)
  if (canClaimList.value) await reloadClaimsTable(true)

  const qReceipt = new URLSearchParams(window.location.search).get('receipt_id') || ''
  if (qReceipt && isUuid(qReceipt)) {
    await loadReceiptById(qReceipt)
  } else {
    // 默认选中首笔已加载到账（不自动猜测客户，保持 customer_id 为空由申请人选择）
    const first = leftReceiptRows.value[0]
    if (first) {
      const r = await getFinRecord('fin_receipt', strOrEmpty(first.id)).catch(() => first)
      await applyReceiptDetail(r, true)
      replaceUrlQuery({ receipt_id: strOrEmpty(r.id) })
    }
  }
})
</script>

<template>
  <div class="fin-page" data-testid="page-UI-06-05">
    <PageHeader
      title="款项认领"
      ui-code="UI-06-05"
      description="左侧到账记录，右侧归属申请，下方已认领及剩余；正式 API 单条认领，不提供批量一键认领（REQ-06）"
    />

    <el-row :gutter="16" class="mb12">
      <!-- 左栏：到账记录 -->
      <el-col :xs="24" :lg="11">
        <el-card shadow="never" class="full-card" data-testid="receipt-pool-panel">
          <template #header>
            <div class="card-head">
              <strong>到账记录</strong>
              <span class="muted-sm">API-06-050 · 单选一条到账后右侧填写归属申请</span>
            </div>
          </template>

          <el-alert
            v-if="!canReceiptList"
            type="warning"
            :closable="false"
            show-icon
            title="您无到账列表查询权限（API-06-050）"
            description="请联系管理员授予到账只读权限；下方不会以空列表伪装无权限结果。"
            data-testid="no-receipt-list-alert"
            class="mb10"
          />

          <template v-else>
            <el-form inline label-position="top" class="filter-form" @submit.prevent>
              <el-form-item label="认领队列（服务端 status 过滤）">
                <el-select v-model="queueMode" style="width: 210px" data-testid="receipt-queue-select" @change="() => reloadLeftAll(true)">
                  <el-option label="待认领 + 部分认领（默认）" value="active" />
                  <el-option label="未认领（unclaimed）" value="unclaimed" />
                  <el-option label="部分认领（partial）" value="partial" />
                  <el-option label="已认领（claimed）" value="claimed" />
                  <el-option label="全部状态（全部）" value="all" />
                </el-select>
              </el-form-item>
              <el-form-item v-if="canAccountList" label="资金账户（account_id）">
                <el-select v-model="accountFilter" clearable filterable placeholder="全部账户" style="width: 230px" @change="() => reloadLeftAll(true)">
                  <el-option v-for="a in accounts" :key="strOrEmpty(a.id)" :label="`${strOrEmpty(a.code)} · ${strOrEmpty(a.institution)}`" :value="strOrEmpty(a.id)" />
                </el-select>
              </el-form-item>
              <el-form-item label="交易号（仅筛选当前已加载数据）">
                <el-input v-model="tradeNoLocal" clearable placeholder="当前已加载页内匹配 trade_no" style="width: 210px" data-testid="receipt-trade-filter" />
              </el-form-item>
            </el-form>
            <FinErrorAlert v-if="accountsError" :error="accountsError" title="资金账户下拉加载失败" class="mb6" />

            <div class="pool-bar mb10" data-testid="receipt-pool-summary">
              <div>
                当前已加载 <strong>{{ poolSummary.count }}</strong> 笔到账 · 到账总额合计
                <strong class="mono">{{ poolSummary.totalAmount }}</strong>
              </div>
              <div v-if="canClaimList">
                剩余可申请合计：<strong class="mono text-primary">{{ poolSummary.hasRemain ? poolSummary.remainingSum : '统计中' }}</strong>
                <span class="muted-sm">（仅统计当前已加载且已成功核算占用行）</span>
              </div>
              <div v-else class="muted-sm">当前角色无认领查询权限，未计算各笔认领占用与剩余可申请额</div>
            </div>

            <FinErrorAlert :error="leftErrors" title="到账列表加载失败" @clear="unclaimedList.error.value = null; partialList.error.value = null; singleReceiptList.error.value = null" />

            <el-table
              :data="leftReceiptRows"
              size="small"
              border
              highlight-current-row
              max-height="480"
              row-key="id"
              v-loading="leftLoading"
              :row-class-name="receiptRowClassName"
              data-testid="receipt-pool-table"
              @row-click="selectReceipt"
            >
              <el-table-column label="选择" width="56" fixed="left">
                <template #default="{ row }">
                  <el-radio :model-value="strOrEmpty(selectedReceipt?.id)" :value="strOrEmpty(row.id)" aria-label="选择该笔到账" @change="selectReceipt(row as FinRow)"><span /></el-radio>
                </template>
              </el-table-column>
              <el-table-column label="付款人 / 交易号" min-width="170">
                <template #default="{ row }">
                  <div class="strong-line" :title="strOrEmpty(row.payer)">{{ strOrEmpty(row.payer) }}</div>
                  <div class="muted-sm mono">交易号：{{ strOrEmpty(row.trade_no) || '—' }}</div>
                </template>
              </el-table-column>
              <el-table-column label="到账金额" width="112">
                <template #default="{ row }">
                  <div class="mono">{{ strOrEmpty(row.amount) }}</div>
                  <div class="muted-sm">{{ strOrEmpty(row.currency) }}</div>
                </template>
              </el-table-column>
              <el-table-column label="状态" width="96">
                <template #default="{ row }">
                  <FinStatusPill kind="receipt" :value="row.status" />
                </template>
              </el-table-column>
              <el-table-column label="剩余可申请" width="105">
                <template #default="{ row }">
                  <span class="mono">{{ claimStatText(row as FinRow, 'remaining') }}</span>
                </template>
              </el-table-column>
              <el-table-column label="到账时间（北京时间）" min-width="140">
                <template #default="{ row }">{{ formatBeijingTime(row.received_at) }}</template>
              </el-table-column>
            </el-table>
            <p class="muted-sm mt6">提示：左栏为单选；不支持多选一键批量认领，多客户/多合同认领请分别提交申请（正式契约 API-06-007 单条处理）。</p>

            <!-- 游标分页：active 模式两个队列各自真实游标分页；其余模式单列表游标分页 -->
            <div v-if="queueMode === 'active'" class="pager-box">
              <div class="pager-lane">
                <span class="muted-sm">未认领队列：第 {{ unclaimedList.pageIndex.value }} 页 · 本页 {{ unclaimedList.rows.value.length }} 条</span>
                <el-space>
                  <el-button size="small" :disabled="unclaimedList.cursorStack.value.length === 0 || unclaimedList.loading.value" @click="unclaimedList.prev({ ...serverAccountFilter(), status: 'unclaimed' })">上一页</el-button>
                  <el-button size="small" :disabled="!unclaimedList.hasMore.value || unclaimedList.loading.value" data-testid="unclaimed-next-btn" @click="unclaimedList.next({ ...serverAccountFilter(), status: 'unclaimed' })">下一页</el-button>
                </el-space>
              </div>
              <div class="pager-lane">
                <span class="muted-sm">部分认领队列：第 {{ partialList.pageIndex.value }} 页 · 本页 {{ partialList.rows.value.length }} 条</span>
                <el-space>
                  <el-button size="small" :disabled="partialList.cursorStack.value.length === 0 || partialList.loading.value" @click="partialList.prev({ ...serverAccountFilter(), status: 'partial' })">上一页</el-button>
                  <el-button size="small" :disabled="!partialList.hasMore.value || partialList.loading.value" data-testid="partial-next-btn" @click="partialList.next({ ...serverAccountFilter(), status: 'partial' })">下一页</el-button>
                </el-space>
              </div>
            </div>
            <div v-else class="pager-bar mt8">
              <span class="muted-sm">第 {{ singleReceiptList.pageIndex.value }} 页 · 本页 {{ singleReceiptList.rows.value.length }} 条 · {{ singleReceiptList.hasMore.value ? '还有下一页' : '已到末页' }}（接口不返回总数）</span>
              <el-space>
                <el-button size="small" :disabled="singleReceiptList.cursorStack.value.length === 0 || singleReceiptList.loading.value" @click="singleReceiptList.prev(queueMode !== 'all' ? { ...serverAccountFilter(), status: queueMode } : serverAccountFilter())">上一页</el-button>
                <el-button size="small" :disabled="!singleReceiptList.hasMore.value || singleReceiptList.loading.value" data-testid="receipt-next-btn" @click="singleReceiptList.next(queueMode !== 'all' ? { ...serverAccountFilter(), status: queueMode } : serverAccountFilter())">下一页</el-button>
              </el-space>
            </div>
          </template>
        </el-card>
      </el-col>

      <!-- 右栏：归属申请 -->
      <el-col :xs="24" :lg="13">
        <el-card shadow="never" class="full-card" data-testid="claim-form-panel" v-loading="selectedReceiptLoading">
          <template #header>
            <div class="card-head">
              <strong>归属申请</strong>
              <span class="muted-sm">API-06-007 · If-Match = fin_receipt.row_version</span>
            </div>
          </template>

          <FinErrorAlert v-if="selectedReceiptError" :error="selectedReceiptError" title="到账详情读取失败" />
          <el-empty v-if="!selectedReceipt && !selectedReceiptError" description="请在左侧选择一条到账记录（或访问 /finance/claims?receipt_id=…）" :image-size="70" />

          <template v-if="selectedReceipt">
            <el-descriptions :column="3" border size="small" class="mb12" data-testid="receipt-summary-bar">
              <el-descriptions-item label="付款人" :span="2">{{ strOrEmpty(selectedReceipt.payer) }}</el-descriptions-item>
              <el-descriptions-item label="状态"><FinStatusPill kind="receipt" :value="selectedReceipt.status" /></el-descriptions-item>
              <el-descriptions-item label="到账金额">{{ strOrEmpty(selectedReceipt.amount) }} {{ strOrEmpty(selectedReceipt.currency) }}</el-descriptions-item>
              <el-descriptions-item label="到账时间">{{ formatBeijingTime(selectedReceipt.received_at) }}</el-descriptions-item>
              <el-descriptions-item label="row_version">{{ strOrEmpty(selectedReceipt.row_version) }}</el-descriptions-item>
              <el-descriptions-item label="交易号" :span="2"><span class="mono">{{ strOrEmpty(selectedReceipt.trade_no) || '—' }}</span></el-descriptions-item>
              <el-descriptions-item label="资金账户">{{ accountLabel(selectedReceipt.account_id) }}</el-descriptions-item>
            </el-descriptions>

            <div class="fund-mini mb12" data-testid="claim-fund-bar">
              <div><span>到账总额</span><strong class="mono">{{ strOrEmpty(selectedReceipt.amount) }}</strong></div>
              <div><span>已核实认领额（approved）</span><strong class="mono">{{ fundSummary.approved }}</strong></div>
              <div><span>待核实申请占用（pending）</span><strong class="mono text-warning">{{ fundSummary.pending }}</strong></div>
              <div><span>剩余可申请额</span><strong class="mono text-primary">{{ fundSummary.remaining }}</strong></div>
            </div>
            <p v-if="receiptClaimsTruncated" class="muted-sm text-warning mb8">该到账认领记录超过 200 条已加载上限，资金条仅汇总前 200 条，最终可申请额度以后端校验为准。</p>
            <FinErrorAlert v-if="receiptClaimsError" :error="receiptClaimsError" title="到账认领明细加载失败（影响剩余可申请额统计）" />

            <el-divider content-position="left"><strong>申请到账认领（单条）</strong></el-divider>

            <el-form label-position="top" data-testid="claim-create-form" @submit.prevent="submitClaim">
              <el-row :gutter="12">
                <el-col :xs="24" :sm="12">
                  <el-form-item label="归属客户 customer_id（必填，不自动猜测付款人即客户）" required :error="claimFieldErrors.customer_id">
                    <template v-if="!manualCustomerMode && !lookups.customersForbidden.value && lookups.customers.value.length">
                      <el-select v-model="claimForm.customer_id" filterable clearable placeholder="请选择归属客户" style="width: 100%" data-testid="claim-customer-select">
                        <el-option v-for="c in lookups.customers.value" :key="strOrEmpty(c.id)" :label="strOrEmpty(c.name || c.legal_name || c.id)" :value="strOrEmpty(c.id)" />
                      </el-select>
                      <el-button size="small" link type="primary" @click="manualCustomerMode = true">手工输入客户 UUID</el-button>
                    </template>
                    <template v-else>
                      <el-input v-model="claimForm.customer_id" placeholder="客户 UUID（crm_customer.id）" class="mono-input" data-testid="claim-customer-input" />
                      <el-button v-if="!lookups.customersForbidden.value && lookups.customers.value.length" size="small" link type="primary" @click="manualCustomerMode = false">改用客户下拉选择</el-button>
                      <div v-if="lookups.customersForbidden.value" class="muted-sm">当前角色无客户台账列表权限（403），可手工输入客户 UUID，后端将独立鉴权核验。</div>
                    </template>
                  </el-form-item>
                </el-col>
                <el-col :xs="24" :sm="12">
                  <el-form-item label="指定合同 contract_id（选填，留空归属客户预收）" :error="claimFieldErrors.contract_id">
                    <template v-if="!manualContractMode && !contractLookupForbidden && contractOptions.length">
                      <el-select v-model="claimForm.contract_id" filterable clearable placeholder="客户预收（留空）或选择该客户合同" style="width: 100%" data-testid="claim-contract-select">
                        <el-option v-for="c in contractOptions" :key="strOrEmpty(c.id)" :label="contractOptionLabel(c)" :value="strOrEmpty(c.id)" />
                      </el-select>
                      <el-button size="small" link type="primary" @click="manualContractMode = true">手工输入合同 UUID</el-button>
                    </template>
                    <template v-else>
                      <el-input v-model="claimForm.contract_id" placeholder="选填：合同 UUID（留空归属客户预收）" class="mono-input" data-testid="claim-contract-input" />
                      <el-button v-if="!manualContractMode" size="small" link type="primary" @click="manualContractMode = true">手工输入</el-button>
                      <el-button v-else-if="contractOptions.length" size="small" link type="primary" @click="manualContractMode = false">改用合同下拉</el-button>
                    </template>
                  </el-form-item>
                </el-col>
              </el-row>
              <p v-if="contractLookupNote" class="muted-sm mb8">{{ contractLookupNote }}</p>
              <p v-else-if="claimForm.customer_id" class="muted-sm mb8" v-loading="contractLookupLoading">合同归属校验：所选合同须属于该客户、同主体且币种与到账币种一致，否则服务端返回 422 INVALID_FIELD。</p>

              <el-row :gutter="12">
                <el-col :xs="24" :sm="12">
                  <el-form-item label="认领金额 amount（默认剩余可申请额，可编辑）" required :error="claimFieldErrors.amount">
                    <el-input v-model="claimForm.amount" placeholder="如 1000.00" class="mono-input" data-testid="claim-amount-input" />
                    <div class="inline-helper">
                      <el-button size="small" link type="primary" @click="claimForm.amount = fundSummary.remaining">填入剩余可申请额（{{ fundSummary.remaining }}）</el-button>
                    </div>
                  </el-form-item>
                </el-col>
                <el-col :xs="24" :sm="12">
                  <el-form-item label="客户法定名称核对（选填，用于本地代付校验）">
                    <el-input v-model="customerNameManual" placeholder="客户法定全称；后端独立比对 payer 与客户名称" data-testid="claim-customer-name-input" />
                  </el-form-item>
                </el-col>
              </el-row>

              <el-form-item>
                <el-checkbox v-model="claimForm.proxyChecked" data-testid="claim-proxy-checkbox">
                  代付 / 异名付款场景（勾选后或付款人与客户法定名称不一致时，关系证明 proof_id 必填）
                </el-checkbox>
              </el-form-item>
              <el-alert
                v-if="payerDiffers"
                type="warning"
                :closable="false"
                show-icon
                class="mb10"
                :title="`检测到异名付款：付款人「${strOrEmpty(selectedReceipt.payer)}」与客户名称「${effectiveCustomerName}」不一致，须上传关系证明`"
              />

              <FinFileField
                v-model="claimForm.proof_id"
                label="代付关系证明 / 付款凭证（proof_id）"
                :required="isProxyRequired"
                :error="claimFieldErrors.proof_id"
                purpose="fin_claim_proof"
              />

              <div class="idem-line mb10">
                <span class="muted-sm">本次幂等键 Idempotency-Key：<code class="mono" data-testid="claim-idem-key">{{ idem.key }}</code></span>
                <el-button size="small" link type="primary" :disabled="submitting" @click="idem.rotate(); ElMessage.info('已轮换幂等键，作为新的一笔申请提交')">更换幂等键</el-button>
              </div>

              <ul v-if="claimWarnings.length" class="warn-list">
                <li v-for="(w, i) in claimWarnings" :key="i">{{ w }}</li>
              </ul>
              <el-alert v-if="claimLocalError" type="error" :closable="false" show-icon :title="claimLocalError" class="mb10" data-testid="claim-form-error" />
              <FinErrorAlert :error="claimErr" title="申请到账认领" @retry="submitClaim" @refresh="selectedReceipt && loadReceiptById(strOrEmpty(selectedReceipt.id))" @clear="claimErr = null" />
              <FinConflictCard
                :visible="conflictVisible"
                :local-rows="conflictRows.local"
                :server-rows="conflictRows.server"
                @reload="onConflictReload"
                @keep-local="onConflictKeepLocal"
              />

              <div v-if="canCreateClaim" class="submit-row">
                <el-button type="primary" native-type="submit" :loading="submitting" data-testid="claim-create-submit">
                  提交认领申请（API-06-007，If-Match={{ selectedReceipt.row_version }}）
                </el-button>
                <el-button plain :disabled="submitting" @click="clearSelection">清除选中</el-button>
              </div>
              <el-alert
                v-else
                type="info"
                :closable="false"
                title="当前角色无申请认领权限（API-06-007），可查看下方授权范围内的认领记录"
                class="mt8"
              />
            </el-form>
          </template>
        </el-card>
      </el-col>
    </el-row>

    <!-- 下方：已认领及剩余 -->
    <el-card shadow="never" data-testid="claims-list-card">
      <template #header>
        <div class="card-head">
          <strong>已认领及剩余 · 认领申请列表</strong>
          <span class="muted-sm">API-06-051 列表 / API-06-076 详情 · fin_claim 表无 conclusion 列（结论与原因记 sys_audit）</span>
        </div>
      </template>

      <el-alert
        v-if="!canClaimList"
        type="warning"
        :closable="false"
        show-icon
        title="您无认领列表查询权限（API-06-051）"
        class="mb10"
      />
      <template v-else>
        <el-form inline label-position="top" class="mb6" @submit.prevent>
          <el-form-item label="查询范围（receipt_id 服务端过滤）">
            <el-radio-group v-model="claimScope" data-testid="claim-scope-radio">
              <el-radio-button value="receipt" :disabled="!selectedReceipt">当前到账申请</el-radio-button>
              <el-radio-button value="all">全部申请</el-radio-button>
            </el-radio-group>
          </el-form-item>
          <el-form-item label="状态（服务端 status 过滤）">
            <el-select v-model="claimStatusFilter" clearable placeholder="全部状态" style="width: 180px" data-testid="claim-status-filter">
              <el-option label="待核实（pending）" value="pending" />
              <el-option label="已核实（approved）" value="approved" />
              <el-option label="已驳回（rejected）" value="rejected" />
              <el-option label="已撤销（revoked）" value="revoked" />
            </el-select>
          </el-form-item>
          <el-form-item>
            <el-button :loading="claimsList.loading.value" @click="reloadClaimsTable(false)">刷新列表</el-button>
          </el-form-item>
        </el-form>

        <FinErrorAlert :error="claimsList.error.value" title="认领列表加载失败" @clear="claimsList.error.value = null" />

        <el-table
          :data="claimsList.rows.value"
          size="small"
          border
          stripe
          v-loading="claimsList.loading.value"
          empty-text="暂无符合条件的认领申请"
          data-testid="claims-table"
          @row-click="(row: FinRow) => openClaimDetail(row)"
        >
          <el-table-column label="认领编号" min-width="112">
            <template #default="{ row }"><span class="mono" :title="strOrEmpty(row.id)">{{ shortId(row.id) }}</span></template>
          </el-table-column>
          <el-table-column label="认领额" width="118">
            <template #default="{ row }">
              <strong class="mono">{{ strOrEmpty(row.amount) }}</strong>
              <div v-if="row.status === 'approved'" class="muted-sm">可用 {{ claimAvailableText(row as FinRow) }}</div>
            </template>
          </el-table-column>
          <el-table-column label="客户" min-width="160" show-overflow-tooltip>
            <template #default="{ row }">{{ lookups.customerLabel(row.customer_id) }}</template>
          </el-table-column>
          <el-table-column label="合同" min-width="130" show-overflow-tooltip>
            <template #default="{ row }">{{ row.contract_id ? lookups.contractLabel(row.contract_id) : '客户预收' }}</template>
          </el-table-column>
          <el-table-column label="申请人" min-width="110">
            <template #default="{ row }">{{ lookups.employeeName(row.applicant_id) }}</template>
          </el-table-column>
          <el-table-column label="状态" width="96">
            <template #default="{ row }"><FinStatusPill kind="claim" :value="row.status" /></template>
          </el-table-column>
          <el-table-column label="代付/付款证明" width="112">
            <template #default="{ row }">
              <el-button v-if="row.proof_id" size="small" link type="primary" @click.stop="downloadProof(strOrEmpty(row.proof_id))">受控下载</el-button>
              <span v-else>—</span>
            </template>
          </el-table-column>
          <el-table-column label="核实人" width="105">
            <template #default="{ row }">{{ row.reviewer_id ? lookups.employeeName(row.reviewer_id) : '—' }}</template>
          </el-table-column>
          <el-table-column label="核实时间" min-width="148">
            <template #default="{ row }">{{ formatBeijingTime(row.verified_at) }}</template>
          </el-table-column>
          <el-table-column label="操作" min-width="238" fixed="right">
            <template #default="{ row }">
              <el-button v-if="canApprove && row.status === 'pending'" size="small" type="primary" link data-testid="claim-approve-btn" @click.stop="openClaimAction('claim-approve', row as FinRow)">核实</el-button>
              <el-button v-if="canReject && row.status === 'pending'" size="small" type="danger" link data-testid="claim-reject-btn" @click.stop="openClaimAction('claim-reject', row as FinRow)">驳回</el-button>
              <el-button v-if="canRevoke && row.status === 'approved'" size="small" type="warning" link data-testid="claim-revoke-btn" @click.stop="openClaimAction('claim-revoke', row as FinRow)">撤销</el-button>
              <el-button v-if="canOpenAllocPage && row.status === 'approved'" size="small" type="success" link data-testid="claim-go-alloc-btn" @click.stop="goAllocate(row as FinRow)">去核销</el-button>
              <span v-if="!(canApprove && row.status === 'pending') && !(canReject && row.status === 'pending') && !(canRevoke && row.status === 'approved') && !(canOpenAllocPage && row.status === 'approved')" class="muted-sm">—</span>
            </template>
          </el-table-column>
        </el-table>

        <div class="pager-bar mt10">
          <span class="muted-sm">
            游标分页：第 {{ claimsList.pageIndex.value }} 页 · 本页 {{ claimsList.rows.value.length }} 条 · {{ claimsList.hasMore.value ? '还有下一页' : '已到末页' }}（接口不返回总数，点击行查看详情）
          </span>
          <el-space>
            <el-button size="small" :disabled="claimsList.cursorStack.value.length === 0 || claimsList.loading.value" data-testid="claims-prev-btn" @click="claimsList.prev(buildClaimListFilters())">上一页</el-button>
            <el-button size="small" :disabled="!claimsList.hasMore.value || claimsList.loading.value" data-testid="claims-next-btn" @click="claimsList.next(buildClaimListFilters())">下一页</el-button>
          </el-space>
        </div>
      </template>
    </el-card>

    <!-- 认领详情抽屉（API-06-076） -->
    <el-drawer v-model="detailDrawer" title="认领申请详情（API-06-076）" size="640px" data-testid="claim-detail-drawer">
      <div v-loading="detailLoading" class="drawer-body">
        <FinErrorAlert v-if="detailError" :error="detailError" title="认领详情加载失败" />
        <template v-if="claimDetail">
          <el-descriptions :column="2" border size="small">
            <el-descriptions-item label="认领 ID" :span="2"><span class="mono">{{ strOrEmpty(claimDetail.id) }}</span></el-descriptions-item>
            <el-descriptions-item label="关联到账 receipt_id" :span="2">
              <span class="mono">{{ strOrEmpty(claimDetail.receipt_id) }}</span>
              <el-button size="small" link type="primary" class="ml6" @click="openFromReceiptDetail(strOrEmpty(claimDetail.receipt_id))">在左栏查看该到账</el-button>
            </el-descriptions-item>
            <el-descriptions-item label="状态"><FinStatusPill kind="claim" :value="claimDetail.status" /></el-descriptions-item>
            <el-descriptions-item label="row_version">{{ strOrEmpty(claimDetail.row_version) }}</el-descriptions-item>
            <el-descriptions-item label="认领金额 amount">{{ strOrEmpty(claimDetail.amount) }}</el-descriptions-item>
            <el-descriptions-item label="当前可用未冻结金额">{{ claimAvailableText(claimDetail) }}</el-descriptions-item>
            <el-descriptions-item label="已核销 allocated">{{ strOrEmpty(claimDetail.allocated) }}</el-descriptions-item>
            <el-descriptions-item label="冻结中 frozen">{{ strOrEmpty(claimDetail.frozen) }}</el-descriptions-item>
            <el-descriptions-item label="已退款 refunded">{{ strOrEmpty(claimDetail.refunded) }}</el-descriptions-item>
            <el-descriptions-item label="客户 customer_id" :span="2">
              {{ lookups.customerLabel(claimDetail.customer_id) }} <code class="mono muted-sm">{{ strOrEmpty(claimDetail.customer_id) }}</code>
            </el-descriptions-item>
            <el-descriptions-item label="合同 contract_id" :span="2">
              {{ claimDetail.contract_id ? `${lookups.contractLabel(claimDetail.contract_id)}（${shortId(claimDetail.contract_id)}）` : '客户预收（未指定合同）' }}
            </el-descriptions-item>
            <el-descriptions-item label="申请人 applicant_id">{{ lookups.employeeName(claimDetail.applicant_id) }} <span class="mono muted-sm">{{ shortId(claimDetail.applicant_id) }}</span></el-descriptions-item>
            <el-descriptions-item label="核实人 reviewer_id">{{ claimDetail.reviewer_id ? lookups.employeeName(claimDetail.reviewer_id) : '—' }}</el-descriptions-item>
            <el-descriptions-item label="核实时间 verified_at">{{ formatBeijingTime(claimDetail.verified_at) }}</el-descriptions-item>
            <el-descriptions-item label="代付/付款证明 proof_id">
              <template v-if="claimDetail.proof_id">
                <el-button size="small" link type="primary" @click="downloadProof(strOrEmpty(claimDetail.proof_id))">受控下载凭证</el-button>
              </template>
              <span v-else>—</span>
            </el-descriptions-item>
            <el-descriptions-item label="创建时间 created_at">{{ formatBeijingTime(claimDetail.created_at) }}</el-descriptions-item>
            <el-descriptions-item label="更新时间 updated_at">{{ formatBeijingTime(claimDetail.updated_at) }}</el-descriptions-item>
          </el-descriptions>

          <el-alert
            type="info"
            :closable="false"
            show-icon
            class="mt12"
            title="为什么详情中没有“核实结论 conclusion”字段？"
            description="fin_claim 表无 conclusion 列。API-06-028 的 conclusion 与 028/029 的 reason 均由服务端写入 sys_audit 审计详情，不在业务表冗余存储（与后端 detail_cols 一致）。"
          />

          <div class="mt12 drawer-actions">
            <el-button v-if="canApprove && claimDetail.status === 'pending'" type="primary" @click="openClaimAction('claim-approve', claimDetail)">核实（sm0612-1-a01）</el-button>
            <el-button v-if="canReject && claimDetail.status === 'pending'" type="danger" plain @click="openClaimAction('claim-reject', claimDetail)">驳回（sm0612-1-a02）</el-button>
            <el-button v-if="canRevoke && claimDetail.status === 'approved'" type="warning" plain @click="openClaimAction('claim-revoke', claimDetail)">撤销认领（sm0612-1-a03）</el-button>
            <el-button v-if="canOpenAllocPage && claimDetail.status === 'approved'" type="success" plain @click="goAllocate(claimDetail)">去核销分配</el-button>
          </div>
        </template>
      </div>
    </el-drawer>

    <FinActionDialog
      v-model="actionDialog.visible"
      :kind="actionDialog.kind"
      :title="actionDialog.title"
      :items="actionDialog.items"
      resource="fin_claim"
      @done="onClaimActionDone"
    />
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
.mt8 {
  margin-top: 8px;
}
.mt10 {
  margin-top: 10px;
}
.mt12 {
  margin-top: 12px;
}
.ml6 {
  margin-left: 6px;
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
.strong-line {
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.mono {
  font-family: var(--hope-font-mono, monospace);
}
.mono-input :deep(input) {
  font-family: var(--hope-font-mono, monospace);
}
.pool-bar {
  background: var(--el-fill-color-light);
  padding: 8px 10px;
  border-radius: 4px;
  font-size: 12px;
  line-height: 1.7;
}
.text-primary {
  color: var(--el-color-primary);
}
.text-warning {
  color: var(--el-color-warning-dark-2);
}
.pager-box {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin-top: 8px;
}
.pager-lane {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
}
.pager-bar {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}
.fund-mini {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  gap: 8px;
}
.fund-mini > div {
  background: var(--el-fill-color-light);
  border-radius: 4px;
  padding: 8px 10px;
}
.fund-mini span {
  display: block;
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin-bottom: 4px;
}
.fund-mini strong {
  font-size: 16px;
}
.idem-line {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.warn-list {
  margin: 0 0 10px;
  padding-left: 18px;
  color: var(--el-color-warning-dark-2);
  font-size: 12px;
}
.submit-row {
  display: flex;
  gap: 8px;
  align-items: center;
}
.drawer-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}
:deep(.selected-receipt-row) {
  --el-table-tr-bg-color: var(--el-color-primary-light-9);
}
</style>
