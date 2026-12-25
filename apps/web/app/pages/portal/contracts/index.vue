<script setup lang="ts">
// UI-03-07 我的合同（客户中心只读列表）：API-03-008，按当前站点/企业/有效成员/逐单披露由后端裁剪；no-store
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import {
  PORTAL_NO_CACHE_NOTE,
  PORTAL_TBD40_NOTE,
  buildPortalQuery,
  normalizePortalList,
  portalErrorCopy,
  shouldClearPortalState,
  type PortalContractItem,
  type PortalCtx,
  type PortalErrorCopy,
} from '#shared/utils/contract-portal'

definePageMeta({ middleware: 'portal-guard', name: 'portal-contracts' })
useHead({ title: '我的合同', meta: [{ name: 'robots', content: 'noindex, nofollow, noarchive' }] })

interface ApiResult {
  status: number
  body: Record<string, unknown>
}

const ssrHeaders = import.meta.server ? useRequestHeaders(['cookie']) : undefined

async function rawFetch(path: string, query?: Record<string, string | number | undefined>): Promise<ApiResult> {
  const res = await $fetch.raw(path, { query, headers: ssrHeaders, ignoreResponseError: true, cache: 'no-store' })
  const body = res._data && typeof res._data === 'object' && !Array.isArray(res._data) ? (res._data as Record<string, unknown>) : {}
  return { status: res.status, body }
}

const items = ref<PortalContractItem[]>([])
const keyword = ref('')
const appliedKeyword = ref('')
const nextCursor = ref<string | null>(null)
const hasMore = ref(false)
const loading = ref(false)
const loaded = ref(false)
const error = ref<PortalErrorCopy | null>(null)
const ctx = ref<PortalCtx | null>(null)
const ctxEpoch = ref(0)

const hasKeyword = computed(() => appliedKeyword.value.trim().length > 0)
const errorCopy = computed(() => error.value)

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
  items.value = []
  keyword.value = ''
  appliedKeyword.value = ''
  nextCursor.value = null
  hasMore.value = false
  error.value = null
  ctxEpoch.value += 1
}

/** 每次请求前核对当前企业/站点上下文：变化即清空列表、关键词、游标与错误，避免旧企业数据残留。 */
async function ensureContext(): Promise<boolean> {
  const fresh = await readSession()
  if (!fresh) {
    clearState()
    error.value = portalErrorCopy(401, 'PORTAL_LOGIN_REQUIRED')
    return false
  }
  if (shouldClearPortalState(ctx.value, fresh)) {
    clearState()
    ctx.value = fresh
    return true // 已清空
  }
  ctx.value = fresh
  return false
}

async function loadPage(mode: 'search' | 'more'): Promise<void> {
  if (loading.value) return
  loading.value = true
  error.value = null
  try {
    const cleared = await ensureContext()
    if (error.value) return
    if (cleared && mode === 'more') {
      // 上下文已变化：丢弃旧游标与筛选，按新上下文重新取首屏
      await fetchList('search')
      return
    }
    await fetchList(cleared ? 'search' : mode)
  } finally {
    loading.value = false
  }
}

async function fetchList(mode: 'search' | 'more'): Promise<void> {
  if (mode === 'search') {
    appliedKeyword.value = keyword.value
    nextCursor.value = null
    hasMore.value = false
  }
  const query = buildPortalQuery(appliedKeyword.value, mode === 'more' ? nextCursor.value : null, 20)
  const res = await rawFetch('/api/portal/contracts', query)
  if (res.status !== 200) {
    const copy = portalErrorCopy(res.status, String(res.body.code || ''), String(res.body.message || ''))
    if (res.status === 400 && String(res.body.code || '').endsWith('_CURSOR')) {
      nextCursor.value = null
      hasMore.value = false
      error.value = copy
      return
    }
    error.value = copy
    if (mode === 'search') {
      items.value = []
      hasMore.value = false
      nextCursor.value = null
    }
    return
  }
  const page = (res.body.page || {}) as Record<string, unknown>
  const pageItems = normalizePortalList(res.body.data)
  if (mode === 'more') items.value = [...items.value, ...pageItems]
  else items.value = pageItems
  const next = typeof page.next_cursor === 'string' && page.next_cursor ? page.next_cursor : null
  nextCursor.value = next
  hasMore.value = page.has_more === true && Boolean(next)
  loaded.value = true
  if (mode === 'search') error.value = null
}

async function search(): Promise<void> {
  await loadPage('search')
}

async function loadMore(): Promise<void> {
  if (!hasMore.value || !nextCursor.value || loading.value) return
  await loadPage('more')
}

async function clearKeyword(): Promise<void> {
  keyword.value = ''
  appliedKeyword.value = ''
  await loadPage('search')
}

function openContract(id: string): void {
  void navigateTo(`/portal/contracts/${id}`)
}

async function onWindowFocus(): Promise<void> {
  if (loading.value || !loaded.value) return
  const fresh = await readSession()
  if (!fresh) return
  if (shouldClearPortalState(ctx.value, fresh)) {
    clearState()
    ctx.value = fresh
    await search()
  }
}

const userRole = computed(() => (ctx.value?.siteId ? `站点 ${ctx.value.siteId.slice(0, 8)}…` : '未绑定站点'))

onMounted(() => {
  window.addEventListener('focus', onWindowFocus)
})

onBeforeUnmount(() => {
  window.removeEventListener('focus', onWindowFocus)
})

// 首屏 SSR 读取（守卫已校验客户会话；no-store）：返回值在服务端与客户端水合阶段同样应用，避免 refs 仅服务端有值造成水合不一致
const { data: initial } = await useAsyncData('portal-contracts-ssr', async () => {
  const fresh = await readSession()
  if (!fresh) {
    return { ctx: null, items: [] as PortalContractItem[], hasMore: false, nextCursor: null as string | null, error: portalErrorCopy(401, 'PORTAL_LOGIN_REQUIRED') }
  }
  const res = await rawFetch('/api/portal/contracts', buildPortalQuery('', null, 20))
  if (res.status !== 200) {
    return {
      ctx: fresh,
      items: [] as PortalContractItem[],
      hasMore: false,
      nextCursor: null as string | null,
      error: portalErrorCopy(res.status, String(res.body.code || ''), String(res.body.message || '')),
    }
  }
  const page = (res.body.page || {}) as Record<string, unknown>
  const next = typeof page.next_cursor === 'string' && page.next_cursor ? page.next_cursor : null
  return {
    ctx: fresh,
    items: normalizePortalList(res.body.data),
    hasMore: page.has_more === true && Boolean(next),
    nextCursor: next,
    error: null,
  }
})
ctx.value = initial.value?.ctx ?? null
items.value = initial.value?.items ?? []
hasMore.value = initial.value?.hasMore ?? false
nextCursor.value = initial.value?.nextCursor ?? null
error.value = initial.value?.error ?? null
loaded.value = true
</script>

<template>
  <div>
    <header class="site-header dark-zone">
      <div class="container header-inner">
        <a href="/" class="brand">客户服务中心</a>
        <a href="/portal" class="btn btn-outline-light btn-sm">客户中心首页</a>
      </div>
    </header>
    <main id="main-content" class="container portal-placeholder-wrap" :data-ctx-epoch="ctxEpoch" data-test="portal-contracts-page">
      <div class="form-card" style="max-width: 920px; margin: 0 auto">
        <span class="status-pill status-processing">合同管理 · 只读查阅</span>
        <h1 style="margin-top: 14px; font-size: 26px">我的合同（UI-03-07）</h1>
        <p style="color: #52617a; font-size: 13px; line-height: 22px">
          仅展示当前站点与当前企业成员已获逐单开放的正式合同版本（API-03-008/009/010）；切换企业或站点后将清空列表、关键词、游标与附件状态。
          <span class="mono">{{ ctx ? userRole : '' }}</span>
        </p>

        <div class="portal-contract-search">
          <input
            v-model="keyword"
            type="search"
            maxlength="100"
            placeholder="按合同编号或标题搜索（不超过 100 字）"
            data-test="portal-contract-keyword"
            aria-label="合同关键词"
            @keyup.enter="search"
          />
          <button type="button" class="btn btn-primary btn-sm" :disabled="loading" data-test="portal-contract-search" @click="search">
            {{ loading ? '查询中…' : '查询' }}
          </button>
          <button v-if="hasKeyword || keyword" type="button" class="btn btn-outline btn-sm" :disabled="loading" data-test="portal-contract-clear" @click="clearKeyword">
            清空关键词
          </button>
        </div>

        <div v-if="errorCopy" class="alert alert-warn" role="alert" style="margin-top: 14px" data-test="portal-contract-error">
          <strong>{{ errorCopy.title }}</strong>
          <div>{{ errorCopy.detail }}</div>
        </div>

        <div v-if="items.length" class="portal-contract-list" data-test="portal-contract-list">
          <button
            v-for="item in items"
            :key="item.id"
            type="button"
            class="portal-contract-card"
            data-test="portal-contract-item"
            :data-contract-id="item.id"
            @click="openContract(item.id)"
          >
            <span class="portal-contract-card-title">{{ item.title }}</span>
            <span class="portal-contract-card-no mono">{{ item.contract_no }}</span>
            <span class="portal-contract-card-arrow" aria-hidden="true">查看摘要 →</span>
          </button>
        </div>

        <div v-else-if="loaded && !loading && !errorCopy" class="portal-contract-empty" data-test="portal-contract-empty">
          <template v-if="hasKeyword">
            <p>未找到匹配合同</p>
            <button type="button" class="btn btn-outline btn-sm" data-test="portal-contract-empty-clear" @click="clearKeyword">清空关键词</button>
          </template>
          <p v-else>暂无已开放的合同，如需查阅请联系销售或企业管理员开通合同资料开放。</p>
        </div>

        <div v-if="hasMore" style="margin-top: 14px; text-align: center">
          <button type="button" class="btn btn-outline btn-sm" :disabled="loading" data-test="portal-contract-more" @click="loadMore">
            {{ loading ? '加载中…' : '加载更多' }}
          </button>
        </div>

        <div class="alert alert-info" style="margin-top: 16px" data-test="portal-contract-tbd40-note">
          {{ PORTAL_TBD40_NOTE }}
        </div>
        <p class="muted" style="font-size: 12px; color: #52617a">{{ PORTAL_NO_CACHE_NOTE }}</p>
      </div>
    </main>
  </div>
</template>

<style scoped>
.portal-contract-search {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
  margin-top: 16px;
}
.portal-contract-search input {
  flex: 1;
  min-width: 220px;
  font-size: 16px;
  padding: 8px 10px;
  border: 1px solid #cfd8e3;
  border-radius: 6px;
}
.portal-contract-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-top: 16px;
}
.portal-contract-card {
  display: flex;
  flex-direction: column;
  gap: 4px;
  text-align: left;
  padding: 14px;
  border: 1px solid #d6dbe3;
  border-radius: 8px;
  background: #fff;
  cursor: pointer;
  min-height: 56px;
}
.portal-contract-card:hover,
.portal-contract-card:focus-visible {
  border-color: #1f6feb;
  outline: 2px solid rgba(31, 111, 235, 0.2);
}
.portal-contract-card-title {
  font-size: 16px;
  font-weight: 600;
  color: #16233a;
  word-break: break-all;
}
.portal-contract-card-no {
  font-size: 12px;
  color: #52617a;
}
.portal-contract-card-arrow {
  font-size: 12px;
  color: #1f6feb;
}
.portal-contract-empty {
  margin-top: 18px;
  padding: 18px;
  border: 1px dashed #cfd8e3;
  border-radius: 8px;
  text-align: center;
  color: #52617a;
}
@media (max-width: 640px) {
  .portal-contract-list {
    gap: 8px;
  }
  .portal-contract-card {
    min-height: 64px;
  }
}
</style>
