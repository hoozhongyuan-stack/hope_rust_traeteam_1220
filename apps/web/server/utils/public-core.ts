// 服务端 BFF 核心逻辑（不直连数据库、不持有密钥，只调用明确公开的 API 契约）
// 契约依据：API-01-001/002/003/004/006/007/008/025/029、docs/TECH.md §12.2
import type {
  PageResolution,
  PublicFormDefinition,
  PublicSubmitResult,
  RenderData,
  SearchItem,
  SearchResponse,
  Terminal,
} from '../../shared/types/cms'
import { isSafeInternalPath, safeHref, stripHtml } from '../../shared/utils/html'
import { normalizeFormFields, validateFormValues } from '../../shared/utils/form'
import { collectFormIds, normalizeBlocks, str } from '../../shared/utils/snapshot'

export type FetchLike = typeof fetch

export interface BackendResult {
  status: number
  body: Record<string, unknown> | null
  headers: {
    date?: string
    retryAfter?: string
    etag?: string
    setCookie?: string
  }
  transportError?: boolean
}

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

export function newRequestId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') return crypto.randomUUID()
  return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, (c) => {
    const r = (Math.random() * 16) | 0
    return (c === 'x' ? r : (r & 0x3) | 0x8).toString(16)
  })
}

export function resolveHostFromHeaders(
  headers: Record<string, string | string[] | undefined>,
  trustProxy = false,
): string {
  const first = (v: string | string[] | undefined): string => (Array.isArray(v) ? v[0] || '' : v || '')
  let raw = first(headers['host']).trim()
  if (trustProxy) {
    const fwd = first(headers['x-forwarded-host']).split(',')[0]?.trim()
    if (fwd) raw = fwd
  }
  raw = raw.toLowerCase().replace(/\.$/, '')
  let host = raw
  if (raw.startsWith('[')) {
    const m = raw.match(/^\[([^\]]+)\](?::\d+)?$/)
    host = m ? m[1]! : raw
  } else {
    const colon = raw.indexOf(':')
    if (colon >= 0) {
      const port = raw.slice(colon + 1)
      if (!/^\d{1,5}$/.test(port)) return ''
      host = raw.slice(0, colon)
    }
  }
  if (!host || host.length > 253) return ''
  if (!/^[a-z0-9.:-]+$/.test(host)) return ''
  return host
}

export function resolveTerminal(
  userAgent: string | undefined,
  queryTerminal?: unknown,
): Terminal {
  if (queryTerminal === 'pc' || queryTerminal === 'h5') return queryTerminal
  const ua = (userAgent || '').toLowerCase()
  if (/mobile|android|iphone|ipod|windows phone|harmonyos|micromessenger/.test(ua)) return 'h5'
  return 'pc'
}

export function resolveProto(headers: Record<string, string | string[] | undefined>, trustProxy = false): string {
  const first = (v: string | string[] | undefined): string => (Array.isArray(v) ? v[0] || '' : v || '')
  if (trustProxy) {
    const p = first(headers['x-forwarded-proto']).split(',')[0]?.trim().toLowerCase()
    if (p === 'https' || p === 'http') return p
  }
  return 'http'
}

export async function backendFetch(
  apiBaseUrl: string,
  path: string,
  options: {
    method?: string
    query?: Record<string, string | number | undefined>
    body?: unknown
    headers?: Record<string, string>
    fetchImpl?: FetchLike
    timeoutMs?: number
  } = {},
): Promise<BackendResult> {
  const base = apiBaseUrl.replace(/\/+$/, '')
  const url = new URL(`${base}${path.startsWith('/') ? path : '/' + path}`)
  for (const [k, v] of Object.entries(options.query || {})) {
    if (v !== undefined && v !== '') url.searchParams.set(k, String(v))
  }
  const f = options.fetchImpl || fetch
  const headers: Record<string, string> = {
    Accept: 'application/json',
    'X-Request-ID': newRequestId(),
    ...(options.headers || {}),
  }
  const init: RequestInit = {
    method: options.method || 'GET',
    headers,
    signal: AbortSignal.timeout(options.timeoutMs ?? 8000),
  }
  if (options.body !== undefined) {
    headers['Content-Type'] = 'application/json'
    init.body = JSON.stringify(options.body)
  }
  try {
    const res = await f(url.toString(), init)
    const text = await res.text()
    let body: Record<string, unknown> | null = null
    try {
      const parsed = JSON.parse(text)
      if (parsed && typeof parsed === 'object') body = parsed as Record<string, unknown>
    } catch {
      body = null
    }
    return {
      status: res.status,
      body,
      headers: {
        date: res.headers.get('date') || undefined,
        retryAfter: res.headers.get('retry-after') || undefined,
        etag: res.headers.get('etag') || undefined,
        setCookie: res.headers.get('set-cookie') || undefined,
      },
    }
  } catch {
    return {
      status: 503,
      body: { code: 'UPSTREAM_UNAVAILABLE', message: '后端服务暂不可用' },
      headers: {},
      transportError: true,
    }
  }
}

function errorCode(body: Record<string, unknown> | null): string {
  return body && typeof body.code === 'string' ? body.code : ''
}

export async function fetchRender(
  apiBaseUrl: string,
  host: string,
  path: string,
  terminal: Terminal,
  fetchImpl?: FetchLike,
): Promise<PageResolution> {
  const cleanPath = (path.split('?')[0] || '/').trim() || '/'
  const res = await backendFetch(apiBaseUrl, '/api/v1/internal/site/render', {
    query: { host, path: cleanPath, terminal },
    fetchImpl,
  })
  const data = res.body && res.body.data && typeof res.body.data === 'object' ? (res.body.data as Record<string, unknown>) : null
  if (res.status === 200 && data && typeof data.release_id === 'string') {
    const render: RenderData = {
      release_id: data.release_id,
      title: str(data.title, 200),
      blocks: Array.isArray(data.blocks) ? data.blocks : [],
      seo: data.seo && typeof data.seo === 'object' && !Array.isArray(data.seo) ? (data.seo as RenderData['seo']) : {},
    }
    return { kind: 'ok', host, path: cleanPath, terminal, data: render, serverDate: res.headers.date }
  }
  const code = errorCode(res.body)
  if (res.transportError || res.status >= 500 || res.status === 503) {
    return {
      kind: 'upstream_error',
      host,
      path: cleanPath,
      terminal,
      httpStatus: 503,
      code: 'UPSTREAM_UNAVAILABLE',
      message: '内容服务暂时不可用，请稍后重试',
    }
  }
  if (code === '01_001_PAGE' || res.status === 404) {
    return {
      kind: 'page_unavailable',
      host,
      path: cleanPath,
      terminal,
      httpStatus: 404,
      code: code || '01_001_PAGE',
      message: '页面不存在或已下架',
    }
  }
  if (code === '01_001_SITE' || res.status === 422 || res.status === 403) {
    return {
      kind: 'site_unavailable',
      host,
      path: cleanPath,
      terminal,
      httpStatus: 503,
      code: code || '01_001_SITE',
      message: '站点暂未开放访问',
    }
  }
  return {
    kind: 'page_unavailable',
    host,
    path: cleanPath,
    terminal,
    httpStatus: 404,
    code: code || '01_001_PAGE',
    message: '页面不可公开访问',
  }
}

export async function fetchRenderWithHomeChrome(
  apiBaseUrl: string,
  host: string,
  path: string,
  terminal: Terminal,
  fetchImpl?: FetchLike,
): Promise<PageResolution> {
  const main = await fetchRender(apiBaseUrl, host, path, terminal, fetchImpl)
  if (main.kind === 'ok' && path !== '/') {
    const home = await fetchRender(apiBaseUrl, host, '/', terminal, fetchImpl)
    if (home.kind === 'ok') return { ...main, data: { ...main.data, seo: { ...home.data.seo, ...main.data.seo } } }
  }
  if (main.kind === 'page_unavailable') {
    const home = await fetchRender(apiBaseUrl, host, '/', terminal, fetchImpl)
    if (home.kind === 'ok') return { ...main, home: home.data }
  }
  return main
}

export async function listPublishedSitemapUrls(
  apiBaseUrl: string,
  host: string,
  fetchImpl?: FetchLike,
): Promise<Array<{ path: string; title: string }>> {
  const home = await fetchRender(apiBaseUrl, host, '/', 'pc', fetchImpl)
  if (home.kind !== 'ok') return []
  const candidates = extractCandidatePaths(home.data)
  const out: Array<{ path: string; title: string }> = []
  for (const p of candidates) {
    const r = p === '/' ? home : await fetchRender(apiBaseUrl, host, p, 'pc', fetchImpl)
    if (r.kind !== 'ok') continue
    const seo = r.data.seo || {}
    if (seo.indexable === false || String(seo.robots || '').toLowerCase().includes('noindex')) continue
    if (seo.audience && seo.audience !== 'public') continue
    out.push({ path: p, title: r.data.title || p })
  }
  return out
}

// 仅收集当前站点已发布快照中的 form_id（本页区块 + 全站页头页脚区块），杜绝跨站表单嵌套
export function allowedFormIdsFromSnapshots(pageRender: RenderData | null, homeRender: RenderData | null): string[] {
  const ids = new Set<string>()
  if (pageRender) {
    for (const id of collectFormIds(normalizeBlocks(pageRender.blocks, 'pc'))) ids.add(id)
    for (const id of collectFormIds(normalizeBlocks(pageRender.blocks, 'h5'))) ids.add(id)
  }
  if (homeRender) {
    const homeBlocks = normalizeBlocks(homeRender.blocks).filter((b) =>
      ['site_header', 'header', 'nav', 'navbar', 'site_footer', 'footer', 'form_block', 'portal_entry'].includes(b.component),
    )
    for (const id of collectFormIds(homeBlocks)) ids.add(id)
    if (Array.isArray(homeRender.seo.public_forms)) {
      for (const v of homeRender.seo.public_forms) if (typeof v === 'string' && UUID_RE.test(v)) ids.add(v.toLowerCase())
    }
  }
  if (pageRender && Array.isArray(pageRender.seo.public_forms)) {
    for (const v of pageRender.seo.public_forms) if (typeof v === 'string' && UUID_RE.test(v)) ids.add(v.toLowerCase())
  }
  return [...ids]
}

async function verifySiteAndForm(
  apiBaseUrl: string,
  host: string,
  formId: string,
  pagePath: string,
  terminal: Terminal,
  fetchImpl?: FetchLike,
): Promise<{ allowed: boolean; status: number; code: string; message: string }> {
  if (!UUID_RE.test(formId)) {
    return { allowed: false, status: 422, code: 'INVALID_FIELD', message: '表单编号格式无效' }
  }
  const cleanPage = isSafeInternalPath(pagePath) ? pagePath.split('?')[0]! : '/'
  const pageRender = await fetchRender(apiBaseUrl, host, cleanPage, terminal, fetchImpl)
  let homeRender: RenderData | null = null
  if (cleanPage !== '/') {
    const home = await fetchRender(apiBaseUrl, host, '/', terminal, fetchImpl)
    if (home.kind === 'ok') homeRender = home.data
  } else if (pageRender.kind === 'ok') {
    homeRender = pageRender.data
  }
  // 关键边界：后端 render_page 仅对 status='active' 返回 200，因此可同时拦截 maintenance/disabled/draft/未知域名
  if (pageRender.kind === 'site_unavailable' || (pageRender.kind !== 'ok' && !homeRender)) {
    return { allowed: false, status: 409, code: '01_003_FORM', message: '表单未开放：站点当前未开放访问' }
  }
  const allowedSet = new Set(allowedFormIdsFromSnapshots(pageRender.kind === 'ok' ? pageRender.data : null, homeRender))
  // 本站其他已发布公开页（如同站 /news 页的资料表单通过 ?form_id= 在 /contact 打开）也属于本站已发布表单集合
  if (!allowedSet.has(formId.toLowerCase()) && homeRender) {
    const extraPaths = extractCandidatePaths(homeRender).filter((p) => p !== '/' && p !== cleanPage).slice(0, 12)
    const extraRenders = await Promise.all(extraPaths.map((p) => fetchRender(apiBaseUrl, host, p, 'pc', fetchImpl)))
    for (const r of extraRenders) {
      if (r.kind !== 'ok') continue
      for (const id of collectFormIds(normalizeBlocks(r.data.blocks, 'pc'))) allowedSet.add(id)
      for (const id of collectFormIds(normalizeBlocks(r.data.blocks, 'h5'))) allowedSet.add(id)
    }
  }
  if (!allowedSet.has(formId.toLowerCase())) {
    return { allowed: false, status: 403, code: '01_004_SITE', message: '该表单不属于当前站点已发布页面' }
  }
  return { allowed: true, status: 200, code: 'OK', message: 'OK' }
}

export async function getPublicFormForSite(
  apiBaseUrl: string,
  params: { host: string; formId: string; pagePath: string; terminal?: Terminal; fetchImpl?: FetchLike },
): Promise<{ status: number; body: Record<string, unknown>; retryAfter?: string }> {
  const guard = await verifySiteAndForm(
    apiBaseUrl,
    params.host,
    params.formId,
    params.pagePath,
    params.terminal || 'pc',
    params.fetchImpl,
  )
  if (!guard.allowed) {
    return { status: guard.status, body: { code: guard.code, message: guard.message, data: null } }
  }
  const res = await backendFetch(apiBaseUrl, `/api/v1/public/forms/${encodeURIComponent(params.formId)}`, {
    fetchImpl: params.fetchImpl,
  })
  const data = res.body && res.body.data && typeof res.body.data === 'object' ? (res.body.data as Record<string, unknown>) : null
  if (res.status === 200 && data) {
    const normalized: PublicFormDefinition = {
      revision: typeof data.revision === 'number' ? data.revision : 1,
      fields: normalizeFormFields(data.fields),
      consent: typeof data.consent === 'string' ? data.consent : undefined,
    }
    return { status: 200, body: { code: 'OK', message: '成功', data: normalized }, retryAfter: res.headers.retryAfter }
  }
  return {
    status: res.status === 200 ? 502 : res.status,
    body: { code: errorCode(res.body) || 'UPSTREAM_ERROR', message: (res.body?.message as string) || '表单加载失败', data: null },
    retryAfter: res.headers.retryAfter,
  }
}

function sameOriginHostname(originOrReferer: string): string | null {
  try {
    const u = new URL(originOrReferer)
    if (u.protocol !== 'http:' && u.protocol !== 'https:') return null
    return u.hostname.toLowerCase()
  } catch {
    return null
  }
}

export async function submitPublicFormForSite(
  apiBaseUrl: string,
  params: {
    host: string
    formId: string
    originHeader?: string
    refererHeader?: string
    idempotencyKey?: string
    body: unknown
    fetchImpl?: FetchLike
  },
): Promise<{ status: number; body: Record<string, unknown>; retryAfter?: string }> {
  if (params.originHeader) {
    const oh = sameOriginHostname(params.originHeader)
    if (!oh || oh !== params.host.toLowerCase()) {
      return { status: 403, body: { code: '01_025_ORIGIN', message: '提交来源站点与当前域名不符', data: null } }
    }
  } else if (params.refererHeader) {
    const rh = sameOriginHostname(params.refererHeader)
    if (!rh || rh !== params.host.toLowerCase()) {
      return { status: 403, body: { code: '01_025_ORIGIN', message: '提交来源页面与当前域名不符', data: null } }
    }
  }

  const key = (params.idempotencyKey || '').trim()
  if (!key || key.length > 96) {
    return { status: 400, body: { code: 'BAD_REQUEST', message: '写操作必须携带有效 Idempotency-Key（≤96字符）', data: null } }
  }

  const body = (params.body && typeof params.body === 'object' && !Array.isArray(params.body) ? params.body : null) as Record<string, unknown> | null
  if (!body) return { status: 400, body: { code: 'BAD_REQUEST', message: '请求体格式非法', data: null } }
  const revision = body.revision
  if (typeof revision !== 'number' || !Number.isInteger(revision) || revision < 1) {
    return { status: 422, body: { code: 'INVALID_FIELD', message: '表单版本无效', errors: [{ field: 'revision', message: '表单版本无效' }], data: null } }
  }
  if (body.consent !== true) {
    return { status: 422, body: { code: 'INVALID_FIELD', message: '需同意授权', errors: [{ field: 'consent', message: '需同意授权' }], data: null } }
  }
  if (!body.payload || typeof body.payload !== 'object' || Array.isArray(body.payload)) {
    return { status: 422, body: { code: 'INVALID_FIELD', message: 'payload 必须为对象', errors: [{ field: 'payload', message: 'payload 必须为对象' }], data: null } }
  }

  // 站点运行态与表单归属校验（在调用后端写入前完成，维护/停用/跨站一律不写入后端）
  const pagePath = typeof body.page_path === 'string' ? body.page_path : '/'
  const guard = await verifySiteAndForm(apiBaseUrl, params.host, params.formId, pagePath, 'pc', params.fetchImpl)
  if (!guard.allowed) {
    return { status: guard.status, body: { code: guard.code, message: guard.message, data: null } }
  }

  // 表单版本有效性复核 + 字段校验：提交前再读一次最新 active 表单，避免向已停用/升级版本发无效请求
  const latest = await backendFetch(apiBaseUrl, `/api/v1/public/forms/${encodeURIComponent(params.formId)}`, { fetchImpl: params.fetchImpl })
  if (latest.status === 200 && latest.body?.data && typeof latest.body.data === 'object') {
    const d = latest.body.data as Record<string, unknown>
    if (typeof d.revision === 'number' && d.revision !== revision) {
      return {
        status: 409,
        body: { code: '01_004_REVISION', message: '表单已升级', data: null },
      }
    }
    if (Array.isArray(d.fields)) {
      const fields = normalizeFormFields(d.fields)
      const consentField = fields.find((f) => f.type === 'consent')
      const vals = { ...(body.payload as Record<string, unknown>) }
      if (consentField && vals[consentField.key] === undefined && body.consent === true) vals[consentField.key] = 'true'
      const errs = validateFormValues(fields, vals, body.consent === true, {
        challenge: typeof body.challenge === 'string' ? body.challenge : '',
        challengeRequired: false,
      })
      const keys = Object.keys(errs)
      if (keys.length > 0) {
        return {
          status: 422,
          body: {
            code: 'INVALID_FIELD',
            message: '业务参数校验失败',
            errors: keys.map((k) => ({ field: k, message: errs[k] })),
            data: null,
          },
        }
      }
    }
  }

  const cleanAttribution: Record<string, string | number> = {}
  if (body.attribution && typeof body.attribution === 'object' && !Array.isArray(body.attribution)) {
    let count = 0
    for (const [k, v] of Object.entries(body.attribution as Record<string, unknown>)) {
      if (count >= 40 || k.length > 64) continue
      if (k === 'campaign_id' && !(typeof v === 'string' && UUID_RE.test(v))) continue
      if (typeof v === 'string' || (typeof v === 'number' && Number.isFinite(v))) {
        const val = typeof v === 'string' ? v.replace(/[\u0000-\u001f]/g, '').slice(0, k === 'channel' ? 64 : 300) : v
        cleanAttribution[k] = val
        count++
      }
    }
  }

  // 未核验文件字段（API-01-026~028 未开放）绝不允许把 file_id 等引用写入提交
  const safePayload: Record<string, unknown> = {}
  const fileKeys = new Set<string>()
  if (latest.status === 200 && latest.body?.data && typeof latest.body.data === 'object') {
    const rawFields = (latest.body.data as Record<string, unknown>).fields
    if (Array.isArray(rawFields)) {
      for (const f of normalizeFormFields(rawFields)) if (f.type === 'file') fileKeys.add(f.key)
    }
  }
  for (const [k, v] of Object.entries(body.payload as Record<string, unknown>)) {
    if (!fileKeys.has(k) && k !== '__proto__' && k !== 'constructor' && k !== 'prototype') safePayload[k] = v
  }

  // PublicSubmit 为 deny_unknown_fields：只转发契约五个字段，绝不附带 page_path 等自定义键
  const upstreamBody: Record<string, unknown> = {
    revision,
    payload: safePayload,
    consent: true,
  }
  if (Object.keys(cleanAttribution).length) upstreamBody.attribution = cleanAttribution
  if (typeof body.challenge === 'string' && body.challenge.trim()) upstreamBody.challenge = body.challenge.trim().slice(0, 256)

  const res = await backendFetch(apiBaseUrl, `/api/v1/public/forms/${encodeURIComponent(params.formId)}/submissions`, {
    method: 'POST',
    headers: {
      'Idempotency-Key': key,
      'If-Match': `"${revision}"`,
      // 不转发浏览器 staff/customer Cookie，避免公开匿名提交被会话 CSRF 拦截
    },
    body: upstreamBody,
    fetchImpl: params.fetchImpl,
  })
  const data = res.body && res.body.data && typeof res.body.data === 'object' ? (res.body.data as Record<string, unknown>) : null
  if (res.status === 200 && data && typeof data.receipt === 'string') {
    const result: PublicSubmitResult = {
      receipt: data.receipt.slice(0, 64),
      message: str(data.message, 200) || '提交成功',
    }
    return { status: 200, body: { code: 'OK', message: '成功', data: result } }
  }
  const code = errorCode(res.body) || 'UPSTREAM_ERROR'
  const rawErrors = res.body && Array.isArray(res.body.errors) ? res.body.errors : []
  const errors = rawErrors
    .filter((e): e is Record<string, unknown> => Boolean(e) && typeof e === 'object')
    .slice(0, 30)
    .map((e) => ({
      field: typeof e.field === 'string' ? e.field : 'payload',
      message: typeof e.message === 'string' ? e.message : '字段校验未通过',
      ...(typeof e.row === 'number' ? { row: e.row } : {}),
    }))
  const errBody: Record<string, unknown> = {
    code,
    message: str(res.body?.message, 200) || (res.status === 429 ? '提交过于频繁，请稍后重试' : '提交失败，请稍后重试'),
    data: null,
  }
  if (errors.length) errBody.errors = errors
  return { status: res.status || 502, body: errBody, retryAfter: res.headers.retryAfter }
}

// 访问事件与访客会话按正式契约尽力登记，失败不影响阅读（UI-01-01）
export async function reportPublicVisit(
  apiBaseUrl: string,
  params: { host: string; body: unknown; fetchImpl?: FetchLike },
): Promise<{ status: number; body: Record<string, unknown> }> {
  const b = params.body && typeof params.body === 'object' ? (params.body as Record<string, unknown>) : {}
  const eventKey = str(b.event_key, 96)
  const path = str(b.path, 512)
  const kind = str(b.kind, 32) || 'visit'
  if (!eventKey || !path.startsWith('/')) {
    return { status: 422, body: { code: '01_005_EVENT', message: '事件参数无效' } }
  }
  const body: Record<string, unknown> = { event_key: eventKey, path, kind }
  if (typeof b.campaign_id === 'string' && UUID_RE.test(b.campaign_id)) body.campaign_id = b.campaign_id
  const res = await backendFetch(apiBaseUrl, '/api/v1/public/visits', {
    method: 'POST',
    body,
    fetchImpl: params.fetchImpl,
  })
  if (res.status === 200) return { status: 200, body: { code: 'OK', data: { accepted: true } } }
  return {
    status: res.transportError || res.status === 404 ? 202 : res.status,
    body: { code: 'VISIT_UPSTREAM_UNAVAILABLE', message: '访问统计接口未开放，不影响页面访问', data: { accepted: false } },
  }
}

// ---------------- 在线客服（API-01-025 / 006 / 007 / 008 / 029），后端未开放时如实降级 ----------------

export async function startPublicChat(
  apiBaseUrl: string,
  params: { host: string; body: unknown; idempotencyKey?: string; cookie?: string; fetchImpl?: FetchLike },
): Promise<{ status: number; body: Record<string, unknown>; setCookie?: string }> {
  const b = params.body && typeof params.body === 'object' ? (params.body as Record<string, unknown>) : {}
  const path = str(b.path, 512) || '/'
  const contact = str(b.contact, 120)
  const idem = params.idempotencyKey?.trim() || newRequestId()
  const headers: Record<string, string> = { 'Idempotency-Key': idem }
  if (params.cookie) headers.Cookie = params.cookie

  // 1. API-01-025 访客会话
  const sessionRes = await backendFetch(apiBaseUrl, '/api/v1/public/visitor-sessions', {
    method: 'POST',
    body: {},
    headers: { 'Idempotency-Key': `vs-${idem}`.slice(0, 96) },
    fetchImpl: params.fetchImpl,
  })
  const visitorCookie = sessionRes.headers.setCookie ? sessionRes.headers.setCookie.split(';')[0] : params.cookie
  const authHeaders = { ...headers }
  if (visitorCookie) authHeaders.Cookie = visitorCookie

  if (sessionRes.status === 404 || sessionRes.transportError) {
    return {
      status: 503,
      body: { code: 'CHAT_UPSTREAM_UNAVAILABLE', message: '访客会话接口（API-01-025）当前未在后端开放，请使用离线留言留资', data: null },
      setCookie: sessionRes.headers.setCookie,
    }
  }
  if (sessionRes.status >= 400 && sessionRes.status !== 409) {
    return {
      status: sessionRes.status,
      body: { code: errorCode(sessionRes.body) || '01_025_ORIGIN', message: str(sessionRes.body?.message, 120) || '访客会话初始化失败', data: null },
    }
  }

  // 2. API-01-006 接入官网咨询
  const chatBody: Record<string, unknown> = { path }
  if (contact) chatBody.contact = contact
  const chatRes = await backendFetch(apiBaseUrl, '/api/v1/public/chats', {
    method: 'POST',
    body: chatBody,
    headers: authHeaders,
    fetchImpl: params.fetchImpl,
  })
  if (chatRes.status === 200 && chatRes.body?.data && typeof chatRes.body.data === 'object') {
    const d = chatRes.body.data as Record<string, unknown>
    if (typeof d.chat_id === 'string' && UUID_RE.test(d.chat_id)) {
      return {
        status: 200,
        body: { code: 'OK', data: { chat_id: d.chat_id, mode: str(d.mode, 16) || 'human' } },
        setCookie: sessionRes.headers.setCookie || chatRes.headers.setCookie,
      }
    }
  }
  return {
    status: chatRes.status === 404 ? 503 : chatRes.status || 502,
    body: {
      code: chatRes.status === 404 ? 'CHAT_UPSTREAM_UNAVAILABLE' : errorCode(chatRes.body) || '01_006_CHAT',
      message: chatRes.status === 404 ? '在线客服接口（API-01-006）当前未在后端开放，请使用离线留言留资' : str(chatRes.body?.message, 120) || '客服接入失败',
      data: null,
    },
  }
}

export async function sendPublicChatMessage(
  apiBaseUrl: string,
  params: { chatId: string; body: unknown; idempotencyKey?: string; ifMatch?: string; cookie?: string; fetchImpl?: FetchLike },
): Promise<{ status: number; body: Record<string, unknown> }> {
  if (!UUID_RE.test(params.chatId)) return { status: 422, body: { code: 'INVALID_FIELD', message: '会话编号无效' } }
  const b = params.body && typeof params.body === 'object' ? (params.body as Record<string, unknown>) : {}
  const text = str(b.text, 4000).trim()
  if (!text) return { status: 422, body: { code: 'INVALID_FIELD', message: '消息内容不能为空', errors: [{ field: 'text', message: '消息内容不能为空' }] } }
  const headers: Record<string, string> = {
    'Idempotency-Key': (params.idempotencyKey || newRequestId()).slice(0, 96),
    'If-Match': params.ifMatch || '"1"',
  }
  if (params.cookie) headers.Cookie = params.cookie
  const res = await backendFetch(apiBaseUrl, `/api/v1/public/chats/${params.chatId}/messages`, {
    method: 'POST',
    headers,
    body: { text, ...(typeof b.human === 'boolean' ? { human: b.human } : {}) },
    fetchImpl: params.fetchImpl,
  })
  if (res.status === 200) return { status: 200, body: { code: 'OK', data: res.body?.data || {} } }
  return {
    status: res.status || 502,
    body: { code: res.status === 404 ? 'CHAT_UPSTREAM_UNAVAILABLE' : errorCode(res.body) || 'CHAT_SEND_FAILED', message: str(res.body?.message, 120) || '消息发送失败' },
  }
}

export async function pullPublicChatMessages(
  apiBaseUrl: string,
  params: { chatId: string; query: Record<string, string | undefined>; cookie?: string; fetchImpl?: FetchLike },
): Promise<{ status: number; body: Record<string, unknown> }> {
  if (!UUID_RE.test(params.chatId)) return { status: 422, body: { code: 'INVALID_FIELD', message: '会话编号无效' } }
  const headers: Record<string, string> = {}
  if (params.cookie) headers.Cookie = params.cookie
  const res = await backendFetch(apiBaseUrl, `/api/v1/public/chats/${params.chatId}/messages`, {
    headers,
    query: { after_seq: params.query.after_seq, cursor: params.query.cursor, limit: params.query.limit || '20' },
    fetchImpl: params.fetchImpl,
  })
  if (res.status === 200 && res.body?.data) {
    const d = res.body.data as Record<string, unknown>
    const rawItems = Array.isArray(d.items) ? d.items : []
    const items = rawItems
      .filter((i) => i && typeof i === 'object')
      .map((i) => {
        const r = i as Record<string, unknown>
        return { seq: Number(r.seq) || 0, sender: str(r.sender, 24), text: str(r.text, 4000), sent_at: str(r.sent_at, 60) }
      })
    const page = (res.body.page && typeof res.body.page === 'object' ? res.body.page : {}) as Record<string, unknown>
    return { status: 200, body: { code: 'OK', data: { items }, page: { has_more: page.has_more === true, next_cursor: typeof page.next_cursor === 'string' ? page.next_cursor : null } } }
  }
  return {
    status: res.status || 502,
    body: { code: res.status === 404 ? 'CHAT_UPSTREAM_UNAVAILABLE' : errorCode(res.body) || '01_008_CHAT_SCOPE', message: str(res.body?.message, 120) || '消息拉取失败' },
  }
}

// ---------------- 公开检索（API-01-002 优先，未部署时仅用本站已发布公开快照降级并明确标注） ----------------

const fallbackCache = new Map<string, { at: number; title: string; excerpt: string; text: string; kind: string }>()
let fallbackCacheHost = ''
const FALLBACK_TTL_MS = 5000

function clearExpiredCache(host: string) {
  if (fallbackCacheHost !== host) {
    fallbackCache.clear()
    fallbackCacheHost = host
  }
  const now = Date.now()
  for (const [k, v] of fallbackCache.entries()) {
    if (now - v.at > FALLBACK_TTL_MS) fallbackCache.delete(k)
  }
}

function extractCandidatePaths(render: RenderData): string[] {
  const paths = new Set<string>(['/'])
  const visit = (v: unknown, depth: number) => {
    if (depth > 8 || paths.size >= 30) return
    if (typeof v === 'string') {
      const href = safeHref(v, { allowExternal: false, allowMailTel: false, allowHash: false })
      if (href) paths.add(href.split('?')[0]!.split('#')[0] || '/')
      return
    }
    if (Array.isArray(v)) {
      for (const item of v.slice(0, 40)) visit(item, depth + 1)
      return
    }
    if (v && typeof v === 'object') {
      const o = v as Record<string, unknown>
      for (const k of ['props', 'href', 'path', 'url', 'to', 'link', 'children', 'nav', 'links', 'items', 'products', 'cases', 'articles', 'list']) {
        if (k in o) visit(o[k], depth + 1)
      }
    }
  }
  visit(render.blocks, 0)
  if (Array.isArray(render.seo.sitemap_urls)) visit(render.seo.sitemap_urls, 0)
  return [...paths].filter(
    (p) =>
      isSafeInternalPath(p) &&
      !p.startsWith('/portal') &&
      p !== '/search' &&
      !p.startsWith('/unavailable'),
  ).slice(0, 24)
}

function inferKind(render: RenderData, path: string): string {
  const blocks = normalizeBlocks(render.blocks)
  if (path.startsWith('/product') || blocks.some((b) => b.component === 'product_list' && path !== '/')) return 'product'
  if (path.startsWith('/case') || path.startsWith('/solution') || blocks.some((b) => b.component === 'case_list' && path !== '/')) return 'case'
  if (blocks.some((b) => b.component === 'news_list' || b.component === 'article_list') || path.startsWith('/news')) return 'news'
  return 'page'
}

export async function searchPublicForSite(
  apiBaseUrl: string,
  params: { host: string; query: Record<string, unknown>; fetchImpl?: FetchLike },
): Promise<{ status: number; body: Record<string, unknown> }> {
  const keyword = String(params.query.keyword ?? '').trim()
  const kind = String(params.query.kind ?? '').trim()
  if (!keyword || keyword.length > 100) {
    return { status: 422, body: { code: '01_002_KEYWORD', message: '检索词需为 1 至 100 个字符', data: null } }
  }
  const limitRaw = Number(params.query.limit)
  const limit = Number.isInteger(limitRaw) && limitRaw >= 1 && limitRaw <= 100 ? limitRaw : 20

  const upstream = await backendFetch(apiBaseUrl, '/api/v1/public/search', {
    query: {
      keyword,
      kind: kind || undefined,
      cursor: typeof params.query.cursor === 'string' ? params.query.cursor : undefined,
      limit: String(limit),
    },
    fetchImpl: params.fetchImpl,
  })
  if (upstream.status === 200 && upstream.body?.data && typeof upstream.body.data === 'object') {
    const d = upstream.body.data as Record<string, unknown>
    const rawItems = Array.isArray(d.items) ? d.items : Array.isArray(upstream.body.data) ? (upstream.body.data as unknown[]) : []
    const items: SearchItem[] = rawItems
      .filter((x) => x && typeof x === 'object')
      .map((x) => {
        const r = x as Record<string, unknown>
        return { title: str(r.title, 200), path: safeHref(r.path, { allowExternal: false }) || '', excerpt: stripHtml(str(r.excerpt, 300)), kind: str(r.kind, 32) || undefined }
      })
      .filter((x) => x.path.startsWith('/'))
    const page = (upstream.body.page && typeof upstream.body.page === 'object' ? upstream.body.page : {}) as Record<string, unknown>
    const resp: SearchResponse = {
      items,
      has_more: page.has_more === true,
      next_cursor: typeof page.next_cursor === 'string' ? page.next_cursor : null,
      upstreamAvailable: true,
      sourceNote: 'API-01-002 服务端公开检索',
    }
    return { status: 200, body: { code: 'OK', data: resp } }
  }

  if (upstream.status !== 404 && upstream.status !== 405) {
    // 非“路由未开放”错误（如 422/429/503）如实透传，不拿降级结果掩盖服务端拒绝
    return {
      status: upstream.status || 502,
      body: { code: errorCode(upstream.body) || 'SEARCH_ERROR', message: str(upstream.body?.message, 120) || '检索服务暂不可用', data: null },
    }
  }

  // 契约缺口降级：API-01-002 路由在当前 b2/backend 未注册，仅用 API-01-001 已发布公开快照检索并明确标注
  clearExpiredCache(params.host)
  const home = await fetchRender(apiBaseUrl, params.host, '/', 'pc', params.fetchImpl)
  if (home.kind !== 'ok') {
    return { status: 503, body: { code: '01_001_SITE', message: '站点暂未开放，无法检索', data: null } }
  }
  const candidates = extractCandidatePaths(home.data)
  const kw = keyword.toLowerCase()
  const matched: SearchItem[] = []
  for (const p of candidates) {
    const cacheKey = `${params.host}|${p}`
    const cached = fallbackCache.get(cacheKey)
    let entry = cached
    if (!entry) {
      const r = await fetchRender(apiBaseUrl, params.host, p, 'pc', params.fetchImpl)
      if (r.kind !== 'ok') continue
      const seo = r.data.seo || {}
      if (seo.indexable === false || String(seo.robots || '').includes('noindex')) continue
      if (seo.audience && seo.audience !== 'public') continue
      const textParts: string[] = [r.data.title, str(seo.description, 500)]
      for (const b of normalizeBlocks(r.data.blocks)) {
        const pobj = b.props
        for (const k of ['title', 'text', 'subtitle', 'summary', 'description', 'html', 'content']) {
          const s = typeof pobj[k] === 'string' ? pobj[k] as string : ''
          if (s) textParts.push(k === 'html' || k === 'content' ? stripHtml(s) : s)
        }
        const arr = pobj.items ?? pobj.products ?? pobj.cases ?? pobj.articles ?? pobj.list
        if (Array.isArray(arr)) {
          for (const it of arr.slice(0, 30)) {
            if (it && typeof it === 'object') {
              const ir = it as Record<string, unknown>
              textParts.push(str(ir.title, 200), str(ir.name, 200), str(ir.summary, 300), str(ir.description, 300))
            }
          }
        }
      }
      const excerpt = str(seo.description, 300) || blockSummaryFromBlocks(r.data) || textParts[1] || r.data.title
      entry = { at: Date.now(), title: r.data.title, excerpt, text: textParts.join(' '), kind: inferKind(r.data, p) }
      fallbackCache.set(cacheKey, entry)
    }
    if (kind && kind !== 'all' && entry.kind !== kind) continue
    const inTitle = entry.title.toLowerCase().includes(kw)
    const inBody = entry.text.toLowerCase().includes(kw)
    if (!inTitle && !inBody) continue
    const idx = entry.excerpt.toLowerCase().indexOf(kw)
    const excerpt = idx >= 0 ? entry.excerpt.slice(Math.max(0, idx - 30), idx + 70) : entry.excerpt.slice(0, 160)
    matched.push({ title: entry.title, path: p, excerpt: excerpt || entry.text.slice(0, 160), kind: entry.kind })
  }
  matched.sort((a, b) => {
    const at = a.title.toLowerCase().includes(kw) ? 0 : 1
    const bt = b.title.toLowerCase().includes(kw) ? 0 : 1
    return at !== bt ? at - bt : a.title.localeCompare(b.title, 'zh-CN')
  })
  const cursorNum = Number(params.query.cursor)
  const offset = Number.isInteger(cursorNum) && cursorNum > 0 ? cursorNum : 0
  const slice = matched.slice(offset, offset + limit)
  const hasMore = offset + limit < matched.length
  const resp: SearchResponse = {
    items: slice,
    has_more: hasMore,
    next_cursor: hasMore ? String(offset + limit) : null,
    upstreamAvailable: false,
    sourceNote: 'API-01-002 公开检索接口当前未在后端开放；以下为基于本站已发布公开页面快照（经 API-01-001 核验）的降级检索结果，不含草稿或未发布内容',
  }
  return { status: 200, body: { code: 'OK', data: resp } }
}

function blockSummaryFromBlocks(render: RenderData): string {
  const blocks = normalizeBlocks(render.blocks)
  for (const b of blocks) {
    if (typeof b.props.text === 'string' && b.props.text.trim()) return b.props.text.trim().slice(0, 200)
    if (typeof b.props.html === 'string') return stripHtml(b.props.html).slice(0, 200)
  }
  return ''
}

// ---------------- 客户中心登录态占位守卫：服务端实时核验会话，禁止缓存 ----------------

export async function checkPortalSession(
  apiBaseUrl: string,
  cookieHeader?: string,
  fetchImpl?: FetchLike,
): Promise<{ status: number; body: Record<string, unknown> }> {
  const match = (cookieHeader || '').match(/(?:^|;\s*)hope_session=([^;]+)/)
  if (!match || !match[1]) {
    return { status: 200, body: { code: 'OK', data: { authenticated: false, realm: null } } }
  }
  const res = await backendFetch(apiBaseUrl, '/api/v1/auth/me', {
    headers: { Cookie: `hope_session=${match[1]}` },
    fetchImpl,
  })
  if (res.status === 200 && res.body?.data && typeof res.body.data === 'object') {
    const d = res.body.data as Record<string, unknown>
    return {
      status: 200,
      body: {
        code: 'OK',
        data: {
          authenticated: true,
          realm: typeof d.realm === 'string' ? d.realm : null,
          customer_id: typeof d.customer_id === 'string' ? d.customer_id : null,
          site_id: typeof d.site_id === 'string' ? d.site_id : null,
        },
      },
    }
  }
  return { status: 200, body: { code: 'OK', data: { authenticated: false, realm: null } } }
}
