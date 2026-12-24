import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import {
  ApiClientError,
  CsrfRequiredError,
  apiRequest,
  configureHttpSession,
  describeApiError,
  idempotencyKeys,
  type SessionBridge,
} from '../http'

function jsonResponse(body: unknown, status = 200, headers: Record<string, string> = {}): Response {
  return new Response(typeof body === 'string' ? body : JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json', ...headers },
  })
}

function okEnvelope(data: unknown) {
  return { request_id: 'req-1', code: 'OK', message: '成功', status: 'success', data }
}

function failEnvelope(code: string, message: string, errors?: unknown[]) {
  return { request_id: 'req-err', code, message, status: 'failed', data: null, errors }
}

describe('公共契约 HTTP 客户端（CSRF / Cookie / If-Match / 幂等 / 错误码）', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    vi.stubGlobal('fetch', fetchMock)
    fetchMock.mockReset()
    idempotencyKeys.reset()
    configureHttpSession(null)
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    configureHttpSession(null)
  })

  it('UI-09-05 API-09-008: 登录请求携带 Cookie 模式、If-Match、幂等键与 X-Site-ID，绝不携带 Authorization Bearer', async () => {
    fetchMock.mockResolvedValue(jsonResponse(okEnvelope({ authenticated: true, csrf_token: 'tok' }), 200, { ETag: '"1"' }))
    const res = await apiRequest('POST', '/api/v1/auth/sessions', {
      body: { realm: 'staff', login: 'admin', password: 'secret' },
      siteId: '01900000-0000-7000-8000-00000000abcd',
      idempotencyScope: 'auth.login',
    })
    expect(res.data).toMatchObject({ authenticated: true })
    const [, init] = fetchMock.mock.calls[0] as [string, RequestInit]
    const headers = init.headers as Record<string, string>
    expect(init.credentials).toBe('same-origin')
    expect(init.cache).toBe('no-store')
    expect(headers.Authorization).toBeUndefined()
    expect(headers['X-CSRF-Token']).toBeUndefined()
    expect(headers['If-Match']).toBe('"1"')
    expect(headers['Idempotency-Key']).toMatch(/^b1-[0-9a-f]{32}$/)
    expect(headers['X-Site-ID']).toBe('01900000-0000-7000-8000-00000000abcd')
    expect(headers['X-Request-ID']).toBeTruthy()
  })

  it('API-09-032 CSRF: 非豁免写请求缺少内存 CSRF 时在本地拦截并回调，不发出网络请求', async () => {
    const onCsrfFailed = vi.fn()
    const bridge: SessionBridge = {
      getCsrfToken: () => null,
      onUnauthorized: vi.fn(),
      onCsrfFailed,
    }
    configureHttpSession(bridge)

    await expect(
      apiRequest('POST', '/api/v1/staff/departments', { body: { code: 'A', name: 'A' }, version: 3 }),
    ).rejects.toBeInstanceOf(CsrfRequiredError)
    expect(fetchMock).not.toHaveBeenCalled()
    expect(onCsrfFailed).toHaveBeenCalledTimes(1)
    expect((onCsrfFailed.mock.calls[0]![0] as ApiClientError).code).toBe('CSRF_REQUIRED_LOCAL')
  })

  it('CSRF 与版本控制: 携带内存 CSRF 的修改请求发送 X-CSRF-Token 和精确 If-Match 版本', async () => {
    configureHttpSession({
      getCsrfToken: () => 'csrf-secret',
      onUnauthorized: vi.fn(),
      onCsrfFailed: vi.fn(),
    })
    fetchMock.mockResolvedValue(jsonResponse(okEnvelope({ id: 'd1', row_version: 8 }), 200, { ETag: '"8"' }))
    const res = await apiRequest<{ row_version: number }>(
      'PATCH',
      '/api/v1/staff/records/org-dept/d1',
      { body: { name: '新名称' }, version: 7 },
    )
    const [, init] = fetchMock.mock.calls[0] as [string, RequestInit]
    const headers = init.headers as Record<string, string>
    expect(headers['X-CSRF-Token']).toBe('csrf-secret')
    expect(headers['If-Match']).toBe('"7"')
    expect(headers.Authorization).toBeUndefined()
    expect(init.body).toBe(JSON.stringify({ name: '新名称' }))
    expect(res.etagVersion).toBe(8)
  })

  it('页面交互规范防重: 网络失败同载荷重试沿用幂等键，修改载荷换新键，成功后新动作使用新键', async () => {
    configureHttpSession({
      getCsrfToken: () => 'csrf-test',
      onUnauthorized: vi.fn(),
      onCsrfFailed: vi.fn(),
    })
    const keysSeen: string[] = []
    fetchMock
      .mockImplementationOnce(async (_url, init) => {
        keysSeen.push((init!.headers as Record<string, string>)['Idempotency-Key']!)
        throw new TypeError('network down')
      })
      .mockImplementationOnce(async (_url, init) => {
        keysSeen.push((init!.headers as Record<string, string>)['Idempotency-Key']!)
        return jsonResponse(okEnvelope({ id: '1' }))
      })
      .mockImplementationOnce(async (_url, init) => {
        keysSeen.push((init!.headers as Record<string, string>)['Idempotency-Key']!)
        return jsonResponse(okEnvelope({ id: '2' }))
      })
      .mockImplementationOnce(async (_url, init) => {
        keysSeen.push((init!.headers as Record<string, string>)['Idempotency-Key']!)
        return jsonResponse(okEnvelope({ id: '3' }))
      })

    await expect(apiRequest('POST', '/api/v1/staff/positions', { body: { code: 'P', name: '岗' }, idempotencyScope: 's1' })).rejects.toMatchObject({
      code: 'NETWORK_ERROR',
      status: 0,
    })
    await apiRequest('POST', '/api/v1/staff/positions', { body: { code: 'P', name: '岗' }, idempotencyScope: 's1' })
    expect(keysSeen[1]).toBe(keysSeen[0])

    await apiRequest('POST', '/api/v1/staff/positions', { body: { code: 'P', name: '岗改' }, idempotencyScope: 's1' })
    expect(keysSeen[2]).not.toBe(keysSeen[1])

    await apiRequest('POST', '/api/v1/staff/positions', { body: { code: 'P', name: '岗改' }, idempotencyScope: 's1' })
    expect(keysSeen[3]).not.toBe(keysSeen[2])
  })

  it('API-09-028 401: 受保护接口 401 触发未授权回调，但登录域 401 不触发全局登出跳转', async () => {
    const onUnauthorized = vi.fn()
    configureHttpSession({
      getCsrfToken: () => 'c',
      onUnauthorized,
      onCsrfFailed: vi.fn(),
    })
    fetchMock.mockResolvedValueOnce(jsonResponse(failEnvelope('UNAUTHENTICATED', '身份或凭证失效'), 401))
    await expect(apiRequest('GET', '/api/v1/auth/me')).rejects.toMatchObject({ status: 401 })
    expect(onUnauthorized).toHaveBeenCalledTimes(1)

    fetchMock.mockResolvedValueOnce(jsonResponse(failEnvelope('09_008_LOGIN_FAILED', '登录未通过'), 401))
    await expect(apiRequest('POST', '/api/v1/auth/sessions', { body: {} })).rejects.toMatchObject({ status: 401 })
    expect(onUnauthorized).toHaveBeenCalledTimes(1)
  })

  it('CSRF_FAILED: 服务端 403 CSRF_FAILED 触发桥接回调', async () => {
    const onCsrfFailed = vi.fn()
    configureHttpSession({
      getCsrfToken: () => 'stale',
      onUnauthorized: vi.fn(),
      onCsrfFailed,
    })
    fetchMock.mockResolvedValueOnce(jsonResponse(failEnvelope('CSRF_FAILED', '缺少或无效的 CSRF 令牌'), 403))
    await expect(apiRequest('POST', '/api/v1/auth/logout', { body: {} })).rejects.toMatchObject({ code: 'CSRF_FAILED' })
    expect(onCsrfFailed).toHaveBeenCalledTimes(1)
  })

  it('API 文档差异兼容: 非 JSON 空响应 404 不崩溃，query 忽略空值参数', async () => {
    fetchMock.mockResolvedValueOnce(new Response('', { status: 404 }))
    await expect(apiRequest('GET', '/api/v1/auth/csrf', { query: { a: '1', b: undefined, c: '', d: null } })).rejects.toMatchObject({
      status: 404,
      code: 'NOT_FOUND',
    })
    const [url] = fetchMock.mock.calls[0] as [string]
    expect(url).toBe('/api/v1/auth/csrf?a=1')
  })

  it('describeApiError: 422 INVALID_FIELD 展示具体字段与明细错误', () => {
    const err = new ApiClientError(422, 'INVALID_FIELD', '业务参数校验失败', 'r1', [
      { field: 'value.days', message: '需在 1..=30', row: 2 },
    ])
    expect(describeApiError(err)).toContain('第 3 行')
    expect(describeApiError(err)).toContain('value.days：需在 1..=30')
  })

  it('describeApiError: CSRF、锁定、最后管理员、412/428、KEY_CONFLICT、403、404、503 与网络异常提示准确', () => {
    expect(describeApiError(new CsrfRequiredError())).toContain('重新口令验证')
    expect(describeApiError(new ApiClientError(403, 'CSRF_FAILED', 'x'))).toContain('CSRF')
    expect(describeApiError(new ApiClientError(429, '09_008_LOGIN_THROTTLED', '尝试过多'))).toContain('锁定保护')
    expect(describeApiError(new ApiClientError(409, '09_027_LAST_ADMIN', '未保留有效管理员'))).toContain('最后管理员保护')
    expect(describeApiError(new ApiClientError(409, '09_053_GUARD', '不影响最后管理员'))).toContain('最后管理员保护')
    expect(describeApiError(new ApiClientError(412, 'STALE_VERSION', '原版本失效'))).toContain('版本')
    expect(describeApiError(new ApiClientError(428, 'VERSION_REQUIRED', '缺少原版本'))).toContain('VERSION_REQUIRED')
    expect(describeApiError(new ApiClientError(409, 'KEY_CONFLICT', '幂等键冲突'))).toContain('KEY_CONFLICT')
    expect(describeApiError(new ApiClientError(409, '09_038_GUARD', '存在子部门'))).toContain('业务冲突')
    expect(describeApiError(new ApiClientError(403, 'FORBIDDEN', '无权限'))).toContain('逐对象鉴权')
    expect(describeApiError(new ApiClientError(404, 'NOT_FOUND', 'not found'))).toContain('不可见')
    expect(describeApiError(new ApiClientError(503, 'UNAVAILABLE', 'db down'))).toContain('稍后重试')
    expect(describeApiError(new Error('raw'))).toContain('网络连接异常')
    expect(describeApiError(new ApiClientError(400, 'BAD_REQUEST', '坏请求'))).toBe('坏请求')
  })
})
