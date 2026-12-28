// 模块 12 官网与客户中心 AI BFF 转发逻辑（UI-12-05 / UI-12-06，API-12-011～022、027/028、030/031）
// 安全红线：
// - 官网公开 BFF：Host 透传原始 authority（含端口）供 cms_domain 核验；Cookie 仅提取 hope_visitor，
//   绝不把员工/客户的 hope_session 转发给 /api/v1/public/*；同时支持受控 X-Visitor-Key（仅 [A-Za-z0-9_-]{8,96}）
//   保证同一会话在 013/030/014/015/027/016/017/011 间的 visitor_key 一致（后端 with_visitor_cookie 写入的是 visitor_key
//   而 authenticate_visitor 期望 cms_visitor_session 的 token，因此须同时提供 x-visitor-key 头）。
// - 客户中心 BFF：先本地要求 hope_session Cookie，写操作本地要求 X-CSRF-Token 与 Idempotency-Key；
//   发消息（019）本地要求 If-Match；权限与企业归属最终由后端 require_portal / chat::own_ok 逐对象复核。
// - 所有响应由调用方设置 Cache-Control: no-store, private；上游 Set-Cookie 去 Domain、HTTP 下去 Secure 后仅回传 hope_visitor。

import { extractVisitorCookie, rewriteVisitorSetCookie } from './public-core'
import {
  allSetCookies,
  buildKbUpstreamUrl,
  firstHeaderValue,
  kbHttp,
  kbJson,
  newKbRequestId,
  type KbHttpImpl,
} from './knowledge-http'
import {
  buildConversationBody,
  isAiUuid,
  isValidVisitorKey,
  validateChannelId,
  validateConversationSubject,
  validateFeedbackInput,
  validateHandoffReason,
  validateInquiryInput,
  validateMessageBody,
  validateTicketInput,
} from '../../shared/utils/ai'

export interface AiBffResult {
  status: number
  body?: Record<string, unknown>
  text?: string
  contentType?: string
  headers?: Record<string, string>
  setCookies?: string[]
}

export interface LocalBodyErr {
  ok: false
  status: number
  code: string
  message: string
}

type BodyCheck = { ok: true; body: Record<string, unknown> } | LocalBodyErr

function okBody(b: Record<string, unknown>): BodyCheck {
  return { ok: true, body: b }
}

function failBody(status: number, code: string, message: string): BodyCheck {
  return { ok: false, status, code, message }
}

export function validatePublicAiBody(kind: string, raw: unknown, codePrefix: string): BodyCheck {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return failBody(400, 'BAD_REQUEST', '请求体须为 JSON 对象')
  }
  const r = raw as Record<string, unknown>
  if (kind === 'conversation') {
    const ch = validateChannelId(r.channel_id)
    if (!ch.ok) return failBody(422, `${codePrefix}_AGENT_OFFLINE`, ch.message)
    const sub = validateConversationSubject(r.subject)
    if (!sub.ok) return failBody(422, `${codePrefix}_CHAT_SCOPE`, sub.message)
    return okBody(buildConversationBody({ channelId: ch.value, subject: sub.value }))
  }
  if (kind === 'message') {
    const b = validateMessageBody(r.body)
    if (!b.ok) return failBody(422, `${codePrefix}_CHAT_SCOPE`, b.message)
    const out: Record<string, unknown> = { body: b.value }
    if (r.file_ids !== undefined && r.file_ids !== null) {
      if (!Array.isArray(r.file_ids) || r.file_ids.length > 5 || !r.file_ids.every((x) => isAiUuid(x))) {
        return failBody(422, `${codePrefix}_CHAT_SCOPE`, '附件须为不超过 5 个的有效已核验文件标识')
      }
      out.file_ids = r.file_ids.map((x) => String(x).trim())
    }
    return okBody(out)
  }
  if (kind === 'feedback') {
    const fb = validateFeedbackInput({ messageId: r.message_id, rating: r.rating, detail: r.detail })
    if (!fb.ok) return failBody(422, `${codePrefix}_RATING_INVALID`, fb.message)
    return okBody({ ...fb.value })
  }
  if (kind === 'handoff') {
    const h = validateHandoffReason(r.reason)
    if (!h.ok) return failBody(422, `${codePrefix}_CHAT_SCOPE`, h.message)
    return okBody({ reason: h.value })
  }
  if (kind === 'inquiry') {
    // 本地同样按后端规则校验 consent 与 contact，返回与后端一致的 12_011_CONSENT_REQUIRED 错误码
    const inq = validateInquiryInput({ contact: r.contact, consent: r.consent })
    if (!inq.ok) return failBody(422, '12_011_CONSENT_REQUIRED', inq.message)
    return okBody({ contact: inq.value.contact, consent: true })
  }
  if (kind === 'ticket') {
    if (r.confirmed !== true) return failBody(409, '12_012_TICKET_CONFIRM', '须由客户确认后创建工单')
    const t = validateTicketInput({ title: r.title, summary: r.summary, confirmed: r.confirmed })
    if (!t.ok) return failBody(422, '12_012_TICKET_CONFIRM', t.message)
    return okBody({ title: t.value.title, summary: t.value.summary, confirmed: true })
  }
  return failBody(400, 'BAD_REQUEST', '不支持的写入类型')
}

export function buildAiListQuery(raw: Record<string, unknown> | undefined): { ok: true; query: Record<string, string> } | { ok: false; status: number; code: string; message: string } {
  const query: Record<string, string> = {}
  const src = raw || {}
  if (src.after !== undefined && src.after !== null && String(src.after).trim() !== '') {
    const a = String(src.after).trim()
    if (!/^\d+$/.test(a)) return { ok: false, status: 400, code: '12_015_CURSOR', message: 'after 参数须为非负整数序号' }
    query.after = a
  }
  if (src.cursor !== undefined && src.cursor !== null && String(src.cursor).trim() !== '') {
    const c = String(src.cursor).trim()
    if (c.length > 512 || !/^\d+$/.test(c)) return { ok: false, status: 400, code: '12_015_CURSOR', message: '游标 cursor 格式非法' }
    query.cursor = c
  }
  if (src.limit !== undefined && src.limit !== null && String(src.limit).trim() !== '') {
    const l = String(src.limit).trim()
    if (!/^\d+$/.test(l) || Number(l) < 1 || Number(l) > 100) {
      return { ok: false, status: 422, code: 'INVALID_FIELD', message: 'limit 须为 1~100 的整数' }
    }
    query.limit = String(Number(l))
  }
  return { ok: true, query }
}

export function buildStreamQuery(raw: Record<string, unknown> | undefined, code = '12_027_STREAM'): { ok: true; query: Record<string, string> } | { ok: false; status: number; code: string; message: string } {
  const query: Record<string, string> = {}
  const a = raw && raw.after !== undefined ? String(raw.after).trim() : ''
  if (a) {
    if (!/^\d+$/.test(a)) return { ok: false, status: 400, code, message: '流式游标 after 须为非负整数' }
    query.after = a
  }
  return { ok: true, query }
}

function badResult(e: { status: number; code: string; message: string }): AiBffResult {
  return { status: e.status, body: { code: e.code, message: e.message, data: null } }
}

function idemKeyOk(key?: string): boolean {
  const k = (key || '').trim()
  return k.length >= 8 && k.length <= 96
}

function ifMatchOk(v?: string): string | null {
  const raw = (v || '').trim().replace(/^"|"$/g, '').trim()
  if (!raw || !/^\d+$/.test(raw) || Number(raw) < 1) return null
  return raw
}

function upstreamFailure(res: { status: number; transportError?: boolean }, parsed: Record<string, unknown> | null, fallback: string, portal: boolean): AiBffResult {
  if (res.transportError) {
    return { status: 503, body: { code: 'UPSTREAM_UNAVAILABLE', message: '后端智能服务连接暂不可用，本次请求结果未确认（未自动重试）', data: null } }
  }
  if (!parsed) {
    return { status: res.status >= 500 ? 503 : res.status || 502, body: { code: 'UPSTREAM_ERROR', message: fallback, data: null } }
  }
  if (portal && res.status === 401) {
    const upstreamCode = typeof parsed.code === 'string' ? parsed.code : ''
    // 后端会话级业务 401（如 12_031_SESSION）原样透传错误码与说明，供页面区分“会话归属/上下文失效”与普通登录过期
    if (/^12_\d{3}_/.test(upstreamCode)) return { status: 401, body: parsed }
    return { status: 401, body: { ...parsed, code: 'PORTAL_LOGIN_REQUIRED', message: '登录状态已失效，请重新登录客户中心' } }
  }
  return { status: res.status || 502, body: parsed }
}

export interface PublicForwardOptions {
  method: 'GET' | 'POST'
  upstreamPath: string
  authority: string
  proto: string
  originHeader?: string
  refererHeader?: string
  cookieHeader?: string
  visitorKey?: string
  idempotencyKey?: string
  ifMatch?: string
  requireIfMatch?: boolean
  rawQuery?: Record<string, unknown>
  queryKind?: 'messages' | 'stream' | 'none'
  body?: unknown
  bodyKind?: string
  codePrefix?: string
  timeoutMs?: number
  httpImpl?: KbHttpImpl
}

export async function forwardPublicAi(apiBase: string, opts: PublicForwardOptions): Promise<AiBffResult> {
  let query: Record<string, string> = {}
  if (opts.queryKind === 'messages') {
    const q = buildAiListQuery(opts.rawQuery)
    if (!q.ok) return badResult(q)
    query = q.query
  } else if (opts.queryKind === 'stream') {
    const q = buildStreamQuery(opts.rawQuery)
    if (!q.ok) return badResult(q)
    query = q.query
  }

  let bodyJson: string | undefined
  if (opts.method === 'POST') {
    const checked = validatePublicAiBody(opts.bodyKind || '', opts.body, opts.codePrefix || '12_014')
    if (!checked.ok) return badResult(checked)
    if (!idemKeyOk(opts.idempotencyKey)) {
      return badResult({ status: 400, code: 'IDEMPOTENCY_REQUIRED', message: '写操作须携带 8~96 字符的 Idempotency-Key' })
    }
    bodyJson = JSON.stringify(checked.body)
  }

  let ifMatchValue: string | null = null
  if (opts.ifMatch !== undefined || opts.requireIfMatch) {
    ifMatchValue = ifMatchOk(opts.ifMatch)
    if (!ifMatchValue) {
      return badResult({ status: 428, code: 'VERSION_REQUIRED', message: '缺少有效的 If-Match 会话版本号，请刷新会话详情后再发送' })
    }
  }

  const isStream = opts.queryKind === 'stream'
  const headers: Record<string, string> = {
    Accept: isStream ? 'text/event-stream' : 'application/json',
    'X-Request-ID': newKbRequestId(),
  }
  if (opts.authority) headers.Host = opts.authority
  const visitorCookie = extractVisitorCookie(opts.cookieHeader)
  if (visitorCookie) headers.Cookie = visitorCookie
  if (opts.visitorKey && isValidVisitorKey(opts.visitorKey)) {
    headers['X-Visitor-Key'] = opts.visitorKey.trim()
  }

  if (opts.method === 'POST') {
    headers['Content-Type'] = 'application/json'
    headers['Idempotency-Key'] = (opts.idempotencyKey || '').trim()
    const origin = (opts.originHeader || '').trim()
    const referer = (opts.refererHeader || '').trim()
    if (origin) headers.Origin = origin
    else headers.Origin = `${opts.proto === 'https' ? 'https' : 'http'}://${opts.authority}`
    if (referer) headers.Referer = referer
    if (ifMatchValue) headers['If-Match'] = ifMatchValue
  }

  const res = await kbHttp(opts.httpImpl, {
    url: buildKbUpstreamUrl(apiBase, opts.upstreamPath, query),
    method: opts.method,
    headers,
    body: bodyJson,
    timeoutMs: opts.timeoutMs ?? (opts.method === 'POST' && opts.bodyKind === 'message' ? 60000 : 15000),
  })

  if (isStream && res.status === 200 && !res.transportError) {
    const outHeaders: Record<string, string> = { 'Content-Type': 'text/event-stream; charset=utf-8' }
    const reqId = firstHeaderValue(res.headers['x-request-id'])
    if (reqId) outHeaders['X-Request-ID'] = reqId
    return {
      status: 200,
      text: res.buffer.toString('utf8'),
      contentType: 'text/event-stream; charset=utf-8',
      headers: outHeaders,
    }
  }

  const parsed = kbJson(res)
  const out = upstreamFailure(res, parsed, '操作未完成，您的输入已保留', false)
  const etag = firstHeaderValue(res.headers['etag'])
  if (etag) out.headers = { ...(out.headers || {}), ETag: etag }
  const reqId = firstHeaderValue(res.headers['x-request-id'])
  if (reqId) out.headers = { ...(out.headers || {}), 'X-Request-ID': reqId }

  const cookies: string[] = []
  for (const sc of allSetCookies(res.headers)) {
    if (/^\s*hope_visitor=/i.test(sc)) {
      const cleaned = rewriteVisitorSetCookie(sc, opts.proto)
      if (cleaned) cookies.push(cleaned)
    }
  }
  if (cookies.length) out.setCookies = cookies
  return out
}

function sessionCookieOnly(cookieHeader?: string): string | undefined {
  const m = (cookieHeader || '').match(/(?:^|;\s*)hope_session=([^;\s]+)/)
  return m && m[1] ? `hope_session=${m[1]}` : undefined
}

export interface PortalForwardOptions {
  method: 'GET' | 'POST'
  upstreamPath: string
  cookieHeader?: string
  csrfToken?: string
  idempotencyKey?: string
  ifMatch?: string
  requireIfMatch?: boolean
  rawQuery?: Record<string, unknown>
  queryKind?: 'messages' | 'stream' | 'none'
  body?: unknown
  bodyKind?: string
  codePrefix?: string
  timeoutMs?: number
  httpImpl?: KbHttpImpl
}

export async function forwardPortalAi(apiBase: string, opts: PortalForwardOptions): Promise<AiBffResult> {
  const sessionCookie = sessionCookieOnly(opts.cookieHeader)
  if (!sessionCookie) {
    return badResult({ status: 401, code: 'PORTAL_LOGIN_REQUIRED', message: '请先登录客户中心后再使用客户智能服务' })
  }

  let query: Record<string, string> = {}
  if (opts.queryKind === 'messages') {
    const q = buildAiListQuery(opts.rawQuery)
    if (!q.ok) return badResult(q)
    query = q.query
  } else if (opts.queryKind === 'stream') {
    const q = buildStreamQuery(opts.rawQuery, '12_028_STREAM')
    if (!q.ok) return badResult(q)
    query = q.query
  }

  const headers: Record<string, string> = {
    Accept: opts.queryKind === 'stream' ? 'text/event-stream' : 'application/json',
    Cookie: sessionCookie,
    'X-Request-ID': newKbRequestId(),
  }

  let bodyJson: string | undefined
  if (opts.method === 'POST') {
    const csrf = (opts.csrfToken || '').trim()
    if (!csrf) {
      return badResult({ status: 403, code: 'CSRF_REQUIRED_LOCAL', message: '缺少内存防伪令牌（CSRF），请刷新页面后重试' })
    }
    if (!idemKeyOk(opts.idempotencyKey)) {
      return badResult({ status: 400, code: 'IDEMPOTENCY_REQUIRED', message: '写操作须携带 8~96 字符的 Idempotency-Key' })
    }
    const checked = validatePublicAiBody(opts.bodyKind || '', opts.body, opts.codePrefix || '12_019')
    if (!checked.ok) return badResult(checked)
    headers['Content-Type'] = 'application/json'
    headers['X-CSRF-Token'] = csrf
    headers['Idempotency-Key'] = (opts.idempotencyKey || '').trim()
    bodyJson = JSON.stringify(checked.body)
  }

  if (opts.ifMatch !== undefined || opts.requireIfMatch) {
    const v = ifMatchOk(opts.ifMatch)
    if (!v) return badResult({ status: 428, code: 'VERSION_REQUIRED', message: '缺少有效的 If-Match 会话版本号，请刷新后再发送' })
    headers['If-Match'] = v
  }

  const res = await kbHttp(opts.httpImpl, {
    url: buildKbUpstreamUrl(apiBase, opts.upstreamPath, query),
    method: opts.method,
    headers,
    body: bodyJson,
    timeoutMs: opts.timeoutMs ?? (opts.method === 'POST' && opts.bodyKind === 'message' ? 60000 : 15000),
  })

  if (opts.queryKind === 'stream' && res.status === 200 && !res.transportError) {
    return {
      status: 200,
      text: res.buffer.toString('utf8'),
      contentType: 'text/event-stream; charset=utf-8',
      headers: { 'Content-Type': 'text/event-stream; charset=utf-8' },
    }
  }

  const parsed = kbJson(res)
  const out = upstreamFailure(res, parsed, '客户智能服务请求未完成，您的输入已保留', true)
  const etag = firstHeaderValue(res.headers['etag'])
  if (etag) out.headers = { ...(out.headers || {}), ETag: etag }
  const reqId = firstHeaderValue(res.headers['x-request-id'])
  if (reqId) out.headers = { ...(out.headers || {}), 'X-Request-ID': reqId }
  return out
}

// ---------------------------------------------------------------------------
// 受控路由白名单（[...slug] 统一入口）：仅放行明确的 API-12 公开/门户端点，UUID 严格校验
// ---------------------------------------------------------------------------

export interface MatchedAiRoute {
  upstreamPath: string
  apiCode: string
  queryKind: 'messages' | 'stream' | 'none'
  bodyKind?: string
  requireIfMatch?: boolean
}

const CONV_SEGMENT = /^conversations\/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})$/i

export function matchPublicAiRoute(method: string, slug: string): MatchedAiRoute | null {
  const m = method.toUpperCase()
  const s = (slug || '').replace(/^\/+|\/+$/g, '')
  if (m === 'POST' && s === 'conversations') {
    return { upstreamPath: '/api/v1/public/ai/conversations', apiCode: '013', queryKind: 'none', bodyKind: 'conversation' }
  }
  if (m === 'POST' && s === 'feedback') {
    return { upstreamPath: '/api/v1/public/ai/feedback', apiCode: '016', queryKind: 'none', bodyKind: 'feedback' }
  }
  const c = CONV_SEGMENT.exec(s)
  if (c && m === 'GET') {
    return { upstreamPath: `/api/v1/public/ai/conversations/${c[1]}`, apiCode: '030', queryKind: 'none' }
  }
  const sub = /^conversations\/([0-9a-f-]{36})\/(messages|stream|handoff|inquiry)$/i.exec(s)
  if (!sub || !isAiUuid(sub[1])) return null
  const id = sub[1]!
  const action = sub[2]!.toLowerCase()
  if (action === 'messages' && m === 'POST') {
    return { upstreamPath: `/api/v1/public/ai/conversations/${id}/messages`, apiCode: '014', queryKind: 'none', bodyKind: 'message', requireIfMatch: true }
  }
  if (action === 'messages' && m === 'GET') {
    return { upstreamPath: `/api/v1/public/ai/conversations/${id}/messages`, apiCode: '015', queryKind: 'messages' }
  }
  if (action === 'stream' && m === 'GET') {
    return { upstreamPath: `/api/v1/public/ai/conversations/${id}/stream`, apiCode: '027', queryKind: 'stream' }
  }
  if (action === 'handoff' && m === 'POST') {
    return { upstreamPath: `/api/v1/public/ai/conversations/${id}/handoff`, apiCode: '017', queryKind: 'none', bodyKind: 'handoff' }
  }
  if (action === 'inquiry' && m === 'POST') {
    return { upstreamPath: `/api/v1/public/ai/conversations/${id}/inquiry`, apiCode: '011', queryKind: 'none', bodyKind: 'inquiry' }
  }
  return null
}

export function matchPortalAiRoute(method: string, slug: string): MatchedAiRoute | null {
  const m = method.toUpperCase()
  const s = (slug || '').replace(/^\/+|\/+$/g, '')
  if (m === 'POST' && s === 'conversations') {
    return { upstreamPath: '/api/v1/portal/ai/conversations', apiCode: '018', queryKind: 'none', bodyKind: 'conversation' }
  }
  if (m === 'POST' && s === 'feedback') {
    return { upstreamPath: '/api/v1/portal/ai/feedback', apiCode: '021', queryKind: 'none', bodyKind: 'feedback' }
  }
  const c = CONV_SEGMENT.exec(s)
  if (c && m === 'GET') {
    return { upstreamPath: `/api/v1/portal/ai/conversations/${c[1]}`, apiCode: '031', queryKind: 'none' }
  }
  const sub = /^conversations\/([0-9a-f-]{36})\/(messages|stream|handoff|ticket)$/i.exec(s)
  if (!sub || !isAiUuid(sub[1])) return null
  const id = sub[1]!
  const action = sub[2]!.toLowerCase()
  if (action === 'messages' && m === 'POST') {
    return { upstreamPath: `/api/v1/portal/ai/conversations/${id}/messages`, apiCode: '019', queryKind: 'none', bodyKind: 'message', requireIfMatch: true }
  }
  if (action === 'messages' && m === 'GET') {
    return { upstreamPath: `/api/v1/portal/ai/conversations/${id}/messages`, apiCode: '020', queryKind: 'messages' }
  }
  if (action === 'stream' && m === 'GET') {
    return { upstreamPath: `/api/v1/portal/ai/conversations/${id}/stream`, apiCode: '028', queryKind: 'stream' }
  }
  if (action === 'handoff' && m === 'POST') {
    return { upstreamPath: `/api/v1/portal/ai/conversations/${id}/handoff`, apiCode: '022', queryKind: 'none', bodyKind: 'handoff' }
  }
  if (action === 'ticket' && m === 'POST') {
    return { upstreamPath: `/api/v1/portal/ai/conversations/${id}/ticket`, apiCode: '012', queryKind: 'none', bodyKind: 'ticket' }
  }
  return null
}
