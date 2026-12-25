<script setup lang="ts">
// UI-04-10 项目验收确认：API-04-017 读取待验收版本，API-04-014 逐项确认/退回；
// If-Match + Idempotency-Key + 内存 CSRF；412 双栏对照重提；428 刷新重取；逾期不自动通过；no-store
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import {
  PORTAL_ACCEPTANCE_CONFIRM_NOTE,
  PORTAL_ACCEPTANCE_DUAL_NOTE,
  PORTAL_ACCEPTANCE_NO_AUTO_PASS_NOTE,
  PORTAL_CSRF_NOTE,
  PORTAL_PROJECT_NO_CACHE_NOTE,
  buildAcceptanceDecisionBody,
  buildPortalWriteHeaders,
  isAcceptanceOverdue,
  isUuid,
  itemDecisionLabel,
  newPortalIdempotencyKey,
  normalizePortalAcceptanceView,
  portalAcceptanceLabel,
  portalProjectErrorCopy,
  shouldClearPortalState,
  type PortalAcceptanceView,
  type PortalCtx,
  type PortalErrorCopy,
} from '#shared/utils/project-portal'

definePageMeta({ middleware: 'portal-guard', name: 'portal-acceptance-detail' })
useHead({ title: '项目验收确认', meta: [{ name: 'robots', content: 'noindex, nofollow, noarchive' }] })

interface ApiResult {
  status: number
  body: Record<string, unknown>
}

interface ItemDecision {
  passed: boolean | null
  comment: string
}

interface ConflictState {
  latest: PortalAcceptanceView
  mineRound: number
  mineDue: string
  mineConclusion: string
  mineVersion: number | null
}

const route = useRoute()
const acceptanceId = computed(() => String(route.params.id || ''))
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

const view = ref<PortalAcceptanceView | null>(null)
const decisions = ref<Record<string, ItemDecision>>({})
const comment = ref('')
const error = ref<PortalErrorCopy | null>(null)
const submitError = ref<PortalErrorCopy | null>(null)
const localError = ref('')
const submitting = ref(false)
const conflict = ref<ConflictState | null>(null)
const needRefresh = ref(false)
const result = ref<{ conclusion: string; decided_at: string } | null>(null)
const csrfToken = ref('')
const idemKey = ref('')
const ctx = ref<PortalCtx | null>(null)
const ctxEpoch = ref(0)
const today = ref('')

const errorCopy = computed(() => error.value)
const submitErrorCopy = computed(() => submitError.value)
const conclusion = computed(() => view.value?.conclusion || 'pending')
const isPending = computed(() => Boolean(view.value) && conclusion.value === 'pending' && !result.value)
const overdue = computed(() => (view.value ? isAcceptanceOverdue(view.value.due_on, today.value) : false))
const selectedItems = computed(() => {
  if (!view.value) return []
  return view.value.items.map((it) => ({
    delivery_id: it.delivery_id,
    passed: decisions.value[it.delivery_id]?.passed ?? null,
    comment: decisions.value[it.delivery_id]?.comment || '',
  }))
})
const unconfirmed = computed(() => selectedItems.value.filter((i) => i.passed === null).map((i) => i.delivery_id))

function initDecisions(v: PortalAcceptanceView): void {
  const next: Record<string, ItemDecision> = {}
  for (const it of v.items) {
    next[it.delivery_id] = { passed: null, comment: '' }
  }
  decisions.value = next
  comment.value = ''
}

function applyView(next: PortalAcceptanceView, resetDecisions = false): void {
  view.value = next
  if (resetDecisions) initDecisions(next)
}

function setDecision(deliveryId: string, passed: boolean): void {
  const cur = decisions.value[deliveryId] || { passed: null, comment: '' }
  decisions.value = { ...decisions.value, [deliveryId]: { ...cur, passed } }
  localError.value = ''
}

function setItemComment(deliveryId: string, text: string): void {
  const cur = decisions.value[deliveryId] || { passed: null, comment: '' }
  decisions.value = { ...decisions.value, [deliveryId]: { ...cur, comment: text } }
}

function locateUnconfirmed(): void {
  const first = unconfirmed.value[0]
  if (!first || typeof document === 'undefined') return
  const el = document.querySelector(`[data-item-id="${first}"]`)
  if (el && typeof (el as HTMLElement).scrollIntoView === 'function') (el as HTMLElement).scrollIntoView({ block: 'center' })
}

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
  decisions.value = {}
  comment.value = ''
  error.value = null
  submitError.value = null
  localError.value = ''
  conflict.value = null
  needRefresh.value = false
  result.value = null
  csrfToken.value = ''
  idemKey.value = ''
  ctxEpoch.value += 1
}

async function fetchAcceptance(): Promise<PortalAcceptanceView | null> {
  const id = acceptanceId.value
  if (!isUuid(id)) {
    error.value = portalProjectErrorCopy(422, '04_017_ROUND', '轮次不可见')
    return null
  }
  const res = await rawFetch(`/api/portal/acceptances/${id}`)
  if (res.status !== 200) {
    error.value = portalProjectErrorCopy(res.status, String(res.body.code || ''), String(res.body.message || ''))
    return null
  }
  const parsed = normalizePortalAcceptanceView(res.body.data)
  if (!parsed) {
    error.value = portalProjectErrorCopy(422, '04_017_ROUND', '轮次不可见')
    return null
  }
  return parsed
}

async function reloadLatest(resetDecisions = true): Promise<void> {
  error.value = null
  submitError.value = null
  localError.value = ''
  const parsed = await fetchAcceptance()
  if (!parsed) {
    view.value = null
    return
  }
  applyView(parsed, resetDecisions)
  conflict.value = null
  needRefresh.value = false
  idemKey.value = ''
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

async function submitWithVersion(version: number | null, bodyForRetry?: Record<string, unknown>): Promise<void> {
  if (submitting.value || !view.value) return
  localError.value = ''
  const built = bodyForRetry ? { ok: true as const, body: bodyForRetry, error: undefined } : buildAcceptanceDecisionBody({
    roundNo: view.value.round_no,
    items: selectedItems.value,
    comment: comment.value,
  })
  if (!built.ok) {
    localError.value = built.error || '表单校验未通过'
    return
  }
  if (!(await ensureCsrf())) return
  const headersBuilt = buildPortalWriteHeaders({ csrfToken: csrfToken.value, rowVersion: version, idempotencyKey: idemKey.value || newPortalIdempotencyKey() })
  if (!headersBuilt.ok) {
    localError.value = headersBuilt.error || '写请求头不完整'
    if (!version) needRefresh.value = true
    return
  }
  idemKey.value = headersBuilt.headers['Idempotency-Key'] || ''
  submitting.value = true
  try {
    const res = await rawFetch(`/api/portal/acceptances/${acceptanceId.value}/decide`, {
      method: 'POST',
      body: built.body,
      headers: headersBuilt.headers,
    })
    if (res.status === 200) {
      const data = (res.body.data || {}) as Record<string, unknown>
      result.value = {
        conclusion: String(data.conclusion || ''),
        decided_at: String(data.decided_at || ''),
      }
      if (view.value) view.value = { ...view.value, conclusion: String(data.conclusion || view.value.conclusion) }
      conflict.value = null
      needRefresh.value = false
      submitError.value = null
      idemKey.value = ''
      return
    }
    const code = String(res.body.code || '')
    const copy = portalProjectErrorCopy(res.status, code, String(res.body.message || ''))
    if (res.status === 412 || code === 'STALE_VERSION') {
      const latest = await fetchAcceptance()
      if (latest && view.value) {
        conflict.value = {
          latest,
          mineRound: view.value.round_no,
          mineDue: view.value.due_on,
          mineConclusion: view.value.conclusion,
          mineVersion: version,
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
    if (code === '04_014_INCOMPLETE') localError.value = copy.detail
    if (code === '04_014_ROUND') needRefresh.value = true
    if (code === 'CSRF_REQUIRED_LOCAL' || code === 'CSRF_FAILED') csrfToken.value = ''
  } finally {
    submitting.value = false
  }
}

async function submit(): Promise<void> {
  if (!view.value) return
  if (!isPending.value) {
    localError.value = `本轮结论为「${portalAcceptanceLabel(conclusion.value)}」，不可再次提交。`
    return
  }
  conflict.value = null
  await submitWithVersion(view.value.row_version)
}

async function retryWithLatest(): Promise<void> {
  if (!conflict.value) return
  submitError.value = null
  needRefresh.value = false
  const latest = conflict.value.latest
  const sameStructure =
    latest.items.length === view.value?.items.length &&
    latest.items.every((it) => view.value?.items.some((m) => m.delivery_id === it.delivery_id))
  if (!sameStructure || latest.conclusion !== 'pending') {
    applyView(latest, true)
    conflict.value = null
    error.value = null
    localError.value = '轮次内容已变化或已非待确认，已重新加载最新轮次，请核对后重新逐项选择。'
    return
  }
  const body = buildAcceptanceDecisionBody({
    roundNo: latest.round_no,
    items: latest.items.map((it) => ({
      delivery_id: it.delivery_id,
      passed: decisions.value[it.delivery_id]?.passed ?? null,
      comment: decisions.value[it.delivery_id]?.comment || '',
    })),
    comment: comment.value,
  })
  if (!body.ok) {
    localError.value = body.error || '表单校验未通过'
    return
  }
  error.value = null
  await submitWithVersion(latest.row_version, body.body)
}

async function refreshAfter428(): Promise<void> {
  conflict.value = null
  await reloadLatest(true)
}

async function onWindowFocus(): Promise<void> {
  if (submitting.value || !view.value || result.value) return
  const fresh = await readSession()
  if (!fresh) return
  if (shouldClearPortalState(ctx.value, fresh)) {
    clearState()
    ctx.value = fresh
    const parsed = await fetchAcceptance()
    if (parsed) applyView(parsed, true)
  }
}

onMounted(() => {
  today.value = new Date(Date.now() + 8 * 3600 * 1000).toISOString().slice(0, 10)
  window.addEventListener('focus', onWindowFocus)
})
onBeforeUnmount(() => {
  window.removeEventListener('focus', onWindowFocus)
})

const { data: initial } = await useAsyncData('portal-acceptance-detail-ssr', async () => {
  const id = acceptanceId.value
  const fresh = await readSession()
  if (!fresh) {
    return { ctx: null, view: null as PortalAcceptanceView | null, error: portalProjectErrorCopy(401, 'PORTAL_LOGIN_REQUIRED') }
  }
  if (!isUuid(id)) {
    return { ctx: fresh, view: null as PortalAcceptanceView | null, error: portalProjectErrorCopy(422, '04_017_ROUND', '轮次不可见') }
  }
  const res = await rawFetch(`/api/portal/acceptances/${id}`)
  if (res.status !== 200) {
    return {
      ctx: fresh,
      view: null as PortalAcceptanceView | null,
      error: portalProjectErrorCopy(res.status, String(res.body.code || ''), String(res.body.message || '')),
    }
  }
  const parsed = normalizePortalAcceptanceView(res.body.data)
  if (!parsed) {
    return { ctx: fresh, view: null as PortalAcceptanceView | null, error: portalProjectErrorCopy(422, '04_017_ROUND', '轮次不可见') }
  }
  return { ctx: fresh, view: parsed, error: null as PortalErrorCopy | null }
})
ctx.value = initial.value?.ctx ?? null
view.value = initial.value?.view ?? null
error.value = initial.value?.error ?? null
if (view.value) initDecisions(view.value)
</script>

<template>
  <div>
    <header class="site-header dark-zone">
      <div class="container header-inner">
        <a href="/portal/projects" class="brand">项目验收确认</a>
        <a href="/portal/projects" class="btn btn-outline-light btn-sm">返回我的项目</a>
      </div>
    </header>
    <main id="main-content" class="container portal-placeholder-wrap" :data-ctx-epoch="ctxEpoch" data-test="portal-acceptance-page">
      <div class="form-card" style="max-width: 920px; margin: 0 auto">
        <span class="status-pill status-processing">项目交付 · 验收确认</span>
        <h1 style="margin-top: 14px; font-size: 26px">项目验收确认（UI-04-10）</h1>
        <p style="color: #52617a; font-size: 13px; line-height: 22px">{{ PORTAL_ACCEPTANCE_CONFIRM_NOTE }}</p>

        <div class="alert alert-warn" style="margin-top: 12px" data-test="portal-accept-no-auto-pass">
          {{ PORTAL_ACCEPTANCE_NO_AUTO_PASS_NOTE }}
        </div>
        <div class="alert alert-info" style="margin-top: 8px" data-test="portal-accept-dual-note">
          {{ PORTAL_ACCEPTANCE_DUAL_NOTE }}
        </div>

        <div v-if="errorCopy" class="alert alert-warn" role="alert" style="margin-top: 14px" data-test="portal-accept-error">
          <strong>{{ errorCopy.title }}</strong>
          <div>{{ errorCopy.detail }}</div>
          <div v-if="needRefresh || conflict" style="margin-top: 8px">
            <button type="button" class="btn btn-primary btn-sm" data-test="portal-accept-refresh" @click="refreshAfter428">刷新重取最新版本</button>
          </div>
        </div>

        <div v-if="submitErrorCopy" class="alert alert-warn" role="alert" style="margin-top: 12px" data-test="portal-accept-error">
          <strong>{{ submitErrorCopy.title }}</strong>
          <div>{{ submitErrorCopy.detail }}</div>
          <div v-if="needRefresh || conflict" style="margin-top: 8px">
            <button type="button" class="btn btn-primary btn-sm" data-test="portal-accept-refresh" @click="refreshAfter428">刷新重取最新版本</button>
          </div>
        </div>

        <div v-if="localError" class="alert alert-warn" role="alert" style="margin-top: 12px" data-test="portal-accept-local-error">
          {{ localError }}
        </div>

        <div v-if="result" class="alert alert-info" style="margin-top: 14px" data-test="portal-accept-result">
          <strong>验收意见已提交：{{ portalAcceptanceLabel(result.conclusion) }}</strong>
          <div>签认时间：{{ result.decided_at }}</div>
        </div>

        <template v-if="view && !errorCopy">
          <div style="margin-top: 14px; display: flex; gap: 10px; flex-wrap: wrap; align-items: center">
            <span class="status-pill status-processing" data-test="portal-accept-round">第 {{ view.round_no }} 轮</span>
            <span class="muted" data-test="portal-accept-due">期望回复日：{{ view.due_on }}</span>
            <span class="status-pill" data-test="portal-accept-conclusion">{{ portalAcceptanceLabel(view.conclusion) }}</span>
            <span class="mono muted" style="font-size: 12px" data-test="portal-accept-rv">row_version v{{ view.row_version ?? '缺失' }}</span>
          </div>

          <div v-if="overdue && isPending" class="alert alert-warn" style="margin-top: 10px" data-test="portal-accept-overdue">
            已超过期望回复日（{{ view.due_on }}）：逾期不会自动通过，本轮仍保持待确认，请继续逐项确认通过或填写原因退回。
          </div>

          <div v-if="conflict" class="alert alert-warn" style="margin-top: 12px" data-test="portal-accept-conflict">
            <strong>版本冲突（412 STALE_VERSION）：本次基准与服务端最新值对照</strong>
            <table style="width: 100%; border-collapse: collapse; margin: 8px 0; font-size: 13px">
              <thead>
                <tr><th align="left">字段</th><th align="left">本次基准值</th><th align="left">服务端最新值</th></tr>
              </thead>
              <tbody>
                <tr><td>版本号 row_version</td><td>{{ conflict.mineVersion ?? '缺失' }}</td><td>{{ conflict.latest.row_version ?? '缺失' }}</td></tr>
                <tr><td>轮次 round_no</td><td>第 {{ conflict.mineRound }} 轮</td><td>第 {{ conflict.latest.round_no }} 轮</td></tr>
                <tr><td>期望回复日 due_on</td><td>{{ conflict.mineDue }}</td><td>{{ conflict.latest.due_on }}</td></tr>
                <tr><td>结论 conclusion</td><td>{{ portalAcceptanceLabel(conflict.mineConclusion) }}</td><td>{{ portalAcceptanceLabel(conflict.latest.conclusion) }}</td></tr>
                <tr><td>交付项数量 items</td><td>{{ view.items.length }}</td><td>{{ conflict.latest.items.length }}</td></tr>
              </tbody>
            </table>
            <button type="button" class="btn btn-primary btn-sm" data-test="portal-accept-conflict-retry" @click="retryWithLatest">确认按服务端最新版本重新提交</button>
          </div>

          <section v-if="view.items.length" style="margin-top: 16px" data-test="portal-accept-items">
            <div v-for="it in view.items" :key="it.delivery_id" class="portal-accept-item" :data-item-id="it.delivery_id" data-test="portal-accept-item">
              <div style="display: flex; justify-content: space-between; gap: 10px; flex-wrap: wrap">
                <strong data-test="portal-accept-item-title">{{ it.title }}</strong>
                <span class="mono muted" style="font-size: 12px">{{ it.delivery_id }}</span>
              </div>
              <div style="display: flex; gap: 16px; margin-top: 8px; flex-wrap: wrap">
                <label style="display: inline-flex; gap: 6px; align-items: center">
                  <input
                    type="radio"
                    :name="`accept-${it.delivery_id}`"
                    :checked="decisions[it.delivery_id]?.passed === true"
                    :disabled="!isPending || submitting"
                    :data-test="`portal-item-pass-${it.delivery_id}`"
                    @change="setDecision(it.delivery_id, true)"
                  />
                  <span>通过</span>
                </label>
                <label style="display: inline-flex; gap: 6px; align-items: center">
                  <input
                    type="radio"
                    :name="`accept-${it.delivery_id}`"
                    :checked="decisions[it.delivery_id]?.passed === false"
                    :disabled="!isPending || submitting"
                    :data-test="`portal-item-return-${it.delivery_id}`"
                    @change="setDecision(it.delivery_id, false)"
                  />
                  <span>退回</span>
                </label>
                <span class="muted" style="font-size: 12px" :data-test="`portal-item-status-${it.delivery_id}`">
                  当前：{{ itemDecisionLabel(decisions[it.delivery_id]?.passed ?? null) }}
                </span>
              </div>
              <input
                type="text"
                :value="decisions[it.delivery_id]?.comment || ''"
                maxlength="500"
                placeholder="本项说明（退回时建议填写原因，≤500 字）"
                :disabled="!isPending || submitting"
                :data-test="`portal-item-comment-${it.delivery_id}`"
                style="margin-top: 8px; width: 100%; padding: 8px 10px; border: 1px solid #cfd8e3; border-radius: 6px"
                @input="setItemComment(it.delivery_id, ($event.target as HTMLInputElement).value)"
              />
            </div>
          </section>
          <p v-else class="muted" data-test="portal-accept-items-empty">本轮无交付项（可能轮次已失效，请刷新重取）。</p>

          <div style="margin-top: 14px" data-test="portal-accept-opinion-bar">
            <label for="portal-accept-comment" style="font-size: 13px; color: #16233a">固定意见 / 退回原因（存在退回项时必填，≤2000 字）</label>
            <textarea
              id="portal-accept-comment"
              v-model="comment"
              rows="3"
              maxlength="2000"
              :disabled="!isPending || submitting"
              placeholder="整体意见；任一不通过时必须填写退回原因"
              data-test="portal-accept-comment"
              style="margin-top: 6px; width: 100%; padding: 8px 10px; border: 1px solid #cfd8e3; border-radius: 6px"
            />
          </div>

          <div v-if="unconfirmed.length && isPending" class="muted" style="font-size: 12px; margin-top: 6px" data-test="portal-accept-unconfirmed">
            尚未确认 {{ unconfirmed.length }} 项：
            <button type="button" class="btn btn-outline btn-sm" data-test="portal-accept-locate" @click="locateUnconfirmed">定位未确认项</button>
          </div>

          <div v-if="isPending" style="margin-top: 16px; display: flex; gap: 10px; flex-wrap: wrap; align-items: center">
            <button type="button" class="btn btn-primary" :disabled="submitting" data-test="portal-accept-submit" @click="submit">
              {{ submitting ? '提交中…' : '提交验收意见' }}
            </button>
            <button type="button" class="btn btn-outline btn-sm" :disabled="submitting" data-test="portal-accept-reload" @click="reloadLatest(true)">重新读取最新轮次</button>
            <span class="muted" style="font-size: 12px">提交携带 If-Match="&lt;row_version&gt;"、Idempotency-Key 与内存 CSRF；版本变化返回 412 并对照。</span>
          </div>
          <div v-else-if="!result" class="alert alert-info" style="margin-top: 16px" data-test="portal-accept-locked">
            本轮已结束（{{ portalAcceptanceLabel(view.conclusion) }}），不可再次提交；如需整改后重新验收，将由服务端另起新轮次。
          </div>
        </template>

        <p class="muted" style="font-size: 12px; color: #52617a; margin-top: 14px">{{ PORTAL_CSRF_NOTE }}</p>
        <p class="muted" style="font-size: 12px; color: #52617a">{{ PORTAL_PROJECT_NO_CACHE_NOTE }}</p>
      </div>
    </main>
  </div>
</template>

<style scoped>
.portal-accept-item {
  padding: 12px;
  border: 1px solid #d6dbe3;
  border-radius: 8px;
  margin-bottom: 10px;
  background: #fff;
}
</style>
