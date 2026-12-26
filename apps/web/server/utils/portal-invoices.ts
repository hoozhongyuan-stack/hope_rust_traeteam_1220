import {
  pickBillApplyBodyFields,
  portalInvoicePageMeta,
  normalizePortalInvoiceItems,
} from '../../shared/utils/invoice-portal'
import { backendFetch, checkPortalSession, type FetchLike } from './public-core'

export interface PortalInvoiceBffResult {
  status: number
  body: Record<string, unknown>
}

function extractSessionCookie(cookieHeader?: string): string | null {
  const m = (cookieHeader || '').match(/(?:^|;\s*)hope_session=([^;]+)/)
  return m && m[1] ? m[1] : null
}

async function requireInvoiceCustomer(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  fetchImpl?: FetchLike,
): Promise<{ ok: true; cookie: string } | { ok: false; result: PortalInvoiceBffResult }> {
  const sessionCookie = extractSessionCookie(cookieHeader)
  if (!sessionCookie) {
    return {
      ok: false,
      result: {
        status: 401,
        body: { code: 'PORTAL_LOGIN_REQUIRED', message: '请先登录客户账号后查看发票', data: null },
      },
    }
  }
  const cookie = `hope_session=${sessionCookie}`
  const session = await checkPortalSession(apiBaseUrl, cookie, fetchImpl)
  const d = (session.body.data || {}) as Record<string, unknown>
  if (d.authenticated !== true) {
    return {
      ok: false,
      result: {
        status: 401,
        body: { code: 'PORTAL_LOGIN_REQUIRED', message: '登录会话已失效，请重新登录客户中心', data: null },
      },
    }
  }
  if (d.realm !== 'customer') {
    return {
      ok: false,
      result: {
        status: 403,
        body: { code: 'PORTAL_FORBIDDEN', message: '仅客户成员会话可访问客户中心发票接口', data: null },
      },
    }
  }
  return { ok: true, cookie }
}

function passError(res: { status: number; body: Record<string, unknown> | null; transportError?: boolean }, fallback: string): PortalInvoiceBffResult {
  if (res.transportError) {
    return { status: 503, body: { code: 'UPSTREAM_UNAVAILABLE', message: '后端服务暂不可用，请稍后重试', data: null } }
  }
  const b = res.body || {}
  return {
    status: res.status || 502,
    body: {
      code: typeof b.code === 'string' ? b.code : 'UPSTREAM_ERROR',
      message: typeof b.message === 'string' && b.message ? b.message : fallback,
      data: null,
      ...(Array.isArray(b.errors) ? { errors: b.errors } : {}),
      ...(b.request_id ? { request_id: b.request_id } : {}),
    },
  }
}

/** UI-06-11 已交付票据：服务端 BFF 二次白名单拣选（仅 6 个契约字段），并透传真实分页与错误码。 */
export async function listPortalInvoicesBff(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  query: { cursor?: string; limit?: string; contract_id?: string },
  fetchImpl?: FetchLike,
): Promise<PortalInvoiceBffResult> {
  const auth = await requireInvoiceCustomer(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result

  const limit = query.limit?.trim() || '20'
  const res = await backendFetch(apiBaseUrl, '/api/v1/portal/invoices', {
    query: {
      limit,
      ...(query.cursor?.trim() ? { cursor: query.cursor.trim() } : {}),
      ...(query.contract_id?.trim() ? { contract_id: query.contract_id.trim() } : {}),
    },
    headers: { Cookie: auth.cookie, 'Cache-Control': 'no-store' },
    fetchImpl,
  })
  if (res.transportError || res.status !== 200 || !res.body || res.body.code !== 'OK') {
    return passError(res, '发票列表读取失败')
  }
  const data = (res.body.data && typeof res.body.data === 'object' ? res.body.data : {}) as Record<string, unknown>
  const items = normalizePortalInvoiceItems(data.items)
  const meta = portalInvoicePageMeta({ page: res.body.page })
  const limitNum = Number(limit)
  const page = {
    has_more: meta.hasMore,
    next_cursor: meta.nextCursor,
    limit: Number.isFinite(limitNum) && limitNum > 0 ? limitNum : 20,
  }
  return {
    status: 200,
    body: {
      request_id: res.body.request_id || '',
      code: 'OK',
      message: typeof res.body.message === 'string' ? res.body.message : '成功',
      status: 'success',
      data: { items },
      page,
    },
  }
}

export interface PortalInvoiceWriteInput {
  body: unknown
  csrfToken?: string
  idempotencyKey?: string
}

/** UI-06-11 申请开票：客户会话 + 内存 CSRF + 幂等键，白名单字段转发 API-06-012。 */
export async function applyPortalInvoiceRequestBff(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  input: PortalInvoiceWriteInput,
  fetchImpl?: FetchLike,
): Promise<PortalInvoiceBffResult> {
  const auth = await requireInvoiceCustomer(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result

  const csrf = String(input.csrfToken || '').trim()
  if (!csrf) {
    return { status: 403, body: { code: 'CSRF_REQUIRED', message: '缺少内存 CSRF 令牌，无法提交申请', data: null } }
  }
  const key = String(input.idempotencyKey || '').trim()
  if (!key || key.length > 96) {
    return { status: 400, body: { code: 'IDEMPOTENCY_REQUIRED', message: 'Idempotency-Key 缺失或超过 96 字符', data: null } }
  }
  const cleanBody = pickBillApplyBodyFields(input.body)
  if (!cleanBody || !input.body || typeof input.body !== 'object' || Array.isArray(input.body)) {
    return { status: 400, body: { code: 'BAD_REQUEST', message: '申请开票请求体须为 JSON 对象', data: null } }
  }

  const res = await backendFetch(apiBaseUrl, '/api/v1/portal/invoice-requests', {
    method: 'POST',
    headers: {
      Cookie: auth.cookie,
      'X-CSRF-Token': csrf,
      'Idempotency-Key': key,
      'Cache-Control': 'no-store',
    },
    body: cleanBody,
    fetchImpl,
  })
  if (res.transportError) return passError(res, '申请开票提交失败')
  if ((res.status === 200 || res.status === 201 || res.status === 202) && res.body && res.body.code === 'OK') {
    return { status: res.status === 200 ? 200 : 200, body: res.body }
  }
  return passError(res, '申请开票提交失败')
}
