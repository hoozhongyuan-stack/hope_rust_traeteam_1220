// @vitest-environment node
import { describe, expect, it, vi } from 'vitest'
import { applyPortalInvoiceRequestBff, listPortalInvoicesBff } from '../../server/utils/portal-invoices'

const API = 'http://api.test'
const ID1 = '11111111-1111-4111-8111-111111111111'
const ID3 = '33333333-3333-4333-8333-333333333333'
const LINE1 = '44444444-4444-4444-8444-444444444444'

function jsonResponse(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } })
}

interface CapturedCall {
  url: URL
  method: string
  headers: Record<string, string>
  body: Record<string, unknown> | null
}

function routerFetch(
  routes: Record<string, (url: URL) => Response | Promise<Response>>,
  opts: { customer?: boolean; authenticated?: boolean } = {},
) {
  const calls: CapturedCall[] = []
  const fn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input))
    const headers = (init?.headers || {}) as Record<string, string>
    const body = init?.body ? (JSON.parse(String(init.body)) as Record<string, unknown>) : null
    const method = (init?.method || 'GET').toUpperCase()
    calls.push({ url, method, headers, body })
    if (url.pathname === '/api/v1/auth/me') {
      if (opts.authenticated === false) return jsonResponse(401, { code: 'UNAUTHORIZED', message: '未登录' })
      return jsonResponse(200, {
        code: 'OK',
        data: { realm: opts.customer === false ? 'staff' : 'customer', customer_id: 'c1', site_id: 's1' },
      })
    }
    const handler = routes[`${method} ${url.pathname}`]
    if (handler) return handler(url)
    return jsonResponse(404, { code: 'NOT_FOUND', message: 'no route' })
  })
  return { fn: fn as unknown as typeof fetch, calls }
}

const COOKIE = 'other=1; hope_session=cust-session-token'

describe('UI-06-11 客户中心发票 BFF（API-06-020 读取与 API-06-012 申请）', () => {
  it('列表：无会话 Cookie 401、员工会话 403，且均不访问业务接口', async () => {
    const r1Mock = routerFetch({})
    const r1 = await listPortalInvoicesBff(API, undefined, {}, r1Mock.fn)
    expect(r1.status).toBe(401)
    expect(r1.body.code).toBe('PORTAL_LOGIN_REQUIRED')
    expect(r1Mock.calls).toHaveLength(0)

    const r2Mock = routerFetch({}, { customer: false })
    const r2 = await listPortalInvoicesBff(API, COOKIE, {}, r2Mock.fn)
    expect(r2.status).toBe(403)
    expect(r2.body.code).toBe('PORTAL_FORBIDDEN')
    expect(r2Mock.calls.map((c) => c.url.pathname)).toEqual(['/api/v1/auth/me'])

    const r3Mock = routerFetch({}, { authenticated: false })
    expect((await listPortalInvoicesBff(API, COOKIE, {}, r3Mock.fn)).status).toBe(401)
  })

  it('列表：正常客户会话仅返回 6 个契约字段（BFF 二次白名单剥离后端多余字段）', async () => {
    const { fn, calls } = routerFetch({
      'GET /api/v1/portal/invoices': () =>
        jsonResponse(200, {
          request_id: 'req-020',
          code: 'OK',
          message: '成功',
          data: {
            items: [
              {
                id: ID1,
                invoice_no: 'FP-001',
                gross: '1130.00',
                status: 'valid',
                file_id: ID3,
                binding_id: null,
                net: '1000',
                tax: '130',
                entity_id: ID3,
                customer_id: 'cust-secret',
                buyer_name: '甲公司',
                tax_no: '9133...',
                approval_id: ID3,
              },
            ],
          },
          page: { has_more: true, next_cursor: 'o:10', limit: 10 },
        }),
    })
    const res = await listPortalInvoicesBff(API, COOKIE, { cursor: 'o:0', limit: '10', contract_id: ID3 }, fn)
    expect(res.status).toBe(200)
    const data = res.body.data as { items: Array<Record<string, unknown>> }
    expect(data.items).toHaveLength(1)
    expect(Object.keys(data.items[0])).toEqual(['id', 'invoice_no', 'gross', 'status', 'file_id', 'binding_id'])
    expect(res.body.page).toEqual({ has_more: true, next_cursor: 'o:10', limit: 10 })

    const bizCall = calls.find((c) => c.url.pathname === '/api/v1/portal/invoices')!
    expect(bizCall.url.searchParams.get('limit')).toBe('10')
    expect(bizCall.url.searchParams.get('cursor')).toBe('o:0')
    expect(bizCall.url.searchParams.get('contract_id')).toBe(ID3)
    expect(bizCall.headers.Cookie).toBe('hope_session=cust-session-token')

    // 不传 contract_id 时不附加该参数；跨购方 422 06_020_BUYER 由后端原样透传
    const crossMock = routerFetch({
      'GET /api/v1/portal/invoices': (url) => {
        expect(url.searchParams.get('contract_id')).toBe(ID3)
        expect(url.searchParams.has('cursor')).toBe(false)
        return jsonResponse(422, { code: '06_020_BUYER', message: '非当前购方' })
      },
    })
    const cross = await listPortalInvoicesBff(API, COOKIE, { contract_id: ID3 }, crossMock.fn)
    expect(cross.status).toBe(422)
    expect(cross.body.code).toBe('06_020_BUYER')
    expect(cross.body.data).toBeNull()
  })

  it('列表：后端 400 游标失效与 403/422 原样透传状态码、错误码与文案', async () => {
    const cur = routerFetch({
      'GET /api/v1/portal/invoices': () => jsonResponse(400, { code: '06_020_CURSOR', message: '游标失效' }),
    })
    const rCur = await listPortalInvoicesBff(API, COOKIE, { cursor: 'x'.repeat(600) }, cur.fn)
    expect(rCur.status).toBe(400)
    expect(rCur.body.code).toBe('06_020_CURSOR')
    expect(rCur.body.message).toBe('游标失效')

    const denied = routerFetch({
      'GET /api/v1/portal/invoices': () => jsonResponse(403, { code: 'PORTAL_FORBIDDEN', message: '成员无发票权限' }),
    })
    expect((await listPortalInvoicesBff(API, COOKIE, {}, denied.fn)).status).toBe(403)

    const filter = routerFetch({
      'GET /api/v1/portal/invoices': () => jsonResponse(422, { code: '06_020_FILTER', message: 'limit 需在 1..=100' }),
    })
    const rFilter = await listPortalInvoicesBff(API, COOKIE, { limit: '500' }, filter.fn)
    expect(rFilter.status).toBe(422)
    expect(rFilter.body.code).toBe('06_020_FILTER')

    const broken = routerFetch({
      'GET /api/v1/portal/invoices': () => {
        throw new Error('socket reset')
      },
    })
    const rBroken = await listPortalInvoicesBff(API, COOKIE, {}, broken.fn)
    expect(rBroken.status).toBe(503)
    expect(rBroken.body.code).toBe('UPSTREAM_UNAVAILABLE')
  })

  it('申请：CSRF 与 Idempotency-Key 本地守卫，不发送 If-Match', async () => {
    const noCsrfMock = routerFetch({})
    const r1 = await applyPortalInvoiceRequestBff(API, COOKIE, { body: {}, csrfToken: '', idempotencyKey: 'k1' }, noCsrfMock.fn)
    expect(r1.status).toBe(403)
    expect(r1.body.code).toBe('CSRF_REQUIRED')

    const noKeyMock = routerFetch({})
    const r2 = await applyPortalInvoiceRequestBff(
      API,
      COOKIE,
      { body: {}, csrfToken: 'csrf-1', idempotencyKey: '  ' },
      noKeyMock.fn,
    )
    expect(r2.status).toBe(400)
    expect(r2.body.code).toBe('IDEMPOTENCY_REQUIRED')

    const longKeyMock = routerFetch({})
    const r2b = await applyPortalInvoiceRequestBff(
      API,
      COOKIE,
      { body: {}, csrfToken: 'csrf-1', idempotencyKey: 'x'.repeat(97) },
      longKeyMock.fn,
    )
    expect(r2b.body.code).toBe('IDEMPOTENCY_REQUIRED')

    const badBodyMock = routerFetch({})
    const r3 = await applyPortalInvoiceRequestBff(
      API,
      COOKIE,
      { body: [1, 2], csrfToken: 'csrf-1', idempotencyKey: 'k1' },
      badBodyMock.fn,
    )
    expect(r3.status).toBe(400)
    expect(r3.body.code).toBe('BAD_REQUEST')
  })

  it('申请：仅转发 BillApplyReq 白名单字段并保留 409 06_012_INVOICE_LIMIT 与 422 errors 明细', async () => {
    const { fn, calls } = routerFetch({
      'POST /api/v1/portal/invoice-requests': () =>
        jsonResponse(409, {
          request_id: 'req-012-409',
          code: '06_012_INVOICE_LIMIT',
          message: '开票额度不足',
          errors: [
            { field: 'items.line_id', row: 1, code: '06_012_INVOICE_LIMIT', message: `line_id=${LINE1} available=800.00 requested=1000.00` },
          ],
        }),
    })
    const res = await applyPortalInvoiceRequestBff(
      API,
      COOKIE,
      {
        body: {
          entity_id: ID3,
          buyer_name: '客户有限公司',
          tax_no: '91330100',
          invoice_kind: 'vat_special',
          destination: 'finance@example.com',
          items: [{ line_id: LINE1, amount: '1000.00', tax_rate: '0.13' }],
          staff_override: true,
        },
        csrfToken: 'csrf-real-token',
        idempotencyKey: 'inv-apply-idem-001',
      },
      fn,
    )
    expect(res.status).toBe(409)
    expect(res.body.code).toBe('06_012_INVOICE_LIMIT')
    expect(Array.isArray(res.body.errors)).toBe(true)

    const postCall = calls.find((c) => c.url.pathname === '/api/v1/portal/invoice-requests')!
    expect(postCall.headers['X-CSRF-Token']).toBe('csrf-real-token')
    expect(postCall.headers['Idempotency-Key']).toBe('inv-apply-idem-001')
    expect(postCall.headers['If-Match']).toBeUndefined()
    expect(postCall.body).not.toHaveProperty('staff_override')
    expect(Object.keys(postCall.body!)).toEqual(['entity_id', 'buyer_name', 'tax_no', 'invoice_kind', 'destination', 'items'])

    // 正常成功路径 200
    const okMock = routerFetch({
      'POST /api/v1/portal/invoice-requests': () =>
        jsonResponse(200, { code: 'OK', data: { request_id: 'req-ok-1', reserved: '500.00' } }),
    })
    const okRes = await applyPortalInvoiceRequestBff(
      API,
      COOKIE,
      { body: { entity_id: ID3, buyer_name: 'A', tax_no: 'T', invoice_kind: 'vat_normal', destination: '邮箱', items: [] }, csrfToken: 'c', idempotencyKey: 'k' },
      okMock.fn,
    )
    expect(okRes.status).toBe(200)
    expect(okRes.body.code).toBe('OK')

    // 员工会话申请同样 403 拒绝
    const staffMock = routerFetch({}, { customer: false })
    expect((await applyPortalInvoiceRequestBff(API, COOKIE, { body: {}, csrfToken: 'c', idempotencyKey: 'k' }, staffMock.fn)).status).toBe(403)
  })
})
