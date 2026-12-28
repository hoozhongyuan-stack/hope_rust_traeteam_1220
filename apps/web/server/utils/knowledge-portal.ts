// 客户帮助中心 BFF 逻辑（UI-11-07，API-11-015 / 016 / 017，门户上下文与受控文件 15-010）
// 安全约束：
// - 所有接口先核验 hope_session 与 GET /api/v1/auth/me（realm === 'customer'），非客户/无会话零业务调用；
// - 写操作强制内存 X-CSRF-Token 与 Idempotency-Key（缺失本地拒绝，不发上游）；
// - 017 Body 仅 { usage_id, helpful, detail? }；015 查询参数严格白名单，不注入 customer_id/enterprise_id（由服务端会话判定）；
// - 切企业透传上游新 Set-Cookie（清洗 Domain、HTTP 下去除 Secure）并返回新 CSRF，绝不返回会话 token 到 JSON body。
import { rewriteVisitorSetCookie } from './public-core'
import {
  allSetCookies,
  buildKbUpstreamUrl,
  firstHeaderValue,
  kbHttp,
  kbJson,
  newKbRequestId,
  type KbHttpImpl,
} from './knowledge-http'
import { isKbUuid, normalizeKbAttachments, normalizeKbSearchItems } from '../../shared/utils/knowledge'
import { buildKbSearchUpstreamQuery, validateKbFeedbackBody, type KbProxyResult } from './knowledge-public'

export interface KbPortalCustomerIdentity {
  cookie: string
  accountId: string | null
  customerId: string | null
  memberId: string | null
  siteId: string | null
  csrf: string | null
}

export function sessionCookieOnly(cookieHeader?: string): string | undefined {
  const m = (cookieHeader || '').match(/(?:^|;\s*)hope_session=([^;\s]+)/)
  return m && m[1] ? `hope_session=${m[1]}` : undefined
}

async function requireKbCustomer(
  apiBase: string,
  cookieHeader: string | undefined,
  httpImpl?: KbHttpImpl,
): Promise<{ ok: true; identity: KbPortalCustomerIdentity } | { ok: false; result: KbProxyResult }> {
  const cookie = sessionCookieOnly(cookieHeader)
  if (!cookie) {
    return { ok: false, result: { status: 401, body: { code: 'PORTAL_LOGIN_REQUIRED', message: '请先登录客户中心', data: null } } }
  }
  const res = await kbHttp(httpImpl, {
    url: buildKbUpstreamUrl(apiBase, '/api/v1/auth/me'),
    method: 'GET',
    headers: { Accept: 'application/json', Cookie: cookie, 'X-Request-ID': newKbRequestId() },
  })
  if (res.transportError) {
    return { ok: false, result: { status: 503, body: { code: 'UPSTREAM_UNAVAILABLE', message: '会话校验服务暂不可用，请稍后重试', data: null } } }
  }
  if (res.status === 401) {
    return { ok: false, result: { status: 401, body: { code: 'PORTAL_LOGIN_REQUIRED', message: '登录状态已失效，请重新登录客户中心', data: null } } }
  }
  const parsed = kbJson(res)
  const d = (parsed?.data || {}) as Record<string, unknown>
  if (res.status !== 200 || !parsed || d.realm !== 'customer') {
    return { ok: false, result: { status: 403, body: { code: 'PORTAL_CUSTOMER_ONLY', message: '仅客户成员会话可访问客户帮助中心，员工账号请使用员工后台', data: null } } }
  }
  return {
    ok: true,
    identity: {
      cookie,
      accountId: typeof d.account_id === 'string' ? d.account_id : null,
      customerId: typeof d.customer_id === 'string' ? d.customer_id : null,
      memberId: typeof d.member_id === 'string' ? d.member_id : null,
      siteId: typeof d.site_id === 'string' ? d.site_id : null,
      csrf: typeof d.csrf === 'string' ? d.csrf : null,
    },
  }
}

function passPortalUpstream(res: { status: number; transportError?: boolean }, parsed: Record<string, unknown> | null, fallback: string): KbProxyResult {
  if (res.transportError || (res.status >= 500 && !parsed)) {
    return { status: 503, body: { code: 'UPSTREAM_UNAVAILABLE', message: '知识库服务暂不可用，请稍后重试；本次请求未确认写入', data: null } }
  }
  if (res.status === 401) {
    return { status: 401, body: { code: 'PORTAL_LOGIN_REQUIRED', message: '登录状态已失效，请重新登录客户中心', data: null } }
  }
  const code = typeof parsed?.code === 'string' && parsed.code ? parsed.code : 'UPSTREAM_ERROR'
  const message = typeof parsed?.message === 'string' && parsed.message.trim() ? parsed.message : fallback
  const out: Record<string, unknown> = { code, message, data: null }
  if (parsed && Array.isArray(parsed.errors) && parsed.errors.length) out.errors = parsed.errors
  return { status: res.status || 502, body: out }
}

export async function searchPortalKb(
  apiBase: string,
  opts: { cookieHeader?: string; rawQuery: Record<string, unknown>; httpImpl?: KbHttpImpl },
): Promise<KbProxyResult> {
  const auth = await requireKbCustomer(apiBase, opts.cookieHeader, opts.httpImpl)
  if (!auth.ok) return auth.result
  const built = buildKbSearchUpstreamQuery(opts.rawQuery)
  if (!built.ok) {
    const msg = built.result.body.message
    return {
      status: built.result.status,
      body: {
        ...built.result.body,
        code: built.result.body.code === '11_012_SEARCH_EMPTY' ? '11_015_SEARCH_EMPTY' : built.result.body.code,
        message: typeof msg === 'string' ? msg : '请输入有效关键词',
      },
    }
  }
  const res = await kbHttp(opts.httpImpl, {
    url: buildKbUpstreamUrl(apiBase, '/api/v1/portal/knowledge/search', built.query),
    method: 'GET',
    headers: { Accept: 'application/json', Cookie: auth.identity.cookie, 'X-Request-ID': newKbRequestId() },
  })
  const parsed = kbJson(res)
  if (res.status === 200 && parsed) {
    const data = (parsed.data || {}) as Record<string, unknown>
    const page = (parsed.page || data.page || {}) as Record<string, unknown>
    return {
      status: 200,
      body: {
        code: 'OK',
        data: { items: normalizeKbSearchItems(data.items) },
        page: {
          has_more: page.has_more === true,
          next_cursor: typeof page.next_cursor === 'string' && page.next_cursor ? page.next_cursor : null,
        },
      },
    }
  }
  return passPortalUpstream(res, parsed, '检索失败，请稍后重试')
}

export async function readPortalKb(
  apiBase: string,
  opts: { cookieHeader?: string; revisionId: string; httpImpl?: KbHttpImpl },
): Promise<KbProxyResult> {
  const auth = await requireKbCustomer(apiBase, opts.cookieHeader, opts.httpImpl)
  if (!auth.ok) return auth.result
  if (!isKbUuid(opts.revisionId)) {
    return { status: 422, body: { code: '11_016_KB_UNAVAILABLE', message: '该资料当前不可查看', data: null } }
  }
  const res = await kbHttp(opts.httpImpl, {
    url: buildKbUpstreamUrl(apiBase, `/api/v1/portal/knowledge/revisions/${encodeURIComponent(opts.revisionId)}`),
    method: 'GET',
    headers: { Accept: 'application/json', Cookie: auth.identity.cookie, 'X-Request-ID': newKbRequestId() },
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
  return passPortalUpstream(res, parsed, '该资料当前不可查看')
}

export async function createPortalKbFeedback(
  apiBase: string,
  opts: {
    cookieHeader?: string
    csrfToken?: string
    idempotencyKey?: string
    requestId?: string
    body: unknown
    httpImpl?: KbHttpImpl
  },
): Promise<KbProxyResult> {
  const auth = await requireKbCustomer(apiBase, opts.cookieHeader, opts.httpImpl)
  if (!auth.ok) return auth.result
  const csrf = (opts.csrfToken || '').trim()
  if (!csrf) {
    return { status: 403, body: { code: 'CSRF_REQUIRED', message: '缺少内存 CSRF 令牌，请刷新后重试', data: null } }
  }
  const validated = validateKbFeedbackBody(opts.body)
  if (!validated.ok) return validated.result
  const res = await kbHttp(opts.httpImpl, {
    url: buildKbUpstreamUrl(apiBase, '/api/v1/portal/knowledge/feedback'),
    method: 'POST',
    headers: {
      Accept: 'application/json',
      'Content-Type': 'application/json',
      Cookie: auth.identity.cookie,
      'X-CSRF-Token': csrf,
      'Idempotency-Key': (opts.idempotencyKey || '').trim() || `kb017-${newKbRequestId()}`,
      'X-Request-ID': (opts.requestId || '').trim() || newKbRequestId(),
    },
    body: JSON.stringify(validated.body),
  })
  const parsed = kbJson(res)
  if (res.status === 200 && parsed) {
    const d = (parsed.data || {}) as Record<string, unknown>
    return { status: 200, body: { code: 'OK', data: { feedback_id: typeof d.feedback_id === 'string' ? d.feedback_id : '' } } }
  }
  return passPortalUpstream(res, parsed, '反馈提交未成功，您的草稿已保留')
}

export async function getKbPortalCsrf(
  apiBase: string,
  opts: { cookieHeader?: string; httpImpl?: KbHttpImpl },
): Promise<KbProxyResult> {
  const auth = await requireKbCustomer(apiBase, opts.cookieHeader, opts.httpImpl)
  if (!auth.ok) return auth.result
  const res = await kbHttp(opts.httpImpl, {
    url: buildKbUpstreamUrl(apiBase, '/api/v1/auth/csrf'),
    method: 'GET',
    headers: { Accept: 'application/json', Cookie: auth.identity.cookie, 'X-Request-ID': newKbRequestId() },
  })
  const parsed = kbJson(res)
  if (res.status === 200 && parsed) {
    const d = (parsed.data || {}) as Record<string, unknown>
    const csrf = typeof d.csrf === 'string' ? d.csrf : typeof d.csrf_token === 'string' ? d.csrf_token : ''
    if (csrf) return { status: 200, body: { code: 'OK', data: { csrf } } }
  }
  return passPortalUpstream(res, parsed, '获取防伪令牌失败')
}

export async function listKbPortalContexts(
  apiBase: string,
  opts: { cookieHeader?: string; httpImpl?: KbHttpImpl },
): Promise<KbProxyResult> {
  const auth = await requireKbCustomer(apiBase, opts.cookieHeader, opts.httpImpl)
  if (!auth.ok) return auth.result
  const res = await kbHttp(opts.httpImpl, {
    url: buildKbUpstreamUrl(apiBase, '/api/v1/portal/contexts'),
    method: 'GET',
    headers: { Accept: 'application/json', Cookie: auth.identity.cookie, 'X-Request-ID': newKbRequestId() },
  })
  const parsed = kbJson(res)
  if (res.status === 200 && parsed) {
    const d = (parsed.data || {}) as Record<string, unknown>
    const rawItems = Array.isArray(d.items) ? d.items : []
    const items: Array<Record<string, unknown>> = []
    for (const item of rawItems) {
      if (!item || typeof item !== 'object') continue
      const r = item as Record<string, unknown>
      if (!isKbUuid(r.member_id) || !isKbUuid(r.customer_id)) continue
      const isCurrent = auth.identity.memberId
        ? r.member_id === auth.identity.memberId
        : r.current === true
      items.push({
        member_id: r.member_id,
        customer_id: r.customer_id,
        company: typeof r.company === 'string' ? r.company : '',
        site_id: typeof r.site_id === 'string' ? r.site_id : '',
        host: typeof r.host === 'string' ? r.host : '',
        current: isCurrent,
      })
    }
    return {
      status: 200,
      body: {
        code: 'OK',
        data: {
          items,
          current: {
            customer_id: auth.identity.customerId,
            member_id: auth.identity.memberId,
            site_id: auth.identity.siteId,
          },
        },
      },
    }
  }
  return passPortalUpstream(res, parsed, '获取企业上下文失败')
}

export interface KbPortalContextSwitchResult {
  status: number
  body: Record<string, unknown>
  setCookie?: string
}

export async function switchKbPortalContext(
  apiBase: string,
  opts: {
    cookieHeader?: string
    csrfToken?: string
    idempotencyKey?: string
    body: unknown
    proto?: string
    httpImpl?: KbHttpImpl
  },
): Promise<KbPortalContextSwitchResult> {
  const auth = await requireKbCustomer(apiBase, opts.cookieHeader, opts.httpImpl)
  if (!auth.ok) return auth.result
  const csrf = (opts.csrfToken || '').trim()
  if (!csrf) {
    return { status: 403, body: { code: 'CSRF_REQUIRED', message: '缺少内存 CSRF 令牌，请刷新后重试' } }
  }
  if (!opts.body || typeof opts.body !== 'object' || Array.isArray(opts.body)) {
    return { status: 400, body: { code: 'BAD_REQUEST', message: '请求体须为 JSON 对象' } }
  }
  const memberId = (opts.body as Record<string, unknown>).member_id
  if (typeof memberId !== 'string' || !isKbUuid(memberId)) {
    return { status: 422, body: { code: 'INVALID_FIELD', message: 'member_id 格式无效', data: null } }
  }
  const res = await kbHttp(opts.httpImpl, {
    url: buildKbUpstreamUrl(apiBase, '/api/v1/portal/context'),
    method: 'POST',
    headers: {
      Accept: 'application/json',
      'Content-Type': 'application/json',
      Cookie: auth.identity.cookie,
      'X-CSRF-Token': csrf,
      'Idempotency-Key': (opts.idempotencyKey || '').trim() || `kbsw-${newKbRequestId()}`,
      'X-Request-ID': newKbRequestId(),
    },
    body: JSON.stringify({ member_id: memberId }),
  })
  const parsed = kbJson(res)
  if (res.status !== 200 || !parsed) {
    return passPortalUpstream(res, parsed, '切换企业未成功，当前仍保持原企业上下文')
  }
  const cookies = allSetCookies(res.headers).filter((c) => /(?:^|;\s*)hope_session=|^hope_session=/.test(c))
  const cleaned = cookies
    .map((c) => rewriteVisitorSetCookie(c, opts.proto || 'http'))
    .filter((c): c is string => Boolean(c))
  let newCsrf = firstHeaderValue(res.headers['x-csrf-token']).trim()
  if (!newCsrf && cleaned.length) {
    const tokenPair = cleaned[0]!.split(';')[0]!
    const csrfRes = await kbHttp(opts.httpImpl, {
      url: buildKbUpstreamUrl(apiBase, '/api/v1/auth/csrf'),
      method: 'GET',
      headers: { Accept: 'application/json', Cookie: tokenPair, 'X-Request-ID': newKbRequestId() },
    })
    const cp = kbJson(csrfRes)
    const cd = (cp?.data || {}) as Record<string, unknown>
    if (csrfRes.status === 200 && typeof cd.csrf === 'string') newCsrf = cd.csrf
  }
  if (!cleaned.length || !newCsrf) {
    return {
      status: 502,
      body: { code: 'UPSTREAM_CONTEXT_INCOMPLETE', message: '企业切换响应缺少新会话凭据，请刷新页面重新确认当前企业' },
    }
  }
  const d = (parsed.data || {}) as Record<string, unknown>
  return {
    status: 200,
    body: {
      code: 'OK',
      data: {
        customer_id: typeof d.customer_id === 'string' ? d.customer_id : null,
        site_id: typeof d.site_id === 'string' ? d.site_id : null,
        csrf: newCsrf,
      },
    },
    setCookie: cleaned[0],
  }
}

export interface KbPortalFileDownloadResult {
  status: number
  headers: Record<string, string>
  buffer?: Buffer
  body?: Record<string, unknown>
}

// API-15-010 受控文件内容代理（当前后端路由未建，真实返回 404；BFF 不伪造文件）
export async function downloadPortalKbFile(
  apiBase: string,
  opts: { cookieHeader?: string; fileId: string; bindingId: string; httpImpl?: KbHttpImpl },
): Promise<KbPortalFileDownloadResult> {
  const auth = await requireKbCustomer(apiBase, opts.cookieHeader, opts.httpImpl)
  if (!auth.ok) {
    return { status: auth.result.status, headers: { 'Content-Type': 'application/json; charset=utf-8', 'Cache-Control': 'no-store' }, body: auth.result.body }
  }
  if (!isKbUuid(opts.fileId) || !isKbUuid(opts.bindingId)) {
    return {
      status: 422,
      headers: { 'Content-Type': 'application/json; charset=utf-8', 'Cache-Control': 'no-store' },
      body: { code: 'INVALID_FIELD', message: '附件绑定标识未就绪，暂不可下载', data: null },
    }
  }
  const res = await kbHttp(opts.httpImpl, {
    url: buildKbUpstreamUrl(apiBase, `/api/v1/portal/files/${encodeURIComponent(opts.fileId)}/content`, { binding_id: opts.bindingId }),
    method: 'GET',
    headers: { Accept: '*/*', Cookie: auth.identity.cookie, 'X-Request-ID': newKbRequestId() },
  })
  if ((res.status === 200 || res.status === 206) && !res.transportError) {
    const headers: Record<string, string> = {
      'Content-Type': firstHeaderValue(res.headers['content-type']) || 'application/octet-stream',
      'X-Content-Type-Options': 'nosniff',
      'Cache-Control': 'no-store, private',
    }
    const cd = firstHeaderValue(res.headers['content-disposition'])
    if (cd) headers['Content-Disposition'] = cd
    return { status: res.status, headers, buffer: res.buffer }
  }
  const parsed = kbJson(res)
  const err = passPortalUpstream(res, parsed, '客户附件下载服务暂未开放')
  return {
    status: err.status,
    headers: { 'Content-Type': 'application/json; charset=utf-8', 'Cache-Control': 'no-store' },
    body: err.body,
  }
}
