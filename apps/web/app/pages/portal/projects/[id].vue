<script setup lang="ts">
// UI-04-09 我的项目（进度详情）：API-04-013，按披露 scope 只读展示里程碑、开放交付版本与待确认验收；no-store
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import {
  PORTAL_PROJECT_NO_CACHE_NOTE,
  PORTAL_PROJECT_PRIVACY_NOTE,
  isUuid,
  normalizePortalProjectView,
  normalizePortalProjects,
  portalMilestoneLabel,
  portalProjectErrorCopy,
  shouldClearPortalState,
  type PortalCtx,
  type PortalErrorCopy,
  type PortalProjectView,
} from '#shared/utils/project-portal'

definePageMeta({ middleware: 'portal-guard', name: 'portal-project-detail' })
useHead({ title: '项目进度', meta: [{ name: 'robots', content: 'noindex, nofollow, noarchive' }] })

interface ApiResult {
  status: number
  body: Record<string, unknown>
}

const route = useRoute()
const projectId = computed(() => String(route.params.id || ''))
const ssrHeaders = import.meta.server ? useRequestHeaders(['cookie']) : undefined

async function rawFetch(path: string, query?: Record<string, string | number | undefined>): Promise<ApiResult> {
  const res = await $fetch.raw(path, { query, headers: ssrHeaders, ignoreResponseError: true, cache: 'no-store' })
  const body = res._data && typeof res._data === 'object' && !Array.isArray(res._data) ? (res._data as Record<string, unknown>) : {}
  return { status: res.status, body }
}

const projectName = ref('')
const view = ref<PortalProjectView | null>(null)
const error = ref<PortalErrorCopy | null>(null)
const loading = ref(false)
const ctx = ref<PortalCtx | null>(null)
const ctxEpoch = ref(0)
const changeIdInput = ref('')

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
  projectName.value = ''
  view.value = null
  error.value = null
  ctxEpoch.value += 1
}

async function loadDetail(): Promise<void> {
  if (loading.value) return
  loading.value = true
  error.value = null
  try {
    const fresh = await readSession()
    if (!fresh) {
      clearState()
      error.value = portalProjectErrorCopy(401, 'PORTAL_LOGIN_REQUIRED')
      return
    }
    if (shouldClearPortalState(ctx.value, fresh)) clearState()
    ctx.value = fresh
    const id = projectId.value
    if (!isUuid(id)) {
      clearState()
      error.value = portalProjectErrorCopy(422, '04_013_PROJECT', '项目不可查')
      return
    }
    const res = await rawFetch(`/api/portal/projects/${id}`)
    if (res.status !== 200) {
      view.value = null
      projectName.value = ''
      error.value = portalProjectErrorCopy(res.status, String(res.body.code || ''), String(res.body.message || ''))
      return
    }
    view.value = normalizePortalProjectView(res.body.data)
    if (!view.value) {
      error.value = portalProjectErrorCopy(422, '04_013_PROJECT', '项目不可查')
      return
    }
    try {
      const listRes = await rawFetch('/api/portal/projects', { limit: 100 })
      const found = normalizePortalProjects(listRes.body.data).find((p) => p.id === id)
      projectName.value = found ? found.name : ''
    } catch {
      projectName.value = ''
    }
  } finally {
    loading.value = false
  }
}

function openAcceptance(id: string): void {
  void navigateTo(`/portal/acceptances/${id}`)
}

function openChange(): void {
  const id = changeIdInput.value.trim()
  if (!isUuid(id)) return
  void navigateTo(`/portal/project-changes/${id}`)
}

async function onWindowFocus(): Promise<void> {
  if (loading.value) return
  const fresh = await readSession()
  if (!fresh) return
  if (shouldClearPortalState(ctx.value, fresh)) {
    clearState()
    ctx.value = fresh
    await loadDetail()
  }
}

onMounted(() => {
  window.addEventListener('focus', onWindowFocus)
})
onBeforeUnmount(() => {
  window.removeEventListener('focus', onWindowFocus)
})

const { data: initial } = await useAsyncData('portal-project-detail-ssr', async () => {
  const id = projectId.value
  const fresh = await readSession()
  if (!fresh) {
    return { ctx: null, view: null as PortalProjectView | null, name: '', error: portalProjectErrorCopy(401, 'PORTAL_LOGIN_REQUIRED') }
  }
  if (!isUuid(id)) {
    return { ctx: fresh, view: null as PortalProjectView | null, name: '', error: portalProjectErrorCopy(422, '04_013_PROJECT', '项目不可查') }
  }
  const res = await rawFetch(`/api/portal/projects/${id}`)
  if (res.status !== 200) {
    return {
      ctx: fresh,
      view: null as PortalProjectView | null,
      name: '',
      error: portalProjectErrorCopy(res.status, String(res.body.code || ''), String(res.body.message || '')),
    }
  }
  const parsed = normalizePortalProjectView(res.body.data)
  if (!parsed) {
    return { ctx: fresh, view: null as PortalProjectView | null, name: '', error: portalProjectErrorCopy(422, '04_013_PROJECT', '项目不可查') }
  }
  let name = ''
  try {
    const listRes = await rawFetch('/api/portal/projects', { limit: 100 })
    name = normalizePortalProjects(listRes.body.data).find((p) => p.id === id)?.name || ''
  } catch {
    name = ''
  }
  return { ctx: fresh, view: parsed, name, error: null as PortalErrorCopy | null }
})
ctx.value = initial.value?.ctx ?? null
view.value = initial.value?.view ?? null
projectName.value = initial.value?.name ?? ''
error.value = initial.value?.error ?? null
if (typeof route.query.change_id === 'string') changeIdInput.value = route.query.change_id
</script>

<template>
  <div>
    <header class="site-header dark-zone">
      <div class="container header-inner">
        <a href="/portal/projects" class="brand">我的项目</a>
        <a href="/portal/projects" class="btn btn-outline-light btn-sm">返回项目列表</a>
      </div>
    </header>
    <main id="main-content" class="container portal-placeholder-wrap" :data-ctx-epoch="ctxEpoch" data-test="portal-project-detail-page">
      <div class="form-card" style="max-width: 920px; margin: 0 auto">
        <span class="status-pill status-processing">项目交付 · 进度只读</span>
        <h1 style="margin-top: 14px; font-size: 26px" data-test="portal-project-detail-name">{{ projectName || '项目进度' }}</h1>
        <p style="color: #52617a; font-size: 13px; line-height: 22px">{{ PORTAL_PROJECT_PRIVACY_NOTE }}</p>

        <div v-if="errorCopy" class="alert alert-warn" role="alert" style="margin-top: 14px" data-test="portal-project-detail-error">
          <strong>{{ errorCopy.title }}</strong>
          <div>{{ errorCopy.detail }}</div>
        </div>

        <template v-else-if="view">
          <section style="margin-top: 18px" data-test="portal-project-milestones">
            <h2 style="font-size: 18px">里程碑时间线</h2>
            <div v-if="view.milestones.length" class="portal-timeline">
              <div v-for="(m, idx) in view.milestones" :key="`${m.name}-${idx}`" class="portal-timeline-item" data-test="portal-milestone-item">
                <span class="portal-timeline-dot" :class="{ reached: m.status === 'reached' }" aria-hidden="true" />
                <div>
                  <strong>{{ m.name }}</strong>
                  <div class="muted" style="font-size: 12px">预计日期：{{ m.due_on }} · 状态：{{ portalMilestoneLabel(m.status) }}</div>
                </div>
              </div>
            </div>
            <p v-else class="muted" data-test="portal-milestone-empty">暂无已公开的里程碑进度。</p>
          </section>

          <section style="margin-top: 18px" data-test="portal-project-deliveries">
            <h2 style="font-size: 18px">交付版本</h2>
            <ul v-if="view.deliveries.length" class="portal-delivery-list">
              <li v-for="d in view.deliveries" :key="`${d.id}-${d.revision}`" data-test="portal-delivery-item">
                {{ d.name }} · 第 {{ d.revision }} 版
              </li>
            </ul>
            <p v-else class="muted" data-test="portal-deliveries-empty">暂无已开放的交付版本。</p>
          </section>

          <section style="margin-top: 18px" data-test="portal-project-acceptances">
            <h2 style="font-size: 18px">待确认验收</h2>
            <div v-if="view.acceptance_ids.length" class="portal-acceptance-list">
              <button
                v-for="aid in view.acceptance_ids"
                :key="aid"
                type="button"
                class="btn btn-primary btn-sm"
                data-test="portal-acceptance-item"
                :data-acceptance-id="aid"
                @click="openAcceptance(aid)"
              >
                进入验收确认 →
              </button>
            </div>
            <p v-else class="muted" data-test="portal-acceptance-empty">暂无待确认的验收轮次。</p>
          </section>

          <section style="margin-top: 18px" class="alert alert-info" data-test="portal-change-entry">
            <strong>变更确认入口（UI-04-11）</strong>
            <p style="font-size: 13px; line-height: 21px; margin: 6px 0">
              客户门户未提供变更列表接口（API-04 仅 016/018）：请填写通知中的变更编号（UUID）打开变更确认；未向客户披露的变更会如实提示未开放，不展示内容。
            </p>
            <div style="display: flex; gap: 8px; flex-wrap: wrap">
              <input v-model="changeIdInput" type="text" placeholder="变更 UUID" data-test="portal-change-id-input" style="flex: 1; min-width: 220px; padding: 8px 10px; border: 1px solid #cfd8e3; border-radius: 6px" />
              <button type="button" class="btn btn-primary btn-sm" data-test="portal-change-open" @click="openChange">打开变更确认</button>
            </div>
          </section>
        </template>

        <p class="muted" style="font-size: 12px; color: #52617a; margin-top: 14px">{{ PORTAL_PROJECT_NO_CACHE_NOTE }}</p>
      </div>
    </main>
  </div>
</template>

<style scoped>
.portal-timeline {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-top: 8px;
}
.portal-timeline-item {
  display: flex;
  gap: 10px;
  align-items: flex-start;
  padding: 10px;
  border: 1px solid #e3e8ef;
  border-radius: 8px;
  background: #fff;
}
.portal-timeline-dot {
  width: 12px;
  height: 12px;
  margin-top: 4px;
  border-radius: 50%;
  border: 2px solid #1f6feb;
  background: #fff;
  flex: none;
}
.portal-timeline-dot.reached {
  background: #1f6feb;
}
.portal-delivery-list {
  margin: 8px 0 0;
  padding-left: 18px;
  line-height: 24px;
}
.portal-acceptance-list {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
  margin-top: 8px;
}
</style>
