// @vitest-environment node
import { describe, expect, it, vi } from 'vitest'
import {
  listPortalContractDocuments,
  listPortalContracts,
  viewPortalContract,
} from '../../server/utils/portal-contracts'

const API = 'http://api.test'
const K1 = '11111111-1111-4111-8111-111111111111'
const M1 = '22222222-2222-4222-8222-222222222222'

function jsonResponse(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } })
}

interface Call {
  url: URL
  cookie?: string
}

function routerFetch(
  routes: Record<string, (url: URL, cookie?: string) => Response | Promise<Response>>,
  opts: { customer?: boolean; authenticated?: boolean } = {},
) {
  const calls: Call[] = []
  const fn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input))
    const headers = (init?.headers || {}) as Record<string, string>
    const cookie = headers.Cookie || headers.cookie
    calls.push({ url, cookie })
    if (url.pathname === '/api/v1/auth/me') {
      if (opts.authenticated === false) return jsonResponse(401, { code: 'UNAUTHORIZED', message: '未登录' })
      return jsonResponse(200, {
        code: 'OK',
        data: { realm: opts.customer === false ? 'staff' : 'customer', customer_id: 'c1', site_id: 's1' },
      })
    }
    const handler = routes[`${(init?.method || 'GET').toUpperCase()} ${url.pathname}`]
    if (handler) return handler(url, cookie)
    return jsonResponse(404, { code: 'NOT_FOUND', message: 'no route' })
  })
  return { fn: fn as unknown as typeof fetch, calls }
}

describe('UI-03-07 客户中心合同 BFF（会话域校验 + 透传后端裁剪结果）', () => {
  it('无会话 Cookie → 401 PORTAL_LOGIN_REQUIRED；员工会话 → 403；均不请求业务接口', async () => {
    const noCookie = routerFetch({})
    const r1 = await listPortalContracts(API, undefined, {}, noCookie.fn)
    expect(r1.status).toBe(401)
    expect(r1.body.code).toBe('PORTAL_LOGIN_REQUIRED')
    expect(noCookie.calls).toHaveLength(0)

    const staff = routerFetch({}, { customer: false })
    const r2 = await listPortalContracts(API, 'other=1; hope_session=staff-token', {}, staff.fn)
    expect(r2.status).toBe(403)
    expect(r2.body.code).toBe('PORTAL_LOGIN_REQUIRED')
    expect(staff.calls.map((c) => c.url.pathname)).toEqual(['/api/v1/auth/me'])
    expect(staff.calls[0]?.cookie).toBe('hope_session=staff-token')
  })

  it('客户会话列表透传参数（keyword/cursor/limit）与裁剪结果，附带 no-store 由路由层负责', async () => {
    const { fn, calls } = routerFetch({
      'GET /api/v1/portal/contracts': (url) =>
        jsonResponse(200, {
          code: 'OK',
          data: { items: [{ id: K1, title: '合同一', contract_no: 'HT-1' }] },
          page: { has_more: true, next_cursor: 'c:9:x' },
        }),
    })
    const res = await listPortalContracts(API, 'hope_session=cust-token', { keyword: ' 合同 ', cursor: 'c:1:abc', limit: '20' }, fn)
    expect(res.status).toBe(200)
    expect((res.body.data as { items: unknown[] }).items).toHaveLength(1)
    expect(res.body.page).toEqual({ has_more: true, next_cursor: 'c:9:x' })
    const biz = calls.find((c) => c.url.pathname === '/api/v1/portal/contracts')
    expect(biz?.cookie).toBe('hope_session=cust-token')
    expect(biz?.url.searchParams.get('keyword')).toBe('合同')
    expect(biz?.url.searchParams.get('cursor')).toBe('c:1:abc')
    expect(biz?.url.searchParams.get('limit')).toBe('20')
  })

  it('后端错误码原样透传（409 03_008_PORTAL_CONTRACT / 403 03_009_REVOKED / 409 03_010_DISCLOSURE / 400 游标）', async () => {
    const portal = routerFetch({
      'GET /api/v1/portal/contracts': () => jsonResponse(409, { code: '03_008_PORTAL_CONTRACT', message: '未开通合同查询' }),
      [`GET /api/v1/portal/contracts/${K1}`]: () => jsonResponse(403, { code: '03_009_REVOKED', message: '版本授权失效' }),
      [`GET /api/v1/portal/contracts/${K1}/documents`]: () => jsonResponse(409, { code: '03_010_DISCLOSURE', message: '未开放' }),
    })
    const l = await listPortalContracts(API, 'hope_session=t', {}, portal.fn)
    expect(l).toMatchObject({ status: 409, body: { code: '03_008_PORTAL_CONTRACT', message: '未开通合同查询' } })
    const v = await viewPortalContract(API, 'hope_session=t', K1, portal.fn)
    expect(v).toMatchObject({ status: 403, body: { code: '03_009_REVOKED' } })
    const d = await listPortalContractDocuments(API, 'hope_session=t', K1, {}, portal.fn)
    expect(d).toMatchObject({ status: 409, body: { code: '03_010_DISCLOSURE' } })
  })

  it('非法合同 UUID 直接按隐藏/未开放拒绝（不请求业务接口）；合法 UUID 正常查阅与凭据查询', async () => {
    const { fn, calls } = routerFetch({
      [`GET /api/v1/portal/contracts/${K1}`]: () => jsonResponse(200, { code: 'OK', data: { title: '合同一', revision: 2, amount: '100000.00', file_ids: [M1] } }),
      [`GET /api/v1/portal/contracts/${K1}/documents`]: () =>
        jsonResponse(200, { code: 'OK', data: { items: [{ file_id: M1, binding_id: K1, revision: 2 }] }, page: { has_more: false, next_cursor: null } }),
    })
    const bad = await viewPortalContract(API, 'hope_session=t', 'not-a-uuid', fn)
    expect(bad.status).toBe(404)
    expect(bad.body.code).toBe('03_009_HIDDEN')
    const badDoc = await listPortalContractDocuments(API, 'hope_session=t', '../etc', {}, fn)
    expect(badDoc.status).toBe(404)
    expect(badDoc.body.code).toBe('03_010_DISCLOSURE')
    expect(calls.some((c) => c.url.pathname.includes('not-a-uuid'))).toBe(false)

    const ok = await viewPortalContract(API, 'hope_session=t', K1, fn)
    expect(ok.status).toBe(200)
    expect((ok.body.data as Record<string, unknown>).amount).toBe('100000.00')
    const docs = await listPortalContractDocuments(API, 'hope_session=t', K1, { limit: '20', cursor: ' o:20 ' }, fn)
    expect(docs.status).toBe(200)
    expect((docs.body.data as { items: unknown[] }).items).toHaveLength(1)
    const docCall = calls.find((c) => c.url.pathname === `/api/v1/portal/contracts/${K1}/documents`)
    expect(docCall?.url.searchParams.get('cursor')).toBe('o:20')
    expect(docCall?.url.searchParams.get('limit')).toBe('20')
  })

  it('上游传输失败 → 503 UPSTREAM_UNAVAILABLE（不伪造空列表/200）', async () => {
    const failing = vi.fn(async (input: RequestInfo | URL) => {
      const url = new URL(String(input))
      if (url.pathname === '/api/v1/auth/me') {
        return jsonResponse(200, { code: 'OK', data: { realm: 'customer' } })
      }
      throw new TypeError('connect ECONNREFUSED')
    }) as unknown as typeof fetch
    const res = await listPortalContracts(API, 'hope_session=t', {}, failing)
    expect(res.status).toBe(503)
    expect(res.body.code).toBe('UPSTREAM_UNAVAILABLE')
  })
})
