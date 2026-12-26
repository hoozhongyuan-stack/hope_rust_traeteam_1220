<script setup lang="ts">
import { onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import { usePortalTicketClient } from '../../../composables/usePortalTicketClient'
import {
  buildPortalApplyBody,
  extractContractFilterOptions,
  extractEntityOptionsFromContracts,
  extractLineOptionsFromContractDetail,
  formatPortalMoneyText,
  invoicePortalErrorView,
  isRedInvoiceGross,
  normalizePortalInvoiceItems,
  portalInvoicePageMeta,
  portalInvoiceStatusClass,
  portalInvoiceStatusLabel,
  shouldRetryWithoutCursor,
  sumPortalInvoiceGross,
  type ContractFilterOption,
  type EntityOption,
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
const entityOptions = ref<EntityOption[]>([])
const contractLinesLoading = ref(false)
const contractLinesError = ref('')
const lineOptions = ref<PortalLineOption[]>([])
const applyLoadingContext = ref(false)
const applyContextLoaded = ref(false)
const applySubmitting = ref(false)
const applyError = ref<PortalInvoiceErrorView | null>(null)
const applySuccess = ref<string | null>(null)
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
  lines: [{ line_id: '', amount: '', tax_rate: '0.13' }] as Array<{ line_id: string; amount: string; tax_rate: string }>,
})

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
  lineOptions.value = []
  applyContextLoaded.value = false
  applyForm.entity_id = ''
  applyForm.buyer_name = ''
  applyForm.tax_no = ''
  applyForm.destination = ''
  applyForm.lines = [{ line_id: '', amount: '', tax_rate: '0.13' }]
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

async function loadApplyContext() {
  if (applyContextLoaded.value || applyLoadingContext.value) return
  applyLoadingContext.value = true
  applyError.value = null
  try {
    const res = await transport.read<{ items?: unknown[] }>('/api/portal/contracts')
    entityOptions.value = extractEntityOptionsFromContracts(res.data?.items || [])
    applyContextLoaded.value = true
    if (entityOptions.value.length === 1) {
      applyForm.entity_id = entityOptions.value[0].entityId
      await loadLinesForCurrentEntity()
    }
  } catch (err) {
    applyContextLoaded.value = true
    entityOptions.value = []
    if (err && typeof err === 'object' && 'status' in (err as Record<string, unknown>)) {
      const e = err as { status: number; code?: string; message?: string }
      if (e.status === 403 || e.status === 401) {
        applyError.value = invoicePortalErrorView(e.status, String(e.code || ''), String(e.message || ''), null)
      }
    }
  } finally {
    applyLoadingContext.value = false
  }
}

async function loadLinesForCurrentEntity() {
  lineOptions.value = []
  applyForm.lines = [{ line_id: '', amount: '', tax_rate: '0.13' }]
  contractLinesError.value = ''
  const entity = entityOptions.value.find((e) => e.entityId === applyForm.entity_id)
  if (!entity?.contractId) return
  contractLinesLoading.value = true
  try {
    const res = await transport.read<Record<string, unknown>>(`/api/portal/contracts/${encodeURIComponent(entity.contractId)}`)
    lineOptions.value = extractLineOptionsFromContractDetail(res.data || {})
  } catch {
    lineOptions.value = []
    contractLinesError.value = '合同标的明细读取受限'
  } finally {
    contractLinesLoading.value = false
  }
}

function onEntityChange() {
  void loadLinesForCurrentEntity()
}

function addApplyLine() {
  applyForm.lines.push({ line_id: '', amount: '', tax_rate: '0.13' })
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
  if (applySubmitting.value) return
  applyError.value = null
  applySuccess.value = null
  applyFieldErrors.value = {}
  applyClientErrors.value = []

  // 绝不从手工输入兜底 entity_id：仅接受下拉选择器中由客户可见合同提取出的主体
  if (!applyForm.entity_id || !entityOptions.value.some((e) => e.entityId === applyForm.entity_id)) {
    applyClientErrors.value = ['签约主体必须来自系统按客户可见合同列出的主体，当前无可选主体时不能提交。']
    return
  }

  const itemsInput = applyForm.lines.map((l) => ({
    line_id: l.line_id || '',
    amount: l.amount,
    tax_rate: l.tax_rate,
  }))
  const built = buildPortalApplyBody({
    entity_id: applyForm.entity_id,
    buyer_name: applyForm.buyer_name,
    tax_no: applyForm.tax_no,
    invoice_kind: applyForm.invoice_kind,
    destination: applyForm.destination,
    items: itemsInput,
  })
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
      applySuccess.value = `申请已提交，申请编号 ${String(d.request_id || '—')}，当前预留占用 ${String(d.reserved ?? '—')} 元，待员工审核开票。`
      applyIdempotencyKey = newKey('inv-apply')
      applyForm.lines = [{ line_id: '', amount: '', tax_rate: '0.13' }]
      applyForm.destination = ''
      return
    }
    if (res.status === 403) csrfMemory = ''
    const errView = invoicePortalErrorView(res.status, String(res.body.code || ''), String(res.body.message || ''), res.body.errors)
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
          <div v-if="!entityOptions.length" class="alert alert-warn" data-test="portal-apply-no-entity">
            <strong>暂无可开票合同主体，请联系您的对接销售确认</strong>
            <p>
              当前客户门户合同列表未披露签约主体标识（entity_id），为避免误填或泄露内部主体信息，暂不开放主体选择。
              请联系您的对接销售确认可开票主体与金额披露范围后再提交申请。
            </p>
          </div>

          <form v-else class="apply-form" data-test="portal-apply-form" @submit.prevent="submitApply">
            <div class="form-grid">
              <label class="form-field">
                <span>签约/销方主体（entity_id）*</span>
                <select v-model="applyForm.entity_id" data-test="portal-apply-entity-select" @change="onEntityChange">
                  <option value="">请选择签约主体</option>
                  <option v-for="opt in entityOptions" :key="opt.entityId" :value="opt.entityId">{{ opt.label }}</option>
                </select>
                <small class="muted-note">仅列出您可见合同关联的签约主体</small>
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

            <h3 class="sub-head">合同标的明细（line_id）</h3>
            <div v-if="!lineOptions.length || !applyForm.entity_id" class="alert alert-info" data-test="portal-apply-no-lines">
              当前账号未获得合同明细查看授权，请联系企业管理员开通或联系对接销售协助申请
            </div>

            <div v-for="(row, idx) in applyForm.lines" :key="idx" class="apply-line-row">
              <div class="line-grid">
                <label class="form-field">
                  <span>合同标的（line_id）*</span>
                  <select v-model="row.line_id" data-test="portal-apply-line-select">
                    <option value="">请选择可见标的</option>
                    <option v-for="opt in lineOptions" :key="opt.lineId" :value="opt.lineId">{{ opt.label }}</option>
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

            <div class="form-actions">
              <button type="button" class="btn btn-outline btn-sm" data-test="portal-apply-add-line" @click="addApplyLine">添加明细行</button>
              <button
                type="submit"
                class="btn btn-primary"
                :disabled="applySubmitting || !entityOptions.length"
                data-test="portal-apply-submit"
              >
                {{ applySubmitting ? '提交中…' : '提交开票申请' }}
              </button>
            </div>
          </form>

          <!-- 无主体时仍展示禁用态提交按钮与明细提示，方便明确当前不可提交 -->
          <div v-if="!entityOptions.length" class="form-actions">
            <button type="button" class="btn btn-primary" disabled data-test="portal-apply-submit">提交开票申请（暂不可提交）</button>
          </div>

          <div v-if="applyClientErrors.length" class="alert alert-warn" data-test="portal-apply-client-errors">
            <ul>
              <li v-for="(e, i) in applyClientErrors" :key="i">{{ e }}</li>
            </ul>
          </div>

          <div v-if="applyError" class="alert alert-error" data-test="portal-apply-error" :data-error-kind="applyError.kind">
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

          <div v-if="applySuccess" class="alert alert-success" data-test="portal-apply-success">{{ applySuccess }}</div>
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
}
.form-field input,
.form-field select {
  border: 1px solid #cbd5e1;
  border-radius: 6px;
  padding: 9px 10px;
  font-size: 14px;
  background: #fff;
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
  grid-template-columns: 2fr 1.2fr 1fr auto;
  gap: 10px;
  align-items: end;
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
}
.limit-issues {
  margin: 8px 0 0;
  padding-left: 18px;
  font-size: 13px;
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
