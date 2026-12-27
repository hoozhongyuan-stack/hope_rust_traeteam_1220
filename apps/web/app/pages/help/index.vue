<script setup lang="ts">
// UI-11-06 官网帮助中心首页（公开 SSR：API-11-012 检索，无关键词不检索、不泄露，SEO 与 canonical 按正式口径）
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { PageRenderApiResponse, RenderData, Terminal } from '#shared/types/cms'
import { extractSiteChrome, resolvePortalPolicy, normalizeBlocks } from '#shared/utils/snapshot'
import { safeHref } from '#shared/utils/html'
import {
  buildKbListHead,
  buildKbSearchHref,
  describeKbError,
  extractProductOptionsFromRender,
  kbRobotsForSearch,
  normalizeKbSearchItems,
  normalizeKbSearchQuery,
  requestKbJson,
  toKbErrorInput,
  type KbErrorView,
  type KbProductOption,
  type KbSearchItem,
} from '#shared/utils/knowledge'

import KbSearchBox from '../../components/knowledge/KbSearchBox.vue'
import KbResultList from '../../components/knowledge/KbResultList.vue'

interface ListState {
  kind: 'idle' | 'results' | 'input-error' | 'error' | 'site-forbidden' | 'site-unavailable'
  items: KbSearchItem[]
  hasMore: boolean
  nextCursor: string | null
  errorView: KbErrorView | null
  inputError: string | null
  siteCode: string
  siteMessage: string
}

const route = useRoute()
const router = useRouter()
const reqFetch = useRequestFetch()
const reqHeaders = useRequestHeaders(['host', 'user-agent', 'x-forwarded-proto'])

const ssrHostHeader = import.meta.server ? useRequestHeaders(['host', 'cookie', 'user-agent']) : {}

function detectTerminal(): Terminal {
  const ua = reqHeaders['user-agent'] || ''
  return /mobile|android|iphone|ipod|windows phone|harmonyos|micromessenger/i.test(ua) ? 'h5' : 'pc'
}

const hostHeader = computed(() => {
  if (import.meta.server) return (reqHeaders.host || '').trim().toLowerCase()
  return typeof window !== 'undefined' ? window.location.host.toLowerCase() : (reqHeaders.host || '').toLowerCase()
})

const hostOnly = computed(() => {
  const h = hostHeader.value
  if (h.startsWith('[')) {
    const m = h.match(/^\[([^\]]+)\]/)
    return m ? m[1]! : h
  }
  return h.split(':')[0] || h
})

const origin = computed(() => {
  if (!import.meta.server && typeof window !== 'undefined') return window.location.origin
  const proto = reqHeaders['x-forwarded-proto'] === 'https' ? 'https' : 'http'
  return `${proto}://${hostHeader.value || 'localhost'}`
})

function emptyIdle(): ListState {
  return { kind: 'idle', items: [], hasMore: false, nextCursor: null, errorView: null, inputError: null, siteCode: '', siteMessage: '' }
}

async function loadChrome(reqOpts?: { host?: string; cookie?: string }): Promise<{ ok: boolean; siteName: string; products: KbProductOption[]; code: string; message?: string }> {
  try {
    const headers: Record<string, string> = {}
    if (reqOpts?.host) headers.host = reqOpts.host
    if (reqOpts?.cookie) headers.cookie = reqOpts.cookie
    const raw = (await reqFetch('/api/public/render', {
      query: { path: '/', terminal: detectTerminal() },
      headers,
      cache: 'no-store',
    })) as PageRenderApiResponse
    if (raw && raw.status === 'ok' && raw.render) {
      const chrome = extractSiteChrome(raw.render, hostOnly.value, detectTerminal(), raw.homeRender)
      let products = extractProductOptionsFromRender(raw.render)
      if (!products.length) products = extractProductOptionsFromRender(raw.homeRender || undefined)
      return { ok: true, siteName: chrome.siteName || chrome.brandName || hostOnly.value, products, code: 'OK', message: '' }
    }
    // API-01-001 render_page：01_001_SITE（status=site_unavailable）表示域名未核验/已解绑或站点非 active 未发布，
    // 与 verify_public_request 站点准入条件同源；01_001_PAGE（page_unavailable）则已证明域名与站点准入有效，仅首页路径无公开页面。
    if (raw && raw.status === 'site_unavailable') {
      return { ok: false, siteName: hostOnly.value, products: [] as KbProductOption[], code: 'ORIGIN_FORBIDDEN', message: raw.message || '' }
    }
    const fallbackName = raw?.homeRender
      ? extractSiteChrome(raw.homeRender, hostOnly.value, detectTerminal()).siteName || hostOnly.value
      : hostOnly.value
    return { ok: true, siteName: fallbackName, products: [] as KbProductOption[], code: raw?.code || '', message: '' }
  } catch {
    return { ok: true, siteName: hostOnly.value, products: [] as KbProductOption[], code: '', message: '' }
  }
}

async function loadSsrList(): Promise<{ list: ListState; siteName: string; products: KbProductOption[] }> {
  const norm = normalizeKbSearchQuery(route.query as Record<string, unknown>)
  const siteNamePromise = loadChrome(import.meta.server ? { host: ssrHostHeader.host || hostHeader.value, cookie: ssrHostHeader.cookie } : undefined)

  if (!norm.ok) {
    const chrome = await siteNamePromise
    return {
      list: { ...emptyIdle(), inputError: norm.message, kind: 'input-error' },
      siteName: chrome.siteName,
      products: chrome.products,
    }
  }
  if (!norm.hasCriteria) {
    const chrome = await siteNamePromise
    if (!chrome.ok && chrome.code === 'ORIGIN_FORBIDDEN') {
      return {
        list: { ...emptyIdle(), kind: 'site-forbidden', siteCode: chrome.code, siteMessage: chrome.message ? `当前访问域名未在本平台登记或未开放访问（${chrome.message}）。` : '当前访问域名未在本平台登记或未开放访问。' },
        siteName: hostOnly.value,
        products: [],
      }
    }
    return { list: emptyIdle(), siteName: chrome.siteName, products: chrome.products }
  }

  const headers: Record<string, string> = {}
  if (import.meta.server) {
    if (ssrHostHeader.host) headers.host = ssrHostHeader.host
    if (ssrHostHeader.cookie) headers.cookie = ssrHostHeader.cookie
  }
  try {
    const res = (await reqFetch('/api/kb/public/search', {
      query: norm.query,
      headers,
      cache: 'no-store',
    })) as { data?: { items?: unknown }; page?: { has_more?: boolean; next_cursor?: string | null } }
    const chrome = await siteNamePromise
    const items = normalizeKbSearchItems(res?.data?.items)
    return {
      list: {
        ...emptyIdle(),
        kind: 'results',
        items,
        hasMore: res?.page?.has_more === true,
        nextCursor: typeof res?.page?.next_cursor === 'string' ? res.page.next_cursor : null,
      },
      siteName: chrome.siteName,
      products: chrome.products,
    }
  } catch (err) {
    const view = describeKbError(toKbErrorInput(err), { api: '012' })
    const chrome = await siteNamePromise
    if (view.kind === 'forbidden') {
      return {
        list: { ...emptyIdle(), kind: 'site-forbidden', siteCode: view.code || 'ORIGIN_FORBIDDEN', siteMessage: view.hint },
        siteName: hostOnly.value,
        products: [],
      }
    }
    if (view.kind === 'site-unavailable') {
      return {
        list: { ...emptyIdle(), kind: 'site-unavailable', siteCode: view.code || 'SITE_UNAVAILABLE', siteMessage: view.hint },
        siteName: hostOnly.value,
        products: [],
      }
    }
    if (view.kind === 'empty-input') {
      return {
        list: { ...emptyIdle(), kind: 'input-error', inputError: view.hint },
        siteName: chrome.siteName,
        products: chrome.products,
      }
    }
    return {
      list: { ...emptyIdle(), kind: 'error', errorView: view },
      siteName: chrome.siteName,
      products: chrome.products,
    }
  }
}

const { data: ssrData } = await useAsyncData('kb-public-help-index', loadSsrList, { server: true })

const state = ref<ListState>(ssrData.value ? { ...ssrData.value.list, items: [...ssrData.value.list.items] } : emptyIdle())
const siteName = ref(ssrData.value?.siteName || hostOnly.value || '帮助中心')
const products = ref<KbProductOption[]>(ssrData.value?.products || [])
const searchInput = ref(typeof route.query.query === 'string' ? route.query.query : '')
const extraItems = ref<KbSearchItem[]>([])
const clientHasMore = ref<boolean | null>(null)
const clientNextCursor = ref<string | null>(null)
const loadingMore = ref(false)
const loadMoreError = ref('')
const searchBoxRef = ref<InstanceType<typeof KbSearchBox> | null>(null)

let clientReqSeq = 0
let clientAbort: AbortController | null = null

const effectiveItems = computed<KbSearchItem[]>(() => {
  const base = state.value.items
  if (!extraItems.value.length) return base
  const seen = new Set(base.map((i) => i.revision_id))
  const appended = extraItems.value.filter((i) => !seen.has(i.revision_id))
  return [...base, ...appended]
})

const effectiveHasMore = computed(() => (clientHasMore.value === null ? state.value.hasMore : clientHasMore.value))
const effectiveNextCursor = computed(() => (clientNextCursor.value !== null ? clientNextCursor.value : state.value.nextCursor))

const resultMode = computed<'idle' | 'results' | 'empty' | 'error'>(() => {
  if (state.value.kind === 'idle' || state.value.kind === 'input-error') return 'idle'
  if (state.value.kind === 'error') return 'error'
  if (state.value.kind === 'results') return effectiveItems.value.length ? 'results' : 'empty'
  return 'idle'
})

const robots = computed(() => {
  if (state.value.kind === 'site-forbidden' || state.value.kind === 'site-unavailable') return 'noindex,nofollow'
  const norm = normalizeKbSearchQuery(route.query as Record<string, unknown>)
  const qObj = norm.ok ? norm.query : route.query as Record<string, unknown>
  return kbRobotsForSearch({
    rawQuery: qObj as Record<string, unknown>,
    itemCount: state.value.kind === 'results' ? effectiveItems.value.length : 0,
    hasError: state.value.kind === 'error' || state.value.kind === 'input-error',
  })
})

const headDesc = computed(() => {
  if (state.value.kind === 'site-forbidden') {
    return { title: '站点未开通', meta: [{ name: 'robots', content: 'noindex,nofollow' }], link: [] }
  }
  if (state.value.kind === 'site-unavailable') {
    return { title: `站点当前暂不可用 - ${siteName.value}`, meta: [{ name: 'robots', content: 'noindex,nofollow' }], link: [] }
  }
  return buildKbListHead({ siteName: siteName.value, origin: origin.value, robots: robots.value, host: hostOnly.value })
})

useHead(headDesc)

if (import.meta.server) {
  const evt = useRequestEvent()
  if (evt) {
    evt.node.res.statusCode = state.value.kind === 'site-forbidden' ? 404 : state.value.kind === 'site-unavailable' ? 503 : 200
    evt.node.res.setHeader('Cache-Control', 'no-store, private, max-age=0')
    evt.node.res.setHeader('Pragma', 'no-cache')
  }
}

const nextPageHref = computed(() => {
  const cur = normalizeKbSearchQuery(route.query as Record<string, unknown>)
  if (!cur.ok || !cur.hasCriteria || !effectiveNextCursor.value) return ''
  return buildKbSearchHref('/help', { ...cur.query, cursor: effectiveNextCursor.value })
})

async function runClientQuery(targetQuery?: Record<string, string>) {
  const full = route.fullPath
  void full
  const rawQ: Record<string, unknown> = targetQuery || (route.query as Record<string, unknown>)
  const norm = normalizeKbSearchQuery(rawQ)
  extraItems.value = []
  clientHasMore.value = null
  clientNextCursor.value = null
  loadMoreError.value = ''

  if (!norm.ok) {
    state.value = { ...emptyIdle(), kind: 'input-error', inputError: norm.message }
    searchInput.value = norm.rawQuery
    return
  }
  searchInput.value = norm.rawQuery
  if (!norm.hasCriteria) {
    state.value = emptyIdle()
    return
  }

  const seq = ++clientReqSeq
  clientAbort?.abort()
  clientAbort = new AbortController()
  state.value = { ...state.value, kind: 'results', items: [], errorView: null, inputError: null, hasMore: false, nextCursor: null }
  const params = new URLSearchParams(norm.query)
  const r = await requestKbJson(`/api/kb/public/search?${params.toString()}`, { signal: clientAbort.signal })
  if (seq !== clientReqSeq) return
  const code = typeof r.body?.code === 'string' ? r.body.code : ''
  if (r.status === 200 && r.body) {
    const data = (r.body.data || {}) as { items?: unknown }
    const page = (r.body.page || {}) as { has_more?: boolean; next_cursor?: string | null }
    const items = normalizeKbSearchItems(data.items)
    state.value = {
      ...emptyIdle(),
      kind: 'results',
      items,
      hasMore: page.has_more === true,
      nextCursor: typeof page.next_cursor === 'string' ? page.next_cursor : null,
    }
    return
  }
  const view = describeKbError({ status: r.status, code, message: String(r.body?.message || ''), retryAfter: r.retryAfter }, { api: '012' })
  if (view.kind === 'empty-input') {
    state.value = { ...emptyIdle(), kind: 'input-error', inputError: view.hint }
    await nextTick()
    searchBoxRef.value?.focusInput()
    return
  }
  state.value = { ...emptyIdle(), kind: 'error', errorView: view }
}

watch(
  () => route.fullPath,
  () => {
    if (import.meta.client) void runClientQuery()
  },
)

async function loadMore() {
  if (loadingMore.value || !effectiveHasMore.value || !effectiveNextCursor.value) return
  const norm = normalizeKbSearchQuery(route.query as Record<string, unknown>)
  if (!norm.ok || !norm.hasCriteria) return
  loadingMore.value = true
  loadMoreError.value = ''
  try {
    const params = new URLSearchParams({ ...norm.query, cursor: effectiveNextCursor.value! })
    const r = await requestKbJson(`/api/kb/public/search?${params.toString()}`)
    if (r.status !== 200 || !r.body) {
      loadMoreError.value = '加载更多失败，请稍后重试（已加载内容保留）'
      return
    }
    const data = (r.body.data || {}) as { items?: unknown }
    const page = (r.body.page || {}) as { has_more?: boolean; next_cursor?: string | null }
    extraItems.value = [...extraItems.value, ...normalizeKbSearchItems(data.items)]
    clientHasMore.value = page.has_more === true
    clientNextCursor.value = typeof page.next_cursor === 'string' ? page.next_cursor : null
  } finally {
    loadingMore.value = false
  }
}

function onReset() {
  void router.push('/help')
}

function onRetry() {
  void runClientQuery()
}

function onOpenItem(item: KbSearchItem) {
  if (typeof window === 'undefined') return
  try {
    sessionStorage.setItem(`kb:list:${window.location.host}`, route.fullPath)
    sessionStorage.setItem(`kb:scroll:${window.location.host}:${route.fullPath}`, String(window.scrollY))
  } catch {
    // sessionStorage 不可用时仍可正常跳转
  }
  void item
}

function onResumeScroll() {
  if (typeof window === 'undefined') return
  try {
    const referrerPath = document.referrer ? new URL(document.referrer).pathname : ''
    if (referrerPath.startsWith('/help/revisions/')) {
      const key = `kb:scroll:${window.location.host}:${route.fullPath}`
      const y = Number(sessionStorage.getItem(key) || '0')
      if (y > 0) setTimeout(() => window.scrollTo({ top: y }), 50)
    }
  } catch {
    // 忽略存储异常
  }
}

let onPageShow: ((e: PageTransitionEvent) => void) | null = null
onMounted(() => {
  onResumeScroll()
  onPageShow = (e: PageTransitionEvent) => {
    if (e.persisted) void runClientQuery()
  }
  window.addEventListener('pageshow', onPageShow)
})

onBeforeUnmount(() => {
  if (clientAbort) clientAbort.abort()
  if (onPageShow) window.removeEventListener('pageshow', onPageShow)
})

const queryParam = computed(() => (typeof route.query.query === 'string' ? route.query.query : ''))
const productIdParam = computed(() => (typeof route.query.product_id === 'string' ? route.query.product_id : ''))
const portalHref = safeHref('/portal/help') || '/portal/help'
const homeHref = safeHref('/') || '/'
const aiAssistantHref = computed(() => {
  const ch = typeof route.query.channel === 'string' ? route.query.channel.trim() : ''
  return ch && /^[0-9a-f-]{36}$/i.test(ch) ? `/ai-assistant?channel=${encodeURIComponent(ch)}` : '/ai-assistant'
})
</script>

<template>
  <div class="kb-site-page" data-ui-code="UI-11-06">
    <header class="kb-public-header">
      <div class="kb-container kb-header-inner">
        <a :href="homeHref" class="kb-brand" data-test="kb-brand-link">{{ siteName }}</a>
        <nav class="kb-public-nav" aria-label="帮助中心导航">
          <a :href="homeHref">返回官网首页</a>
          <a href="/products">产品与方案</a>
          <a :href="aiAssistantHref" data-test="help-ai-nav-link">官网智能咨询</a>
          <a :href="portalHref">客户帮助中心</a>
        </nav>
      </div>
    </header>

    <main class="kb-container kb-main">
      <!-- 未登记域名：站点未开通，绝不回落其他站点品牌或内容 -->
      <section v-if="state.kind === 'site-forbidden'" class="kb-status-panel" data-test="kb-site-forbidden">
        <h1>站点未开通</h1>
        <p>{{ state.siteMessage || '当前访问域名未在本平台登记或未通过核验。' }}</p>
        <p class="kb-code-line">错误代码：{{ state.siteCode || 'ORIGIN_FORBIDDEN' }}</p>
      </section>

      <section v-else-if="state.kind === 'site-unavailable'" class="kb-status-panel" data-test="kb-site-unavailable">
        <h1>站点当前暂不可用</h1>
        <p>{{ state.siteMessage || '站点处于停用或未发布状态，请稍后重试。' }}</p>
        <p class="kb-code-line">错误代码：{{ state.siteCode || 'SITE_UNAVAILABLE' }}</p>
        <button type="button" class="kb-btn-primary" @click="runClientQuery()">重新加载</button>
      </section>

      <template v-else>
        <div class="kb-hero">
          <h1>帮助中心</h1>
          <p>查找产品使用指南、部署说明与常见问题解答（当前站点公开帮助资料）。</p>
        </div>

        <KbSearchBox
          ref="searchBoxRef"
          :initial-query="queryParam"
          :initial-product-id="productIdParam"
          :products="products"
          action="/help"
          :error="state.inputError"
          @reset="onReset"
          @search="() => {}"
        />

        <KbResultList
          :items="effectiveItems"
          :query="(state.items.length || state.kind === 'results' ? (typeof route.query.query === 'string' ? route.query.query.trim() : '') : queryParam.trim())"
          :mode="resultMode"
          :loading="false"
          :loading-more="loadingMore"
          :has-more="effectiveHasMore"
          :next-cursor="effectiveNextCursor"
          :next-page-href="nextPageHref"
          :error-title="state.errorView?.title || '搜索暂时不可用'"
          :error-hint="state.errorView?.hint || '请稍后重试'"
          base-path="/help"
          @load-more="loadMore"
          @retry="onRetry"
          @reset="onReset"
          @open="onOpenItem"
        />

        <p v-if="loadMoreError" class="kb-load-more-error" role="alert" data-test="kb-load-more-error">
          {{ loadMoreError }}
          <button type="button" class="kb-inline-btn" @click="loadMore">重试加载</button>
        </p>

        <section class="kb-help-tips" aria-label="获取更多帮助">
          <h2>没有找到答案？</h2>
          <p>可返回官网产品页了解功能详情，或联系在线客服获取人工支持。已购买服务的客户可登录客户帮助中心查看专属资料。</p>
          <div class="kb-tips-links">
            <a :href="aiAssistantHref" data-test="help-ai-tips-link">官网智能咨询（AI）</a>
            <a href="/contact">联系官网客服</a>
            <a :href="portalHref">登录客户帮助中心</a>
          </div>
        </section>
      </template>
    </main>

    <footer class="kb-public-footer">
      <div class="kb-container">
        <span>© {{ siteName }}</span>
        <span class="kb-footer-note">公开帮助内容由服务端按核准域名与发布状态实时核验</span>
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
  border-bottom: 1px solid rgba(255, 255, 255, 0.1);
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
  overflow-wrap: anywhere;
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
.kb-public-nav a:hover,
.kb-brand:hover {
  color: #54e3ed;
}
.kb-main {
  flex: 1;
  padding-top: 28px;
  padding-bottom: calc(40px + env(safe-area-inset-bottom, 0px));
  display: grid;
  gap: 22px;
}
.kb-hero h1 {
  font-size: 30px;
  margin-bottom: 8px;
  color: var(--ink-dark, #17253d);
}
.kb-hero p {
  margin: 0;
  color: var(--ink-muted, #52617a);
  font-size: 15px;
}
.kb-status-panel {
  background: #fff;
  border: 1px solid var(--line, #dce3ed);
  border-radius: 12px;
  padding: 40px 24px;
  text-align: center;
}
.kb-code-line {
  font-size: 13px;
  color: var(--ink-muted, #52617a);
}
.kb-btn-primary {
  min-height: 44px;
  padding: 10px 22px;
  border-radius: 6px;
  background: var(--brand-blue, #1553c7);
  color: #fff;
  border: none;
  font-size: 15px;
  cursor: pointer;
}
.kb-help-tips {
  background: #fff;
  border: 1px solid var(--line, #dce3ed);
  border-radius: 12px;
  padding: 20px 24px;
}
.kb-help-tips h2 {
  font-size: 18px;
}
.kb-help-tips p {
  color: var(--ink-muted, #52617a);
}
.kb-tips-links {
  display: flex;
  gap: 24px;
  flex-wrap: wrap;
}
.kb-tips-links a {
  color: var(--brand-blue, #1553c7);
  min-height: 44px;
  display: inline-flex;
  align-items: center;
}
.kb-load-more-error {
  color: var(--state-danger-fg, #a32032);
  font-size: 14px;
  margin: -8px 0 0;
}
.kb-inline-btn {
  background: none;
  border: none;
  color: var(--brand-blue, #1553c7);
  text-decoration: underline;
  min-height: 36px;
  cursor: pointer;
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
  gap: 10px;
}
@media (max-width: 640px) {
  .kb-container {
    padding: 0 14px;
  }
  .kb-hero h1 {
    font-size: 24px;
  }
}
</style>
