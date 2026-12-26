<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import { usePortalTicketClient } from '../../../composables/usePortalTicketClient'
import {
  applyInvoiceErrorView,
  buildPortalApplyBody,
  extractContractFilterOptions,
  extractContractOptionsForEntity,
  extractEntityOptionsFromContracts,
  formatPortalMoneyText,
  invoiceErrorFromUnknown,
  invoicePortalErrorView,
  isRedInvoiceGross,
  normalizePortalInvoiceItems,
  portalApplyPreviewTotals,
  portalInvoicePageMeta,
  portalInvoiceStatusClass,
  portalInvoiceStatusLabel,
  resolveContractLines,
  shouldRetryWithoutCursor,
  sumPortalInvoiceGross,
  validateApplyLineSources,
  type ContractFilterOption,
  type EntityOption,
  type PortalContractApplyOption,
  type PortalInvoiceErrorView,
  type PortalInvoiceItem,
  type PortalLineOption,
} from '#shared/utils/invoice-portal'

// UI-06-11 客户中心发票页：SSR 仅输出静态壳；登录区私有数据在 onMounted 客户端拉取，禁共享缓存、禁索引。
definePageMeta({ middleware: 'portal-guard', name: 'portal-invoices' })
useHead({
  title: '我的发票 · 客户中心',
  meta: [{ name: 'robots', content: 'noindex,nofollow,noarchive' }],
})

const route = useRoute()
const mounted = ref(false)
const activeTab = ref(route.query.tab === 'apply' ? 'apply' : 'invoices')
const customerId = ref<string | null>(null)
const authenticated = ref(false)
const identityChecking = ref(true)

const items = ref<PortalInvoiceItem[]>([])
const hasMore = ref(false)
const nextCursor = ref<string | null>(null)
const loading = ref(false)
const loadingMore = ref(false)
const error = ref<PortalInvoiceErrorView | null>(null)
const notice = ref('')
const contractIdFilter = ref(typeof route.query.contract_id === 'string' ? route.query.contract_id : '')
const contractFilterOptions = ref<ContractFilterOption[]>([])
const contractFilterLoaded = ref(false)
const contractFilterNotice = ref('')

// 申请开票 tab 状态
interface ApplyLineRow {
  contract_id: string // 前端辅助筛选字段，绝不提交给 012
  line_id: string
  amount: string
  tax_rate: string
}

function newLineRow(contractId = ''): ApplyLineRow {
  return { contract_id: contractId, line_id: '', amount: '', tax_rate: '0.13' }
}

const entityOptions = ref<EntityOption[]>([])
const rawApplyContracts = ref<unknown>(null)
const contractOptionsForEntity = ref<PortalContractApplyOption[]>([])
const linesByContract = ref<Record<string, PortalLineOption[]>>({})
const loadedDetailIds = ref<string[]>([])
const pendingContractIds = ref<string[]>([])
const applyLoadingContext = ref(false)
const applyContextLoaded = ref(false)
const applySubmitting = ref(false)
const applyError = ref<PortalInvoiceErrorView | null>(null)
const applySuccess = ref<string | null>(null)
const applySuccessRequestId = ref('')
const applyFieldErrors = ref<Record<string, string>>({})
const applyClientErrors = ref<string[]>([])
let applyIdempotencyKey = ''
let csrfMemory = ''

const applyForm = reactive({
  entity_id: '',
  invoice_kind: 'vat_special',
  buyer_name: '',
  tax_no: '',
  destination: '',
  lines: [newLineRow()] as ApplyLineRow[],
})

const previewTotals = computed(() =>
  portalApplyPreviewTotals(applyForm.lines.map((r) => ({ amount: r.amount, tax_rate: r.tax_rate }))),
)

const disallowedGiftLineIds = computed(() => {
  const set = new Set<string>()
  for (const arr of Object.values(linesByContract.value)) {
    for (const o of arr) if (o.gift) set.add(o.lineId)
  }
  return set
})

const contractEntityById = computed(() => {
  const map: Record<string, string> = {}
  const raw = rawApplyContracts.value
  const list = Array.isArray(raw)
    ? raw
    : raw && typeof raw === 'object' && Array.isArray((raw as Record<string, unknown>).items)
      ? ((raw as Record<string, unknown>).items as unknown[])
      : []
  for (const item of list) {
    if (!item || typeof item !== 'object') continue
    const r = item as Record<string, unknown>
    if (typeof r.id === 'string' && typeof r.entity_id === 'string') map[r.id] = r.entity_id
  }
  return map
})

const entityLinesDegraded = computed(() => {
  if (!applyForm.entity_id || !contractOptionsForEntity.value.length) return false
  const anyPending = contractOptionsForEntity.value.some((c) => pendingContractIds.value.includes(c.contractId))
  if (anyPending) return false
  return contractOptionsForEntity.value.every((c) => linesForRow({ contract_id: c.contractId }).length === 0)
})

const submitDisabled = computed(
  () =>
    applySubmitting.value ||
    applyLoadingContext.value ||
    !applyContextLoaded.value ||
    !entityOptions.value.length ||
    !applyForm.entity_id ||
    contractOptionsForEntity.value.length === 0 ||
    applyForm.lines.some(
      (r) => !r.contract_id || pendingContractIds.value.includes(r.contract_id) || linesForRow(r).length === 0,
    ),
)

function newKey(prefix: string): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') return `${prefix}-${crypto.randomUUID()}`
  return `${prefix}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`
}

function clearAllPrivateState() {
  items.value = []
  hasMore.value = false
  nextCursor.value = null
  error.value = null
  notice.value = ''
  contractFilterOptions.value = []
  contractFilterLoaded.value = false
  contractFilterNotice.value = ''
  applyError.value = null
  applySuccess.value = null
  applyFieldErrors.value = {}
  applyClientErrors.value = []
  entityOptions.value = []
  rawApplyContracts.value = null
  contractOptionsForEntity.value = []
  linesByContract.value = {}
  loadedDetailIds.value = []
  pendingContractIds.value = []
  applySuccessRequestId.value = ''
  applyContextLoaded.value = false
  applyForm.entity_id = ''
  applyForm.buyer_name = ''
  applyForm.tax_no = ''
  applyForm.destination = ''
  applyForm.lines = [newLineRow()]
  csrfMemory = ''
  applyIdempotencyKey = newKey('inv-apply')
}

const { transport, initIdentityKey, checkIdentitySwitch, readIdentity } = usePortalTicketClient(async () => {
  clearAllPrivateState()
  if (mounted.value) {
    await loadSessionAndData()
  }
})

function clearSensitiveOnError(errView: PortalInvoiceErrorView) {
  // 401/403/越权时清空已展示列表，绝不残留前一身份或他方票据
  if (errView.kind === 'login' || errView.kind === 'forbidden') {
    items.value = []
    hasMore.value = false
    nextCursor.value = null
  }
}

async function rawFetch(url: string, init: { method: string; body?: unknown; headers?: Record<string, string> }): Promise<{
  status: number
  body: Record<string, unknown>
}> {
  try {
    const res = await $fetch.raw(url, {
      method: init.method as 'GET' | 'POST',
      body: init.body as Record<string, unknown> | undefined,
      headers: { Accept: 'application/json', ...(init.headers || {}) },
      ignoreResponseError: true,
      cache: 'no-store',
    })
    const b = res._data && typeof res._data === 'object' && !Array.isArray(res._data) ? (res._data as Record<string, unknown>) : {}
    return { status: res.status, body: b }
  } catch (e) {
    return { status: 0, body: { code: 'NETWORK_ERROR', message: e instanceof Error ? e.message : '网络连接异常' } }
  }
}

async function loadInvoices(mode: 'reset' | 'more' = 'reset') {
  if (mode === 'more') {
    if (loadingMore.value || loading.value || !hasMore.value || !nextCursor.value) return
    loadingMore.value = true
  } else {
    if (loading.value) return
    loading.value = true
    hasMore.value = false
    nextCursor.value = null
  }
  error.value = null
  let retriedCursor = false

  try {
    for (let round = 0; round < 2; round++) {
      const q = new URLSearchParams({ limit: '10' })
      if (mode === 'more' && nextCursor.value) q.set('cursor', nextCursor.value)
      if (contractIdFilter.value.trim()) q.set('contract_id', contractIdFilter.value.trim())

      const res = await rawFetch(`/api/portal/invoices?${q.toString()}`, { method: 'GET' })
      if (res.status === 200 && res.body.code === 'OK') {
        const data = (res.body.data && typeof res.body.data === 'object' ? res.body.data : {}) as Record<string, unknown>
        const list = normalizePortalInvoiceItems(data.items)
        const page = portalInvoicePageMeta({ page: res.body.page })
        items.value = mode === 'more' ? mergeUniqueInvoices(items.value, list) : list
        hasMore.value = page.hasMore
        nextCursor.value = page.nextCursor
        return
      }

      const code = typeof res.body.code === 'string' ? res.body.code : ''
      const msg = typeof res.body.message === 'string' ? res.body.message : ''
      if (shouldRetryWithoutCursor(res.status, code, retriedCursor)) {
        retriedCursor = true
        hasMore.value = false
        nextCursor.value = null
        notice.value = '分页游标已失效（HTTP 400），已自动去掉游标重新加载第一页。'
        continue
      }

      const errView = invoicePortalErrorView(res.status, code, msg, res.body.errors)
      error.value = errView
      clearSensitiveOnError(errView)
      return
    }
  } finally {
    loading.value = false
    loadingMore.value = false
  }
}

function mergeUniqueInvoices(existing: PortalInvoiceItem[], incoming: PortalInvoiceItem[]): PortalInvoiceItem[] {
  const seen = new Set(existing.map((x) => x.id))
  const out = [...existing]
  for (const item of incoming) {
    if (!seen.has(item.id)) {
      seen.add(item.id)
      out.push(item)
    }
  }
  return out
}

async function loadSessionAndData() {
  identityChecking.value = true
  try {
    const id = await readIdentity()
    authenticated.value = id.authenticated
    customerId.value = id.customerId
    if (!id.authenticated) {
      items.value = []
      return
    }
    await initIdentityKey()
    if (activeTab.value === 'invoices') {
      await loadInvoices('reset')
      void loadContractFilterOptions()
    } else if (activeTab.value === 'apply') await loadApplyContext()
  } finally {
    identityChecking.value = false
  }
}

function switchTab(tab: 'invoices' | 'apply') {
  if (activeTab.value === tab) return
  activeTab.value = tab
  error.value = null
  notice.value = ''
  if (!mounted.value || !authenticated.value) return
  if (tab === 'invoices') {
    void loadInvoices('reset')
    void loadContractFilterOptions()
  } else if (!applyContextLoaded.value) {
    void loadApplyContext()
  }
}

async function loadContractFilterOptions() {
  if (contractFilterLoaded.value) return
  try {
    const res = await transport.read<unknown>('/api/portal/contracts?limit=100')
    contractFilterOptions.value = extractContractFilterOptions(res.data)
    contractFilterNotice.value = ''
    contractFilterLoaded.value = true
  } catch {
    contractFilterOptions.value = []
    contractFilterNotice.value = '客户门户合同列表暂不可读取，合同下拉仅展示当前条件；查询范围仍由服务端逐对象鉴权控制。'
    contractFilterLoaded.value = true
  }
}

function applyContractFilter() {
  nextCursor.value = null
  hasMore.value = false
  void loadInvoices('reset')
}

function onTaxNoInput(ev: Event) {
  const target = ev.target as HTMLInputElement
  const cleaned = target.value.replace(/\s+/g, '').replace(/[^A-Za-z0-9-]/g, '').toUpperCase().slice(0, 64)
  applyForm.tax_no = cleaned
  target.value = cleaned
}

async function onRefresh() {
  if (!mounted.value) return
  // 先复核当前会话 customer_id/site_id 是否切换；切换时 onContextReset 已清空并重载
  const changed = await checkIdentitySwitch()
  if (!changed && authenticated.value) await loadInvoices('reset')
}

async function loadApplyContext(force = false) {
  if (!force && (applyContextLoaded.value || applyLoadingContext.value)) return
  applyLoadingContext.value = true
  applyError.value = null
  if (force) {
    loadedDetailIds.value = []
    linesByContract.value = {}
  }
  try {
    const res = await transport.read<{ items?: unknown[] }>('/api/portal/contracts?limit=100')
    rawApplyContracts.value = res.data
    entityOptions.value = extractEntityOptionsFromContracts(res.data)
    applyContextLoaded.value = true
    if (entityOptions.value.length === 1) {
      applyForm.entity_id = entityOptions.value[0].entityId
      await onEntityChange()
    }
  } catch (err) {
    applyContextLoaded.value = true
    entityOptions.value = []
    contractOptionsForEntity.value = []
    rawApplyContracts.value = null
    // 401/403/409(03_008_PORTAL_CONTRACT)/5xx 均给出明确错误，绝不伪装成“未披露主体”降级
    applyError.value = invoiceErrorFromUnknown(err, 'apply')
  } finally {
    applyLoadingContext.value = false
  }
}

function linesForRow(row: { contract_id: string }): PortalLineOption[] {
  if (!row.contract_id) return []
  return linesByContract.value[row.contract_id] || []
}

async function loadContractLinesFor(contractId: string, force = false): Promise<void> {
  if (!contractId) return
  if (!force && loadedDetailIds.value.includes(contractId)) return
  if (!pendingContractIds.value.includes(contractId)) pendingContractIds.value.push(contractId)
  const listLines = contractOptionsForEntity.value.find((c) => c.contractId === contractId)?.lines || []
  try {
    const res = await transport.read<Record<string, unknown>>(`/api/portal/contracts/${encodeURIComponent(contractId)}`)
    const detailEntity = res.data && typeof res.data.entity_id === 'string' ? res.data.entity_id : ''
    let resolved = resolveContractLines(res.data, listLines)
    if (detailEntity && detailEntity !== applyForm.entity_id) {
      resolved = []
    }
    linesByContract.value[contractId] = resolved
    if (!loadedDetailIds.value.includes(contractId)) loadedDetailIds.value.push(contractId)
  } catch {
    linesByContract.value[contractId] = listLines
  } finally {
    pendingContractIds.value = pendingContractIds.value.filter((id) => id !== contractId)
  }
}

async function onEntityChange() {
  applyError.value = null
  applySuccess.value = null
  contractOptionsForEntity.value = extractContractOptionsForEntity(rawApplyContracts.value, applyForm.entity_id)
  const firstWithLines = contractOptionsForEntity.value.find((c) => c.lines.length > 0)
  const defaultCid = firstWithLines?.contractId || contractOptionsForEntity.value[0]?.contractId || ''
  applyForm.lines = [newLineRow(defaultCid)]
  await Promise.all(contractOptionsForEntity.value.map((c) => loadContractLinesFor(c.contractId)))
}

async function onRowContractChange(idx: number) {
  const row = applyForm.lines[idx]
  if (!row) return
  if (row.contract_id && !contractOptionsForEntity.value.some((c) => c.contractId === row.contract_id)) {
    row.contract_id = ''
  }
  row.line_id = ''
  row.amount = ''
  if (row.contract_id) await loadContractLinesFor(row.contract_id)
}

function onRowLineChange(idx: number, ev?: Event) {
  const row = applyForm.lines[idx]
  if (!row) return
  const opt = linesForRow(row).find((o) => o.lineId === row.line_id)
  if (!opt) return
  if (opt.gift) {
    row.line_id = ''
    row.amount = ''
    // 原值同为 '' 时 Vue 不触发重渲染，显式同步 select DOM 防止被篡改的 DOM 残留赠送值
    if (ev?.target instanceof HTMLSelectElement) ev.target.value = ''
    applyClientErrors.value = ['所选标的为赠送标的，赠送行不可开票（已禁用选择）。']
    return
  }
  applyClientErrors.value = []
  row.tax_rate = opt.defaultTaxRate || '0.13'
  if (opt.amount && !/^0+(?:\.0+)?$/.test(opt.amount)) row.amount = opt.amount
}

function addApplyLine() {
  applyForm.lines.push(newLineRow(applyForm.lines[0]?.contract_id || contractOptionsForEntity.value[0]?.contractId || ''))
}

function removeApplyLine(idx: number) {
  if (applyForm.lines.length <= 1) return
  applyForm.lines.splice(idx, 1)
}

async function ensureCsrf(): Promise<string> {
  if (csrfMemory) return csrfMemory
  const res = await rawFetch('/api/portal/csrf', { method: 'GET' })
  const d = (res.body.data || {}) as Record<string, unknown>
  const token = typeof d.csrf === 'string' ? d.csrf : typeof d.csrf_token === 'string' ? d.csrf_token : ''
  if (res.status !== 200 || !token) {
    throw Object.assign(new Error('获取防伪令牌失败'), { status: res.status, code: 'CSRF_FETCH_FAILED' })
  }
  csrfMemory = token
  return token
}

async function submitApply() {
  if (applySubmitting.value || submitDisabled.value) return
  applyError.value = null
  applySuccess.value = null
  applySuccessRequestId.value = ''
  applyFieldErrors.value = {}
  applyClientErrors.value = []

  // 绝不从手工输入兜底 entity_id：仅接受下拉选择器中由客户可见合同提取出的主体
  if (!applyForm.entity_id || !entityOptions.value.some((e) => e.entityId === applyForm.entity_id)) {
    applyClientErrors.value = ['签约主体必须来自系统按客户可见合同列出的主体，当前无可选主体时不能提交。']
    return
  }

  const srcErrors = validateApplyLineSources(
    applyForm.lines.map((l) => ({ contract_id: l.contract_id, line_id: l.line_id })),
    linesByContract.value,
    applyForm.entity_id,
    contractEntityById.value,
  )
  if (srcErrors.length) {
    applyClientErrors.value = srcErrors
    return
  }

  const itemsInput = applyForm.lines.map((l) => ({
    line_id: l.line_id || '',
    amount: l.amount,
    tax_rate: l.tax_rate,
  }))
  const built = buildPortalApplyBody(
    {
      entity_id: applyForm.entity_id,
      buyer_name: applyForm.buyer_name,
      tax_no: applyForm.tax_no,
      invoice_kind: applyForm.invoice_kind,
      destination: applyForm.destination,
      items: itemsInput,
    },
    { disallowedLineIds: disallowedGiftLineIds.value },
  )
  if (!built.ok || !built.body) {
    applyClientErrors.value = built.errors
    applyFieldErrors.value = built.fieldErrors
    return
  }
  if (!applyIdempotencyKey) applyIdempotencyKey = newKey('inv-apply')

  applySubmitting.value = true
  try {
    const csrf = await ensureCsrf()
    const res = await rawFetch('/api/portal/invoice-requests', {
      method: 'POST',
      headers: { 'X-CSRF-Token': csrf, 'Idempotency-Key': applyIdempotencyKey },
      body: built.body,
    })
    if (res.status === 200 && res.body.code === 'OK') {
      const d = (res.body.data || {}) as Record<string, unknown>
      const rid = typeof d.request_id === 'string' ? d.request_id : ''
      applySuccessRequestId.value = rid
      const stText = typeof d.status === 'string' && d.status ? d.status : 'pending（待审核）'
      applySuccess.value = `开票申请已提交，进入财务审核；审核与开票进度可在已交付票据或联系对接财务查询。申请编号 request_id：${rid || '—'}，当前状态：${stText}，本次预留占用：${String(d.reserved ?? '—')} 元。`
      applyIdempotencyKey = newKey('inv-apply')
      const keepCid = applyForm.lines[0]?.contract_id || ''
      applyForm.lines = [newLineRow(keepCid)]
      applyForm.destination = ''
      return
    }
    const code = String(res.body.code || '')
    if (code === 'CSRF_FAILED' || code === 'CSRF_REQUIRED') csrfMemory = ''
    const errView = applyInvoiceErrorView(res.status, code, String(res.body.message || ''), res.body.errors)
    applyError.value = errView
    applyFieldErrors.value = errView.fieldErrors
  } catch (e) {
    const status = e && typeof e === 'object' && 'status' in (e as object) ? Number((e as { status: number }).status) : 0
    applyError.value = invoicePortalErrorView(status, 'CSRF_FETCH_FAILED', e instanceof Error ? e.message : '防伪令牌获取失败')
  } finally {
    applySubmitting.value = false
  }
}

function lineFieldError(idx: number, sub: string): string {
  return applyFieldErrors.value[`items[${idx}].${sub}`] || applyFieldErrors.value[`items.${sub}`] || ''
}

onMounted(() => {
  mounted.value = true
  applyIdempotencyKey = newKey('inv-apply')
  void loadSessionAndData()
})

onBeforeUnmount(() => {
  // 离开页面即清空组件内票据与 CSRF 引用，防会话切换后旧视图残留
  items.value = []
  csrfMemory = ''
})
</script>

<template>
  <main class="container portal-invoices-page" data-test="portal-invoices-page" data-ui-code="UI-06-11">
    <div class="page-top">
      <div>
        <p class="crumb"><a href="/portal">客户中心</a> / 我的发票</p>
        <h1>我的发票</h1>
        <p class="subtitle">查看已开具并交付的票据，或基于已披露合同提交开票申请。</p>
      </div>
      <div class="top-actions">
        <button type="button" class="btn btn-outline btn-sm" :disabled="loading || !mounted" data-test="portal-invoices-refresh" @click="onRefresh">
          {{ loading ? '加载中…' : '刷新票据' }}
        </button>
      </div>
    </div>

    <section class="info-card privacy-card" data-test="portal-invoices-privacy">
      <h2>票据字段与数据隔离说明</h2>
      <p>
        本页仅展示<strong>已交付且未作废、并已向您当前企业成员授权金额/节点披露</strong>的合同项下票据。
        列表严格仅返回契约字段（<code>id</code>、<code>invoice_no</code>、<code>gross</code>、<code>status</code>、<code>file_id</code>、<code>binding_id</code>），
        不展示税额、合同明细、申请编号、审批记录或税号等信息；不同客户企业之间的票据完全隔离。
      </p>
      <p class="muted-note">
        当前登录区采用 SSR 静态壳 + 浏览器客户端私有取数（响应 Cache-Control: no-store，页面禁止搜索引擎索引 noindex,nofollow,noarchive）。
        本页不提供文件下载或附件入口（file_id 仅按契约字段展示标识）。
      </p>
    </section>

    <div class="tabs-bar" role="tablist" aria-label="发票视图切换">
      <button
        type="button"
        role="tab"
        :aria-selected="activeTab === 'invoices'"
        class="tab-btn"
        :class="{ active: activeTab === 'invoices' }"
        data-test="tab-invoices"
        @click="switchTab('invoices')"
      >
        已交付票据
      </button>
      <button
        type="button"
        role="tab"
        :aria-selected="activeTab === 'apply'"
        class="tab-btn"
        :class="{ active: activeTab === 'apply' }"
        data-test="tab-apply"
        @click="switchTab('apply')"
      >
        申请开票
      </button>
    </div>

    <!-- SSR 初始壳 / 客户端加载前：绝不输出票据明细 -->
    <div v-if="!mounted || identityChecking" class="ssr-shell" data-test="portal-invoices-ssr-shell">
      <p class="loading-text">正在确认客户登录身份并加载私有票据列表…</p>
    </div>

    <!-- 未登录：客户端会话核验未通过（正常路径已被守卫重定向，此处兜底不泄露任何数据） -->
    <div v-else-if="!authenticated" class="form-card login-card" data-test="portal-invoices-login-required">
      <span class="status-pill status-warn">未登录客户账号</span>
      <h2>请先登录客户中心</h2>
      <p>发票属于客户私有数据。匿名会话或未登录访问不会获取任何票据数据。</p>
      <a class="btn btn-primary" data-test="portal-invoices-go-login" href="/portal/login">前往客户登录</a>
    </div>

    <template v-else>
      <!-- Tab 1：已交付票据 -->
      <section v-if="activeTab === 'invoices'" class="list-section" data-test="portal-invoices-list-section">
        <div class="list-meta">
          <span>当前客户企业标识：<code data-test="portal-current-customer-id">{{ customerId || '—' }}</code></span>
          <span>已加载 <strong>{{ items.length }}</strong> 张票据</span>
        </div>

        <div class="filter-bar form-card" data-test="portal-invoice-contract-filter-bar">
          <label class="filter-label" for="portal-contract-filter-select">合同筛选（contract_id，可选）</label>
          <select
            id="portal-contract-filter-select"
            v-model="contractIdFilter"
            class="filter-select"
            data-test="portal-invoice-contract-filter"
            @change="applyContractFilter"
          >
            <option value="">全部已交付票据</option>
            <option v-for="c in contractFilterOptions" :key="c.contractId" :value="c.contractId">{{ c.label }}</option>
            <option
              v-if="contractIdFilter && !contractFilterOptions.some((c) => c.contractId === contractIdFilter)"
              :value="contractIdFilter"
            >
              指定合同 {{ contractIdFilter.slice(0, 8) }}…（服务端核验归属与披露）
            </option>
          </select>
          <button
            v-if="contractIdFilter"
            type="button"
            class="btn btn-outline btn-sm"
            data-test="portal-invoice-filter-clear"
            @click="contractIdFilter = ''; applyContractFilter()"
          >
            清空筛选
          </button>
          <p v-if="contractFilterNotice" class="muted-note">{{ contractFilterNotice }}</p>
        </div>
        <p class="muted-note list-note">
          列表展示发票号码、价税合计、开票/红冲状态；票面抬头、税额明细以已开具发票原件为准（原件下载待文件服务开放）。负值价税合计为红冲金额。
        </p>

        <div v-if="notice" class="alert alert-info" data-test="portal-invoices-notice">{{ notice }}</div>

        <div v-if="error" class="alert alert-error error-card" data-test="portal-invoices-error" :data-error-kind="error.kind">
          <h3>{{ error.title }}</h3>
          <p>{{ error.message }}</p>
          <p class="muted-note">{{ error.hint }}</p>
          <a v-if="error.showLogin" class="btn btn-primary btn-sm" href="/portal/login">重新登录</a>
          <button v-else-if="error.retryable" type="button" class="btn btn-outline btn-sm" @click="loadInvoices('reset')">重试加载</button>
        </div>

        <div v-else-if="!loading && items.length === 0" class="form-card empty-card" data-test="portal-invoices-empty">
          <h3>暂无已交付票据</h3>
          <p>当您的开票申请完成开具并交付后，票据会出现在此处。若刚完成申请，请稍候刷新或联系对接销售。</p>
        </div>

        <div v-if="items.length" class="invoice-grid" data-test="portal-invoices-grid">
          <article
            v-for="inv in items"
            :key="inv.id"
            class="invoice-card"
            data-test="portal-invoice-card"
            :data-invoice-id="inv.id"
            data-field-keys="id,invoice_no,gross,status,file_id,binding_id"
          >
            <div class="invoice-head">
              <div>
                <span class="field-label">发票号码（invoice_no）</span>
                <strong class="invoice-no" data-test="invoice-no">{{ inv.invoice_no }}</strong>
              </div>
              <span class="status-pill" :class="portalInvoiceStatusClass(inv.status)" data-test="invoice-status">
                {{ portalInvoiceStatusLabel(inv.status) }}
              </span>
            </div>
            <div class="invoice-amount">
              <span class="field-label">价税合计（gross）</span>
              <strong class="money" :class="{ 'money-red': isRedInvoiceGross(inv.gross) }" data-test="invoice-gross" :data-value="inv.gross">
                ¥ {{ formatPortalMoneyText(inv.gross) }}
              </strong>
              <span v-if="isRedInvoiceGross(inv.gross)" class="red-tag" data-test="invoice-red-badge">红冲金额（负值票）</span>
            </div>
            <dl class="invoice-fields">
              <div>
                <dt>票据标识（id）</dt>
                <dd class="mono" data-test="invoice-id">{{ inv.id }}</dd>
              </div>
              <div>
                <dt>文件标识（file_id）</dt>
                <dd class="mono" data-test="invoice-file-id">{{ inv.file_id || '—' }}</dd>
              </div>
              <div>
                <dt>绑定标识（binding_id）</dt>
                <dd class="mono" data-test="invoice-binding-id">{{ inv.binding_id === null ? '—（暂无回款绑定）' : inv.binding_id }}</dd>
              </div>
            </dl>
          </article>
        </div>

        <div class="load-more-bar">
          <button
            v-if="hasMore"
            type="button"
            class="btn btn-outline"
            :disabled="loadingMore"
            data-test="portal-invoices-load-more"
            @click="loadInvoices('more')"
          >
            {{ loadingMore ? '正在加载…' : '加载更多' }}
          </button>
          <span v-else-if="items.length && !loading" class="muted-note">已展示全部已交付票据</span>
        </div>

        <div v-if="items.length && !error" class="form-card tax-summary-bar" data-test="portal-invoice-tax-summary">
          <strong data-test="portal-invoice-gross-sum">
            当前已加载 {{ items.length }} 张票据含税合计：¥ {{ formatPortalMoneyText(sumPortalInvoiceGross(items)) }}（仅当前已加载页范围）
          </strong>
          <span class="muted-note" data-test="portal-invoice-net-tax-na">
            不含税额/税额合计：—（接口未提供税额拆分，以票面原件为准）
          </span>
        </div>
      </section>

      <!-- Tab 2：申请开票（严格按 §11.3.3 数据源与降级规则） -->
      <section v-else class="apply-section form-card" data-test="portal-invoices-apply-section">
        <h2>提交开票申请</h2>
        <p class="muted-note">
          申请提交后进入待审核状态并占用合同预留额度（reserved）。请确保购方名称、税号与您所在客户企业档案一致。
          员工端不提供代客创建，本页亦不会写死或要求手工输入我方主体 UUID，更不会伪造合同标的 line_id。
        </p>

        <div v-if="applyLoadingContext" class="alert alert-info" data-test="portal-apply-loading">正在读取您可见的合同主体…</div>

        <template v-else>
          <div v-if="!entityOptions.length && !applyError" class="alert alert-warn" data-test="portal-apply-no-entity">
            <strong>暂无可开票合同主体，请联系您的对接销售确认</strong>
            <p>
              当前客户门户合同列表未披露签约主体标识（entity_id，可能披露范围已收窄至标题/版本或字段被隐藏），为避免误填或泄露内部主体信息，暂不开放主体选择。
              请联系您的对接销售确认可开票主体与金额披露范围后再提交申请。
            </p>
          </div>

          <form v-if="entityOptions.length" class="apply-form" data-test="portal-apply-form" @submit.prevent="submitApply">
            <div class="form-grid">
              <label class="form-field">
                <span>签约/销方主体（entity_id）*</span>
                <select v-model="applyForm.entity_id" data-test="portal-apply-entity-select" @change="onEntityChange">
                  <option value="">请选择签约主体</option>
                  <option v-for="opt in entityOptions" :key="opt.entityId" :value="opt.entityId">{{ opt.label }}</option>
                </select>
                <small class="muted-note">仅列出您可见合同披露的真实主体，不支持手工输入 UUID；当前绑定 entity_id：</small>
                <small class="mono" data-test="portal-apply-entity-value">{{ applyForm.entity_id || '（未选择）' }}</small>
              </label>
              <label class="form-field">
                <span>发票类型（invoice_kind）*</span>
                <select v-model="applyForm.invoice_kind" data-test="portal-apply-kind-select">
                  <option value="vat_special">增值税专用发票（vat_special）</option>
                  <option value="vat_normal">增值税普通发票（vat_normal）</option>
                </select>
              </label>
              <label class="form-field">
                <span>购方名称（buyer_name）*</span>
                <input v-model="applyForm.buyer_name" type="text" maxlength="200" placeholder="须与客户档案名称完全一致" data-test="portal-apply-buyer-input" />
                <small class="muted-note">购方抬头应与合同购方主体一致，不一致将被驳回（422 06_012_BUYER_MISMATCH）</small>
              </label>
              <label class="form-field">
                <span>购方税号（tax_no，自动去空格转大写）*</span>
                <input
                  :value="applyForm.tax_no"
                  type="text"
                  maxlength="64"
                  placeholder="统一社会信用代码 / 纳税人识别号"
                  data-test="portal-apply-taxno-input"
                  @input="onTaxNoInput"
                />
              </label>
              <label class="form-field">
                <span>交付说明（destination）*</span>
                <input v-model="applyForm.destination" type="text" maxlength="200" placeholder="如：电子邮箱 finance@example.com" data-test="portal-apply-dest-input" />
              </label>
            </div>
            <p class="muted-note" data-test="portal-apply-basis-note">
              可开票额度按合同约定的生效金额、已确认应收或净回款（默认净回款）在提交时由系统逐行核验；申请金额口径为含税价税合计（元）。
            </p>

            <h3 class="sub-head">合同标的明细（lines[].line_id）</h3>
            <div v-if="entityLinesDegraded || applyForm.lines.some((r) => r.contract_id && !linesForRow(r).length)" class="alert alert-warn" data-test="portal-apply-no-lines">
              当前账号未获得合同明细查看授权，请联系企业管理员开通或联系对接销售协助申请。对应合同未披露标的明细（lines），提交按钮已禁用，不伪造 line_id。
            </div>

            <div v-for="(row, idx) in applyForm.lines" :key="idx" class="apply-line-row" :data-row-index="idx">
              <div class="line-grid">
                <label class="form-field">
                  <span>所属合同（辅助筛选，不提交）</span>
                  <select v-model="row.contract_id" data-test="portal-apply-contract-select" @change="onRowContractChange(idx)">
                    <option value="">请选择所属合同</option>
                    <option v-for="opt in contractOptionsForEntity" :key="opt.contractId" :value="opt.contractId">{{ opt.label }}</option>
                  </select>
                </label>
                <label class="form-field">
                  <span>合同标的（line_id）*</span>
                  <select v-model="row.line_id" data-test="portal-apply-line-select" :data-row-index="idx" @change="onRowLineChange(idx, $event)">
                    <option value="">请选择可见标的</option>
                    <option
                      v-for="opt in linesForRow(row)"
                      :key="opt.lineId"
                      :value="opt.lineId"
                      :disabled="opt.gift"
                      :data-gift="opt.gift ? 'true' : 'false'"
                    >
                      {{ opt.label }}
                    </option>
                  </select>
                  <small v-if="lineFieldError(idx, 'line_id')" class="err-text">{{ lineFieldError(idx, 'line_id') }}</small>
                </label>
                <label class="form-field">
                  <span>申请金额（amount，元）*</span>
                  <input v-model="row.amount" type="text" inputmode="decimal" placeholder="如 1000.00" data-test="portal-apply-amount-input" />
                  <small v-if="lineFieldError(idx, 'amount')" class="err-text">{{ lineFieldError(idx, 'amount') }}</small>
                </label>
                <label class="form-field">
                  <span>税率比例（tax_rate，0～1，最多 8 位小数）*</span>
                  <input v-model="row.tax_rate" type="text" placeholder="如 0.13000000" data-test="portal-apply-taxrate-input" />
                  <small v-if="lineFieldError(idx, 'tax_rate')" class="err-text">{{ lineFieldError(idx, 'tax_rate') }}</small>
                </label>
                <div class="line-remove">
                  <button v-if="applyForm.lines.length > 1" type="button" class="btn btn-outline btn-sm" @click="removeApplyLine(idx)">移除</button>
                </div>
              </div>
            </div>

            <div class="form-card tax-summary-bar apply-preview-bar" data-test="portal-apply-preview">
              <strong data-test="portal-apply-preview-gross">申请含税合计（Σ amount）：¥ {{ formatPortalMoneyText(previewTotals.gross) }}</strong>
              <span class="muted-note" data-test="portal-apply-preview-tax-untaxed">
                预估税额 ¥{{ formatPortalMoneyText(previewTotals.tax) }} / 预估不含税 ¥{{ formatPortalMoneyText(previewTotals.untaxed) }}（仅参考，最终未税额与税额以实际开具票面 013 为准）
              </span>
            </div>

            <div class="form-actions">
              <button type="button" class="btn btn-outline btn-sm" data-test="portal-apply-add-line" @click="addApplyLine">添加明细行</button>
              <button type="button" class="btn btn-outline btn-sm" data-test="portal-apply-reload-context" :disabled="applyLoadingContext" @click="loadApplyContext(true)">
                刷新合同与主体
              </button>
              <button
                type="submit"
                class="btn btn-primary"
                :disabled="submitDisabled"
                data-test="portal-apply-submit"
              >
                {{ applySubmitting ? '提交中…' : '提交开票申请' }}
              </button>
            </div>
          </form>

          <!-- 无可选主体时仍展示禁用态提交按钮，方便明确当前不可提交 -->
          <div v-if="!entityOptions.length" class="form-actions">
            <button type="button" class="btn btn-primary" disabled data-test="portal-apply-submit">提交开票申请（暂不可提交）</button>
          </div>

          <div v-if="applyClientErrors.length" class="alert alert-warn" data-test="portal-apply-client-errors">
            <ul>
              <li v-for="(e, i) in applyClientErrors" :key="i">{{ e }}</li>
            </ul>
          </div>

          <div v-if="applyError" class="alert alert-error" data-test="portal-apply-error" :data-error-kind="applyError.kind">
            <div v-if="applyError.kind === 'forbidden'" class="forbidden-banner-head" data-test="portal-apply-no-permission" :data-error-kind="applyError.kind">
              无权限提示：{{ applyError.title }}
            </div>
            <h4>{{ applyError.title }}</h4>
            <p>{{ applyError.message }}</p>
            <p class="muted-note">{{ applyError.hint }}</p>
            <ul v-if="applyError.limitIssues.length" class="limit-issues" data-test="portal-apply-limit-issues">
              <li
                v-for="(li, i) in applyError.limitIssues"
                :key="i"
                data-test="portal-apply-limit-issue"
                :data-line-id="li.lineId || ''"
                :data-available="li.available || ''"
                :data-requested="li.requested || ''"
              >
                <span v-if="li.row">第 {{ li.row }} 行 · </span>
                标的 <code>{{ li.lineId || '—' }}</code>：当前可用额度
                <strong>{{ li.available || '—' }}</strong> 元，本次申请 <strong>{{ li.requested || '—' }}</strong> 元
              </li>
            </ul>
          </div>

          <div v-if="applySuccess" class="alert alert-success" data-test="portal-apply-success" :data-request-id="applySuccessRequestId">{{ applySuccess }}</div>
        </template>
      </section>
    </template>
  </main>
</template>

<style scoped>
.portal-invoices-page {
  padding-top: 24px;
  padding-bottom: 48px;
}
.crumb {
  font-size: 13px;
  color: #64748b;
  margin-bottom: 8px;
}
.page-top {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 16px;
  flex-wrap: wrap;
}
.subtitle {
  color: #475569;
  margin-top: 6px;
}
.privacy-card {
  margin-top: 18px;
}
.privacy-card h2 {
  font-size: 16px;
  margin-bottom: 8px;
}
.privacy-card p {
  font-size: 13px;
  line-height: 1.7;
}
.muted-note {
  color: #64748b;
  font-size: 12px;
  margin-top: 6px;
}
.tabs-bar {
  display: flex;
  gap: 8px;
  margin: 20px 0 16px;
  border-bottom: 1px solid #e2e8f0;
}
.tab-btn {
  border: none;
  background: transparent;
  padding: 10px 18px;
  font-size: 15px;
  color: #475569;
  cursor: pointer;
  border-bottom: 2px solid transparent;
}
.tab-btn.active {
  color: #1d4ed8;
  font-weight: 600;
  border-bottom-color: #1d4ed8;
}
.ssr-shell {
  padding: 32px;
  text-align: center;
  border: 1px dashed #cbd5e1;
  border-radius: 8px;
  color: #64748b;
}
.login-card h2,
.empty-card h3 {
  margin: 12px 0 8px;
}
.login-card p,
.empty-card p {
  margin-bottom: 16px;
  color: #475569;
}
.list-meta {
  display: flex;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 12px;
  font-size: 13px;
  color: #475569;
  margin-bottom: 12px;
}
.error-card h3 {
  margin: 0 0 6px;
  font-size: 16px;
}
.invoice-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(340px, 1fr));
  gap: 14px;
}
.invoice-card {
  border: 1px solid #e2e8f0;
  border-radius: 10px;
  background: #fff;
  padding: 18px;
  box-shadow: 0 1px 3px rgba(15, 23, 42, 0.04);
}
.invoice-head {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 10px;
}
.field-label {
  display: block;
  font-size: 12px;
  color: #64748b;
  margin-bottom: 4px;
}
.invoice-no {
  font-size: 17px;
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
}
.invoice-amount {
  margin: 14px 0;
  padding: 12px;
  background: #f8fafc;
  border-radius: 8px;
}
.money {
  font-size: 22px;
  color: #0f172a;
}
.money-red {
  color: #dc2626;
}
.red-tag {
  display: inline-block;
  margin-left: 10px;
  padding: 2px 8px;
  border-radius: 4px;
  background: #fee2e2;
  color: #b91c1c;
  font-size: 12px;
  font-weight: 600;
}
.filter-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
  margin-bottom: 10px;
  padding: 12px 14px;
}
.filter-label {
  font-size: 13px;
  color: #334155;
}
.filter-select {
  min-width: 260px;
  max-width: 100%;
  border: 1px solid #cbd5e1;
  border-radius: 6px;
  padding: 7px 10px;
  font-size: 13px;
  background: #fff;
}
.filter-bar p {
  flex-basis: 100%;
  margin: 0;
}
.list-note {
  margin-bottom: 12px;
}
.tax-summary-bar {
  margin-top: 18px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.invoice-fields {
  margin: 0;
  display: grid;
  gap: 8px;
  font-size: 12px;
}
.invoice-fields dt {
  color: #64748b;
}
.invoice-fields dd {
  margin: 2px 0 0;
  color: #334155;
}
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  word-break: break-all;
}
.load-more-bar {
  margin-top: 18px;
  text-align: center;
}
.apply-section h2 {
  font-size: 18px;
  margin-bottom: 6px;
}
.form-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
  gap: 14px;
  margin-top: 16px;
}
.form-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 13px;
  color: #334155;
  min-width: 0;
}
.form-field input,
.form-field select {
  border: 1px solid #cbd5e1;
  border-radius: 6px;
  padding: 9px 10px;
  font-size: 14px;
  background: #fff;
  width: 100%;
  min-width: 0;
  max-width: 100%;
  box-sizing: border-box;
}
.sub-head {
  font-size: 15px;
  margin: 20px 0 10px;
}
.apply-line-row {
  border: 1px solid #e2e8f0;
  border-radius: 8px;
  padding: 12px;
  margin-bottom: 10px;
}
.line-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(210px, 1fr));
  gap: 12px;
  align-items: end;
}
.line-grid .form-field,
.line-grid .line-remove {
  min-width: 0;
}
.alert-warn {
  background: #fffbeb;
  border: 1px solid #fde68a;
  color: #92400e;
  border-radius: 8px;
  padding: 12px 14px;
  margin: 10px 0;
}
.alert-warn strong {
  display: block;
  margin-bottom: 4px;
  color: #78350f;
}
.forbidden-banner-head {
  font-size: 15px;
  font-weight: 700;
  color: #991b1b;
  margin-bottom: 6px;
  padding-bottom: 6px;
  border-bottom: 1px solid #fecaca;
}
.apply-preview-bar {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin-top: 12px;
}
.form-actions {
  flex-wrap: wrap;
}
.line-remove {
  padding-bottom: 2px;
}
.form-actions {
  display: flex;
  gap: 12px;
  align-items: center;
  margin-top: 14px;
}
.err-text {
  color: #dc2626;
  font-size: 12px;
  display: block;
  word-break: break-all;
}
.limit-issues {
  margin: 8px 0 0;
  padding-left: 18px;
  font-size: 13px;
}
/* main.css 的 .alert 为单行横向 flex；多段错误/降级/无权限提示在本页改为纵向块级排布 */
.error-card,
.apply-section .alert {
  flex-direction: column;
  align-items: flex-start;
  gap: 8px;
}
.error-card > *,
.apply-section .alert > * {
  max-width: 100%;
}
.error-card h3,
.apply-section .alert h4 {
  margin: 0;
  font-size: 15px;
}
.apply-section .alert p {
  margin: 0;
}
.limit-issues li {
  margin-bottom: 4px;
}
@media (max-width: 768px) {
  .line-grid {
    grid-template-columns: 1fr;
  }
  .invoice-grid {
    grid-template-columns: 1fr;
  }
}
</style>
