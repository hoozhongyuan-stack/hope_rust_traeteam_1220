<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import {
  billEquation,
  billLineKindLabel,
  billPortalErrorView,
  billStatusMeta,
  buildBillConfirmBody,
  buildBillDisputeBody,
  buildBillListQuery,
  buildBillRouteQuery,
  canConfirmBillStatus,
  canSubmitDisputeOnStatus,
  findHigherPublishedBill,
  formatBillMoney,
  normalizePortalBillItems,
  pickPortalBillDetail,
  readBillRouteQuery,
  resolveOldRevisionTarget,
  type BillErrorContext,
  type BillErrorView,
  type PortalBillDetail,
  type PortalBillSummary,
} from '#shared/utils/bill-portal'
import { usePortalTicketClient } from '../../../composables/usePortalTicketClient'

definePageMeta({
  middleware: 'portal-guard',
  name: 'portal-bills',
})

useHead({
  title: '对账与账单 · 客户中心',
  meta: [{ name: 'robots', content: 'noindex, nofollow, noarchive' }],
})

const route = useRoute()
const router = useRouter()

interface FetchResult {
  status: number
  body: Record<string, unknown>
  etag?: string
}

let csrfMemory = ''

async function rawFetch(url: string, init: { method?: string; headers?: Record<string, string>; body?: unknown } = {}): Promise<FetchResult> {
  try {
    const res = await $fetch.raw(url, {
      method: (init.method || 'GET') as 'GET' | 'POST',
      headers: init.headers,
      body: init.body as Record<string, unknown> | undefined,
      ignoreResponseError: true,
      cache: 'no-store',
    })
    const data = res._data && typeof res._data === 'object' && !Array.isArray(res._data) ? (res._data as Record<string, unknown>) : {}
    return { status: res.status, body: data }
  } catch (err: unknown) {
    return {
      status: 0,
      body: { code: 'NETWORK_ERROR', message: err instanceof Error ? err.message : '网络连接异常，未确认请求结果' },
    }
  }
}

async function ensureCsrf(force = false): Promise<string> {
  if (csrfMemory && !force) return csrfMemory
  const r = await rawFetch('/api/portal/csrf')
  const d = (r.body.data || {}) as Record<string, unknown>
  csrfMemory = r.status === 200 ? String(d.csrf || d.csrf_token || '') : ''
  return csrfMemory
}

async function postWithCsrf(
  url: string,
  body: Record<string, unknown>,
  rowVersion: number,
  idempotencyKey: string,
): Promise<FetchResult> {
  let csrf = await ensureCsrf()
  for (let attempt = 0; attempt < 2; attempt++) {
    const res = await rawFetch(url, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        'X-CSRF-Token': csrf,
        'Idempotency-Key': idempotencyKey,
        'If-Match': String(rowVersion),
      },
      body,
    })
    if (res.body.code === 'CSRF_FAILED' || res.body.code === 'CSRF_REQUIRED') {
      csrf = await ensureCsrf(true)
      continue
    }
    return res
  }
  return { status: 403, body: { code: 'CSRF_REQUIRED', message: '安全校验令牌刷新失败，请刷新页面后重试' } }
}

function newKey(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') return crypto.randomUUID()
  return `idem-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 12)}`
}

// ---------------- 页面状态（SSR 初始值：无账单、无金额、纯加载壳） ----------------
const mounted = ref(false)
const sessionChecked = ref(false)
const sessionRedirecting = ref(false)
const initialQuery = readBillRouteQuery((route.query || {}) as Record<string, unknown>)

const entityIdFilter = ref(initialQuery.entityId)
const startsOnFilter = ref(initialQuery.startsOn)
const endsOnFilter = ref(initialQuery.endsOn)
const filterFormError = ref('')

const listItems = ref<PortalBillSummary[]>([])
const listLoading = ref(false)
const listError = ref<BillErrorView | null>(null)
const cursor = ref<string | null>(null)
const nextCursor = ref<string | null>(null)
const hasMore = ref(false)
const listNotice = ref('')
const listNoticeWarn = ref(false)

const selectedSummary = ref<PortalBillSummary | null>(null)
const selectedId = ref('')
const detail = ref<PortalBillDetail | null>(null)
const detailLoading = ref(false)
const detailError = ref<BillErrorView | null>(null)

const confirmAck = ref(false)
const confirmIdemKey = ref(newKey())
const confirmBusy = ref(false)
const confirmError = ref<BillErrorView | null>(null)
const confirmSuccessText = ref('')
const confirmDenied = ref(false)
/** 旧版 409 后仅当精确匹配同 chain_key/details 目标时填充，供用户手动点击切换；无匹配时为空（绝不自动跳转） */
const oldRevisionTargetId = ref('')
const oldRevisionSafeReason = ref('')
const switchNotice = ref('')

const disputeFormOpen = ref(false)
const disputeLineId = ref('')
const disputeAmount = ref('')
const disputeReason = ref('')
const disputeIdemKey = ref(newKey())
const disputeBusy = ref(false)
const disputeError = ref<BillErrorView | null>(null)
const disputeFieldErrors = reactive<{ lineId?: string; amount?: string; reason?: string }>({})
const disputeSuccessText = ref('')

let detailRequestSeq = 0

const currentStatus = computed(() => selectedSummary.value?.status || '')
const currentBadge = computed(() => billStatusMeta(currentStatus.value))
const currentEquation = computed(() => billEquation(detail.value))
const higherPublished = computed(() => findHigherPublishedBill(listItems.value, selectedSummary.value))
const oldRevisionTargetSummary = computed(() => {
  if (!oldRevisionTargetId.value) return null
  return listItems.value.find((b) => b.id === oldRevisionTargetId.value) || null
})

const entityOptions = computed(() => {
  const ids = Array.from(new Set(listItems.value.map((b) => b.entity_id).filter(Boolean)))
  if (entityIdFilter.value && !ids.includes(entityIdFilter.value)) ids.push(entityIdFilter.value)
  return ids
})

function syncUrlQuery() {
  if (!mounted.value || typeof router?.replace !== 'function') return
  const nextQuery = buildBillRouteQuery({
    entityId: entityIdFilter.value,
    startsOn: startsOnFilter.value,
    endsOn: endsOnFilter.value,
    selectedId: selectedId.value,
  })
  void router.replace({ path: '/portal/bills', query: nextQuery })
}

function parseErrorPayload(r: FetchResult, context: BillErrorContext): BillErrorView {
  return billPortalErrorView(r.status, String(r.body.code || ''), typeof r.body.message === 'string' ? r.body.message : '', {
    requestId: typeof r.body.request_id === 'string' ? r.body.request_id : '',
    context,
    issues: r.body.errors,
    details: r.body.details,
  })
}

async function redirectToLoginIfNeeded(err: BillErrorView) {
  if (err.kind !== 'login') return
  sessionRedirecting.value = true
  clearPrivateData()
  const fullPath = typeof route.fullPath === 'string' && route.fullPath.startsWith('/') && !route.fullPath.startsWith('//') ? route.fullPath : '/portal/bills'
  await navigateTo({ path: '/portal/login', query: { return_path: fullPath } })
}

function resetConfirmState() {
  confirmAck.value = false
  confirmIdemKey.value = newKey()
  confirmBusy.value = false
  confirmError.value = null
  confirmSuccessText.value = ''
  confirmDenied.value = false
  oldRevisionTargetId.value = ''
  oldRevisionSafeReason.value = ''
  switchNotice.value = ''
}

function resetDisputeFormState() {
  disputeFormOpen.value = false
  disputeLineId.value = ''
  disputeAmount.value = ''
  disputeReason.value = ''
  disputeIdemKey.value = newKey()
  disputeBusy.value = false
  disputeError.value = null
  disputeFieldErrors.lineId = undefined
  disputeFieldErrors.amount = undefined
  disputeFieldErrors.reason = undefined
  disputeSuccessText.value = ''
}

function clearPrivateData() {
  ++detailRequestSeq
  listItems.value = []
  listLoading.value = false
  listError.value = null
  cursor.value = null
  nextCursor.value = null
  hasMore.value = false
  listNotice.value = ''
  listNoticeWarn.value = false
  selectedSummary.value = null
  selectedId.value = ''
  detail.value = null
  detailLoading.value = false
  detailError.value = null
  resetConfirmState()
  resetDisputeFormState()
}

async function handleContextReset() {
  csrfMemory = ''
  sessionRedirecting.value = false
  clearPrivateData()
  entityIdFilter.value = ''
  startsOnFilter.value = ''
  endsOnFilter.value = ''
  syncUrlQuery()
  if (mounted.value) {
    await loadSessionAndData()
  }
}

const { readIdentity, initIdentityKey, checkIdentitySwitch } = usePortalTicketClient(handleContextReset)

async function loadList(opts: { append?: boolean; useCursor?: boolean; scopeRetried?: boolean } = {}) {
  const append = Boolean(opts.append)
  listError.value = null
  if (!opts.scopeRetried) {
    listNotice.value = ''
    listNoticeWarn.value = false
  }
  filterFormError.value = ''

  let query: Record<string, string>
  try {
    query = buildBillListQuery({
      entityId: entityIdFilter.value,
      startsOn: startsOnFilter.value,
      endsOn: endsOnFilter.value,
      cursor: opts.useCursor ? cursor.value : null,
      limit: 20,
    })
  } catch (e) {
    filterFormError.value = e instanceof Error ? e.message : '筛选条件不合法'
    return
  }

  listLoading.value = true
  const r = await rawFetch(`/api/portal/statements?${new URLSearchParams(query).toString()}`, { method: 'GET' })
  listLoading.value = false

  if (r.status !== 200 || r.body.code !== 'OK') {
    const err = parseErrorPayload(r, 'query')
    if (err.kind === 'cursor') {
      // 游标失效自动清除游标重试一次
      cursor.value = null
      nextCursor.value = null
      listNotice.value = '分页游标已过期，已自动清除游标并重新加载第一页。'
      listNoticeWarn.value = false
      await loadList({ append: false, useCursor: false })
      return
    }
    if (err.clearEntityFilter && !opts.scopeRetried) {
      entityIdFilter.value = ''
      listItems.value = []
      syncUrlQuery()
      await loadList({ append: false, useCursor: false, scopeRetried: true })
      listNotice.value = '筛选超出当前企业授权法人范围（06_015_STATEMENT_SCOPE），已为您清除主体筛选并重新加载授权范围内账单（非空态伪装）。'
      listNoticeWarn.value = true
      return
    }
    if (err.clearList) listItems.value = []
    listError.value = err
    await redirectToLoginIfNeeded(err)
    return
  }

  const data = (r.body.data || {}) as Record<string, unknown>
  const incoming = normalizePortalBillItems(data.items)
  const page = (r.body.page || {}) as Record<string, unknown>
  nextCursor.value = typeof page.next_cursor === 'string' ? page.next_cursor : null
  hasMore.value = Boolean(page.has_more && nextCursor.value)

  const visibleIncoming = incoming.filter((b) => b.status !== 'draft')
  if (append) {
    const known = new Set(listItems.value.map((b) => b.id))
    listItems.value = [...listItems.value, ...visibleIncoming.filter((b) => !known.has(b.id))]
  } else {
    listItems.value = visibleIncoming
    cursor.value = null
  }
  if (nextCursor.value) cursor.value = nextCursor.value

  // 若选中项仍在列表里，同步最新 015 status（draft 永远不会出现）
  const found = selectedId.value ? listItems.value.find((b) => b.id === selectedId.value) : undefined
  if (found) {
    selectedSummary.value = found
  } else if (selectedSummary.value && selectedId.value) {
    // 当前选中版本被更高版替代且不在当前筛选页时，保留 detail 但更新状态提示
    if (selectedSummary.value.status !== 'replaced') selectedSummary.value = { ...selectedSummary.value }
  }
}

async function loadDetail(id: string): Promise<boolean> {
  const reqSeq = ++detailRequestSeq
  detail.value = null
  detailError.value = null
  detailLoading.value = true
  const r = await rawFetch(`/api/portal/statements/${encodeURIComponent(id)}`, { method: 'GET' })
  if (reqSeq !== detailRequestSeq) return false
  detailLoading.value = false

  if (r.status !== 200 || r.body.code !== 'OK') {
    detailError.value = parseErrorPayload(r, 'detail')
    if (detailError.value.clearDetail) detail.value = null
    await redirectToLoginIfNeeded(detailError.value)
    return false
  }

  const d = pickPortalBillDetail(r.body.data)
  if (!d) {
    detailError.value = billPortalErrorView(502, 'UPSTREAM_SCHEMA_ERROR', '账单详情契约结构不完整，已拒绝展示', { context: 'detail' })
    detail.value = null
    return false
  }
  detail.value = d
  return true
}

async function selectBill(itemOrId: PortalBillSummary | string) {
  const id = typeof itemOrId === 'string' ? itemOrId : itemOrId.id
  const summary = typeof itemOrId === 'string' ? listItems.value.find((b) => b.id === id) || selectedSummary.value : itemOrId
  selectedId.value = id
  if (summary && summary.id === id) selectedSummary.value = summary
  confirmAck.value = false
  confirmIdemKey.value = newKey()
  confirmError.value = null
  confirmSuccessText.value = ''
  confirmDenied.value = false
  oldRevisionTargetId.value = ''
  oldRevisionSafeReason.value = ''
  switchNotice.value = ''
  resetDisputeFormState()
  syncUrlQuery()
  await loadDetail(id)
  // 若列表里尚无该 id（深链场景），把当前状态合并好供头部标签展示
  if (selectedSummary.value?.id === id && detail.value) {
    // status 来自 015；深链未在列表时通过刷新列表补齐状态
    if (!listItems.value.some((b) => b.id === id)) {
      await loadList({ append: false })
    }
  }
}

async function reloadCurrentAfterAction() {
  const targetId = selectedId.value
  const keepSuccess = confirmSuccessText.value
  await loadList({ append: false })
  if (targetId) {
    await loadDetail(targetId)
  }
  confirmSuccessText.value = keepSuccess
}

async function applyFilter() {
  cursor.value = null
  nextCursor.value = null
  await loadList({ append: false, useCursor: false })
  syncUrlQuery()
}

async function clearFilters() {
  entityIdFilter.value = ''
  startsOnFilter.value = ''
  endsOnFilter.value = ''
  cursor.value = null
  filterFormError.value = ''
  await loadList({ append: false, useCursor: false })
  syncUrlQuery()
}

async function loadMore() {
  if (!hasMore.value || listLoading.value || !cursor.value) return
  await loadList({ append: true, useCursor: true })
}

async function loadSessionAndData() {
  sessionChecked.value = false
  sessionRedirecting.value = false
  const id = await readIdentity()
  await initIdentityKey()
  if (!id.authenticated) {
    sessionRedirecting.value = true
    clearPrivateData()
    const fullPath = typeof route.fullPath === 'string' && route.fullPath.startsWith('/') && !route.fullPath.startsWith('//') ? route.fullPath : '/portal/bills'
    await navigateTo({ path: '/portal/login', query: { return_path: fullPath } })
    return
  }
  sessionChecked.value = true
  await loadList({ append: false })

  const queryId = readBillRouteQuery((route.query || {}) as Record<string, unknown>).selectedId
  if (queryId) {
    await selectBill(queryId)
  } else if (listItems.value.length > 0) {
    await selectBill(listItems.value[0])
  }
}

async function refreshPage() {
  listError.value = null
  listNotice.value = ''
  await loadList({ append: false })
  if (selectedId.value) {
    await loadDetail(selectedId.value)
  } else if (listItems.value.length) {
    await selectBill(listItems.value[0])
  }
}

async function onCheckContextSwitch() {
  await checkIdentitySwitch()
}

// ---------------- 异议提交（API-06-017） ----------------
function openDisputeForm(lineId?: string) {
  if (!detail.value || !canSubmitDisputeOnStatus(currentStatus.value)) return
  disputeError.value = null
  disputeSuccessText.value = ''
  disputeFieldErrors.lineId = undefined
  disputeFieldErrors.amount = undefined
  disputeFieldErrors.reason = undefined
  disputeLineId.value = lineId || detail.value.lines[0]?.line_id || ''
  if (lineId && detail.value.lines.find((l) => l.line_id === lineId)) {
    disputeAmount.value = detail.value.lines.find((l) => l.line_id === lineId)!.amount
  }
  disputeFormOpen.value = true
}

function closeDisputeForm() {
  disputeFormOpen.value = false
  disputeError.value = null
  disputeFieldErrors.lineId = undefined
  disputeFieldErrors.amount = undefined
  disputeFieldErrors.reason = undefined
}

async function submitDispute() {
  if (disputeBusy.value || !detail.value) return
  disputeError.value = null
  disputeSuccessText.value = ''
  disputeFieldErrors.lineId = undefined
  disputeFieldErrors.amount = undefined
  disputeFieldErrors.reason = undefined

  const built = buildBillDisputeBody(
    { lineId: disputeLineId.value, amount: disputeAmount.value, reason: disputeReason.value },
    detail.value.lines,
  )
  if (!built.ok) {
    Object.assign(disputeFieldErrors, built.errors)
    return
  }

  disputeBusy.value = true
  const targetId = selectedId.value
  const targetRevision = detail.value.revision
  const r = await postWithCsrf(
    `/api/portal/statements/${encodeURIComponent(targetId)}/disputes`,
    built.body,
    detail.value.row_version,
    disputeIdemKey.value,
  )
  disputeBusy.value = false

  if (r.status === 200 && r.body.code === 'OK') {
    disputeIdemKey.value = newKey()
    disputeFormOpen.value = false
    disputeLineId.value = ''
    disputeAmount.value = ''
    disputeReason.value = ''
    disputeSuccessText.value = `对账异议已提交（针对账单 V${targetRevision} 披露明细），财务将核对原单后处理；处理期间账单状态以列表同步为准。`
    await reloadCurrentAfterAction()
    return
  }

  const err = parseErrorPayload(r, 'dispute')
  disputeError.value = err
  if (err.rotateIdempotencyKey) disputeIdemKey.value = newKey()
  // keepDisputeForm 默认 true：保留表单所有输入；网络/5xx 保留原幂等键供重试
  await redirectToLoginIfNeeded(err)
}

// ---------------- 在线确认（API-06-018） ----------------
async function submitConfirm() {
  // 双重防重复：busy 标记 + 勾选前置 + 状态门控
  if (confirmBusy.value || !confirmAck.value || confirmDenied.value) return
  if (!detail.value || !canConfirmBillStatus(currentStatus.value)) return

  const built = buildBillConfirmBody({ revision: detail.value.revision })
  confirmError.value = null
  confirmSuccessText.value = ''
  oldRevisionTargetId.value = ''
  oldRevisionSafeReason.value = ''
  switchNotice.value = ''

  if (!built.ok) {
    confirmError.value = billPortalErrorView(422, 'INVALID_FIELD', built.error, { context: 'confirm' })
    return
  }

  confirmBusy.value = true
  const targetId = selectedId.value
  const targetRevision = built.body.revision
  const targetRowVersion = detail.value.row_version
  const r = await postWithCsrf(
    `/api/portal/statements/${encodeURIComponent(targetId)}/confirm`,
    built.body,
    targetRowVersion,
    confirmIdemKey.value,
  )
  confirmBusy.value = false

  if (r.status === 200 && r.body.code === 'OK') {
    confirmAck.value = false
    confirmIdemKey.value = newKey()
    confirmSuccessText.value = `确认成功：账单 V${targetRevision} 已完成在线确认（当前状态 confirmed）。在线确认仅表示对账单金额无异议，不等同于付款或验收。`
    // 本地先标记为 confirmed，再从 015/016 拉取最新权威状态与 row_version
    if (selectedSummary.value?.id === targetId) {
      selectedSummary.value = { ...selectedSummary.value, status: 'confirmed' }
    }
    await reloadCurrentAfterAction()
    confirmSuccessText.value = `确认成功：账单 V${targetRevision} 已完成在线确认（当前状态 confirmed）。在线确认仅表示对账单金额无异议，不等同于付款或验收。`
    return
  }

  const err = parseErrorPayload(r, 'confirm')
  confirmError.value = err
  if (err.resetConfirmAck) confirmAck.value = false
  if (err.rotateIdempotencyKey) confirmIdemKey.value = newKey()

  if (err.confirmDeniedAction) {
    confirmDenied.value = true
    return
  }

  if (err.kind === 'login') {
    await redirectToLoginIfNeeded(err)
    return
  }

  if (err.kind === 'hidden') {
    detail.value = null
    selectedSummary.value = selectedSummary.value ? { ...selectedSummary.value, status: '' } : null
    return
  }

  if (err.reloadLatest) {
    // 旧版 06_018_OLD_REVISION（HTTP 409）：只重读列表与“当前版本”详情，绝不自动跳转到任何其他版本。
    // 只有按 details / chain_key 精确匹配到同链更高公开版本时，才展示“切换到同链最新版”按钮供客户手动点击。
    if (err.kind === 'old_revision') {
      await loadList({ append: false })
      await loadDetail(targetId)
      confirmAck.value = false
      applyOldRevisionResolution()
      return
    } else {
      // 未决异议（409 06_018_DISPUTE_OPEN）/ 状态变化 / 412 冲突：重读当前账单最新状态与 row_version，保留错误提示
      await reloadCurrentAfterAction()
    }
  }
}

/** 仅计算当前页面可安全切换的同链目标，不做任何跳转副作用。 */
function applyOldRevisionResolution() {
  if (!confirmError.value || confirmError.value.kind !== 'old_revision') {
    oldRevisionTargetId.value = ''
    oldRevisionSafeReason.value = ''
    return
  }
  const res = resolveOldRevisionTarget(listItems.value, selectedSummary.value, confirmError.value.oldRevisionDetails)
  if (res.status === 'exact') {
    oldRevisionTargetId.value = res.target.id
    oldRevisionSafeReason.value = ''
  } else {
    oldRevisionTargetId.value = ''
    oldRevisionSafeReason.value = res.reason
  }
}

/** 客户显式点击「切换到同链最新版」按钮：跳转前再次校验同链精确匹配，校验不过绝不跳转。 */
async function switchToOldRevisionTarget() {
  if (!oldRevisionTargetId.value || !confirmError.value || confirmError.value.kind !== 'old_revision') return
  applyOldRevisionResolution()
  const target = oldRevisionTargetSummary.value
  if (!target || target.id === selectedId.value) return
  await selectBill(target.id)
  switchNotice.value = `已按同链 chain_key 精确切换至 ${target.statement_no} 的 V${target.revision}，请核对金额与明细后自行决定是否勾选确认。`
}

/** 安全重读本账单与列表（不改变选中账单），重算是否存在精确匹配的切换目标。 */
async function reloadOldRevisionContext() {
  const current = selectedId.value
  await loadList({ append: false })
  if (current) await loadDetail(current)
  confirmAck.value = false
  applyOldRevisionResolution()
}

function shortUuid(id: string | undefined): string {
  if (!id) return '—'
  return id.length > 12 ? `${id.slice(0, 8)}…` : id
}

onMounted(async () => {
  mounted.value = true
  await loadSessionAndData()
})

defineExpose({ onCheckContextSwitch })
</script>

<template>
  <main class="container portal-bills-page" data-testid="portal-bills-page" data-test="portal-bills-page" data-ui-code="UI-06-10">
    <div class="page-top">
      <div>
        <p class="crumb"><a href="/portal">客户中心</a> / 对账与账单</p>
        <h1>对账与账单 <small class="ui-code">UI-06-10</small></h1>
        <p class="subtitle">核对本企业已发布的对账单、查看金额勾稽与披露明细，在线提交文字异议或进行版本确认。</p>
      </div>
      <div class="top-actions">
        <button
          type="button"
          class="btn btn-outline btn-sm"
          :disabled="listLoading || detailLoading"
          data-testid="btn-bills-refresh"
          @click="refreshPage"
        >
          {{ listLoading || detailLoading ? '刷新中…' : '刷新账单' }}
        </button>
      </div>
    </div>

    <section class="info-card privacy-card" data-testid="bills-privacy-card">
      <h2>逐单披露范围与登录区保护说明</h2>
      <p>
        本页仅向您当前登录企业披露<strong>已发布（published / disputed / confirmed）及被替代历史（replaced）版本</strong>的账单。
        草稿（draft）、他客户账单与超出您当前企业法人范围的对象均不会返回；跨客户与无权限访问返回一致提示，不泄露账单是否存在。
      </p>
      <p class="muted-note">
        列表每项严格按契约仅含 8 个字段（版本号、单号 statement_no、同链标识 chain_key、主体标识、币种、期末未收、状态），详情严格按 12 个字段披露单号、同链标识、期初至期末汇总与冻结明细，不含内部备注、审批人或未公开成本信息。
        本页不提供账单导出、附件下载、线下回签或代客确认入口。
      </p>
    </section>

    <!-- 全局提示区（权限/筛选/游标错误绝不伪装成空态） -->
    <div
      v-if="listNotice"
      class="notice-banner"
      :class="listNoticeWarn ? 'notice-warn' : 'notice-info'"
      role="status"
      data-testid="bills-list-notice"
    >
      {{ listNotice }}
    </div>

    <div v-if="listError" class="notice-banner" :class="listError.kind === 'forbidden' || listError.kind === 'scope' ? 'notice-warn' : 'notice-error'" role="alert" :data-kind="listError.kind" data-testid="bills-list-error">
      <div class="notice-title">{{ listError.title }}</div>
      <p>{{ listError.message }}</p>
      <p class="notice-meta">错误码：{{ listError.code }} · HTTP {{ listError.status }}<span v-if="listError.requestId"> · request_id：{{ listError.requestId }}</span></p>
      <div class="notice-actions">
        <button v-if="listError.kind === 'scope'" type="button" class="btn btn-outline btn-sm" data-testid="btn-clear-entity-error" @click="clearFilters">清除主体筛选并重查</button>
        <button v-else type="button" class="btn btn-outline btn-sm" data-testid="btn-retry-list-error" @click="refreshPage">重新加载</button>
      </div>
    </div>

    <!-- 筛选区（015 服务端筛选参数：entity_id / starts_on / ends_on） -->
    <section class="filter-panel info-card" aria-label="账单筛选" data-testid="bills-filter-panel">
      <div class="filter-fields">
        <label class="field-item">
          <span>签约主体筛选（entity_id）</span>
          <input
            v-model="entityIdFilter"
            type="text"
            list="bills-entity-options"
            class="input-text"
            placeholder="主体 UUID（留空查全部授权主体）"
            data-testid="filter-bills-entity"
          />
          <datalist id="bills-entity-options">
            <option v-for="eid in entityOptions" :key="eid" :value="eid">{{ shortUuid(eid) }}</option>
          </datalist>
        </label>
        <label class="field-item">
          <span>账期重叠起始 starts_on</span>
          <input v-model="startsOnFilter" type="date" class="input-text" data-testid="filter-bills-starts" />
        </label>
        <label class="field-item">
          <span>账期重叠截止 ends_on</span>
          <input v-model="endsOnFilter" type="date" class="input-text" data-testid="filter-bills-ends" />
        </label>
        <div class="filter-buttons">
          <button type="button" class="btn btn-primary btn-sm" data-testid="btn-apply-bills-filter" @click="applyFilter">筛选</button>
          <button type="button" class="btn btn-outline btn-sm" data-testid="btn-clear-bills-filter" @click="clearFilters">清除筛选</button>
        </div>
      </div>
      <p v-if="filterFormError" class="field-error" role="alert" data-testid="bills-filter-error">{{ filterFormError }}</p>
      <p class="muted-note">
        服务端 015 按 entity_id、账期重叠区间与游标分页查询；当前对账筛选区间：<strong>{{ startsOnFilter || '不限起始' }} 至 {{ endsOnFilter || '不限截止' }}</strong>。
      </p>
    </section>

    <div class="bills-layout">
      <!-- 左栏：账单列表 -->
      <section class="bills-sidebar" aria-label="账单版本列表" data-testid="bills-list-panel">
        <div class="section-head">
          <h2>账单版本</h2>
          <span class="muted-note">已加载 {{ listItems.length }} 版</span>
        </div>

        <div v-if="!mounted || (listLoading && !listItems.length)" class="list-skeleton" data-testid="bills-list-loading" aria-busy="true">
          <div class="skeleton-bar" />
          <div class="skeleton-bar" />
          <div class="skeleton-bar" />
          <p class="muted-note">正在通过私有接口安全读取您的对账单…</p>
        </div>

        <div v-else-if="listError?.kind === 'forbidden'" class="empty-box empty-forbidden" data-testid="bills-forbidden-state">
          <strong>无账单查询权限（403）</strong>
          <p>当前账号未获客户账单读取权限，这不是“暂无账单”。请联系本企业管理员核实门户账单权限。</p>
        </div>

        <div v-else-if="sessionRedirecting" class="empty-box" data-testid="bills-redirecting-login">
          登录状态已失效，正在跳转至客户中心登录页…
        </div>

        <div v-else-if="!listItems.length && !listError" class="empty-box" data-testid="bills-empty-state">
          <strong>当前筛选下暂无已发布的对账单</strong>
          <p>草稿不会出现在客户中心；可调整上方对账期间或主体筛选后重试。</p>
        </div>

        <div v-else class="bill-card-list" role="list">
          <button
            v-for="b in listItems"
            :key="b.id"
            type="button"
            role="listitem"
            class="bill-card"
            :class="{ active: selectedId === b.id, replaced: b.status === 'replaced' }"
            :data-testid="`bill-card-${b.id}`"
            :data-status="b.status"
            @click="selectBill(b)"
          >
            <div class="bill-card-top">
              <strong class="bill-rev">V{{ b.revision }}</strong>
              <span class="bill-badge" :class="billStatusMeta(b.status).className">{{ billStatusMeta(b.status).label }}</span>
            </div>
            <div class="bill-closing-line">
              <span class="bill-label">期末未收</span>
              <span class="bill-closing" :data-testid="`bill-card-closing-${b.id}`">{{ formatBillMoney(b.closing) }}</span>
              <span class="bill-currency">{{ b.currency }}</span>
            </div>
            <div class="bill-card-meta" :data-testid="`bill-card-no-${b.id}`">
              <span>单号 {{ b.statement_no }}</span>
            </div>
            <div class="bill-card-meta">
              <span>签约主体 {{ shortUuid(b.entity_id) }}</span>
              <span>编号 {{ shortUuid(b.id) }}</span>
            </div>
          </button>
        </div>

        <div v-if="hasMore && !listError" class="load-more-wrap">
          <button type="button" class="btn btn-outline btn-sm" :disabled="listLoading" data-testid="btn-load-more-bills" @click="loadMore">
            {{ listLoading ? '加载中…' : '加载更多历史版本' }}
          </button>
        </div>
      </section>

      <!-- 右栏：账单详情、披露明细与确认/异议 -->
      <section class="bills-main info-card" aria-label="账单详情" data-testid="bills-detail-panel">
        <!-- 顶部动作状态提示（确认成功横幅持久显示，不被刷新冲掉） -->
        <div v-if="confirmSuccessText" class="notice-banner notice-success" role="status" data-testid="bill-confirm-success">
          {{ confirmSuccessText }}
        </div>
        <div v-if="switchNotice" class="notice-banner notice-info" role="status" data-testid="bill-switched-info">
          {{ switchNotice }}
        </div>

        <div v-if="!mounted || detailLoading" class="detail-placeholder" data-testid="bills-detail-loading">
          <p>{{ detailLoading ? '正在读取所选账单版本详情…' : '正在准备客户中心安全视图…' }}</p>
          <p class="muted-note">账单金额与明细仅在浏览器端私有加载，不在服务端首屏 HTML 中输出。</p>
        </div>

        <div v-else-if="detailError" class="detail-error" role="alert" :data-kind="detailError.kind" data-testid="bills-detail-error">
          <h3>{{ detailError.title }}</h3>
          <p>{{ detailError.message }}</p>
          <p class="muted-note">错误码：{{ detailError.code }} · HTTP {{ detailError.status }}</p>
        </div>

        <div v-else-if="!detail" class="detail-placeholder" data-testid="bills-detail-empty">
          <h3>请选择左侧账单版本</h3>
          <p class="muted-note">选择任一已发布版本后，这里将展示期初至期末金额勾稽、预收/逾期并行指标与逐行披露明细。</p>
        </div>

        <template v-else>
          <div class="detail-head">
            <div>
              <h2>
                对账单 V{{ detail.revision }}
                <span class="bill-badge" :class="currentBadge.className" data-testid="bill-detail-status">{{ currentBadge.label }}</span>
              </h2>
              <p class="muted-note" data-testid="bill-detail-statement-no">单号 {{ detail.statement_no }}</p>
              <p class="muted-note">
                主体 {{ shortUuid(selectedSummary?.entity_id || '') }} · 币种 {{ selectedSummary?.currency || '—' }} · row_version={{ detail.row_version }}
              </p>
            </div>
            <div class="detail-head-actions">
              <button
                v-if="canSubmitDisputeOnStatus(currentStatus)"
                type="button"
                class="btn btn-outline btn-sm"
                data-testid="btn-toggle-dispute-form"
                @click="disputeFormOpen ? closeDisputeForm() : openDisputeForm()"
              >
                {{ disputeFormOpen ? '收起异议表单' : '提交对账异议' }}
              </button>
            </div>
          </div>

          <!-- 历史替代 / 更高版本提示 -->
          <div v-if="currentStatus === 'replaced'" class="notice-banner notice-neutral" data-testid="bill-replaced-notice">
            本版本已被更高版本替代（replaced 历史版本），仅供查阅追溯，不可再确认或提交异议；历史确认与异议记录保留在原版。
          </div>
          <div v-else-if="higherPublished" class="notice-banner notice-info" data-testid="bill-higher-version-notice">
            同版本链（chain_key 精确匹配）已存在更高版本 <strong>V{{ higherPublished.revision }}</strong>（单号 {{ higherPublished.statement_no }} · {{ billStatusMeta(higherPublished.status).shortLabel }}）。如准备确认，请先切换核对最新版本。
            <button
              type="button"
              class="link-btn"
              data-testid="btn-switch-higher-bill"
              :data-target-id="higherPublished.id"
              :data-chain-key="higherPublished.chain_key"
              :data-statement-no="higherPublished.statement_no"
              @click="selectBill(higherPublished)"
            >切换到 V{{ higherPublished.revision }}</button>
          </div>

          <!-- 汇总等式 -->
          <div class="equation-panel" data-testid="bill-equation-panel">
            <p class="equation-formula">{{ currentEquation?.formulaText }}</p>
            <p class="equation-state" :class="{ warn: currentEquation && !currentEquation.balanced }" data-testid="bill-equation-status">
              {{ currentEquation?.balanced ? '✓ 期初至期末金额勾稽一致' : '金额勾稽存在差异，如有疑问请提交异议核对' }}
            </p>
          </div>

          <div class="metric-cards">
            <div class="metric-box">
              <span class="metric-label">期初未收 opening</span>
              <strong class="metric-num" data-testid="bill-opening">{{ formatBillMoney(detail.opening) }}</strong>
            </div>
            <div class="metric-box">
              <span class="metric-label">本期新增 accrued</span>
              <strong class="metric-num" data-testid="bill-accrued">{{ formatBillMoney(detail.accrued) }}</strong>
            </div>
            <div class="metric-box">
              <span class="metric-label">调整额 adjusted</span>
              <strong class="metric-num" data-testid="bill-adjusted">{{ formatBillMoney(detail.adjusted) }}</strong>
            </div>
            <div class="metric-box">
              <span class="metric-label">净核销 allocated</span>
              <strong class="metric-num" data-testid="bill-allocated">{{ formatBillMoney(detail.allocated) }}</strong>
            </div>
            <div class="metric-box metric-emphasis">
              <span class="metric-label">期末未收 closing</span>
              <strong class="metric-num big" data-testid="bill-closing">{{ formatBillMoney(detail.closing) }}</strong>
            </div>
          </div>

          <div class="parallel-metrics">
            <div class="parallel-card">
              <span class="metric-label">预收余额 advance（单列展示，不混入未收等式）</span>
              <strong class="metric-num" data-testid="bill-advance">{{ formatBillMoney(detail.advance) }}</strong>
            </div>
            <div class="parallel-card">
              <span class="metric-label">其中逾期 overdue（期末未收子集，不重复相加）</span>
              <strong class="metric-num overdue-text" data-testid="bill-overdue">{{ formatBillMoney(detail.overdue) }}</strong>
            </div>
          </div>

          <!-- 披露明细列表 -->
          <div class="lines-section">
            <h3>逐行披露明细（共 {{ detail.lines.length }} 行）</h3>
            <p class="muted-note" data-testid="bill-disclosure-note">
              仅披露上方契约字段与本列表各行（序号、明细类别、来源单号、冻结金额、明细标识）；不提供附件下载、导出或内部凭证原件查看。
            </p>
            <div class="table-wrap">
              <table class="bill-lines-table" data-testid="bill-lines-table">
                <thead>
                  <tr>
                    <th>序号</th>
                    <th>类别</th>
                    <th>来源单号</th>
                    <th class="num-col">金额</th>
                    <th v-if="canSubmitDisputeOnStatus(currentStatus)">异议</th>
                  </tr>
                </thead>
                <tbody>
                  <tr v-for="l in detail.lines" :key="l.line_id" :data-testid="`bill-line-row-${l.line_id}`">
                    <td>{{ l.seq }}</td>
                    <td>{{ billLineKindLabel(l.kind) }}</td>
                    <td class="mono">{{ l.source_no || '—' }}</td>
                    <td class="num-col mono">{{ formatBillMoney(l.amount) }}</td>
                    <td v-if="canSubmitDisputeOnStatus(currentStatus)">
                      <button
                        type="button"
                        class="link-btn"
                        :data-testid="`btn-dispute-line-${l.line_id}`"
                        @click="openDisputeForm(l.line_id)"
                      >
                        对此行提异议
                      </button>
                    </td>
                  </tr>
                  <tr v-if="!detail.lines.length">
                    <td colspan="5" class="empty-cell">本版无明细行记录</td>
                  </tr>
                </tbody>
              </table>
            </div>
          </div>

          <!-- 异议成功与未决异议提示 -->
          <div v-if="disputeSuccessText" class="notice-banner notice-info" role="status" data-testid="bill-dispute-success">
            {{ disputeSuccessText }}
          </div>

          <!-- 异议提交表单（仅 published / disputed 可开；无任何附件上传控件） -->
          <div v-if="disputeFormOpen && canSubmitDisputeOnStatus(currentStatus)" class="dispute-box" data-testid="bill-dispute-form">
            <h3>提交文字对账异议（API-06-017）</h3>
            <p class="muted-note">仅可选择上方已披露明细行；异议金额须为大于 0 的十进制金额。提交后父账单状态可能进入“异议处理中”，以最新状态为准。</p>
            <form @submit.prevent="submitDispute">
              <label class="form-field">
                <span>关联明细行（仅限本版已披露明细）<em>*</em></span>
                <select v-model="disputeLineId" class="input-text" data-testid="dispute-line-select">
                  <option value="" disabled>请选择明细行</option>
                  <option v-for="l in detail.lines" :key="l.line_id" :value="l.line_id">
                    第 {{ l.seq }} 行 · {{ billLineKindLabel(l.kind) }} · {{ l.source_no || shortUuid(l.line_id) }} · {{ formatBillMoney(l.amount) }}
                  </option>
                </select>
                <span v-if="disputeFieldErrors.lineId" class="field-error">{{ disputeFieldErrors.lineId }}</span>
              </label>
              <label class="form-field">
                <span>异议金额（十进制字符串）<em>*</em></span>
                <input
                  v-model="disputeAmount"
                  type="text"
                  inputmode="decimal"
                  class="input-text"
                  placeholder="例如 100.00"
                  data-testid="dispute-amount-input"
                />
                <span v-if="disputeFieldErrors.amount" class="field-error">{{ disputeFieldErrors.amount }}</span>
              </label>
              <label class="form-field">
                <span>异议原因（1～1000 字）<em>*</em></span>
                <textarea
                  v-model="disputeReason"
                  rows="4"
                  maxlength="1000"
                  class="input-text"
                  placeholder="请说明异议原因、涉及单据或核对依据"
                  data-testid="dispute-reason-input"
                />
                <span v-if="disputeFieldErrors.reason" class="field-error">{{ disputeFieldErrors.reason }}</span>
              </label>

              <div v-if="disputeError" class="notice-banner" :class="disputeError.kind === 'forbidden' ? 'notice-warn' : 'notice-error'" role="alert" :data-kind="disputeError.kind" :data-code="disputeError.code" data-testid="bill-dispute-error">
                <div class="notice-title">{{ disputeError.title }}</div>
                <p>{{ disputeError.message }}</p>
                <p class="notice-meta">错误码：{{ disputeError.code }} · HTTP {{ disputeError.status }}<span v-if="disputeError.requestId"> · request_id：{{ disputeError.requestId }}</span></p>
                <button
                  v-if="disputeError.kind === 'network'"
                  type="button"
                  class="btn btn-outline btn-sm"
                  data-testid="btn-retry-dispute-network"
                  @click="submitDispute"
                >
                  重试（沿用原幂等键）
                </button>
                <button
                  v-else-if="disputeError.reloadLatest"
                  type="button"
                  class="btn btn-outline btn-sm"
                  data-testid="btn-dispute-reload-latest"
                  @click="reloadCurrentAfterAction"
                >
                  重新读取最新版本
                </button>
              </div>

              <div class="form-actions">
                <button type="button" class="btn btn-primary btn-sm" :disabled="disputeBusy" data-testid="btn-submit-dispute" @click="submitDispute">
                  {{ disputeBusy ? '提交中…' : '提交文字异议' }}
                </button>
                <button type="button" class="btn btn-outline btn-sm" :disabled="disputeBusy" data-testid="btn-cancel-dispute" @click="closeDisputeForm">取消</button>
              </div>
            </form>
          </div>

          <!-- 确认交互区 -->
          <div class="confirm-section" data-testid="bill-confirm-section">
            <h3>在线确认账单</h3>

            <!-- 未获确认权限（403）明确只读提示 -->
            <div v-if="confirmDenied" class="notice-banner notice-warn" data-testid="bill-confirm-denied">
              当前账号仅具查账权限或未获在线确认授权（服务端 403 拒绝）。您仍可查看账单与异议进度，请联系本企业财务负责人或授权确认人完成在线确认。
            </div>

            <!-- 确认错误提示（旧版 / 未决异议 / 状态 / 412 等） -->
            <div
              v-if="confirmError"
              class="notice-banner"
              :class="confirmError.kind === 'old_revision' || confirmError.kind === 'dispute_open' ? 'notice-warn' : confirmError.kind === 'hidden' || confirmError.kind === 'login' ? 'notice-error' : 'notice-warn'"
              role="alert"
              :data-kind="confirmError.kind"
              :data-code="confirmError.code"
              :data-http-status="confirmError.status"
              :data-testid="confirmError.kind === 'old_revision' ? 'bill-old-revision-alert' : confirmError.kind === 'dispute_open' ? 'bill-dispute-open-alert' : 'bill-confirm-error'"
            >
              <div class="notice-title">{{ confirmError.title }}</div>
              <p>{{ confirmError.message }}</p>
              <p class="notice-meta">错误码：{{ confirmError.code }} · HTTP {{ confirmError.status }}<span v-if="confirmError.requestId"> · request_id：{{ confirmError.requestId }}</span></p>

              <template v-if="confirmError.kind === 'old_revision'">
                <div v-if="oldRevisionTargetSummary" class="old-revision-exact-target" data-testid="old-revision-exact-target">
                  <p>
                    同链精确匹配最新可见版本：单号 <strong>{{ oldRevisionTargetSummary.statement_no }}</strong> ·
                    版本 <strong>V{{ oldRevisionTargetSummary.revision }}</strong> · 期末未收 {{ formatBillMoney(oldRevisionTargetSummary.closing) }}
                  </p>
                  <button
                    type="button"
                    class="btn btn-outline btn-sm"
                    data-testid="btn-switch-old-revision-target"
                    :data-target-id="oldRevisionTargetSummary.id"
                    :data-chain-key="oldRevisionTargetSummary.chain_key"
                    :data-statement-no="oldRevisionTargetSummary.statement_no"
                    @click="switchToOldRevisionTarget"
                  >
                    切换到同链最新版 V{{ oldRevisionTargetSummary.revision }}
                  </button>
                </div>
                <div v-else class="old-revision-safe-notice" data-testid="old-revision-no-safe-target">
                  <p><strong>安全提示（不跳转）：</strong>{{ oldRevisionSafeReason || '未找到精确匹配的同链最新版本，本页不执行跳转。' }}</p>
                </div>
                <div class="form-actions" style="margin-top: 8px">
                  <button type="button" class="btn btn-outline btn-sm" data-testid="btn-old-revision-reload" @click="reloadOldRevisionContext">重新读取本账单与列表</button>
                </div>
              </template>
            </div>

            <template v-if="!confirmDenied && currentStatus === 'published'">
              <p class="legal-note" data-testid="bill-confirm-legal-note">在线确认仅表示对账单金额无异议，不等同于付款或验收。</p>
              <label class="confirm-check-label">
                <input
                  v-model="confirmAck"
                  type="checkbox"
                  data-testid="bill-confirm-ack"
                  :disabled="confirmBusy"
                />
                <span>我已完整阅读本版（V{{ detail.revision }}）期初至期末金额与逐行披露明细，确认本账单数据无误。</span>
              </label>
              <div class="form-actions">
                <button
                  type="button"
                  class="btn btn-primary"
                  :disabled="!confirmAck || confirmBusy"
                  data-testid="bill-confirm-submit"
                  @click="submitConfirm"
                >
                  {{ confirmBusy ? '确认提交中…' : `确认 V${detail.revision} 版本账单` }}
                </button>
                <span class="muted-note">提交将携带 If-Match 当前 row_version 与唯一 Idempotency-Key</span>
              </div>
            </template>

            <div v-else-if="!confirmDenied && currentStatus === 'disputed'" class="confirm-blocked-box" data-testid="bill-confirm-blocked-disputed">
              <p><strong>当前账单处于异议处理中（disputed），暂不可确认。</strong></p>
              <p class="muted-note">您可继续通过上方「提交对账异议」补充核对事项；待全部异议处理完毕并恢复发布后，再来勾选确认。</p>
            </div>

            <div v-else-if="!confirmDenied && currentStatus === 'confirmed'" class="confirm-blocked-box is-confirmed" data-testid="bill-confirm-done-state">
              <p><strong>本版已完成在线确认（confirmed）。</strong>如需核对后续变更，请以更高版本或新版本账单为准。</p>
              <p class="muted-note">在线确认仅表示对账单金额无异议，不等同于付款或验收。</p>
            </div>

            <div v-else-if="!confirmDenied && currentStatus === 'replaced'" class="confirm-blocked-box" data-testid="bill-confirm-replaced-state">
              <p>本版已被替代（replaced 历史版本），不可进行在线确认。</p>
            </div>
          </div>
        </template>
      </section>
    </div>
  </main>
</template>

<style scoped>
.portal-bills-page {
  padding-top: 24px;
  padding-bottom: 56px;
}
.crumb {
  font-size: 13px;
  color: #64748b;
  margin-bottom: 8px;
}
.ui-code {
  font-size: 13px;
  color: #64748b;
  font-weight: 400;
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
  color: #334155;
}
.muted-note {
  color: #64748b;
  font-size: 12px;
  margin-top: 6px;
  line-height: 1.6;
}
.filter-panel {
  margin: 18px 0 16px;
}
.filter-fields {
  display: flex;
  align-items: flex-end;
  gap: 14px;
  flex-wrap: wrap;
}
.field-item {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 13px;
  color: #334155;
}
.input-text {
  border: 1px solid #cbd5e1;
  border-radius: 6px;
  padding: 8px 10px;
  font-size: 14px;
  background: #fff;
  color: #0f172a;
  min-width: 220px;
}
.filter-buttons,
.form-actions {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}
.field-error {
  color: #dc2626;
  font-size: 12px;
  margin-top: 4px;
  display: block;
}
.bills-layout {
  display: grid;
  grid-template-columns: 360px minmax(0, 1fr);
  gap: 18px;
  align-items: start;
}
@media (max-width: 1024px) {
  .bills-layout {
    grid-template-columns: 1fr;
  }
}
.bills-sidebar {
  background: #fff;
  border: 1px solid #e2e8f0;
  border-radius: 10px;
  padding: 16px;
}
.section-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin-bottom: 12px;
}
.section-head h2 {
  font-size: 17px;
  margin: 0;
}
.bill-card-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.bill-card {
  text-align: left;
  width: 100%;
  border: 1px solid #e2e8f0;
  border-radius: 8px;
  padding: 12px;
  background: #fff;
  cursor: pointer;
  transition: border-color 0.15s, background-color 0.15s;
}
.bill-card:hover {
  border-color: #93c5fd;
}
.bill-card.active {
  border-color: #2563eb;
  background: #eff6ff;
}
.bill-card.replaced {
  background: #f8fafc;
  color: #64748b;
}
.bill-card-top {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 8px;
}
.bill-rev {
  font-size: 16px;
}
.bill-closing-line {
  margin-top: 8px;
  display: flex;
  align-items: baseline;
  gap: 8px;
}
.bill-label {
  font-size: 12px;
  color: #64748b;
}
.bill-closing {
  font-size: 20px;
  font-weight: 700;
}
.bill-currency {
  font-size: 12px;
  color: #64748b;
}
.bill-card-meta {
  margin-top: 8px;
  font-size: 12px;
  color: #64748b;
  display: flex;
  justify-content: space-between;
  gap: 8px;
}
.bill-badge {
  display: inline-block;
  font-size: 12px;
  padding: 2px 8px;
  border-radius: 999px;
  font-weight: 500;
  vertical-align: middle;
}
.bill-badge-published {
  background: #ecfdf5;
  color: #047857;
}
.bill-badge-disputed {
  background: #fff7ed;
  color: #c2410c;
}
.bill-badge-confirmed {
  background: #dbeafe;
  color: #1d4ed8;
}
.bill-badge-replaced,
.bill-badge-neutral {
  background: #e2e8f0;
  color: #475569;
}
.list-skeleton,
.detail-placeholder,
.empty-box {
  padding: 22px 12px;
  text-align: center;
  color: #475569;
}
.skeleton-bar {
  height: 74px;
  border-radius: 8px;
  background: #f1f5f9;
  margin-bottom: 10px;
}
.empty-box p,
.empty-forbidden p {
  font-size: 13px;
  color: #64748b;
  margin-top: 8px;
}
.empty-forbidden {
  border: 1px dashed #f59e0b;
  border-radius: 8px;
  background: #fffbeb;
}
.load-more-wrap {
  margin-top: 14px;
  text-align: center;
}
.bills-main {
  min-height: 480px;
}
.detail-head {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 12px;
  flex-wrap: wrap;
}
.detail-head h2 {
  font-size: 20px;
  margin: 0;
  display: flex;
  align-items: center;
  gap: 10px;
}
.equation-panel {
  margin-top: 14px;
  padding: 12px;
  background: #f8fafc;
  border: 1px solid #e2e8f0;
  border-radius: 8px;
}
.equation-formula {
  font-size: 14px;
  font-weight: 600;
  color: #0f172a;
  word-break: break-word;
  margin: 0;
}
.equation-state {
  margin: 6px 0 0;
  font-size: 12px;
  color: #059669;
}
.equation-state.warn {
  color: #d97706;
}
.metric-cards {
  margin-top: 12px;
  display: grid;
  grid-template-columns: repeat(5, minmax(0, 1fr));
  gap: 10px;
}
@media (max-width: 1200px) {
  .metric-cards {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}
.metric-box {
  border: 1px solid #e2e8f0;
  border-radius: 8px;
  padding: 10px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.metric-emphasis {
  border-color: #93c5fd;
  background: #eff6ff;
}
.metric-label {
  font-size: 12px;
  color: #64748b;
}
.metric-num {
  font-size: 18px;
  font-weight: 700;
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}
.metric-num.big {
  font-size: 20px;
}
.parallel-metrics {
  margin-top: 10px;
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
}
@media (max-width: 640px) {
  .parallel-metrics {
    grid-template-columns: 1fr;
  }
}
.parallel-card {
  border: 1px dashed #cbd5e1;
  background: #f8fafc;
  border-radius: 8px;
  padding: 10px 12px;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.overdue-text {
  color: #b45309;
}
.lines-section {
  margin-top: 20px;
}
.lines-section h3 {
  font-size: 15px;
  margin: 0;
}
.table-wrap {
  margin-top: 10px;
  overflow-x: auto;
}
.bill-lines-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 13px;
}
.bill-lines-table th,
.bill-lines-table td {
  border-bottom: 1px solid #e2e8f0;
  padding: 9px 10px;
  text-align: left;
}
.bill-lines-table th {
  background: #f8fafc;
  color: #475569;
  font-weight: 600;
}
.num-col {
  text-align: right !important;
}
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}
.empty-cell {
  text-align: center !important;
  color: #64748b;
}
.notice-banner {
  border-radius: 8px;
  padding: 12px 14px;
  margin-top: 14px;
  font-size: 13px;
  line-height: 1.65;
}
.notice-banner p {
  margin: 4px 0 0;
}
.notice-title {
  font-weight: 700;
}
.notice-meta {
  font-size: 12px;
  opacity: 0.85;
}
.notice-actions {
  margin-top: 8px;
}
.notice-info {
  background: #eff6ff;
  border: 1px solid #bfdbfe;
  color: #1e3a8a;
}
.notice-success {
  background: #ecfdf5;
  border: 1px solid #a7f3d0;
  color: #065f46;
}
.notice-warn {
  background: #fffbeb;
  border: 1px solid #fde68a;
  color: #92400e;
}
.notice-error {
  background: #fef2f2;
  border: 1px solid #fecaca;
  color: #991b1b;
}
.notice-neutral {
  background: #f8fafc;
  border: 1px solid #e2e8f0;
  color: #475569;
}
.link-btn {
  background: none;
  border: none;
  color: #2563eb;
  cursor: pointer;
  font-size: inherit;
  padding: 0 0 0 6px;
  text-decoration: underline;
}
.dispute-box,
.confirm-section {
  margin-top: 20px;
  padding-top: 16px;
  border-top: 1px solid #e2e8f0;
}
.dispute-box h3,
.confirm-section h3 {
  font-size: 16px;
  margin: 0 0 8px;
}
.form-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin-top: 12px;
  font-size: 13px;
  color: #334155;
}
.form-field em {
  color: #dc2626;
  font-style: normal;
  margin-left: 2px;
}
.form-field textarea.input-text {
  resize: vertical;
}
.form-actions {
  margin-top: 14px;
}
.legal-note {
  font-size: 13px;
  color: #b45309;
  background: #fffbeb;
  border-radius: 6px;
  padding: 8px 10px;
  margin: 8px 0 10px;
}
.confirm-check-label {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  font-size: 13px;
  color: #1e293b;
  line-height: 1.6;
  cursor: pointer;
}
.confirm-check-label input {
  margin-top: 4px;
}
.confirm-blocked-box {
  margin-top: 10px;
  padding: 12px;
  border-radius: 8px;
  background: #fff7ed;
  border: 1px solid #fed7aa;
  color: #9a3412;
  font-size: 13px;
}
.confirm-blocked-box.is-confirmed {
  background: #eff6ff;
  border-color: #bfdbfe;
  color: #1e40af;
}
.detail-error h3 {
  color: #b91c1c;
}
</style>
