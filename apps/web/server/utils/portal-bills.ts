import {
  normalizePortalBillItems,
  parseIfMatchHeader,
  pickBillConfirmBodyFields,
  pickBillDisputeBodyFields,
  pickOldRevisionDetails,
  pickPortalBillDetail,
} from '../../shared/utils/bill-portal'
import { backendFetch, checkPortalSession, isUuid, type FetchLike } from './public-core'

export interface PortalBillBffResult {
  status: number
  body: Record<string, unknown>
  etag?: string
}

function extractSessionCookie(cookieHeader?: string): string | null {
  const m = (cookieHeader || '').match(/(?:^|;\s*)hope_session=([^;]+)/)
  return m && m[1] ? m[1] : null
}

async function requireBillCustomer(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  fetchImpl?: FetchLike,
): Promise<{ ok: true; cookie: string } | { ok: false; result: PortalBillBffResult }> {
  const sessionCookie = extractSessionCookie(cookieHeader)
  if (!sessionCookie) {
    return {
      ok: false,
      result: {
        status: 401,
        body: { code: 'PORTAL_LOGIN_REQUIRED', message: '请先登录客户账号后查看账单', data: null },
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
        body: { code: 'PORTAL_FORBIDDEN', message: '仅客户成员会话可访问客户中心账单接口', data: null },
      },
    }
  }
  return { ok: true, cookie }
}

function passBillError(
  res: { status: number; body: Record<string, unknown> | null; transportError?: boolean },
  fallback: string,
): PortalBillBffResult {
  if (res.transportError) {
    return {
      status: 503,
      body: { code: 'UPSTREAM_UNAVAILABLE', message: '后端服务暂不可用，请稍后重试', data: null, status: 'failed' },
    }
  }
  const b = res.body || {}
  const status = res.status && res.status >= 400 ? res.status : 502
  const code = typeof b.code === 'string' && b.code ? b.code : 'UPSTREAM_ERROR'
  // 仅对 06_018_OLD_REVISION（HTTP 409）白名单透传链定位 details（含 revision/statement_id 别名规范化后透传）；
  // 其他错误码一律剥离上游 details，防止内部诊断或越权字段外泄。
  const oldDetails = code === '06_018_OLD_REVISION' ? pickOldRevisionDetails(b.details) : null
  const safeOldDetails = oldDetails
    ? {
        ...oldDetails,
        revision: oldDetails.latest_revision,
        statement_id: oldDetails.latest_statement_id,
      }
    : null
  return {
    status,
    body: {
      code,
      message: typeof b.message === 'string' && b.message ? b.message : fallback,
      data: null,
      status: 'failed',
      ...(b.request_id ? { request_id: b.request_id } : {}),
      ...(Array.isArray(b.errors) ? { errors: b.errors } : {}),
      ...(safeOldDetails ? { details: safeOldDetails } : {}),
    },
  }
}

function isOkEnvelope(res: { status: number; body: Record<string, unknown> | null }): boolean {
  return res.status === 200 && Boolean(res.body) && res.body?.code === 'OK'
}

function badRequest(code: string, message: string, status = 400): PortalBillBffResult {
  return { status, body: { code, message, data: null, status: 'failed' } }
}

/** 校验写请求公共头（客户会话、CSRF、Idempotency-Key、If-Match），通过后返回完整 Cookie 与裸 row_version。 */
async function requireBillWriteGuards(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  input: { csrfToken?: string; idempotencyKey?: string; ifMatch?: string },
  fetchImpl?: FetchLike,
): Promise<{ ok: true; cookie: string; csrf: string; key: string; rowVersion: string } | { ok: false; result: PortalBillBffResult }> {
  const auth = await requireBillCustomer(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth
  const csrf = String(input.csrfToken || '').trim()
  if (!csrf) return { ok: false, result: badRequest('CSRF_REQUIRED', '缺少防伪令牌 X-CSRF-Token，请刷新后重试', 403) }
  const key = String(input.idempotencyKey || '').trim()
  if (!key || key.length > 96) return { ok: false, result: badRequest('IDEMPOTENCY_REQUIRED', 'Idempotency-Key 缺失或超过 96 字符', 400) }
  const rowVersion = parseIfMatchHeader(input.ifMatch)
  if (!rowVersion) {
    return {
      ok: false,
      result: badRequest('VERSION_REQUIRED', '缺少合法的原版本号 If-Match（目标 row_version 正整数）', 428),
    }
  }
  return { ok: true, cookie: auth.cookie, csrf, key, rowVersion }
}

/** API-06-015 客户中心对账单列表：BFF 二次白名单保留契约 8 字段，错误原样透传。 */
export async function listPortalBillsBff(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  query: { entity_id?: string; starts_on?: string; ends_on?: string; cursor?: string; limit?: string },
  fetchImpl?: FetchLike,
): Promise<PortalBillBffResult> {
  const auth = await requireBillCustomer(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result

  const limitRaw = (query.limit || '').trim() || '20'
  const limitNum = Number(limitRaw)
  const safeLimit = Number.isInteger(limitNum) && limitNum >= 1 && limitNum <= 100 ? limitNum : 20

  const res = await backendFetch(apiBaseUrl, '/api/v1/portal/statements', {
    query: {
      limit: limitRaw,
      ...(query.entity_id?.trim() ? { entity_id: query.entity_id.trim() } : {}),
      ...(query.starts_on?.trim() ? { starts_on: query.starts_on.trim() } : {}),
      ...(query.ends_on?.trim() ? { ends_on: query.ends_on.trim() } : {}),
      ...(query.cursor?.trim() ? { cursor: query.cursor.trim() } : {}),
    },
    headers: { Cookie: auth.cookie, 'Cache-Control': 'no-store' },
    fetchImpl,
  })
  if (!isOkEnvelope(res)) return passBillError(res, '对账单列表读取失败')

  const data = (res.body?.data && typeof res.body.data === 'object' ? res.body.data : {}) as Record<string, unknown>
  const pageRaw = (res.body?.page && typeof res.body.page === 'object' ? res.body.page : {}) as Record<string, unknown>
  return {
    status: 200,
    body: {
      request_id: res.body?.request_id || '',
      code: 'OK',
      message: typeof res.body?.message === 'string' ? res.body.message : '成功',
      status: 'success',
      data: { items: normalizePortalBillItems(data.items) },
      page: {
        has_more: Boolean(pageRaw.has_more),
        next_cursor: typeof pageRaw.next_cursor === 'string' ? pageRaw.next_cursor : null,
        limit: safeLimit,
      },
    },
  }
}

/** API-06-016 客户中心对账单详情：严格 ID 校验防止路径穿越，严格 12 字段拣选。 */
export async function getPortalBillBff(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  id: string,
  fetchImpl?: FetchLike,
): Promise<PortalBillBffResult> {
  const auth = await requireBillCustomer(apiBaseUrl, cookieHeader, fetchImpl)
  if (!auth.ok) return auth.result

  const cleanId = String(id || '').trim()
  if (!isUuid(cleanId)) return badRequest('BAD_REQUEST', '账单 id 须为合法 UUID')

  const res = await backendFetch(apiBaseUrl, `/api/v1/portal/statements/${encodeURIComponent(cleanId)}`, {
    headers: { Cookie: auth.cookie, 'Cache-Control': 'no-store' },
    fetchImpl,
  })
  if (!isOkEnvelope(res)) return passBillError(res, '账单详情读取失败')

  const picked = pickPortalBillDetail(res.body?.data)
  if (!picked) {
    return {
      status: 502,
      body: { code: 'UPSTREAM_SCHEMA_ERROR', message: '账单详情响应不符合契约字段结构，已拒绝展示', data: null },
    }
  }
  return {
    status: 200,
    etag: res.headers.etag,
    body: {
      request_id: res.body?.request_id || '',
      code: 'OK',
      message: typeof res.body?.message === 'string' ? res.body.message : '成功',
      status: 'success',
      data: picked,
    },
  }
}

export interface PortalBillWriteBffInput {
  id: string
  body: unknown
  csrfToken?: string
  idempotencyKey?: string
  ifMatch?: string
}

/** API-06-017 客户提交对账异议：白名单 { line_id, amount, reason }（绝不转发 proof_id），If-Match = row_version。 */
export async function createPortalBillDisputeBff(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  input: PortalBillWriteBffInput,
  fetchImpl?: FetchLike,
): Promise<PortalBillBffResult> {
  const cleanId = String(input.id || '').trim()
  if (!isUuid(cleanId)) return badRequest('BAD_REQUEST', '账单 id 须为合法 UUID')
  const guard = await requireBillWriteGuards(apiBaseUrl, cookieHeader, input, fetchImpl)
  if (!guard.ok) return guard.result

  const cleanBody = pickBillDisputeBodyFields(input.body)
  if (!cleanBody) return badRequest('BAD_REQUEST', '异议请求体须包含字符串类型的 line_id、amount、reason')

  const res = await backendFetch(apiBaseUrl, `/api/v1/portal/statements/${encodeURIComponent(cleanId)}/disputes`, {
    method: 'POST',
    headers: {
      Cookie: guard.cookie,
      'X-CSRF-Token': guard.csrf,
      'Idempotency-Key': guard.key,
      'If-Match': `"${guard.rowVersion}"`,
      'Cache-Control': 'no-store',
    },
    body: cleanBody,
    fetchImpl,
  })
  if (!isOkEnvelope(res)) return passBillError(res, '提交异议失败')
  return { status: 200, etag: res.headers.etag, body: res.body as Record<string, unknown> }
}

/** API-06-018 客户确认对账单：白名单 body 仅 { revision }，If-Match = row_version，错误码原样透传。 */
export async function confirmPortalBillBff(
  apiBaseUrl: string,
  cookieHeader: string | undefined,
  input: PortalBillWriteBffInput,
  fetchImpl?: FetchLike,
): Promise<PortalBillBffResult> {
  const cleanId = String(input.id || '').trim()
  if (!isUuid(cleanId)) return badRequest('BAD_REQUEST', '账单 id 须为合法 UUID')
  const guard = await requireBillWriteGuards(apiBaseUrl, cookieHeader, input, fetchImpl)
  if (!guard.ok) return guard.result

  const cleanBody = pickBillConfirmBodyFields(input.body)
  if (!cleanBody) return badRequest('BAD_REQUEST', '确认请求体须包含正整数 revision')

  const res = await backendFetch(apiBaseUrl, `/api/v1/portal/statements/${encodeURIComponent(cleanId)}/confirm`, {
    method: 'POST',
    headers: {
      Cookie: guard.cookie,
      'X-CSRF-Token': guard.csrf,
      'Idempotency-Key': guard.key,
      'If-Match': `"${guard.rowVersion}"`,
      'Cache-Control': 'no-store',
    },
    body: cleanBody,
    fetchImpl,
  })
  if (!isOkEnvelope(res)) return passBillError(res, '确认账单失败')
  return { status: 200, etag: res.headers.etag, body: res.body as Record<string, unknown> }
}
