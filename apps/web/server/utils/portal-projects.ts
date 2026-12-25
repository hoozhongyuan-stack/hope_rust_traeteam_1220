// UI-04-09/10/11 客户中心项目交付 BFF（Nuxt 服务端）：仅客户成员会话可访问，
// 服务端持有 apiBaseUrl，原样透传后端 /api/v1/portal/projects*、acceptances*、project-changes* 的状态码与裁剪结果；
// 写操作透传内存 CSRF、If-Match 与 Idempotency-Key（缺任一按契约拒绝，不代填版本）。
import { backendFetch, checkPortalSession, type BackendResult, type FetchLike } from './public-core'
import { isUuid } from '../../shared/utils/project-portal'

export interface PortalProxyResult {
  status: number
  body: Record<string, unknown>
}

export interface PortalWriteHeaders {
  csrfToken?: string
  idempotencyKey?: string
  ifMatch?: string
}

function extractSessionCookie(cookieHeader?: string): string | undefined {
  const m = (cookieHeader || '').match(/(?:^|;\s*)hope_session=([^;\s]+)/)
  return m && m[1] ? `hope_session=${m[1]}` : undefined
}

async function requireCustomerSession(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  fetchImpl?: FetchLike,
): Promise<{ ok: true; cookie: string } | { ok: false; result: PortalProxyResult }> {
  const cookie = extractSessionCookie(cookieHeader)
  if (!cookie) {
    return {
      ok: false,
      result: { status: 401, body: { code: 'PORTAL_LOGIN_REQUIRED', message: '请先登录客户账号', data: null } },
    }
  }
  const session = await checkPortalSession(apiBaseUrl, cookie, fetchImpl)
  const data = (session.body.data || {}) as Record<string, unknown>
  if (data.authenticated !== true || data.realm !== 'customer') {
    return {
      ok: false,
      result: { status: 403, body: { code: 'PORTAL_LOGIN_REQUIRED', message: '仅客户成员会话可访问项目交付', data: null } },
    }
  }
  return { ok: true, cookie }
}

function passthrough(res: BackendResult, fallbackMessage: string): PortalProxyResult {
  if (res.transportError) {
    return { status: 503, body: { code: 'UPSTREAM_UNAVAILABLE', message: '后端服务暂不可用，请稍后重试', data: null } }
  }
  if (res.status === 200 && res.body) return { status: 200, body: res.body }
  const code = typeof res.body?.code === 'string' ? res.body.code : ''
  const message = typeof res.body?.message === 'string' && res.body.message.trim() ? res.body.message : fallbackMessage
  return { status: res.status || 502, body: { code, message, data: null } }
}

function cleanLimit(raw?: string): string | undefined {
  if (!raw || !raw.trim()) return undefined
  const n = Number(raw.trim())
  if (!Number.isInteger(n)) return raw.trim()
  return String(n)
}

function writeGuard(
  auth: { cookie: string },
  headers: PortalWriteHeaders,
  body: unknown,
  roundCode: string,
):
  | { ok: true; forward: Record<string, string> }
  | { ok: false; result: PortalProxyResult } {
  const csrf = String(headers.csrfToken || '').trim()
  if (!csrf) {
    return { ok: false, result: { status: 403, body: { code: 'CSRF_REQUIRED_LOCAL', message: '缺少内存防伪令牌（CSRF），请刷新页面或重新登录后再提交', data: null } } }
  }
  const ifMatch = String(headers.ifMatch || '').trim()
  if (!ifMatch) {
    return { ok: false, result: { status: 428, body: { code: 'VERSION_REQUIRED', message: '缺少 If-Match 版本号，请刷新重取最新版本后再提交', data: null } } }
  }
  const key = String(headers.idempotencyKey || '').trim()
  if (!key || key.length > 96) {
    return { ok: false, result: { status: 400, body: { code: 'IDEMPOTENCY_REQUIRED', message: '缺少或超长（>96）的幂等键 Idempotency-Key', data: null } } }
  }
  if (!body || typeof body !== 'object' || Array.isArray(body)) {
    return { ok: false, result: { status: 400, body: { code: 'BAD_REQUEST', message: `${roundCode} 请求体须为 JSON 对象`, data: null } } }
  }
  return {
    ok: true,
    forward: {
      Cookie: auth.cookie,
      'X-CSRF-Token': csrf,
      'Idempotency-Key': key,
      'If-Match': ifMatch,
    },
  }
}

/** API-04-012 查询对客项目（仅返回授权项目，屏蔽内部风险与工时）。 */
export async function listPortalProjects(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  query: { cursor?: string; limit?: string },
  fetchImpl?: FetchLike,
): Promise<PortalProxyResult> {
  const auth = await requireCustomerSession(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result
  const res = await backendFetch(apiBaseUrl, '/api/v1/portal/projects', {
    query: {
      cursor: query.cursor?.trim() ? query.cursor.trim() : undefined,
      limit: cleanLimit(query.limit),
    },
    headers: { Cookie: auth.cookie },
    fetchImpl,
  })
  return passthrough(res, '项目列表加载失败')
}

/** API-04-013 查阅项目进展（按披露 scope 过滤公开资料）。 */
export async function viewPortalProject(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  projectId: string,
  fetchImpl?: FetchLike,
): Promise<PortalProxyResult> {
  const auth = await requireCustomerSession(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result
  if (!isUuid(projectId)) {
    return { status: 422, body: { code: '04_013_PROJECT', message: '项目不可查', data: null } }
  }
  const res = await backendFetch(apiBaseUrl, `/api/v1/portal/projects/${encodeURIComponent(projectId)}`, {
    headers: { Cookie: auth.cookie },
    fetchImpl,
  })
  return passthrough(res, '项目进展加载失败')
}

/** API-04-017 读取待验收版本（返回 round_no/items/conclusion/row_version）。 */
export async function viewPortalAcceptance(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  acceptanceId: string,
  fetchImpl?: FetchLike,
): Promise<PortalProxyResult> {
  const auth = await requireCustomerSession(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result
  if (!isUuid(acceptanceId)) {
    return { status: 422, body: { code: '04_017_ROUND', message: '轮次不可见', data: null } }
  }
  const res = await backendFetch(apiBaseUrl, `/api/v1/portal/acceptances/${encodeURIComponent(acceptanceId)}`, {
    headers: { Cookie: auth.cookie },
    fetchImpl,
  })
  return passthrough(res, '验收轮次加载失败')
}

/** API-04-014 提交客户验收意见（透传 If-Match / Idempotency-Key / X-CSRF-Token）。 */
export async function decidePortalAcceptance(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  acceptanceId: string,
  body: unknown,
  headers: PortalWriteHeaders,
  fetchImpl?: FetchLike,
): Promise<PortalProxyResult> {
  const auth = await requireCustomerSession(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result
  if (!isUuid(acceptanceId)) {
    return { status: 422, body: { code: '04_014_ROUND', message: '验收轮次失效', data: null } }
  }
  const guard = writeGuard(auth, headers, body, 'API-04-014')
  if (!guard.ok) return guard.result
  const res = await backendFetch(apiBaseUrl, `/api/v1/portal/acceptances/${encodeURIComponent(acceptanceId)}/decide`, {
    method: 'POST',
    body,
    headers: guard.forward,
    fetchImpl,
  })
  return passthrough(res, '验收意见提交失败')
}

/** API-04-018 读取客户变更版本（仅对客摘要与价差）。 */
export async function viewPortalChange(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  changeId: string,
  fetchImpl?: FetchLike,
): Promise<PortalProxyResult> {
  const auth = await requireCustomerSession(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result
  if (!isUuid(changeId)) {
    return { status: 409, body: { code: '04_018_DISCLOSURE', message: '未开放', data: null } }
  }
  const res = await backendFetch(apiBaseUrl, `/api/v1/portal/project-changes/${encodeURIComponent(changeId)}`, {
    headers: { Cookie: auth.cookie },
    fetchImpl,
  })
  return passthrough(res, '变更信息加载失败')
}

/** API-04-016 客户确认/退回项目变更（透传 If-Match / Idempotency-Key / X-CSRF-Token）。 */
export async function decidePortalChange(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  changeId: string,
  body: unknown,
  headers: PortalWriteHeaders,
  fetchImpl?: FetchLike,
): Promise<PortalProxyResult> {
  const auth = await requireCustomerSession(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result
  if (!isUuid(changeId)) {
    return { status: 422, body: { code: '04_016_SCOPE', message: '不在确认范围', data: null } }
  }
  const guard = writeGuard(auth, headers, body, 'API-04-016')
  if (!guard.ok) return guard.result
  const res = await backendFetch(apiBaseUrl, `/api/v1/portal/project-changes/${encodeURIComponent(changeId)}/decision`, {
    method: 'POST',
    body,
    headers: guard.forward,
    fetchImpl,
  })
  return passthrough(res, '变更决定提交失败')
}

/** 获取当前客户会话内存防伪令牌（GET /api/v1/auth/csrf 透传，no-store 由路由层负责）。 */
export async function getPortalCsrf(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  fetchImpl?: FetchLike,
): Promise<PortalProxyResult> {
  const auth = await requireCustomerSession(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result
  const res = await backendFetch(apiBaseUrl, '/api/v1/auth/csrf', {
    headers: { Cookie: auth.cookie },
    fetchImpl,
  })
  return passthrough(res, '防伪令牌获取失败')
}
