// 服务端 BFF 核心逻辑（不直连数据库、不持有密钥，只调用明确公开的后端接口）
// 契约依据：API-01-001/002/003/004/005/006/007/008/024/025/026/027/028/029、docs/TECH.md §12/§13
// 原则：透传原始 Host 与 Origin/Referer（写请求）、仅透传 hope_visitor Cookie（绝不传 hope_session 到 /public/*），
// 同源/运行态/表单/附件/搜索等业务校验由后端 verify_public_request 与各处理器判定，BFF 不自造兜底业务码拦截。
import http from 'node:http'
import https from 'node:https'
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
import { normalizeFormFields } from '../../shared/utils/form'
import { normalizeBlocks, str } from '../../shared/utils/snapshot'

export type FetchLike = typeof fetch

export interface BackendResult {
  status: number
  body: Record<string, unknown> | null
  headers: {
    date?: string
    retryAfter?: string
    etag?: string
    setCookie?: string
    location?: string
  }
  transportError?: boolean
}

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i
const MAX_UPSTREAM_BODY_BYTES = 8 * 1024 * 1024

export function isUuid(v: string): boolean {
  return UUID_RE.test(v)
}

export function newRequestId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') return crypto.randomUUID()
  return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, (c) => {
    const r = (Math.random() * 16) | 0
    return (c === 'x' ? r : (r & 0x3) | 0x8).toString(16)
  })
}

function firstHeader(v: string | string[] | undefined): string {
  return Array.isArray(v) ? v[0] || '' : v || ''
}

export function resolveHostFromHeaders(
  headers: Record<string, string | string[] | undefined>,
  trustProxy = false,
): string {
  let raw = firstHeader(headers['host']).trim()
  if (trustProxy) {
    const fwd = firstHeader(headers['x-forwarded-host']).split(',')[0]?.trim()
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

// 原始 Host authority（含端口，如 a.example.test:19382），用于透传给后端 Host 头完成 Origin 端口级同源核验
export function resolveAuthorityFromHeaders(
  headers: Record<string, string | string[] | undefined>,
  trustProxy = false,
): string {
  let raw = firstHeader(headers['host']).trim()
  if (trustProxy) {
    const fwd = firstHeader(headers['x-forwarded-host']).split(',')[0]?.trim()
    if (fwd) raw = fwd
  }
  raw = raw.toLowerCase()
  if (!raw || raw.length > 255 || !/^[a-z0-9.:[\]-]+$/.test(raw)) return ''
  return raw
}

// 只提取访客会话 Cookie（hope_visitor），绝不把员工/客户 hope_session 转发给公开接口触发 CSRF 或混用身份
export function extractVisitorCookie(cookieHeader: string | undefined): string | undefined {
  if (!cookieHeader) return undefined
  const m = cookieHeader.match(/(?:^|;\s*)hope_visitor=([^;\s]{1,200})/)
  if (!m || !m[1] || !/^[a-zA-Z0-9_-]+$/.test(m[1])) return undefined
  return `hope_visitor=${m[1]}`
}

// 写给浏览器的 Set-Cookie 清洗：去除 Domain 防跨域污染；浏览器直连 HTTP（非 HTTPS）时去除 Secure 使本地联调 Cookie 可回传
export function rewriteVisitorSetCookie(setCookie: string | undefined, proto = 'https'): string | undefined {
  if (!setCookie) return undefined
  const parts = setCookie
    .split(';')
    .map((p) => p.trim())
    .filter((p) => {
      if (!p) return false
      if (/^domain=/i.test(p)) return false
      if (proto !== 'https' && /^secure$/i.test(p)) return false
      return true
    })
  return parts.join('; ')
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
  if (trustProxy) {
    const p = firstHeader(headers['x-forwarded-proto']).split(',')[0]?.trim().toLowerCase()
    if (p === 'https' || p === 'http') return p
  }
  return 'http'
}

function nodeHttpRequest(
  url: URL,
  method: string,
  headers: Record<string, string>,
  bodyText: string | undefined,
  timeoutMs: number,
): Promise<BackendResult> {
  return new Promise((resolve) => {
    const lib = url.protocol === 'https:' ? https : http
    const hdrs: Record<string, string> = { ...headers }
    if (!Object.keys(hdrs).some((k) => k.toLowerCase() === 'host')) hdrs.Host = url.host
    let req: http.ClientRequest
    try {
      req = lib.request(
        {
          protocol: url.protocol,
          hostname: url.hostname,
          port: url.port || undefined,
          path: url.pathname + url.search,
          method,
          headers: hdrs,
        },
        (res) => {
          const chunks: Buffer[] = []
          let total = 0
          res.on('data', (c: Buffer) => {
            total += c.length
            if (total > MAX_UPSTREAM_BODY_BYTES) {
              req.destroy()
              resolve({ status: 502, body: { code: 'UPSTREAM_ERROR', message: '后端响应超出大小限制' }, headers: {} })
              return
            }
            chunks.push(c)
          })
          res.on('end', () => {
            const text = Buffer.concat(chunks).toString('utf8')
            let body: Record<string, unknown> | null = null
            try {
              const parsed = JSON.parse(text)
              if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) body = parsed as Record<string, unknown>
            } catch {
              body = null
            }
            const rawSetCookies = (res.headers as Record<string, string | string[] | undefined>)['set-cookie']
            resolve({
              status: res.statusCode || 502,
              body,
              headers: {
                date: res.headers.date || undefined,
                retryAfter: firstHeader(res.headers['retry-after']) || undefined,
                etag: firstHeader(res.headers.etag) || undefined,
                setCookie: Array.isArray(rawSetCookies) ? rawSetCookies[0] : rawSetCookies || undefined,
                location: firstHeader(res.headers.location) || undefined,
              },
            })
          })
        },
      )
    } catch {
      resolve({ status: 503, body: { code: 'UPSTREAM_UNAVAILABLE', message: '后端服务暂不可用' }, headers: {}, transportError: true })
      return
    }
    req.setTimeout(timeoutMs, () => req.destroy(new Error('upstream timeout')))
    req.on('error', () => {
      resolve({ status: 503, body: { code: 'UPSTREAM_UNAVAILABLE', message: '后端服务暂不可用' }, headers: {}, transportError: true })
    })
    if (bodyText !== undefined) req.write(bodyText)
    req.end()
  })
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
  const method = options.method || 'GET'
  const headers: Record<string, string> = {
    Accept: 'application/json',
    'X-Request-ID': newRequestId(),
    ...(options.headers || {}),
  }
  let bodyText: string | undefined
  if (options.body !== undefined) {
    headers['Content-Type'] = 'application/json'
    bodyText = JSON.stringify(options.body)
  }
  const timeoutMs = options.timeoutMs ?? 8000

  if (options.fetchImpl) {
    try {
      const res = await options.fetchImpl(url.toString(), {
        method,
        headers,
        body: bodyText,
        redirect: 'manual',
        signal: AbortSignal.timeout(timeoutMs),
      })
      const text = await res.text()
      let body: Record<string, unknown> | null = null
      try {
        const parsed = JSON.parse(text)
        if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) body = parsed as Record<string, unknown>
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
          location: res.headers.get('location') || undefined,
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

  return nodeHttpRequest(url, method, headers, bodyText, timeoutMs)
}

function errorCode(body: Record<string, unknown> | null): string {
  return body && typeof body.code === 'string' ? body.code : ''
}

// 后端错误信封原样透传状态码与 code/message/errors，不做 BFF 自造码替换
function passthroughError(res: BackendResult, fallbackMessage: string): { status: number; body: Record<string, unknown>; retryAfter?: string } {
  if (res.transportError) {
    return { status: 503, body: { code: 'UPSTREAM_UNAVAILABLE', message: '后端服务暂不可用，请稍后重试', data: null } }
  }
  const code = errorCode(res.body) || (res.status === 404 ? 'NOT_FOUND' : res.status >= 500 ? 'UPSTREAM_ERROR' : 'INVALID_FIELD')
  const rawErrors = res.body && Array.isArray(res.body.errors) ? res.body.errors : []
  const errors = rawErrors
    .filter((e): e is Record<string, unknown> => Boolean(e) && typeof e === 'object')
    .slice(0, 30)
    .map((e) => ({
      field: str(e.field, 64) || 'payload',
      message: str(e.message, 300) || '字段校验未通过',
      ...(typeof e.row === 'number' ? { row: e.row } : {}),
    }))
  const out: Record<string, unknown> = {
    code,
    message: str(res.body?.message, 200) || fallbackMessage,
    data: null,
  }
  if (errors.length) out.errors = errors
  return { status: res.status || 502, body: out, retryAfter: res.headers.retryAfter }
}

export interface PublicRequestContext {
  authority: string
  originHeader?: string
  refererHeader?: string
  cookie?: string
  fetchImpl?: FetchLike
}

function hostOnlyHeaders(ctx: PublicRequestContext): Record<string, string> {
  const h: Record<string, string> = {}
  if (ctx.authority) h.Host = ctx.authority
  return h
}

// 写请求透传 Host 与 Origin/Referer（若客户端带了则原样转给后端判定），由后端返回 ORIGIN_FORBIDDEN
function writeOriginHeaders(ctx: PublicRequestContext): Record<string, string> {
  const h = hostOnlyHeaders(ctx)
  if (ctx.originHeader && ctx.originHeader.trim()) h.Origin = ctx.originHeader.trim()
  if (ctx.refererHeader && ctx.refererHeader.trim()) h.Referer = ctx.refererHeader.trim()
  return h
}

function visitorHeaders(ctx: PublicRequestContext, isWrite: boolean): Record<string, string> {
  const h = isWrite ? writeOriginHeaders(ctx) : hostOnlyHeaders(ctx)
  const vc = extractVisitorCookie(ctx.cookie)
  if (vc) h.Cookie = vc
  return h
}

// ---------------- API-01-001 页面渲染（内部渲染接口，host 查询参数为不含端口域名） ----------------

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
      code: code || 'UPSTREAM_UNAVAILABLE',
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
      message: str(res.body?.message, 120) || '页面不存在或已下架',
    }
  }
  // 站点维护/停用/未发布/未核验域名：render_page 返回 01_001_SITE，按 409 状态页呈现真实返回码
  return {
    kind: 'site_unavailable',
    host,
    path: cleanPath,
    terminal,
    httpStatus: 409,
    code: code || 'SITE_UNAVAILABLE',
    message: str(res.body?.message, 120) || '站点当前不可用',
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

function extractCandidatePaths(render: RenderData): string[] {
  const paths = new Set<string>(['/'])
  const visit = (v: unknown, depth: number) => {
    if (depth > 8 || paths.size >= 40) return
    if (typeof v === 'string') {
      const href = safeHref(v, { allowExternal: false, allowMailTel: false, allowHash: false })
      if (href) paths.add(href.split('?')[0]!.split('#')[0] || '/')
      return
    }
    if (Array.isArray(v)) {
      for (const item of v.slice(0, 60)) visit(item, depth + 1)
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
  return [...paths]
    .filter(
      (p) =>
        isSafeInternalPath(p) &&
        !p.startsWith('/portal') &&
        p !== '/search' &&
        !p.startsWith('/unavailable'),
    )
    .slice(0, 30)
}

function renderHasRestrictedAudience(render: RenderData): boolean {
  if (render.seo.audience && render.seo.audience !== 'public') return true
  return normalizeBlocks(render.blocks).some((b) => {
    const a = str(b.props.audience, 24)
    return Boolean(a) && a !== 'public'
  })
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
    if (renderHasRestrictedAudience(r.data)) continue
    out.push({ path: p, title: r.data.title || p })
  }
  return out
}

// ---------------- API-01-003 / API-01-004 公开表单（后端判定同源、运行态、归属、版本与字段） ----------------

export async function getPublicFormForSite(
  apiBaseUrl: string,
  params: PublicRequestContext & { formId: string },
): Promise<{ status: number; body: Record<string, unknown>; retryAfter?: string }> {
  if (!isUuid(params.formId)) {
    return { status: 422, body: { code: 'INVALID_FIELD', message: '表单编号格式无效', errors: [{ field: 'form_id', message: '表单编号格式无效' }], data: null } }
  }
  const res = await backendFetch(apiBaseUrl, `/api/v1/public/forms/${encodeURIComponent(params.formId)}`, {
    headers: hostOnlyHeaders(params),
    fetchImpl: params.fetchImpl,
  })
  const data = res.body && res.body.data && typeof res.body.data === 'object' ? (res.body.data as Record<string, unknown>) : null
  if (res.status === 200 && data) {
    const normalized: PublicFormDefinition = {
      revision: typeof data.revision === 'number' ? data.revision : 1,
      fields: normalizeFormFields(data.fields),
      consent: typeof data.consent === 'string' ? data.consent : undefined,
    }
    return { status: 200, body: { code: 'OK', message: str(res.body?.message, 120) || '成功', data: normalized }, retryAfter: res.headers.retryAfter }
  }
  return passthroughError(res, '表单加载失败')
}

export async function submitPublicFormForSite(
  apiBaseUrl: string,
  params: PublicRequestContext & {
    formId: string
    idempotencyKey?: string
    ifMatch?: string
    body: unknown
  },
): Promise<{ status: number; body: Record<string, unknown>; retryAfter?: string }> {
  if (!isUuid(params.formId)) {
    return { status: 422, body: { code: 'INVALID_FIELD', message: '表单编号格式无效', errors: [{ field: 'form_id', message: '表单编号格式无效' }], data: null } }
  }
  const body = params.body && typeof params.body === 'object' && !Array.isArray(params.body) ? (params.body as Record<string, unknown>) : null
  if (!body) {
    return { status: 400, body: { code: 'BAD_REQUEST', message: '请求体必须为 JSON 对象', data: null } }
  }

  // 只组装 PublicSubmit 声明字段（剔除 page_path 等页面自定义键）；payload 原样提交，已核验 file_id 不再剥离
  const upstreamBody: Record<string, unknown> = {
    revision: body.revision,
    payload: body.payload && typeof body.payload === 'object' && !Array.isArray(body.payload) ? body.payload : {},
    consent: body.consent === true,
  }
  if (body.attribution && typeof body.attribution === 'object' && !Array.isArray(body.attribution)) {
    upstreamBody.attribution = body.attribution
  }
  if (typeof body.challenge === 'string' && body.challenge.trim()) {
    upstreamBody.challenge = body.challenge.trim().slice(0, 256)
  }

  const headers = writeOriginHeaders(params)
  if (params.idempotencyKey && params.idempotencyKey.trim()) headers['Idempotency-Key'] = params.idempotencyKey.trim().slice(0, 96)
  if (params.ifMatch && params.ifMatch.trim()) headers['If-Match'] = params.ifMatch.trim()

  const res = await backendFetch(apiBaseUrl, `/api/v1/public/forms/${encodeURIComponent(params.formId)}/submissions`, {
    method: 'POST',
    headers,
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
  return passthroughError(res, '提交失败，请稍后重试')
}

// ---------------- API-01-005 访问事件（未开放时不影响阅读） ----------------

export async function reportPublicVisit(
  apiBaseUrl: string,
  params: { authority: string; originHeader?: string; refererHeader?: string; body: unknown; fetchImpl?: FetchLike },
): Promise<{ status: number; body: Record<string, unknown> }> {
  const b = params.body && typeof params.body === 'object' ? (params.body as Record<string, unknown>) : {}
  const eventKey = str(b.event_key, 96)
  const path = str(b.path, 512)
  const kind = str(b.kind, 32) || 'visit'
  if (!eventKey || !path.startsWith('/')) {
    return { status: 422, body: { code: '01_005_EVENT', message: '事件参数无效' } }
  }
  const body: Record<string, unknown> = { event_key: eventKey, path, kind }
  if (typeof b.campaign_id === 'string' && isUuid(b.campaign_id)) body.campaign_id = b.campaign_id
  const headers = writeOriginHeaders({ authority: params.authority, originHeader: params.originHeader, refererHeader: params.refererHeader })
  headers['Idempotency-Key'] = `visit-${newRequestId()}`.slice(0, 96)
  const res = await backendFetch(apiBaseUrl, '/api/v1/public/visits', {
    method: 'POST',
    headers,
    body,
    fetchImpl: params.fetchImpl,
  })
  if (res.status === 200) return { status: 200, body: { code: 'OK', data: { accepted: true } } }
  if (res.status === 409 && errorCode(res.body) === 'SITE_UNAVAILABLE') {
    return { status: 409, body: { code: 'SITE_UNAVAILABLE', message: str(res.body?.message, 120) || '站点当前不可用', data: { accepted: false } } }
  }
  return {
    status: res.transportError || res.status === 404 ? 202 : res.status,
    body: { code: res.transportError || res.status === 404 ? 'VISIT_UPSTREAM_UNAVAILABLE' : errorCode(res.body) || 'VISIT_UPSTREAM_UNAVAILABLE', message: '访问统计接口未开放，不影响页面访问', data: { accepted: false } },
  }
}

// ---------------- API-01-025 访客会话与 API-01-006/007/008/024/029 咨询会话 ----------------

export async function createPublicVisitorSession(
  apiBaseUrl: string,
  params: PublicRequestContext & { idempotencyKey?: string; challenge?: string },
): Promise<{ status: number; body: Record<string, unknown>; setCookie?: string }> {
  const headers = visitorHeaders(params, true)
  headers['Idempotency-Key'] = (params.idempotencyKey?.trim() || `vs-${newRequestId()}`).slice(0, 96)
  const body: Record<string, unknown> = {}
  if (params.challenge && params.challenge.trim()) body.challenge = params.challenge.trim().slice(0, 256)
  const res = await backendFetch(apiBaseUrl, '/api/v1/public/visitor-sessions', {
    method: 'POST',
    headers,
    body,
    fetchImpl: params.fetchImpl,
  })
  if (res.status === 200 && res.body?.data && typeof res.body.data === 'object') {
    return {
      status: 200,
      body: { code: 'OK', message: str(res.body.message, 120) || '成功', data: { expires_at: str((res.body.data as Record<string, unknown>).expires_at, 64) } },
      setCookie: res.headers.setCookie,
    }
  }
  const p = passthroughError(res, '访客会话初始化失败')
  return { status: p.status, body: p.body, setCookie: res.headers.setCookie }
}

export async function startPublicChat(
  apiBaseUrl: string,
  params: PublicRequestContext & { body: unknown; idempotencyKey?: string },
): Promise<{ status: number; body: Record<string, unknown> }> {
  const b = params.body && typeof params.body === 'object' ? (params.body as Record<string, unknown>) : {}
  const chatBody: Record<string, unknown> = { path: str(b.path, 512).trim() || '/' }
  if (typeof b.contact === 'string' && b.contact.trim()) chatBody.contact = b.contact.trim().slice(0, 120)

  const headers = visitorHeaders(params, true)
  headers['Idempotency-Key'] = (params.idempotencyKey?.trim() || `chat-${newRequestId()}`).slice(0, 96)

  const chatRes = await backendFetch(apiBaseUrl, '/api/v1/public/chats', {
    method: 'POST',
    headers,
    body: chatBody,
    fetchImpl: params.fetchImpl,
  })
  if (chatRes.status === 200 && chatRes.body?.data && typeof chatRes.body.data === 'object') {
    const d = chatRes.body.data as Record<string, unknown>
    if (typeof d.chat_id === 'string' && isUuid(d.chat_id)) {
      return { status: 200, body: { code: 'OK', data: { chat_id: d.chat_id, mode: str(d.mode, 24) || 'human' } } }
    }
  }
  return passthroughError(chatRes, '客服接入失败')
}

export async function sendPublicChatMessage(
  apiBaseUrl: string,
  params: PublicRequestContext & { chatId: string; body: unknown; idempotencyKey?: string; ifMatch?: string },
): Promise<{ status: number; body: Record<string, unknown> }> {
  if (!isUuid(params.chatId)) return { status: 422, body: { code: 'INVALID_FIELD', message: '会话编号无效', data: null } }
  const b = params.body && typeof params.body === 'object' ? (params.body as Record<string, unknown>) : {}
  const text = typeof b.text === 'string' ? b.text.slice(0, 4000) : ''
  const msgBody: Record<string, unknown> = { text }
  if (typeof b.human === 'boolean') msgBody.human = b.human
  const headers = visitorHeaders(params, true)
  headers['Idempotency-Key'] = (params.idempotencyKey?.trim() || `msg-${newRequestId()}`).slice(0, 96)
  if (params.ifMatch && params.ifMatch.trim()) headers['If-Match'] = params.ifMatch.trim()

  const res = await backendFetch(apiBaseUrl, `/api/v1/public/chats/${params.chatId}/messages`, {
    method: 'POST',
    headers,
    body: msgBody,
    fetchImpl: params.fetchImpl,
  })
  if (res.status === 200 && res.body?.data && typeof res.body.data === 'object') {
    const d = res.body.data as Record<string, unknown>
    return { status: 200, body: { code: 'OK', data: { seq: Number(d.seq) || 0, mode: str(d.mode, 24) || 'human' } } }
  }
  return passthroughError(res, '消息发送失败')
}

export async function pullPublicChatMessages(
  apiBaseUrl: string,
  params: PublicRequestContext & { chatId: string; query: Record<string, string | undefined> },
): Promise<{ status: number; body: Record<string, unknown> }> {
  if (!isUuid(params.chatId)) return { status: 422, body: { code: 'INVALID_FIELD', message: '会话编号无效', data: null } }
  const res = await backendFetch(apiBaseUrl, `/api/v1/public/chats/${params.chatId}/messages`, {
    headers: visitorHeaders(params, false),
    query: { after_seq: params.query.after_seq, cursor: params.query.cursor, limit: params.query.limit || '20' },
    fetchImpl: params.fetchImpl,
  })
  if (res.status === 200 && res.body?.data) {
    const d = res.body.data as Record<string, unknown>
    const rawItems = Array.isArray(d.items) ? d.items : []
    const items = rawItems
      .filter((i) => i && typeof i === 'object')
      .filter((i) => (i as Record<string, unknown>).internal !== true)
      .map((i) => {
        const r = i as Record<string, unknown>
        return { seq: Number(r.seq) || 0, sender: str(r.sender, 24), text: str(r.text, 4000), sent_at: str(r.sent_at, 60) }
      })
      .filter((x) => x.text.length > 0 && ['visitor', 'employee', 'system', 'agent', 'human'].includes(x.sender))
    const page = (res.body.page && typeof res.body.page === 'object' ? res.body.page : {}) as Record<string, unknown>
    return {
      status: 200,
      body: {
        code: 'OK',
        data: { items },
        page: { has_more: page.has_more === true, next_cursor: typeof page.next_cursor === 'string' ? page.next_cursor : null },
      },
    }
  }
  return passthroughError(res, '消息拉取失败')
}

export async function fetchPublicChatVersion(
  apiBaseUrl: string,
  params: PublicRequestContext & { chatId: string },
): Promise<{ status: number; body: Record<string, unknown> }> {
  if (!isUuid(params.chatId)) return { status: 422, body: { code: 'INVALID_FIELD', message: '会话编号无效', data: null } }
  const res = await backendFetch(apiBaseUrl, `/api/v1/public/chats/${params.chatId}`, {
    headers: visitorHeaders(params, false),
    fetchImpl: params.fetchImpl,
  })
  if (res.status === 200 && res.body?.data) return { status: 200, body: { code: 'OK', data: res.body.data } }
  return passthroughError(res, '会话状态查询失败')
}

// API-01-024：后端固定返回 426 01_024_REST_POLLING，BFF 原样透传 426 状态码与响应体，不伪造 101
export async function fetchPublicChatSocket(
  apiBaseUrl: string,
  params: PublicRequestContext & { chatId: string },
): Promise<{ status: number; body: Record<string, unknown> }> {
  if (!isUuid(params.chatId)) return { status: 422, body: { code: 'INVALID_FIELD', message: '会话编号无效', data: null } }
  const res = await backendFetch(apiBaseUrl, `/api/v1/public/chats/${params.chatId}/socket`, {
    headers: visitorHeaders(params, false),
    fetchImpl: params.fetchImpl,
  })
  if (res.status === 426) {
    return {
      status: 426,
      body: {
        code: errorCode(res.body) || '01_024_REST_POLLING',
        message: str(res.body?.message, 300) || 'WebSocket 未启用，请使用 REST 轮询',
        data: null,
      },
    }
  }
  if (res.transportError) return { status: 503, body: { code: 'UPSTREAM_UNAVAILABLE', message: '实时通道暂不可用' } }
  return passthroughError(res, '实时通道不可用')
}

// ---------------- API-01-026/027/028 访客附件核验 ----------------

export async function initPublicUpload(
  apiBaseUrl: string,
  params: PublicRequestContext & { body: unknown; idempotencyKey?: string },
): Promise<{ status: number; body: Record<string, unknown> }> {
  const b = params.body && typeof params.body === 'object' ? (params.body as Record<string, unknown>) : {}
  const formId = typeof b.form_id === 'string' ? b.form_id.trim() : ''
  const convId = typeof b.conversation_id === 'string' ? b.conversation_id.trim() : ''
  if ((formId && convId) || (!formId && !convId)) {
    return { status: 422, body: { code: '01_026_FILE', message: '附件归属表单或会话必须二选一', data: null } }
  }
  if ((formId && !isUuid(formId)) || (convId && !isUuid(convId))) {
    return { status: 422, body: { code: '01_026_FILE', message: '附件归属编号格式无效', data: null } }
  }
  const uploadBody: Record<string, unknown> = {
    name: str(b.name, 255),
    size: typeof b.size === 'number' ? b.size : Number(b.size),
    mime: str(b.mime, 120),
  }
  if (formId) uploadBody.form_id = formId
  if (convId) uploadBody.conversation_id = convId

  const headers = visitorHeaders(params, true)
  headers['Idempotency-Key'] = (params.idempotencyKey?.trim() || `up-init-${newRequestId()}`).slice(0, 96)

  const res = await backendFetch(apiBaseUrl, '/api/v1/public/uploads', {
    method: 'POST',
    headers,
    body: uploadBody,
    fetchImpl: params.fetchImpl,
  })
  if (res.status === 200 && res.body?.data && typeof res.body.data === 'object') {
    const d = res.body.data as Record<string, unknown>
    return {
      status: 200,
      body: { code: 'OK', data: { id: str(d.id, 64), url: str(d.url, 200), expires_at: str(d.expires_at, 64) } },
    }
  }
  return passthroughError(res, '附件上传申请未通过')
}

export async function completePublicUpload(
  apiBaseUrl: string,
  params: PublicRequestContext & { uploadId: string; body: unknown; idempotencyKey?: string; ifMatch?: string },
): Promise<{ status: number; body: Record<string, unknown> }> {
  if (!isUuid(params.uploadId)) return { status: 422, body: { code: '01_027_FILE', message: '上传编号无效', data: null } }
  const b = params.body && typeof params.body === 'object' ? (params.body as Record<string, unknown>) : {}
  const uploadBody = {
    digest: str(b.digest, 128),
    content_base64: typeof b.content_base64 === 'string' ? b.content_base64 : '',
  }
  const headers = visitorHeaders(params, true)
  headers['Idempotency-Key'] = (params.idempotencyKey?.trim() || `up-comp-${newRequestId()}`).slice(0, 96)
  headers['If-Match'] = (params.ifMatch || '"1"').trim()

  const res = await backendFetch(apiBaseUrl, `/api/v1/public/uploads/${params.uploadId}/complete`, {
    method: 'POST',
    headers,
    body: uploadBody,
    fetchImpl: params.fetchImpl,
  })
  if (res.status === 200 && res.body?.data && typeof res.body.data === 'object') {
    const d = res.body.data as Record<string, unknown>
    return { status: 200, body: { code: 'OK', data: { file_id: str(d.file_id, 64), status: str(d.status, 24) } } }
  }
  return passthroughError(res, '附件核验失败')
}

export async function resultPublicUpload(
  apiBaseUrl: string,
  params: PublicRequestContext & { uploadId: string },
): Promise<{ status: number; body: Record<string, unknown> }> {
  if (!isUuid(params.uploadId)) return { status: 422, body: { code: '01_028_FILE', message: '上传编号无效', data: null } }
  const res = await backendFetch(apiBaseUrl, `/api/v1/public/uploads/${params.uploadId}/result`, {
    headers: visitorHeaders(params, false),
    fetchImpl: params.fetchImpl,
  })
  if (res.status === 200 && res.body?.data && typeof res.body.data === 'object') {
    const d = res.body.data as Record<string, unknown>
    const out: Record<string, unknown> = { ready: d.ready === true }
    if (typeof d.file_id === 'string' && isUuid(d.file_id)) out.file_id = d.file_id
    return { status: 200, body: { code: 'OK', data: out } }
  }
  return passthroughError(res, '附件核验结果查询失败')
}

// ---------------- API-01-002 站内搜索（直连后端公开搜索，不再快照降级） ----------------

export async function searchPublicForSite(
  apiBaseUrl: string,
  params: { host: string; authority?: string; query: Record<string, unknown>; fetchImpl?: FetchLike },
): Promise<{ status: number; body: Record<string, unknown>; retryAfter?: string }> {
  const authority = params.authority || params.host
  const query: Record<string, string> = {
    keyword: typeof params.query.keyword === 'string' ? params.query.keyword : String(params.query.keyword ?? ''),
    limit: typeof params.query.limit === 'string' && params.query.limit.trim() ? params.query.limit.trim() : '20',
  }
  if (typeof params.query.kind === 'string' && params.query.kind.trim()) query.kind = params.query.kind.trim()
  if (typeof params.query.cursor === 'string' && params.query.cursor.trim()) query.cursor = params.query.cursor.trim()

  const upstream = await backendFetch(apiBaseUrl, '/api/v1/public/search', {
    query,
    headers: { Host: authority },
    fetchImpl: params.fetchImpl,
  })
  if (upstream.status === 200 && upstream.body?.data && typeof upstream.body.data === 'object') {
    const d = upstream.body.data as Record<string, unknown>
    const rawItems = Array.isArray(d.items) ? d.items : []
    const items: SearchItem[] = rawItems
      .filter((x) => x && typeof x === 'object')
      .map((x) => {
        const r = x as Record<string, unknown>
        return {
          title: str(r.title, 200),
          path: safeHref(r.path, { allowExternal: false }) || '',
          excerpt: stripHtml(str(r.excerpt, 300)),
        }
      })
      .filter((x) => x.path.startsWith('/') && !x.path.startsWith('//'))
    const page = (upstream.body.page && typeof upstream.body.page === 'object' ? upstream.body.page : {}) as Record<string, unknown>
    const resp: SearchResponse = {
      items,
      has_more: page.has_more === true,
      next_cursor: typeof page.next_cursor === 'string' ? page.next_cursor : null,
    }
    return { status: 200, body: { code: 'OK', message: '成功', data: resp } }
  }

  const p = passthroughError(upstream, '检索服务暂不可用')
  return { status: p.status, body: p.body, retryAfter: p.retryAfter }
}

// ---------------- G05 301/302 重定向解析（API /public/redirects） ----------------

export function isSafeRedirectLocation(location: string, currentPath: string): boolean {
  const loc = location.trim()
  if (!loc || loc.length > 2048 || /[\r\n\0]/.test(loc) || loc.includes('\\')) return false
  if (loc.startsWith('/')) {
    if (loc.startsWith('//')) return false
    const locPath = loc.split('?')[0]!.split('#')[0]!
    return locPath !== (currentPath || '/')
  }
  if (/^https?:\/\//i.test(loc)) {
    try {
      const u = new URL(loc)
      if (!u.hostname || u.username || u.password) return false
      const currentOriginPath = currentPath || '/'
      return !(u.pathname === currentOriginPath && u.search === '')
    } catch {
      return false
    }
  }
  return false
}

export async function resolvePublicRedirect(
  apiBaseUrl: string,
  params: { authority: string; path: string; fetchImpl?: FetchLike },
): Promise<{ status: number; location?: string; code?: string }> {
  const path = params.path
  if (!path.startsWith('/') || path.startsWith('//') || path.length > 512) return { status: 404 }
  const res = await backendFetch(apiBaseUrl, '/api/v1/public/redirects', {
    query: { path },
    headers: params.authority ? { Host: params.authority } : {},
    fetchImpl: params.fetchImpl,
  })
  if ((res.status === 301 || res.status === 302) && res.headers.location) {
    if (!isSafeRedirectLocation(res.headers.location, path)) return { status: 409, code: '01_REDIRECT_LOOP' }
    return { status: res.status, location: res.headers.location.trim() }
  }
  return { status: res.status, code: errorCode(res.body) || undefined }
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
