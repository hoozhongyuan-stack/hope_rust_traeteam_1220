<script setup lang="ts">
// UI-01-01 ~ UI-01-12 统一 SSR 公开页入口：按请求 Host 判站、渲染已发布快照、SEO 与分享卡
import { computed, onMounted, ref, watch } from 'vue'
import type { PageRenderApiResponse, PublicFormDefinition, SearchResponse, SiteChrome, Terminal } from '#shared/types/cms'
import {
  blockTextExcerpt,
  classifyUiPage,
  collectFormIds,
  extractSiteChrome,
  isChromeBlock,
  normalizeBlocks,
  resolveCampaignWindow,
  str,
} from '#shared/utils/snapshot'
import { safeCssColor, safeHref } from '#shared/utils/html'
import { buildBreadcrumbs, buildHeadDescriptor } from '#shared/utils/seo'
import { formatBeijing } from '#shared/utils/snapshot'
import { captureSessionFirstTouch } from '#shared/utils/form'

import SiteHeader from '../components/SiteHeader.vue'
import SiteFooter from '../components/SiteFooter.vue'
import SnapshotBlocks from '../components/SnapshotBlocks.vue'
import StatusPage from '../components/StatusPage.vue'
import LeadForm from '../components/LeadForm.vue'
import ProductLibrary from '../components/ProductLibrary.vue'
import CaseLibrary from '../components/CaseLibrary.vue'
import NewsList from '../components/NewsList.vue'
import SiteSearch from '../components/SiteSearch.vue'
import ConsultService from '../components/ConsultService.vue'
import ConsultToolbar from '../components/ConsultToolbar.vue'

const route = useRoute()
const reqFetch = useRequestFetch()
const reqHeaders = useRequestHeaders(['user-agent'])
const ssrInternalHeaders = import.meta.server ? useRequestHeaders(['cookie', 'host', 'user-agent']) : {}
const blocksCompRef = ref<InstanceType<typeof SnapshotBlocks> | null>(null)

const pagePath = computed(() => {
  const p = route.path || '/'
  return p.startsWith('/') && !p.startsWith('//') ? p : '/'
})

function detectTerminal(): Terminal {
  const qt = route.query.terminal
  if (qt === 'pc' || qt === 'h5') return qt
  const ua = import.meta.server ? reqHeaders['user-agent'] || '' : typeof navigator !== 'undefined' ? navigator.userAgent : reqHeaders['user-agent'] || ''
  return /mobile|android|iphone|ipod|windows phone|harmonyos|micromessenger/i.test(ua) ? 'h5' : 'pc'
}

const terminal = computed<Terminal>(() => detectTerminal())
const queryString = (k: string): string => {
  const v = route.query[k]
  return typeof v === 'string' ? v : ''
}

interface LoaderPayload {
  api: PageRenderApiResponse
  leadFormInitial: Record<string, PublicFormDefinition | null>
  searchResult: SearchResponse | null
  searchError: { code: string; message: string } | null
  audienceAuthed: boolean
}

function isUuid(v: string): boolean {
  return /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(v)
}

const { data: loaded } = await useAsyncData<LoaderPayload>(
  () => `render:${pagePath.value}:${terminal.value}`,
  async () => {
    const api = (await reqFetch('/api/public/render', {
      query: { path: pagePath.value, terminal: terminal.value },
      headers: import.meta.server ? ssrInternalHeaders : {},
    }).catch(() => null)) as PageRenderApiResponse | null

    const fallbackApi: PageRenderApiResponse = api || {
      status: 'upstream_error',
      httpStatus: 503,
      code: 'UPSTREAM_UNAVAILABLE',
      message: '内容服务暂时不可用',
      host: '',
      path: pagePath.value,
      terminal: terminal.value,
      origin: 'http://localhost',
      serverTime: new Date(0).toISOString(),
    }

    const leadFormInitial: Record<string, PublicFormDefinition | null> = {}
    const candidateIds = new Set<string>()
    if (fallbackApi.status === 'ok' && fallbackApi.render) {
      for (const id of collectFormIds(normalizeBlocks(fallbackApi.render.blocks))) candidateIds.add(id)
      if (fallbackApi.homeRender) {
        for (const id of collectFormIds(normalizeBlocks(fallbackApi.homeRender.blocks))) candidateIds.add(id)
      }
    }
    const qFormId = typeof route.query.form_id === 'string' ? route.query.form_id : ''
    if (qFormId && isUuid(qFormId)) candidateIds.add(qFormId.toLowerCase())

    const loadForm = async (fid: string): Promise<PublicFormDefinition | null> => {
      try {
        const r = (await reqFetch(`/api/public/forms/${encodeURIComponent(fid)}`, {
          query: { page_path: pagePath.value, terminal: terminal.value },
          headers: import.meta.server ? ssrInternalHeaders : {},
        })) as Record<string, unknown>
        if (r && r.data && typeof r.data === 'object') return r.data as PublicFormDefinition
        return null
      } catch {
        return null
      }
    }

    const idsToLoad = [...candidateIds].slice(0, 4)
    const formsLoaded = await Promise.all(idsToLoad.map(async (id) => ({ id, def: await loadForm(id) })))
    for (const item of formsLoaded) {
      if (item.def) leadFormInitial[item.id.toLowerCase()] = item.def
    }
    if (qFormId && isUuid(qFormId)) {
      const qd = leadFormInitial[qFormId.toLowerCase()] || (await loadForm(qFormId))
      if (qd) leadFormInitial[qFormId.toLowerCase()] = qd
    }

    // UI-01-09 检索数据 SSR 预取（后端 422 时捕获并传递字段提示）
    let searchResult: SearchResponse | null = null
    let searchError: { code: string; message: string } | null = null
    const pathLower = pagePath.value.toLowerCase()
    const uiGuess = fallbackApi.render ? classifyUiPage(pagePath.value, fallbackApi.render) : null
    if ((pathLower === '/search' || uiGuess === 'UI-01-09') && fallbackApi.status === 'ok') {
      const kw = queryString('keyword')
      const kind = queryString('kind')
      const cursor = queryString('cursor')
      const limitRaw = Number(queryString('limit'))
      const limit = Number.isInteger(limitRaw) && limitRaw >= 1 && limitRaw <= 100 ? String(limitRaw) : '20'
      if (kw || cursor) {
        try {
          const sr = (await reqFetch('/api/public/search', {
            query: { keyword: kw, kind: kind || undefined, cursor: cursor || undefined, limit },
            headers: import.meta.server ? ssrInternalHeaders : {},
          })) as Record<string, unknown>
          if (sr && sr.data && typeof sr.data === 'object') searchResult = sr.data as SearchResponse
        } catch (err: unknown) {
          const e = err as { data?: Record<string, unknown>; status?: number }
          searchError = {
            code: String(e?.data?.code || (e?.status === 422 ? '01_002_KEYWORD' : 'SEARCH_ERROR')),
            message: String(e?.data?.message || (e?.status === 422 ? '检索词无效' : '检索服务暂不可用')),
          }
        }
      }
    }

    const audienceAuthed = fallbackApi.audienceAuthed === true
    return { api: fallbackApi, leadFormInitial, searchResult, searchError, audienceAuthed }
  },
  { watch: [pagePath, terminal] },
)

const api = computed<PageRenderApiResponse>(() => loaded.value!.api)
const render = computed(() => (api.value.status === 'ok' ? api.value.render || null : null))
const uiCode = computed(() => (render.value ? classifyUiPage(pagePath.value, render.value) : 'UI-01-12'))

const chrome = computed<SiteChrome>(() => {
  if (render.value) return extractSiteChrome(render.value, api.value.host, api.value.terminal, api.value.homeRender)
  if (api.value.status === 'page_unavailable' && api.value.homeRender) {
    return extractSiteChrome(api.value.homeRender, api.value.host, api.value.terminal, api.value.homeRender)
  }
  return {
    brandName: api.value.host || '访问提示',
    siteName: api.value.host || '访问提示',
    logoUrl: '',
    theme: '深蓝科技',
    sites: [],
    nav: [],
    contacts: { phones: [], emails: [], addresses: [] },
    icp: '',
    copyright: '',
    portalPolicy: { enabled: false, registration: false, review: true },
    consultEnabled: false,
    formIds: [],
  }
})

const themeVars = computed(() => {
  const tc = chrome.value.themeColors || {}
  const out: Record<string, string> = {}
  const bg = safeCssColor(tc.background || tc.bg, '')
  const heading = safeCssColor(tc.heading || tc.title, '')
  const body = safeCssColor(tc.body || tc.text, '')
  const accent = safeCssColor(tc.accent || tc.primary, '')
  if (bg) out['--site-bg'] = bg
  if (heading) out['--site-heading'] = heading
  if (body) out['--site-body'] = body
  if (accent) {
    out['--site-accent'] = accent
    out['--site-accent-text'] = '#08162F'
  }
  return out
})

const pageBlocks = computed(() => normalizeBlocks(render.value?.blocks || [], api.value.terminal))
const nonChromeBlocks = computed(() => pageBlocks.value.filter((b) => !isChromeBlock(b.component)))
const hasHeroBlock = computed(() => nonChromeBlocks.value.some((b) => b.component.toLowerCase() === 'hero'))
const heroAsH1 = computed(() => (uiCode.value === 'UI-01-01' || uiCode.value === 'UI-01-08') && hasHeroBlock.value)

function aggregateItems(components: string[], keys: string[]): Array<Record<string, unknown>> {
  const out: Array<Record<string, unknown>> = []
  for (const b of nonChromeBlocks.value) {
    if (!components.includes(b.component.toLowerCase())) continue
    for (const k of keys) {
      const arr = b.props[k]
      if (Array.isArray(arr)) out.push(...arr.filter((x) => x && typeof x === 'object') as Array<Record<string, unknown>>)
    }
  }
  return out
}

const productItems = computed(() => aggregateItems(['product_list'], ['items', 'products', 'list']))
const caseItems = computed(() => aggregateItems(['case_list'], ['items', 'cases', 'list']))
const newsItems = computed(() => aggregateItems(['news_list', 'article_list'], ['items', 'articles', 'list']))

const listBasePath = computed(() => pagePath.value)
const queryPage = computed(() => {
  const n = Number(route.query.page)
  return Number.isInteger(n) && n >= 1 ? n : 1
})

const nonListBlocks = computed(() =>
  nonChromeBlocks.value.filter((b) => {
    const c = b.component.toLowerCase()
    if (uiCode.value === 'UI-01-02') return c !== 'product_list'
    if (uiCode.value === 'UI-01-04') return c !== 'case_list'
    if (uiCode.value === 'UI-01-06') return c !== 'news_list' && c !== 'article_list'
    return true
  }),
)

// 落地页活动窗口：使用后端响应时钟（serverTime）判定，过滤所有表单
const campaignProps = computed<Record<string, unknown>>(() => {
  const out: Record<string, unknown> = {}
  for (const b of nonChromeBlocks.value) {
    if (b.props.campaign && typeof b.props.campaign === 'object') Object.assign(out, { campaign: b.props.campaign })
    for (const k of ['campaign_id', 'campaign_status', 'starts_at', 'ends_at', 'end_at', 'start_at']) {
      if (b.props[k] !== undefined) out[k] = b.props[k]
    }
    if (b.props.campaign && typeof b.props.campaign === 'object') {
      const c = b.props.campaign as Record<string, unknown>
      if (c.starts_at && !out.starts_at) out.starts_at = c.starts_at
      if (c.ends_at && !out.ends_at) out.ends_at = c.ends_at
      if (c.status && !out.campaign_status) out.campaign_status = c.status
    }
  }
  return out
})

const campaignWindow = computed(() =>
  resolveCampaignWindow(campaignProps.value, api.value.serverTime || new Date(0).toISOString()),
)
const campaignLabel = computed(() => {
  const fromProps = str(campaignProps.value.campaign_id, 64)
  const fromQuery = queryString('campaign_id')
  return fromProps || fromQuery || '默认推广活动'
})

const landingBodyBlocks = computed(() =>
  nonChromeBlocks.value.filter((b) => b.component.toLowerCase() !== 'form_block'),
)

// UI-01-10 表单解析（优先 URL 指定且属于本站的 form_id，其次本页/首页 form_block）
const resolvedFormId = computed(() => {
  const keys = Object.keys(loaded.value?.leadFormInitial || {}).filter((k) => loaded.value?.leadFormInitial?.[k])
  const qFid = queryString('form_id').toLowerCase()
  if (qFid && keys.includes(qFid)) return qFid
  const pageFormIds = collectFormIds(nonChromeBlocks.value)
  for (const id of pageFormIds) if (keys.includes(id.toLowerCase())) return id.toLowerCase()
  return keys[0] || ''
})

const landingFormId = computed(() => {
  const keys = Object.keys(loaded.value?.leadFormInitial || {}).filter((k) => loaded.value?.leadFormInitial?.[k])
  return resolvedFormId.value || keys[0] || ''
})

const consultMessageFormId = computed(() => landingFormId.value || resolvedFormId.value || '')
const productHint = computed(() => queryString('product') || queryString('intent_product'))

// 产品详情版本切换（客户端切换不刷新页面，保留阅读锚点位置）
const editionVersions = computed(() => {
  const out: Array<{ name: string; priceText: string; license: string; features: string[] }> = []
  for (const b of nonChromeBlocks.value) {
    const lists: unknown[][] = []
    if (Array.isArray(b.props.versions)) lists.push(b.props.versions)
    for (const k of ['items', 'products', 'list']) {
      const arr = b.props[k]
      if (Array.isArray(arr)) {
        for (const it of arr) {
          if (it && typeof it === 'object' && Array.isArray((it as Record<string, unknown>).versions)) {
            lists.push((it as Record<string, unknown>).versions as unknown[])
          }
        }
      }
    }
    for (const rawVersions of lists) {
      for (const rv of rawVersions) {
        if (!rv || typeof rv !== 'object') continue
        const v = rv as Record<string, unknown>
        const name = str(v.name, 80) || str(v.title, 80)
        if (!name || out.some((o) => o.name === name)) continue
        const pm = str(v.price_mode, 24).toLowerCase()
        const price = str(v.public_price || v.price, 32)
        const priceText = ['public', 'public_price', 'fixed', '公开定价', 'from', '起售价', 'starting_at'].includes(pm) && /^\d+(\.\d{1,2})?$/.test(price)
          ? `¥${Number(price).toLocaleString('zh-CN', { minimumFractionDigits: 2, maximumFractionDigits: 2 })}${['from', '起售价', 'starting_at'].includes(pm) ? ' 起' : ''}`
          : '咨询获取方案'
        const features = Array.isArray(v.features)
          ? v.features.map((f) => (typeof f === 'string' ? f : str((f as Record<string, unknown>)?.name, 60) || str((f as Record<string, unknown>)?.label, 60))).filter(Boolean)
          : []
        out.push({ name, priceText, license: str(v.license, 60) || '按合同约定授权', features })
      }
    }
  }
  return out
})

const selectedEditionIdx = ref<number | null>(null)
const activeEditionIdx = computed(() => {
  if (selectedEditionIdx.value !== null) return selectedEditionIdx.value
  const qe = queryString('edition')
  if (qe) {
    const idx = editionVersions.value.findIndex((e) => e.name === qe)
    if (idx >= 0) return idx
  }
  return 0
})
const activeEdition = computed(() => editionVersions.value[activeEditionIdx.value] || null)

// audience 受限判定
const pageAudience = computed(() => {
  const seoA = str(render.value?.seo?.audience, 24)
  if (seoA) return seoA
  for (const b of nonChromeBlocks.value) {
    const a = str(b.props.audience, 24)
    if (a) return a
  }
  return 'public'
})
const audienceRestricted = computed(() => api.value.audienceRestricted === true || (Boolean(pageAudience.value) && pageAudience.value !== 'public'))
const audienceBlocked = computed(() => audienceRestricted.value && !(api.value.audienceAuthed ?? loaded.value?.audienceAuthed ?? false))

// 首次进入站点会话时立即记录首次来源与落地页（REQ-01-1.8），后续跨页提交仍保留首次归因
onMounted(() => {
  const recordTouch = () => {
    if (typeof window === 'undefined') return
    const q: Record<string, unknown> = {}
    new URLSearchParams(window.location.search).forEach((v, k) => { q[k] = v })
    try {
      captureSessionFirstTouch(window.sessionStorage, api.value.host || window.location.hostname, window.location.pathname || '/', q)
    } catch {
      // 忽略隐私模式限制
    }
  }
  recordTouch()
  watch(() => route.fullPath, () => recordTouch())
})

const tocItems = computed(() => (blocksCompRef.value ? blocksCompRef.value.sectionAnchors || [] : []))

const breadcrumbs = computed(() => buildBreadcrumbs(pagePath.value, render.value?.title || ''))
const backToListHref = computed(() => {
  const from = queryString('from')
  if (from && from.startsWith('/cases') && safeHref(from, { allowExternal: false })) return from
  if (pagePath.value.startsWith('/solutions')) return '/solutions'
  return '/cases'
})

const articleMeta = computed(() => {
  const seo = render.value?.seo || {}
  // 正式 seo 仅含 description/canonical/robots；作者与发布时间由发布快照区块 props 提供（缺省回退 seo 兼容字段）
  let bAuthor = ''
  let bSource = ''
  let bDate = ''
  for (const b of nonChromeBlocks.value) {
    if (!bAuthor) bAuthor = str(b.props.author, 60)
    if (!bSource) bSource = str(b.props.source, 80)
    if (!bDate) bDate = str(b.props.published_at || b.props.date, 40)
  }
  const author = str(seo.author, 60) || bAuthor
  const source = str(seo.source, 80) || bSource
  const dateRaw = str(seo.published_at || seo.date, 40) || bDate
  return {
    author,
    source,
    date: dateRaw ? formatBeijing(dateRaw) || dateRaw : '',
    dateRaw,
  }
})

const pageSummary = computed(() => {
  if (!render.value) return ''
  return str(render.value.seo.description, 300) || blockTextExcerpt(nonChromeBlocks.value, 180) || ''
})

const headDesc = computed(() => {
  const seoExtra: Record<string, string | boolean> = {}
  if (uiCode.value === 'UI-01-06' && queryString('category') && /^[\p{L}\p{N}_-]{1,60}$/u.test(queryString('category'))) {
    seoExtra.canonical = `${api.value.origin}${pagePath.value}?category=${encodeURIComponent(queryString('category'))}`
  }
  if (audienceBlocked.value) seoExtra.indexable = false
  const renderForHead = render.value ? { ...render.value, seo: { ...render.value.seo, ...seoExtra } } : undefined
  return buildHeadDescriptor({
    render: renderForHead,
    host: api.value.host,
    path: pagePath.value,
    origin: api.value.origin,
    uiCode: uiCode.value,
    status: api.value.status,
    chrome: chrome.value,
  })
})

useHead(headDesc)

if (import.meta.server) {
  const evt = useRequestEvent()
  const applyHeaders = () => {
    if (!evt) return
    const res = api.value
    evt.node.res.statusCode = res.httpStatus
    evt.node.res.setHeader('Vary', 'User-Agent, Accept-Encoding')
    if (res.status === 'ok' && !audienceBlocked.value && !audienceRestricted.value) {
      evt.node.res.setHeader('Cache-Control', 'public, max-age=0, must-revalidate')
      if (res.render?.release_id) evt.node.res.setHeader('X-CMS-Release', res.render.release_id)
    } else {
      evt.node.res.setHeader('Cache-Control', audienceRestricted.value && !audienceBlocked.value ? 'private, no-store' : 'no-store')
      evt.node.res.setHeader('Pragma', 'no-cache')
      if (res.status === 'ok') evt.node.res.setHeader('X-CMS-Release', res.render?.release_id || '')
    }
  }
  applyHeaders()
}

const isUnavailableFullPage = computed(() => api.value.status === 'site_unavailable' || api.value.status === 'upstream_error')
const statusVariant = computed<'site_unavailable' | 'page_unavailable' | 'upstream_error'>(() => {
  if (api.value.status === 'ok') return 'page_unavailable'
  return api.value.status
})

const searchKind = computed(() => queryString('kind'))
const searchCursor = computed(() => queryString('cursor'))
const searchLimit = computed(() => {
  const n = Number(queryString('limit'))
  return Number.isInteger(n) && n >= 1 && n <= 100 ? String(n) : ''
})

const showToolbar = computed(
  () => api.value.status === 'ok' && chrome.value.consultEnabled && uiCode.value !== 'UI-01-11' && !audienceBlocked.value,
)
</script>

<template>
  <div class="site-shell" :data-ui-code="uiCode" :data-host="api.host" :style="themeVars">
    <!-- 未开放/未登记站点：中性品牌条，绝不展示其他站点导航或内容 -->
    <template v-if="isUnavailableFullPage">
      <header class="site-header dark-zone">
        <div class="container header-inner">
          <a class="skip-link" href="#main-content">跳到主要内容</a>
          <div class="brand"><span class="brand-mark" aria-hidden="true">{{ (api.host || '站').slice(0, 1) }}</span><span>{{ api.host || '访问提示' }}</span></div>
        </div>
      </header>
      <main id="main-content">
        <StatusPage
          :variant="statusVariant"
          :host="api.host"
          :path="pagePath"
          :http-status="api.httpStatus"
          :code="api.code"
          :show-home-link="false"
        />
      </main>
    </template>

    <template v-else>
      <SiteHeader
        :brand-name="chrome.brandName"
        :logo-url="chrome.logoUrl"
        :nav="chrome.nav"
        :sites="chrome.sites"
        :portal-policy="chrome.portalPolicy"
        :active-path="pagePath"
      />

      <main id="main-content">
        <!-- 404 页面不可用 -->
        <StatusPage
          v-if="api.status === 'page_unavailable' || uiCode === 'UI-01-12'"
          variant="page_unavailable"
          :host="api.host"
          :path="pagePath"
          :brand-name="chrome.brandName"
          :contacts="chrome.contacts"
          :http-status="404"
          :show-home-link="Boolean(api.homeRender || uiCode !== 'UI-01-12')"
        />

        <template v-else-if="render">
          <!-- UI-01-01 品牌首页 -->
          <template v-if="uiCode === 'UI-01-01'">
            <section v-if="!heroAsH1" class="page-hero-plain dark-zone">
              <div class="container">
                <h1>{{ render.title || chrome.brandName }}</h1>
                <p v-if="pageSummary">{{ pageSummary }}</p>
              </div>
            </section>
            <SnapshotBlocks
              ref="blocksCompRef"
              :blocks="nonChromeBlocks"
              :terminal="api.terminal"
              :hero-as-h1="heroAsH1"
              :page-path="pagePath"
              :contacts="chrome.contacts"
              :server-time="api.serverTime"
              :lead-form-initial="loaded?.leadFormInitial"
            />
          </template>

          <!-- UI-01-02 产品目录与版本对比 -->
          <template v-else-if="uiCode === 'UI-01-02'">
            <section class="page-hero-plain dark-zone">
              <div class="container">
                <h1>{{ render.title }}</h1>
                <p>{{ pageSummary || '公开产品与版本对比：选择已公开版本逐行核对功能与授权方式，价格按对外发布模式展示。' }}</p>
              </div>
            </section>
            <section class="section">
              <div class="container">
                <ProductLibrary :items="productItems" />
              </div>
            </section>
            <SnapshotBlocks
              v-if="nonListBlocks.length"
              :blocks="nonListBlocks"
              :terminal="api.terminal"
              :page-path="pagePath"
              :contacts="chrome.contacts"
              :lead-form-initial="loaded?.leadFormInitial"
            />
          </template>

          <!-- UI-01-03 软件产品详情 -->
          <template v-else-if="uiCode === 'UI-01-03'">
            <div class="breadcrumb-bar">
              <div class="container">
                <ol class="breadcrumb-list">
                  <li v-for="(c, idx) in breadcrumbs" :key="c.href + idx">
                    <a v-if="idx < breadcrumbs.length - 1" :href="c.href">{{ c.label }}</a>
                    <span v-else aria-current="page">{{ c.label }}</span>
                  </li>
                </ol>
              </div>
            </div>
            <section class="page-hero-plain dark-zone">
              <div class="container">
                <h1>{{ render.title }}</h1>
                <p v-if="pageSummary">{{ pageSummary }}</p>
                <div class="hero-actions" style="margin-top: 24px">
                  <a :href="'/contact?intent=demo&product=' + encodeURIComponent(productHint || render.title)" class="btn btn-cta">预约产品演示</a>
                  <a href="#features" class="btn btn-outline-light" style="height: 48px">查看核心能力</a>
                </div>
              </div>
            </section>
            <section v-if="editionVersions.length" id="edition-switcher" class="section section-alt" style="padding: 40px 0">
              <div class="container">
                <h2 style="font-size: 22px; margin-bottom: 12px">选择商业版本（切换保留当前阅读位置）</h2>
                <div class="chip-row" role="tablist" aria-label="产品版本切换" style="margin-bottom: 20px">
                  <button
                    v-for="(v, vi) in editionVersions"
                    :key="v.name"
                    type="button"
                    role="tab"
                    class="chip"
                    :class="{ 'is-active': vi === activeEditionIdx }"
                    :aria-selected="vi === activeEditionIdx ? 'true' : 'false'"
                    @click="selectedEditionIdx = vi"
                  >{{ v.name }}</button>
                </div>
                <div v-if="activeEdition" id="features" class="card" role="tabpanel">
                  <h3>{{ activeEdition.name }} · 版本说明</h3>
                  <p>公开价格：<strong style="color: #0c398e">{{ activeEdition.priceText }}</strong>（<a :href="'/contact?intent=demo&product=' + encodeURIComponent(render.title) + '&edition=' + encodeURIComponent(activeEdition.name)">咨询获取方案</a>）</p>
                  <p>授权方式：{{ activeEdition.license }}</p>
                  <ul v-if="activeEdition.features.length" style="margin: 0; padding-left: 20px; line-height: 26px">
                    <li v-for="f in activeEdition.features" :key="f">{{ f }}</li>
                  </ul>
                </div>
              </div>
            </section>
            <SnapshotBlocks
              ref="blocksCompRef"
              :blocks="nonChromeBlocks"
              :terminal="api.terminal"
              :hero-as-h1="false"
              :page-path="pagePath"
              :contacts="chrome.contacts"
              :product-hint="productHint || render.title"
              :server-time="api.serverTime"
              :lead-form-initial="loaded?.leadFormInitial"
            />
          </template>

          <!-- UI-01-04 行业方案与案例库 -->
          <template v-else-if="uiCode === 'UI-01-04'">
            <section class="page-hero-plain dark-zone">
              <div class="container">
                <h1>{{ render.title }}</h1>
                <p>{{ pageSummary || '按行业与业务场景浏览已公开方案与客户案例；未经授权公开的客户信息均匿名展示。' }}</p>
              </div>
            </section>
            <section class="section">
              <div class="container">
                <CaseLibrary
                  :items="caseItems"
                  :industry="queryString('industry')"
                  :scenario="queryString('scenario')"
                  :page="queryPage"
                  :base-path="listBasePath"
                />
              </div>
            </section>
            <SnapshotBlocks
              v-if="nonListBlocks.length"
              :blocks="nonListBlocks"
              :terminal="api.terminal"
              :page-path="pagePath"
              :contacts="chrome.contacts"
              :lead-form-initial="loaded?.leadFormInitial"
            />
          </template>

          <!-- UI-01-05 方案与案例详情 -->
          <template v-else-if="uiCode === 'UI-01-05'">
            <div class="breadcrumb-bar">
              <div class="container">
                <ol class="breadcrumb-list">
                  <li><a href="/">首页</a></li>
                  <li><a :href="backToListHref">行业方案与案例库</a></li>
                  <li><span aria-current="page">{{ render.title }}</span></li>
                </ol>
              </div>
            </div>
            <section class="page-hero-plain dark-zone">
              <div class="container">
                <h1>{{ render.title }}</h1>
                <p v-if="pageSummary">{{ pageSummary }}</p>
              </div>
            </section>
            <SnapshotBlocks
              ref="blocksCompRef"
              :blocks="nonChromeBlocks"
              :terminal="api.terminal"
              :page-path="pagePath"
              :contacts="chrome.contacts"
              :server-time="api.serverTime"
              :lead-form-initial="loaded?.leadFormInitial"
            />
            <section class="section section-alt">
              <div class="container" style="text-align: center">
                <a :href="backToListHref" class="btn btn-outline">← 返回案例列表（保留来源筛选）</a>
                <a href="/contact" class="btn btn-primary" style="margin-left: 12px">咨询同类方案</a>
              </div>
            </section>
          </template>

          <!-- UI-01-06 新闻动态与资料列表 -->
          <template v-else-if="uiCode === 'UI-01-06'">
            <section class="page-hero-plain dark-zone">
              <div class="container">
                <h1>{{ render.title }}</h1>
                <p>{{ pageSummary || '企业新闻、产品动态与公开资料；栏目与分页均提供可抓取链接。' }}</p>
              </div>
            </section>
            <section class="section">
              <div class="container">
                <NewsList
                  :items="newsItems"
                  :category="queryString('category')"
                  :page="queryPage"
                  :base-path="listBasePath"
                  :server-time="api.serverTime"
                />
              </div>
            </section>
            <SnapshotBlocks
              v-if="nonListBlocks.length"
              :blocks="nonListBlocks"
              :terminal="api.terminal"
              :page-path="pagePath"
              :contacts="chrome.contacts"
              :lead-form-initial="loaded?.leadFormInitial"
            />
          </template>

          <!-- UI-01-07 文章及企业介绍单页 -->
          <template v-else-if="uiCode === 'UI-01-07'">
            <div class="breadcrumb-bar">
              <div class="container">
                <ol class="breadcrumb-list">
                  <li v-for="(c, idx) in breadcrumbs" :key="c.href + idx">
                    <a v-if="idx < breadcrumbs.length - 1" :href="c.href">{{ c.label }}</a>
                    <span v-else aria-current="page">{{ c.label }}</span>
                  </li>
                </ol>
              </div>
            </div>
            <section class="section">
              <div class="container">
                <h1 style="font-size: 36px; line-height: 48px; max-width: 760px">{{ render.title }}</h1>
                <div v-if="articleMeta.author || articleMeta.date || articleMeta.source" class="meta-line">
                  <span v-if="articleMeta.author">作者：{{ articleMeta.author }}</span>
                  <span v-if="articleMeta.source">来源：{{ articleMeta.source }}</span>
                  <time v-if="articleMeta.dateRaw" :datetime="articleMeta.dateRaw">{{ articleMeta.date }}</time>
                </div>

                <div v-if="audienceBlocked" class="card" style="max-width: 620px" data-testid="audience-login-required">
                  <span class="status-pill status-warn">需登录访问</span>
                  <h2 style="margin-top: 12px">本内容需登录客户账号后查看</h2>
                  <p style="color: #52617a">该页面访问范围受站点权限控制，登录后系统将按您的企业归属与授权范围校验可见性。</p>
                  <a :href="'/portal?return_path=' + encodeURIComponent(pagePath)" class="btn btn-primary">前往客户登录</a>
                </div>

                <div v-else class="article-layout" style="margin-top: 24px">
                  <div class="article-body">
                    <p v-if="pageSummary" style="font-weight: 500; color: #45536a">{{ pageSummary }}</p>
                    <SnapshotBlocks
                      ref="blocksCompRef"
                      :blocks="nonChromeBlocks"
                      :terminal="api.terminal"
                      :hero-as-h1="false"
                      :page-path="pagePath"
                      :contacts="chrome.contacts"
                      :product-hint="productHint"
                      :server-time="api.serverTime"
                      :lead-form-initial="loaded?.leadFormInitial"
                    />
                  </div>
                  <aside class="toc-panel" aria-label="文章目录">
                    <strong style="display: block; margin-bottom: 8px">本页目录</strong>
                    <template v-if="tocItems.length">
                      <a v-for="t in tocItems" :key="t.id" :href="'#' + t.id">{{ t.label }}</a>
                    </template>
                    <a v-else href="#main-content">返回顶部</a>
                  </aside>
                </div>
              </div>
            </section>
          </template>

          <!-- UI-01-08 推广落地页 -->
          <template v-else-if="uiCode === 'UI-01-08'">
            <div v-if="campaignWindow.state !== 'active'" class="alert alert-warn" style="margin: 16px auto 0; max-width: 1200px" role="status" data-testid="campaign-inactive">
              <strong>{{ campaignWindow.state === 'not_started' ? '活动尚未开始' : '本次活动已结束' }}，推广表单已停止收集。</strong>
              <p style="margin: 4px 0 0">
                {{ campaignWindow.state === 'not_started' ? '活动开始时间：' + (campaignWindow.startsAt ? formatBeijing(campaignWindow.startsAt) : '待定') : '活动截止时间：' + (campaignWindow.endsAt ? formatBeijing(campaignWindow.endsAt) : '已截止') }}。您仍可通过常规联系入口与我们沟通。
              </p>
            </div>
            <SnapshotBlocks
              ref="blocksCompRef"
              :blocks="landingBodyBlocks"
              :terminal="api.terminal"
              :hero-as-h1="heroAsH1"
              :page-path="pagePath"
              :contacts="chrome.contacts"
              :server-time="api.serverTime"
              :lead-form-initial="loaded?.leadFormInitial"
            />
            <section v-if="!heroAsH1 && !hasHeroBlock" class="page-hero-plain dark-zone" style="margin-top: -1px">
              <div class="container">
                <h1>{{ render.title }}</h1>
                <p v-if="pageSummary">{{ pageSummary }}</p>
              </div>
            </section>
            <section v-if="campaignWindow.state === 'active'" id="campaign-apply" class="section section-alt">
              <div class="container" style="max-width: 960px">
                <p class="req-note" style="margin-bottom: 12px">
                  推广活动：{{ campaignLabel }} · 系统将记录首次与最近渠道来源及 UTM 参数，提交成功不代表已开通试用权限。
                </p>
                <LeadForm
                  v-if="landingFormId"
                  :form-id="landingFormId"
                  :initial-definition="loaded?.leadFormInitial?.[landingFormId] || null"
                  title="活动预约与专属方案申请"
                  kind="landing"
                  :page-path="pagePath"
                  entry-source="landing"
                  :campaign-id="isUuid(queryString('campaign_id')) ? queryString('campaign_id') : ''"
                  :channel="queryString('channel') || queryString('utm_source')"
                  :product-hint="productHint"
                  :contacts="chrome.contacts"
                  :terminal="api.terminal"
                />
                <div v-else class="alert alert-info">活动报名通道配置中，请通过 <a href="/contact">常规联系入口</a> 与我们联系。</div>
              </div>
            </section>
            <section v-else class="section section-alt" data-testid="campaign-closed-contact">
              <div class="container" style="max-width: 960px; text-align: center">
                <h2 class="section-title">继续了解我们的产品与服务</h2>
                <p class="section-summary" style="margin: 0 auto 24px">活动优惠窗口已关闭，您仍可咨询标准产品方案与常规演示安排。</p>
                <a href="/contact" class="btn btn-primary">前往常规联系入口</a>
                <a href="/products" class="btn btn-outline" style="margin-left: 12px">查看产品中心</a>
              </div>
            </section>
          </template>

          <!-- UI-01-09 站内搜索 -->
          <template v-else-if="uiCode === 'UI-01-09'">
            <section class="page-hero-plain dark-zone">
              <div class="container">
                <h1>{{ render.title || '站内搜索' }}</h1>
                <p>检索当前站点的公开产品、方案、案例与资讯内容。</p>
              </div>
            </section>
            <section class="section">
              <div class="container" style="max-width: 960px">
                <SiteSearch
                  :initial-keyword="queryString('keyword')"
                  :initial-kind="searchKind"
                  :initial-result="loaded?.searchResult || null"
                  :error-code="loaded?.searchError?.code || ''"
                  :error-message="loaded?.searchError?.message || ''"
                  :cursor="searchCursor"
                  :limit="searchLimit"
                />
              </div>
            </section>
          </template>

          <!-- UI-01-10 咨询与演示预约 -->
          <template v-else-if="uiCode === 'UI-01-10'">
            <section class="page-hero-plain dark-zone">
              <div class="container">
                <h1>{{ render.title || '咨询与演示预约' }}</h1>
                <p>{{ pageSummary || '告诉我们您的业务场景与需求，顾问核实后将与您联系演示或方案沟通。' }}</p>
              </div>
            </section>
            <section class="section section-alt">
              <div class="container">
                <div class="article-layout contact-split-grid">
                  <div>
                    <div class="card">
                      <h2 style="font-size: 20px">咨询流程说明</h2>
                      <ol style="margin: 0; padding-left: 20px; line-height: 26px; color: #45536a">
                        <li>提交需求后获得公开受理编号</li>
                        <li>顾问核实身份与需求并分配跟进人</li>
                        <li>确认演示时间与产品方案</li>
                      </ol>
                      <p class="req-note" style="margin-top: 12px">预约或试用申请提交成功不等于获得产品使用权。</p>
                    </div>
                    <div class="card" style="margin-top: 16px">
                      <h2 style="font-size: 20px">其他联系方式</h2>
                      <ul class="contact-list">
                        <li v-for="p in chrome.contacts.phones" :key="p">电话：<a :href="'tel:' + p.replace(/[^0-9+]/g, '')">{{ p }}</a></li>
                        <li v-for="e in chrome.contacts.emails" :key="e">邮箱：<a :href="'mailto:' + e">{{ e }}</a></li>
                        <li v-if="chrome.contacts.addresses.length">地址：{{ chrome.contacts.addresses[0] }}</li>
                      </ul>
                    </div>
                  </div>
                  <div>
                    <LeadForm
                      v-if="resolvedFormId"
                      :form-id="resolvedFormId"
                      :initial-definition="loaded?.leadFormInitial?.[resolvedFormId] || null"
                      :title="queryString('intent') === 'demo' ? '预约产品演示' : '咨询与演示预约'"
                      :kind="queryString('intent') === 'demo' ? 'demo' : queryString('intent') === 'trial' ? 'trial' : ''"
                      :page-path="pagePath"
                      :entry-source="queryString('intent') === 'demo' ? 'demo_page' : 'page'"
                      :campaign-id="isUuid(queryString('campaign_id')) ? queryString('campaign_id') : ''"
                      :channel="queryString('channel') || queryString('utm_source')"
                      :product-hint="productHint"
                      :contacts="chrome.contacts"
                      :terminal="api.terminal"
                    />
                    <div v-else class="card" data-testid="no-configured-form">
                      <h2 style="font-size: 22px">本站暂未配置公开预约表单</h2>
                      <p style="color: #52617a">您可以直接通过左侧公开电话或邮箱联系我们，或稍后重试。</p>
                    </div>
                  </div>
                </div>
              </div>
            </section>
          </template>

          <!-- UI-01-11 在线客服与人工咨询 -->
          <template v-else-if="uiCode === 'UI-01-11'">
            <section class="page-hero-plain dark-zone">
              <div class="container">
                <h1>{{ render.title || '在线客服与人工咨询' }}</h1>
                <p>提供人工在线咨询接入与离线留言留资；坐席离线时可留下联系方式由客服团队跟进。</p>
              </div>
            </section>
            <section class="section section-alt">
              <div class="container" style="max-width: 960px">
                <ConsultService
                  :form-id="consultMessageFormId"
                  form-title="坐席留言与回访请求"
                  :contacts="chrome.contacts"
                  :page-path="pagePath"
                />
              </div>
            </section>
          </template>

          <!-- 通用已发布页面兜底（其他自定义 cms_page 路径） -->
          <template v-else>
            <section class="page-hero-plain dark-zone">
              <div class="container">
                <h1>{{ render.title }}</h1>
                <p v-if="pageSummary">{{ pageSummary }}</p>
              </div>
            </section>
            <SnapshotBlocks
              :blocks="nonChromeBlocks"
              :terminal="api.terminal"
              :page-path="pagePath"
              :contacts="chrome.contacts"
              :lead-form-initial="loaded?.leadFormInitial"
            />
          </template>
        </template>
      </main>

      <SiteFooter
        :brand-name="chrome.brandName"
        :nav="chrome.nav"
        :contacts="chrome.contacts"
        :icp="chrome.icp"
        :copyright="chrome.copyright"
        :portal-policy="chrome.portalPolicy"
      />

      <ConsultToolbar
        v-if="showToolbar"
        :contacts="chrome.contacts"
        :form-id="consultMessageFormId || resolvedFormId"
        :consult-enabled="chrome.consultEnabled"
        :page-path="pagePath"
      />
    </template>
  </div>
</template>

<style>
.contact-split-grid {
  grid-template-columns: minmax(0, 320px) minmax(0, 1fr);
  max-width: none;
}
@media (max-width: 991px) {
  .contact-split-grid {
    grid-template-columns: 1fr;
  }
}
</style>
