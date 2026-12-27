import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import KbSearchBox from '../../app/components/knowledge/KbSearchBox.vue'
import KbResultList from '../../app/components/knowledge/KbResultList.vue'
import KbReaderCard from '../../app/components/knowledge/KbReaderCard.vue'
import { describeKbError, type KbReaderData } from '../../shared/utils/knowledge'

const REV_A = '11111111-1111-4111-8111-111111111111'
const REV_B = '22222222-2222-4222-8222-222222222222'
const FILE_A = '33333333-3333-4333-8333-333333333333'
const USAGE_1 = 'aaaaaaaa-1111-4111-8111-111111111111'
const USAGE_2 = 'bbbbbbbb-2222-4222-8222-222222222222'

let clickSpy: ReturnType<typeof vi.spyOn>

beforeEach(() => {
  clickSpy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {})
  Object.defineProperty(URL, 'createObjectURL', { value: vi.fn(() => 'blob:mock'), configurable: true })
  Object.defineProperty(URL, 'revokeObjectURL', { value: vi.fn(), configurable: true })
  window.scrollTo = vi.fn() as unknown as typeof window.scrollTo
})

afterEach(() => {
  clickSpy.mockRestore()
  vi.useRealTimers()
  vi.restoreAllMocks()
})

function makeReader(overrides: Partial<KbReaderData> = {}): KbReaderData {
  return {
    title: '公开部署指南',
    body: '<h2>环境准备</h2><p>正文段落</p><h3>软件依赖</h3><p>依赖说明</p>',
    attachments: [{ attachment_id: 'at1', file_id: FILE_A, title: '规格书', name: '规格书.pdf', media_type: 'application/pdf', byte_size: 2048, binding_id: null, downloadable: true }],
    usage_id: USAGE_1,
    revision_id: REV_A,
    ...overrides,
  }
}

function jsonResponse(status: number, body: unknown, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json', ...headers } })
}

describe('KbSearchBox（UI-11-06 / UI-11-07）', () => {
  it('公开模式渲染原生 GET 表单、无 release_id 下拉，空词拦截不发 search', async () => {
    const w = mount(KbSearchBox, { props: { products: [{ id: REV_B, name: '产品B' }] } })
    expect(w.find('form').attributes('method')).toBe('get')
    expect(w.find('form').attributes('action')).toBe('/help')
    expect(w.html()).not.toContain('release_id')
    expect(w.find('select').exists()).toBe(true)

    await w.get('[data-test="kb-query-input"]').setValue('   ')
    await w.get('form').trigger('submit')
    expect(w.find('[data-test="kb-search-error"]').text()).toContain('请输入检索关键词')
    expect(w.emitted('search')).toBeUndefined()

    await w.get('[data-test="kb-query-input"]').setValue('😀'.repeat(121))
    await w.get('form').trigger('submit')
    expect(w.find('[data-test="kb-search-error"]').text()).toContain('120')
    expect(w.emitted('search')).toBeUndefined()

    await w.get('[data-test="kb-query-input"]').setValue('部署')
    await w.get('[data-test="kb-product-select"]').setValue(REV_B)
    await w.get('form').trigger('submit')
    expect(w.emitted('search')).toEqual([[{ query: '部署', product_id: REV_B }]])
    expect(w.find('[data-test="kb-search-error"]').exists()).toBe(false)

    await w.get('[data-test="kb-search-reset"]').trigger('click')
    expect(w.emitted('reset')).toHaveLength(1)
    expect((w.get('[data-test="kb-query-input"]').element as HTMLInputElement).value).toBe('')
  })

  it('客户模式阻止原生提交走 search 事件，无产品时隐藏下拉，watch 同步 props', async () => {
    const w = mount(KbSearchBox, { props: { portal: true, initialQuery: '初始', error: '后端提示' } })
    expect(w.find('select').exists()).toBe(false)
    expect(w.get('[data-test="kb-search-error"]').text()).toBe('后端提示')
    await w.get('form').trigger('submit')
    expect(w.emitted('search')).toEqual([[{ query: '初始', product_id: '' }]])
    await w.setProps({ initialQuery: '新词', loading: true })
    expect((w.get('[data-test="kb-query-input"]').element as HTMLInputElement).value).toBe('新词')
    expect(w.get('[data-test="kb-search-submit"]').attributes('disabled')).toBeDefined()
    const exposed = w.vm as unknown as { focusInput: () => void }
    expect(() => exposed.focusInput()).not.toThrow()
  })
})

describe('KbResultList（真实内链与纯文本 mark 高亮）', () => {
  const items = [
    { revision_id: REV_A, title: '安装部署说明', snippet: '本文讲解部署步骤与脚本安全' },
    { revision_id: REV_B, title: '升级指南', snippet: '<img src=x onerror=alert(1)> 部署升级' },
  ]

  it('真实 <a href> 内链，snippet 用 <mark> 高亮且绝不渲染 HTML', async () => {
    const w = mount(KbResultList, { props: { items, query: '部署', mode: 'results', hasMore: true, nextCursor: 'c2', nextPageHref: '/help?query=%E9%83%A8%E7%BD%B2&cursor=c2' } })
    const links = w.findAll('[data-test="kb-result-link"]')
    expect(links[0]?.attributes('href')).toBe(`/help/revisions/${REV_A}`)
    expect(w.findAll('mark').map((m) => m.text())).toContain('部署')
    expect(w.html()).not.toContain('<img src=x')
    expect(w.findAll('[data-test="kb-result-snippet"]')[1]!.text()).toContain('<img')
    expect(w.find('a[href="*binding_id"]').exists()).toBe(false)
    expect(w.get('[data-test="kb-next-page-link"]').attributes('href')).toContain('cursor=c2')
    expect(w.text()).not.toMatch(/共\s*\d+\s*条/)
  })

  it('区分引导空态、零结果空态与错误态，emit loadMore/open/reset/retry', async () => {
    const idle = mount(KbResultList, { props: { mode: 'idle' } })
    expect(idle.find('[data-test="kb-results-idle"]').exists()).toBe(true)
    expect(idle.find('[data-test="kb-results-empty"]').exists()).toBe(false)

    const empty = mount(KbResultList, { props: { items, query: 'x', mode: 'results' } })
    await empty.setProps({ items: [], mode: 'empty' })
    expect(empty.get('[data-test="kb-results-empty"]').text()).toContain('在公开帮助文档中未找到匹配内容')
    await empty.get('[data-test="kb-empty-reset"]').trigger('click')
    expect(empty.emitted('reset')).toHaveLength(1)

    const portalEmpty = mount(KbResultList, { props: { portal: true, mode: 'empty' } })
    expect(portalEmpty.get('[data-test="kb-results-empty"]').text()).toContain('在当前企业可查看范围内未找到匹配资料')
    expect(portalEmpty.find('a').attributes('href')).toBe('/portal/tickets/new')
    expect(portalEmpty.get('[data-test="kb-empty-consult-link"]').attributes('href')).toBe('/portal/tickets/new')

    const err = mount(KbResultList, { props: { mode: 'error', errorTitle: '服务暂时不可用', errorHint: '稍后重试' } })
    await err.get('[data-test="kb-search-retry"]').trigger('click')
    expect(err.emitted('retry')).toHaveLength(1)

    const results = mount(KbResultList, { props: { items, query: '部署', mode: 'results', hasMore: true, nextCursor: 'c2' } })
    await results.get('[data-test="kb-result-link"]').trigger('click')
    expect(results.emitted('open')?.[0]?.[0]).toMatchObject({ revision_id: REV_A })
    await results.get('[data-test="kb-load-more"]').trigger('click')
    expect(results.emitted('loadMore')).toHaveLength(1)
    await results.setProps({ loadingMore: true })
    expect(results.get('[data-test="kb-load-more"]').attributes('disabled')).toBeDefined()
    await results.setProps({ loading: true, mode: 'idle', contextNotice: '已切换' })
    expect(results.find('[data-test="kb-context-notice"]').text()).toBe('已切换')
    expect(results.find('[data-test="kb-results-loading"]').exists()).toBe(true)
    await results.setProps({ loading: false, mode: 'results', hasMore: false })
    expect(results.find('[data-test="kb-end-hint"]').exists()).toBe(true)
  })
})

describe('KbReaderCard 公开模式（API-11-013 / 014 / 070 边界）', () => {
  it('正文二次白名单清洗：脚本/外链图去除，h2/h3 目录与面包屑齐全，XSS 不执行', () => {
    const w = mount(KbReaderCard, {
      props: {
        mode: 'public',
        revisionId: REV_A,
        reader: makeReader({
          title: '页面标题',
          body: '<h1>重复标题</h1><script>window.__xss=1</script><h2>一、安装</h2><p onclick="alert(1)">安全内容</p><img src="https://evil.com/x.png"><img src="/uploads/ok.png"><a href="javascript:alert(1)">坏链</a><a href="https://ext.com">好外链</a>',
        }),
      },
    })
    expect(w.get('[data-test="kb-reader-title"]').text()).toBe('页面标题')
    const bodyHtml = w.get('[data-test="kb-reader-body"]').html()
    expect(bodyHtml).not.toContain('<script')
    expect(bodyHtml).not.toContain('evil.com')
    expect(bodyHtml).not.toContain('onclick')
    expect(bodyHtml).not.toContain('javascript:')
    expect(bodyHtml).toContain('referrerpolicy="no-referrer"')
    expect(bodyHtml).toContain('rel="noopener noreferrer nofollow"')
    expect(w.findAll('h1')).toHaveLength(1)
    expect(w.get('[data-test="kb-toc"]').text()).toContain('一、安装')
    expect(w.get('[data-test="kb-scope-hint"]').text()).toContain('公开发布')
  })

  it('加载中、revision 切换中、下架与撤稿时清空正文/附件/usage 与反馈区，绝不残留', async () => {
    const w = mount(KbReaderCard, { props: { mode: 'public', revisionId: REV_B, reader: makeReader({ revision_id: REV_A }), loading: true } })
    expect(w.find('[data-test="kb-reader-body"]').exists()).toBe(false)
    expect(w.find('[data-test="kb-feedback-section"]').exists()).toBe(false)

    await w.setProps({ loading: false })
    // revisionId 与 reader.revision_id 不一致也不显示旧正文
    expect(w.find('[data-test="kb-reader-title"]').exists()).toBe(false)

    const err = describeKbError({ status: 422, code: '11_013_KB_UNAVAILABLE' }, { api: '013' })
    await w.setProps({ revisionId: REV_A, errorView: err })
    expect(w.get('[data-test="kb-unavailable-title"]').text()).toContain('已下架')
    expect(w.text()).not.toContain('公开部署指南')
    expect(w.text()).not.toContain('本次阅读凭证已自动绑定')
    expect(w.find('[data-test="kb-feedback-section"]').exists()).toBe(false)
    expect(w.get('[data-test="kb-back-help-link"]').attributes('href')).toBe('/help')
  })

  it('附件区如实显示 binding_id:null 与 downloadable；空附件文案正确；返回按钮事件', async () => {
    const w = mount(KbReaderCard, { props: { mode: 'public', revisionId: REV_A, reader: makeReader() } })
    expect(w.get('[data-test="kb-binding-meta"]').text()).toContain('binding_id: null')
    expect(w.get('[data-test="kb-binding-meta"]').text()).toContain('downloadable: true')
    expect(w.get('[data-test="kb-attachments"]').text()).toContain('2 KB')
    await w.get('[data-test="kb-go-back"]').trigger('click')
    expect(w.emitted('back')).toHaveLength(1)
    await w.get('[data-test="kb-back-top"]').trigger('click')
    expect(window.scrollTo).toHaveBeenCalled()

    await w.setProps({ reader: makeReader({ attachments: [] }) })
    expect(w.get('[data-test="kb-no-attachments"]').text()).toBe('本文档无公开附件')
  })

  it('公开 070 下载：只传 file_id，非 0 字节下载并提示，0 字节提示异常不提示成功，downloadable=false 禁用', async () => {
    const pdfBytes = new Uint8Array([0x25, 0x50, 0x44, 0x46]).buffer
    const fetchMock = vi.fn()
      .mockResolvedValueOnce(new Response(pdfBytes, { status: 200, headers: { 'Content-Type': 'application/pdf', 'Content-Disposition': "attachment; filename*=UTF-8''spec.pdf" } }))
      .mockResolvedValueOnce(new Response(new ArrayBuffer(0), { status: 200 }))
    const w = mount(KbReaderCard, { props: { mode: 'public', revisionId: REV_A, reader: makeReader(), fetchImpl: fetchMock as unknown as typeof fetch } })
    await w.get('[data-test="kb-public-download-btn"]').trigger('click')
    await flushPromises()
    expect(fetchMock).toHaveBeenCalledTimes(1)
    const url = String(fetchMock.mock.calls[0]?.[0])
    expect(url).toContain(`file_id=${FILE_A}`)
    expect(url).not.toContain('binding_id')
    expect(w.find('[data-test="kb-download-success"]').text()).toBe('已开始下载')
    expect(clickSpy).toHaveBeenCalled()

    await w.get('[data-test="kb-public-download-btn"]').trigger('click')
    await flushPromises()
    expect(w.get('[data-test="kb-download-error"]').text()).toBe('文件内容异常，请联系客服')
    expect(w.find('[data-test="kb-download-success"]').exists()).toBe(false)

    await w.setProps({ reader: makeReader({ attachments: [{ ...makeReader().attachments[0]!, downloadable: false }] }) })
    expect(w.get('[data-test="kb-public-download-btn"]').attributes('disabled')).toBeDefined()
  })

  it('公开 070 遇 416 去 Range 完整重试一次；网络异常给出明确提示', async () => {
    const fetchMock = vi.fn()
      .mockResolvedValueOnce(new Response('range error', { status: 416 }))
      .mockResolvedValueOnce(new Response('PDF-OK', { status: 200 }))
      .mockRejectedValueOnce(new Error('network down'))
    const w = mount(KbReaderCard, { props: { mode: 'public', revisionId: REV_A, reader: makeReader(), fetchImpl: fetchMock as unknown as typeof fetch } })
    await w.get('[data-test="kb-public-download-btn"]').trigger('click')
    await flushPromises()
    expect(fetchMock).toHaveBeenCalledTimes(2)
    expect(w.find('[data-test="kb-download-success"]').exists()).toBe(true)

    await w.get('[data-test="kb-public-download-btn"]').trigger('click')
    await flushPromises()
    expect(w.get('[data-test="kb-download-error"]').text()).toContain('网络异常')
  })

  it('公开 070 遇 404 静默核对 013：附件列表更新或正文失效切下架页', async () => {
    const fetchMock = vi.fn().mockImplementation(async () => jsonResponse(404, { code: '11_070_FILE_HIDDEN', message: '不可下载' }))
    const freshReader = makeReader({ attachments: [], title: '公开部署指南(更新后)' })
    const reloadReader = vi.fn().mockResolvedValueOnce(freshReader).mockResolvedValueOnce(null).mockRejectedValueOnce(new Error('net'))

    const w = mount(KbReaderCard, { props: { mode: 'public', revisionId: REV_A, reader: makeReader(), fetchImpl: fetchMock as unknown as typeof fetch, reloadReader } })
    await w.get('[data-test="kb-public-download-btn"]').trigger('click')
    await flushPromises()
    expect(w.get('[data-test="kb-attachment-section-notice"]').text()).toContain('该附件当前不可下载')
    expect(w.find('[data-test="kb-no-attachments"]').exists()).toBe(true)
    expect(w.emitted('readerUpdated')).toHaveLength(1)

    // 重新塞入附件后再测正文失效
    await w.setProps({ reader: makeReader() })
    await w.get('[data-test="kb-public-download-btn"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-test="kb-reader-unavailable"]').exists()).toBe(true)
    expect(w.emitted('readerRevoked')).toHaveLength(1)
    expect(w.text()).not.toContain('公开部署指南')

    const w2 = mount(KbReaderCard, { props: { mode: 'public', revisionId: REV_A, reader: makeReader(), fetchImpl: fetchMock as unknown as typeof fetch, reloadReader } })
    await w2.get('[data-test="kb-public-download-btn"]').trigger('click')
    await flushPromises()
    expect(w2.get('[data-test="kb-attachment-section-notice"]').text()).toContain('暂时无法核对正文最新状态')
  })

  it('公开 070 遇 429：按 Retry-After 倒计时禁用且不自动重发，缺头默认 60 秒', async () => {
    vi.useFakeTimers()
    const fetchMock = vi.fn().mockImplementation(async () => jsonResponse(429, { code: '11_070_DOWNLOAD_LIMIT' }, { 'Retry-After': '3' }))
    const w = mount(KbReaderCard, { props: { mode: 'public', revisionId: REV_A, reader: makeReader(), fetchImpl: fetchMock as unknown as typeof fetch } })
    await w.get('[data-test="kb-public-download-btn"]').trigger('click')
    await vi.advanceTimersByTimeAsync(0)
    expect(fetchMock).toHaveBeenCalledTimes(1)
    expect(w.get('[data-test="kb-download-cooldown"]').text()).toContain('请 3 秒后再试')
    expect(w.get('[data-test="kb-public-download-btn"]').attributes('disabled')).toBeDefined()

    await vi.advanceTimersByTimeAsync(1000)
    expect(w.get('[data-test="kb-download-cooldown"]').text()).toContain('请 2 秒后再试')
    await vi.advanceTimersByTimeAsync(2000)
    expect(w.find('[data-test="kb-download-cooldown"]').exists()).toBe(false)
    expect(fetchMock).toHaveBeenCalledTimes(1)
    w.unmount()

    const fetch2 = vi.fn().mockResolvedValueOnce(jsonResponse(429, { code: '11_070_DOWNLOAD_LIMIT' })).mockResolvedValueOnce(jsonResponse(500, { message: '服务器内部错误' }))
    const w2 = mount(KbReaderCard, { props: { mode: 'public', revisionId: REV_A, reader: makeReader(), fetchImpl: fetch2 as unknown as typeof fetch } })
    await w2.get('[data-test="kb-public-download-btn"]').trigger('click')
    await vi.advanceTimersByTimeAsync(0)
    expect(w2.get('[data-test="kb-download-cooldown"]').text()).toContain('60 秒')
  })
})

describe('KbReaderCard 反馈区（API-11-014 锁定与 USAGE_SCOPE 草稿保留）', () => {
  it('usage_id 只读不可手填，未选 helpful 禁用提交；成功后感谢卡短号展示并锁定 usage_id', async () => {
    const fetchMock = vi.fn().mockResolvedValue(jsonResponse(200, { code: 'OK', data: { feedback_id: '12345678-1234-4234-8234-123456789012' } }))
    const w = mount(KbReaderCard, { props: { mode: 'public', revisionId: REV_A, reader: makeReader(), fetchImpl: fetchMock as unknown as typeof fetch } })
    expect(w.find('input[name="usage_id"]').exists()).toBe(false)
    expect(w.find('input').attributes('name')).not.toBe('usage_id')
    expect(w.get('[data-test="kb-usage-hint"]').text()).toContain(USAGE_1.slice(-8))
    expect(w.get('[data-test="kb-feedback-submit"]').attributes('disabled')).toBeDefined()

    await w.get('[data-test="kb-feedback-helpful-yes"]').setValue(true)
    expect(w.get('[data-test="kb-feedback-submit"]').attributes('disabled')).toBeUndefined()
    await w.get('[data-test="kb-feedback-submit"]').trigger('click')
    await flushPromises()

    expect(fetchMock).toHaveBeenCalledTimes(1)
    const [url, init] = fetchMock.mock.calls[0]!
    expect(String(url)).toBe('/api/kb/public/feedback')
    expect(init?.method).toBe('POST')
    expect(JSON.parse(String(init?.body))).toEqual({ usage_id: USAGE_1, helpful: true })
    const headers = (init?.headers || {}) as Record<string, string>
    expect(headers['X-CSRF-Token']).toBeUndefined()
    expect(headers['Idempotency-Key']).toBeTruthy()
    expect(w.get('[data-test="kb-feedback-receipt"]').text()).toContain('12345678')
    expect(w.find('[data-test="kb-feedback-submit"]').exists()).toBe(false)
    expect(w.emitted('feedbackSubmitted')).toHaveLength(1)
  })

  it('超 1000 字前端拦截；11_014_USAGE_SCOPE 刷新正文保留 detail 与 helpful 草稿并重绑新 usage', async () => {
    const fetchMock = vi.fn()
      .mockResolvedValueOnce(jsonResponse(422, { code: '11_014_USAGE_SCOPE', message: 'expired' }))
      .mockResolvedValueOnce(jsonResponse(200, { code: 'OK', data: { feedback_id: 'abcd1234-xxxx' } }))
    const fresh = makeReader({ usage_id: USAGE_2 })
    const reloadReader = vi.fn().mockResolvedValue(fresh)
    const w = mount(KbReaderCard, { props: { mode: 'public', revisionId: REV_A, reader: makeReader(), fetchImpl: fetchMock as unknown as typeof fetch, reloadReader } })

    await w.get('[data-test="kb-feedback-helpful-no"]').setValue(true)
    await w.get('[data-test="kb-feedback-detail"]').setValue('这里第 3 步写错了')
    expect(w.get('[data-test="kb-feedback-count"]').text()).toBe(`${Array.from('这里第 3 步写错了').length}/1000`)

    await w.get('[data-test="kb-feedback-detail"]').setValue('😀'.repeat(1001))
    expect(w.get('[data-test="kb-feedback-submit"]').attributes('disabled')).toBeDefined()
    await w.get('[data-test="kb-feedback-detail"]').setValue('这里第 3 步写错了')

    await w.get('[data-test="kb-feedback-submit"]').trigger('click')
    await flushPromises()
    expect(w.get('[data-test="kb-feedback-usage-error"]').text()).toContain('本次阅读的反馈凭证已失效')

    await w.get('[data-test="kb-feedback-refresh-usage"]').trigger('click')
    await flushPromises()
    expect(reloadReader).toHaveBeenCalledTimes(1)
    expect(w.find('[data-test="kb-feedback-usage-error"]').exists()).toBe(false)
    expect((w.get('[data-test="kb-feedback-detail"]').element as HTMLTextAreaElement).value).toBe('这里第 3 步写错了')
    expect(w.emitted('readerUpdated')?.[0]?.[0]).toMatchObject({ usage_id: USAGE_2 })

    await w.get('[data-test="kb-feedback-submit"]').trigger('click')
    await flushPromises()
    expect(JSON.parse(String(fetchMock.mock.calls[1]?.[1]?.body))).toEqual({ usage_id: USAGE_2, helpful: false, detail: '这里第 3 步写错了' })
  })

  it('USAGE_SCOPE 刷新失败或正文已下架处理、无 reloadReader 时 emit refreshReader；切文章重置草稿', async () => {
    const fetchMock = vi.fn().mockImplementation(async () => jsonResponse(422, { code: '11_014_USAGE_SCOPE' }))
    const reloadReader = vi.fn().mockRejectedValueOnce(new Error('net')).mockResolvedValueOnce(null)
    const w = mount(KbReaderCard, { props: { mode: 'public', revisionId: REV_A, reader: makeReader(), fetchImpl: fetchMock as unknown as typeof fetch, reloadReader } })
    await w.get('[data-test="kb-feedback-helpful-no"]').setValue(true)
    await w.get('[data-test="kb-feedback-detail"]').setValue('草稿保留测试')
    await w.get('[data-test="kb-feedback-submit"]').trigger('click')
    await flushPromises()
    await w.get('[data-test="kb-feedback-refresh-usage"]').trigger('click')
    await flushPromises()
    expect(w.get('[data-test="kb-feedback-error"]').text()).toContain('刷新正文未成功')
    expect((w.get('[data-test="kb-feedback-detail"]').element as HTMLTextAreaElement).value).toBe('草稿保留测试')

    await w.get('[data-test="kb-feedback-refresh-usage"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-test="kb-reader-unavailable"]').exists()).toBe(true)
    expect(w.emitted('readerRevoked')).toHaveLength(1)

    // 无 reloadReader 走 emit
    const wNoReload = mount(KbReaderCard, { props: { mode: 'public', revisionId: REV_A, reader: makeReader(), fetchImpl: fetchMock as unknown as typeof fetch } })
    await wNoReload.get('[data-test="kb-feedback-helpful-no"]').setValue(true)
    await wNoReload.get('[data-test="kb-feedback-submit"]').trigger('click')
    await flushPromises()
    await wNoReload.get('[data-test="kb-feedback-refresh-usage"]').trigger('click')
    await flushPromises()
    expect(wNoReload.emitted('refreshReader')).toHaveLength(1)
    expect(wNoReload.find('[data-test="kb-feedback-usage-error"]').exists()).toBe(false)

    // revisionId 变化重置草稿
    await wNoReload.get('[data-test="kb-feedback-detail"]').setValue('文章A草稿')
    await wNoReload.setProps({ revisionId: REV_B, reader: makeReader({ revision_id: REV_B, usage_id: USAGE_2 }) })
    expect((wNoReload.get('[data-test="kb-feedback-detail"]').element as HTMLTextAreaElement).value).toBe('')
  })

  it('网络异常保留草稿不锁定，contextEpoch 变化也重置草稿与提交状态', async () => {
    const fetchMock = vi.fn().mockRejectedValueOnce(new TypeError('offline')).mockResolvedValueOnce(jsonResponse(200, { data: { feedback_id: 'deadbeef-1234' } }))
    const w = mount(KbReaderCard, { props: { mode: 'public', revisionId: REV_A, reader: makeReader(), fetchImpl: fetchMock as unknown as typeof fetch } })
    await w.get('[data-test="kb-feedback-helpful-yes"]').setValue(true)
    await w.get('[data-test="kb-feedback-detail"]').setValue('网络失败草稿')
    await w.get('[data-test="kb-feedback-submit"]').trigger('click')
    await flushPromises()
    expect(w.get('[data-test="kb-feedback-error"]').text()).toContain('草稿已保留')
    expect((w.get('[data-test="kb-feedback-detail"]').element as HTMLTextAreaElement).value).toBe('网络失败草稿')

    await w.get('[data-test="kb-feedback-submit"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-test="kb-feedback-receipt"]').exists()).toBe(true)
    await w.setProps({ contextEpoch: 1 })
    expect(w.find('[data-test="kb-feedback-receipt"]').exists()).toBe(false)
  })
})
