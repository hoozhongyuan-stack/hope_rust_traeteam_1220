import { beforeEach, describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import ElementPlus from 'element-plus'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import { normalizeCitation, normalizeCitations, type NormalizedCitation } from '@/lib/aiRules'
import AiErrorAlert from '../AiErrorAlert.vue'
import AiCitationPanel from '../AiCitationPanel.vue'

vi.mock('@/lib/apiAi', async (importOriginal) => {
  const orig = await importOriginal<typeof import('@/lib/apiAi')>()
  return {
    ...orig,
    listCitationsByMessage: vi.fn(async () => ({ items: [], hasMore: false, nextCursor: null })),
    getAiCitation: vi.fn(),
  }
})

const REV_OK = '33333333-3333-4333-8333-333333333333'
const REV_BAD = '44444444-4444-4444-8444-444444444444'

describe('REQ-12 / CT-13 引用规范化幂等性与 AiCitationPanel 失效引用零泄露（API-12-061）', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  it('normalizeCitation 幂等：已规范化对象再次规范化不会把有效引用误判为失效', () => {
    const rawOk = { id: 'c1', label: '产品手册', locator: '第2节', revision_id: REV_OK, source_available: true }
    const once = normalizeCitation(rawOk)
    const twice = normalizeCitation(once)
    expect(twice).toEqual(once)
    expect(twice.sourceAvailable).toBe(true)
    expect(twice.label).toBe('产品手册')
    expect(twice.locator).toBe('第2节')
    expect(twice.revisionId).toBe(REV_OK)

    const rawBad = { id: 'c2', label: '保密底价文档', locator: 'chunk://secret-1', revision_id: REV_BAD, source_available: false }
    const badOnce = normalizeCitation(rawBad)
    expect(normalizeCitation(badOnce)).toEqual(badOnce)
    expect(JSON.stringify(badOnce)).not.toContain('保密底价文档')
    expect(JSON.stringify(badOnce)).not.toContain('chunk://secret-1')
    expect(JSON.stringify(badOnce)).not.toContain(REV_BAD)
  })

  it('AiCitationPanel 接收消息气泡已规范化 citations：有效项保留出处，失效项仅显示「引用已失效」且 DOM 零泄露', () => {
    const secretTitle = '内部底价保密文档-不得展示'
    const secretLoc = 'kb-chunk://secret-locator-77'
    const initial: NormalizedCitation[] = [
      normalizeCitation({ id: 'ok1', label: '交付流程白皮书', locator: '第三章', revision_id: REV_OK, source_available: true }),
      normalizeCitation({ id: 'bad1', label: secretTitle, locator: secretLoc, revision_id: REV_BAD, source_available: false }),
    ]
    const w = mount(AiCitationPanel, {
      props: { messageId: null, initialCitations: initial, autoLoad: false },
      global: { plugins: [ElementPlus] },
    })
    expect(w.text()).toContain('交付流程白皮书')
    expect(w.text()).toContain('第三章')
    expect(w.text()).toContain('引用已失效')
    expect(w.findAll('[data-test="citation-invalid"]').length).toBeGreaterThanOrEqual(1)
    const html = w.html()
    expect(html).not.toContain(secretTitle)
    expect(html).not.toContain(secretLoc)
    expect(html).not.toContain(REV_BAD)
    w.unmount()
  })
})

describe('REQ-12 / CT-14 AiErrorAlert：未获准外发、额度已用/上限、12_033 与确认错误文案', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  it('503 12_024_PROVIDER_BLOCKED 渲染「未获准外发」徽标与 0 桩模式说明，非故障且无重试/无外发开关（渲染夹具）', () => {
    const w = mount(AiErrorAlert, {
      props: { error: { status: 503, code: '12_024_PROVIDER_BLOCKED', message: '真实模型供应方未获批外发' } },
      global: { plugins: [ElementPlus] },
    })
    expect(w.find('[data-test="ai-error-alert"]').attributes('data-kind')).toBe('provider_blocked')
    expect(w.find('[data-test="ai-error-title"]').text()).toBe('未获准外发')
    expect(w.text()).toContain('默认禁止外发 · 页面不提供外发开关')
    expect(w.text()).toContain('模型费用：0（桩模式）/ 无外发计费')
    expect(w.text()).toContain('已保留当前输入内容')
    expect(w.find('[data-test="ai-error-retry"]').exists()).toBe(false)
    expect(w.find('input[type="checkbox"]').exists()).toBe(false)
    w.unmount()
  })

  it('409 BUDGET_EXHAUSTED 展示已用/上限与不自动重试说明并保留输入', () => {
    const w = mount(AiErrorAlert, {
      props: {
        error: {
          status: 409,
          code: '024_BUDGET_EXHAUSTED',
          message: '用量额度已耗尽（已用 1 / 上限 1 count，预占 0），暂停自动应答',
          details: { quota: { used: '1', cap: '1', unit: 'count' } },
        },
        canOpenQuota: true,
      },
      global: { plugins: [ElementPlus] },
    })
    expect(w.find('[data-test="ai-error-alert"]').attributes('data-kind')).toBe('budget')
    expect(w.find('[data-test="ai-budget-inline"]').text()).toBe('已用 1 count / 上限 1 count')
    expect(w.text()).toContain('系统不会自动重试计费调用')
    expect(w.text()).toContain('已保留当前输入内容')
    expect(w.find('[data-test="ai-error-open-quota"]').exists()).toBe(true)
    w.unmount()
  })

  it('12_033_CONSTRAINT / 12_033_REFERENCE / 12_008_CONFIRM_REQUIRED 给可读文案并保留输入', () => {
    const cases: Array<{ input: Record<string, unknown>; expectText: string[] }> = [
      { input: { status: 422, code: '12_033_CONSTRAINT', message: '工具属于硬禁动作，禁止登记' }, expectText: ['硬禁', '已保留当前输入内容'] },
      { input: { status: 422, code: '12_033_REFERENCE', message: '方法未在注册业务入口登记' }, expectText: ['引用', '已保留当前输入内容'] },
      { input: { status: 409, code: '12_008_CONFIRM_REQUIRED', message: 'confirmed: false' }, expectText: ['本人确认', 'confirmed=true', '已保留当前输入内容'] },
    ]
    for (const { input, expectText } of cases) {
      const w = mount(AiErrorAlert, { props: { error: input }, global: { plugins: [ElementPlus] } })
      expect(w.find('[data-test="ai-error-alert"]').attributes('data-code')).toBe(input.code)
      for (const t of expectText) expect(w.text()).toContain(t)
      w.unmount()
    }
    void normalizeCitations
  })
})
