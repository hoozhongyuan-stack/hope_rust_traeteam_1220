<script setup lang="ts">
// UI-11-07 客户正文阅读页（API-11-016 阅读 + 017 反馈；SSR 仅壳；跨企业深链由后端 016 判定 11_016_KB_UNAVAILABLE）
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import {
  describeKbError,
  isKbUuid,
  normalizeKbAttachments,
  requestKbJson,
  type KbErrorView,
  type KbReaderData,
} from '#shared/utils/knowledge'
import KbPortalContextBar from '../../../../components/knowledge/KbPortalContextBar.vue'
import KbReaderCard from '../../../../components/knowledge/KbReaderCard.vue'

definePageMeta({ middleware: 'portal-guard' })
useHead({
  title: '帮助正文 - 客户中心',
  meta: [
    { name: 'robots', content: 'noindex,nofollow' },
    { name: 'referrer', content: 'no-referrer' },
  ],
})

const route = useRoute()
const router = useRouter()

const ctx = useKbPortalContext()

const reader = ref<KbReaderData | null>(null)
const loadingState = ref(false)
const errorView = ref<KbErrorView | null>(null)
const networkFailed = ref(false)
const contextNotice = ref('')
const readerContextEpoch = ref(0)
let detailSeq = 0

const routeId = computed(() => String(route.params.id || ''))

function clearPrivateView() {
  detailSeq += 1
  reader.value = null
  errorView.value = null
  networkFailed.value = false
  loadingState.value = false
}

watch(
  () => ctx.contextEpoch.value,
  () => {
    clearPrivateView()
    contextNotice.value = ctx.switching.value ? '正在切换企业上下文，原企业正文与附件已清空…' : contextNotice.value
  },
  { flush: 'sync' },
)

watch(
  () => route.params.id,
  (next, prev) => {
    if (!import.meta.client || String(next || '') === String(prev || '')) return
    clearPrivateView()
    contextNotice.value = ''
    if (ctx.ready.value && !ctx.switching.value) void loadReader(String(next || ''))
  },
  { flush: 'sync' },
)

function parsePortalReader(data: Record<string, unknown>, fallbackId: string): KbReaderData {
  return {
    title: typeof data.title === 'string' ? data.title : '',
    body: typeof data.body === 'string' ? data.body : '',
    attachments: normalizeKbAttachments(data.attachments),
    usage_id: typeof data.usage_id === 'string' && data.usage_id ? data.usage_id : null,
    revision_id: typeof data.revision_id === 'string' && data.revision_id ? data.revision_id : fallbackId,
  }
}

async function fetchReaderInternal(revisionId: string, reqEpoch: number, reqCustomer: string | null, signal?: AbortSignal): Promise<{ outcome: 'ok'; reader: KbReaderData } | { outcome: 'revoked' } | { outcome: 'failed'; view: KbErrorView } | { outcome: 'discard' }> {
  if (!isKbUuid(revisionId)) {
    return { outcome: 'revoked' }
  }
  let r: Awaited<ReturnType<typeof requestKbJson>> | null = null
  try {
    r = await requestKbJson(`/api/kb/portal/revisions/${encodeURIComponent(revisionId)}`, { signal }, undefined)
  } catch (err) {
    if (err instanceof Error && err.name === 'AbortError') return { outcome: 'discard' }
    r = { status: 503, body: { code: 'NETWORK_ERROR', message: '网络连接异常，请稍后重试' }, retryAfter: null }
  }
  if (!ctx.isCurrent(reqEpoch, reqCustomer, signal) || String(route.params.id || '') !== revisionId) {
    return { outcome: 'discard' }
  }
  if (r.status === 200 && r.body?.data && typeof r.body.data === 'object') {
    return { outcome: 'ok', reader: parsePortalReader(r.body.data as Record<string, unknown>, revisionId) }
  }
  const code = typeof r.body?.code === 'string' ? r.body.code : ''
  const view = describeKbError({ status: r.status, code, message: String(r.body?.message || '') }, { api: '016', portal: true })
  if (view.kind === 'login-required') {
    clearPrivateView()
    await navigateTo({ path: '/portal/login', query: { return_path: route.fullPath || '/portal/help' } })
    return { outcome: 'discard' }
  }
  if (view.clearReader) return { outcome: 'revoked' }
  return { outcome: 'failed', view }
}

async function loadReader(revisionId: string) {
  const reqEpoch = ctx.contextEpoch.value
  const reqCustomer = ctx.customerId.value
  const mySeq = ++detailSeq
  clearPrivateView()
  const seqAfterClear = ++detailSeq
  void mySeq
  loadingState.value = true
  contextNotice.value = ''
  const res = await fetchReaderInternal(revisionId, reqEpoch, reqCustomer, ctx.getSignal())
  if (seqAfterClear !== detailSeq || ctx.switching.value) return
  loadingState.value = false
  if (res.outcome === 'ok') {
    reader.value = res.reader
    readerContextEpoch.value = reqEpoch
    return
  }
  if (res.outcome === 'revoked') {
    errorView.value = describeKbError({ status: 422, code: '11_016_KB_UNAVAILABLE' }, { api: '016', portal: true })
    return
  }
  if (res.outcome === 'failed') {
    errorView.value = res.view
    networkFailed.value = true
  }
}

async function reloadReaderForCard(): Promise<KbReaderData | null> {
  const reqEpoch = ctx.contextEpoch.value
  const reqCustomer = ctx.customerId.value
  const res = await fetchReaderInternal(routeId.value, reqEpoch, reqCustomer, ctx.getSignal())
  if (res.outcome === 'ok') {
    readerContextEpoch.value = reqEpoch
    return res.reader
  }
  if (res.outcome === 'revoked') return null
  if (res.outcome === 'failed') throw new Error(res.view.hint || '刷新正文失败')
  throw new Error('上下文已变化，请重新阅读')
}

function onReaderUpdated(fresh: KbReaderData) {
  if (ctx.contextEpoch.value === readerContextEpoch.value) reader.value = fresh
}

function onReaderRevoked() {
  reader.value = null
  errorView.value = describeKbError({ status: 422, code: '11_016_KB_UNAVAILABLE' }, { api: '016', portal: true })
  networkFailed.value = false
}

function goBackList() {
  void router.push('/portal/help')
}

async function onSwitch(memberId: string) {
  const res = await ctx.switchEnterprise(memberId)
  if (res.ok) {
    // 强制要求：切换后不在新企业自动重放旧企业 revision_id 深链内容
    contextNotice.value = `企业上下文已切换到「${res.company}」，旧企业正文、附件与反馈草稿已清空，不会在新企业下自动重放原深链内容。请前往新企业帮助中心重新检索。`
  } else {
    contextNotice.value = `企业切换未完成：${res.message}。原企业正文已清空，请重新检索或手动重新加载。`
  }
}

function onRetryContexts() {
  void ctx.refreshContextsAndCsrf()
}

let onPageShow: ((e: PageTransitionEvent) => void) | null = null

onMounted(async () => {
  onPageShow = (e: PageTransitionEvent) => {
    if (!e.persisted) return
    void ctx.verifyIdentityOnResume().then((changed) => {
      if (changed) {
        clearPrivateView()
        contextNotice.value = '检测到当前登录企业或成员上下文已变化，原企业正文已清空。请重新检索或手动确认加载。'
      } else if (ctx.ready.value && !contextNotice.value) {
        void loadReader(routeId.value)
      }
    })
  }
  window.addEventListener('pageshow', onPageShow)

  const ok = await ctx.refreshContextsAndCsrf()
  if (!ok) return
  await loadReader(routeId.value)
})

onBeforeUnmount(() => {
  if (onPageShow) window.removeEventListener('pageshow', onPageShow)
})

const combinedLoading = computed(() => !ctx.ready.value || loadingState.value || ctx.switching.value)
</script>

<template>
  <div class="kb-portal-page" data-ui-code="UI-11-07">
    <header class="kb-portal-topbar">
      <div class="kb-portal-container kb-topbar-inner">
        <a href="/portal" class="kb-portal-brand">客户中心 · 帮助中心</a>
        <nav class="kb-portal-nav" aria-label="客户中心导航">
          <a href="/portal/help">帮助中心首页</a>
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

      <p v-if="ctx.contextsError.value && !ctx.contexts.value.length" class="kb-context-retry" role="alert">
        {{ ctx.contextsError.value }}
        <button type="button" class="kb-btn-outline" @click="onRetryContexts">重试</button>
      </p>

      <div v-if="networkFailed && !combinedLoading && !contextNotice" class="kb-network-bar" role="alert" data-test="kb-portal-detail-error">
        <span>正文加载失败，未展示缓存正文。</span>
        <button type="button" class="kb-btn-outline" data-test="kb-portal-detail-retry" @click="loadReader(routeId)">重新加载</button>
      </div>

      <KbReaderCard
        mode="portal"
        :revision-id="routeId"
        :reader="reader"
        :loading="combinedLoading"
        :error-view="contextNotice ? null : errorView"
        :context-notice="contextNotice"
        :csrf-token="ctx.csrfToken.value"
        :context-epoch="ctx.contextEpoch.value"
        :reader-context-epoch="readerContextEpoch"
        :ensure-csrf="ctx.ensureCsrf"
        :reload-reader="reloadReaderForCard"
        @back="goBackList"
        @reader-updated="onReaderUpdated"
        @reader-revoked="onReaderRevoked"
      />

      <div v-if="contextNotice && !ctx.switching.value" class="kb-manual-actions">
        <a href="/portal/help" class="kb-btn-primary">前往新企业帮助中心搜索</a>
        <button type="button" class="kb-btn-outline" data-test="kb-manual-reload-deeplink" @click="loadReader(routeId)">
          按当前企业手动重试此链接
        </button>
      </div>
    </main>
  </div>
</template>

<style scoped>
.kb-portal-page {
  min-height: 100vh;
  background: var(--page-bg, #f3f6fb);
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
  padding-top: 22px;
  padding-bottom: calc(40px + env(safe-area-inset-bottom, 0px));
  display: grid;
  gap: 16px;
}
.kb-context-retry {
  background: #fff;
  padding: 14px;
  border-radius: 8px;
  color: var(--state-danger-fg, #a32032);
}
.kb-network-bar {
  background: #ffecef;
  color: #a32032;
  border-radius: 8px;
  padding: 12px 16px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 10px;
}
.kb-btn-outline,
.kb-btn-primary {
  min-height: 44px;
  padding: 8px 18px;
  border-radius: 6px;
  font-size: 15px;
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  text-decoration: none;
}
.kb-btn-outline {
  background: #fff;
  color: var(--brand-blue, #1553c7);
  border: 1px solid var(--brand-blue, #1553c7);
}
.kb-btn-primary {
  background: var(--brand-blue, #1553c7);
  color: #fff;
  border: 1px solid var(--brand-blue, #1553c7);
}
.kb-manual-actions {
  display: flex;
  gap: 14px;
  flex-wrap: wrap;
}
@media (max-width: 640px) {
  .kb-portal-container {
    padding: 0 14px;
  }
}
</style>
