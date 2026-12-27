// 公开帮助中心 BFF 逻辑（UI-11-06，API-11-012 / 013 / 014 / 070）
// 安全约束：
// - 透传原始 Host authority（含端口）供后端 cms_domain 与 Origin 端口级同源核验；
// - Cookie 仅提取 hope_visitor，绝不把 hope_session 转发给 /api/v1/public/*；
// - 012 只接受白名单查询键，不透传 space_id/site_id/enterprise_id；空 query 本地拦截不伪造零结果；
// - 014 Body 只组 { usage_id, helpful, detail? }，禁止携带越权字段；
// - 070 原样透传二进制 Buffer 与 Content-Type / Content-Disposition / Retry-After，不 JSON.parse、不转 302、不暴露 object_key。
import { extractVisitorCookie } from './public-core'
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
  isKbUuid,
  normalizeKbSearchItems,
  normalizeKbAttachments,
  charCount,
  KB_PUBLIC_SEARCH_KEYS,
} from '../../shared/utils/knowledge'

export interface KbProxyResult {
  status: number
  body: Record<string, unknown>
  setCookie?: string
}

function upstreamError(res: { status: number; transportError?: boolean }, parsed: Record<string, unknown> | null, fallback: string): KbProxyResult {
  if (res.transportError || res.status >= 500 && !parsed) {
    return { status: 503, body: { code: 'UPSTREAM_UNAVAILABLE', message: '知识库服务暂时不可用，请稍后重试', data: null } }
  }
  const code = typeof parsed?.code === 'string' && parsed.code ? parsed.code : res.status === 404 ? 'NOT_FOUND' : 'UPSTREAM_ERROR'
  const message = typeof parsed?.message === 'string' && parsed.message.trim() ? parsed.message : fallback
  const body: Record<string, unknown> = { code, message, data: null }
  if (parsed && Array.isArray(parsed.errors) && parsed.errors.length) body.errors = parsed.errors
  return { status: res.status || 502, body }
}

export function buildKbSearchUpstreamQuery(raw: Record<string, unknown>): { ok: true; query: Record<string, string> } | { ok: false; result: KbProxyResult } {
  const query: Record<string, string> = {}
  for (const key of KB_PUBLIC_SEARCH_KEYS) {
    const val = raw[key]
    const s = typeof val === 'string' ? val : Array.isArray(val) && typeof val[0] === 'string' ? val[0] : ''
    const trimmed = s.trim()
    if (trimmed) query[key] = trimmed
  }
  const q = query.query || ''
  if (!q) {
    return { ok: false, result: { status: 422, body: { code: '11_012_SEARCH_EMPTY', message: '检索关键词不能为空', data: null } } }
  }
  if (charCount(q) > 120) {
    return {
      ok: false,
      result: { status: 422, body: { code: 'INVALID_FIELD', message: '检索关键词不能超过 120 字', data: null, errors: [{ field: 'query', message: '长度须为 1~120 字' }] } },
    }
  }
  for (const idKey of ['product_id', 'release_id'] as const) {
    if (query[idKey] && !isKbUuid(query[idKey])) {
      return { ok: false, result: { status: 422, body: { code: '11_012_SEARCH_EMPTY', message: '筛选标识格式无效', data: null } } }
    }
  }
  if (query.limit) {
    if (!/^\d+$/.test(query.limit) || Number(query.limit) < 1 || Number(query.limit) > 100) {
      return { ok: false, result: { status: 422, body: { code: 'INVALID_FIELD', message: 'limit 须为 1~100 整数', data: null } } }
    }
  }
  return { ok: true, query }
}

export async function searchPublicKb(
  apiBase: string,
  opts: {
    authority: string
    rawQuery: Record<string, unknown>
    cookie?: string
    httpImpl?: KbHttpImpl
  },
): Promise<KbProxyResult> {
  const built = buildKbSearchUpstreamQuery(opts.rawQuery)
  if (!built.ok) return built.result
  const headers: Record<string, string> = {
    Accept: 'application/json',
    'X-Request-ID': newKbRequestId(),
  }
  if (opts.authority) headers.Host = opts.authority
  const visitor = extractVisitorCookie(opts.cookie)
  if (visitor) headers.Cookie = visitor

  const res = await kbHttp(opts.httpImpl, {
    url: buildKbUpstreamUrl(apiBase, '/api/v1/public/knowledge/search', built.query),
    method: 'GET',
    headers,
  })
  const parsed = kbJson(res)
  if (res.status === 200 && parsed) {
    const data = (parsed.data || {}) as Record<string, unknown>
    const page = (parsed.page || {}) as Record<string, unknown>
    const rawPage = (page && Object.keys(page).length ? page : data.page) as Record<string, unknown> || {}
    return {
      status: 200,
      body: {
        code: 'OK',
        data: { items: normalizeKbSearchItems(data.items) },
        page: {
          has_more: rawPage.has_more === true,
          next_cursor: typeof rawPage.next_cursor === 'string' && rawPage.next_cursor ? rawPage.next_cursor : null,
        },
      },
    }
  }
  return upstreamError(res, parsed, '帮助内容检索失败，请稍后重试')
}

export async function readPublicKb(
  apiBase: string,
  opts: { authority: string; revisionId: string; cookie?: string; httpImpl?: KbHttpImpl },
): Promise<KbProxyResult> {
  if (!isKbUuid(opts.revisionId)) {
    return { status: 422, body: { code: '11_013_KB_UNAVAILABLE', message: '修订标识格式无效或内容不可查看', data: null } }
  }
  const headers: Record<string, string> = {
    Accept: 'application/json',
    'X-Request-ID': newKbRequestId(),
  }
  if (opts.authority) headers.Host = opts.authority
  const visitor = extractVisitorCookie(opts.cookie)
  if (visitor) headers.Cookie = visitor

  const res = await kbHttp(opts.httpImpl, {
    url: buildKbUpstreamUrl(apiBase, `/api/v1/public/knowledge/revisions/${encodeURIComponent(opts.revisionId)}`),
    method: 'GET',
    headers,
  })
  const parsed = kbJson(res)
  if (res.status === 200 && parsed) {
    const d = (parsed.data || {}) as Record<string, unknown>
    return {
      status: 200,
      body: {
        code: 'OK',
        data: {
          title: typeof d.title === 'string' ? d.title : '',
          body: typeof d.body === 'string' ? d.body : '',
          attachments: normalizeKbAttachments(d.attachments),
          usage_id: typeof d.usage_id === 'string' && d.usage_id ? d.usage_id : null,
          revision_id: typeof d.revision_id === 'string' && d.revision_id ? d.revision_id : opts.revisionId,
        },
      },
    }
  }
  return upstreamError(res, parsed, '该内容暂时无法读取')
}

export function validateKbFeedbackBody(raw: unknown): { ok: true; body: { usage_id: string; helpful: boolean; detail?: string } } | { ok: false; result: KbProxyResult } {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return { ok: false, result: { status: 400, body: { code: 'BAD_REQUEST', message: '反馈请求体须为 JSON 对象', data: null } } }
  }
  const r = raw as Record<string, unknown>
  const usageId = typeof r.usage_id === 'string' ? r.usage_id.trim() : ''
  if (!isKbUuid(usageId)) {
    return {
      ok: false,
      result: { status: 422, body: { code: 'INVALID_FIELD', message: '缺少有效的本次阅读凭证 usage_id，请刷新正文', data: null, errors: [{ field: 'usage_id', message: 'usage_id 须为有效 UUID' }] } },
    }
  }
  if (typeof r.helpful !== 'boolean') {
    return {
      ok: false,
      result: { status: 422, body: { code: 'INVALID_FIELD', message: '请选择「有帮助」或「没帮助」', data: null, errors: [{ field: 'helpful', message: 'helpful 须为布尔值' }] } },
    }
  }
  if (r.detail !== undefined && r.detail !== null && typeof r.detail !== 'string') {
    return { ok: false, result: { status: 422, body: { code: 'INVALID_FIELD', message: '纠错说明须为文本', data: null } } }
  }
  const detailRaw = typeof r.detail === 'string' ? r.detail : ''
  const detail = detailRaw.trim()
  if (charCount(detailRaw) > 1000) {
    return {
      ok: false,
      result: { status: 422, body: { code: 'INVALID_FIELD', message: '纠错说明不能超过 1000 字', data: null, errors: [{ field: 'detail', message: '长度不能超过 1000 字' }] } },
    }
  }
  const body: { usage_id: string; helpful: boolean; detail?: string } = { usage_id: usageId, helpful: r.helpful }
  if (detail) body.detail = detail
  return { ok: true, body }
}

export async function createPublicKbFeedback(
  apiBase: string,
  opts: {
    authority: string
    proto?: string
    originHeader?: string
    refererHeader?: string
    cookie?: string
    idempotencyKey?: string
    requestId?: string
    body: unknown
    httpImpl?: KbHttpImpl
  },
): Promise<KbProxyResult> {
  const validated = validateKbFeedbackBody(opts.body)
  if (!validated.ok) return validated.result
  const headers: Record<string, string> = {
    Accept: 'application/json',
    'Content-Type': 'application/json',
    'X-Request-ID': (opts.requestId || '').trim() || newKbRequestId(),
    'Idempotency-Key': (opts.idempotencyKey || '').trim() || `kb014-${newKbRequestId()}`,
  }
  if (opts.authority) headers.Host = opts.authority
  const origin = (opts.originHeader || '').trim()
  const referer = (opts.refererHeader || '').trim()
  const fallbackOrigin = opts.authority ? `${opts.proto === 'https' ? 'https' : 'http'}://${opts.authority}` : ''
  if (origin) headers.Origin = origin
  else if (fallbackOrigin) headers.Origin = fallbackOrigin
  if (referer) headers.Referer = referer
  const visitor = extractVisitorCookie(opts.cookie)
  if (visitor) headers.Cookie = visitor

  const res = await kbHttp(opts.httpImpl, {
    url: buildKbUpstreamUrl(apiBase, '/api/v1/public/knowledge/feedback'),
    method: 'POST',
    headers,
    body: JSON.stringify(validated.body),
  })
  const parsed = kbJson(res)
  if (res.status === 200 && parsed) {
    const d = (parsed.data || {}) as Record<string, unknown>
    return {
      status: 200,
      body: {
        code: typeof parsed.code === 'string' ? parsed.code : 'OK',
        data: { feedback_id: typeof d.feedback_id === 'string' ? d.feedback_id : '' },
      },
    }
  }
  return upstreamError(res, parsed, '反馈提交未成功，您的草稿已保留，请稍后重试')
}

export interface KbAttachmentDownloadResult {
  status: number
  headers: Record<string, string>
  buffer?: Buffer
  body?: Record<string, unknown>
}

export async function downloadPublicKbAttachment(
  apiBase: string,
  opts: { authority: string; revisionId: string; fileId: string; cookie?: string; rangeHeader?: string; httpImpl?: KbHttpImpl },
): Promise<KbAttachmentDownloadResult> {
  if (!isKbUuid(opts.revisionId) || !isKbUuid(opts.fileId)) {
    return {
      status: 404,
      headers: { 'Content-Type': 'application/json; charset=utf-8', 'Cache-Control': 'no-store' },
      body: { code: '11_070_FILE_HIDDEN', message: '该附件当前不可下载（可能已更新或撤回）', data: null },
    }
  }
  const headers: Record<string, string> = {
    Accept: '*/*',
    'X-Request-ID': newKbRequestId(),
  }
  if (opts.authority) headers.Host = opts.authority
  const visitor = extractVisitorCookie(opts.cookie)
  if (visitor) headers.Cookie = visitor
  if (opts.rangeHeader && /^bytes=\d*-\d*(,\s*\d*-\d*)*$/.test(opts.rangeHeader.trim())) {
    headers.Range = opts.rangeHeader.trim()
  }

  const res = await kbHttp(opts.httpImpl, {
    url: buildKbUpstreamUrl(apiBase, `/api/v1/public/knowledge/revisions/${encodeURIComponent(opts.revisionId)}/attachment`, { file_id: opts.fileId }),
    method: 'GET',
    headers,
  })

  if ((res.status === 200 || res.status === 206) && !res.transportError) {
    const h = res.headers
    const outHeaders: Record<string, string> = {
      'Content-Type': firstHeaderValue(h['content-type']) || 'application/octet-stream',
      'Content-Disposition': firstHeaderValue(h['content-disposition']) || 'attachment',
      'X-Content-Type-Options': 'nosniff',
      'Cache-Control': 'no-store',
    }
    const len = firstHeaderValue(h['content-length'])
    if (len && /^\d+$/.test(len)) outHeaders['Content-Length'] = len
    const cr = firstHeaderValue(h['content-range'])
    if (cr && /^bytes\s+\d+-\d+\/\d+$/i.test(cr)) outHeaders['Content-Range'] = cr
    return { status: res.status, headers: outHeaders, buffer: res.buffer }
  }

  const parsed = kbJson(res)
  const err = upstreamError(res, parsed, '附件下载失败')
  const outHeaders: Record<string, string> = {
    'Content-Type': 'application/json; charset=utf-8',
    'Cache-Control': 'no-store',
  }
  const retryAfter = firstHeaderValue(res.headers['retry-after'])
  if (retryAfter && /^[0-9]+$/.test(retryAfter.trim())) outHeaders['Retry-After'] = retryAfter.trim()
  return { status: err.status, headers: outHeaders, body: err.body }
}

export { allSetCookies }
