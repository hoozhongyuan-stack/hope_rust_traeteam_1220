import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import KbPortalContextBar from '../../app/components/knowledge/KbPortalContextBar.vue'
import KbReaderCard from '../../app/components/knowledge/KbReaderCard.vue'
import type { KbReaderData } from '../../shared/utils/knowledge'

const REV_A = '11111111-1111-4111-8111-111111111111'
const FILE_A = '33333333-3333-4333-8333-333333333333'
const BIND_A = '44444444-4444-4444-8444-444444444444'
const USAGE_1 = 'aaaaaaaa-1111-4111-8111-111111111111'
const M1 = '55555555-5555-4555-8555-555555555555'
const M2 = '66666666-6666-4666-8666-666666666666'
const C1 = '77777777-7777-4777-8777-777777777777'
const C2 = '88888888-8888-4888-8888-888888888888'

beforeEach(() => {
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {})
  Object.defineProperty(URL, 'createObjectURL', { value: vi.fn(() => 'blob:mock'), configurable: true })
  Object.defineProperty(URL, 'revokeObjectURL', { value: vi.fn(), configurable: true })
})

afterEach(() => {
  vi.restoreAllMocks()
})

function portalReader(overrides: Partial<KbReaderData> = {}): KbReaderData {
  return {
    title: '甲企业专属运维手册',
    body: '<h2>概述</h2><p>仅限甲企业可见内容</p>',
    attachments: [
      { attachment_id: 'at1', file_id: FILE_A, title: '甲手册附件', name: '甲附件.pdf', media_type: 'application/pdf', byte_size: 1024, binding_id: null, downloadable: true },
    ],
    usage_id: USAGE_1,
    revision_id: REV_A,
    ...overrides,
  }
}

describe('KbPortalContextBar（UI-11-07 企业标识与切换弹窗）', () => {
  const contexts = [
    { member_id: M1, customer_id: C1, company: '合成甲客户有限公司', site_id: 's1', host: 'kb-test', current: true },
    { member_id: M2, customer_id: C2, company: '合成乙客户有限公司', site_id: 's1', host: 'kb-test', current: false },
  ]

  it('常显当前 customer_id/member_id 与站点代码（不拿站点 company 冒充客户企业名），打开弹窗选择另一企业 emit switch(member_id)', async () => {
    const w = mount(KbPortalContextBar, { props: { contexts, memberId: M1, customerId: C1, open: true, siteLabel: '代码 kb-test' } })
    expect(w.get('[data-test="kb-current-company"]').text()).toBe(C1)
    expect(w.get('[data-test="kb-current-company"]').attributes('data-customer-id')).toBe(C1)
    expect(w.get('[data-test="kb-current-member"]').text()).toContain(M1)
    expect(w.get('[data-test="kb-site-company"]').text()).toContain('站点所属公司')
    expect(w.get('[data-test="kb-current-site"]').text()).toContain('kb-test')
    const opts = w.findAll('[data-test="kb-context-option"]')
    expect(opts).toHaveLength(2)
    expect(opts[0]!.attributes('disabled')).toBeDefined()
    expect(opts[1]!.text()).toContain(C2)
    await opts[0]!.trigger('click')
    expect(w.emitted('switch')).toBeUndefined()
    await opts[1]!.trigger('click')
    expect(w.emitted('switch')).toEqual([[M2]])

    await w.get('[data-test="kb-close-switcher"]').trigger('click')
    expect(w.emitted('closeSwitcher')).toHaveLength(1)
  })

  it('customerId 未传时按 memberId 匹配 context 的 customer_id 展示；switching 遮罩与按钮禁用；错误重试', async () => {
    const w = mount(KbPortalContextBar, { props: { contexts, memberId: M2, switching: true, open: true, error: '网络异常' } })
    expect(w.get('[data-test="kb-current-company"]').text()).toBe(C2)
    expect(w.find('[data-test="kb-context-mask"]').text()).toContain('正在切换企业上下文')
    await w.get('[data-test="kb-open-switcher"]').trigger('click')
    expect(w.emitted('openSwitcher')).toBeUndefined()
    await w.get('[data-test="kb-context-error"] button').trigger('click')
    expect(w.emitted('retryContexts')).toHaveLength(1)

    const loading = mount(KbPortalContextBar, { props: { company: null, contexts: [] } })
    expect(loading.get('[data-test="kb-current-company"]').text()).toContain('加载中')
  })
})

describe('KbReaderCard 客户模式（UI-11-07 / API-11-016 / 017 与附件暂停边界）', () => {
  it('「按当前企业可见」范围提示，附件 binding_id:null 禁用并提示未就绪，绝不伪造 UUID 或调 070', async () => {
    const fetchMock = vi.fn()
    const w = mount(KbReaderCard, { props: { mode: 'portal', revisionId: REV_A, reader: portalReader(), fetchImpl: fetchMock as unknown as typeof fetch } })
    expect(w.get('[data-test="kb-scope-hint"]').text()).toBe('按当前企业可见')
    expect(w.get('[data-test="kb-portal-download-btn"]').attributes('disabled')).toBeDefined()
    expect(w.get('[data-test="kb-portal-download-hint"]').text()).toContain('附件绑定标识未就绪，暂不可下载')
    expect(w.get('[data-test="kb-binding-meta"]').text()).toContain('binding_id: null')
    expect(w.get('[data-test="kb-related-attachments-note"]').text()).toContain('object_id')
    expect(w.find('[data-test="kb-no-attachments"]').exists()).toBe(false)
    await w.get('[data-test="kb-portal-download-btn"]').trigger('click')
    await flushPromises()
    expect(fetchMock).not.toHaveBeenCalled()

    await w.setProps({ reader: portalReader({ attachments: [] }) })
    expect(w.get('[data-test="kb-no-attachments"]').text()).toBe('本文无附件')
  })

  it('跨企业 422 11_016_KB_UNAVAILABLE 显示不可见且无任何旧正文/附件/usage 残留', async () => {
    const err = { status: 422, code: '11_016_KB_UNAVAILABLE', title: '该资料当前不可查看', hint: '该资料可能已超出当前企业服务范围或已更新下架。', kind: 'unavailable' as const, clearReader: true, retryable: false, refreshReader: false, focusSearch: false, retryAfterSecs: null, field: null }
    const w = mount(KbReaderCard, { props: { mode: 'portal', revisionId: REV_A, reader: portalReader(), errorView: err } })
    expect(w.find('[data-test="kb-reader-body"]').exists()).toBe(false)
    expect(w.find('[data-test="kb-feedback-section"]').exists()).toBe(false)
    expect(w.text()).not.toContain('甲企业专属运维手册')
    expect(w.text()).not.toContain('仅限甲企业可见内容')
    expect(w.get('[data-test="kb-unavailable-title"]').text()).toBe('该资料当前不可查看')
    expect(w.get('[data-test="kb-back-help-link"]').attributes('href')).toBe('/portal/help')
  })

  it('切换企业 contextNotice 优先展示且不展示旧正文', () => {
    const w = mount(KbReaderCard, { props: { mode: 'portal', revisionId: REV_A, reader: portalReader(), contextNotice: '已切换到乙企业，旧正文不再展示' } })
    expect(w.find('[data-test="kb-reader-unavailable"]').text()).toContain('已切换到乙企业')
    expect(w.text()).not.toContain('仅限甲企业可见内容')
  })

  it('binding_id 为合法 UUID 时调用 15-010 代理：404 标记未开放，403 15_010_REVOKED 禁用该项并提示撤权', async () => {
    const fetchMock = vi.fn()
      .mockResolvedValueOnce(new Response(JSON.stringify({ code: 'NOT_FOUND', message: 'route not found' }), { status: 404 }))
    const w = mount(KbReaderCard, {
      props: {
        mode: 'portal',
        revisionId: REV_A,
        reader: portalReader({ attachments: [{ ...portalReader().attachments[0]!, binding_id: BIND_A }] }),
        fetchImpl: fetchMock as unknown as typeof fetch,
      },
    })
    expect(w.get('[data-test="kb-portal-download-btn"]').attributes('disabled')).toBeUndefined()
    await w.get('[data-test="kb-portal-download-btn"]').trigger('click')
    await flushPromises()
    expect(String(fetchMock.mock.calls[0]?.[0])).toContain('/api/kb/portal/files/')
    expect(String(fetchMock.mock.calls[0]?.[0])).toContain(`binding_id=${BIND_A}`)
    expect(w.get('[data-test="kb-portal-download-closed"]').text()).toContain('客户附件下载服务暂未开放')
    expect(w.get('[data-test="kb-portal-download-btn"]').attributes('disabled')).toBeDefined()

    const fetch403 = vi.fn().mockResolvedValueOnce(new Response(JSON.stringify({ code: '15_010_REVOKED', message: 'revoked' }), { status: 403 }))
    const w2 = mount(KbReaderCard, {
      props: {
        mode: 'portal',
        revisionId: REV_A,
        reader: portalReader({ attachments: [{ ...portalReader().attachments[0]!, binding_id: BIND_A }] }),
        fetchImpl: fetch403 as unknown as typeof fetch,
      },
    })
    await w2.get('[data-test="kb-portal-download-btn"]').trigger('click')
    await flushPromises()
    expect(w2.get('[data-test="kb-download-error"]').text()).toContain('附件下载权限已收回或已过期，下载已终止')
    expect(w2.get('[data-test="kb-portal-download-btn"]').attributes('disabled')).toBeDefined()
  })

  it('API-11-017 反馈：带 X-CSRF-Token、Idempotency-Key 与幂等锁定，显示回执短号', async () => {
    const fetchMock = vi.fn().mockResolvedValue(new Response(JSON.stringify({ code: 'OK', data: { feedback_id: '87654321-abcd' } }), { status: 200 }))
    const ensureCsrf = vi.fn().mockResolvedValue('fresh-csrf-token')
    const w = mount(KbReaderCard, {
      props: { mode: 'portal', revisionId: REV_A, reader: portalReader(), csrfToken: 'mem-csrf', ensureCsrf, fetchImpl: fetchMock as unknown as typeof fetch },
    })
    await w.get('[data-test="kb-feedback-helpful-no"]').setValue(true)
    await w.get('[data-test="kb-feedback-detail"]').setValue('客户环境缺少说明')
    await w.get('[data-test="kb-feedback-submit"]').trigger('click')
    await flushPromises()
    const [url, init] = fetchMock.mock.calls[0]!
    expect(String(url)).toBe('/api/kb/portal/feedback')
    const headers = (init?.headers || {}) as Record<string, string>
    expect(headers['X-CSRF-Token']).toBe('fresh-csrf-token')
    expect(headers['Idempotency-Key']).toBeTruthy()
    expect(JSON.parse(String(init?.body))).toEqual({ usage_id: USAGE_1, helpful: false, detail: '客户环境缺少说明' })
    expect(w.get('[data-test="kb-feedback-receipt"]').text()).toContain('87654321')
    expect(ensureCsrf).toHaveBeenCalled()
  })

  it('portal 缺 CSRF 与 11_017_USAGE_SCOPE 两种情形（同上下文刷新草稿保留 / 切企业废弃旧 usage）', async () => {
    const fetchScope = vi.fn().mockImplementation(async () => new Response(JSON.stringify({ code: '11_017_USAGE_SCOPE', message: 'scope' }), { status: 422 }))

    // 缺 CSRF
    const wNoCsrf = mount(KbReaderCard, { props: { mode: 'portal', revisionId: REV_A, reader: portalReader(), csrfToken: '', ensureCsrf: vi.fn().mockResolvedValue(''), fetchImpl: fetchScope as unknown as typeof fetch } })
    await wNoCsrf.get('[data-test="kb-feedback-helpful-yes"]').setValue(true)
    await wNoCsrf.get('[data-test="kb-feedback-submit"]').trigger('click')
    await flushPromises()
    expect(wNoCsrf.get('[data-test="kb-feedback-error"]').text()).toContain('安全校验令牌未就绪')
    expect(fetchScope).not.toHaveBeenCalled()

    // 同上下文 USAGE_SCOPE → 刷新正文保留草稿
    const reloadReader = vi.fn().mockResolvedValue(portalReader({ usage_id: 'bbbbbbbb-2222-4222-8222-222222222222' }))
    const w1 = mount(KbReaderCard, {
      props: { mode: 'portal', revisionId: REV_A, reader: portalReader(), csrfToken: 'c1', contextEpoch: 2, readerContextEpoch: 2, reloadReader, fetchImpl: fetchScope as unknown as typeof fetch },
    })
    await w1.get('[data-test="kb-feedback-helpful-no"]').setValue(true)
    await w1.get('[data-test="kb-feedback-detail"]').setValue('乙企业下草稿内容')
    await w1.get('[data-test="kb-feedback-submit"]').trigger('click')
    await flushPromises()
    expect(w1.get('[data-test="kb-feedback-usage-error"]').text()).toContain('反馈凭证已失效或与当前阅读/站点不匹配')
    await w1.get('[data-test="kb-feedback-refresh-usage"]').trigger('click')
    await flushPromises()
    expect((w1.get('[data-test="kb-feedback-detail"]').element as HTMLTextAreaElement).value).toBe('乙企业下草稿内容')

    // contextEpoch 已变化（切企业后） → 提示在新企业重新阅读，不提供刷新旧 usage
    const w2 = mount(KbReaderCard, {
      props: { mode: 'portal', revisionId: REV_A, reader: portalReader(), csrfToken: 'c1', contextEpoch: 3, readerContextEpoch: 2, fetchImpl: fetchScope as unknown as typeof fetch },
    })
    await w2.get('[data-test="kb-feedback-helpful-yes"]').setValue(true)
    await w2.get('[data-test="kb-feedback-submit"]').trigger('click')
    await flushPromises()
    expect(w2.get('[data-test="kb-feedback-usage-error"]').text()).toContain('已切换企业，请在新企业资料下重新阅读后反馈')
    expect(w2.find('[data-test="kb-feedback-refresh-usage"]').exists()).toBe(false)
  })

  it('portal 401 登录失效或 CSRF 403 过期给出对应提示，401 触发 readerRevoked', async () => {
    const f401 = vi.fn().mockResolvedValue(new Response(JSON.stringify({ code: 'UNAUTHORIZED' }), { status: 401 }))
    const w1 = mount(KbReaderCard, { props: { mode: 'portal', revisionId: REV_A, reader: portalReader(), csrfToken: 'c', fetchImpl: f401 as unknown as typeof fetch } })
    await w1.get('[data-test="kb-feedback-helpful-yes"]').setValue(true)
    await w1.get('[data-test="kb-feedback-submit"]').trigger('click')
    await flushPromises()
    expect(w1.emitted('readerRevoked')).toHaveLength(1)

    const f403 = vi.fn().mockResolvedValue(new Response(JSON.stringify({ code: 'CSRF_FAILED', message: '缺少或无效的 CSRF 令牌' }), { status: 403 }))
    const w2 = mount(KbReaderCard, { props: { mode: 'portal', revisionId: REV_A, reader: portalReader(), csrfToken: 'c', fetchImpl: f403 as unknown as typeof fetch } })
    await w2.get('[data-test="kb-feedback-helpful-yes"]').setValue(true)
    await w2.get('[data-test="kb-feedback-submit"]').trigger('click')
    await flushPromises()
    expect(w2.get('[data-test="kb-feedback-error"]').text()).toContain('安全校验令牌已过期')
  })
})
