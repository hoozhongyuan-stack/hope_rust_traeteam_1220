import { newUuid } from './ids'
import { IdempotencyKeyStore } from './idempotency'

export interface FieldIssue {
  field: string
  message: string
  row?: number | null
  code?: string
}

export class ApiClientError extends Error {
  constructor(
    public readonly status: number,
    public readonly code: string,
    message: string,
    public readonly requestId?: string,
    public readonly issues: FieldIssue[] = [],
    public readonly etag?: string,
    public readonly details?: Record<string, unknown>,
    public readonly retryAfter?: string,
  ) {
    super(message)
    this.name = 'ApiClientError'
  }
}

export class CsrfRequiredError extends ApiClientError {
  constructor() {
    super(
      0,
      'CSRF_REQUIRED_LOCAL',
      '当前 Cookie 会话缺少内存中的防伪令牌，请重新口令验证后再执行写操作。',
    )
    this.name = 'CsrfRequiredError'
  }
}

export interface SessionBridge {
  getCsrfToken: () => string | null
  /** 通过 GET /auth/csrf 从当前有效 Cookie 会话恢复 CSRF；失败返回 null（不在此层弹窗）。force=true 忽略内存旧值强制重取 */
  recoverCsrf?: (force?: boolean) => Promise<string | null>
  onUnauthorized: (error: ApiClientError) => void
  /** 仅在自动恢复失败或重试验证仍失败时回调，用于提示用户口令重验证 */
  onCsrfFailed: (error: ApiClientError) => void
}

let bridge: SessionBridge | null = null

export function configureHttpSession(next: SessionBridge | null): void {
  bridge = next
}

export const CSRF_EXEMPT_PATHS = [
  '/api/v1/auth/sessions',
  '/api/v1/auth/sessions/verify',
  '/api/v1/auth/password/complete',
]

const NO_REDIRECT_401_PATHS = [
  '/api/v1/auth/sessions',
  '/api/v1/auth/sessions/verify',
  '/api/v1/auth/password/complete',
]

export interface ApiRequestOptions {
  body?: unknown
  /** 目标对象当前 row_version；凡后端校验 If-Match 的接口必须传入真实版本 */
  version?: number | string
  query?: Record<string, string | number | boolean | null | undefined>
  siteId?: string | null
  idempotencyScope?: string
  /** 显式指定幂等键（用于同键重放核验/弱网重试）；指定后不由内容哈希重写，成功后也不清除显式键。 */
  idempotencyKey?: string
  headers?: Record<string, string>
  /** 内部标记：CSRF_FAILED 后仅允许自动恢复并重试一次 */
  _csrfRetried?: boolean
}

export const idempotencyKeys = new IdempotencyKeyStore()

function isWriteMethod(method: string): boolean {
  return !['GET', 'HEAD', 'OPTIONS'].includes(method.toUpperCase())
}

function parseIssues(raw: unknown): FieldIssue[] {
  if (!Array.isArray(raw)) return []
  return raw
    .filter((item): item is Record<string, unknown> => Boolean(item) && typeof item === 'object')
    .map((item) => ({
      field: String(item.field ?? ''),
      message: String(item.message ?? ''),
      row: typeof item.row === 'number' ? item.row : null,
      code: item.code ? String(item.code) : undefined,
    }))
}

function parseEtagVersion(header: string | null): number | undefined {
  if (!header) return undefined
  const parsed = Number(header.trim().replace(/^W\//, '').replace(/"/g, ''))
  return Number.isInteger(parsed) && parsed > 0 ? parsed : undefined
}

export function describeApiError(err: unknown): string {
  if (err instanceof CsrfRequiredError || (err instanceof ApiClientError && err.code === 'CSRF_REQUIRED_LOCAL')) {
    return '当前 Cookie 会话的防伪令牌自动恢复未成功（可能已过期或被撤销），请重新口令验证后再执行写操作。'
  }
  if (err instanceof ApiClientError) {
    if (err.code === 'INVALID_FIELD' && err.issues.length > 0) {
      return err.issues
        .map((i) => `${i.row !== null && i.row !== undefined ? `第 ${i.row + 1} 行 ` : ''}${i.field}：${i.message}`)
        .join('；')
    }
    if (err.code === 'CSRF_FAILED') {
      return 'CSRF 防伪校验未通过（自动恢复后仍未通过，会话 Cookie 可能已失效），请重新口令验证后再试。'
    }
    if (err.code === '09_008_LOGIN_THROTTLED' || err.status === 429) {
      return `${err.message || '尝试过多'}。连续口令失败已触发锁定保护，期间已签发会话亦会失效；请稍后再试或联系组织管理员处理。`
    }
    if (
      err.code === '09_027_LAST_ADMIN' ||
      err.code.includes('LAST_ADMIN') ||
      ((err.status === 409 || err.status === 422 || err.status === 403) &&
        (err.message.includes('管理员') || err.code === '09_053_GUARD'))
    ) {
      return `${err.message}。最后管理员保护：系统必须保留至少一名可登录且权限有效的管理员，本次操作已被服务端拒绝。`
    }
    if (err.status === 412 || err.status === 428 || err.code === 'STALE_VERSION' || err.code === 'VERSION_REQUIRED') {
      return `${err.message || '版本校验未通过'}。原版本已失效（${err.code}），请点击「刷新对比最新值」核对后重新提交。`
    }
    if (err.status === 409 || err.code === 'KEY_CONFLICT') {
      if (err.code === 'KEY_CONFLICT') {
        return '幂等键与原请求内容不一致（KEY_CONFLICT）。请勿修改同一幂等键对应的参数；系统已为修改后的内容生成新键，可重新核对提交。'
      }
      return `${err.message}（业务冲突，未写入数据，请核查原单状态或前置条件）`
    }
    if (err.status === 403) {
      return `${err.message || '无权限执行该操作'}（服务端逐对象鉴权拒绝，未泄露越权数据）`
    }
    if (err.status === 404) {
      return '目标不存在或当前账号不可见（可能已被删除、移出数据范围或无查看权限）。'
    }
    if (err.status === 503 || err.status >= 500) {
      return `${err.message || '服务暂不可用'}。请稍后重试；本次请求未确认成功前不要重复新建业务对象。`
    }
    return err.message || `请求失败（${err.code}）`
  }
  return '网络连接异常或服务无响应。请先查询列表核实是否已写入，再决定是否重试。'
}

export async function apiRequest<T = unknown>(
  method: string,
  path: string,
  options: ApiRequestOptions = {},
): Promise<{ data: T; etagVersion?: number; csrfHeader?: string; requestId?: string; page?: { has_more?: boolean; next_cursor?: string | null; total?: number | null } }> {
  const upperMethod = method.toUpperCase()
  const write = isWriteMethod(upperMethod)
  const csrfExempt = CSRF_EXEMPT_PATHS.includes(path)

  let url = path
  if (options.query) {
    const params = new URLSearchParams()
    for (const [k, v] of Object.entries(options.query)) {
      if (v !== undefined && v !== null && v !== '') params.set(k, String(v))
    }
    const qs = params.toString()
    if (qs) url += `?${qs}`
  }

  const headers: Record<string, string> = {
    Accept: 'application/json',
    'X-Request-ID': newUuid(),
    ...options.headers,
  }

  let csrfToken = bridge?.getCsrfToken() ?? null
  if (write) {
    // 所有写请求统一携带幂等键与原版本头；具体后端强制校验的接口传入精确 row_version。
    const scope = options.idempotencyScope || `${upperMethod}:${path}`
    const explicitKey = options.idempotencyKey?.trim()
    headers['Idempotency-Key'] = explicitKey || idempotencyKeys.keyFor(scope, { method: upperMethod, path, body: options.body ?? null })
    headers['If-Match'] = `"${options.version ?? 1}"`
    if (!csrfExempt && !csrfToken && bridge?.recoverCsrf) {
      try {
        csrfToken = await bridge.recoverCsrf()
      } catch {
        csrfToken = null
      }
    }
    if (!csrfExempt && !csrfToken) {
      const missingErr = new CsrfRequiredError()
      bridge?.onCsrfFailed(missingErr)
      throw missingErr
    }
    if (csrfToken) {
      headers['X-CSRF-Token'] = csrfToken
    }
  } else if (csrfToken) {
    headers['X-CSRF-Token'] = csrfToken
  }

  if (options.siteId && options.siteId.trim()) {
    headers['X-Site-ID'] = options.siteId.trim()
  }

  const hasBody = write && options.body !== undefined
  if (hasBody) headers['Content-Type'] = 'application/json'

  let response: Response
  try {
    response = await fetch(url, {
      method: upperMethod,
      headers,
      body: hasBody ? JSON.stringify(options.body) : undefined,
      credentials: 'same-origin',
      cache: 'no-store',
      redirect: 'error',
    })
  } catch (e) {
    if (e instanceof TypeError) {
      throw new ApiClientError(0, 'NETWORK_ERROR', '无法连接服务端，请检查网络或稍后重试')
    }
    throw e
  }

  const etagVersion = parseEtagVersion(response.headers.get('etag'))
  const csrfHeader = response.headers.get('x-csrf-token') || undefined
  const text = await response.text()
  let body: Record<string, unknown> | null = null
  if (text) {
    try {
      body = JSON.parse(text) as Record<string, unknown>
    } catch {
      body = null
    }
  }

  const requestId =
    (body && typeof body.request_id === 'string' && body.request_id) ||
    response.headers.get('x-request-id') ||
    undefined
  const code = body && typeof body.code === 'string' ? body.code : ''
  const succeeded = response.ok && code === 'OK' && body && body.status !== 'failed'

  if (!succeeded) {
    const err = new ApiClientError(
      response.status,
      code || (response.status === 404 ? 'NOT_FOUND' : 'HTTP_ERROR'),
      (body && typeof body.message === 'string' && body.message) || `请求未成功（HTTP ${response.status}）`,
      requestId,
      parseIssues(body?.errors),
      etagVersion !== undefined ? `"${etagVersion}"` : response.headers.get('etag') || undefined,
      body && body.details && typeof body.details === 'object' && !Array.isArray(body.details) ? (body.details as Record<string, unknown>) : undefined,
      response.headers.get('retry-after') || undefined,
    )
    if (response.status === 403 && err.code === 'CSRF_FAILED' && write && !csrfExempt && !options._csrfRetried && bridge?.recoverCsrf) {
      // 中间件在进入业务前拦截 CSRF_FAILED，可安全地重新获取新会话 CSRF 并用同一幂等键重试一次。
      let freshToken: string | null = null
      try {
        freshToken = await bridge.recoverCsrf(true)
      } catch {
        freshToken = null
      }
      if (freshToken) {
        return apiRequest<T>(upperMethod, path, { ...options, _csrfRetried: true })
      }
    }
    // 12_0xx_SESSION（如 12_032_SESSION）表示 AI 会话对象归属/权限/上下文快照失效，并非员工登录凭证失效；
    // 此类 401 交由页面按 describeAiError 清空会话视图并提示，不触发全局登出跳转 /login。
    const isAiSessionObject401 = /^12_\d{3}_SESSION$/.test(err.code)
    if (response.status === 401 && !NO_REDIRECT_401_PATHS.includes(path) && !isAiSessionObject401) {
      bridge?.onUnauthorized(err)
    }
    if (response.status === 403 && err.code === 'CSRF_FAILED') {
      bridge?.onCsrfFailed(err)
    }
    throw err
  }

  if (write && options.idempotencyScope && !options.idempotencyKey?.trim()) {
    idempotencyKeys.reset(options.idempotencyScope)
  }

  const pageRaw = body?.page
  const page =
    pageRaw && typeof pageRaw === 'object'
      ? {
          has_more: Boolean((pageRaw as Record<string, unknown>).has_more),
          next_cursor: typeof (pageRaw as Record<string, unknown>).next_cursor === 'string' ? ((pageRaw as Record<string, unknown>).next_cursor as string) : null,
          // API-11-073 我的收藏返回过滤后可见总数 page.total；仅在服务端下发数字时条件附带，保持无 total 接口返回形状不变
          ...(typeof (pageRaw as Record<string, unknown>).total === 'number'
            ? { total: (pageRaw as Record<string, unknown>).total as number }
            : {}),
        }
      : undefined

  return {
    data: body!.data as T,
    etagVersion,
    csrfHeader,
    requestId,
    page,
  }
}
