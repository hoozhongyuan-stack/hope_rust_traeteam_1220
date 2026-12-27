import { afterEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import {
  buildKbDetailHead,
  buildKbListHead,
  describeKbError,
  extractProductOptionsFromRender,
  formatByteSize,
  formatKbDateTime,
  kbContextKey,
  kbRobotsForSearch,
  nextKbEpoch,
  normalizeKbAttachments,
  normalizeKbSearchQuery,
  parseContentDispositionFilename,
  prepareKbReaderBody,
  requestKbJson,
  sanitizeKbBodyHtml,
  splitSnippetHighlight,
  toKbErrorInput,
} from '#shared/utils/knowledge'
import { kbHttp } from '../../server/utils/knowledge-http'
import {
  createPublicKbFeedback,
  downloadPublicKbAttachment,
  readPublicKb,
  searchPublicKb,
} from '../../server/utils/knowledge-public'
import {
  createPortalKbFeedback,
  downloadPortalKbFile,
  getKbPortalCsrf,
  listKbPortalContexts,
  readPortalKb,
  searchPortalKb,
  switchKbPortalContext,
} from '../../server/utils/knowledge-portal'
import KbPortalContextBar from '../../app/components/knowledge/KbPortalContextBar.vue'
import KbReaderCard from '../../app/components/knowledge/KbReaderCard.vue'
import type { KbHttpImpl } from '../../server/utils/knowledge-http'
import type { KbReaderData } from '#shared/utils/knowledge'

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

const REV = '11111111-1111-4111-8111-111111111111'
const FILE = '22222222-2222-4222-8222-222222222222'
const USAGE = '33333333-3333-4333-8333-333333333333'
const BIND = '44444444-4444-4444-8444-444444444444'

function jres(status: number, body: unknown): { status: number; headers: Record<string, string>; buffer: Buffer } {
  return { status, headers: { 'content-type': 'application/json' }, buffer: Buffer.from(typeof body === 'string' ? body : JSON.stringify(body)) }
}

describe('补充：shared/utils/knowledge.ts 边界分支', () => {
  it('normalizeKbSearchQuery / kbRobotsForSearch 非字符串数组与筛选分支', () => {
    const r = normalizeKbSearchQuery({ query: [123 as unknown as string], limit: '20', module: 'm'.repeat(64) })
    expect(r.ok && !r.hasCriteria).toBe(true)
    const r2 = normalizeKbSearchQuery({ query: ['', 'second'], limit: '1' })
    expect(r2.ok && r2.hasCriteria).toBe(false)
    expect(kbRobotsForSearch({ rawQuery: { release_id: 'x' }, itemCount: 0, hasError: false })).toBe('noindex,follow')
    expect(kbRobotsForSearch({ rawQuery: { release_id: 'x' }, itemCount: 5, hasError: false })).toBe('noindex,follow')
    expect(kbRobotsForSearch({ rawQuery: { environment: 'prod' }, itemCount: 5, hasError: false })).toBe('noindex,follow')
    expect(kbRobotsForSearch({ rawQuery: { module: 'a' }, itemCount: 0, hasError: true })).toBe('noindex,follow')
  })

  it('正文 img URL 解析异常、data 图、非法协议与目录已有属性处理', () => {
    expect(sanitizeKbBodyHtml('<img src="http://[invalid">')).not.toContain('<img')
    expect(sanitizeKbBodyHtml('<img src="data:image/png;base64,AAA">')).not.toContain('<img')
    expect(sanitizeKbBodyHtml('<img src="ftp://kb.com/a.png">', { host: 'kb.com' })).not.toContain('<img')
    expect(sanitizeKbBodyHtml('<img src="/a.png" alt="描述" loading="lazy">')).toContain('loading="lazy"')
    expect(sanitizeKbBodyHtml('<img src="/a.png" alt="单引号">')).toContain('alt="单引号"')
    expect(sanitizeKbBodyHtml('<a href="tel:4008001234">电话</a>')).toContain('href="tel:4008001234"')
    expect(sanitizeKbBodyHtml('<a href="">空</a>')).toContain('空')
    const { html } = prepareKbReaderBody('<h2 class="x" id=old>带属性</h2>')
    expect(html).not.toContain('id=old')
    expect(splitSnippetHighlight('abc abc', 'ABC 超长不匹配词')).toHaveLength(3)
  })

  it('Head 无 origin 分支、formatByteSize/formatKbDateTime 边界、附件非对象数组容错', () => {
    const l = buildKbListHead({ siteName: '', origin: '', robots: 'noindex,follow', host: 'h.example' })
    expect(l.link).toEqual([])
    expect(l.meta.find((m) => m.property === 'og:url')).toBeUndefined()
    const d = buildKbDetailHead({ title: 't', body: '', siteName: 's', origin: '', revisionId: REV, available: true })
    expect(d.link).toEqual([])
    expect(d.meta.some((m) => m.name === 'description')).toBe(true)
    expect(formatByteSize(Number.NaN)).toBe('0 B')
    expect(formatByteSize(1024 * 1024 + 1024 * 512)).toBe('1.5 MB')
    expect(formatKbDateTime(undefined)).toBe('')
    expect(normalizeKbAttachments([null, 'str', { file_id: FILE, byte_size: 'x', name: '', title: '' }])).toEqual([
      { attachment_id: '', file_id: FILE, title: '', name: '未命名附件', media_type: '', byte_size: 0, binding_id: null, downloadable: false },
    ])
    expect(extractProductOptionsFromRender({ blocks: [null, { component: 'product_list', props: null }, { component: 'product_list', props: { items: [null, { id: REV, title: '无name有title' }] } }] })).toEqual([
      { id: REV, name: '无name有title' },
    ])
  })

  it('parseContentDispositionFilename、extractField 与 parseRetryAfter 多类型输入', () => {
    expect(parseContentDispositionFilename("filename*=utf-8''abc.pdf; filename=old.pdf", 'fb')).toBe('abc.pdf')
    expect(parseContentDispositionFilename('filename="a\\b.pdf"', 'fb')).toBe('a_b.pdf')
    expect(describeKbError({ status: 422, errors: [null, 'x', { field: 1 }, { field: 'detail' }] }, { api: '014' }).field).toBe('detail')
    expect(describeKbError({ status: 429, retryAfter: 5.2 }, { api: '070' }).retryAfterSecs).toBe(6)
    expect(describeKbError({ status: 429, retryAfter: 99999 }, { api: '070' }).retryAfterSecs).toBe(3600)
    expect(describeKbError({ status: 429, retryAfter: 'not-a-date' }, { api: '070' }).retryAfterSecs).toBe(60)
  })

  it('toKbErrorInput 状态为 0/负数回退默认、message 非字符串回退 Error.message', () => {
    expect(toKbErrorInput({ status: 0, data: {} }, 502).status).toBe(502)
    expect(toKbErrorInput({ status: -5, data: { message: 123 } }, 504).status).toBe(504)
    expect(toKbErrorInput(new Error('custom-msg')).message).toBe('custom-msg')
    expect(toKbErrorInput({ status: '422', data: 'str' }).status).toBe(422)
  })

  it('requestKbJson 默认 fetch 与数组 JSON 响应处理、非错误分支 describeKbError 覆盖', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => new Response('[1,2]', { status: 200 })))
    const r = await requestKbJson('/api/kb/test')
    expect(r.status).toBe(200)
    expect(r.body).toBeNull()

    expect(nextKbEpoch(1.5)).toBe(1)
    expect(kbContextKey({ customer_id: 'c' })).toBe('c||')
    expect(describeKbError({ status: 409, code: 'SITE_DISABLED' }, { api: '012' })).toMatchObject({ kind: 'site-unavailable' })
    expect(describeKbError({ status: 401, code: '' }, { api: '015', portal: true }).kind).toBe('login-required')
    expect(describeKbError({ status: 404, code: '' }, { api: '013' }).clearReader).toBe(true)
    expect(describeKbError({ status: 404, code: '' }, { api: '070' }).kind).toBe('file-hidden')
    expect(describeKbError({ status: 429, code: '' }, { api: '070' }).kind).toBe('rate-limited')
    expect(describeKbError({ status: 400, code: '11_014_USAGE_SCOPE' }, { api: '014' }).kind).toBe('usage-expired')
    expect(describeKbError({ status: 400, code: '11_017_USAGE_SCOPE' }, { api: '017', portal: true }).kind).toBe('usage-expired')
    expect(describeKbError({ status: 422, code: 'LOCAL_FILTER_INVALID', message: '筛选错' }, { api: '012' })).toMatchObject({ field: 'query', focusSearch: true })
    expect(describeKbError({ status: 0, code: '' }, { api: '012' }).status).toBe(503)
  })
})

describe('补充：knowledge-http / public / portal 异常分支', () => {
  it('defaultKbHttpImpl 对不支持的协议同步抛错与响应流中断均返回 transportError', async () => {
    const ftp = await kbHttp(undefined, { url: 'ftp://127.0.0.1:21/file', method: 'GET', headers: {} })
    expect(ftp.transportError).toBe(true)

    const http = await import('node:http')
    const srv = http.createServer((_req, res) => {
      res.writeHead(200, { 'Content-Type': 'application/octet-stream' })
      res.write('partial')
      res.socket?.destroy()
    })
    await new Promise<void>((r) => srv.listen(0, '127.0.0.1', () => r()))
    const port = (srv.address() as { port: number }).port
    const r = await kbHttp(undefined, { url: `http://127.0.0.1:${port}/`, method: 'GET', headers: {}, timeoutMs: 1000 })
    srv.close()
    expect(r.transportError).toBe(true)
  })

  it('公开 BFF：空 authority、referer 分支、默认字段、错误 errors 空数组', async () => {
    const calls: Array<Record<string, string>> = []
    const impl: KbHttpImpl = async (req) => {
      calls.push(req.headers)
      if (req.url.includes('/feedback')) return jres(200, { data: {} })
      if (req.url.includes('/revisions/')) return jres(200, { data: {} })
      return jres(200, { data: { items: [] }, page: {} })
    }
    const r1 = await readPublicKb('http://api:18101', { authority: '', revisionId: REV, httpImpl: impl })
    expect(r1.status).toBe(200)
    expect((r1.body.data as Record<string, unknown>).title).toBe('')
    expect(calls[0]!.Host).toBeUndefined()

    const fb = await createPublicKbFeedback('http://api:18101', { authority: '', refererHeader: 'http://a.local/help', body: { usage_id: USAGE, helpful: true }, httpImpl: impl })
    expect(fb.status).toBe(200)
    expect(fb.body.data).toEqual({ feedback_id: '' })
    expect(calls[1]!.Origin).toBeUndefined()
    expect(calls[1]!.Referer).toBe('http://a.local/help')

    const s = await searchPublicKb('http://api:18101', { authority: 'a', rawQuery: { query: 'ok', limit: '1.5' }, httpImpl: impl })
    expect(s.status).toBe(422)

    const e = await searchPublicKb('http://api:18101', { authority: 'a', rawQuery: { query: 'ok' }, httpImpl: async () => jres(500, { code: 'E500', message: ' ', errors: [] }) })
    expect(e.status).toBe(500)
    expect(e.body.message).toBeTruthy()
    expect(e.body.errors).toBeUndefined()

    // 上游 500 但带 JSON 信封时透传原始 500 而非伪装 503
    const e2 = await searchPublicKb('http://api:18101', { authority: 'a', rawQuery: { query: 'ok' }, httpImpl: async () => jres(503, { code: 'CUSTOM_BUSY', message: '忙' }) })
    expect(e2.status).toBe(503)
    expect(e2.body.code).toBe('CUSTOM_BUSY')

    const att = await downloadPublicKbAttachment('http://api:18101', { authority: 'a', revisionId: REV, fileId: FILE, rangeHeader: 'bad-range\r\ninject', httpImpl: impl })
    expect(att.status).toBe(200)
  })

  it('客户 BFF：各函数非客户拒绝、上游 401/500 带 JSON 与回退 message、errors 透传', async () => {
    const staffImpl: KbHttpImpl = async () => jres(200, { code: 'OK', data: { realm: 'staff' } })
    const noCookie = { cookieHeader: undefined }
    expect((await readPortalKb('http://a', { ...noCookie, revisionId: REV })).status).toBe(401)
    expect((await createPortalKbFeedback('http://a', { ...noCookie, csrfToken: 'c', body: {} })).status).toBe(401)
    expect((await getKbPortalCsrf('http://a', { cookieHeader: 'hope_session=t', httpImpl: staffImpl })).status).toBe(403)
    expect((await listKbPortalContexts('http://a', { cookieHeader: 'hope_session=t', httpImpl: staffImpl })).status).toBe(403)
    expect((await switchKbPortalContext('http://a', { ...noCookie, csrfToken: 'c', body: { member_id: USAGE } })).status).toBe(401)

    const custImpl = (upstream: (url: string) => ReturnType<typeof jres>): KbHttpImpl => async (req) => {
      if (req.url.endsWith('/api/v1/auth/me')) return jres(200, { code: 'OK', data: { realm: 'customer', member_id: USAGE, customer_id: FILE, site_id: null } })
      return upstream(req.url)
    }

    // 017 上游返回 401 映射 PORTAL_LOGIN_REQUIRED；500 带 JSON 原码透传
    const fb401 = await createPortalKbFeedback('http://a', { cookieHeader: 'hope_session=t', csrfToken: 'c', body: { usage_id: USAGE, helpful: true }, httpImpl: custImpl(() => jres(401, { code: 'UNAUTHORIZED' })) })
    expect(fb401.body.code).toBe('PORTAL_LOGIN_REQUIRED')
    const fb500 = await createPortalKbFeedback('http://a', { cookieHeader: 'hope_session=t', csrfToken: 'c', body: { usage_id: USAGE, helpful: true }, httpImpl: custImpl(() => jres(500, { code: 'E17', message: 'm', errors: [{ field: 'detail' }] })) })
    expect(fb500.status).toBe(500)
    expect(fb500.body.errors).toBeDefined()

    const s401 = await searchPortalKb('http://a', { cookieHeader: 'hope_session=t', rawQuery: { query: 'x' }, httpImpl: custImpl(() => jres(401, {})) })
    expect(s401.status).toBe(401)
    const s500 = await searchPortalKb('http://a', { cookieHeader: 'hope_session=t', rawQuery: { query: 'x' }, httpImpl: custImpl(() => jres(502, {})) })
    expect(s500.status).toBe(502)
    expect(s500.body.message).toBe('检索失败，请稍后重试')

    const r500 = await readPortalKb('http://a', { cookieHeader: 'hope_session=t', revisionId: REV, httpImpl: custImpl(() => jres(500, {})) })
    expect(r500.body.message).toBe('该资料当前不可查看')

    const csrfFail = await getKbPortalCsrf('http://a', { cookieHeader: 'hope_session=t', httpImpl: custImpl(() => jres(200, { data: { csrf: 123 } })) })
    expect(csrfFail.status).toBe(200)
    expect(csrfFail.body.message).toBe('获取防伪令牌失败')

    const ctxList = await listKbPortalContexts('http://a', { cookieHeader: 'hope_session=t', httpImpl: custImpl(() => jres(200, { data: { items: [{ member_id: USAGE, customer_id: FILE, company: 123 }, 'bad'] } })) })
    const items = (ctxList.body.data as { items: Array<{ company: string }> }).items
    expect(items[0]?.company).toBe('')
    expect(items[0] && (items[0] as Record<string, unknown>).host).toBe('')

    // 切上下文补取 csrf 接口失败
    const swBadCsrf: KbHttpImpl = async (req) => {
      if (req.url.endsWith('/api/v1/auth/me')) return jres(200, { code: 'OK', data: { realm: 'customer', member_id: USAGE } })
      if (req.url.endsWith('/portal/context')) return { status: 200, headers: { 'set-cookie': 'hope_session=nt; Path=/' }, buffer: Buffer.from('{"data":{}}') }
      return jres(500, {})
    }
    const swR = await switchKbPortalContext('http://a', { cookieHeader: 'hope_session=t', csrfToken: 'c', body: { member_id: USAGE }, httpImpl: swBadCsrf })
    expect(swR.status).toBe(502)

    // 15-010 206 分片与 500 带 message
    const f206 = await downloadPortalKbFile('http://a', { cookieHeader: 'hope_session=t', fileId: FILE, bindingId: BIND, httpImpl: custImpl(() => ({ status: 206, headers: { 'content-disposition': 'attachment; filename=a' }, buffer: Buffer.from('ab') })) })
    expect(f206.status).toBe(206)
    expect(f206.headers['Content-Disposition']).toContain('a')
    const f500 = await downloadPortalKbFile('http://a', { cookieHeader: 'hope_session=t', fileId: FILE, bindingId: BIND, httpImpl: custImpl(() => jres(503, 'not json')) })
    expect(f503status(f500.status)).toBe(true)
  })
})

function f503status(n: number): boolean {
  return n === 503
}

describe('补充：组件残余分支', () => {
  it('KbPortalContextBar：打开按钮、背景点击关闭、空 contexts 文案与 siteLabel 回退', async () => {
    const w = mount(KbPortalContextBar, { props: { contexts: [{ member_id: 'm', customer_id: 'c', company: 'C企', site_id: 's', host: 'code-x', current: true }], open: false } })
    await w.get('[data-test="kb-open-switcher"]').trigger('click')
    expect(w.emitted('openSwitcher')).toHaveLength(1)
    expect(w.get('[data-test="kb-current-site"]').text()).toContain('code-x')

    await w.setProps({ open: true, contexts: [] })
    expect(w.find('.kb-context-empty').exists()).toBe(true)
    await w.get('[data-test="kb-switcher-backdrop"]').trigger('click')
    expect(w.emitted('closeSwitcher')).toHaveLength(1)
  })

  function readerBase(over: Partial<KbReaderData> = {}): KbReaderData {
    return {
      title: '标题',
      body: '<p>正文</p>',
      attachments: [{ attachment_id: 'a', file_id: FILE, title: '', name: 'f.pdf', media_type: 'application/pdf', byte_size: 10, binding_id: null, downloadable: true }],
      usage_id: USAGE,
      revision_id: REV,
      ...over,
    }
  }

  it('KbReaderCard 公开残余分支：downloadable=false 内部拦截、500 无 message、usage 变化解锁、createObjectURL 缺失容错', async () => {
    const f = vi.fn()
      .mockResolvedValueOnce(new Response('plain fail', { status: 502 }))
      .mockResolvedValueOnce(new Response('PDF', { status: 200 }))
    const w = mount(KbReaderCard, { props: { mode: 'public', revisionId: REV, reader: readerBase(), fetchImpl: f as unknown as typeof fetch } })
    const vm = w.vm as unknown as { handlePublicDownload: (i: unknown) => Promise<void>; refreshUsageForFeedback: () => Promise<void> }
    const disabledAtt = { ...readerBase().attachments[0]!, downloadable: false }
    await vm.handlePublicDownload(disabledAtt)
    expect(f).not.toHaveBeenCalled()

    await vm.handlePublicDownload(readerBase().attachments[0])
    await flushPromises()
    expect(w.get('[data-test="kb-download-error"]').text()).toContain('附件下载失败')

    // URL.createObjectURL 缺失时不抛错也不显示异常
    Object.defineProperty(URL, 'createObjectURL', { value: undefined, configurable: true })
    await vm.handlePublicDownload(readerBase().attachments[0])
    await flushPromises()
    expect(w.find('[data-test="kb-download-success"]').exists()).toBe(true)

    // 提交成功后 props.reader usage_id 更新触发 watch 分支
    await w.get('[data-test="kb-feedback-helpful-yes"]').setValue(true)
    f.mockResolvedValueOnce(new Response(JSON.stringify({ data: { feedback_id: '11112222-x' } }), { status: 200 }))
    await w.get('[data-test="kb-feedback-submit"]').trigger('click')
    await flushPromises()
    await w.setProps({ reader: readerBase({ usage_id: 'bbbbbbbb-2222-4222-8222-222222222222' }) })
    await w.setProps({ reader: null })
    expect(w.find('[data-test="kb-reader-body"]').exists()).toBe(false)
  })

  it('KbReaderCard 客户附件 416→0字节、429、一般错误与网络异常分支', async () => {
    const f = vi.fn()
      .mockResolvedValueOnce(new Response('416', { status: 416 }))
      .mockResolvedValueOnce(new Response(new ArrayBuffer(0), { status: 200 }))
      .mockResolvedValueOnce(new Response(JSON.stringify({ code: '11_070_DOWNLOAD_LIMIT' }), { status: 429 }))
      .mockResolvedValueOnce(new Response('broken', { status: 500 }))
      .mockRejectedValueOnce(new Error('net'))

    const reader = readerBase({ attachments: [{ ...readerBase().attachments[0]!, binding_id: BIND }] })
    const w = mount(KbReaderCard, { props: { mode: 'portal', revisionId: REV, reader, fetchImpl: f as unknown as typeof fetch } })
    await w.get('[data-test="kb-portal-download-btn"]').trigger('click')
    await flushPromises()
    expect(w.get('[data-test="kb-download-error"]').text()).toBe('文件内容异常，请联系客服')

    await w.get('[data-test="kb-portal-download-btn"]').trigger('click')
    await flushPromises()
    expect(w.get('[data-test="kb-download-error"]').text()).toContain('下载请求过于频繁')

    // 用内部方法绕过 cooldown 直接覆盖后续分支
    const vm = w.vm as unknown as { handlePortalDownload: (i: unknown) => Promise<void> }
    await w.setProps({ contextEpoch: 1 })
    // contextEpoch 清空 cooldown 但不重置草稿之外状态
    f.mockClear()
    f.mockResolvedValueOnce(new Response('broken', { status: 500 }))
    await vm.handlePortalDownload(reader.attachments[0])
    await flushPromises()
    expect(w.get('[data-test="kb-download-error"]').text()).toContain('附件下载未完成')

    await vm.handlePortalDownload(reader.attachments[0])
    await flushPromises()
    expect(w.get('[data-test="kb-download-error"]').text()).toContain('网络异常，附件下载已中止')
  })
})
