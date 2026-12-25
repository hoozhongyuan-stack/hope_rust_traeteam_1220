<script setup lang="ts">
// UI-04-09 我的项目（客户中心列表）：API-04-012，仅返回已披露授权项目；no-store；切换企业/站点清空
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import {
  PORTAL_PROJECT_NO_ACCESS_NOTE,
  PORTAL_PROJECT_NO_CACHE_NOTE,
  PORTAL_PROJECT_PRIVACY_NOTE,
  normalizePortalProjects,
  portalProjectErrorCopy,
  portalProjectStatusLabel,
  shouldClearPortalState,
  type PortalCtx,
  type PortalErrorCopy,
  type PortalProjectItem,
} from '#shared/utils/project-portal'

definePageMeta({ middleware: 'portal-guard', name: 'portal-projects' })
useHead({ title: '我的项目', meta: [{ name: 'robots', content: 'noindex, nofollow, noarchive' }] })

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

const items = ref<PortalProjectItem[]>([])
const nextCursor = ref<string | null>(null)
const hasMore = ref(false)
const loading = ref(false)
const loaded = ref(false)
const error = ref<PortalErrorCopy | null>(null)
const ctx = ref<PortalCtx | null>(null)
const ctxEpoch = ref(0)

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
  nextCursor.value = null
  hasMore.value = false
  error.value = null
  ctxEpoch.value += 1
}

async function ensureContext(): Promise<boolean> {
  const fresh = await readSession()
  if (!fresh) {
    clearState()
    error.value = portalProjectErrorCopy(401, 'PORTAL_LOGIN_REQUIRED')
    return false
  }
  if (shouldClearPortalState(ctx.value, fresh)) {
    clearState()
    ctx.value = fresh
    return true
  }
  ctx.value = fresh
  return false
}

async function fetchList(mode: 'load' | 'more'): Promise<void> {
  if (mode === 'load') {
    nextCursor.value = null
    hasMore.value = false
  }
  const res = await rawFetch('/api/portal/projects', {
    cursor: mode === 'more' ? nextCursor.value || undefined : undefined,
    limit: 20,
  })
  if (res.status !== 200) {
    const copy = portalProjectErrorCopy(res.status, String(res.body.code || ''), String(res.body.message || ''))
    if (res.status === 400 && String(res.body.code || '').endsWith('_CURSOR')) {
      nextCursor.value = null
      hasMore.value = false
    }
    error.value = copy
    if (copy.removeContent || mode === 'load') {
      items.value = []
      hasMore.value = false
      nextCursor.value = null
    }
    return
  }
  const page = (res.body.page || {}) as Record<string, unknown>
  const pageItems = normalizePortalProjects(res.body.data)
  if (pageItems.length) {
    items.value = mode === 'more' ? [...items.value, ...pageItems] : pageItems
  } else if (mode === 'load') {
    items.value = []
  }
  const next = typeof page.next_cursor === 'string' && page.next_cursor ? page.next_cursor : null
  nextCursor.value = next
  hasMore.value = page.has_more === true && Boolean(next)
  loaded.value = true
  if (mode === 'load') error.value = null
}

async function loadPage(mode: 'load' | 'more'): Promise<void> {
  if (loading.value) return
  loading.value = true
  error.value = null
  try {
    const cleared = await ensureContext()
    if (error.value) return
    if (cleared && mode === 'more') {
      await fetchList('load')
      return
    }
    await fetchList(cleared ? 'load' : mode)
  } finally {
    loading.value = false
  }
}

function openProject(id: string): void {
  void navigateTo(`/portal/projects/${id}`)
}

async function onWindowFocus(): Promise<void> {
  if (loading.value || !loaded.value) return
  const fresh = await readSession()
  if (!fresh) return
  if (shouldClearPortalState(ctx.value, fresh)) {
    clearState()
    ctx.value = fresh
    await loadPage('load')
  }
}

onMounted(() => {
  window.addEventListener('focus', onWindowFocus)
})
onBeforeUnmount(() => {
  window.removeEventListener('focus', onWindowFocus)
})

// 首屏 SSR 与服务端/客户端水合一致（no-store）
const { data: initial } = await useAsyncData('portal-projects-list-ssr', async () => {
  const fresh = await readSession()
  if (!fresh) {
    return { ctx: null, items: [] as PortalProjectItem[], hasMore: false, nextCursor: null as string | null, error: portalProjectErrorCopy(401, 'PORTAL_LOGIN_REQUIRED') }
  }
  const res = await rawFetch('/api/portal/projects', { limit: 20 })
  if (res.status !== 200) {
    return {
      ctx: fresh,
      items: [] as PortalProjectItem[],
      hasMore: false,
      nextCursor: null as string | null,
      error: portalProjectErrorCopy(res.status, String(res.body.code || ''), String(res.body.message || '')),
    }
  }
  const page = (res.body.page || {}) as Record<string, unknown>
  const next = typeof page.next_cursor === 'string' && page.next_cursor ? page.next_cursor : null
  return {
    ctx: fresh,
    items: normalizePortalProjects(res.body.data),
    hasMore: page.has_more === true && Boolean(next),
    nextCursor: next,
    error: null as PortalErrorCopy | null,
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
    <main id="main-content" class="container portal-placeholder-wrap" :data-ctx-epoch="ctxEpoch" data-test="portal-projects-page">
      <div class="form-card" style="max-width: 920px; margin: 0 auto">
        <span class="status-pill status-processing">项目交付 · 进度查看</span>
        <h1 style="margin-top: 14px; font-size: 26px">我的项目（UI-04-09）</h1>
        <p style="color: #52617a; font-size: 13px; line-height: 22px" data-test="portal-project-privacy-note">
          {{ PORTAL_PROJECT_PRIVACY_NOTE }}
        </p>

        <div v-if="errorCopy" class="alert alert-warn" role="alert" style="margin-top: 14px" data-test="portal-project-error">
          <strong>{{ errorCopy.title }}</strong>
          <div>{{ errorCopy.detail }}</div>
        </div>

        <div v-if="items.length" class="portal-project-list" data-test="portal-project-list">
          <button
            v-for="item in items"
            :key="item.id"
            type="button"
            class="portal-project-card"
            data-test="portal-project-item"
            :data-project-id="item.id"
            @click="openProject(item.id)"
          >
            <span class="portal-project-card-title" data-test="portal-project-item-name">{{ item.name }}</span>
            <span class="portal-project-card-status">{{ portalProjectStatusLabel(item.status) }}</span>
            <span class="portal-project-card-arrow" aria-hidden="true">查看进度与验收 →</span>
          </button>
        </div>

        <div v-else-if="loaded && !loading && !errorCopy" class="portal-project-empty" data-test="portal-project-empty">
          <p>暂无可查看的项目进度：可能尚未向您所在企业披露项目，或当前账号未获项目成员授权。</p>
        </div>

        <div v-if="hasMore" style="margin-top: 14px; text-align: center">
          <button type="button" class="btn btn-outline btn-sm" :disabled="loading" data-test="portal-project-more" @click="loadPage('more')">
            {{ loading ? '加载中…' : '加载更多' }}
          </button>
        </div>

        <div class="alert alert-info" style="margin-top: 16px" data-test="portal-project-no-access-note">
          {{ PORTAL_PROJECT_NO_ACCESS_NOTE }}
        </div>
        <p class="muted" style="font-size: 12px; color: #52617a">{{ PORTAL_PROJECT_NO_CACHE_NOTE }}</p>
      </div>
    </main>
  </div>
</template>

<style scoped>
.portal-project-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-top: 16px;
}
.portal-project-card {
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
.portal-project-card:hover,
.portal-project-card:focus-visible {
  border-color: #1f6feb;
  outline: 2px solid rgba(31, 111, 235, 0.2);
}
.portal-project-card-title {
  font-size: 16px;
  font-weight: 600;
  color: #16233a;
  word-break: break-all;
}
.portal-project-card-status {
  font-size: 12px;
  color: #52617a;
}
.portal-project-card-arrow {
  font-size: 12px;
  color: #1f6feb;
}
.portal-project-empty {
  margin-top: 18px;
  padding: 18px;
  border: 1px dashed #cfd8e3;
  border-radius: 8px;
  text-align: center;
  color: #52617a;
}
</style>
