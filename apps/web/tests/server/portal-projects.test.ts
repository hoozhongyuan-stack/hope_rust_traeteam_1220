// @vitest-environment node
import { describe, expect, it, vi } from 'vitest'
import {
  decidePortalAcceptance,
  decidePortalChange,
  getPortalCsrf,
  listPortalProjects,
  viewPortalAcceptance,
  viewPortalChange,
  viewPortalProject,
} from '../../server/utils/portal-projects'

const API = 'http://api.test'
const P1 = '11111111-1111-4111-8111-111111111111'
const A1 = '22222222-2222-4222-8222-222222222222'
const C1 = '33333333-3333-4333-8333-333333333333'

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

describe('UI-04-09/10/11 客户中心项目交付 BFF（会话域、写头强制与透传）', () => {
  it('无 Cookie → 401；员工会话 → 403；均不请求业务接口', async () => {
    const noCookie = routerFetch({})
    const r1 = await listPortalProjects(API, undefined, {}, noCookie.fn)
    expect(r1.status).toBe(401)
    expect(r1.body.code).toBe('PORTAL_LOGIN_REQUIRED')
    expect(noCookie.calls).toHaveLength(0)

    const staff = routerFetch({}, { customer: false })
    const r2 = await listPortalProjects(API, 'other=1; hope_session=staff-token', {}, staff.fn)
    expect(r2.status).toBe(403)
    expect(r2.body.code).toBe('PORTAL_LOGIN_REQUIRED')
    expect(staff.calls.map((c) => c.url.pathname)).toEqual(['/api/v1/auth/me'])
  })

  it('API-04-012 列表透传 cursor/limit 与后端裁剪结果', async () => {
    const { fn, calls } = routerFetch({
      'GET /api/v1/portal/projects': () =>
        jsonResponse(200, { code: 'OK', data: { items: [{ id: P1, name: '项目一', status: 'running' }] }, page: { has_more: true, next_cursor: 'c:9:x' } }),
    })
    const res = await listPortalProjects(API, 'hope_session=cust', { cursor: ' c:1:abc ', limit: '20' }, fn)
    expect(res.status).toBe(200)
    expect((res.body.data as { items: unknown[] }).items).toHaveLength(1)
    expect(res.body.page).toEqual({ has_more: true, next_cursor: 'c:9:x' })
    const biz = calls.find((c) => c.url.pathname === '/api/v1/portal/projects')
    expect(biz?.headers.cookie).toBe('hope_session=cust')
    expect(biz?.url.searchParams.get('cursor')).toBe('c:1:abc')
    expect(biz?.url.searchParams.get('limit')).toBe('20')

    const { fn: fn2, calls: calls2 } = routerFetch({ 'GET /api/v1/portal/projects': () => jsonResponse(200, { code: 'OK', data: { items: [] } }) })
    await listPortalProjects(API, 'hope_session=cust', { cursor: '  ', limit: 'abc' }, fn2)
    const biz2 = calls2.find((c) => c.url.pathname === '/api/v1/portal/projects')
    expect(biz2?.url.searchParams.get('cursor')).toBeNull()
    expect(biz2?.url.searchParams.get('limit')).toBe('abc')
  })

  it('API-04-013 项目进展：非法 UUID 本地 422；正常透传；未披露 409 原样返回', async () => {
    const bad = routerFetch({})
    const r = await viewPortalProject(API, 'hope_session=cust', 'not-uuid', bad.fn)
    expect(r.status).toBe(422)
    expect(r.body.code).toBe('04_013_PROJECT')
    expect(bad.calls.filter((c) => c.url.pathname.startsWith('/api/v1/portal/projects'))).toHaveLength(0)

    const { fn } = routerFetch({
      [`GET /api/v1/portal/projects/${P1}`]: () => jsonResponse(200, { code: 'OK', data: { milestones: [], deliveries: [], acceptance_ids: [] } }),
    })
    const ok = await viewPortalProject(API, 'hope_session=cust', P1, fn)
    expect(ok.status).toBe(200)
    expect((ok.body.data as Record<string, unknown>).milestones).toEqual([])

    const denied = routerFetch({
      [`GET /api/v1/portal/projects/${P1}`]: () => jsonResponse(409, { code: '04_012_PROJECT_ACCESS', message: '项目访问未开放' }),
    })
    const rej = await viewPortalProject(API, 'hope_session=cust', P1, denied.fn)
    expect(rej.status).toBe(409)
    expect(rej.body).toMatchObject({ code: '04_012_PROJECT_ACCESS', message: '项目访问未开放', data: null })
  })

  it('API-04-017 读取待验收版本：非法 UUID 本地 422；有效透传 row_version/items', async () => {
    const bad = routerFetch({})
    expect((await viewPortalAcceptance(API, 'hope_session=cust', 'bad', bad.fn)).body.code).toBe('04_017_ROUND')

    const { fn } = routerFetch({
      [`GET /api/v1/portal/acceptances/${A1}`]: () =>
        jsonResponse(200, { code: 'OK', data: { id: A1, round_no: 2, due_on: '2026-01-20', items: [], conclusion: 'pending', row_version: 5 } }),
    })
    const ok = await viewPortalAcceptance(API, 'hope_session=cust', A1, fn)
    expect(ok.status).toBe(200)
    expect((ok.body.data as Record<string, unknown>).row_version).toBe(5)
  })

  it('API-04-014 客户验收写操作：缺 CSRF/If-Match/幂等键/非对象体均本地拒绝且零业务调用；齐全时透传', async () => {
    const route = {
      [`POST /api/v1/portal/acceptances/${A1}/decide`]: (_url: URL, _h: Record<string, string>, body?: string) =>
        jsonResponse(200, { code: 'OK', data: { conclusion: 'passed', decided_at: '2026-01-10T00:00:00Z' } }),
    }
    const body = { round_no: 1, items: [{ delivery_id: P1, passed: true }] }
    const okHeaders = { csrfToken: 'csrf-1', ifMatch: '"5"', idempotencyKey: 'idem-1' }

    const noCsrf = routerFetch(route)
    const r1 = await decidePortalAcceptance(API, 'hope_session=cust', A1, body, { ...okHeaders, csrfToken: '' }, noCsrf.fn)
    expect(r1.status).toBe(403)
    expect(r1.body.code).toBe('CSRF_REQUIRED_LOCAL')

    const noIf = routerFetch(route)
    const r2 = await decidePortalAcceptance(API, 'hope_session=cust', A1, body, { ...okHeaders, ifMatch: '' }, noIf.fn)
    expect(r2.status).toBe(428)
    expect(r2.body.code).toBe('VERSION_REQUIRED')

    const noKey = routerFetch(route)
    const r3 = await decidePortalAcceptance(API, 'hope_session=cust', A1, body, { ...okHeaders, idempotencyKey: '' }, noKey.fn)
    expect(r3.status).toBe(400)
    expect(r3.body.code).toBe('IDEMPOTENCY_REQUIRED')

    const longKey = routerFetch(route)
    const r3b = await decidePortalAcceptance(API, 'hope_session=cust', A1, body, { ...okHeaders, idempotencyKey: 'k'.repeat(97) }, longKey.fn)
    expect(r3b.status).toBe(400)

    const badBody = routerFetch(route)
    const r4 = await decidePortalAcceptance(API, 'hope_session=cust', A1, ['x'], okHeaders, badBody.fn)
    expect(r4.status).toBe(400)
    expect(r4.body.code).toBe('BAD_REQUEST')
    expect(badBody.calls.filter((c) => c.method === 'POST')).toHaveLength(0)

    const badId = routerFetch(route)
    const r5 = await decidePortalAcceptance(API, 'hope_session=cust', 'bad', body, okHeaders, badId.fn)
    expect(r5.status).toBe(422)
    expect(r5.body.code).toBe('04_014_ROUND')

    const { fn, calls } = routerFetch(route)
    const ok = await decidePortalAcceptance(API, 'hope_session=cust', A1, body, okHeaders, fn)
    expect(ok.status).toBe(200)
    expect((ok.body.data as Record<string, unknown>).conclusion).toBe('passed')
    const post = calls.find((c) => c.method === 'POST')
    expect(post?.headers['x-csrf-token']).toBe('csrf-1')
    expect(post?.headers['if-match']).toBe('"5"')
    expect(post?.headers['idempotency-key']).toBe('idem-1')
    expect(post?.headers.cookie).toBe('hope_session=cust')
    expect(JSON.parse(post?.body || '{}')).toEqual(body)

    const rejected = routerFetch({
      [`POST /api/v1/portal/acceptances/${A1}/decide`]: () => jsonResponse(422, { code: '04_014_INCOMPLETE', message: '缺少逐项意见' }),
    })
    const r6 = await decidePortalAcceptance(API, 'hope_session=cust', A1, body, okHeaders, rejected.fn)
    expect(r6.status).toBe(422)
    expect(r6.body).toMatchObject({ code: '04_014_INCOMPLETE', message: '缺少逐项意见', data: null })
  })

  it('API-04-018/016 客户变更：非法 UUID / 未开放；写操作透传条件头', async () => {
    const bad = routerFetch({})
    expect((await viewPortalChange(API, 'hope_session=cust', 'bad', bad.fn)).status).toBe(409)

    const { fn } = routerFetch({
      [`GET /api/v1/portal/project-changes/${C1}`]: () =>
        jsonResponse(200, { code: 'OK', data: { id: C1, delta: '1000.00', status: 'customer', summary: '新增范围', row_version: 2 } }),
    })
    const ok = await viewPortalChange(API, 'hope_session=cust', C1, fn)
    expect(ok.status).toBe(200)
    expect((ok.body.data as Record<string, unknown>).summary).toBe('新增范围')

    const noDisclosure = routerFetch({
      [`GET /api/v1/portal/project-changes/${C1}`]: () => jsonResponse(409, { code: '04_018_DISCLOSURE', message: '未开放' }),
    })
    expect((await viewPortalChange(API, 'hope_session=cust', C1, noDisclosure.fn)).body.code).toBe('04_018_DISCLOSURE')

    const body = { decision: 'return', reason: '范围过大' }
    const okHeaders = { csrfToken: 'csrf-2', ifMatch: '"2"', idempotencyKey: 'idem-2' }
    const badId = routerFetch({})
    expect((await decidePortalChange(API, 'hope_session=cust', 'bad', body, okHeaders, badId.fn)).body.code).toBe('04_016_SCOPE')

    const missingVersion = routerFetch({})
    expect((await decidePortalChange(API, 'hope_session=cust', C1, body, { ...okHeaders, ifMatch: '' }, missingVersion.fn)).status).toBe(428)

    const { fn: fn2, calls } = routerFetch({
      [`POST /api/v1/portal/project-changes/${C1}/decision`]: () => jsonResponse(200, { code: 'OK', data: { status: 'draft' } }),
    })
    const decided = await decidePortalChange(API, 'hope_session=cust', C1, body, okHeaders, fn2)
    expect(decided.status).toBe(200)
    expect((decided.body.data as Record<string, unknown>).status).toBe('draft')
    const post = calls.find((c) => c.method === 'POST')
    expect(post?.headers['x-csrf-token']).toBe('csrf-2')
    expect(post?.headers['if-match']).toBe('"2"')
    expect(post?.headers['idempotency-key']).toBe('idem-2')
  })

  it('获取内存 CSRF 令牌（API-09-032 透传）与上游不可用降级', async () => {
    const { fn, calls } = routerFetch({
      'GET /api/v1/auth/csrf': () => jsonResponse(200, { code: 'OK', data: { csrf: 'tok-123', expires_at: '2026-01-10T00:00:00+08:00' } }),
    })
    const res = await getPortalCsrf(API, 'hope_session=cust', fn)
    expect(res.status).toBe(200)
    expect((res.body.data as Record<string, unknown>).csrf).toBe('tok-123')
    expect(calls.some((c) => c.url.pathname === '/api/v1/auth/csrf')).toBe(true)

    const staff = routerFetch({}, { customer: false })
    expect((await getPortalCsrf(API, 'hope_session=staff', staff.fn)).status).toBe(403)

    const down = routerFetch({
      [`GET /api/v1/portal/projects/${P1}`]: () => {
        throw new Error('connect refused')
      },
    })
    const r = await viewPortalProject(API, 'hope_session=cust', P1, down.fn)
    expect(r.status).toBe(503)
    expect(r.body.code).toBe('UPSTREAM_UNAVAILABLE')
  })
})
