import { describe, expect, it } from 'vitest'
import {
  createPortalKbFeedback,
  downloadPortalKbFile,
  getKbPortalCsrf,
  listKbPortalContexts,
  readPortalKb,
  searchPortalKb,
  sessionCookieOnly,
  switchKbPortalContext,
} from '../../server/utils/knowledge-portal'
import type { KbHttpImpl, KbHttpRequest, KbHttpResponse } from '../../server/utils/knowledge-http'

const REV = '11111111-1111-4111-8111-111111111111'
const FILE = '22222222-2222-4222-8222-222222222222'
const USAGE = '33333333-3333-4333-8333-333333333333'
const M1 = '55555555-5555-4555-8555-555555555555'
const M2 = '66666666-6666-4666-8666-666666666666'
const C1 = '77777777-7777-4777-8777-777777777777'
const C2 = '88888888-8888-4888-8888-888888888888'
const S1 = '99999999-9999-4999-8999-999999999999'

function jsonRes(status: number, body: unknown, headers: Record<string, string | string[] | undefined> = {}): KbHttpResponse {
  return { status, headers, buffer: Buffer.from(JSON.stringify(body)) }
}

function meBody(realm = 'customer', overrides: Record<string, unknown> = {}) {
  return { code: 'OK', data: { realm, customer_id: C1, member_id: M1, site_id: S1, account_id: 'aaaaaaa1-1111-4111-8111-111111111111', csrf: 'csrf-me-1', ...overrides } }
}

describe('UI-11-07 客户门户会话守卫', () => {
  it('无 Cookie → 401 零上游调用；员工 realm → 403 零知识库调用；仅转发 hope_session 键值对', async () => {
    const calls: KbHttpRequest[] = []
    const impl: KbHttpImpl = async (req) => {
      calls.push(req)
      if (req.url.endsWith('/api/v1/auth/me')) return jsonRes(200, meBody('staff'))
      return jsonRes(200, { code: 'OK', data: { items: [] }, page: { has_more: false } })
    }
    const noCookie = await searchPortalKb('http://api:18101', { cookieHeader: 'other=1', rawQuery: { query: 'x' }, httpImpl: impl })
    expect(noCookie.status).toBe(401)
    expect(calls).toHaveLength(0)

    const staff = await searchPortalKb('http://api:18101', { cookieHeader: 'hope_session=tok123; foo=bar', rawQuery: { query: 'x' }, httpImpl: impl })
    expect(staff.status).toBe(403)
    expect(staff.body.code).toBe('PORTAL_CUSTOMER_ONLY')
    expect(calls).toHaveLength(1)
    expect(calls[0]!.headers.Cookie).toBe('hope_session=tok123')
    expect(sessionCookieOnly('a=1; hope_session=xyz; b=2')).toBe('hope_session=xyz')
  })

  it('/auth/me 失效 401 或异常 503 正确处理', async () => {
    const r401 = await searchPortalKb('http://api:18101', { cookieHeader: 'hope_session=expired', rawQuery: { query: 'x' }, httpImpl: async () => jsonRes(401, { code: 'UNAUTHORIZED' }) })
    expect(r401.status).toBe(401)
    expect(r401.body.code).toBe('PORTAL_LOGIN_REQUIRED')

    const r503 = await searchPortalKb('http://api:18101', { cookieHeader: 'hope_session=ok', rawQuery: { query: 'x' }, httpImpl: async () => ({ status: 0, headers: {}, buffer: Buffer.alloc(0), transportError: true }) })
    expect(r503.status).toBe(503)
  })
})

describe('API-11-015 客户检索 BFF', () => {
  it('查询白名单不注入 customer_id/enterprise_id，空关键词映射 11_015_SEARCH_EMPTY', async () => {
    const calls: KbHttpRequest[] = []
    const impl: KbHttpImpl = async (req) => {
      calls.push(req)
      if (req.url.endsWith('/api/v1/auth/me')) return jsonRes(200, meBody())
      return jsonRes(200, { code: 'OK', data: { items: [{ revision_id: REV, title: '客户手册', snippet: '摘要', internal: 'x' }] }, page: { has_more: false } })
    }
    const r = await searchPortalKb('http://api:18101', {
      cookieHeader: 'hope_session=custtok',
      rawQuery: { query: ' 手册 ', customer_id: C2, enterprise_id: C2, space_id: 'bad', limit: '20' },
      httpImpl: impl,
    })
    expect(r.status).toBe(200)
    const searchUrl = new URL(calls[1]!.url)
    expect(searchUrl.searchParams.get('query')).toBe('手册')
    expect(searchUrl.searchParams.get('customer_id')).toBeNull()
    expect(searchUrl.searchParams.get('space_id')).toBeNull()
    expect(calls[1]!.headers.Cookie).toBe('hope_session=custtok')
    expect((r.body.data as { items: Record<string, unknown>[] }).items[0]).not.toHaveProperty('internal')

    const empty = await searchPortalKb('http://api:18101', { cookieHeader: 'hope_session=custtok', rawQuery: { query: ' ' }, httpImpl: impl })
    expect(empty.status).toBe(422)
    expect(empty.body.code).toBe('11_015_SEARCH_EMPTY')

    const r401 = await searchPortalKb('http://api:18101', { cookieHeader: 'hope_session=custtok', rawQuery: { query: 'a' }, httpImpl: async (req) => req.url.endsWith('/auth/me') ? jsonRes(200, meBody()) : jsonRes(401, { code: 'UNAUTHORIZED' }) })
    expect(r401.status).toBe(401)

    const r422 = await searchPortalKb('http://api:18101', { cookieHeader: 'hope_session=custtok', rawQuery: { query: 'a', cursor: 'bad cur' }, httpImpl: async (req) => req.url.endsWith('/auth/me') ? jsonRes(200, meBody()) : jsonRes(422, { code: '11_015_CURSOR', message: '游标无效' }) })
    expect(r422.status).toBe(422)
    expect(r422.body.code).toBe('11_015_CURSOR')
  })
})

describe('API-11-016 客户正文 BFF', () => {
  it('非 UUID 本地 422，正文白名单投影，11_016_KB_UNAVAILABLE 原样透传', async () => {
    const { impl } = { impl: (async (req: KbHttpRequest) => {
      if (req.url.endsWith('/api/v1/auth/me')) return jsonRes(200, meBody())
      return jsonRes(200, { code: 'OK', data: { title: '资料A', body: '<p>内容</p>', usage_id: USAGE, revision_id: REV, attachments: [], entry_id: 'leak' } })
    }) as KbHttpImpl }
    const bad = await readPortalKb('http://api:18101', { cookieHeader: 'hope_session=tok', revisionId: 'bad', httpImpl: impl })
    expect(bad.status).toBe(422)
    expect(bad.body.code).toBe('11_016_KB_UNAVAILABLE')

    const ok = await readPortalKb('http://api:18101', { cookieHeader: 'hope_session=tok', revisionId: REV, httpImpl: impl })
    expect(ok.status).toBe(200)
    expect((ok.body.data as Record<string, unknown>).entry_id).toBeUndefined()

    const unavail = await readPortalKb('http://api:18101', {
      cookieHeader: 'hope_session=tok',
      revisionId: REV,
      httpImpl: async (req) => req.url.endsWith('/auth/me') ? jsonRes(200, meBody()) : jsonRes(422, { code: '11_016_KB_UNAVAILABLE', message: '不可查看' }),
    })
    expect(unavail.status).toBe(422)
    expect(unavail.body.code).toBe('11_016_KB_UNAVAILABLE')
    expect(unavail.body.data).toBeNull()
  })
})

describe('API-11-017 客户反馈 BFF 与 CSRF/上下文', () => {
  it('缺少 CSRF 本地 403 不调上游 017；带 CSRF 与幂等键透传且 11_017_USAGE_SCOPE 原样返回', async () => {
    const calls: KbHttpRequest[] = []
    const impl: KbHttpImpl = async (req) => {
      calls.push(req)
      if (req.url.endsWith('/api/v1/auth/me')) return jsonRes(200, meBody())
      if (req.url.endsWith('/api/v1/portal/knowledge/feedback')) return jsonRes(200, { code: 'OK', data: { feedback_id: USAGE } })
      return jsonRes(404, { code: 'NF' })
    }
    const noCsrf = await createPortalKbFeedback('http://api:18101', { cookieHeader: 'hope_session=tok', body: { usage_id: USAGE, helpful: true }, httpImpl: impl })
    expect(noCsrf.status).toBe(403)
    expect(noCsrf.body.code).toBe('CSRF_REQUIRED')
    expect(calls.filter((c) => c.url.endsWith('/feedback'))).toHaveLength(0)

    const ok = await createPortalKbFeedback('http://api:18101', {
      cookieHeader: 'hope_session=tok',
      csrfToken: 'csrf-1',
      idempotencyKey: 'id-1',
      requestId: 'req-1',
      body: { usage_id: USAGE, helpful: false, detail: '修正说明', extra: 'drop' },
      httpImpl: impl,
    })
    expect(ok.status).toBe(200)
    const fbCall = calls.find((c) => c.url.endsWith('/feedback'))!
    expect(fbCall.headers['X-CSRF-Token']).toBe('csrf-1')
    expect(fbCall.headers['Idempotency-Key']).toBe('id-1')
    expect(fbCall.headers['X-Request-ID']).toBe('req-1')
    expect(JSON.parse(fbCall.body!)).toEqual({ usage_id: USAGE, helpful: false, detail: '修正说明' })

    const scope = await createPortalKbFeedback('http://api:18101', {
      cookieHeader: 'hope_session=tok',
      csrfToken: 'csrf-1',
      body: { usage_id: USAGE, helpful: true },
      httpImpl: async (req) => req.url.endsWith('/auth/me') ? jsonRes(200, meBody()) : jsonRes(422, { code: '11_017_USAGE_SCOPE', message: '不匹配' }),
    })
    expect(scope.status).toBe(422)
    expect(scope.body.code).toBe('11_017_USAGE_SCOPE')

    const badBody = await createPortalKbFeedback('http://api:18101', { cookieHeader: 'hope_session=tok', csrfToken: 'csrf-1', body: { helpful: true }, httpImpl: impl })
    expect(badBody.status).toBe(422)
  })

  it('getKbPortalCsrf 支持 csrf 与 csrf_token 字段及失败路径', async () => {
    const ok1 = await getKbPortalCsrf('http://api:18101', { cookieHeader: 'hope_session=tok', httpImpl: async (req) => req.url.endsWith('/auth/me') ? jsonRes(200, meBody()) : jsonRes(200, { data: { csrf: 'abc' } }) })
    expect(ok1.body.data).toEqual({ csrf: 'abc' })
    const ok2 = await getKbPortalCsrf('http://api:18101', { cookieHeader: 'hope_session=tok', httpImpl: async (req) => req.url.endsWith('/auth/me') ? jsonRes(200, meBody()) : jsonRes(200, { data: { csrf_token: 'def' } }) })
    expect(ok2.body.data).toEqual({ csrf: 'def' })
    const fail = await getKbPortalCsrf('http://api:18101', { cookieHeader: 'hope_session=tok', httpImpl: async (req) => req.url.endsWith('/auth/me') ? jsonRes(200, meBody()) : jsonRes(500, { code: 'ERR', message: 'x' }) })
    expect(fail.status).toBe(500)
  })

  it('listKbPortalContexts 按当前 member_id 标注 current 并过滤非法项', async () => {
    const r = await listKbPortalContexts('http://api:18101', {
      cookieHeader: 'hope_session=tok',
      httpImpl: async (req) => req.url.endsWith('/auth/me') ? jsonRes(200, meBody()) : jsonRes(200, {
        data: {
          items: [
            { member_id: M1, customer_id: C1, company: '甲企业', site_id: S1, host: 'site1', current: false },
            { member_id: M2, customer_id: C2, company: '乙企业', site_id: S1, host: 'site1', current: true },
            { member_id: 'bad', customer_id: C1 },
          ],
        },
      }),
    })
    expect(r.status).toBe(200)
    const d = r.body.data as { items: Array<{ member_id: string; current: boolean }>; current: { customer_id: string } }
    expect(d.items).toHaveLength(2)
    expect(d.items[0]).toMatchObject({ member_id: M1, current: true })
    expect(d.items[1]).toMatchObject({ member_id: M2, current: false })
    expect(d.current.customer_id).toBe(C1)
  })

  it('switchKbPortalContext：CSRF/参数守卫、Set-Cookie 清洗与新 CSRF 返回（HTTP 去 Secure、HTTPS 保留）', async () => {
    const implWithHeaders: KbHttpImpl = async (req) => {
      if (req.url.endsWith('/api/v1/auth/me')) return jsonRes(200, meBody())
      if (req.url.endsWith('/api/v1/portal/context')) {
        return {
          status: 200,
          headers: {
            'set-cookie': ['other=1; Path=/', 'hope_session=new_token; Path=/; HttpOnly; Secure; SameSite=Lax; Domain=api.internal'],
            'x-csrf-token': 'csrf-new-session',
          },
          buffer: Buffer.from(JSON.stringify({ code: 'OK', data: { customer_id: C2, site_id: S1, row_version: 1, token: 'must-not-leak' } })),
        }
      }
      return jsonRes(404, {})
    }
    const r = await switchKbPortalContext('http://api:18101', {
      cookieHeader: 'hope_session=old_tok',
      csrfToken: 'csrf-old',
      idempotencyKey: 'sw-idem-1',
      body: { member_id: M2, site_id: 'ignore-extra' },
      proto: 'http',
      httpImpl: implWithHeaders,
    })
    expect(r.status).toBe(200)
    expect(r.setCookie).toBe('hope_session=new_token; Path=/; HttpOnly; SameSite=Lax')
    expect(r.setCookie).not.toContain('Secure')
    expect(r.setCookie).not.toContain('Domain')
    expect(r.body.data).toEqual({ customer_id: C2, site_id: S1, csrf: 'csrf-new-session' })

    const rHttps = await switchKbPortalContext('http://api:18101', {
      cookieHeader: 'hope_session=old_tok',
      csrfToken: 'csrf-old',
      body: { member_id: M2 },
      proto: 'https',
      httpImpl: implWithHeaders,
    })
    expect(rHttps.setCookie).toContain('Secure')
  })

  it('switchKbPortalContext：无 x-csrf-token 响应头时用新 Cookie 调 /auth/csrf 补取；拒绝分支不发新 Cookie', async () => {
    let calledWithNewCookie = ''
    const fallbackImpl: KbHttpImpl = async (req) => {
      if (req.url.endsWith('/api/v1/auth/me')) return jsonRes(200, meBody())
      if (req.url.endsWith('/api/v1/portal/context')) {
        return { status: 200, headers: { 'set-cookie': 'hope_session=t2; Path=/; Secure' }, buffer: Buffer.from(JSON.stringify({ code: 'OK', data: { customer_id: C2, site_id: S1 } })) }
      }
      calledWithNewCookie = req.headers.Cookie || ''
      return jsonRes(200, { data: { csrf: 'csrf-from-endpoint' } })
    }
    const r = await switchKbPortalContext('http://api:18101', { cookieHeader: 'hope_session=old', csrfToken: 'c', body: { member_id: M2 }, httpImpl: fallbackImpl })
    expect(r.status).toBe(200)
    expect(calledWithNewCookie).toBe('hope_session=t2')
    expect((r.body.data as Record<string, unknown>).csrf).toBe('csrf-from-endpoint')

    const incomplete = await switchKbPortalContext('http://api:18101', { cookieHeader: 'hope_session=old', csrfToken: 'c', body: { member_id: M2 }, httpImpl: async (req) => req.url.endsWith('/auth/me') ? jsonRes(200, meBody()) : jsonRes(200, { data: {} }) })
    expect(incomplete.status).toBe(502)

    const denied = await switchKbPortalContext('http://api:18101', {
      cookieHeader: 'hope_session=old',
      csrfToken: 'c',
      body: { member_id: M2 },
      httpImpl: async (req) => req.url.endsWith('/auth/me') ? jsonRes(200, meBody()) : jsonRes(409, { code: '09_018_CONTEXT_DENIED', message: '无权访问该成员上下文' }, { 'set-cookie': 'hope_session=evil' }),
    })
    expect(denied.status).toBe(409)
    expect(denied.setCookie).toBeUndefined()

    const meOnly: KbHttpImpl = async () => jsonRes(200, meBody())
    expect((await switchKbPortalContext('http://api:18101', { cookieHeader: 'hope_session=old', csrfToken: '', body: { member_id: M2 }, httpImpl: meOnly })).status).toBe(403)
    expect((await switchKbPortalContext('http://api:18101', { cookieHeader: 'hope_session=old', csrfToken: 'c', body: 'bad', httpImpl: async (req) => jsonRes(200, meBody()) })).status).toBe(400)
    expect((await switchKbPortalContext('http://api:18101', { cookieHeader: 'hope_session=old', csrfToken: 'c', body: { member_id: 'bad' }, httpImpl: async () => jsonRes(200, meBody()) })).status).toBe(422)
  })

  it('downloadPortalKbFile（API-15-010 代理）：未建路由真实 404 透传，不伪造文件；参数与权限守卫', async () => {
    const noAuth = await downloadPortalKbFile('http://api:18101', { cookieHeader: '', fileId: FILE, bindingId: USAGE })
    expect(noAuth.status).toBe(401)

    const badBind = await downloadPortalKbFile('http://api:18101', { cookieHeader: 'hope_session=tok', fileId: FILE, bindingId: '', httpImpl: async () => jsonRes(200, meBody()) })
    expect(badBind.status).toBe(422)

    const nf404 = await downloadPortalKbFile('http://api:18101', {
      cookieHeader: 'hope_session=tok',
      fileId: FILE,
      bindingId: USAGE,
      httpImpl: async (req) => req.url.endsWith('/auth/me') ? jsonRes(200, meBody()) : jsonRes(404, { code: 'NOT_FOUND', message: 'route not found' }),
    })
    expect(nf404.status).toBe(404)
    expect(nf404.buffer).toBeUndefined()

    const ok = await downloadPortalKbFile('http://api:18101', {
      cookieHeader: 'hope_session=tok',
      fileId: FILE,
      bindingId: USAGE,
      httpImpl: async (req) => req.url.endsWith('/auth/me') ? jsonRes(200, meBody()) : { status: 200, headers: { 'content-type': 'application/pdf' }, buffer: Buffer.from('PDFDATA') },
    })
    expect(ok.status).toBe(200)
    expect(ok.buffer?.toString()).toBe('PDFDATA')
  })
})
