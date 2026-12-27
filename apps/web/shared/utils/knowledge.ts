// 模块 11 企业知识库前端共享纯函数（REQ-11，UI-11-06 / UI-11-07，API-11-012~017/070，CT-14）
// 约束：SSR Node 与浏览器双端可运行（不依赖 DOMParser/window）；无金额浮点计算；
// 检索词只走白名单参数，不伪造 total，不用 v-html 渲染 snippet，正文二次白名单清洗。

import { escapeHtml, safeHref, sanitizeRichHtml, stripHtml } from './html'

export const KB_PUBLIC_SEARCH_KEYS = [
  'query',
  'product_id',
  'release_id',
  'cursor',
  'limit',
  'environment',
  'module',
] as const

export const KB_FILTER_QUERY_KEYS = [
  'query',
  'product_id',
  'release_id',
  'cursor',
  'environment',
  'module',
] as const

export interface KbSearchItem {
  revision_id: string
  title: string
  snippet: string
}

export interface KbAttachmentItem {
  attachment_id: string
  file_id: string
  title: string
  name: string
  media_type: string
  byte_size: number
  binding_id: string | null
  downloadable: boolean
}

export interface KbReaderData {
  title: string
  body: string
  attachments: KbAttachmentItem[]
  usage_id: string | null
  revision_id: string
}

export interface KbPageInfo {
  has_more: boolean
  next_cursor: string | null
}

export interface KbProductOption {
  id: string
  name: string
}

export interface KbContextOption {
  member_id: string
  customer_id: string
  company: string
  site_id: string
  host: string
  current: boolean
}

export interface KbTocItem {
  id: string
  text: string
  level: 2 | 3
}

export interface KbSnippetSegment {
  text: string
  hit: boolean
}

export type KbErrorKind =
  | 'empty-input'
  | 'validation'
  | 'unavailable'
  | 'site-unavailable'
  | 'usage-expired'
  | 'file-hidden'
  | 'rate-limited'
  | 'network'
  | 'forbidden'
  | 'hidden-info'
  | 'login-required'

export interface KbErrorView {
  status: number
  code: string
  title: string
  hint: string
  kind: KbErrorKind
  clearReader: boolean
  retryable: boolean
  refreshReader: boolean
  focusSearch: boolean
  retryAfterSecs: number | null
  field: string | null
}

export interface NormalizedKbSearchOk {
  ok: true
  query: Record<string, string>
  rawQuery: string
  hasCriteria: boolean
  hasFilterParams: boolean
  ignoredParams: string[]
}

export interface NormalizedKbSearchErr {
  ok: false
  code: 'LOCAL_SEARCH_TOO_LONG' | 'LOCAL_FILTER_INVALID'
  message: string
  field: string
  rawQuery: string
}

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

export function isKbUuid(v: unknown): v is string {
  return typeof v === 'string' && UUID_RE.test(v)
}

export function charCount(v: string): number {
  return Array.from(v || '').length
}

function firstStr(v: unknown): string {
  if (typeof v === 'string') return v
  if (Array.isArray(v)) return typeof v[0] === 'string' ? v[0] : ''
  return ''
}

export function normalizeKbSearchQuery(
  rawQuery: Record<string, unknown>,
  opts: { portal?: boolean } = {},
): NormalizedKbSearchOk | NormalizedKbSearchErr {
  void opts
  const ignoredParams = Object.keys(rawQuery || {}).filter(
    (k) => !(KB_PUBLIC_SEARCH_KEYS as readonly string[]).includes(k),
  )
  const rawInput = firstStr(rawQuery?.query)
  const trimmed = rawInput.trim()
  if (charCount(trimmed) > 120) {
    return {
      ok: false,
      code: 'LOCAL_SEARCH_TOO_LONG',
      message: '检索关键词不能超过 120 个字，请精简后重试',
      field: 'query',
      rawQuery: rawInput.slice(0, 120),
    }
  }

  const out: Record<string, string> = {}
  const filterParams: Record<string, string> = {}
  for (const key of KB_PUBLIC_SEARCH_KEYS) {
    if (key === 'query') continue
    const val = firstStr(rawQuery?.[key]).trim()
    if (val) filterParams[key] = val
  }

  if (!trimmed) {
    const hasOtherFilter = Object.keys(filterParams).some((k) => k !== 'limit')
    return {
      ok: true,
      query: {},
      rawQuery: '',
      hasCriteria: false,
      hasFilterParams: hasOtherFilter || Object.keys(rawQuery || {}).some((k) => k !== 'site_id' && k !== 'space_id' && k !== 'enterprise_id' && rawQuery[k] !== '' && rawQuery[k] !== undefined),
      ignoredParams,
    }
  }

  out.query = trimmed
  for (const idKey of ['product_id', 'release_id'] as const) {
    const v = filterParams[idKey]
    if (v) {
      if (!isKbUuid(v)) {
        return {
          ok: false,
          code: 'LOCAL_FILTER_INVALID',
          message: '产品筛选参数格式不正确，请重新选择产品或重置筛选',
          field: idKey,
          rawQuery: rawInput,
        }
      }
      out[idKey] = v
    }
  }
  if (filterParams.limit) {
    if (!/^\d+$/.test(filterParams.limit)) {
      return {
        ok: false,
        code: 'LOCAL_FILTER_INVALID',
        message: '分页大小格式不正确',
        field: 'limit',
        rawQuery: rawInput,
      }
    }
    const n = Number(filterParams.limit)
    if (!Number.isInteger(n) || n < 1 || n > 100) {
      return {
        ok: false,
        code: 'LOCAL_FILTER_INVALID',
        message: '分页大小须在 1~100 之间',
        field: 'limit',
        rawQuery: rawInput,
      }
    }
    out.limit = String(n)
  }
  if (filterParams.cursor) {
    if (charCount(filterParams.cursor) > 512 || /\s/.test(filterParams.cursor)) {
      return {
        ok: false,
        code: 'LOCAL_FILTER_INVALID',
        message: '分页游标格式无效，请返回第一页重新检索',
        field: 'cursor',
        rawQuery: rawInput,
      }
    }
    out.cursor = filterParams.cursor
  }
  for (const extra of ['environment', 'module'] as const) {
    const v = filterParams[extra]
    if (v) {
      if (charCount(v) > 64) {
        return {
          ok: false,
          code: 'LOCAL_FILTER_INVALID',
          message: '筛选条件过长',
          field: extra,
          rawQuery: rawInput,
        }
      }
      out[extra] = v
    }
  }

  const hasFilterParams = Boolean(
    filterParams.product_id ||
      filterParams.release_id ||
      filterParams.cursor ||
      filterParams.environment ||
      filterParams.module ||
      out.limit,
  )

  return {
    ok: true,
    query: out,
    rawQuery: trimmed,
    hasCriteria: true,
    hasFilterParams,
    ignoredParams,
  }
}

export function kbRobotsForSearch(opts: {
  rawQuery: Record<string, unknown>
  itemCount: number
  hasError: boolean
}): string {
  if (opts.hasError || opts.itemCount === 0) {
    const q = firstStr(opts.rawQuery.query).trim()
    if (q) return 'noindex,follow'
    const hasFilter = KB_FILTER_QUERY_KEYS.some((k) => k !== 'query' && Boolean(firstStr(opts.rawQuery[k]).trim()))
    if (hasFilter) return 'noindex,follow'
    if (opts.hasError) return 'noindex,follow'
    return 'index,follow'
  }
  const hasAnyParam = KB_FILTER_QUERY_KEYS.some((k) => Boolean(firstStr(opts.rawQuery[k]).trim()))
  return hasAnyParam ? 'noindex,follow' : 'index,follow'
}

export function isSafeKbReturnPath(v: unknown): v is string {
  if (typeof v !== 'string' || !v.startsWith('/') || v.startsWith('//')) return false
  if (v.includes('\\') || /[\u0000-\u001f]/.test(v)) return false
  const pathOnly = v.split('?')[0]?.split('#')[0] || ''
  if (pathOnly !== '/help' && !pathOnly.startsWith('/help/')) return false
  return !pathOnly.split('/').some((seg) => seg === '..')
}

export function buildKbPublicDetailPath(revisionId: string): string {
  if (!isKbUuid(revisionId)) return '/help'
  return `/help/revisions/${revisionId}`
}

export function buildKbPortalDetailPath(revisionId: string): string {
  if (!isKbUuid(revisionId)) return '/portal/help'
  return `/portal/help/revisions/${revisionId}`
}

export function buildKbSearchHref(basePath: string, query: Record<string, string>): string {
  const safeBase = basePath === '/portal/help' ? '/portal/help' : '/help'
  const params = new URLSearchParams()
  for (const key of KB_PUBLIC_SEARCH_KEYS) {
    const v = query[key]
    if (v) params.set(key, v)
  }
  const qs = params.toString()
  return qs ? `${safeBase}?${qs}` : safeBase
}

export function splitSnippetHighlight(snippet: unknown, query: unknown): KbSnippetSegment[] {
  const text = typeof snippet === 'string' ? snippet : ''
  const rawQ = (typeof query === 'string' ? query : '').trim()
  if (!text) return []
  if (!rawQ) return [{ text, hit: false }]
  const terms = Array.from(
    new Set(
      rawQ
        .split(/\s+/)
        .map((s) => s.trim().toLowerCase())
        .filter((s) => s.length > 0),
    ),
  ).sort((a, b) => b.length - a.length)
  if (!terms.length) return [{ text, hit: false }]

  const lower = text.toLowerCase()
  const segments: KbSnippetSegment[] = []
  let pos = 0
  let guard = 0
  while (pos < text.length && guard < 200) {
    guard++
    let bestIdx = -1
    let bestTerm = ''
    for (const term of terms) {
      const idx = lower.indexOf(term, pos)
      if (idx >= 0 && (bestIdx < 0 || idx < bestIdx || (idx === bestIdx && term.length > bestTerm.length))) {
        bestIdx = idx
        bestTerm = term
      }
    }
    if (bestIdx < 0) break
    if (bestIdx > pos) segments.push({ text: text.slice(pos, bestIdx), hit: false })
    segments.push({ text: text.slice(bestIdx, bestIdx + bestTerm.length), hit: true })
    pos = bestIdx + bestTerm.length
  }
  if (pos < text.length) segments.push({ text: text.slice(pos), hit: false })
  return segments.length ? segments.slice(0, 201) : [{ text, hit: false }]
}

const PRIVATE_LINK_PREFIXES = ['/api/v1/staff/', '/api/v1/internal/', '/staff/', '/internal/']

function isAllowedKbImgSrc(src: string, host?: string): boolean {
  const compact = src.trim().replace(/[\u0000-\u0020]+/g, '')
  const lower = compact.toLowerCase()
  if (!compact || lower.startsWith('data:') || lower.startsWith('javascript:')) return false
  if (PRIVATE_LINK_PREFIXES.some((p) => lower.startsWith(p))) return false
  if (compact.startsWith('/') && !compact.startsWith('//')) return true
  if (!/^https?:\/\/[^\s<>"']+$/i.test(compact)) return false
  if (!host) return false
  try {
    const u = new URL(compact)
    return u.hostname.toLowerCase() === host.toLowerCase()
  } catch {
    return false
  }
}

// 前端 DOM 白名单二次清洗（在服务端 sanitize_html 基础上叠加）：
// - 页面 H1 只显示 title，正文中 h1 降级为带样式的段落，避免出现双 H1；
// - 所有 a 强制 rel="noopener noreferrer nofollow"，外链 target="_blank"，禁止员工/内部接口链接；
// - img 仅放行本站相对路径或与当前站点同 hostname 的 http(s) 图，强制 referrerpolicy="no-referrer"。
export function sanitizeKbBodyHtml(rawHtml: unknown, opts: { host?: string } = {}): string {
  if (typeof rawHtml !== 'string' || !rawHtml) return ''
  const host = opts.host ? opts.host.trim().toLowerCase() : ''
  // 先降级 h1 为 p（避免页面出现两个 H1），再执行白名单清洗（清洗器本身只允许 h2~h4）
  const pre = rawHtml.replace(/<h1\b[^>]*>/gi, '<p>').replace(/<\/h1\s*>/gi, '</p>')
  let html = sanitizeRichHtml(pre)
  html = html.replace(/<\/?h1\b[^>]*>/gi, '')

  html = html.replace(/<img\b[^>]*>/gi, (tag) => {
    const m = tag.match(/\bsrc\s*=\s*("([^"]*)"|'([^']*)'|([^\s"'=<>`]+))/i)
    const src = m ? m[2] ?? m[3] ?? m[4] ?? '' : ''
    if (!isAllowedKbImgSrc(src, host)) return ''
    const cleanSrc = safeHref(src, { allowExternal: true, allowHash: false, allowMailTel: false })
    if (!cleanSrc) return ''
    const altM = tag.match(/\balt\s*=\s*("([^"]*)"|'([^']*)')/i)
    const alt = altM ? altM[2] ?? altM[3] ?? '' : ''
    const loadingM = tag.match(/\bloading\s*=\s*"lazy"/i)
    return `<img src="${escapeHtml(cleanSrc)}"${alt ? ` alt="${escapeHtml(alt)}"` : ''}${loadingM ? ' loading="lazy"' : ''} referrerpolicy="no-referrer">`
  })

  html = html.replace(/<a\b([^>]*)>([\s\S]*?)<\/a>/gi, (_match, attrSource: string, inner: string) => {
    const hrefM = attrSource.match(/\bhref\s*=\s*("([^"]*)"|'([^']*)')/i)
    const rawHref = hrefM ? hrefM[2] ?? hrefM[3] ?? '' : ''
    const lowerHref = rawHref.trim().toLowerCase()
    if (PRIVATE_LINK_PREFIXES.some((p) => lowerHref.startsWith(p))) return inner
    const href = safeHref(rawHref, { allowExternal: true, allowHash: true, allowMailTel: true })
    if (!href) return inner
    const isExternal = /^https?:\/\//i.test(href)
    const target = isExternal ? ' target="_blank"' : ''
    return `<a href="${escapeHtml(href)}"${target} rel="noopener noreferrer nofollow">${inner}</a>`
  })

  return html
}

export function prepareKbReaderBody(
  rawHtml: unknown,
  opts: { host?: string } = {},
): { html: string; toc: KbTocItem[] } {
  const clean = sanitizeKbBodyHtml(rawHtml, opts)
  const toc: KbTocItem[] = []
  let seq = 0
  const html = clean.replace(/<(h[23])\b([^>]*)>([\s\S]*?)<\/\1>/gi, (_m, tag: string, attrs: string, inner: string) => {
    const level = tag.toLowerCase() === 'h2' ? 2 : 3
    const text = stripHtml(inner)
    if (!text) return `<${tag}>${inner}</${tag}>`
    seq += 1
    const id = `kb-sec-${seq}`
    toc.push({ id, text, level })
    const withoutId = attrs.replace(/\s+id\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/gi, '')
    return `<${tag}${withoutId} id="${id}">${inner}</${tag}>`
  })
  return { html, toc }
}

function safeOrigin(origin: string): string {
  const clean = (origin || '').trim().replace(/\/+$/, '')
  if (!/^https?:\/\/[a-z0-9.:[\]-]+$/i.test(clean)) return ''
  return clean
}

export function buildKbListHead(opts: {
  siteName: string
  origin: string
  robots: string
  host: string
}): { title: string; meta: Array<{ name?: string; content?: string; property?: string }>; link: Array<{ rel: string; href: string }> } {
  const site = opts.siteName || opts.host || '帮助中心'
  const origin = safeOrigin(opts.origin)
  const title = `帮助中心 - ${site}`
  const description = `${site}帮助中心：检索产品使用说明、操作指南与常见问题解决方案。`
  const meta: Array<{ name?: string; content?: string; property?: string }> = [
    { name: 'description', content: description },
    { name: 'robots', content: opts.robots },
    { property: 'og:title', content: title },
    { property: 'og:description', content: description },
    { property: 'og:type', content: 'website' },
    { property: 'og:site_name', content: site },
  ]
  if (origin) meta.push({ property: 'og:url', content: `${origin}/help` })
  const link: Array<{ rel: string; href: string }> = origin
    ? [{ rel: 'canonical', href: `${origin}/help` }]
    : []
  return { title, meta, link }
}

export function buildKbDetailHead(opts: {
  title: string
  body: string
  siteName: string
  origin: string
  revisionId: string
  available: boolean
}): { title: string; meta: Array<{ name?: string; content?: string; property?: string }>; link: Array<{ rel: string; href: string }> } {
  const site = opts.siteName || '帮助中心'
  const origin = safeOrigin(opts.origin)
  if (!opts.available || !opts.title.trim()) {
    const title = `内容已下架或不存在 - ${site}`
    return {
      title,
      meta: [
        { name: 'robots', content: 'noindex,nofollow' },
        { property: 'og:title', content: title },
        { property: 'og:type', content: 'article' },
        { property: 'og:site_name', content: site },
      ],
      link: [],
    }
  }
  const title = `${opts.title.trim()} - ${site}`
  const desc = stripHtml(opts.body).slice(0, 150) || `${opts.title.trim()} - ${site}帮助中心公开文档`
  const url = origin && isKbUuid(opts.revisionId) ? `${origin}/help/revisions/${opts.revisionId}` : ''
  const meta: Array<{ name?: string; content?: string; property?: string }> = [
    { name: 'description', content: desc },
    { name: 'robots', content: 'index,follow' },
    { property: 'og:title', content: opts.title.trim() },
    { property: 'og:description', content: desc },
    { property: 'og:type', content: 'article' },
    { property: 'og:site_name', content: site },
  ]
  if (url) meta.push({ property: 'og:url', content: url })
  return {
    title,
    meta,
    link: url ? [{ rel: 'canonical', href: url }] : [],
  }
}

export function normalizeKbAttachments(raw: unknown): KbAttachmentItem[] {
  if (!Array.isArray(raw)) return []
  const out: KbAttachmentItem[] = []
  for (const item of raw) {
    if (!item || typeof item !== 'object' || Array.isArray(item)) continue
    const r = item as Record<string, unknown>
    const fileId = typeof r.file_id === 'string' ? r.file_id : ''
    if (!isKbUuid(fileId)) continue
    const sizeNum = typeof r.byte_size === 'number' && Number.isFinite(r.byte_size) && r.byte_size >= 0
      ? Math.floor(r.byte_size)
      : 0
    out.push({
      attachment_id: typeof r.attachment_id === 'string' ? r.attachment_id : '',
      file_id: fileId,
      title: typeof r.title === 'string' ? r.title : '',
      name: typeof r.name === 'string' && r.name ? r.name : typeof r.title === 'string' && r.title ? r.title : '未命名附件',
      media_type: typeof r.media_type === 'string' ? r.media_type : '',
      byte_size: sizeNum,
      binding_id: typeof r.binding_id === 'string' ? r.binding_id : null,
      downloadable: r.downloadable === true,
    })
  }
  return out
}

export function normalizeKbSearchItems(raw: unknown): KbSearchItem[] {
  if (!Array.isArray(raw)) return []
  const out: KbSearchItem[] = []
  for (const item of raw) {
    if (!item || typeof item !== 'object') continue
    const r = item as Record<string, unknown>
    if (typeof r.revision_id !== 'string' || !isKbUuid(r.revision_id)) continue
    out.push({
      revision_id: r.revision_id,
      title: typeof r.title === 'string' ? r.title : '',
      snippet: typeof r.snippet === 'string' ? r.snippet : '',
    })
  }
  return out
}

export function formatByteSize(n: number): string {
  if (!Number.isFinite(n) || n < 0) return '0 B'
  const bytes = Math.floor(n)
  if (bytes < 1024) return `${bytes} B`
  const kb = Math.floor((bytes + 512) / 1024)
  if (kb < 1024) return `${kb} KB`
  const wholeMb = Math.floor(bytes / (1024 * 1024))
  const frac = Math.floor(((bytes % (1024 * 1024)) * 10) / (1024 * 1024))
  return frac > 0 ? `${wholeMb}.${frac} MB` : `${wholeMb} MB`
}

export function formatKbDateTime(iso: string | null | undefined): string {
  if (!iso) return ''
  const t = Date.parse(iso)
  if (Number.isNaN(t)) return ''
  const shifted = new Date(t + 8 * 3600 * 1000)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${shifted.getUTCFullYear()}-${pad(shifted.getUTCMonth() + 1)}-${pad(shifted.getUTCDate())} ${pad(shifted.getUTCHours())}:${pad(shifted.getUTCMinutes())}:${pad(shifted.getUTCSeconds())}+08:00`
}

export function extractProductOptionsFromRender(renderData: unknown): KbProductOption[] {
  if (!renderData || typeof renderData !== 'object') return []
  const blocks = (renderData as Record<string, unknown>).blocks
  if (!Array.isArray(blocks)) return []
  const out: KbProductOption[] = []
  for (const b of blocks) {
    if (!b || typeof b !== 'object') continue
    const comp = String((b as Record<string, unknown>).component || '').toLowerCase()
    if (!['product_list', 'product_library', 'products', 'product_grid'].includes(comp)) continue
    const props = (b as Record<string, unknown>).props as Record<string, unknown> | undefined
    if (!props || typeof props !== 'object') continue
    const rawItems = Array.isArray(props.items) ? props.items : Array.isArray(props.products) ? props.products : []
    for (const item of rawItems) {
      if (!item || typeof item !== 'object') continue
      const r = item as Record<string, unknown>
      const id = isKbUuid(r.product_id) ? r.product_id : isKbUuid(r.id) ? r.id : ''
      if (!id) continue
      const status = typeof r.status === 'string' ? r.status.toLowerCase() : ''
      if (['archived', 'off_shelf', 'offline', 'disabled'].includes(status)) continue
      const name = typeof r.name === 'string' && r.name.trim() ? r.name.trim() : typeof r.title === 'string' ? r.title.trim() : ''
      if (!name) continue
      if (!out.some((x) => x.id === id)) out.push({ id, name })
    }
  }
  return out
}

export function parseContentDispositionFilename(cd: string | null | undefined, fallback: string): string {
  const safeFallback = (fallback || '附件下载').replace(/[\\/:*?"<>|\r\n]+/g, '_').trim() || '附件下载'
  if (!cd || typeof cd !== 'string') return safeFallback
  const star = cd.match(/filename\*\s*=\s*(?:UTF-8|utf-8)''([^;]+)/)
  if (star && star[1]) {
    try {
      const decoded = decodeURIComponent(star[1].trim())
      const clean = decoded.replace(/[\\/:*?"<>|\r\n]+/g, '_').trim()
      if (clean) return clean
    } catch {
      // 继续尝试普通 filename
    }
  }
  const plain = cd.match(/filename\s*=\s*(?:"([^"]*)"|([^;\s]+))/)
  const raw = plain ? plain[1] ?? plain[2] ?? '' : ''
  const clean = raw.replace(/[\\/:*?"<>|\r\n]+/g, '_').trim()
  return clean || safeFallback
}

export interface DescribeKbErrorInput {
  status?: number
  code?: string
  message?: string
  errors?: unknown
  retryAfter?: string | number | null
}

function extractField(errors: unknown): string | null {
  if (!Array.isArray(errors)) return null
  for (const e of errors) {
    if (e && typeof e === 'object' && typeof (e as Record<string, unknown>).field === 'string') {
      return (e as Record<string, unknown>).field as string
    }
  }
  return null
}

function parseRetryAfter(raw: string | number | null | undefined): number {
  if (typeof raw === 'number' && Number.isFinite(raw) && raw > 0) return Math.min(Math.ceil(raw), 3600)
  if (typeof raw === 'string' && raw.trim()) {
    const n = Number(raw.trim())
    if (Number.isInteger(n) && n > 0) return Math.min(n, 3600)
    const t = Date.parse(raw)
    if (!Number.isNaN(t)) {
      const secs = Math.ceil((t - Date.now()) / 1000)
      if (secs > 0) return Math.min(secs, 3600)
    }
  }
  return 60
}

export async function requestKbJson(
  url: string,
  init: { method?: string; headers?: Record<string, string>; body?: string; signal?: AbortSignal } = {},
  fetchImpl?: typeof fetch,
): Promise<{ status: number; body: Record<string, unknown> | null; retryAfter: string | null }> {
  const f = fetchImpl || ((u: string, i?: RequestInit) => globalThis.fetch(u, i))
  try {
    const res = await f(url, {
      method: init.method || 'GET',
      credentials: 'include',
      cache: 'no-store',
      headers: init.headers,
      body: init.body,
      signal: init.signal,
    })
    let body: Record<string, unknown> | null = null
    try {
      const parsed = await res.json()
      if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) body = parsed as Record<string, unknown>
    } catch {
      body = null
    }
    return { status: res.status, body, retryAfter: res.headers.get('retry-after') }
  } catch (err) {
    if (err instanceof Error && err.name === 'AbortError') throw err
    return { status: 503, body: { code: 'NETWORK_ERROR', message: '网络连接异常，请稍后重试' }, retryAfter: null }
  }
}

export function toKbErrorInput(err: unknown, defaultStatus = 503): DescribeKbErrorInput {
  if (!err || typeof err !== 'object') return { status: defaultStatus, code: 'NETWORK_ERROR', message: '网络连接异常，请稍后重试' }
  const e = err as Record<string, unknown>
  const resp = (e.response && typeof e.response === 'object' ? e.response : {}) as Record<string, unknown>
  const status = Number(e.status ?? e.statusCode ?? resp.status ?? defaultStatus)
  const data = (e.data && typeof e.data === 'object' ? e.data : resp._data && typeof resp._data === 'object' ? resp._data : {}) as Record<string, unknown>
  return {
    status: Number.isFinite(status) && status > 0 ? status : defaultStatus,
    code: typeof data.code === 'string' ? data.code : '',
    message: typeof data.message === 'string' ? data.message : err instanceof Error ? err.message : '',
    errors: data.errors,
    retryAfter: typeof data.retryAfter === 'string' || typeof data.retryAfter === 'number' ? data.retryAfter : null,
  }
}

export function describeKbError(
  input: DescribeKbErrorInput,
  ctx: { api: '012' | '013' | '014' | '070' | '015' | '016' | '017'; portal?: boolean } ,
): KbErrorView {
  const status = Number(input.status || 0)
  const code = input.code || ''
  const base: KbErrorView = {
    status,
    code,
    title: '操作未完成',
    hint: input.message && input.message.trim() ? input.message : '请稍后重试',
    kind: 'validation',
    clearReader: false,
    retryable: false,
    refreshReader: false,
    focusSearch: false,
    retryAfterSecs: null,
    field: extractField(input.errors),
  }

  if (code === 'ORIGIN_FORBIDDEN' || (status === 403 && code === 'FORBIDDEN_HOST')) {
    return {
      ...base,
      status: 404,
      kind: 'forbidden',
      title: '站点未开通',
      hint: '当前访问域名未在本平台登记或未通过核验，不会展示其他站点的帮助内容。',
      retryable: false,
    }
  }
  if (code === 'SITE_UNAVAILABLE' || status === 409 && code.startsWith('SITE_')) {
    return {
      ...base,
      status: 503,
      kind: 'site-unavailable',
      title: '站点当前暂不可用',
      hint: input.message || '站点处于停用或未发布状态，请稍后再访问。',
      retryable: true,
    }
  }
  if ((ctx.portal && (status === 401 || code === 'PORTAL_LOGIN_REQUIRED' || code === 'UNAUTHORIZED'))) {
    return {
      ...base,
      status: 401,
      kind: 'login-required',
      title: '登录状态已失效',
      hint: '请重新登录客户中心后查看企业资料。',
      clearReader: true,
    }
  }
  if (code === '11_013_KB_UNAVAILABLE' || code === '11_016_KB_UNAVAILABLE' || ((ctx.api === '013' || ctx.api === '016') && (status === 404 || status === 422 && /KB_UNAVAILABLE/.test(code)))) {
    const isPortal = ctx.api === '016' || ctx.portal
    return {
      ...base,
      status: isPortal ? 422 : 404,
      kind: 'unavailable',
      title: isPortal ? '该资料当前不可查看' : '该内容已下架、替换或当前不可查看',
      hint: isPortal
        ? '该资料当前不可查看（可能已超出当前企业服务范围或已更新下架）。'
        : '您查看的内容可能已下架、被新版本替换或撤回公开授权，请返回帮助中心查看最新内容。',
      clearReader: true,
    }
  }
  if (code === '11_014_USAGE_SCOPE' || code === '11_017_USAGE_SCOPE' || (ctx.api === '014' || ctx.api === '017') && code.includes('USAGE_SCOPE')) {
    const isPortal = ctx.api === '017' || ctx.portal
    return {
      ...base,
      kind: 'usage-expired',
      title: isPortal ? '反馈凭证已失效或与当前阅读/站点不匹配' : '本次阅读的反馈凭证已失效，请刷新正文后重试',
      hint: isPortal
        ? '若刚切换过企业，请在新企业资料下重新阅读后反馈；否则点击刷新正文获取新凭证。'
        : '点击下方「刷新正文」获取新的阅读凭证，已输入的纠错内容会为您保留。',
      refreshReader: true,
    }
  }
  if (code === '11_070_FILE_HIDDEN' || (ctx.api === '070' && status === 404)) {
    return {
      ...base,
      status: 404,
      kind: 'file-hidden',
      title: '该附件当前不可下载（可能已更新或撤回）',
      hint: '正在核对正文与附件最新状态，请勿重复点击。',
      clearReader: false,
    }
  }
  if (code === '11_070_DOWNLOAD_LIMIT' || (ctx.api === '070' && status === 429)) {
    return {
      ...base,
      status: 429,
      kind: 'rate-limited',
      title: '下载请求过于频繁',
      hint: '已达到当前附件的下载频率限制，请倒计时结束后再试（系统不会自动重发）。',
      retryAfterSecs: parseRetryAfter(input.retryAfter),
    }
  }
  if (code === '11_012_CURSOR' || code === '11_015_CURSOR') {
    return {
      ...base,
      kind: 'validation',
      title: '分页位置已失效',
      hint: '检索条件或分页游标已变化，请回到第一页重新检索。',
      retryable: true,
      focusSearch: false,
    }
  }
  if (
    code === '11_012_SEARCH_EMPTY' ||
    code === '11_015_SEARCH_EMPTY' ||
    code === 'LOCAL_SEARCH_EMPTY'
  ) {
    return {
      ...base,
      kind: 'empty-input',
      title: '请输入有效的检索关键词',
      hint: '关键词不能为空或全部为空白字符（1~120 字）。',
      focusSearch: true,
      field: 'query',
    }
  }
  if (code === 'CSRF_REQUIRED') {
    return { ...base, kind: 'validation', title: '安全校验令牌未就绪', hint: '安全校验令牌未就绪，请点击重试或刷新页面后再提交。', retryable: true, field: null }
  }
  if (code === 'LOCAL_SEARCH_TOO_LONG' || code === 'INVALID_FIELD' || code === 'LOCAL_FILTER_INVALID' || code.includes('_FILTER')) {
    const field = base.field || (code === 'INVALID_FIELD' || code.startsWith('LOCAL_') ? 'query' : null)
    return {
      ...base,
      kind: 'validation',
      title: '输入内容不符合要求',
      hint: input.message || '请检查检索关键词（1~120 字）与筛选条件后重试。',
      focusSearch: field === 'query',
      field,
    }
  }
  if (code === 'CSRF_TOKEN_INVALID' || code === 'CSRF_INVALID' || (status === 403 && code.includes('CSRF'))) {
    return {
      ...base,
      status: 403,
      kind: 'usage-expired',
      title: '安全校验令牌已过期',
      hint: '请刷新页面或点击重试以获取新的安全校验令牌后再提交。',
      retryable: true,
      refreshReader: ctx.api === '017',
    }
  }
  if (code === 'UPSTREAM_UNAVAILABLE' || code === 'NETWORK_ERROR' || status === 503 || status === 502 || status === 504 || status === 0) {
    return {
      ...base,
      status: status || 503,
      kind: 'network',
      title: ctx.api === '070' ? '附件下载服务连接异常' : '服务暂时不可用',
      hint: '网络或服务暂时不可用，请稍后重试。本次请求未确认结果，不会重复提交。',
      retryable: true,
    }
  }
  if (status === 403) {
    return {
      ...base,
      kind: 'forbidden',
      title: '当前账号无权访问',
      hint: input.message || '请确认当前企业上下文与成员权限。',
      retryable: false,
    }
  }
  return { ...base, retryable: status >= 500 }
}

// 游标与上下文纯函数（UI-11-07 切企业清空、防慢响应覆盖）
export function nextKbEpoch(cur: number): number {
  return (Number.isInteger(cur) && cur >= 0 ? cur : 0) + 1
}

export function kbContextKey(ctx: { customer_id?: string | null; member_id?: string | null; site_id?: string | null } | null): string | null {
  if (!ctx || !ctx.customer_id) return null
  return `${ctx.customer_id}|${ctx.member_id || ''}|${ctx.site_id || ''}`
}

export function shouldResetKbForContext(prevKey: string | null, nextKey: string | null): boolean {
  if (!prevKey || !nextKey) return false
  return prevKey !== nextKey
}

export function isKbResponseCurrent(opts: {
  reqEpoch: number
  curEpoch: number
  reqCustomerId: string | null
  curCustomerId: string | null
  aborted?: boolean
}): boolean {
  if (opts.aborted) return false
  if (opts.reqEpoch !== opts.curEpoch) return false
  if ((opts.reqCustomerId || null) !== (opts.curCustomerId || null)) return false
  return true
}
