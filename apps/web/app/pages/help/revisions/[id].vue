<script setup lang="ts">
// UI-11-06 公开正文页（API-11-013 阅读 + 014 反馈；SSR 直出 SEO 与正文，撤稿/替换后 HTTP 404 且零旧正文残留）
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { PageRenderApiResponse, Terminal } from '#shared/types/cms'
import { extractSiteChrome } from '#shared/utils/snapshot'
import {
  buildKbDetailHead,
  describeKbError,
  isKbUuid,
  isSafeKbReturnPath,
  normalizeKbAttachments,
  requestKbJson,
  toKbErrorInput,
  type KbErrorView,
  type KbReaderData,
} from '#shared/utils/knowledge'
import KbReaderCard from '../../../components/knowledge/KbReaderCard.vue'

interface DetailState {
  kind: 'ok' | 'unavailable' | 'network-error' | 'site-forbidden' | 'site-unavailable'
  reader: KbReaderData | null
  errorView: KbErrorView | null
  siteCode: string
}

const route = useRoute()
const router = useRouter()
const reqFetch = useRequestFetch()
const reqHeaders = useRequestHeaders(['host', 'user-agent', 'x-forwarded-proto'])
const ssrHeaders = import.meta.server ? useRequestHeaders(['host', 'cookie', 'user-agent']) : {}

const routeId = computed(() => String(route.params.id || ''))

const hostHeader = computed(() => {
  if (import.meta.server) return (reqHeaders.host || '').trim().toLowerCase()
  return typeof window !== 'undefined' ? window.location.host.toLowerCase() : (reqHeaders.host || '').toLowerCase()
})

const hostOnly = computed(() => {
  const h = hostHeader.value
  if (h.startsWith('[')) return (h.match(/^\[([^\]]+)\]/) || [])[1] || h
  return h.split(':')[0] || h
})

const origin = computed(() => {
  if (!import.meta.server && typeof window !== 'undefined') return window.location.origin
  const proto = reqHeaders['x-forwarded-proto'] === 'https' ? 'https' : 'http'
  return `${proto}://${hostHeader.value || 'localhost'}`
})

function unavailableError(): KbErrorView {
  return describeKbError({ status: 422, code: '11_013_KB_UNAVAILABLE' }, { api: '013' })
}

function parseReader(data: Record<string, unknown>): KbReaderData {
  return {
    title: typeof data.title === 'string' ? data.title : '',
    body: typeof data.body === 'string' ? data.body : '',
    attachments: normalizeKbAttachments(data.attachments),
    usage_id: typeof data.usage_id === 'string' && data.usage_id ? data.usage_id : null,
    revision_id: typeof data.revision_id === 'string' && data.revision_id ? data.revision_id : routeId.value,
  }
}

async function loadSiteName(): Promise<string> {
  try {
    const headers: Record<string, string> = {}
    if (import.meta.server && ssrHeaders.host) headers.host = ssrHeaders.host
    const ua = reqHeaders['user-agent'] || ''
    const terminal: Terminal = /mobile|android|iphone|ipod/i.test(ua) ? 'h5' : 'pc'
    const raw = (await reqFetch('/api/public/render', {
      query: { path: '/', terminal },
      headers,
      cache: 'no-store',
    })) as PageRenderApiResponse
    if (raw && raw.status === 'ok' && raw.render) {
      return extractSiteChrome(raw.render, hostOnly.value, terminal, raw.homeRender).siteName || hostOnly.value
    }
  } catch {
    // 品牌名读取失败不影响正文按 013 结果展示
  }
  return hostOnly.value || '帮助中心'
}

async function fetchReaderById(id: string, headers: Record<string, string> = {}): Promise<DetailState> {
  if (!isKbUuid(id)) {
    return { kind: 'unavailable', reader: null, errorView: unavailableError(), siteCode: '11_013_KB_UNAVAILABLE' }
  }
  const r = await requestKbJson(
    `/api/kb/public/revisions/${encodeURIComponent(id)}`,
    { headers },
  )
  const code = typeof r.body?.code === 'string' ? r.body.code : ''
  if (r.status === 200 && r.body?.data && typeof r.body.data === 'object') {
    return { kind: 'ok', reader: parseReader(r.body.data as Record<string, unknown>), errorView: null, siteCode: 'OK' }
  }
  const view = describeKbError(
    { status: r.status, code, message: String(r.body?.message || ''), errors: r.body?.errors },
    { api: '013' },
  )
  if (view.kind === 'forbidden') return { kind: 'site-forbidden', reader: null, errorView: null, siteCode: code || 'ORIGIN_FORBIDDEN' }
  if (view.kind === 'site-unavailable') return { kind: 'site-unavailable', reader: null, errorView: null, siteCode: code || 'SITE_UNAVAILABLE' }
  if (view.clearReader) return { kind: 'unavailable', reader: null, errorView: view, siteCode: code || '11_013_KB_UNAVAILABLE' }
  return { kind: 'network-error', reader: null, errorView: view, siteCode: code || 'UPSTREAM_UNAVAILABLE' }
}

async function loadSsrDetail(): Promise<{ state: DetailState; siteName: string }> {
  const headers: Record<string, string> = {}
  if (import.meta.server) {
    if (ssrHeaders.host) headers.host = ssrHeaders.host
    if (ssrHeaders.cookie) headers.cookie = ssrHeaders.cookie
  } else if (routeId.value && isKbUuid(routeId.value)) {
    // 客户端首次挂载前已有 SSR 数据时不会进入此分支
  }
  // SSR 经内部 BFF（reqFetch 转发 host/cookie）以保证 SSR HTML 直接含正文
  if (import.meta.server && isKbUuid(routeId.value)) {
    try {
      const res = (await reqFetch(`/api/kb/public/revisions/${encodeURIComponent(routeId.value)}`, {
        headers: { host: ssrHeaders.host || hostHeader.value, ...(ssrHeaders.cookie ? { cookie: ssrHeaders.cookie } : {}) },
        cache: 'no-store',
      })) as { data?: Record<string, unknown> }
      const siteName = await loadSiteName()
      return { state: { kind: 'ok', reader: parseReader(res.data || {}), errorView: null, siteCode: 'OK' }, siteName }
    } catch (err) {
      const view = describeKbError(toKbErrorInput(err), { api: '013' })
      const siteName = await loadSiteName()
      if (view.kind === 'forbidden') return { state: { kind: 'site-forbidden', reader: null, errorView: null, siteCode: view.code }, siteName: hostOnly.value }
      if (view.kind === 'site-unavailable') return { state: { kind: 'site-unavailable', reader: null, errorView: null, siteCode: view.code }, siteName: hostOnly.value }
      if (view.clearReader) return { state: { kind: 'unavailable', reader: null, errorView: view, siteCode: view.code || '11_013_KB_UNAVAILABLE' }, siteName }
      return { state: { kind: 'network-error', reader: null, errorView: view, siteCode: view.code }, siteName }
    }
  }
  const [st, siteName] = await Promise.all([fetchReaderById(routeId.value, headers), loadSiteName()])
  return { state: st, siteName }
}

const { data: ssrData } = await useAsyncData(`kb-public-detail-${routeId.value}`, loadSsrDetail, { server: true })

const state = ref<DetailState>(ssrData.value ? ssrData.value.state : { kind: 'unavailable', reader: null, errorView: unavailableError(), siteCode: '' })
const siteName = ref(ssrData.value?.siteName || hostOnly.value || '帮助中心')
const clientLoading = ref(false)
const clientTransition = ref(false)
let navSeq = 0

if (import.meta.server) {
  const evt = useRequestEvent()
  if (evt) {
    const st = state.value
    evt.node.res.statusCode = st.kind === 'ok' ? 200 : st.kind === 'site-unavailable' || st.kind === 'network-error' ? 503 : 404
    evt.node.res.setHeader('Cache-Control', 'no-store, private, max-age=0')
    evt.node.res.setHeader('Pragma', 'no-cache')
  }
}

const headDesc = computed(() => {
  if (state.value.kind === 'site-forbidden') {
    return { title: '站点未开通', meta: [{ name: 'robots', content: 'noindex,nofollow' }], link: [] }
  }
  if (state.value.kind === 'site-unavailable' || state.value.kind === 'network-error') {
    return { title: `暂时无法打开内容 - ${siteName.value}`, meta: [{ name: 'robots', content: 'noindex,nofollow' }], link: [] }
  }
  const r = state.value.reader
  return buildKbDetailHead({
    title: r?.title || '',
    body: r?.body || '',
    siteName: siteName.value,
    origin: origin.value,
    revisionId: routeId.value,
    available: state.value.kind === 'ok' && Boolean(r),
  })
})

useHead(headDesc)

async function loadClientDetail(id: string) {
  const seq = ++navSeq
  clientLoading.value = true
  // 立即清空旧正文与 usage_id，禁止跨文章闪现或错发反馈
  state.value = { kind: 'network-error', reader: null, errorView: null, siteCode: '' }
  clientTransition.value = true
  try {
    const next = await fetchReaderById(id)
    if (seq !== navSeq || id !== routeId.value) return
    state.value = next
    if (next.kind !== 'site-forbidden' && next.kind !== 'ok' && !siteName.value) siteName.value = hostOnly.value
  } finally {
    if (seq === navSeq) {
      clientLoading.value = false
      clientTransition.value = false
    }
  }
}

watch(
  () => route.params.id,
  (next, prev) => {
    if (import.meta.client && String(next || '') !== String(prev || '')) {
      void loadClientDetail(String(next || ''))
    }
  },
  { flush: 'sync' },
)

async function reloadReaderForCard(): Promise<KbReaderData | null> {
  const id = routeId.value
  const r = await requestKbJson(`/api/kb/public/revisions/${encodeURIComponent(id)}`)
  const code = typeof r.body?.code === 'string' ? r.body.code : ''
  if (r.status === 200 && r.body?.data && typeof r.body.data === 'object') {
    return parseReader(r.body.data as Record<string, unknown>)
  }
  const view = describeKbError({ status: r.status, code }, { api: '013' })
  if (view.clearReader) return null
  throw new Error(view.hint || '刷新正文失败')
}

function onReaderUpdated(fresh: KbReaderData) {
  if (state.value.kind === 'ok') state.value = { ...state.value, reader: fresh }
}

function onReaderRevoked() {
  state.value = { kind: 'unavailable', reader: null, errorView: unavailableError(), siteCode: '11_013_KB_UNAVAILABLE' }
}

function goBackToList() {
  if (typeof window === 'undefined') return
  let target = '/help'
  try {
    const saved = sessionStorage.getItem(`kb:list:${window.location.host}`)
    if (saved && isSafeKbReturnPath(saved)) target = saved
    const refUrl = document.referrer ? new URL(document.referrer) : null
    if (refUrl && refUrl.origin === window.location.origin && refUrl.pathname === '/help' && window.history.length > 1) {
      router.back()
      return
    }
  } catch {
    // fallback
  }
  if (isSafeKbReturnPath(target)) void router.push(target)
  else void router.push('/help')
}

function onRetryDetail() {
  void loadClientDetail(routeId.value)
}

async function ensureVisitorAndRefreshUsage() {
  if (typeof document === 'undefined' || typeof window === 'undefined') return
  const hasVisitor = /(?:^|;\s*)hope_visitor=/.test(document.cookie)
  if (!hasVisitor) {
    try {
      await fetch('/api/public/visitor-sessions', {
        method: 'POST',
        credentials: 'include',
        cache: 'no-store',
        headers: { 'Content-Type': 'application/json', 'Idempotency-Key': `kbv-${globalThis.crypto.randomUUID()}` },
        body: '{}',
      })
    } catch {
      return
    }
  }
  if (state.value.kind !== 'ok') return
  try {
    const fresh = await reloadReaderForCard()
    if (fresh && fresh.revision_id === routeId.value && state.value.kind === 'ok' && state.value.reader) {
      state.value = { ...state.value, reader: fresh }
    } else if (!fresh) {
      onReaderRevoked()
    }
  } catch {
    // 访客凭证刷新失败不阻断当前阅读，提交反馈若遇 USAGE_SCOPE 再引导刷新
  }
}

let onPageShow: ((e: PageTransitionEvent) => void) | null = null
onMounted(() => {
  void ensureVisitorAndRefreshUsage()
  onPageShow = (e: PageTransitionEvent) => {
    if (e.persisted) void ensureVisitorAndRefreshUsage()
  }
  window.addEventListener('pageshow', onPageShow)
})

onBeforeUnmount(() => {
  if (onPageShow) window.removeEventListener('pageshow', onPageShow)
})

const effectiveErrorView = computed<KbErrorView | null>(() => {
  if (clientLoading.value || clientTransition.value) return null
  if (state.value.kind === 'network-error') {
    return state.value.errorView || describeKbError({ status: 503, code: 'UPSTREAM_UNAVAILABLE' }, { api: '013' })
  }
  if (state.value.kind === 'unavailable') return state.value.errorView || unavailableError()
  return null
})
</script>

<template>
  <div class="kb-site-page" data-ui-code="UI-11-06">
    <header class="kb-public-header">
      <div class="kb-container kb-header-inner">
        <a href="/" class="kb-brand">{{ siteName }}</a>
        <nav class="kb-public-nav" aria-label="帮助中心导航">
          <a href="/help">返回帮助中心</a>
          <a href="/products">产品与方案</a>
        </nav>
      </div>
    </header>

    <main class="kb-container kb-main">
      <div v-if="state.kind === 'site-forbidden'" class="kb-status-panel" data-test="kb-site-forbidden">
        <h1>站点未开通</h1>
        <p>当前访问域名未在本平台登记或未通过核验，不会展示其他站点内容。</p>
        <p class="kb-code-line">错误代码：{{ state.siteCode || 'ORIGIN_FORBIDDEN' }}</p>
      </div>

      <div v-else-if="state.kind === 'site-unavailable'" class="kb-status-panel" data-test="kb-site-unavailable">
        <h1>站点当前暂不可用</h1>
        <p>站点处于停用或未发布状态，请稍后重试。</p>
        <p class="kb-code-line">错误代码：{{ state.siteCode || 'SITE_UNAVAILABLE' }}</p>
      </div>

      <div v-else-if="clientLoading || clientTransition" class="kb-status-panel" role="status" data-test="kb-detail-loading">
        <h1>正在加载正文…</h1>
        <p>正在核验当前公开阅读权限，请稍候。</p>
      </div>

      <template v-else-if="state.kind === 'network-error'">
        <div class="kb-status-panel" data-test="kb-detail-network-error">
          <h1>正文暂时无法加载</h1>
          <p>{{ effectiveErrorView?.hint || '网络或服务暂时不可用，请稍后重试。' }}</p>
          <div class="kb-unavailable-actions">
            <button type="button" class="kb-btn-primary" data-test="kb-detail-retry" @click="onRetryDetail">重新加载</button>
            <a href="/help" class="kb-link-btn">返回帮助中心</a>
          </div>
        </div>
      </template>

      <KbReaderCard
        v-else
        mode="public"
        :revision-id="routeId"
        :reader="state.kind === 'ok' ? state.reader : null"
        :loading="clientLoading"
        :error-view="state.kind === 'unavailable' ? effectiveErrorView : null"
        :host="hostOnly"
        :reload-reader="reloadReaderForCard"
        @back="goBackToList"
        @reader-updated="onReaderUpdated"
        @reader-revoked="onReaderRevoked"
      />
    </main>

    <footer class="kb-public-footer">
      <div class="kb-container">
        <span>© {{ siteName }}</span>
        <a href="/help" class="kb-footer-link">返回帮助中心搜索更多内容</a>
      </div>
    </footer>
  </div>
</template>

<style scoped>
.kb-site-page {
  min-height: 100vh;
  display: flex;
  flex-direction: column;
  background: var(--page-bg, #f3f6fb);
}
.kb-container {
  width: 100%;
  max-width: 1120px;
  margin: 0 auto;
  padding: 0 20px;
}
.kb-public-header {
  background: #08162f;
  color: #f5faff;
}
.kb-header-inner {
  display: flex;
  align-items: center;
  justify-content: space-between;
  min-height: 64px;
  gap: 16px;
  flex-wrap: wrap;
  padding-top: 10px;
  padding-bottom: 10px;
}
.kb-brand {
  color: #f5faff;
  font-weight: 600;
  font-size: 18px;
  text-decoration: none;
  min-height: 44px;
  display: inline-flex;
  align-items: center;
}
.kb-public-nav {
  display: flex;
  flex-wrap: wrap;
  gap: 18px;
}
.kb-public-nav a {
  color: #d7e4f7;
  text-decoration: none;
  font-size: 14px;
  min-height: 44px;
  display: inline-flex;
  align-items: center;
}
.kb-main {
  flex: 1;
  padding-top: 24px;
  padding-bottom: calc(40px + env(safe-area-inset-bottom, 0px));
}
.kb-status-panel {
  background: #fff;
  border: 1px solid var(--line, #dce3ed);
  border-radius: 12px;
  padding: 36px 24px;
  text-align: center;
}
.kb-code-line {
  font-size: 13px;
  color: var(--ink-muted, #52617a);
}
.kb-unavailable-actions {
  display: flex;
  justify-content: center;
  gap: 14px;
  flex-wrap: wrap;
  margin-top: 18px;
}
.kb-btn-primary,
.kb-link-btn {
  min-height: 44px;
  padding: 10px 20px;
  border-radius: 6px;
  font-size: 15px;
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  text-decoration: none;
}
.kb-btn-primary {
  background: var(--brand-blue, #1553c7);
  color: #fff;
  border: none;
}
.kb-link-btn {
  background: #fff;
  color: var(--brand-blue, #1553c7);
  border: 1px solid var(--brand-blue, #1553c7);
}
.kb-public-footer {
  background: #08162f;
  color: #b6c8e2;
  padding: 20px 0;
  font-size: 13px;
}
.kb-public-footer .kb-container {
  display: flex;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 12px;
}
.kb-footer-link {
  color: #86f2f8;
}
@media (max-width: 640px) {
  .kb-container {
    padding: 0 14px;
  }
}
</style>
