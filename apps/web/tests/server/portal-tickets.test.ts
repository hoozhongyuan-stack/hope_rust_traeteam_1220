// @vitest-environment node
import { describe, expect, it, vi } from 'vitest'
import {
  chargeTicketPortal,
  createTicketPortal,
  feedbackTicketPortal,
  getTicketPortalCsrf,
  listTicketPortal,
  messageTicketPortal,
  rateTicketPortal,
  reopenTicketPortal,
  remoteTicketPortal,
  viewTicketPortal,
} from '../../server/utils/portal-tickets'

const API = 'http://api.test'
const T1 = '11111111-1111-4111-8111-111111111111'
const T2 = '22222222-2222-4222-8222-222222222222'

function jsonResponse(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } })
}

interface Call {
  url: URL
  method: string
  headers: Record<string, string>
  body?: string
}

function routerFetch(
  routes: Record<string, (url: URL, headers: Record<string, string>, body?: string) => Response | Promise<Response>>,
  opts: { customer?: boolean; authenticated?: boolean; transportError?: boolean } = {},
) {
  const calls: Call[] = []
  const fn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input))
    const headers: Record<string, string> = {}
    for (const [k, v] of Object.entries((init?.headers || {}) as Record<string, string>)) headers[k.toLowerCase()] = v
    const method = String(init?.method || 'GET').toUpperCase()
    calls.push({ url, method, headers, body: typeof init?.body === 'string' ? init.body : undefined })
    if (opts.transportError) throw new Error('connect refused')
    if (url.pathname === '/api/v1/auth/me') {
      if (opts.authenticated === false) return jsonResponse(401, { code: 'UNAUTHORIZED', message: '未登录' })
      return jsonResponse(200, {
        code: 'OK',
        data: { realm: opts.customer === false ? 'staff' : 'customer', customer_id: 'c1', site_id: 's1' },
      })
    }
    const handler = routes[`${method} ${url.pathname}`]
    if (handler) return handler(url, headers, typeof init?.body === 'string' ? init.body : undefined)
    return jsonResponse(404, { code: 'NOT_FOUND', message: 'no route' })
  })
  return { fn: fn as unknown as typeof fetch, calls }
}

const HEADERS = { csrfToken: 'csrf-tok', idempotencyKey: 'idem-key-1', ifMatch: '"4"' }

describe('客户中心工单 BFF：会话域隔离、白名单防内部备注泄露、写头强制与透传', () => {
  it('无 Cookie 401、员工会话 403、未认证会话 403：均不调用后端业务接口', async () => {
    const noCookie = routerFetch({})
    expect((await listTicketPortal(API, undefined, {}, noCookie.fn)).status).toBe(401)
    expect(noCookie.calls).toHaveLength(0)

    const staff = routerFetch({}, { customer: false })
    expect((await viewTicketPortal(API, 'hope_session=stf', T1, staff.fn)).status).toBe(403)
    expect(staff.calls.map((c) => c.url.pathname)).toEqual(['/api/v1/auth/me'])

    const unauth = routerFetch({}, { authenticated: false })
    expect((await createTicketPortal(API, 'hope_session=x', {}, HEADERS, unauth.fn)).status).toBe(403)
  })

  it('API-05-003 列表：不向后端传未白名单的 status 参数；BFF 二次白名单剥离内部字段', async () => {
    const mock = routerFetch({
      'GET /api/v1/portal/tickets': (url) => {
        expect(url.searchParams.get('status')).toBeNull()
        expect(url.searchParams.get('limit')).toBe('10')
        expect(url.searchParams.get('cursor')).toBe('cur1')
        return jsonResponse(200, {
          code: 'OK',
          data: {
            items: [
              { id: T1, ticket_no: 'A1', title: '公开工单', submitted_at: '2026-12-25T01:00:00Z', status: 'working', visibility: 'internal', internal_notes: '机密' },
              { id: T2, ticket_no: 'A2', title: '另一单', submitted_at: '2026-12-25T01:10:00Z', status: 'closed', cost: 500 },
            ],
          },
          page: { has_more: true, next_cursor: 'next-cur', internal_page_info: 'secret' },
        })
      },
    })
    const r = await listTicketPortal(API, 'foo=bar; hope_session=cust-tok; other=1', { cursor: 'cur1', limit: '10', status: 'closed' }, mock.fn)
    expect(r.status).toBe(200)
    const items = (r.body.data as { items: Array<Record<string, unknown>> }).items
    expect(items).toHaveLength(1)
    expect(items[0].ticket_no).toBe('A2')
    expect(JSON.stringify(r.body)).not.toContain('机密')
    expect(JSON.stringify(r.body)).not.toContain('internal_page_info')
    const bizCall = mock.calls.find((c) => c.url.pathname !== '/api/v1/auth/me')!
    expect(bizCall.headers.cookie).toBe('hope_session=cust-tok')
    expect(bizCall.headers['x-forwarded-for']).toBeUndefined()
  })

  it('API-05-004 详情：非 UUID 直接 404 不调业务；正常返回仅含公开白名单字段；错误透传 request_id', async () => {
    const mock = routerFetch({
      [`GET /api/v1/portal/tickets/${T1}`]: () =>
        jsonResponse(200, {
          code: 'OK',
          data: {
            ticket_no: 'A1',
            status: 'verify',
            feedback_at: '2026-12-25T02:00:00Z',
            solution_id: T2,
            solution: '已对客方案',
            row_version: 7,
            internal_note: '绝不能泄露的内部备注文本',
            messages: [{ sent_at: '2026-12-25T01:30:00Z', body: '公开回复', file_ids: [T2], visibility: 'public', author_id: 'emp-secret' }],
            internal_cost: 999,
          },
        }),
    })
    const r = await viewTicketPortal(API, 'hope_session=cust', T1, mock.fn)
    expect(r.status).toBe(200)
    expect(JSON.stringify(r.body)).not.toContain('绝不能泄露的内部备注文本')
    expect(JSON.stringify(r.body)).not.toContain('author_id')
    expect(JSON.stringify(r.body)).not.toContain('internal_cost')
    expect((r.body.data as Record<string, unknown>).row_version).toBe(7)

    const badId = await viewTicketPortal(API, 'hope_session=cust', 'not-uuid', mock.fn)
    expect(badId.status).toBe(404)
    expect(mock.calls.filter((c) => c.url.pathname.startsWith('/api/v1/portal/tickets'))).toHaveLength(1)

    const errMock = routerFetch({
      [`GET /api/v1/portal/tickets/${T2}`]: () => jsonResponse(409, { code: '05_004_TICKET_HIDDEN', message: '不在披露范围', request_id: 'req-123', trace: 'x' }),
    })
    const er = await viewTicketPortal(API, 'hope_session=cust', T2, errMock.fn)
    expect(er.status).toBe(409)
    expect(er.body.code).toBe('05_004_TICKET_HIDDEN')
    expect(er.body.request_id).toBe('req-123')
    expect(er.body.trace).toBeUndefined()
  })

  it('写守卫：缺 CSRF 403、缺/超长幂等键 400、缺 If-Match 428、非对象体 400，均不触达后端业务', async () => {
    const mock = routerFetch({})
    for (const fn of [
      (h: Record<string, string>) => messageTicketPortal(API, 'hope_session=c', T1, {}, h, mock.fn),
      (h: Record<string, string>) => remoteTicketPortal(API, 'hope_session=c', T1, {}, h, mock.fn),
      (h: Record<string, string>) => chargeTicketPortal(API, 'hope_session=c', T1, {}, h, mock.fn),
      (h: Record<string, string>) => feedbackTicketPortal(API, 'hope_session=c', T1, {}, h, mock.fn),
      (h: Record<string, string>) => reopenTicketPortal(API, 'hope_session=c', T1, {}, h, mock.fn),
      (h: Record<string, string>) => rateTicketPortal(API, 'hope_session=c', T1, {}, h, mock.fn),
    ]) {
      expect((await fn({ ...HEADERS, csrfToken: '' })).status).toBe(403)
      expect((await fn({ ...HEADERS, idempotencyKey: '' })).status).toBe(400)
      expect((await fn({ ...HEADERS, idempotencyKey: 'x'.repeat(97) })).status).toBe(400)
      expect((await fn({ ...HEADERS, ifMatch: '' })).status).toBe(428)
    }
    expect((await messageTicketPortal(API, 'hope_session=c', 'bad-id', {}, HEADERS, mock.fn)).status).toBe(404)
    expect((await messageTicketPortal(API, 'hope_session=c', T1, 'not-object', HEADERS, mock.fn)).status).toBe(400)
    expect(mock.calls.filter((c) => c.url.pathname !== '/api/v1/auth/me')).toHaveLength(0)
  })

  it('所有门户写接口携带精确 If-Match 与幂等/CSRF 头转发到对应后端路径；创建接口补 If-Match "1" 基线', async () => {
    const routes: Record<string, (url: URL, headers: Record<string, string>, body?: string) => Response> = {}
    const expectedPaths = [
      `POST /api/v1/portal/tickets/${T1}/messages`,
      `POST /api/v1/portal/tickets/${T1}/remote-grants`,
      `POST /api/v1/portal/tickets/${T1}/charge-confirmations`,
      `POST /api/v1/portal/tickets/${T1}/feedback`,
      `POST /api/v1/portal/tickets/${T1}/reopen`,
      `POST /api/v1/portal/tickets/${T1}/ratings`,
    ]
    for (const key of expectedPaths) {
      routes[key] = (_url, headers, body) => {
        expect(headers['x-csrf-token']).toBe('csrf-tok')
        expect(headers['idempotency-key']).toBe('idem-key-1')
        expect(headers['if-match']).toBe('"4"')
        expect(headers.cookie).toBe('hope_session=cust')
        expect(body).toBeTruthy()
        return jsonResponse(200, { code: 'OK', data: { written: true, path: key } })
      }
    }
    routes['POST /api/v1/portal/tickets'] = (_url, headers) => {
      expect(headers['if-match']).toBe('"1"')
      expect(headers['idempotency-key']).toBe('create-key-2')
      return jsonResponse(200, { code: 'OK', data: { id: T2, ticket_no: 'NEW-1' } })
    }
    const mock = routerFetch(routes)
    expect((await messageTicketPortal(API, 'hope_session=cust', T1, { kind: 'supplement', body: 'x' }, HEADERS, mock.fn)).status).toBe(200)
    expect((await remoteTicketPortal(API, 'hope_session=cust', T1, { scope: ['a'] }, HEADERS, mock.fn)).status).toBe(200)
    expect((await chargeTicketPortal(API, 'hope_session=cust', T1, { charge_id: T2, amount: '10' }, HEADERS, mock.fn)).status).toBe(200)
    expect((await feedbackTicketPortal(API, 'hope_session=cust', T1, { solution_id: T2, resolved: true }, HEADERS, mock.fn)).status).toBe(200)
    expect((await reopenTicketPortal(API, 'hope_session=cust', T1, { solution_id: T2, reason: 'r' }, HEADERS, mock.fn)).status).toBe(200)
    expect((await rateTicketPortal(API, 'hope_session=cust', T1, { solution_id: T2, overall: 5 }, HEADERS, mock.fn)).status).toBe(200)
    const c = await createTicketPortal(API, 'hope_session=cust', { title: 't' }, { ...HEADERS, ifMatch: '', idempotencyKey: 'create-key-2' }, mock.fn)
    expect(c.status).toBe(200)
    expect((c.body.data as Record<string, unknown>).ticket_no).toBe('NEW-1')
  })

  it('CSRF 获取接口与上游传输异常 503 / 非 200 无 message 兜底', async () => {
    const okMock = routerFetch({
      'GET /api/v1/auth/csrf': () => jsonResponse(200, { code: 'OK', data: { csrf: 'csrf-x' } }),
    })
    const csrf = await getTicketPortalCsrf(API, 'hope_session=c', okMock.fn)
    expect(csrf.status).toBe(200)
    expect(csrf.body.data).toEqual({ csrf: 'csrf-x' })

    // 会话核验阶段后端不可达：checkPortalSession 视为未认证，BFF 返回 403 且不泄露内部错误
    const sessionFailMock = routerFetch({}, { transportError: true })
    expect((await listTicketPortal(API, 'hope_session=c', {}, sessionFailMock.fn)).status).toBe(403)

    // 会话核验通过、业务上游传输异常：透传 503 UPSTREAM_UNAVAILABLE
    const realFailFetch = (async (input: RequestInfo | URL) => {
      const u = new URL(String(input))
      if (u.pathname === '/api/v1/auth/me') {
        return jsonResponse(200, { code: 'OK', data: { realm: 'customer', customer_id: 'c1', site_id: 's1' } })
      }
      throw new Error('connect refused')
    }) as unknown as typeof fetch
    const r = await listTicketPortal(API, 'hope_session=c', {}, realFailFetch)
    expect(r.status).toBe(503)
    expect(r.body.code).toBe('UPSTREAM_UNAVAILABLE')
    const c = await createTicketPortal(API, 'hope_session=c', {}, HEADERS, realFailFetch)
    expect(c.status).toBe(503)

    const msgMock = routerFetch({
      [`GET /api/v1/portal/tickets/${T1}`]: () => jsonResponse(500, {}),
    })
    const m = await viewTicketPortal(API, 'hope_session=c', T1, msgMock.fn)
    expect(m.status).toBe(500)
    expect(m.body.message).toBe('工单进度加载失败')
    expect(m.body.code).toBe('')
  })
})
