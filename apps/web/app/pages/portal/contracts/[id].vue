<script setup lang="ts">
// UI-03-07 我的合同详情摘要与授权附件（只读）：API-03-009/010；scope 裁剪由后端完成；不提供在线确认按钮（TBD-40）
import { computed, ref } from 'vue'
import {
  PORTAL_DOWNLOAD_NOTE,
  PORTAL_NO_CACHE_NOTE,
  PORTAL_TBD40_NOTE,
  displayPortalAmount,
  normalizePortalDocuments,
  normalizePortalView,
  portalErrorCopy,
  type PortalContractView,
  type PortalDocumentItem,
  type PortalErrorCopy,
} from '#shared/utils/contract-portal'

definePageMeta({ middleware: 'portal-guard', name: 'portal-contract-detail' })
useHead({ title: '我的合同 · 合同摘要', meta: [{ name: 'robots', content: 'noindex, nofollow, noarchive' }] })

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

const route = useRoute()
const contractId = computed(() => String(route.params.id || ''))

const view = ref<PortalContractView | null>(null)
const documents = ref<PortalDocumentItem[]>([])
const error = ref<PortalErrorCopy | null>(null)
const docsError = ref<PortalErrorCopy | null>(null)
const loaded = ref(false)
const loading = ref(false)

const showContent = computed(() => Boolean(view.value) && !error.value?.removeContent)
const amountText = computed(() => {
  if (!view.value || view.value.amount === undefined) return '—（未在开放范围或暂无金额）'
  return displayPortalAmount(view.value.amount) ?? '—'
})

interface DetailPayload {
  view: PortalContractView | null
  documents: PortalDocumentItem[]
  error: PortalErrorCopy | null
  docsError: PortalErrorCopy | null
}

async function fetchDetail(): Promise<DetailPayload> {
  try {
    const id = contractId.value
    const vRes = await rawFetch(`/api/portal/contracts/${encodeURIComponent(id)}`)
    if (vRes.status !== 200) {
      return { view: null, documents: [], error: portalErrorCopy(vRes.status, String(vRes.body.code || ''), String(vRes.body.message || '')), docsError: null }
    }
    const normalized = normalizePortalView(vRes.body.data)
    if (!normalized) {
      return { view: null, documents: [], error: portalErrorCopy(404, '03_009_HIDDEN'), docsError: null }
    }
    const dRes = await rawFetch(`/api/portal/contracts/${encodeURIComponent(id)}/documents`, { limit: 20 })
    if (dRes.status !== 200) {
      const copy = portalErrorCopy(dRes.status, String(dRes.body.code || ''), String(dRes.body.message || ''))
      if (copy.removeContent) {
        return { view: null, documents: [], error: copy, docsError: null }
      }
      return { view: normalized, documents: [], error: null, docsError: copy }
    }
    const norm = normalizePortalDocuments(dRes.body.data, dRes.body.page)
    return { view: normalized, documents: norm.items, error: null, docsError: null }
  } catch {
    return { view: null, documents: [], error: portalErrorCopy(503, 'NETWORK_ERROR'), docsError: null }
  }
}

function applyDetail(payload: DetailPayload | null | undefined): void {
  view.value = payload?.view ?? null
  documents.value = payload?.documents ?? []
  error.value = payload?.error ?? null
  docsError.value = payload?.docsError ?? null
  loaded.value = true
}

async function load(): Promise<void> {
  loading.value = true
  try {
    applyDetail(await fetchDetail())
  } finally {
    loading.value = false
  }
}

const { data: initial } = await useAsyncData(`portal-contract-detail:${contractId.value}`, () => fetchDetail())
applyDetail(initial.value)
</script>

<template>
  <div>
    <header class="site-header dark-zone">
      <div class="container header-inner">
        <a href="/" class="brand">客户服务中心</a>
        <a href="/portal/contracts" class="btn btn-outline-light btn-sm">返回我的合同</a>
      </div>
    </header>
    <main id="main-content" class="container portal-contract-detail" data-test="portal-contract-detail-page">
      <p style="margin: 14px 0">
        <a href="/portal/contracts" class="btn btn-outline btn-sm" data-test="portal-detail-back">← 返回合同列表</a>
        <button type="button" class="btn btn-outline btn-sm" style="margin-left: 8px" :disabled="loading" data-test="portal-detail-refresh" @click="load">
          {{ loading ? '刷新中…' : '刷新最新授权状态' }}
        </button>
      </p>

      <div v-if="error" class="alert alert-warn" role="alert" data-test="portal-detail-error">
        <strong>{{ error.title }}</strong>
        <div>{{ error.detail }}</div>
      </div>

      <div v-if="showContent && view" class="form-card" data-test="portal-detail-card">
        <span class="status-pill status-processing">合同摘要（只读）</span>
        <h1 style="margin-top: 14px; font-size: 24px; word-break: break-all" data-test="portal-detail-title">{{ view.title }}</h1>
        <dl class="portal-contract-dl">
          <dt>当前披露版本</dt>
          <dd data-test="portal-detail-revision">第 {{ view.revision }} 版</dd>
          <dt>可见金额（仅 scope 允许时返回）</dt>
          <dd class="mono" data-test="portal-detail-amount">{{ amountText }}</dd>
          <dt>缓存策略</dt>
          <dd>Cache-Control: no-store（登录区与客户中心禁共享缓存）</dd>
        </dl>

        <section aria-labelledby="portal-docs-title" style="margin-top: 16px">
          <h2 id="portal-docs-title" style="font-size: 17px">授权附件 / 签署凭据清单</h2>
          <div v-if="docsError" class="alert alert-warn" role="alert" data-test="portal-docs-error">
            <strong>{{ docsError.title }}</strong>
            <div>{{ docsError.detail }}</div>
          </div>
          <ul v-else-if="documents.length" class="portal-doc-list" data-test="portal-docs">
            <li v-for="doc in documents" :key="`${doc.binding_id}:${doc.file_id}`" data-test="portal-doc-item">
              <div>
                <div class="mono" style="font-size: 12px; word-break: break-all">文件 {{ doc.file_id }}</div>
                <div class="mono" style="font-size: 12px; color: #52617a">第 {{ doc.revision }} 版 · 下载上下文 {{ doc.binding_id }}</div>
              </div>
              <button type="button" class="btn btn-outline btn-sm" disabled data-test="portal-download-disabled" :title="PORTAL_DOWNLOAD_NOTE">
                下载（未开放）
              </button>
            </li>
          </ul>
          <p v-else-if="loaded" data-test="portal-docs-empty" style="color: #52617a">暂无授权附件</p>
          <p style="font-size: 12px; color: #52617a; line-height: 20px">{{ PORTAL_DOWNLOAD_NOTE }}</p>
        </section>

        <div class="alert alert-info" style="margin-top: 16px" data-test="portal-online-confirm-note">
          {{ PORTAL_TBD40_NOTE }}
        </div>
        <p style="font-size: 12px; color: #52617a">{{ PORTAL_NO_CACHE_NOTE }}</p>
      </div>
    </main>
  </div>
</template>

<style scoped>
.portal-contract-detail {
  max-width: 820px;
  margin: 0 auto;
  padding-bottom: calc(32px + env(safe-area-inset-bottom));
}
.portal-contract-dl {
  display: grid;
  grid-template-columns: 220px 1fr;
  gap: 8px 12px;
  font-size: 14px;
  margin: 16px 0 0;
}
.portal-contract-dl dt {
  color: #52617a;
}
.portal-contract-dl dd {
  margin: 0;
}
.portal-doc-list {
  list-style: none;
  padding: 0;
  margin: 10px 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.portal-doc-list li {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 10px;
  border: 1px solid #d6dbe3;
  border-radius: 8px;
  flex-wrap: wrap;
}
@media (max-width: 640px) {
  .portal-contract-dl {
    grid-template-columns: 1fr;
    gap: 2px;
  }
  .portal-contract-dl dd {
    margin-bottom: 8px;
  }
}
</style>
