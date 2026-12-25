// 客户中心模块 05 工单门户 BFF（Nuxt 服务端）：
// - 先经 checkPortalSession 核验客户会话（realm === 'customer'），非客户/无会话 401/403，零业务调用；
// - 写操作强制 CSRF + Idempotency-Key + If-Match（缺 If-Match 本地 428 不调用后端）；
// - 列表与详情响应经白名单二次投影，内部备注/内部字段即使上游误带也绝不透传给浏览器。
import { backendFetch, checkPortalSession, type BackendResult, type FetchLike } from './public-core'
import {
  isTicketUuid,
  normalizePortalTicketList,
  normalizePortalTicketView,
} from '../../shared/utils/ticket-portal'

export interface TicketPortalProxyResult {
  status: number
  body: Record<string, unknown>
}

export interface TicketPortalWriteHeaders {
  csrfToken?: string
  idempotencyKey?: string
  ifMatch?: string
}

function sessionCookieOnly(cookieHeader?: string): string | undefined {
  const m = (cookieHeader || '').match(/(?:^|;\s*)hope_session=([^;\s]+)/)
  return m && m[1] ? `hope_session=${m[1]}` : undefined
}

async function requireTicketCustomer(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  fetchImpl?: FetchLike,
): Promise<{ ok: true; cookie: string } | { ok: false; result: TicketPortalProxyResult }> {
  const cookie = sessionCookieOnly(cookieHeader)
  if (!cookie) {
    return {
      ok: false,
      result: { status: 401, body: { code: 'PORTAL_LOGIN_REQUIRED', message: '请先登录客户中心', data: null } },
    }
  }
  const session = await checkPortalSession(apiBaseUrl, cookie, fetchImpl)
  const data = (session.body.data || {}) as Record<string, unknown>
  if (session.status !== 200 || data.authenticated !== true || data.realm !== 'customer') {
    return {
      ok: false,
      result: { status: 403, body: { code: 'PORTAL_CUSTOMER_ONLY', message: '仅客户成员会话可访问工单门户，员工账号请使用员工后台', data: null } },
    }
  }
  return { ok: true, cookie }
}

function passTicketResponse(res: BackendResult, fallback: string): TicketPortalProxyResult {
  if (res.transportError) {
    return { status: 503, body: { code: 'UPSTREAM_UNAVAILABLE', message: '工单服务暂不可用，请稍后重试；本次请求未确认写入', data: null } }
  }
  if (res.status === 200 && res.body) return { status: 200, body: res.body }
  const code = typeof res.body?.code === 'string' ? res.body.code : ''
  const message = typeof res.body?.message === 'string' && res.body.message.trim() ? res.body.message : fallback
  const out: Record<string, unknown> = { code, message, data: null }
  if (res.body && typeof res.body.request_id === 'string') out.request_id = res.body.request_id
  return { status: res.status || 502, body: out }
}

function passProjectedList(res: BackendResult, fallback: string): TicketPortalProxyResult {
  if (res.transportError) return passTicketResponse(res, fallback)
  if (res.status === 200 && res.body) {
    const data = (res.body.data || {}) as Record<string, unknown>
    const items = normalizePortalTicketList(data.items)
    const page = (res.body.page || {}) as Record<string, unknown>
    return {
      status: 200,
      body: {
        code: 'OK',
        data: { items },
        page: {
          has_more: page.has_more === true,
          next_cursor: typeof page.next_cursor === 'string' ? page.next_cursor : null,
        },
      },
    }
  }
  return passTicketResponse(res, fallback)
}

function passProjectedView(res: BackendResult, fallback: string): TicketPortalProxyResult {
  if (res.transportError) return passTicketResponse(res, fallback)
  if (res.status === 200 && res.body) {
    return { status: 200, body: { code: 'OK', data: normalizePortalTicketView(res.body.data) } }
  }
  return passTicketResponse(res, fallback)
}

function ticketWriteGuard(
  cookie: string,
  headers: TicketPortalWriteHeaders,
  body: unknown,
  apiId: string,
): { ok: true; forward: Record<string, string> } | { ok: false; result: TicketPortalProxyResult } {
  const csrf = String(headers.csrfToken || '').trim()
  if (!csrf) {
    return { ok: false, result: { status: 403, body: { code: 'CSRF_REQUIRED', message: `缺少内存 CSRF 令牌，无法提交 ${apiId}`, data: null } } }
  }
  const key = String(headers.idempotencyKey || '').trim()
  if (!key || key.length > 96) {
    return { ok: false, result: { status: 400, body: { code: 'IDEMPOTENCY_REQUIRED', message: 'Idempotency-Key 缺失或超过 96 字符', data: null } } }
  }
  const ifMatch = String(headers.ifMatch || '').trim()
  if (!ifMatch) {
    return { ok: false, result: { status: 428, body: { code: 'VERSION_REQUIRED', message: '缺少 If-Match 版本号（对象 row_version），请刷新重取后再提交', data: null } } }
  }
  if (!body || typeof body !== 'object' || Array.isArray(body)) {
    return { ok: false, result: { status: 400, body: { code: 'BAD_REQUEST', message: `${apiId} 请求体须为 JSON 对象`, data: null } } }
  }
  return {
    ok: true,
    forward: {
      Cookie: cookie,
      'X-CSRF-Token': csrf,
      'Idempotency-Key': key,
      'If-Match': ifMatch,
    },
  }
}

function invalidTicketId(status = 404, code = '05_004_TICKET_HIDDEN'): TicketPortalProxyResult {
  return { status, body: { code, message: '工单编号格式不正确或不可见', data: null } }
}

/** 获取客户内存防伪令牌（GET /api/v1/auth/csrf）。 */
export async function getTicketPortalCsrf(
  apiBaseUrl: string,
  cookieHeader?: string,
  fetchImpl?: FetchLike,
): Promise<TicketPortalProxyResult> {
  const auth = await requireTicketCustomer(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result
  const res = await backendFetch(apiBaseUrl, '/api/v1/auth/csrf', { headers: { Cookie: auth.cookie }, fetchImpl })
  return passTicketResponse(res, '获取防伪令牌失败')
}

/** API-05-003 我的工单列表（按当前成员/站点/披露范围过滤）。 */
export async function listTicketPortal(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  query: { cursor?: string; limit?: string; status?: string },
  fetchImpl?: FetchLike,
): Promise<TicketPortalProxyResult> {
  const auth = await requireTicketCustomer(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result
  const q: Record<string, string | undefined> = {}
  if (query.cursor?.trim()) q.cursor = query.cursor.trim()
  if (query.limit?.trim()) q.limit = query.limit.trim()
  // 门户列表状态筛选本地做精确匹配（后端 API-05-003 只接受 cursor/limit，避免未知参数 422）
  const res = await backendFetch(apiBaseUrl, '/api/v1/portal/tickets', {
    query: { cursor: q.cursor, limit: q.limit },
    headers: { Cookie: auth.cookie },
    fetchImpl,
  })
  const out = passProjectedList(res, '工单列表加载失败')
  if (out.status === 200 && query.status?.trim()) {
    const data = out.body.data as { items?: Array<Record<string, unknown>> } | undefined
    const all = data?.items || []
    const filtered = all.filter((x) => String(x.status) === query.status!.trim())
    return { status: 200, body: { ...out.body, data: { items: filtered } } }
  }
  return out
}

/** API-05-004 工单进度查看（严格白名单投影）。 */
export async function viewTicketPortal(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  id: string,
  fetchImpl?: FetchLike,
): Promise<TicketPortalProxyResult> {
  const auth = await requireTicketCustomer(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result
  if (!isTicketUuid(id)) return invalidTicketId(404, '05_004_TICKET_HIDDEN')
  const res = await backendFetch(apiBaseUrl, `/api/v1/portal/tickets/${encodeURIComponent(id)}`, {
    headers: { Cookie: auth.cookie },
    fetchImpl,
  })
  return passProjectedView(res, '工单进度加载失败')
}

/** API-05-001 客户报障提交（创建时后端不校验 If-Match，但 BFF 统一要求 CSRF/幂等键，并显式带 If-Match: "1" 基线）。 */
export async function createTicketPortal(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  body: unknown,
  headers: TicketPortalWriteHeaders,
  fetchImpl?: FetchLike,
): Promise<TicketPortalProxyResult> {
  const auth = await requireTicketCustomer(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result
  const guard = ticketWriteGuard(auth.cookie, { ...headers, ifMatch: headers.ifMatch || '"1"' }, body, 'API-05-001')
  if (!guard.ok) return guard.result
  const res = await backendFetch(apiBaseUrl, '/api/v1/portal/tickets', {
    method: 'POST',
    body,
    headers: guard.forward,
    fetchImpl,
  })
  return passTicketResponse(res, '提交工单失败')
}

async function portalTicketWrite(
  pathSuffix: string,
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  id: string,
  body: unknown,
  headers: TicketPortalWriteHeaders,
  apiId: string,
  fetchImpl?: FetchLike,
): Promise<TicketPortalProxyResult> {
  const auth = await requireTicketCustomer(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result
  if (!isTicketUuid(id)) return invalidTicketId(404, '05_004_TICKET_HIDDEN')
  const guard = ticketWriteGuard(auth.cookie, headers, body, apiId)
  if (!guard.ok) return guard.result
  const res = await backendFetch(apiBaseUrl, `/api/v1/portal/tickets/${encodeURIComponent(id)}${pathSuffix}`, {
    method: 'POST',
    body,
    headers: guard.forward,
    fetchImpl,
  })
  return passTicketResponse(res, '操作未成功，数据未写入')
}

/** API-05-005 补充材料（supplement）或催办（urge）。 */
export function messageTicketPortal(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  id: string,
  body: unknown,
  headers: TicketPortalWriteHeaders,
  fetchImpl?: FetchLike,
): Promise<TicketPortalProxyResult> {
  return portalTicketWrite('/messages', apiBaseUrl, cookieHeader, id, body, headers, 'API-05-005', fetchImpl)
}

/** API-05-011 远程协助范围确认。 */
export function remoteTicketPortal(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  id: string,
  body: unknown,
  headers: TicketPortalWriteHeaders,
  fetchImpl?: FetchLike,
): Promise<TicketPortalProxyResult> {
  return portalTicketWrite('/remote-grants', apiBaseUrl, cookieHeader, id, body, headers, 'API-05-011', fetchImpl)
}

/** API-05-012 额外服务费确认。 */
export function chargeTicketPortal(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  id: string,
  body: unknown,
  headers: TicketPortalWriteHeaders,
  fetchImpl?: FetchLike,
): Promise<TicketPortalProxyResult> {
  return portalTicketWrite('/charge-confirmations', apiBaseUrl, cookieHeader, id, body, headers, 'API-05-012', fetchImpl)
}

/** API-05-014 客户反馈解决结果（确认关闭 / 退回）。 */
export function feedbackTicketPortal(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  id: string,
  body: unknown,
  headers: TicketPortalWriteHeaders,
  fetchImpl?: FetchLike,
): Promise<TicketPortalProxyResult> {
  return portalTicketWrite('/feedback', apiBaseUrl, cookieHeader, id, body, headers, 'API-05-014', fetchImpl)
}

/** API-05-015 申请原问题重开（7 个自然日内，继承进度不重复扣次）。 */
export function reopenTicketPortal(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  id: string,
  body: unknown,
  headers: TicketPortalWriteHeaders,
  fetchImpl?: FetchLike,
): Promise<TicketPortalProxyResult> {
  return portalTicketWrite('/reopen', apiBaseUrl, cookieHeader, id, body, headers, 'API-05-015', fetchImpl)
}

/** API-05-016 服务评价（每轮一次 1～5 星）。 */
export function rateTicketPortal(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  id: string,
  body: unknown,
  headers: TicketPortalWriteHeaders,
  fetchImpl?: FetchLike,
): Promise<TicketPortalProxyResult> {
  return portalTicketWrite('/ratings', apiBaseUrl, cookieHeader, id, body, headers, 'API-05-016', fetchImpl)
}
