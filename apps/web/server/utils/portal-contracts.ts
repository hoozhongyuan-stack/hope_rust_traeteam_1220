// UI-03-07 我的合同 BFF（Nuxt 服务端）：仅客户成员会话可访问，服务端持有 apiBaseUrl，
// 原样透传后端 /api/v1/portal/contracts* 状态码与裁剪结果（scope 由后端按 ct_disclosure 裁剪）。
import { backendFetch, checkPortalSession, type BackendResult, type FetchLike } from './public-core'
import { isUuid } from '../../shared/utils/contract-portal'

export interface PortalProxyResult {
  status: number
  body: Record<string, unknown>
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
      result: { status: 403, body: { code: 'PORTAL_LOGIN_REQUIRED', message: '仅客户成员会话可访问合同', data: null } },
    }
  }
  return { ok: true, cookie }
}

function passthrough(res: BackendResult, fallbackMessage: string): PortalProxyResult {
  if (res.transportError) {
    return { status: 503, body: { code: 'UPSTREAM_UNAVAILABLE', message: '后端服务暂不可用，请稍后重试', data: null } }
  }
  if (res.status === 200 && res.body) {
    return { status: 200, body: res.body }
  }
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

/** API-03-008 列出获授权合同（keyword/cursor/limit 白名单参数透传）。 */
export async function listPortalContracts(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  query: { keyword?: string; cursor?: string; limit?: string },
  fetchImpl?: FetchLike,
): Promise<PortalProxyResult> {
  const auth = await requireCustomerSession(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result
  const res = await backendFetch(apiBaseUrl, '/api/v1/portal/contracts', {
    query: {
      keyword: query.keyword?.trim() ? query.keyword.trim() : undefined,
      cursor: query.cursor?.trim() ? query.cursor.trim() : undefined,
      limit: cleanLimit(query.limit),
    },
    headers: { Cookie: auth.cookie },
    fetchImpl,
  })
  return passthrough(res, '合同列表加载失败')
}

/** API-03-009 查阅客户合同（按披露 scope 由后端裁剪）。 */
export async function viewPortalContract(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  contractId: string,
  fetchImpl?: FetchLike,
): Promise<PortalProxyResult> {
  const auth = await requireCustomerSession(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result
  if (!isUuid(contractId)) {
    return { status: 404, body: { code: '03_009_HIDDEN', message: '合同不存在或无权查看', data: null } }
  }
  const res = await backendFetch(apiBaseUrl, `/api/v1/portal/contracts/${encodeURIComponent(contractId)}`, {
    headers: { Cookie: auth.cookie },
    fetchImpl,
  })
  return passthrough(res, '合同详情加载失败')
}

/** API-03-010 查询客户签署凭据（file_id/binding_id/revision）。 */
export async function listPortalContractDocuments(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  contractId: string,
  query: { cursor?: string; limit?: string },
  fetchImpl?: FetchLike,
): Promise<PortalProxyResult> {
  const auth = await requireCustomerSession(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result
  if (!isUuid(contractId)) {
    return { status: 404, body: { code: '03_010_DISCLOSURE', message: '附件未开放', data: null } }
  }
  const res = await backendFetch(apiBaseUrl, `/api/v1/portal/contracts/${encodeURIComponent(contractId)}/documents`, {
    query: {
      cursor: query.cursor?.trim() ? query.cursor.trim() : undefined,
      limit: cleanLimit(query.limit),
    },
    headers: { Cookie: auth.cookie },
    fetchImpl,
  })
  return passthrough(res, '签署凭据加载失败')
}
