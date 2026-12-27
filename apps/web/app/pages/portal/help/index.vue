<script setup lang="ts">
// UI-11-07 客户帮助中心首页（API-11-015 检索；SSR 仅出无私有数据壳；私有数据仅在客户端核验会话后加载）
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import {
  describeKbError,
  normalizeKbSearchItems,
  normalizeKbSearchQuery,
  requestKbJson,
  type KbErrorView,
  type KbSearchItem,
} from '#shared/utils/knowledge'
import KbSearchBox from '../../../components/knowledge/KbSearchBox.vue'
import KbResultList from '../../../components/knowledge/KbResultList.vue'
import KbPortalContextBar from '../../../components/knowledge/KbPortalContextBar.vue'

definePageMeta({ middleware: 'portal-guard' })
useHead({
  title: '客户帮助中心',
  meta: [
    { name: 'robots', content: 'noindex,nofollow' },
    { name: 'referrer', content: 'no-referrer' },
  ],
})

const route = useRoute()
const router = useRouter()

const ctx = useKbPortalContext()

const aiAssistantHref = computed(() => {
  const ch = typeof route.query.channel === 'string' ? route.query.channel.trim() : ''
  return ch && /^[0-9a-f-]{36}$/i.test(ch) ? `/portal/ai-assistant?channel=${encodeURIComponent(ch)}` : '/portal/ai-assistant'
})

const queryInput = ref('')
const productInput = ref('')
const activeQuery = ref('')
const items = ref<KbSearchItem[]>([])
const hasMore = ref(false)
const nextCursor = ref<string | null>(null)
const resultMode = ref<'idle' | 'results' | 'empty' | 'error'>('idle')
const loading = ref(false)
const loadingMore = ref(false)
const errorView = ref<KbErrorView | null>(null)
const inputError = ref<string | null>(null)
const contextNotice = ref('')

const searchBoxRef = ref<InstanceType<typeof KbSearchBox> | null>(null)
let searchSeq = 0
let localAbort: AbortController | null = null

function clearPrivate() {
  searchSeq += 1
  if (localAbort) localAbort.abort()
  localAbort = null
  items.value = []
  hasMore.value = false
  nextCursor.value = null
  resultMode.value = 'idle'
  loading.value = false
  loadingMore.value = false
  errorView.value = null
  inputError.value = null
  queryInput.value = ''
  productInput.value = ''
  activeQuery.value = ''
}

watch(
  () => ctx.contextEpoch.value,
  () => {
    clearPrivate()
    if (ctx.switching.value) contextNotice.value = '正在切换企业上下文，原企业检索结果与筛选已清空…'
  },
  { flush: 'sync' },
)

async function runSearch(reset = true) {
  if (!ctx.ready.value || ctx.switching.value) return
  const norm = normalizeKbSearchQuery(
    { query: queryInput.value, ...(productInput.value ? { product_id: productInput.value } : {}) },
    { portal: true },
  )
  if (!norm.ok) {
    inputError.value = norm.message
    errorView.value = null
    resultMode.value = 'idle'
    items.value = []
    await new Promise((r) => setTimeout(r, 0))
    searchBoxRef.value?.focusInput()
    return
  }
  if (!norm.hasCriteria) {
    clearPrivate()
    return
  }

  if (reset) {
    localAbort?.abort()
    localAbort = new AbortController()
    items.value = []
    hasMore.value = false
    nextCursor.value = null
    loading.value = true
    resultMode.value = 'idle'
  } else {
    loadingMore.value = true
  }
  inputError.value = null
  errorView.value = null
  contextNotice.value = ''
  activeQuery.value = norm.rawQuery.trim()

  const reqEpoch = ctx.contextEpoch.value
  const reqCustomer = ctx.customerId.value
  const signal = reset ? localAbort?.signal : ctx.getSignal()
  const mySeq = ++searchSeq
  const params = new URLSearchParams(norm.query)
  if (!reset && nextCursor.value) params.set('cursor', nextCursor.value)

  const r = await requestKbJson(`/api/kb/portal/search?${params.toString()}`, { signal }, undefined).catch((err: unknown) => {
    if (err instanceof Error && err.name === 'AbortError') return null
    return { status: 503, body: { code: 'NETWORK_ERROR', message: '网络连接异常，请稍后重试' } as Record<string, unknown>, retryAfter: null }
  })

  if (!ctx.isCurrent(reqEpoch, reqCustomer, signal) || mySeq !== searchSeq || !r) {
    return
  }

  loading.value = false
  loadingMore.value = false

  if (r.status === 200 && r.body) {
    const data = (r.body.data || {}) as { items?: unknown }
    const page = (r.body.page || {}) as { has_more?: boolean; next_cursor?: string | null }
    const incoming = normalizeKbSearchItems(data.items)
    if (reset) {
      items.value = incoming
    } else {
      const seen = new Set(items.value.map((i) => i.revision_id))
      items.value = [...items.value, ...incoming.filter((i) => !seen.has(i.revision_id))]
    }
    hasMore.value = page.has_more === true
    nextCursor.value = typeof page.next_cursor === 'string' && page.next_cursor ? page.next_cursor : null
    resultMode.value = items.value.length ? 'results' : 'empty'
    return
  }

  const code = typeof r.body?.code === 'string' ? r.body.code : ''
  const view = describeKbError(
    { status: r.status, code, message: String(r.body?.message || ''), errors: r.body?.errors },
    { api: '015', portal: true },
  )
  if (view.kind === 'login-required') {
    clearPrivate()
    await navigateTo({ path: '/portal/login', query: { return_path: route.fullPath || '/portal/help' } })
    return
  }
  if (view.kind === 'empty-input' || view.kind === 'validation') {
    inputError.value = view.hint
    items.value = []
    resultMode.value = 'idle'
    await new Promise((res) => setTimeout(res, 0))
    searchBoxRef.value?.focusInput()
    return
  }
  errorView.value = view
  resultMode.value = 'error'
}

function onSearch(payload: { query: string; product_id: string }) {
  queryInput.value = payload.query
  productInput.value = payload.product_id
  const q: Record<string, string> = { query: payload.query.trim() }
  if (payload.product_id) q.product_id = payload.product_id
  void router.replace({ path: '/portal/help', query: q })
  void runSearch(true)
}

function onReset() {
  clearPrivate()
  contextNotice.value = ''
  void router.replace('/portal/help')
}

function onRetry() {
  void runSearch(true)
}

function onRetryContexts() {
  contextNotice.value = ''
  void ctx.refreshContextsAndCsrf()
}

async function onSwitch(memberId: string) {
  const res = await ctx.switchEnterprise(memberId)
  if (res.ok) {
    contextNotice.value = `已切换到「${res.company}」，旧企业检索结果、筛选与游标已清空，请在新企业下重新检索。`
    void router.replace('/portal/help')
  } else {
    contextNotice.value = `企业切换未完成：${res.message}。已按服务端确认的原企业上下文重置页面。`
  }
}

let onPageShow: ((e: PageTransitionEvent) => void) | null = null

onMounted(async () => {
  onPageShow = (e: PageTransitionEvent) => {
    if (!e.persisted) return
    void ctx.verifyIdentityOnResume().then((changed) => {
      if (changed) {
        clearPrivate()
        contextNotice.value = '检测到当前登录企业或成员上下文已变化，已清空原企业缓存数据，请重新检索。'
      }
    })
  }
  window.addEventListener('pageshow', onPageShow)

  const ok = await ctx.refreshContextsAndCsrf()
  if (!ok) return
  const q = typeof route.query.query === 'string' ? route.query.query : ''
  if (q.trim()) {
    queryInput.value = q
    await runSearch(true)
  }
})

onBeforeUnmount(() => {
  if (localAbort) localAbort.abort()
  if (onPageShow) window.removeEventListener('pageshow', onPageShow)
})
</script>

<template>
  <div class="kb-portal-page" data-ui-code="UI-11-07">
    <header class="kb-portal-topbar">
      <div class="kb-portal-container kb-topbar-inner">
        <a href="/portal" class="kb-portal-brand">客户中心 · 帮助中心</a>
        <nav class="kb-portal-nav" aria-label="客户中心导航">
          <a href="/portal">客户工作台</a>
          <a href="/portal/ai-assistant" data-test="portal-help-ai-nav">智能服务</a>
          <a href="/portal/tickets">我的工单</a>
          <a href="/portal/tickets/new">提交工单</a>
        </nav>
      </div>
    </header>

    <main class="kb-portal-container kb-portal-main">
      <KbPortalContextBar
        :company="ctx.company.value"
        :site-label="ctx.siteLabel.value"
        :customer-id="ctx.customerId.value"
        :member-id="ctx.memberId.value"
        :switching="ctx.switching.value"
        :contexts="ctx.contexts.value"
        :open="ctx.switcherOpen.value"
        :error="ctx.contextError.value || ctx.contextsError.value"
        @open-switcher="ctx.switcherOpen.value = true"
        @close-switcher="ctx.switcherOpen.value = false"
        @switch="onSwitch"
        @retry-contexts="onRetryContexts"
      />

      <div class="kb-portal-title-row">
        <div>
          <h1>客户帮助中心</h1>
          <p>按当前企业与站点授权检索可查看的帮助资料，跨企业资料不会互相泄露。</p>
        </div>
        <a :href="aiAssistantHref" class="kb-btn-outline kb-ai-entry" data-test="portal-help-ai-entry">客户智能服务与转工单</a>
      </div>

      <div v-if="ctx.contextsError.value && !ctx.contexts.value.length" class="kb-context-retry" role="alert">
        <p>{{ ctx.contextsError.value }}</p>
        <button type="button" class="kb-btn-outline" @click="onRetryContexts">重新加载企业上下文</button>
      </div>

      <template v-else>
        <KbSearchBox
          ref="searchBoxRef"
          portal
          :initial-query="queryInput"
          :initial-product-id="productInput"
          :products="[]"
          :loading="loading"
          :error="inputError"
          placeholder="输入关键词检索当前企业可查看资料（1~120 字）"
          @search="onSearch"
          @reset="onReset"
        />

        <KbResultList
          portal
          base-path="/portal/help"
          :items="items"
          :query="activeQuery"
          :mode="resultMode"
          :loading="loading"
          :loading-more="loadingMore"
          :has-more="hasMore"
          :next-cursor="nextCursor"
          :error-title="errorView?.title || '检索暂时不可用'"
          :error-hint="errorView?.hint || '请稍后重试'"
          :context-notice="contextNotice"
          @load-more="runSearch(false)"
          @retry="onRetry"
          @reset="onReset"
        />
      </template>
    </main>
  </div>
</template>

<style scoped>
.kb-portal-page {
  min-height: 100vh;
  background: var(--page-bg, #f3f6fb);
  display: flex;
  flex-direction: column;
}
.kb-portal-topbar {
  background: #08162f;
  color: #f5faff;
}
.kb-portal-container {
  width: 100%;
  max-width: 1120px;
  margin: 0 auto;
  padding: 0 20px;
}
.kb-topbar-inner {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
  flex-wrap: wrap;
  min-height: 64px;
}
.kb-portal-brand {
  color: #f5faff;
  font-size: 18px;
  font-weight: 600;
  text-decoration: none;
  min-height: 44px;
  display: inline-flex;
  align-items: center;
}
.kb-portal-nav {
  display: flex;
  gap: 18px;
  flex-wrap: wrap;
}
.kb-portal-nav a {
  color: #d7e4f7;
  text-decoration: none;
  font-size: 14px;
  min-height: 44px;
  display: inline-flex;
  align-items: center;
}
.kb-portal-main {
  flex: 1;
  padding-top: 22px;
  padding-bottom: calc(40px + env(safe-area-inset-bottom, 0px));
  display: grid;
  gap: 18px;
}
.kb-portal-title-row {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 12px;
  flex-wrap: wrap;
}
.kb-ai-entry {
  text-decoration: none;
  display: inline-flex;
  align-items: center;
}
.kb-portal-title-row h1 {
  font-size: 26px;
  margin: 0 0 6px;
}
.kb-portal-title-row p {
  margin: 0;
  color: var(--ink-muted, #52617a);
  font-size: 14px;
}
.kb-context-retry {
  background: #fff;
  border: 1px solid #f0b4bc;
  border-radius: 12px;
  padding: 20px;
  color: var(--state-danger-fg, #a32032);
}
.kb-btn-outline {
  min-height: 44px;
  padding: 8px 16px;
  border-radius: 6px;
  background: #fff;
  color: var(--brand-blue, #1553c7);
  border: 1px solid var(--brand-blue, #1553c7);
  cursor: pointer;
}
@media (max-width: 640px) {
  .kb-portal-container {
    padding: 0 14px;
  }
}
</style>
