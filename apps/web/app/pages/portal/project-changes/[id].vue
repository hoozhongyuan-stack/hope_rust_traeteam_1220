<script setup lang="ts">
// UI-04-11 变更确认：API-04-018 读取对客变更摘要与价差，API-04-016 确认/退回；
// If-Match + Idempotency-Key + 内存 CSRF；412 双栏对照重提；428 刷新重取；金额仍以生效合同变更为准；no-store
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import {
  PORTAL_CHANGE_NOTE,
  PORTAL_CSRF_NOTE,
  PORTAL_PROJECT_NO_CACHE_NOTE,
  buildChangeDecisionBody,
  buildPortalWriteHeaders,
  isUuid,
  newPortalIdempotencyKey,
  normalizePortalChangeView,
  portalProjectErrorCopy,
  shouldClearPortalState,
  type PortalChangeView,
  type PortalCtx,
  type PortalErrorCopy,
} from '#shared/utils/project-portal'

definePageMeta({ middleware: 'portal-guard', name: 'portal-project-change-detail' })
useHead({ title: '变更确认', meta: [{ name: 'robots', content: 'noindex, nofollow, noarchive' }] })

interface ApiResult {
  status: number
  body: Record<string, unknown>
}

interface ConflictState {
  latest: PortalChangeView
  mineStatus: string
  mineDelta: string
  mineVersion: number | null
  mineSummary: string
}

const route = useRoute()
const changeId = computed(() => String(route.params.id || ''))
const ssrHeaders = import.meta.server ? useRequestHeaders(['cookie']) : undefined

async function rawFetch(
  path: string,
  opts: { method?: 'GET' | 'POST'; body?: Record<string, unknown>; headers?: Record<string, string> } = {},
): Promise<ApiResult> {
  const res = await $fetch.raw(path, {
    method: opts.method || 'GET',
    body: opts.body,
    headers: { ...(ssrHeaders || {}), ...(opts.headers || {}) },
    ignoreResponseError: true,
    cache: 'no-store',
  })
  const body = res._data && typeof res._data === 'object' && !Array.isArray(res._data) ? (res._data as Record<string, unknown>) : {}
  return { status: res.status, body }
}

const view = ref<PortalChangeView | null>(null)
const reason = ref('')
const evidenceId = ref('')
const error = ref<PortalErrorCopy | null>(null)
const submitError = ref<PortalErrorCopy | null>(null)
const localError = ref('')
const submitting = ref(false)
const conflict = ref<ConflictState | null>(null)
const needRefresh = ref(false)
const result = ref<{ status: string; decision: 'confirm' | 'return' } | null>(null)
const csrfToken = ref('')
const idemKey = ref('')
const idemDecision = ref<'confirm' | 'return' | ''>('')
const ctx = ref<PortalCtx | null>(null)
const ctxEpoch = ref(0)

const errorCopy = computed(() => error.value)
const submitErrorCopy = computed(() => submitError.value)
const statusLabel = computed(() => {
  const map: Record<string, string> = { draft: '草稿（已退回，待内部调整）', review: '内部审批', customer: '待客户确认', running: '执行中', closed: '已关闭' }
  return map[view.value?.status || ''] || view.value?.status || '—'
})
const canDecide = computed(() => Boolean(view.value) && view.value?.status === 'customer' && !result.value)

async function readSession(): Promise<PortalCtx | null> {
  try {
    const res = await rawFetch('/api/portal/session')
    const data = (res.body.data || {}) as Record<string, unknown>
    if (res.status !== 200 || data.authenticated !== true || data.realm !== 'customer') return null
    return {
      customerId: typeof data.customer_id === 'string' ? data.customer_id : null,
      siteId: typeof data.site_id === 'string' ? data.site_id : null,
    }
  } catch {
    return null
  }
}

function clearState(): void {
  view.value = null
  reason.value = ''
  evidenceId.value = ''
  error.value = null
  submitError.value = null
  localError.value = ''
  conflict.value = null
  needRefresh.value = false
  result.value = null
  csrfToken.value = ''
  idemKey.value = ''
  idemDecision.value = ''
  ctxEpoch.value += 1
}

async function fetchChange(): Promise<PortalChangeView | null> {
  const id = changeId.value
  if (!isUuid(id)) {
    error.value = portalProjectErrorCopy(409, '04_018_DISCLOSURE', '未开放')
    return null
  }
  const res = await rawFetch(`/api/portal/project-changes/${id}`)
  if (res.status !== 200) {
    error.value = portalProjectErrorCopy(res.status, String(res.body.code || ''), String(res.body.message || ''))
    return null
  }
  const parsed = normalizePortalChangeView(res.body.data)
  if (!parsed) {
    error.value = portalProjectErrorCopy(409, '04_018_DISCLOSURE', '未开放')
    return null
  }
  return parsed
}

async function reloadLatest(): Promise<void> {
  error.value = null
  submitError.value = null
  localError.value = ''
  conflict.value = null
  needRefresh.value = false
  const parsed = await fetchChange()
  view.value = parsed
  if (parsed) result.value = null
  idemKey.value = ''
  idemDecision.value = ''
}

async function ensureCsrf(): Promise<boolean> {
  if (csrfToken.value) return true
  const res = await rawFetch('/api/portal/csrf')
  const data = (res.body.data || {}) as Record<string, unknown>
  if (res.status === 200 && typeof data.csrf === 'string' && data.csrf) {
    csrfToken.value = data.csrf
    return true
  }
  error.value = portalProjectErrorCopy(res.status, String(res.body.code || 'CSRF_REQUIRED_LOCAL'), String(res.body.message || ''))
  return false
}

async function submitDecision(
  decision: 'confirm' | 'return',
  versionOverride?: number | null,
  bodyOverride?: Record<string, unknown>,
): Promise<void> {
  if (submitting.value || !view.value) return
  localError.value = ''
  const built = bodyOverride ? { ok: true as const, body: bodyOverride, error: undefined } : buildChangeDecisionBody({
    decision,
    reason: reason.value,
    evidenceId: decision === 'confirm' ? evidenceId.value : '',
  })
  if (!built.ok) {
    localError.value = built.error || '表单校验未通过'
    return
  }
  if (!(await ensureCsrf())) return
  const version = versionOverride !== undefined ? versionOverride : view.value.row_version
  if (idemDecision.value !== decision || !idemKey.value) {
    idemKey.value = newPortalIdempotencyKey()
    idemDecision.value = decision
  }
  const headersBuilt = buildPortalWriteHeaders({ csrfToken: csrfToken.value, rowVersion: version, idempotencyKey: idemKey.value })
  if (!headersBuilt.ok) {
    localError.value = headersBuilt.error || '写请求头不完整'
    if (version === null || version === undefined) needRefresh.value = true
    return
  }
  submitting.value = true
  try {
    const res = await rawFetch(`/api/portal/project-changes/${changeId.value}/decision`, {
      method: 'POST',
      body: built.body,
      headers: headersBuilt.headers,
    })
    if (res.status === 200) {
      const data = (res.body.data || {}) as Record<string, unknown>
      const newStatus = String(data.status || (decision === 'confirm' ? 'running' : 'draft'))
      if (view.value) view.value = { ...view.value, status: newStatus }
      result.value = { status: newStatus, decision }
      conflict.value = null
      needRefresh.value = false
      submitError.value = null
      idemKey.value = ''
      idemDecision.value = ''
      return
    }
    const code = String(res.body.code || '')
    const copy = portalProjectErrorCopy(res.status, code, String(res.body.message || ''))
    if (res.status === 412 || code === 'STALE_VERSION') {
      const latest = await fetchChange()
      if (latest && view.value) {
        conflict.value = {
          latest,
          mineStatus: view.value.status,
          mineDelta: view.value.delta,
          mineVersion: version ?? null,
          mineSummary: view.value.summary,
        }
        submitError.value = copy
      } else {
        submitError.value = copy
        needRefresh.value = true
      }
      return
    }
    if (res.status === 428 || code === 'VERSION_REQUIRED') {
      submitError.value = copy
      needRefresh.value = true
      return
    }
    submitError.value = copy
    if (code === '04_016_SCOPE') localError.value = copy.detail
    if (code === 'CSRF_REQUIRED_LOCAL' || code === 'CSRF_FAILED') csrfToken.value = ''
  } finally {
    submitting.value = false
  }
}

async function confirmChange(): Promise<void> {
  if (!canDecide.value) {
    localError.value = '仅待客户确认（customer）的变更可确认；当前状态不可操作（422 04_016_SCOPE）。'
    return
  }
  conflict.value = null
  await submitDecision('confirm')
}

async function returnChange(): Promise<void> {
  if (!canDecide.value) {
    localError.value = '仅待客户确认（customer）的变更可退回；当前状态不可操作（422 04_016_SCOPE）。'
    return
  }
  conflict.value = null
  await submitDecision('return')
}

async function retryWithLatest(): Promise<void> {
  if (!conflict.value) return
  submitError.value = null
  needRefresh.value = false
  const latest = conflict.value.latest
  if (latest.status !== 'customer') {
    view.value = latest
    conflict.value = null
    error.value = null
    localError.value = '变更状态已变化，已重新加载最新值，当前不可确认或退回。'
    return
  }
  const decision = idemDecision.value || 'confirm'
  const built = buildChangeDecisionBody({ decision, reason: reason.value, evidenceId: decision === 'confirm' ? evidenceId.value : '' })
  if (!built.ok) {
    localError.value = built.error || '表单校验未通过'
    return
  }
  error.value = null
  await submitDecision(decision, latest.row_version, built.body)
}

async function refreshAfter428(): Promise<void> {
  await reloadLatest()
}

async function onWindowFocus(): Promise<void> {
  if (submitting.value || !view.value || result.value) return
  const fresh = await readSession()
  if (!fresh) return
  if (shouldClearPortalState(ctx.value, fresh)) {
    clearState()
    ctx.value = fresh
    const parsed = await fetchChange()
    if (parsed) view.value = parsed
  }
}

onMounted(() => {
  window.addEventListener('focus', onWindowFocus)
})
onBeforeUnmount(() => {
  window.removeEventListener('focus', onWindowFocus)
})

const { data: initial } = await useAsyncData('portal-project-change-ssr', async () => {
  const id = changeId.value
  const fresh = await readSession()
  if (!fresh) {
    return { ctx: null, view: null as PortalChangeView | null, error: portalProjectErrorCopy(401, 'PORTAL_LOGIN_REQUIRED') }
  }
  if (!isUuid(id)) {
    return { ctx: fresh, view: null as PortalChangeView | null, error: portalProjectErrorCopy(409, '04_018_DISCLOSURE', '未开放') }
  }
  const res = await rawFetch(`/api/portal/project-changes/${id}`)
  if (res.status !== 200) {
    return {
      ctx: fresh,
      view: null as PortalChangeView | null,
      error: portalProjectErrorCopy(res.status, String(res.body.code || ''), String(res.body.message || '')),
    }
  }
  const parsed = normalizePortalChangeView(res.body.data)
  if (!parsed) {
    return { ctx: fresh, view: null as PortalChangeView | null, error: portalProjectErrorCopy(409, '04_018_DISCLOSURE', '未开放') }
  }
  return { ctx: fresh, view: parsed, error: null as PortalErrorCopy | null }
})
ctx.value = initial.value?.ctx ?? null
view.value = initial.value?.view ?? null
error.value = initial.value?.error ?? null
</script>

<template>
  <div>
    <header class="site-header dark-zone">
      <div class="container header-inner">
        <a href="/portal/projects" class="brand">变更确认</a>
        <a href="/portal/projects" class="btn btn-outline-light btn-sm">返回我的项目</a>
      </div>
    </header>
    <main id="main-content" class="container portal-placeholder-wrap" :data-ctx-epoch="ctxEpoch" data-test="portal-change-page">
      <div class="form-card" style="max-width: 860px; margin: 0 auto">
        <span class="status-pill status-processing">项目交付 · 变更确认</span>
        <h1 style="margin-top: 14px; font-size: 26px">变更确认（UI-04-11）</h1>
        <div class="alert alert-info" style="margin-top: 10px" data-test="portal-change-note">{{ PORTAL_CHANGE_NOTE }}</div>

        <div v-if="errorCopy" class="alert alert-warn" role="alert" style="margin-top: 14px" data-test="portal-change-error">
          <strong>{{ errorCopy.title }}</strong>
          <div>{{ errorCopy.detail }}</div>
          <div v-if="needRefresh || conflict" style="margin-top: 8px">
            <button type="button" class="btn btn-primary btn-sm" data-test="portal-change-refresh" @click="refreshAfter428">刷新重取最新版本</button>
          </div>
        </div>

        <div v-if="submitErrorCopy" class="alert alert-warn" role="alert" style="margin-top: 12px" data-test="portal-change-error">
          <strong>{{ submitErrorCopy.title }}</strong>
          <div>{{ submitErrorCopy.detail }}</div>
          <div v-if="needRefresh || conflict" style="margin-top: 8px">
            <button type="button" class="btn btn-primary btn-sm" data-test="portal-change-refresh" @click="refreshAfter428">刷新重取最新版本</button>
          </div>
        </div>

        <div v-if="localError" class="alert alert-warn" role="alert" style="margin-top: 12px" data-test="portal-change-local-error">
          {{ localError }}
        </div>

        <div v-if="result" class="alert alert-info" style="margin-top: 14px" data-test="portal-change-result">
          <strong>{{ result.decision === 'confirm' ? '已确认变更' : '已退回变更' }}：当前状态 {{ statusLabel }}</strong>
          <div>
            {{ result.decision === 'confirm'
              ? '确认后变更进入执行，更新项目排期基线；涉及金额仍以生效合同变更为准，待合同条件满足后由销售走合同变更。'
              : '已退回草稿，项目团队将调整后重新申请；如需再次确认请等待重新送达。' }}
          </div>
        </div>

        <template v-if="view && !errorCopy">
          <div style="margin-top: 14px; display: flex; gap: 10px; flex-wrap: wrap; align-items: center">
            <span class="status-pill status-processing" data-test="portal-change-status">{{ statusLabel }}</span>
            <span class="mono muted" style="font-size: 12px" data-test="portal-change-rv">row_version v{{ view.row_version ?? '缺失' }}</span>
          </div>

          <dl style="margin-top: 14px; background: #f3f6fb; padding: 12px; border-radius: 8px">
            <dt style="color: #52617a; font-size: 12px">对客价差 delta（以生效合同变更为准，不代表应收/开票）</dt>
            <dd style="margin: 4px 0 12px; font-weight: 600; font-size: 18px" data-test="portal-change-delta">{{ view.delta }}</dd>
            <dt style="color: #52617a; font-size: 12px">对客范围摘要 summary</dt>
            <dd style="margin: 4px 0 0; white-space: pre-wrap; line-height: 22px" data-test="portal-change-summary">{{ view.summary || '—' }}</dd>
          </dl>

          <div v-if="conflict" class="alert alert-warn" style="margin-top: 12px" data-test="portal-change-conflict">
            <strong>版本冲突（412 STALE_VERSION）：本次基准与服务端最新值对照</strong>
            <table style="width: 100%; border-collapse: collapse; margin: 8px 0; font-size: 13px">
              <thead>
                <tr><th align="left">字段</th><th align="left">本次基准值</th><th align="left">服务端最新值</th></tr>
              </thead>
              <tbody>
                <tr><td>版本号 row_version</td><td>{{ conflict.mineVersion ?? '缺失' }}</td><td>{{ conflict.latest.row_version ?? '缺失' }}</td></tr>
                <tr><td>状态 status</td><td>{{ conflict.mineStatus }}</td><td>{{ conflict.latest.status }}</td></tr>
                <tr><td>对客价差 delta</td><td>{{ conflict.mineDelta }}</td><td>{{ conflict.latest.delta }}</td></tr>
                <tr><td>对客摘要</td><td>{{ conflict.mineSummary || '—' }}</td><td>{{ conflict.latest.summary || '—' }}</td></tr>
              </tbody>
            </table>
            <button type="button" class="btn btn-primary btn-sm" data-test="portal-change-conflict-retry" @click="retryWithLatest">
              确认按服务端最新版本重新提交
            </button>
          </div>

          <template v-if="canDecide">
            <div style="margin-top: 14px">
              <label for="portal-change-reason" style="font-size: 13px; color: #16233a">意见 / 退回原因（退回必填，1~500 字）</label>
              <textarea
                id="portal-change-reason"
                v-model="reason"
                rows="3"
                maxlength="500"
                :disabled="submitting"
                placeholder="同意可填写备注；退回必须填写原因"
                data-test="portal-change-reason"
                style="margin-top: 6px; width: 100%; padding: 8px 10px; border: 1px solid #cfd8e3; border-radius: 6px"
              />
            </div>
            <div style="margin-top: 10px">
              <label for="portal-change-evidence" style="font-size: 13px; color: #16233a">确认依据文件 evidence_id（同意时可选，UUID）</label>
              <input
                id="portal-change-evidence"
                v-model="evidenceId"
                type="text"
                :disabled="submitting"
                placeholder="可空；须为已就绪文件 UUID"
                data-test="portal-change-evidence"
                style="margin-top: 6px; width: 100%; padding: 8px 10px; border: 1px solid #cfd8e3; border-radius: 6px"
              />
            </div>
            <div style="margin-top: 16px; display: flex; gap: 10px; flex-wrap: wrap; align-items: center">
              <button type="button" class="btn btn-primary" :disabled="submitting" data-test="portal-change-confirm" @click="confirmChange">
                {{ submitting ? '提交中…' : '同意变更' }}
              </button>
              <button type="button" class="btn btn-outline" :disabled="submitting" data-test="portal-change-return" @click="returnChange">
                退回变更
              </button>
              <button type="button" class="btn btn-outline btn-sm" :disabled="submitting" data-test="portal-change-reload" @click="reloadLatest">重新读取最新值</button>
              <span class="muted" style="font-size: 12px">同意或退回均携带 If-Match、Idempotency-Key 与内存 CSRF；版本变化返回 412 并对照。</span>
            </div>
          </template>
          <div v-else-if="!result" class="alert alert-info" style="margin-top: 14px" data-test="portal-change-locked">
            当前变更状态非「待客户确认」，不可确认或退回；仅待客户确认（customer）状态可操作（422 04_016_SCOPE）。
          </div>
        </template>

        <p class="muted" style="font-size: 12px; color: #52617a; margin-top: 14px">{{ PORTAL_CSRF_NOTE }}</p>
        <p class="muted" style="font-size: 12px; color: #52617a">{{ PORTAL_PROJECT_NO_CACHE_NOTE }}</p>
      </div>
    </main>
  </div>
</template>
