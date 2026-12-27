import { describe, expect, it, vi } from 'vitest'
import {
  buildKbDetailHead,
  buildKbListHead,
  buildKbPortalDetailPath,
  buildKbPublicDetailPath,
  buildKbSearchHref,
  charCount,
  describeKbError,
  extractProductOptionsFromRender,
  formatByteSize,
  formatKbDateTime,
  isKbResponseCurrent,
  isKbUuid,
  isSafeKbReturnPath,
  kbContextKey,
  kbRobotsForSearch,
  nextKbEpoch,
  normalizeKbAttachments,
  normalizeKbSearchItems,
  normalizeKbSearchQuery,
  parseContentDispositionFilename,
  prepareKbReaderBody,
  requestKbJson,
  sanitizeKbBodyHtml,
  shouldResetKbForContext,
  splitSnippetHighlight,
  toKbErrorInput,
} from '#shared/utils/knowledge'

const UUID_A = '11111111-1111-4111-8111-111111111111'
const UUID_B = '22222222-2222-4222-8222-222222222222'

describe('REQ-11 UI-11-06/07 检索参数白名单与本地校验', () => {
  it('白名单透传合法参数并忽略 site_id/space_id/enterprise_id', () => {
    const r = normalizeKbSearchQuery({
      query: '  部署指南  ',
      product_id: UUID_A,
      limit: '50',
      environment: 'prod',
      module: 'ops',
      cursor: 'abc123',
      site_id: UUID_B,
      space_id: UUID_B,
      enterprise_id: UUID_B,
    })
    expect(r.ok).toBe(true)
    if (!r.ok) return
    expect(r.query).toEqual({ query: '部署指南', product_id: UUID_A, limit: '50', environment: 'prod', module: 'ops', cursor: 'abc123' })
    expect(r.rawQuery).toBe('部署指南')
    expect(r.hasCriteria).toBe(true)
    expect(r.hasFilterParams).toBe(true)
    expect(r.ignoredParams.sort()).toEqual(['enterprise_id', 'site_id', 'space_id'])
  })

  it('空关键词不调后端（hasCriteria=false），product_id 单独传入不视为完整检索', () => {
    const r = normalizeKbSearchQuery({ query: '   ', product_id: UUID_A })
    expect(r.ok).toBe(true)
    if (r.ok) {
      expect(r.hasCriteria).toBe(false)
      expect(r.query).toEqual({})
    }
    const empty = normalizeKbSearchQuery({})
    expect(empty.ok && empty.hasCriteria).toBe(false)
  })

  it('超长 120 码点（含 emoji 按码点计）、坏 UUID、坏 limit、坏游标均本地拒绝', () => {
    const longEmoji = '😀'.repeat(121)
    const r1 = normalizeKbSearchQuery({ query: longEmoji })
    expect(r1.ok).toBe(false)
    if (!r1.ok) expect(r1.code).toBe('LOCAL_SEARCH_TOO_LONG')
    const r2 = normalizeKbSearchQuery({ query: 'ok', product_id: 'not-uuid' })
    expect(r2.ok).toBe(false)
    const r3 = normalizeKbSearchQuery({ query: 'ok', limit: '0' })
    expect(r3.ok).toBe(false)
    expect(normalizeKbSearchQuery({ query: 'ok', limit: '101' }).ok).toBe(false)
    expect(normalizeKbSearchQuery({ query: 'ok', limit: 'abc' }).ok).toBe(false)
    expect(normalizeKbSearchQuery({ query: 'ok', cursor: 'bad cursor' }).ok).toBe(false)
    expect(normalizeKbSearchQuery({ query: 'ok', cursor: 'x'.repeat(513) }).ok).toBe(false)
    expect(normalizeKbSearchQuery({ query: 'ok', environment: 'e'.repeat(65) }).ok).toBe(false)
    expect(normalizeKbSearchQuery({ query: ['arr', 'second'] as unknown }).ok).toBe(true)
  })

  it('robots 规则：默认首页 index,follow，带关键词/筛选/错误/空结果 noindex,follow', () => {
    expect(kbRobotsForSearch({ rawQuery: {}, itemCount: 0, hasError: false })).toBe('index,follow')
    expect(kbRobotsForSearch({ rawQuery: { query: 'abc' }, itemCount: 3, hasError: false })).toBe('noindex,follow')
    expect(kbRobotsForSearch({ rawQuery: { cursor: 'abc' }, itemCount: 0, hasError: false })).toBe('noindex,follow')
    expect(kbRobotsForSearch({ rawQuery: {}, itemCount: 0, hasError: true })).toBe('noindex,follow')
    expect(kbRobotsForSearch({ rawQuery: { product_id: UUID_A }, itemCount: 0, hasError: false })).toBe('noindex,follow')
    expect(kbRobotsForSearch({ rawQuery: {}, itemCount: 0, hasError: false })).toBe('index,follow')
    expect(isKbUuid(UUID_A)).toBe(true)
    expect(isKbUuid('x')).toBe(false)
  })

  it('路径与返回链接安全性', () => {
    expect(isSafeKbReturnPath('/help?query=a')).toBe(true)
    expect(isSafeKbReturnPath('/help/revisions/' + UUID_A)).toBe(true)
    expect(isSafeKbReturnPath('//evil.com/help')).toBe(false)
    expect(isSafeKbReturnPath('/help/../portal')).toBe(false)
    expect(isSafeKbReturnPath('/portal')).toBe(false)
    expect(isSafeKbReturnPath(123)).toBe(false)
    expect(isSafeKbReturnPath('/help\\evil')).toBe(false)
    expect(buildKbPublicDetailPath(UUID_A)).toBe(`/help/revisions/${UUID_A}`)
    expect(buildKbPublicDetailPath('bad')).toBe('/help')
    expect(buildKbPortalDetailPath(UUID_B)).toBe(`/portal/help/revisions/${UUID_B}`)
    expect(buildKbPortalDetailPath('bad')).toBe('/portal/help')
    expect(buildKbSearchHref('/portal/help', { query: 'a b', site_id: UUID_A })).toBe('/portal/help?query=a+b')
    expect(buildKbSearchHref('/other', {})).toBe('/help')
    expect(charCount('😀😀a')).toBe(3)
  })
})

describe('REQ-11 摘要高亮与正文二次清洗', () => {
  it('snippet 纯文本分段高亮，大小写不敏感，不返回 HTML 字符串', () => {
    const segs = splitSnippetHighlight('Hello WORLD hello', 'hello world')
    expect(segs.map((s) => s.text).join('')).toBe('Hello WORLD hello')
    expect(segs.filter((s) => s.hit).map((s) => s.text)).toEqual(['Hello', 'WORLD', 'hello'])
    expect(splitSnippetHighlight('<b>abc</b>', 'abc')).toEqual([
      { text: '<b>', hit: false },
      { text: 'abc', hit: true },
      { text: '</b>', hit: false },
    ])
    expect(splitSnippetHighlight('', 'a')).toEqual([])
    expect(splitSnippetHighlight('plain', '  ')).toEqual([{ text: 'plain', hit: false }])
    expect(splitSnippetHighlight(null, 'x')).toEqual([])
    const long = splitSnippetHighlight('a '.repeat(400), 'a')
    expect(long.length).toBeLessThanOrEqual(201)
  })

  it('正文清洗：去脚本/事件/h1，图片限本站加 no-referrer，a 强制 rel 并拦截内部接口链接', () => {
    const dirty = [
      '<h1>内部大标题</h1>',
      '<script>window.__xss=1</script>',
      '<p onclick="alert(1)">正文</p>',
      '<img src="/uploads/ok.png" onerror="alert(1)">',
      '<img src="https://kb.example.com/a.png">',
      '<img src="https://evil.example.com/a.png">',
      '<img src="https://kb.example.com:13000/b.png">',
      '<img src="/api/v1/staff/files/1">',
      '<a href="https://external.example.com/page">外链</a>',
      '<a href="/help">内链</a>',
      '<a href="/api/v1/internal/secret">内部接口</a>',
      '<a href="javascript:alert(1)">脚本链接</a>',
    ].join('')
    const html = sanitizeKbBodyHtml(dirty, { host: 'kb.example.com' })
    expect(html).not.toContain('<script')
    expect(html).not.toContain('onclick')
    expect(html).not.toContain('onerror')
    expect(html).not.toContain('<h1')
    expect(html).toContain('<p>内部大标题</p>')
    expect(html).toContain('src="/uploads/ok.png"')
    expect(html).toContain('src="https://kb.example.com/a.png"')
    expect(html).not.toContain('evil.example.com')
    expect(html).toContain('kb.example.com:13000/b.png')
    expect(html).not.toContain('/api/v1/staff/')
    expect(html).toContain('referrerpolicy="no-referrer"')
    expect(html).toContain('rel="noopener noreferrer nofollow"')
    expect(html).toContain('target="_blank"')
    expect(html).not.toContain('href="/api/v1/internal/')
    expect(html).not.toContain('javascript:')
    expect(sanitizeKbBodyHtml('', {})).toBe('')
    expect(sanitizeKbBodyHtml('//evil.com', {})).toBe('//evil.com')
    expect(sanitizeKbBodyHtml('<img src="/ok">')).toContain('src="/ok"')
    expect(sanitizeKbBodyHtml('<img src="https://other.com/a.png">')).not.toContain('<img')
  })

  it('H2/H3 目录提取生成稳定锚点并过滤空标题', () => {
    const { html, toc } = prepareKbReaderBody('<h2>第一章</h2><p>内容</p><h3>1.1 小节</h3><h3> </h3><h2 id="old">第二章</h2>')
    expect(toc).toEqual([
      { id: 'kb-sec-1', text: '第一章', level: 2 },
      { id: 'kb-sec-2', text: '1.1 小节', level: 3 },
      { id: 'kb-sec-3', text: '第二章', level: 2 },
    ])
    expect(html).toContain('id="kb-sec-3"')
    expect(html).not.toContain('id="old"')
  })
})

describe('REQ-11 SEO、附件投影、格式化与错误映射', () => {
  it('SEO Head：列表与详情 canonical、og、不可用页 noindex,nofollow', () => {
    const l = buildKbListHead({ siteName: '测试站点', origin: 'https://kb.example.com/', robots: 'index,follow', host: 'kb.example.com' })
    expect(l.title).toContain('测试站点')
    expect(l.link[0]).toEqual({ rel: 'canonical', href: 'https://kb.example.com/help' })
    expect(l.meta.some((m) => m.name === 'robots' && m.content === 'index,follow')).toBe(true)

    const d = buildKbDetailHead({ title: '部署说明', body: '<p>正文摘要</p>', siteName: '测试站点', origin: 'https://kb.example.com', revisionId: UUID_A, available: true })
    expect(d.title).toBe('部署说明 - 测试站点')
    expect(d.link[0]?.href).toBe(`https://kb.example.com/help/revisions/${UUID_A}`)
    expect(d.meta.some((m) => m.property === 'og:type' && m.content === 'article')).toBe(true)

    const un = buildKbDetailHead({ title: '', body: '', siteName: '测试站点', origin: 'bad origin', revisionId: 'bad', available: false })
    expect(un.meta[0]).toEqual({ name: 'robots', content: 'noindex,nofollow' })
    expect(un.link).toEqual([])
    const noOrigin = buildKbDetailHead({ title: 'A', body: '', siteName: '', origin: 'javascript:x', revisionId: UUID_A, available: true })
    expect(noOrigin.link).toEqual([])
  })

  it('附件与结果白名单投影、大小与北京时间格式化、文件 disposition 解析', () => {
    const at = normalizeKbAttachments([
      { attachment_id: 'a1', file_id: UUID_A, name: '手册.pdf', byte_size: 2048, binding_id: null, downloadable: true, secret: 'x' },
      { file_id: 'bad', name: '丢弃' },
      'not-obj',
      { file_id: UUID_B, title: '用标题', byte_size: -5, downloadable: false },
    ])
    expect(at).toHaveLength(2)
    expect(at[0]).not.toHaveProperty('secret')
    expect(at[0]?.binding_id).toBeNull()
    expect(at[1]).toMatchObject({ name: '用标题', byte_size: 0, downloadable: false })
    expect(normalizeKbAttachments('x')).toEqual([])

    const items = normalizeKbSearchItems([{ revision_id: UUID_A, title: 'A', snippet: 'S', extra: 1 }, { revision_id: 'bad' }, null])
    expect(items).toEqual([{ revision_id: UUID_A, title: 'A', snippet: 'S' }])
    expect(normalizeKbSearchItems(null)).toEqual([])

    expect(formatByteSize(500)).toBe('500 B')
    expect(formatByteSize(1536)).toBe('2 KB')
    expect(formatByteSize(2 * 1024 * 1024)).toBe('2 MB')
    expect(formatByteSize(2.5 * 1024 * 1024)).toBe('2.5 MB')
    expect(formatByteSize(-1)).toBe('0 B')

    expect(formatKbDateTime('2026-12-27T02:00:00Z')).toBe('2026-12-27 10:00:00+08:00')
    expect(formatKbDateTime('invalid')).toBe('')
    expect(formatKbDateTime(null)).toBe('')

    expect(parseContentDispositionFilename("attachment; filename*=UTF-8''%E6%89%8B%E5%86%8C.pdf", 'f')).toBe('手册.pdf')
    expect(parseContentDispositionFilename('attachment; filename="a.pdf"', 'f')).toBe('a.pdf')
    expect(parseContentDispositionFilename('filename*=UTF-8\'\'%E0%A4%A', 'a/b')).toBe('a_b')
    expect(parseContentDispositionFilename(null, '')).toBe('附件下载')
  })

  it('产品下拉仅从公开 product_list UUID 提取，模块 07 无版本下拉数据', () => {
    const opts = extractProductOptionsFromRender({
      blocks: [
        { component: 'hero', props: {} },
        { component: 'product_list', props: { items: [
          { id: UUID_A, name: '产品A' },
          { product_id: UUID_B, name: '产品B' },
          { id: UUID_A, name: '产品A重复' },
          { id: 'slug-only', name: '无UUID产品' },
          { id: '99999999-9999-4999-8999-999999999999', name: '下架产品', status: 'off_shelf' },
          { id: UUID_A, name: '' },
        ] } },
        { component: 'product_library', props: { products: [{ id: '33333333-3333-4333-8333-333333333333', title: '库产品' }] } },
      ],
    })
    expect(opts.map((o) => o.id)).toEqual([UUID_A, UUID_B, '33333333-3333-4333-8333-333333333333'])
    expect(extractProductOptionsFromRender(null)).toEqual([])
    expect(extractProductOptionsFromRender({ blocks: 'bad' })).toEqual([])
    expect(extractProductOptionsFromRender({ blocks: [{ component: 'product_list', props: {} }] })).toEqual([])
  })

  it('describeKbError 覆盖边界错误码与业务分类', () => {
    expect(describeKbError({ status: 403, code: 'ORIGIN_FORBIDDEN' }, { api: '012' })).toMatchObject({ status: 404, kind: 'forbidden', title: '站点未开通' })
    expect(describeKbError({ status: 409, code: 'SITE_UNAVAILABLE', message: '站点停用' }, { api: '012' })).toMatchObject({ status: 503, kind: 'site-unavailable' })
    expect(describeKbError({ status: 401, code: 'PORTAL_LOGIN_REQUIRED' }, { api: '015', portal: true })).toMatchObject({ status: 401, kind: 'login-required', clearReader: true })
    expect(describeKbError({ status: 422, code: '11_013_KB_UNAVAILABLE' }, { api: '013' })).toMatchObject({ status: 404, kind: 'unavailable', clearReader: true })
    expect(describeKbError({ status: 422, code: '11_016_KB_UNAVAILABLE' }, { api: '016' })).toMatchObject({ status: 422, clearReader: true, title: '该资料当前不可查看' })
    expect(describeKbError({ status: 422, code: '11_014_USAGE_SCOPE' }, { api: '014' })).toMatchObject({ kind: 'usage-expired', refreshReader: true })
    expect(describeKbError({ status: 422, code: '11_017_USAGE_SCOPE' }, { api: '017' })).toMatchObject({ kind: 'usage-expired', title: '反馈凭证已失效或与当前阅读/站点不匹配' })
    expect(describeKbError({ status: 404, code: '11_070_FILE_HIDDEN' }, { api: '070' })).toMatchObject({ kind: 'file-hidden' })
    expect(describeKbError({ status: 429, code: '11_070_DOWNLOAD_LIMIT', retryAfter: '15' }, { api: '070' })).toMatchObject({ kind: 'rate-limited', retryAfterSecs: 15 })
    expect(describeKbError({ status: 429, code: '11_070_DOWNLOAD_LIMIT' }, { api: '070' }).retryAfterSecs).toBe(60)
    const futureHttpDate = new Date(Date.now() + 20000).toUTCString()
    expect(describeKbError({ status: 429, retryAfter: futureHttpDate }, { api: '070' }).retryAfterSecs).toBeGreaterThan(0)
    expect(describeKbError({ status: 429, retryAfter: '-1' }, { api: '070' }).retryAfterSecs).toBe(60)
    expect(describeKbError({ status: 422, code: '11_012_CURSOR' }, { api: '012' })).toMatchObject({ kind: 'validation', title: '分页位置已失效' })
    expect(describeKbError({ status: 422, code: '11_015_SEARCH_EMPTY' }, { api: '015' })).toMatchObject({ kind: 'empty-input', focusSearch: true })
    expect(describeKbError({ status: 422, code: 'INVALID_FIELD', errors: [{ field: 'query', message: 'x' }] }, { api: '012' })).toMatchObject({ field: 'query', focusSearch: true })
    expect(describeKbError({ status: 422, code: '11_012_FILTER' }, { api: '012' }).kind).toBe('validation')
    expect(describeKbError({ status: 403, code: 'CSRF_FAILED' }, { api: '017' })).toMatchObject({ kind: 'usage-expired', refreshReader: true })
    expect(describeKbError({ status: 403, code: 'CSRF_REQUIRED' }, { api: '017' })).toMatchObject({ kind: 'validation', retryable: true })
    expect(describeKbError({ status: 503, code: 'UPSTREAM_UNAVAILABLE' }, { api: '013' })).toMatchObject({ kind: 'network', retryable: true })
    expect(describeKbError({ status: 503, code: '' }, { api: '070' })).toMatchObject({ kind: 'network', title: '附件下载服务连接异常' })
    expect(describeKbError({ status: 403, code: 'FORBIDDEN' }, { api: '012' })).toMatchObject({ kind: 'forbidden' })
    expect(describeKbError({ status: 500, code: 'ERR' }, { api: '012' }).retryable).toBe(true)
  })

  it('上下文 epoch 与慢响应防覆盖纯函数', () => {
    expect(nextKbEpoch(3)).toBe(4)
    expect(nextKbEpoch(-1)).toBe(1)
    expect(kbContextKey({ customer_id: 'c1', member_id: 'm1', site_id: 's1' })).toBe('c1|m1|s1')
    expect(kbContextKey(null)).toBeNull()
    expect(kbContextKey({})).toBeNull()
    expect(shouldResetKbForContext('a', 'b')).toBe(true)
    expect(shouldResetKbForContext(null, 'b')).toBe(false)
    expect(shouldResetKbForContext('a', 'a')).toBe(false)
    expect(isKbResponseCurrent({ reqEpoch: 1, curEpoch: 1, reqCustomerId: 'c1', curCustomerId: 'c1' })).toBe(true)
    expect(isKbResponseCurrent({ reqEpoch: 1, curEpoch: 2, reqCustomerId: 'c1', curCustomerId: 'c1' })).toBe(false)
    expect(isKbResponseCurrent({ reqEpoch: 1, curEpoch: 1, reqCustomerId: 'c1', curCustomerId: 'c2' })).toBe(false)
    expect(isKbResponseCurrent({ reqEpoch: 1, curEpoch: 1, reqCustomerId: null, curCustomerId: null, aborted: true })).toBe(false)
  })
})

describe('REQ-11 requestKbJson 与 toKbErrorInput', () => {
  it('requestKbJson 处理 JSON、非 JSON、网络异常与 AbortError', async () => {
    const mockFetch = vi.fn(async (_url: string | URL | Request, _init?: RequestInit) => new Response(JSON.stringify({ code: 'OK', data: { a: 1 } }), { status: 200, headers: { 'Retry-After': '5' } })) as unknown as typeof fetch
    const ok = await requestKbJson('https://a.test/x', { method: 'POST', headers: { 'X-T': '1' }, body: '{}' }, mockFetch)
    expect(ok.status).toBe(200)
    expect(ok.retryAfter).toBe('5')
    expect(ok.body?.code).toBe('OK')

    const badJsonFetch = vi.fn(async () => new Response('<html>bad gateway</html>', { status: 502 })) as unknown as typeof fetch
    const bad = await requestKbJson('https://a.test/x', {}, badJsonFetch)
    expect(bad.status).toBe(502)
    expect(bad.body).toBeNull()

    const netFail = vi.fn(async () => { throw new TypeError('fetch failed') }) as unknown as typeof fetch
    const net = await requestKbJson('https://a.test/x', {}, netFail)
    expect(net.status).toBe(503)
    expect(net.body?.code).toBe('NETWORK_ERROR')

    const abort = vi.fn(async () => { const e = new Error('aborted'); e.name = 'AbortError'; throw e }) as unknown as typeof fetch
    await expect(requestKbJson('https://a.test/x', {}, abort)).rejects.toThrow('aborted')
  })

  it('toKbErrorInput 提取 ofetch 错误结构与普通异常', () => {
    const ofetchErr = { status: 422, data: { code: '11_012_SEARCH_EMPTY', message: '空', errors: [{ field: 'query' }] } }
    expect(toKbErrorInput(ofetchErr)).toMatchObject({ status: 422, code: '11_012_SEARCH_EMPTY', errors: [{ field: 'query' }] })
    expect(toKbErrorInput({ response: { status: 404, _data: { code: 'NF', message: 'm' } } })).toMatchObject({ status: 404, code: 'NF' })
    expect(toKbErrorInput(new Error('boom'))).toMatchObject({ status: 503, message: 'boom' })
    expect(toKbErrorInput(null)).toMatchObject({ status: 503 })
  })
})
