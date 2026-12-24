// @vitest-environment node
import { describe, expect, it, vi } from 'vitest'
import {
  backendFetch,
  checkPortalSession,
  fetchRender,
  getPublicFormForSite,
  pullPublicChatMessages,
  reportPublicVisit,
  resolveHostFromHeaders,
  resolveTerminal,
  searchPublicForSite,
  sendPublicChatMessage,
  startPublicChat,
  submitPublicFormForSite,
} from '../../server/utils/public-core'

// API-01-001~009 / S18-F04 / S18-I03 / REQ-01-1.7：BFF 代理安全边界单测（注入 fetchImpl，非 E2E 模拟）
const API = 'http://api.test'
const FORM_A = '11111111-1111-4111-8111-111111111111'
const FORM_FOREIGN = '99999999-9999-4999-8999-999999999999'

function jsonResponse(status: number, body: unknown, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json', ...headers },
  })
}

function homePayload(hostBrand = 'Alpha品牌') {
  return {
    release_id: 'rel-a-1',
    title: hostBrand + '首页',
    blocks: [
      { component: 'site_header', revision: 1, props: { brand: hostBrand } },
      { component: 'hero', revision: 1, props: { text: hostBrand + '专属首页' } },
      { component: 'form_block', revision: 1, props: { form_id: FORM_A } },
    ],
    seo: { description: hostBrand + '简介' },
  }
}

function makeRouterFetch(routes: Record<string, (url: URL, init?: RequestInit) => Response | Promise<Response>>) {
  const calls: Array<{ url: URL; init?: RequestInit }> = []
  const fn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input))
    calls.push({ url, init })
    const key = `${init?.method || 'GET'} ${url.pathname}`
    const handler = routes[key]
    if (handler) return handler(url, init)
    return jsonResponse(404, { code: 'NOT_FOUND', message: 'no route' })
  })
  return { fn: fn as unknown as typeof fetch, calls }
}

describe('域名解析与终端识别（AGENTS §5、S18-F04）', () => {
  it('Host 去端口、小写规范化；trustProxy=false 时忽略 X-Forwarded-Host 伪造', () => {
    expect(resolveHostFromHeaders({ host: 'A.Example.Test:3000' }, false)).toBe('a.example.test')
    expect(resolveHostFromHeaders({ host: 'b.example.test:8080', 'x-forwarded-host': 'a.example.test' }, false)).toBe('b.example.test')
    expect(resolveHostFromHeaders({ host: 'b.example.test', 'x-forwarded-host': 'a.example.test, 10.0.0.1' }, true)).toBe('a.example.test')
    expect(resolveHostFromHeaders({ host: '[::1]:3000' }, false)).toBe('::1')
    expect(resolveHostFromHeaders({ host: 'evil.com/<script>' }, false)).toBe('')
    expect(resolveHostFromHeaders({ host: 'badhost:abc' }, false)).toBe('')
  })

  it('terminal 由显式参数优先，否则按 User-Agent 判断 pc/h5', () => {
    expect(resolveTerminal('Mozilla/5.0 (iPhone; CPU iPhone OS 17_0)', undefined)).toBe('h5')
    expect(resolveTerminal('Mozilla/5.0 (Windows NT 10.0)', undefined)).toBe('pc')
    expect(resolveTerminal('Mozilla/5.0 (Windows NT 10.0)', 'h5')).toBe('h5')
  })
})

describe('API-01-001 公开渲染代理（仅已发布快照，不回退他站）', () => {
  it('200 返回已发布 release_id 与 blocks/seo，查询参数携带当前域名 host', async () => {
    const { fn, calls } = makeRouterFetch({
      'GET /api/v1/internal/site/render': (url) => {
        expect(url.searchParams.get('host')).toBe('a.example.test')
        expect(url.searchParams.get('path')).toBe('/products')
        expect(url.searchParams.get('terminal')).toBe('pc')
        return jsonResponse(200, { code: 'OK', data: homePayload() })
      },
    })
    const res = await fetchRender(API, 'a.example.test', '/products?utm_source=x', 'pc', fn)
    expect(res.kind).toBe('ok')
    if (res.kind === 'ok') {
      expect(res.data.release_id).toBe('rel-a-1')
      expect(res.path).toBe('/products')
    }
    expect(calls).toHaveLength(1)
  })

  it('01_001_PAGE 映射 404 page_unavailable；01_001_SITE 映射 site_unavailable', async () => {
    const { fn } = makeRouterFetch({
      'GET /api/v1/internal/site/render': (url) =>
        url.searchParams.get('path') === '/missing'
          ? jsonResponse(422, { code: '01_001_PAGE', message: '页面不可公开' })
          : jsonResponse(422, { code: '01_001_SITE', message: '域名不可用' }),
    })
    const pageRes = await fetchRender(API, 'a.example.test', '/missing', 'pc', fn)
    if (pageRes.kind !== 'page_unavailable') throw new Error('expected page_unavailable')
    expect(pageRes.httpStatus).toBe(404)

    const siteRes = await fetchRender(API, 'unknown.example.test', '/', 'pc', fn)
    if (siteRes.kind !== 'site_unavailable') throw new Error('expected site_unavailable')
    expect(siteRes.httpStatus).toBe(503)
  })

  it('网络异常映射 upstream_error 503，不返回空成功页', async () => {
    const fn = vi.fn(async () => { throw new Error('connect refused') }) as unknown as typeof fetch
    const res = await fetchRender(API, 'a.example.test', '/', 'pc', fn)
    if (res.kind !== 'upstream_error') throw new Error('expected upstream_error')
    expect(res.httpStatus).toBe(503)
  })
})

describe('API-01-003 表单读取代理（仅本站已发布快照绑定的表单）', () => {
  const activeRenderRoute = (url: URL) => {
    const path = url.searchParams.get('path')
    if (path === '/' || path === '/contact') {
      return jsonResponse(200, { code: 'OK', data: homePayload() })
    }
    return jsonResponse(422, { code: '01_001_PAGE', message: '页面不可公开' })
  }

  it('本站快照声明的表单正常读取并规范化字段', async () => {
    const { fn } = makeRouterFetch({
      'GET /api/v1/internal/site/render': activeRenderRoute,
      [`GET /api/v1/public/forms/${FORM_A}`]: () =>
        jsonResponse(200, {
          code: 'OK',
          data: { revision: 3, fields: [{ key: 'phone', type: 'mobile', required: true, mapping: 'phone' }], consent: '同意条款' },
        }),
    })
    const res = await getPublicFormForSite(API, { host: 'a.example.test', formId: FORM_A, pagePath: '/contact', fetchImpl: fn })
    expect(res.status).toBe(200)
    const data = res.body.data as Record<string, unknown>
    expect(data.revision).toBe(3)
    const f0 = (data.fields as Array<Record<string, unknown>>)[0]
    expect(f0).toEqual(expect.objectContaining({ key: 'phone', type: 'mobile', required: true }))
  })

  it('跨站表单 ID 不在本站已发布快照中时返回 403，绝不请求后端表单接口', async () => {
    const { fn, calls } = makeRouterFetch({
      'GET /api/v1/internal/site/render': activeRenderRoute,
    })
    const res = await getPublicFormForSite(API, { host: 'a.example.test', formId: FORM_FOREIGN, pagePath: '/contact', fetchImpl: fn })
    expect(res.status).toBe(403)
    expect(res.body.code).toBe('01_004_SITE')
    expect(calls.every((c) => c.url.pathname.includes('/internal/site/render'))).toBe(true)
  })

  it('维护中/停用站点（render_page 返回 01_001_SITE）拒绝提供表单，返回 409 01_003_FORM', async () => {
    const { fn, calls } = makeRouterFetch({
      'GET /api/v1/internal/site/render': () => jsonResponse(422, { code: '01_001_SITE', message: '域名不可用' }),
    })
    const res = await getPublicFormForSite(API, { host: 'a.example.test', formId: FORM_A, pagePath: '/', fetchImpl: fn })
    expect(res.status).toBe(409)
    expect(res.body.code).toBe('01_003_FORM')
    expect(calls.every((c) => !c.url.pathname.includes('/public/forms/'))).toBe(true)
  })
})

describe('API-01-004 表单提交代理（幂等透传、Origin、防跨站、回执裁剪）', () => {
  const validPayload = {
    revision: 2,
    payload: { person: '张三', phone: '13800138000' },
    consent: true,
    attribution: { channel: 'baidu', source_site: 'a.example.test', utm_source: 'baidu', campaign_id: 'bad-uuid' },
    page_path: '/contact',
  }

  function upstreamOk(routesExtra: Record<string, (url: URL, init?: RequestInit) => Response>) {
    return makeRouterFetch({
      'GET /api/v1/internal/site/render': (url) => {
        const p = url.searchParams.get('path')
        return p === '/' || p === '/contact' ? jsonResponse(200, { code: 'OK', data: homePayload() }) : jsonResponse(422, { code: '01_001_PAGE' })
      },
      [`GET /api/v1/public/forms/${FORM_A}`]: () =>
        jsonResponse(200, {
          code: 'OK',
          data: {
            revision: 2,
            fields: [
              { key: 'person', type: 'text', required: true },
              { key: 'phone', type: 'mobile', required: true },
              { key: 'file_note', type: 'file', required: false },
            ],
          },
        }),
      ...routesExtra,
    })
  }

  it('合规提交透传 Idempotency-Key 与 If-Match（revision），剥离 page_path 与 file 键，响应只含 receipt/message', async () => {
    const sentBodies: Record<string, unknown>[] = []
    const { fn } = upstreamOk({
      [`POST /api/v1/public/forms/${FORM_A}/submissions`]: (_url, init) => {
        const headers = init?.headers as Record<string, string>
        expect(headers['Idempotency-Key']).toBe('idem-test-001')
        expect(headers['If-Match']).toBe('"2"')
        expect('Cookie' in headers).toBe(false)
        sentBodies.push(JSON.parse(String(init?.body)))
        // 模拟后端即使多返回 CRM 内部字段，BFF 也应裁剪掉
        return jsonResponse(200, {
          code: 'OK',
          data: { receipt: 'sub-123', message: '已受理', replayed: false, lead_id: 'internal-lead', customer_id: 'secret-cust' },
        })
      },
    })
    const res = await submitPublicFormForSite(API, {
      host: 'a.example.test',
      formId: FORM_A,
      originHeader: 'https://a.example.test:3000',
      idempotencyKey: 'idem-test-001',
      body: { ...validPayload, payload: { person: '张三', phone: '13800138000', file_note: 'unverified-file-id' } },
      fetchImpl: fn,
    })
    expect(res.status).toBe(200)
    expect(res.body.data).toEqual({ receipt: 'sub-123', message: '已受理' })
    expect(sentBodies).toHaveLength(1)
    expect('page_path' in sentBodies[0]).toBe(false)
    const payloadSent = sentBodies[0].payload as Record<string, unknown>
    expect('file_note' in payloadSent).toBe(false)
    expect(payloadSent.phone).toBe('13800138000')
    const attrSent = sentBodies[0].attribution as Record<string, unknown>
    expect('campaign_id' in attrSent).toBe(false)
    expect(attrSent.source_site).toBe('a.example.test')
  })

  it('Origin 跨站伪造拒绝（403 01_025_ORIGIN）且零后端写入', async () => {
    const { fn, calls } = upstreamOk({})
    const res = await submitPublicFormForSite(API, {
      host: 'a.example.test',
      formId: FORM_A,
      originHeader: 'https://b.example.test',
      idempotencyKey: 'k-origin',
      body: validPayload,
      fetchImpl: fn,
    })
    expect(res.status).toBe(403)
    expect(res.body.code).toBe('01_025_ORIGIN')
    expect(calls).toHaveLength(0)
  })

  it('缺 Idempotency-Key 返回 400；consent=false 返回 422 字段定位；均不写后端', async () => {
    const { fn, calls } = upstreamOk({})
    const noKey = await submitPublicFormForSite(API, {
      host: 'a.example.test', formId: FORM_A, idempotencyKey: '', body: validPayload, fetchImpl: fn,
    })
    expect(noKey.status).toBe(400)
    const noConsent = await submitPublicFormForSite(API, {
      host: 'a.example.test', formId: FORM_A, idempotencyKey: 'k-1', body: { ...validPayload, consent: false }, fetchImpl: fn,
    })
    expect(noConsent.status).toBe(422)
    expect((noConsent.body.errors as Array<Record<string, unknown>>)[0].field).toBe('consent')
    expect(calls).toHaveLength(0)
  })

  it('跨站提交他站 form_id（Host 为 b 站但表单属 a 站）在边缘直接 403，不产生脏提交', async () => {
    // b.example.test 首页快照只含另一个表单 ID，不含 FORM_A
    const { fn, calls } = makeRouterFetch({
      'GET /api/v1/internal/site/render': (url) => {
        if (url.searchParams.get('host') === 'b.example.test') {
          return jsonResponse(200, { code: 'OK', data: { release_id: 'rel-b', title: 'B站', blocks: [{ component: 'hero', revision: 1, props: { text: 'Beta' } }], seo: {} } })
        }
        return jsonResponse(200, { code: 'OK', data: homePayload() })
      },
    })
    const res = await submitPublicFormForSite(API, {
      host: 'b.example.test',
      formId: FORM_A,
      originHeader: 'https://b.example.test',
      idempotencyKey: 'k-cross',
      body: validPayload,
      fetchImpl: fn,
    })
    expect(res.status).toBe(403)
    expect(res.body.code).toBe('01_004_SITE')
    expect(calls.every((c) => (c.init?.method || 'GET') === 'GET')).toBe(true)
  })

  it('维护态站点即使后端 site_active 允许 maintenance，BFF 仍阻断提交（S18-08 / UI-01-12）', async () => {
    const { fn, calls } = makeRouterFetch({
      'GET /api/v1/internal/site/render': () => jsonResponse(422, { code: '01_001_SITE', message: '域名不可用' }),
    })
    const res = await submitPublicFormForSite(API, {
      host: 'a.example.test', formId: FORM_A, idempotencyKey: 'k-maint', body: validPayload, fetchImpl: fn,
    })
    expect(res.status).toBe(409)
    expect(res.body.code).toBe('01_003_FORM')
    expect(calls.some((c) => (c.init?.method || 'GET') === 'POST')).toBe(false)
  })

  it('版本过期 409 01_004_REVISION、限频 429（含 Retry-After）、字段 422 原样透传给页面处理', async () => {
    for (const [status, code, extraHeaders] of [
      [409, '01_004_REVISION', {}],
      [429, 'RATE_LIMIT', { 'retry-after': '45' }],
      [422, 'INVALID_FIELD', {}],
    ] as const) {
      const { fn } = upstreamOk({
        [`POST /api/v1/public/forms/${FORM_A}/submissions`]: () =>
          jsonResponse(status, { code, message: 'err', errors: status === 422 ? [{ field: 'phone', message: '电话格式非法' }] : [] }, extraHeaders),
      })
      const res = await submitPublicFormForSite(API, {
        host: 'a.example.test', formId: FORM_A, idempotencyKey: 'k-x', body: validPayload, fetchImpl: fn,
      })
      expect(res.status).toBe(status)
      expect(res.body.code).toBe(code)
      if (status === 429) expect(res.retryAfter).toBe('45')
      if (status === 422) expect((res.body.errors as Array<Record<string, unknown>>)[0].field).toBe('phone')
    }
  })

  it('表单 revision 与请求不一致时提前返回 409 01_004_REVISION', async () => {
    const { fn } = upstreamOk({})
    const res = await submitPublicFormForSite(API, {
      host: 'a.example.test', formId: FORM_A, idempotencyKey: 'k-rev', body: { ...validPayload, revision: 1 }, fetchImpl: fn,
    })
    expect(res.status).toBe(409)
    expect(res.body.code).toBe('01_004_REVISION')
  })
})

describe('API-01-002 站内搜索代理（未开放时诚实降级本站已发布快照）', () => {
  it('空关键词或超长关键词返回 422 01_002_KEYWORD', async () => {
    const { fn } = makeRouterFetch({})
    expect((await searchPublicForSite(API, { host: 'a.example.test', query: { keyword: '  ' }, fetchImpl: fn })).status).toBe(422)
    expect((await searchPublicForSite(API, { host: 'a.example.test', query: { keyword: 'a'.repeat(101) }, fetchImpl: fn })).status).toBe(422)
  })

  it('上游开放时直接使用 API-01-002 结果并标注 upstreamAvailable=true', async () => {
    const { fn } = makeRouterFetch({
      'GET /api/v1/public/search': () =>
        jsonResponse(200, { code: 'OK', data: { items: [{ title: '产品A', path: '/products/a', excerpt: '摘要' }] }, page: { has_more: false } }),
    })
    const res = await searchPublicForSite(API, { host: 'a.example.test', query: { keyword: '产品' }, fetchImpl: fn })
    expect(res.status).toBe(200)
    const d = res.body.data as Record<string, unknown>
    expect(d.upstreamAvailable).toBe(true)
    expect(d.items).toHaveLength(1)
  })

  it('上游 404 路由未部署时降级到本站 API-01-001 已发布页面，排除未发布与 noindex 页面并明确标注', async () => {
    const { fn } = makeRouterFetch({
      'GET /api/v1/internal/site/render': (url) => {
        const p = url.searchParams.get('path')
        if (p === '/') {
          return jsonResponse(200, {
            code: 'OK',
            data: {
              release_id: 'r1',
              title: 'Alpha品牌首页',
              blocks: [{ component: 'site_header', revision: 1, props: { nav: [{ label: '产品', href: '/products' }, { label: '草稿', href: '/draft-hidden' }, { label: '私密', href: '/private-seo' }] } }],
              seo: {},
            },
          })
        }
        if (p === '/products') {
          return jsonResponse(200, { code: 'OK', data: { release_id: 'r1', title: '协同云产品目录', blocks: [{ component: 'hero', revision: 1, props: { text: 'Alpha 协同云 CRM 功能介绍' } }], seo: {} } })
        }
        if (p === '/private-seo') {
          return jsonResponse(200, { code: 'OK', data: { release_id: 'r1', title: '协同云内部备注', blocks: [], seo: { robots: 'noindex' } } })
        }
        return jsonResponse(422, { code: '01_001_PAGE', message: '页面不可公开' })
      },
    })
    const res = await searchPublicForSite(API, { host: 'a.example.test', query: { keyword: '协同云' }, fetchImpl: fn })
    expect(res.status).toBe(200)
    const d = res.body.data as Record<string, unknown>
    expect(d.upstreamAvailable).toBe(false)
    expect(String(d.sourceNote)).toContain('API-01-002')
    const items = d.items as Array<{ path: string }>
    expect(items.map((i) => i.path)).toEqual(['/products']) // /draft-hidden 未发布、/private-seo noindex 均不出现
  })

  it('上游 429 限频如实透传，不用降级结果掩盖', async () => {
    const { fn } = makeRouterFetch({
      'GET /api/v1/public/search': () => jsonResponse(429, { code: 'RATE_LIMIT', message: '请求过于频繁' }),
    })
    const res = await searchPublicForSite(API, { host: 'a.example.test', query: { keyword: '测试' }, fetchImpl: fn })
    expect(res.status).toBe(429)
  })
})

describe('访问事件与在线客服接口代理（API-01-005/025/006/007/008）', () => {
  it('API-01-005 后端未开放（404）时不影响阅读，返回 202 accepted=false', async () => {
    const { fn } = makeRouterFetch({})
    const res = await reportPublicVisit(API, { host: 'a.example.test', body: { event_key: 'ev-1', path: '/', kind: 'visit' }, fetchImpl: fn })
    expect(res.status).toBe(202)
    expect((res.body.data as Record<string, unknown>).accepted).toBe(false)
    const bad = await reportPublicVisit(API, { host: 'a.example.test', body: { event_key: '', path: 'bad' }, fetchImpl: fn })
    expect(bad.status).toBe(422)
  })

  it('当前后端无 API-01-025 路由（404）时如实返回 503 CHAT_UPSTREAM_UNAVAILABLE，绝不伪造 chat_id', async () => {
    const { fn } = makeRouterFetch({})
    const res = await startPublicChat(API, { host: 'a.example.test', body: { path: '/service' }, fetchImpl: fn })
    expect(res.status).toBe(503)
    expect(res.body.code).toBe('CHAT_UPSTREAM_UNAVAILABLE')
    expect(JSON.stringify(res.body)).not.toContain('chat_id": "')
  })

  it('契约可用时按 API-01-025 → 006 → 007/008 顺序与请求头调用，并透传本站访客 Cookie', async () => {
    const chatId = '33333333-3333-4333-8333-333333333333'
    let sawVisitorCookie = ''
    const { fn } = makeRouterFetch({
      'POST /api/v1/public/visitor-sessions': () =>
        jsonResponse(200, { code: 'OK', data: { expires_at: '2026-12-25T00:00:00Z' } }, { 'set-cookie': 'hope_visitor=vtok123; Path=/; HttpOnly' }),
      'POST /api/v1/public/chats': (_url, init) => {
        sawVisitorCookie = (init?.headers as Record<string, string>).Cookie || ''
        return jsonResponse(200, { code: 'OK', data: { chat_id: chatId, mode: 'human' } })
      },
      [`POST /api/v1/public/chats/${chatId}/messages`]: (_url, init) => {
        const h = init?.headers as Record<string, string>
        expect(h['Idempotency-Key']).toBe('msg-idem-1')
        expect(JSON.parse(String(init?.body))).toEqual({ text: '你好', human: true })
        return jsonResponse(200, { code: 'OK', data: { seq: 1, mode: 'human' } })
      },
      [`GET /api/v1/public/chats/${chatId}/messages`]: (url) => {
        expect(url.searchParams.get('after_seq')).toBe('0')
        return jsonResponse(200, { code: 'OK', data: { items: [{ seq: 1, sender: 'visitor', text: '你好', sent_at: '2026-01-05T10:00:00+08:00' }] }, page: { has_more: false } })
      },
    })
    const started = await startPublicChat(API, { host: 'a.example.test', body: { path: '/service' }, fetchImpl: fn })
    expect(started.status).toBe(200)
    expect((started.body.data as Record<string, unknown>).chat_id).toBe(chatId)
    expect(sawVisitorCookie).toBe('hope_visitor=vtok123')

    const sent = await sendPublicChatMessage(API, {
      chatId,
      body: { text: '你好', human: true },
      idempotencyKey: 'msg-idem-1',
      cookie: 'hope_visitor=vtok123',
      fetchImpl: fn,
    })
    expect(sent.status).toBe(200)
    const pulled = await pullPublicChatMessages(API, {
      chatId,
      query: { after_seq: '0' },
      cookie: 'hope_visitor=vtok123',
      fetchImpl: fn,
    })
    expect(pulled.status).toBe(200)
  })
})

describe('客户会话核验（API-09-028，no-store 守卫基础）', () => {
  it('无 hope_session Cookie 直接返回未登录且不请求后端；有 Cookie 时转发后端核验', async () => {
    const { fn, calls } = makeRouterFetch({
      'GET /api/v1/auth/me': (_url, init) => {
        expect((init?.headers as Record<string, string>).Cookie).toBe('hope_session=tok-abc')
        return jsonResponse(200, { code: 'OK', data: { realm: 'customer', customer_id: 'cust-1', site_id: 'site-1' } })
      },
    })
    const anon = await checkPortalSession(API, undefined, fn)
    expect(anon.body.data).toEqual({ authenticated: false, realm: null })
    expect(calls).toHaveLength(0)

    const ok = await checkPortalSession(API, 'foo=1; hope_session=tok-abc; bar=2', fn)
    expect(ok.body.data).toEqual({ authenticated: true, realm: 'customer', customer_id: 'cust-1', site_id: 'site-1' })

    const err = await backendFetch(API, '/api/v1/ops/health', { fetchImpl: vi.fn(async () => new Response('bad gateway', { status: 502 })) as unknown as typeof fetch })
    expect(err.status).toBe(502)
    expect(err.body).toBeNull()
  })
})
