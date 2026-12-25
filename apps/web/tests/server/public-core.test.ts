// @vitest-environment node
import { describe, expect, it, vi } from 'vitest'
import {
  backendFetch,
  checkPortalSession,
  completePublicUpload,
  createPublicVisitorSession,
  extractVisitorCookie,
  fetchPublicChatSocket,
  fetchPublicChatVersion,
  fetchRender,
  getPublicFormForSite,
  initPublicUpload,
  isSafeRedirectLocation,
  listPublishedSitemapUrls,
  pullPublicChatMessages,
  reportPublicVisit,
  resolveAuthorityFromHeaders,
  resolveHostFromHeaders,
  resolvePublicRedirect,
  resolveTerminal,
  resultPublicUpload,
  rewriteVisitorSetCookie,
  searchPublicForSite,
  sendPublicChatMessage,
  startPublicChat,
  submitPublicFormForSite,
} from '../../server/utils/public-core'

// API-01-002~029（TECH §13.2/§13.3）BFF 代理单测：透传 Host/Origin/hope_visitor，真实码透传，不再 BFF 兜底拦截或快照降级
const API = 'http://api.test'
const AUTHORITY = 'a.example.test:19382'
const ORIGIN = 'http://a.example.test:19382'
const FORM_A = '11111111-1111-4111-8111-111111111111'
const CHAT_ID = '33333333-3333-4333-8333-333333333333'
const UPLOAD_ID = '44444444-4444-4444-8444-444444444444'
const FILE_ID = '55555555-5555-4555-8555-555555555555'

function jsonResponse(status: number, body: unknown, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json', ...headers },
  })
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

describe('域名/Authority 解析、访客 Cookie 隔离（AGENTS §5、TECH §13.1）', () => {
  it('Host 去端口小写与 Authority 保留端口，trustProxy=false 忽略 X-Forwarded-Host', () => {
    expect(resolveHostFromHeaders({ host: 'A.Example.Test:19382' })).toBe('a.example.test')
    expect(resolveAuthorityFromHeaders({ host: 'A.Example.Test:19382' })).toBe('a.example.test:19382')
    expect(resolveAuthorityFromHeaders({ host: 'b.example.test', 'x-forwarded-host': 'evil.test' }, false)).toBe('b.example.test')
    expect(resolveAuthorityFromHeaders({ host: 'b.example.test', 'x-forwarded-host': 'fwd.example.test:8443' }, true)).toBe('fwd.example.test:8443')
    expect(resolveHostFromHeaders({ host: 'evil.com/<script>' })).toBe('')
    expect(resolveAuthorityFromHeaders({ host: 'bad host:abc' })).toBe('')
    expect(resolveTerminal('Mozilla/5.0 (iPhone)', undefined)).toBe('h5')
    expect(resolveTerminal('Mozilla/5.0 (Windows)', 'h5')).toBe('h5')
  })

  it('extractVisitorCookie 只提取 hope_visitor，绝不向 /public/* 转发 hope_session', () => {
    expect(extractVisitorCookie('hope_session=staff-secret; hope_visitor=tok_123-abc; other=1')).toBe('hope_visitor=tok_123-abc')
    expect(extractVisitorCookie('hope_session=staff-secret')).toBeUndefined()
    expect(extractVisitorCookie('hope_visitor=bad%20token')).toBeUndefined()
    expect(extractVisitorCookie(undefined)).toBeUndefined()
  })

  it('rewriteVisitorSetCookie：去除 Domain；HTTP 去除 Secure 供本地联调回传，HTTPS 保留 Secure', () => {
    const raw = 'hope_visitor=abc; HttpOnly; Secure; SameSite=Lax; Path=/; Domain=a.example.test; Max-Age=86400'
    const httpOut = rewriteVisitorSetCookie(raw, 'http')!
    expect(httpOut).not.toContain('Secure')
    expect(httpOut).not.toContain('Domain')
    expect(httpOut).toContain('HttpOnly')
    expect(httpOut).toContain('SameSite=Lax')
    const httpsOut = rewriteVisitorSetCookie(raw, 'https')!
    expect(httpsOut).toContain('Secure')
    expect(httpsOut).not.toContain('Domain')
    expect(rewriteVisitorSetCookie(undefined)).toBeUndefined()
  })
})

describe('API-01-001 公开渲染代理（G02：blocks[{code,revision,props}]、seo 三键与 409 站点状态）', () => {
  it('200 解析正式 blocks code 与 seo{description,canonical,robots}，按无端口 host 查询', async () => {
    const { fn, calls } = makeRouterFetch({
      'GET /api/v1/internal/site/render': (url) => {
        expect(url.searchParams.get('host')).toBe('a.example.test')
        return jsonResponse(200, {
          code: 'OK',
          data: {
            release_id: 'rel-a-1',
            title: '产品详情',
            blocks: [{ code: 'site_header', revision: 1, props: { brand: 'Alpha' } }],
            seo: { description: '描述', canonical: '/products/crm', robots: 'index,follow' },
          },
        })
      },
    })
    const res = await fetchRender(API, 'a.example.test', '/products/crm?utm=x', 'pc', fn)
    expect(res.kind).toBe('ok')
    if (res.kind === 'ok') {
      expect((res.data.blocks[0] as Record<string, unknown>).code).toBe('site_header')
      expect(res.data.seo.robots).toBe('index,follow')
    }
    expect(calls).toHaveLength(1)
  })

  it('01_001_PAGE → HTTP 404 page_unavailable；01_001_SITE → HTTP 409 site_unavailable 且保留真实 code', async () => {
    const { fn } = makeRouterFetch({
      'GET /api/v1/internal/site/render': (url) =>
        url.searchParams.get('path') === '/missing'
          ? jsonResponse(422, { code: '01_001_PAGE', message: '页面不可公开' })
          : jsonResponse(422, { code: '01_001_SITE', message: '域名不可用' }),
    })
    const pageRes = await fetchRender(API, 'a.example.test', '/missing', 'pc', fn)
    if (pageRes.kind !== 'page_unavailable') throw new Error('expected page_unavailable')
    expect(pageRes.httpStatus).toBe(404)
    expect(pageRes.code).toBe('01_001_PAGE')

    const siteRes = await fetchRender(API, 'maint.example.test', '/', 'pc', fn)
    if (siteRes.kind !== 'site_unavailable') throw new Error('expected site_unavailable')
    expect(siteRes.httpStatus).toBe(409)
    expect(siteRes.code).toBe('01_001_SITE')
  })

  it('网络异常映射 upstream_error 503；sitemap 排除 noindex 与区块 props.audience 非公开页', async () => {
    const fn = vi.fn(async () => { throw new Error('connect refused') }) as unknown as typeof fetch
    const err = await fetchRender(API, 'a.example.test', '/', 'pc', fn)
    expect(err.kind).toBe('upstream_error')

    const { fn: smFn } = makeRouterFetch({
      'GET /api/v1/internal/site/render': (url) => {
        const p = url.searchParams.get('path')
        if (p === '/') {
          return jsonResponse(200, {
            code: 'OK',
            data: {
              release_id: 'r1', title: '首页',
              blocks: [{ code: 'site_header', revision: 1, props: { nav: [{ label: 'a', href: '/public-a' }, { label: 'b', href: '/private-b' }, { label: 'c', href: '/noindex-c' }] } }],
              seo: { robots: 'index,follow' },
            },
          })
        }
        if (p === '/public-a') return jsonResponse(200, { code: 'OK', data: { release_id: 'r1', title: '公开A', blocks: [], seo: { robots: 'index,follow' } } })
        if (p === '/private-b') return jsonResponse(200, { code: 'OK', data: { release_id: 'r1', title: '受限B', blocks: [{ code: 'rich', revision: 1, props: { audience: 'customer', html: 'x' } }], seo: { robots: 'index,follow' } } })
        if (p === '/noindex-c') return jsonResponse(200, { code: 'OK', data: { release_id: 'r1', title: '不索引', blocks: [], seo: { robots: 'noindex,nofollow' } } })
        return jsonResponse(404, { code: 'NOT_FOUND' })
      },
    })
    const urls = await listPublishedSitemapUrls(API, 'a.example.test', smFn)
    expect(urls.map((u) => u.path).sort()).toEqual(['/', '/public-a'])
  })
})

describe('API-01-003/004 表单代理（后端判定同源与运行态，BFF 透传真实码）', () => {
  it('getPublicFormForSite 直接请求后端并透传 Host（不预调 render_page 拦截），透传 409 SITE_UNAVAILABLE / 403 ORIGIN_FORBIDDEN / 409 01_003_FORM', async () => {
    for (const [status, code] of [[409, 'SITE_UNAVAILABLE'], [403, 'ORIGIN_FORBIDDEN'], [409, '01_003_FORM']] as const) {
      const { fn, calls } = makeRouterFetch({
        [`GET /api/v1/public/forms/${FORM_A}`]: (_u, init) => {
          expect((init?.headers as Record<string, string>).Host).toBe(AUTHORITY)
          return jsonResponse(status, { code, message: `上游${code}` })
        },
      })
      const res = await getPublicFormForSite(API, { authority: AUTHORITY, formId: FORM_A, fetchImpl: fn })
      expect(res.status).toBe(status)
      expect(res.body.code).toBe(code)
      expect(calls).toHaveLength(1)
      expect(calls[0]!.url.pathname).toContain('/api/v1/public/forms/')
    }
    const okFn = makeRouterFetch({
      [`GET /api/v1/public/forms/${FORM_A}`]: () => jsonResponse(200, { code: 'OK', data: { revision: 3, fields: [{ key: 'phone', type: 'mobile', required: true }] } }),
    })
    const ok = await getPublicFormForSite(API, { authority: AUTHORITY, formId: FORM_A, fetchImpl: okFn.fn })
    expect(ok.status).toBe(200)
    expect((ok.body.data as Record<string, unknown>).revision).toBe(3)

    const badId = await getPublicFormForSite(API, { authority: AUTHORITY, formId: 'not-uuid', fetchImpl: okFn.fn })
    expect(badId.status).toBe(422)
  })

  it('提交原样转发 Host/Origin/Referer/Idempotency-Key/If-Match，剥离 page_path 与 Cookie、保留已核验 file_id，回执只留 receipt/message', async () => {
    let seenHeaders: Record<string, string> = {}
    let seenBody: Record<string, unknown> = {}
    const fileId = FILE_ID
    const { fn, calls } = makeRouterFetch({
      [`POST /api/v1/public/forms/${FORM_A}/submissions`]: (_u, init) => {
        seenHeaders = init?.headers as Record<string, string>
        seenBody = JSON.parse(String(init?.body))
        return jsonResponse(200, { code: 'OK', data: { receipt: 'rec-1', message: '已受理', replayed: false, lead_id: 'secret' } })
      },
    })
    const res = await submitPublicFormForSite(API, {
      authority: AUTHORITY,
      originHeader: ORIGIN,
      refererHeader: `${ORIGIN}/contact`,
      formId: FORM_A,
      idempotencyKey: 'idem-001',
      ifMatch: '"2"',
      cookie: 'hope_session=staff-secret; hope_visitor=v1',
      body: { revision: 2, payload: { phone: '13800138000', attachment: fileId }, consent: true, page_path: '/contact', extra_hack: 1 },
      fetchImpl: fn,
    })
    expect(res.status).toBe(200)
    expect(res.body.data).toEqual({ receipt: 'rec-1', message: '已受理' })
    expect(seenHeaders.Host).toBe(AUTHORITY)
    expect(seenHeaders.Origin).toBe(ORIGIN)
    expect(seenHeaders.Referer).toBe(`${ORIGIN}/contact`)
    expect(seenHeaders['Idempotency-Key']).toBe('idem-001')
    expect(seenHeaders['If-Match']).toBe('"2"')
    expect('Cookie' in seenHeaders).toBe(false)
    expect('page_path' in seenBody).toBe(false)
    expect('extra_hack' in seenBody).toBe(false)
    expect((seenBody.payload as Record<string, unknown>).attachment).toBe(fileId)
    expect(calls).toHaveLength(1)
  })

  it('他站 Origin、无来源、维护态、跨站表单均把请求交给后端判定并原样返回后端真实码（无 BFF 前置兜底拦截）', async () => {
    const cases = [
      { origin: 'https://b.example.test', status: 403, code: 'ORIGIN_FORBIDDEN' },
      { origin: undefined, status: 403, code: 'ORIGIN_FORBIDDEN' }, // 无 Origin/Referer 直连
      { origin: ORIGIN, status: 409, code: 'SITE_UNAVAILABLE' }, // 维护/停用/未发布
      { origin: ORIGIN, status: 409, code: '01_003_FORM' },
      { origin: ORIGIN, status: 409, code: '01_004_REVISION' },
    ]
    for (const c of cases) {
      let backendCalled = 0
      const { fn, calls } = makeRouterFetch({
        [`POST /api/v1/public/forms/${FORM_A}/submissions`]: (_u, init) => {
          backendCalled++
          const h = init?.headers as Record<string, string>
          expect(h.Host).toBe(AUTHORITY)
          if (c.origin) expect(h.Origin).toBe(c.origin)
          return jsonResponse(c.status, { code: c.code, message: '后端判定返回' })
        },
      })
      const res = await submitPublicFormForSite(API, {
        authority: AUTHORITY, formId: FORM_A, originHeader: c.origin, idempotencyKey: 'k1',
        body: { revision: 1, payload: { phone: '13800138000' }, consent: true }, fetchImpl: fn,
      })
      expect(backendCalled).toBe(1) // BFF 不自行拦截，交由后端判定
      expect(calls.every((x) => x.url.pathname.includes('/submissions'))).toBe(true)
      expect(res.status).toBe(c.status)
      expect(res.body.code).toBe(c.code)
    }
  })

  it('缺少 Idempotency-Key 由后端返回 400 BAD_REQUEST 原样透传；422 errors 字段列表与 429 Retry-After 透传', async () => {
    const { fn } = makeRouterFetch({
      [`POST /api/v1/public/forms/${FORM_A}/submissions`]: (_u, init) => {
        const h = init?.headers as Record<string, string>
        if (!h['Idempotency-Key']) return jsonResponse(400, { code: 'BAD_REQUEST', message: '写操作必须携带 Idempotency-Key' })
        if (h['Idempotency-Key'] === 'k-429') return jsonResponse(429, { code: 'RATE_LIMIT', message: '频繁' }, { 'retry-after': '30' })
        return jsonResponse(422, { code: 'INVALID_FIELD', message: '业务参数校验失败', errors: [{ field: 'payload', message: '提交内容结构未通过校验', code: 'INVALID_FIELD' }] })
      },
    })
    const noKey = await submitPublicFormForSite(API, { authority: AUTHORITY, formId: FORM_A, body: { revision: 1, payload: {}, consent: true }, fetchImpl: fn })
    expect(noKey.status).toBe(400)
    expect(noKey.body.code).toBe('BAD_REQUEST')

    const invalid = await submitPublicFormForSite(API, { authority: AUTHORITY, formId: FORM_A, idempotencyKey: 'k-422', body: { revision: 1, payload: {}, consent: true }, fetchImpl: fn })
    expect(invalid.status).toBe(422)
    expect((invalid.body.errors as Array<Record<string, unknown>>)[0]).toEqual({ field: 'payload', message: '提交内容结构未通过校验' })

    const limited = await submitPublicFormForSite(API, { authority: AUTHORITY, formId: FORM_A, idempotencyKey: 'k-429', body: { revision: 1, payload: {}, consent: true }, fetchImpl: fn })
    expect(limited.status).toBe(429)
    expect(limited.retryAfter).toBe('30')

    const netFn = vi.fn(async () => { throw new Error('down') }) as unknown as typeof fetch
    const netErr = await submitPublicFormForSite(API, { authority: AUTHORITY, formId: FORM_A, idempotencyKey: 'k-net', body: {}, fetchImpl: netFn })
    expect(netErr.status).toBe(503)
    expect(netErr.body.code).toBe('UPSTREAM_UNAVAILABLE')
  })
})

describe('API-01-002 站内搜索代理（真实游标，不降级）', () => {
  it('透传 keyword/kind/cursor/limit 与 Host，解析 data.items + 顶层 page，不输出降级字段', async () => {
    const { fn } = makeRouterFetch({
      'GET /api/v1/public/search': (url, init) => {
        expect(url.searchParams.get('keyword')).toBe('协同')
        expect(url.searchParams.get('kind')).toBe('news')
        expect(url.searchParams.get('cursor')).toBe('o:3')
        expect(url.searchParams.get('limit')).toBe('3')
        expect((init?.headers as Record<string, string>).Host).toBe(AUTHORITY)
        return jsonResponse(200, {
          code: 'OK',
          data: { items: [{ title: '新闻A', path: '/news/a', excerpt: '摘要', kind: 'internal-ignore' }, { title: '恶意外链', path: 'https://evil.test/x', excerpt: 'x' }] },
          page: { has_more: true, next_cursor: 'o:6' },
        })
      },
    })
    const res = await searchPublicForSite(API, { host: 'a.example.test', authority: AUTHORITY, query: { keyword: '协同', kind: 'news', cursor: 'o:3', limit: '3' }, fetchImpl: fn })
    expect(res.status).toBe(200)
    const d = res.body.data as Record<string, unknown>
    expect('sourceNote' in d).toBe(false)
    expect('upstreamAvailable' in d).toBe(false)
    expect(d.has_more).toBe(true)
    expect(d.next_cursor).toBe('o:6')
    expect(d.items).toEqual([{ title: '新闻A', path: '/news/a', excerpt: '摘要' }])
  })

  it('01_002_KEYWORD、SITE_UNAVAILABLE、404 均如实透传，绝不回退快照检索', async () => {
    for (const [status, code] of [[422, '01_002_KEYWORD'], [409, 'SITE_UNAVAILABLE'], [404, 'NOT_FOUND'], [429, 'RATE_LIMIT']] as const) {
      const { fn, calls } = makeRouterFetch({
        'GET /api/v1/public/search': () => jsonResponse(status, { code, message: '上游错误' }),
      })
      const res = await searchPublicForSite(API, { host: 'a.example.test', authority: AUTHORITY, query: { keyword: code === '01_002_KEYWORD' ? '   ' : '产品' }, fetchImpl: fn })
      expect(res.status).toBe(status)
      expect(res.body.code).toBe(code)
      expect(calls).toHaveLength(1) // 绝无第二次快照兜底请求
    }
  })
})

describe('API-01-025 / 006~008 / 024 / 029 访客会话与咨询代理', () => {
  it('createPublicVisitorSession 透传 Cookie 中 hope_visitor（不带 hope_session）与幂等键，返回 setCookie 与 expires_at', async () => {
    const { fn, calls } = makeRouterFetch({
      'POST /api/v1/public/visitor-sessions': (_u, init) => {
        const h = init?.headers as Record<string, string>
        expect(h.Cookie).toBe('hope_visitor=vold')
        expect(h.Origin).toBe(ORIGIN)
        expect(h.Host).toBe(AUTHORITY)
        expect(h['Idempotency-Key']).toBe('vs-idem-1')
        expect(JSON.parse(String(init?.body))).toEqual({})
        return jsonResponse(200, { code: 'OK', data: { expires_at: '2026-12-26 00:00:00（UTC+8）' } }, { 'set-cookie': 'hope_visitor=vnew; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age=86400' })
      },
    })
    const res = await createPublicVisitorSession(API, {
      authority: AUTHORITY, originHeader: ORIGIN, cookie: 'hope_session=staff-x; hope_visitor=vold', idempotencyKey: 'vs-idem-1', fetchImpl: fn,
    })
    expect(res.status).toBe(200)
    expect(res.setCookie).toContain('hope_visitor=vnew')
    expect((res.body.data as Record<string, unknown>).expires_at).toBeTruthy()
    expect(calls).toHaveLength(1)

    const bad = makeRouterFetch({
      'POST /api/v1/public/visitor-sessions': () => jsonResponse(409, { code: 'SITE_UNAVAILABLE', message: '站点当前不可用' }),
    })
    const bRes = await createPublicVisitorSession(API, { authority: AUTHORITY, originHeader: ORIGIN, fetchImpl: bad.fn })
    expect(bRes.status).toBe(409)
    expect(bRes.body.code).toBe('SITE_UNAVAILABLE')
  })

  it('startPublicChat 直接调 /public/chats（不在 BFF 内部隐式建会话），只带 hope_visitor，真实错误码透传', async () => {
    const { fn, calls } = makeRouterFetch({
      'POST /api/v1/public/chats': (_u, init) => {
        const h = init?.headers as Record<string, string>
        expect(h.Cookie).toBe('hope_visitor=vtoken123')
        expect(h['Idempotency-Key']).toBe('chat-idem-1')
        const body = JSON.parse(String(init?.body))
        expect(body).toEqual({ path: '/service', contact: '13800138000' })
        expect('other' in body).toBe(false)
        return jsonResponse(200, { code: 'OK', data: { chat_id: CHAT_ID, mode: 'human' } })
      },
    })
    const res = await startPublicChat(API, {
      authority: AUTHORITY, originHeader: ORIGIN, cookie: 'hope_session=abc; hope_visitor=vtoken123',
      idempotencyKey: 'chat-idem-1', body: { path: '/service', contact: '13800138000', other: 'strip' }, fetchImpl: fn,
    })
    expect(res.status).toBe(200)
    expect((res.body.data as Record<string, unknown>).chat_id).toBe(CHAT_ID)
    expect(calls).toHaveLength(1)

    const err = makeRouterFetch({
      'POST /api/v1/public/chats': () => jsonResponse(401, { code: 'VISITOR_SESSION_REQUIRED', message: '访客会话不可用' }),
    })
    const eRes = await startPublicChat(API, { authority: AUTHORITY, body: { path: '/' }, fetchImpl: err.fn })
    expect(eRes.status).toBe(401)
    expect(eRes.body.code).toBe('VISITOR_SESSION_REQUIRED')
  })

  it('消息发送/拉取/会话版本透传幂等键、分页与真实错误码（01_007_CLOSED、01_008_CHAT_SCOPE）', async () => {
    const { fn } = makeRouterFetch({
      [`POST /api/v1/public/chats/${CHAT_ID}/messages`]: (_u, init) => {
        const h = init?.headers as Record<string, string>
        expect(h.Cookie).toBe('hope_visitor=vtok')
        const body = JSON.parse(String(init?.body))
        if (body.text === 'closed-trigger') return jsonResponse(409, { code: '01_007_CLOSED', message: '会话已结束' })
        expect(body).toEqual({ text: '你好', human: true })
        return jsonResponse(200, { code: 'OK', data: { seq: 3, mode: 'human' } })
      },
      [`GET /api/v1/public/chats/${CHAT_ID}/messages`]: (url) => {
        expect(url.searchParams.get('after_seq')).toBe('0')
        expect(url.searchParams.get('limit')).toBe('50')
        return jsonResponse(200, {
          code: 'OK',
          data: { items: [{ seq: 1, sender: 'visitor', text: '你好', sent_at: 't1' }, { seq: 2, sender: 'internal', text: '内部备注', sent_at: 't2' }] },
          page: { has_more: false, next_cursor: null },
        })
      },
      [`GET /api/v1/public/chats/${CHAT_ID}`]: () => jsonResponse(200, { code: 'OK', data: { id: CHAT_ID, mode: 'human', last_seq: 1 } }),
    })
    const okSend = await sendPublicChatMessage(API, { authority: AUTHORITY, chatId: CHAT_ID, body: { text: '你好', human: true }, idempotencyKey: 'm1', cookie: 'hope_visitor=vtok', fetchImpl: fn })
    expect(okSend.status).toBe(200)
    expect((okSend.body.data as Record<string, unknown>).seq).toBe(3)

    const closed = await sendPublicChatMessage(API, { authority: AUTHORITY, chatId: CHAT_ID, body: { text: 'closed-trigger' }, idempotencyKey: 'm2', cookie: 'hope_visitor=vtok', fetchImpl: fn })
    expect(closed.status).toBe(409)
    expect(closed.body.code).toBe('01_007_CLOSED')

    const pulled = await pullPublicChatMessages(API, { authority: AUTHORITY, chatId: CHAT_ID, query: { after_seq: '0', limit: '50' }, cookie: 'hope_visitor=vtok', fetchImpl: fn })
    expect(pulled.status).toBe(200)
    expect((pulled.body.data as Record<string, unknown>).items).toHaveLength(1) // internal 被过滤

    const ver = await fetchPublicChatVersion(API, { authority: AUTHORITY, chatId: CHAT_ID, cookie: 'hope_visitor=vtok', fetchImpl: fn })
    expect(ver.status).toBe(200)
  })

  it('fetchPublicChatSocket 如实透传 HTTP 426 01_024_REST_POLLING 与鉴权失败 401', async () => {
    const { fn } = makeRouterFetch({
      [`GET /api/v1/public/chats/${CHAT_ID}/socket`]: () => jsonResponse(426, { code: '01_024_REST_POLLING', message: 'WebSocket 未启用（B2 降级）' }),
    })
    const s = await fetchPublicChatSocket(API, { authority: AUTHORITY, chatId: CHAT_ID, cookie: 'hope_visitor=v', fetchImpl: fn })
    expect(s.status).toBe(426)
    expect(s.body.code).toBe('01_024_REST_POLLING')

    const unauth = makeRouterFetch({
      [`GET /api/v1/public/chats/${CHAT_ID}/socket`]: () => jsonResponse(401, { code: '01_024_SESSION', message: '访客会话失效' }),
    })
    const u = await fetchPublicChatSocket(API, { authority: AUTHORITY, chatId: CHAT_ID, fetchImpl: unauth.fn })
    expect(u.status).toBe(401)
    expect(u.body.code).toBe('01_024_SESSION')
  })
})

describe('API-01-026/027/028 访客附件代理', () => {
  it('initPublicUpload 校验二选一归属并透传 hope_visitor 与 Host/Origin，01_026_FILE 原样透传', async () => {
    const badFn = makeRouterFetch({})
    expect((await initPublicUpload(API, { authority: AUTHORITY, body: { name: 'a.pdf', size: 10, mime: 'application/pdf' }, fetchImpl: badFn.fn })).status).toBe(422)
    const both = await initPublicUpload(API, { authority: AUTHORITY, body: { form_id: FORM_A, conversation_id: CHAT_ID, name: 'a.pdf', size: 10, mime: 'application/pdf' }, fetchImpl: badFn.fn })
    expect(both.status).toBe(422)
    expect(both.body.code).toBe('01_026_FILE')
    expect(badFn.calls).toHaveLength(0)

    const { fn, calls } = makeRouterFetch({
      'POST /api/v1/public/uploads': (_u, init) => {
        const h = init?.headers as Record<string, string>
        expect(h.Cookie).toBe('hope_visitor=vtok')
        expect(h.Origin).toBe(ORIGIN)
        expect(JSON.parse(String(init?.body))).toEqual({ form_id: FORM_A, name: 'a.pdf', size: 10, mime: 'application/pdf' })
        return jsonResponse(200, { code: 'OK', data: { id: UPLOAD_ID, url: `/api/v1/public/uploads/${UPLOAD_ID}/complete`, expires_at: 'exp' } })
      },
    })
    const ok = await initPublicUpload(API, {
      authority: AUTHORITY, originHeader: ORIGIN, cookie: 'hope_session=x; hope_visitor=vtok', idempotencyKey: 'up-1',
      body: { form_id: FORM_A, name: 'a.pdf', size: 10, mime: 'application/pdf' }, fetchImpl: fn,
    })
    expect(ok.status).toBe(200)
    expect((ok.body.data as Record<string, unknown>).id).toBe(UPLOAD_ID)
    expect(calls).toHaveLength(1)

    const rejectFn = makeRouterFetch({
      'POST /api/v1/public/uploads': () => jsonResponse(422, { code: '01_026_FILE', message: '不接受该附件' }),
    })
    const rej = await initPublicUpload(API, { authority: AUTHORITY, body: { form_id: FORM_A, name: 'a.exe', size: 10, mime: 'application/octet-stream' }, fetchImpl: rejectFn.fn })
    expect(rej.status).toBe(422)
    expect(rej.body.code).toBe('01_026_FILE')
  })

  it('completePublicUpload 传 digest/content_base64/If-Match 与幂等键；resultPublicUpload 只认 ready=true + 合法 file_id', async () => {
    const { fn } = makeRouterFetch({
      [`POST /api/v1/public/uploads/${UPLOAD_ID}/complete`]: (_u, init) => {
        const h = init?.headers as Record<string, string>
        expect(h['If-Match']).toBe('"1"')
        expect(h['Idempotency-Key']).toBe('comp-1')
        expect(h.Cookie).toBe('hope_visitor=vtok')
        const body = JSON.parse(String(init?.body))
        expect(Object.keys(body).sort()).toEqual(['content_base64', 'digest'])
        return jsonResponse(200, { code: 'OK', data: { file_id: FILE_ID, status: 'ready' } })
      },
      [`GET /api/v1/public/uploads/${UPLOAD_ID}/result`]: () => jsonResponse(200, { code: 'OK', data: { ready: true, file_id: FILE_ID } }),
    })
    const c = await completePublicUpload(API, {
      authority: AUTHORITY, uploadId: UPLOAD_ID, body: { digest: 'a'.repeat(64), content_base64: 'aGk=', extra: 'drop' },
      idempotencyKey: 'comp-1', cookie: 'hope_visitor=vtok', fetchImpl: fn,
    })
    expect(c.status).toBe(200)
    expect((c.body.data as Record<string, unknown>).file_id).toBe(FILE_ID)

    const r = await resultPublicUpload(API, { authority: AUTHORITY, uploadId: UPLOAD_ID, cookie: 'hope_visitor=vtok', fetchImpl: fn })
    expect(r.body.data).toEqual({ ready: true, file_id: FILE_ID })

    const pendingFn = makeRouterFetch({
      [`GET /api/v1/public/uploads/${UPLOAD_ID}/result`]: () => jsonResponse(200, { code: 'OK', data: { ready: false } }),
      [`POST /api/v1/public/uploads/${UPLOAD_ID}/complete`]: () => jsonResponse(422, { code: '01_027_FILE', message: '附件不匹配' }),
    })
    const pr = await resultPublicUpload(API, { authority: AUTHORITY, uploadId: UPLOAD_ID, fetchImpl: pendingFn.fn })
    expect(pr.body.data).toEqual({ ready: false })
    const badC = await completePublicUpload(API, { authority: AUTHORITY, uploadId: UPLOAD_ID, body: { digest: 'b'.repeat(64) }, fetchImpl: pendingFn.fn })
    expect(badC.status).toBe(422)
    expect(badC.body.code).toBe('01_027_FILE')
  })
})

describe('G05 301/302 跳转解析与安全目标校验', () => {
  it('isSafeRedirectLocation 拒绝循环自指、协议相对外链与脚本/控制字符', () => {
    expect(isSafeRedirectLocation('/products', '/old-products')).toBe(true)
    expect(isSafeRedirectLocation('https://a.example.test/new', '/old')).toBe(true)
    expect(isSafeRedirectLocation('//evil.test/phish', '/old')).toBe(false)
    expect(isSafeRedirectLocation('/old-products', '/old-products')).toBe(false)
    expect(isSafeRedirectLocation('javascript:alert(1)', '/old')).toBe(false)
    expect(isSafeRedirectLocation('/ok\r\nX-Inject: 1', '/old')).toBe(false)
    expect(isSafeRedirectLocation('https://user:pw@evil.test/', '/old')).toBe(false)
  })

  it('resolvePublicRedirect 读取上游 301/302 Location（manual 不跟随），404 与其他状态不跳转', async () => {
    let sawManual = ''
    const { fn } = makeRouterFetch({
      'GET /api/v1/public/redirects': (url, init) => {
        sawManual = String(init?.redirect)
        expect((init?.headers as Record<string, string>).Host).toBe(AUTHORITY)
        const p = url.searchParams.get('path')
        if (p === '/301') return new Response('', { status: 301, headers: { Location: '/products', 'Cache-Control': 'no-store' } })
        if (p === '/302') return new Response('', { status: 302, headers: { Location: 'https://partner.example.test/x' } })
        return jsonResponse(404, { code: 'NOT_FOUND', message: 'not found' })
      },
    })
    expect(await resolvePublicRedirect(API, { authority: AUTHORITY, path: '/301', fetchImpl: fn })).toEqual({ status: 301, location: '/products' })
    expect(sawManual).toBe('manual')
    expect(await resolvePublicRedirect(API, { authority: AUTHORITY, path: '/302', fetchImpl: fn })).toEqual({ status: 302, location: 'https://partner.example.test/x' })
    expect((await resolvePublicRedirect(API, { authority: AUTHORITY, path: '/none', fetchImpl: fn })).status).toBe(404)
    expect((await resolvePublicRedirect(API, { authority: AUTHORITY, path: '//bad', fetchImpl: fn })).status).toBe(404)
  })
})

describe('其他公开代理与客户会话核验', () => {
  it('reportPublicVisit 转发来源头，未开放返回 202 accepted=false，参数错误 422', async () => {
    const { fn } = makeRouterFetch({
      'POST /api/v1/public/visits': (_u, init) => {
        expect((init?.headers as Record<string, string>).Origin).toBe(ORIGIN)
        return jsonResponse(404, { code: 'NOT_FOUND' })
      },
    })
    const res = await reportPublicVisit(API, { authority: AUTHORITY, originHeader: ORIGIN, body: { event_key: 'e1', path: '/', kind: 'visit' }, fetchImpl: fn })
    expect(res.status).toBe(202)
    const bad = await reportPublicVisit(API, { authority: AUTHORITY, body: { event_key: '', path: 'bad' }, fetchImpl: fn })
    expect(bad.status).toBe(422)
  })

  it('checkPortalSession 与 backendFetch 非 JSON 响应处理', async () => {
    const { fn, calls } = makeRouterFetch({
      'GET /api/v1/auth/me': () => jsonResponse(200, { code: 'OK', data: { realm: 'customer', customer_id: 'cust-1' } }),
    })
    const anon = await checkPortalSession(API, undefined, fn)
    expect((anon.body.data as Record<string, unknown>).authenticated).toBe(false)
    expect(calls).toHaveLength(0)

    const ok = await checkPortalSession(API, 'hope_session=tok-abc', fn)
    expect((ok.body.data as Record<string, unknown>).authenticated).toBe(true)

    const err = await backendFetch(API, '/x', { fetchImpl: vi.fn(async () => new Response('bad gateway', { status: 502 })) as unknown as typeof fetch })
    expect(err.status).toBe(502)
    expect(err.body).toBeNull()
  })
})
