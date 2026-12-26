// @vitest-environment node
import { describe, expect, it, vi } from 'vitest'
import {
  confirmPortalBillBff,
  createPortalBillDisputeBff,
  getPortalBillBff,
  listPortalBillsBff,
} from '../../server/utils/portal-bills'
import { PORTAL_BILL_DETAIL_FIELDS, PORTAL_BILL_LINE_FIELDS, PORTAL_BILL_LIST_FIELDS } from '../../shared/utils/bill-portal'

const API = 'http://api.test'
const BILL1 = '11111111-1111-4111-8111-111111111111'
const BILL2 = '22222222-2222-4222-8222-222222222222'
const ENT1 = '33333333-3333-4333-8333-333333333333'
const LINE1 = '44444444-4444-4444-8444-444444444444'
const LINE2 = '55555555-5555-4555-8555-555555555555'
const CHAIN_1 = '66666666-6666-4666-8666-666666666666'
const LATEST_2 = '77777777-7777-4777-8777-777777777777'

const COOKIE = 'other=1; hope_session=cust-session-token'

function jsonResponse(status: number, body: unknown, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json', ...headers } })
}

function okEnvelope(data: unknown) {
  return { request_id: 'req-bff-ok', code: 'OK', message: '成功', status: 'success', data }
}

function errEnvelope(code: string, message: string, errors?: Array<Record<string, unknown>>) {
  return {
    request_id: 'req-bff-err-001',
    code,
    message,
    status: 'failed',
    data: null,
    ...(errors ? { errors } : {}),
  }
}

interface CapturedCall {
  url: URL
  method: string
  headers: Record<string, string>
  body: Record<string, unknown> | null
}

function routerFetch(
  routes: Record<string, (url: URL, body: Record<string, unknown> | null) => Response | Promise<Response>>,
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
      if (opts.authenticated === false) return jsonResponse(401, errEnvelope('UNAUTHORIZED', '未登录'))
      return jsonResponse(200, {
        code: 'OK',
        data: { realm: opts.customer === false ? 'staff' : 'customer', customer_id: ENT1, site_id: 's1' },
      })
    }
    const handler = routes[`${method} ${url.pathname}`]
    if (handler) return handler(url, body)
    return jsonResponse(404, errEnvelope('NOT_FOUND', 'no route'))
  })
  return { fn: fn as unknown as typeof fetch, calls }
}

function writeInput(overrides: Record<string, unknown> = {}) {
  return {
    id: BILL1,
    body: { line_id: LINE1, amount: '120.50', reason: '核对发票金额' },
    csrfToken: 'csrf-token-1',
    idempotencyKey: 'idem-portal-0001',
    ifMatch: '6',
    ...overrides,
  }
}

describe('UI-06-10 客户中心账单 BFF（API-06-015～018 私有代理与字段隔离）', () => {
  it('四条 BFF 在 无会话 Cookie 401 / 会话失效 401 / 员工会话 403 下均拦截，绝不访问业务接口', async () => {
    const r1 = routerFetch({})
    const res1 = await listPortalBillsBff(API, undefined, {}, r1.fn)
    expect(res1.status).toBe(401)
    expect(res1.body.code).toBe('PORTAL_LOGIN_REQUIRED')
    expect(r1.calls).toHaveLength(0)

    const r2b = routerFetch({}, { authenticated: false })
    expect((await getPortalBillBff(API, COOKIE, BILL1, r2b.fn)).status).toBe(401)
    expect((await createPortalBillDisputeBff(API, COOKIE, writeInput(), r2b.fn)).status).toBe(401)
    expect((await confirmPortalBillBff(API, COOKIE, writeInput(), r2b.fn)).status).toBe(401)

    const staffMock = routerFetch({}, { customer: false })
    const dStaff = await getPortalBillBff(API, COOKIE, BILL1, staffMock.fn)
    expect(dStaff.status).toBe(403)
    expect(dStaff.body.code).toBe('PORTAL_FORBIDDEN')
    expect(staffMock.calls.map((c) => c.url.pathname)).toEqual(['/api/v1/auth/me'])

    expect((await createPortalBillDisputeBff(API, COOKIE, writeInput(), staffMock.fn)).status).toBe(403)
    expect((await confirmPortalBillBff(API, COOKIE, writeInput(), staffMock.fn)).status).toBe(403)
    expect(staffMock.calls.every((c) => c.url.pathname === '/api/v1/auth/me')).toBe(true)
  })

  it('D-025 015 列表：BFF 二次白名单只输出严格 8 字段（含 statement_no/chain_key）并转发筛选 query；错误状态与 code 原样透传', async () => {
    const mock = routerFetch({
      'GET /api/v1/portal/statements': (url) => {
        expect(url.searchParams.get('entity_id')).toBe(ENT1)
        expect(url.searchParams.get('starts_on')).toBe('2026-12-01')
        expect(url.searchParams.get('ends_on')).toBe('2026-12-31')
        expect(url.searchParams.get('limit')).toBe('20')
        return jsonResponse(
          200,
          okEnvelope({
            items: [
              {
                id: BILL1,
                revision: 2,
                statement_no: 'DZ-202611-001',
                chain_key: CHAIN_1,
                entity_id: ENT1,
                currency: 'CNY',
                closing: '850.00',
                status: 'published',
                customer_id: ENT1,
                reviewer_id: 'boss',
              },
            ],
          }),
          { etag: '"6"' },
        )
      },
    })
    const res = await listPortalBillsBff(
      API,
      COOKIE,
      { entity_id: ENT1, starts_on: '2026-12-01', ends_on: '2026-12-31' },
      mock.fn,
    )
    expect(res.status).toBe(200)
    const items = (res.body.data as { items: Array<Record<string, unknown>> }).items
    expect(items).toHaveLength(1)
    expect(Object.keys(items[0]).sort()).toEqual([...PORTAL_BILL_LIST_FIELDS].sort())
    expect(items[0].statement_no).toBe('DZ-202611-001')
    expect(items[0].chain_key).toBe(CHAIN_1)
    expect(JSON.stringify(items[0])).not.toContain('boss')
    expect(mock.calls.at(-1)!.headers.Cookie).toContain('hope_session=cust-session-token')

    // 上游若漏出缺少 chain_key 的项，BFF 白名单校验直接过滤不透传
    const noCkMock = routerFetch({
      'GET /api/v1/portal/statements': () =>
        jsonResponse(200, okEnvelope({ items: [{ id: BILL1, revision: 1, statement_no: 'DZ-1', entity_id: ENT1, currency: 'CNY', closing: '1.00', status: 'published' }] })),
    })
    const noCkRes = await listPortalBillsBff(API, COOKIE, {}, noCkMock.fn)
    expect((noCkRes.body.data as { items: unknown[] }).items).toEqual([])

    // 06_015_STATEMENT_SCOPE 422 原样透传
    const scopeMock = routerFetch({
      'GET /api/v1/portal/statements': () => jsonResponse(422, errEnvelope('06_015_STATEMENT_SCOPE', '超出授权法人范围')),
    })
    const sres = await listPortalBillsBff(API, COOKIE, { entity_id: BILL2 }, scopeMock.fn)
    expect(sres.status).toBe(422)
    expect(sres.body.code).toBe('06_015_STATEMENT_SCOPE')
    expect(sres.body.request_id).toBe('req-bff-err-001')
    expect(sres.body.data).toBeNull()

    // 403 透传 403（绝不返回 200 + 空 items）
    const fMock = routerFetch({
      'GET /api/v1/portal/statements': () => jsonResponse(403, errEnvelope('FORBIDDEN', '无权限')),
    })
    const fres = await listPortalBillsBff(API, COOKIE, {}, fMock.fn)
    expect(fres.status).toBe(403)
    expect(fres.body.code).toBe('FORBIDDEN')

    // 网络抛错 -> 503 而非 200
    const nMock = routerFetch({
      'GET /api/v1/portal/statements': () => {
        throw new Error('connect ECONNREFUSED')
      },
    })
    const nres = await listPortalBillsBff(API, COOKIE, {}, nMock.fn)
    expect(nres.status).toBe(503)
    expect(nres.body.code).toBe('UPSTREAM_UNAVAILABLE')
  })

  it('D-025 016 详情：非 UUID id（含路径穿越尝试）直接 400 拦截且不触达后端业务路径；正常详情严格 12/5 字段', async () => {
    const tMock = routerFetch({})
    for (const bad of ['../../documents', 'not-uuid', '1111/..%2F..%2Fdocuments', '']) {
      const res = await getPortalBillBff(API, COOKIE, bad, tMock.fn)
      expect(res.status).toBe(400)
    }
    // 无 business 调用
    expect(tMock.calls.every((c) => c.url.pathname === '/api/v1/auth/me')).toBe(true)

    const okMock = routerFetch({
      [`GET /api/v1/portal/statements/${BILL1}`]: () =>
        jsonResponse(
          200,
          okEnvelope({
            revision: 2,
            chain_key: CHAIN_1,
            opening: '1000',
            accrued: '200.00',
            adjusted: '-50.00',
            allocated: '300.00',
            closing: '850.00',
            advance: '80.00',
            overdue: '120.00',
            row_version: 6,
            statement_no: 'DZ-INTERNAL',
            customer_id: ENT1,
            reviewer_id: 'staff-1',
            lines: [
              {
                seq: 1,
                line_id: LINE1,
                kind: 'ar',
                source_no: 'AR-1',
                amount: '1000.00',
                snapshot: { cost: '500' },
              },
            ],
          }),
          { etag: '"6"' },
        ),
    })
    const res = await getPortalBillBff(API, COOKIE, BILL1, okMock.fn)
    expect(res.status).toBe(200)
    expect(res.etag).toBe('"6"')
    const d = res.body.data as Record<string, unknown>
    expect(Object.keys(d).sort()).toEqual([...PORTAL_BILL_DETAIL_FIELDS].sort())
    expect(d.statement_no).toBe('DZ-INTERNAL')
    expect(d.chain_key).toBe(CHAIN_1)
    const line = (d.lines as Array<Record<string, unknown>>)[0]
    expect(Object.keys(line).sort()).toEqual([...PORTAL_BILL_LINE_FIELDS].sort())
    expect(JSON.stringify(d)).not.toContain('cost')
    expect(JSON.stringify(d)).not.toContain('staff-1')

    // 跨客户 / 草稿：422 06_016_STATEMENT_HIDDEN 原样透传，data 为 null
    const hideMock = routerFetch({
      [`GET /api/v1/portal/statements/${BILL2}`]: () => jsonResponse(422, errEnvelope('06_016_STATEMENT_HIDDEN', '对象不可见')),
    })
    const h = await getPortalBillBff(API, COOKIE, BILL2, hideMock.fn)
    expect(h.status).toBe(422)
    expect(h.body.code).toBe('06_016_STATEMENT_HIDDEN')
    expect(h.body.data).toBeNull()

    // 契约缺 row_version 的脏响应绝不原样转发
    const badSchema = routerFetch({
      [`GET /api/v1/portal/statements/${BILL1}`]: () => jsonResponse(200, okEnvelope({ revision: 2, lines: [] })),
    })
    const b = await getPortalBillBff(API, COOKIE, BILL1, badSchema.fn)
    expect(b.status).toBe(502)
    expect(b.body.code).toBe('UPSTREAM_SCHEMA_ERROR')
  })

  it('017 异议：CSRF / Idempotency-Key / If-Match 缺失分别拒绝且不调用业务接口；剥离 proof_id 并透传超额/隐藏/403', async () => {
    const m = routerFetch({})
    const base = writeInput()

    const noCsrf = await createPortalBillDisputeBff(API, COOKIE, writeInput({ csrfToken: '' }), m.fn)
    expect(noCsrf.status).toBe(403)
    expect(noCsrf.body.code).toBe('CSRF_REQUIRED')

    const noKey = await createPortalBillDisputeBff(API, COOKIE, writeInput({ idempotencyKey: '  ' }), m.fn)
    expect(noKey.status).toBe(400)
    expect(noKey.body.code).toBe('IDEMPOTENCY_REQUIRED')

    const noMatch = await createPortalBillDisputeBff(API, COOKIE, writeInput({ ifMatch: '' }), m.fn)
    expect(noMatch.status).toBe(428)
    expect(noMatch.body.code).toBe('VERSION_REQUIRED')
    expect((await createPortalBillDisputeBff(API, COOKIE, writeInput({ ifMatch: 'abc' }), m.fn)).status).toBe(428)

    expect((await createPortalBillDisputeBff(API, COOKIE, writeInput({ body: { line_id: LINE1, amount: 12 } }), m.fn)).status).toBe(400)
    expect((await createPortalBillDisputeBff(API, COOKIE, writeInput({ id: '../../documents' }), m.fn)).status).toBe(400)

    void base
    expect(m.calls.every((c) => c.url.pathname === '/api/v1/auth/me')).toBe(true)

    // 正常提交：即使夹带 proof_id 也不转发给后端；If-Match 携带 row_version
    const okMock = routerFetch({
      [`POST /api/v1/portal/statements/${BILL1}/disputes`]: (_url, body) => {
        expect(body).toEqual({ line_id: LINE1, amount: '120.50', reason: '核对发票金额' })
        return jsonResponse(200, okEnvelope({ dispute_id: LINE2, line_id: LINE1, status: 'disputed' }))
      },
    })
    const ok = await createPortalBillDisputeBff(
      API,
      COOKIE,
      writeInput({
        ifMatch: '"6"',
        body: { line_id: LINE1, amount: '120.50', reason: '核对发票金额', proof_id: 'ATTACHMENT-SHOULD-NOT-PASS' },
      }),
      okMock.fn,
    )
    expect(ok.status).toBe(200)
    const call = okMock.calls.at(-1)!
    expect(call.headers['If-Match']).toBe('"6"')
    expect(call.headers['Idempotency-Key']).toBe('idem-portal-0001')
    expect(call.headers['X-CSRF-Token']).toBe('csrf-token-1')
    expect(JSON.stringify(call.body)).not.toContain('ATTACHMENT-SHOULD-NOT-PASS')

    // 409 06_017_DISPUTE_EXCESS 与 errors 透传
    const exMock = routerFetch({
      [`POST /api/v1/portal/statements/${BILL1}/disputes`]: () =>
        jsonResponse(409, errEnvelope('06_017_DISPUTE_EXCESS', '超额', [{ field: 'amount', message: '超过可异议金额' }])),
    })
    const ex = await createPortalBillDisputeBff(API, COOKIE, writeInput(), exMock.fn)
    expect(ex.status).toBe(409)
    expect(ex.body.code).toBe('06_017_DISPUTE_EXCESS')
    expect(Array.isArray(ex.body.errors)).toBe(true)

    // 422 隐藏码与 403 原样透传
    const hMock = routerFetch({
      [`POST /api/v1/portal/statements/${BILL1}/disputes`]: () => jsonResponse(422, errEnvelope('06_016_STATEMENT_HIDDEN', '不可见')),
    })
    expect((await createPortalBillDisputeBff(API, COOKIE, writeInput(), hMock.fn)).status).toBe(422)

    const fMock = routerFetch({
      [`POST /api/v1/portal/statements/${BILL1}/disputes`]: () => jsonResponse(403, errEnvelope('FORBIDDEN', '无提交异议权限')),
    })
    expect((await createPortalBillDisputeBff(API, COOKIE, writeInput(), fMock.fn)).status).toBe(403)
  })

  it('D-025 018 确认：body 仅 revision、If-Match 传 row_version；OLD_REVISION 409 details 白名单透传且非旧版码剥离 details', async () => {
    const okMock = routerFetch({
      [`POST /api/v1/portal/statements/${BILL1}/confirm`]: (_url, body) => {
        expect(body).toEqual({ revision: 2 })
        expect(Object.keys(body || {})).toEqual(['revision'])
        return jsonResponse(200, okEnvelope({ id: BILL1, status: 'confirmed', revision: 2, row_version: 7 }))
      },
    })
    const ok = await confirmPortalBillBff(
      API,
      COOKIE,
      writeInput({ body: { revision: 2, row_version: 999, force: true } }),
      okMock.fn,
    )
    expect(ok.status).toBe(200)
    const call = okMock.calls.at(-1)!
    expect(call.headers['If-Match']).toBe('"6"')
    expect(call.body).toEqual({ revision: 2 })
    expect(JSON.stringify(call.body)).not.toContain('999')

    // HTTP 409 + details（主字段 + 别名 + 多余内部字段）：仅透传 4 主字段与规范化别名（共 6 键）
    const oldMock = routerFetch({
      [`POST /api/v1/portal/statements/${BILL1}/confirm`]: () =>
        jsonResponse(409, {
          ...errEnvelope('06_018_OLD_REVISION', '存在更高已发布版本或已被替代'),
          details: {
            chain_key: CHAIN_1,
            statement_no: 'DZ-202611-001',
            latest_revision: 2,
            latest_statement_id: LATEST_2,
            revision: 2,
            statement_id: LATEST_2,
            internal_secret: 'SHOULD-NOT-PASS-DETAILS',
          },
        }),
    })
    const oldRes = await confirmPortalBillBff(API, COOKIE, writeInput({ body: { revision: 1 } }), oldMock.fn)
    expect(oldRes.status).toBe(409)
    expect(oldRes.body.code).toBe('06_018_OLD_REVISION')
    expect(oldRes.body.data).toBeNull()
    expect(oldRes.body.details).toEqual({
      chain_key: CHAIN_1,
      statement_no: 'DZ-202611-001',
      latest_revision: 2,
      latest_statement_id: LATEST_2,
      revision: 2,
      statement_id: LATEST_2,
    })
    expect(JSON.stringify(oldRes.body)).not.toContain('SHOULD-NOT-PASS-DETAILS')

    // 上游无 details：BFF 不造 details
    const oldNoDetails = routerFetch({
      [`POST /api/v1/portal/statements/${BILL1}/confirm`]: () =>
        jsonResponse(409, errEnvelope('06_018_OLD_REVISION', '存在更高已发布版本或已被替代')),
    })
    const oldNoDRes = await confirmPortalBillBff(API, COOKIE, writeInput({ body: { revision: 1 } }), oldNoDetails.fn)
    expect(oldNoDRes.status).toBe(409)
    expect('details' in oldNoDRes.body).toBe(false)

    // 上游 details 结构非法（latest_statement_id 非 UUID）：BFF 剥离 details，不原样透传
    const oldBadDetails = routerFetch({
      [`POST /api/v1/portal/statements/${BILL1}/confirm`]: () =>
        jsonResponse(409, {
          ...errEnvelope('06_018_OLD_REVISION', '旧版本'),
          details: { chain_key: CHAIN_1, statement_no: 'DZ-202611-001', latest_revision: 2, latest_statement_id: 'bad-id' },
        }),
    })
    const oldBadRes = await confirmPortalBillBff(API, COOKIE, writeInput({ body: { revision: 1 } }), oldBadDetails.fn)
    expect(oldBadRes.status).toBe(409)
    expect(oldBadRes.body.code).toBe('06_018_OLD_REVISION')
    expect('details' in oldBadRes.body).toBe(false)

    // 若上游映射为 422 同样原样透传（客户端按 code 识别），details 仍按白名单处理
    const old422Mock = routerFetch({
      [`POST /api/v1/portal/statements/${BILL1}/confirm`]: () =>
        jsonResponse(422, errEnvelope('06_018_OLD_REVISION', '旧版本')),
    })
    expect((await confirmPortalBillBff(API, COOKIE, writeInput({ body: { revision: 1 } }), old422Mock.fn)).status).toBe(422)

    // 409 DISPUTE_OPEN 即使上游夹带 details 也一律剥离；412 STALE_VERSION 同理
    const dispOpenMock = routerFetch({
      [`POST /api/v1/portal/statements/${BILL1}/confirm`]: () =>
        jsonResponse(409, {
          ...errEnvelope('06_018_DISPUTE_OPEN', '存在未处理异议'),
          details: { chain_key: CHAIN_1, statement_no: 'DZ-202611-001', latest_revision: 2, latest_statement_id: LATEST_2 },
        }),
    })
    const dRes = await confirmPortalBillBff(API, COOKIE, writeInput({ body: { revision: 2 } }), dispOpenMock.fn)
    expect(dRes.status).toBe(409)
    expect(dRes.body.code).toBe('06_018_DISPUTE_OPEN')
    expect('details' in dRes.body).toBe(false)

    const staleMock = routerFetch({
      [`POST /api/v1/portal/statements/${BILL1}/confirm`]: () =>
        jsonResponse(412, { ...errEnvelope('STALE_VERSION', 'row_version 已变化'), details: { internal: 1 } }),
    })
    const staleRes = await confirmPortalBillBff(API, COOKIE, writeInput({ body: { revision: 2 } }), staleMock.fn)
    expect(staleRes.status).toBe(412)
    expect(staleRes.body.code).toBe('STALE_VERSION')
    expect('details' in staleRes.body).toBe(false)

    const forbiddenMock = routerFetch({
      [`POST /api/v1/portal/statements/${BILL1}/confirm`]: () => jsonResponse(403, errEnvelope('FORBIDDEN', '无确认权限')),
    })
    const fRes = await confirmPortalBillBff(API, COOKIE, writeInput({ body: { revision: 2 } }), forbiddenMock.fn)
    expect(fRes.status).toBe(403)
    expect(fRes.body.code).toBe('FORBIDDEN')

    // If-Match 缺失时 BFF 直接 428，后端 018 端点零调用
    const noMatchMock = routerFetch({})
    const nm = await confirmPortalBillBff(API, COOKIE, writeInput({ body: { revision: 2 }, ifMatch: undefined }), noMatchMock.fn)
    expect(nm.status).toBe(428)
    expect(noMatchMock.calls.every((c) => c.url.pathname === '/api/v1/auth/me')).toBe(true)
  })
})
