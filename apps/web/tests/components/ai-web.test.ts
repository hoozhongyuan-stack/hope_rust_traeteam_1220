import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import AiCitationList from '../../app/components/ai/AiCitationList.vue'
import AiErrorAlert from '../../app/components/ai/AiErrorAlert.vue'
import { describeAiError, normalizeCitations, type AiCitationView } from '../../shared/utils/ai'

const MID = '22222222-2222-4222-8222-222222222222'
const REV_OK = '33333333-3333-4333-8333-333333333333'
const REV_BAD = '44444444-4444-4444-8444-444444444444'

describe('UI-12-05 / UI-12-06 引用组件 AiCitationList：按消息展开，失效引用零泄露（API-12-061 / CT-13）', () => {
  it('混合有效与失效引用：DOM 中绝不出现失效项原标题、locator、revision_id，仅显示「引用已失效」', async () => {
    const secretTitle = '内部底价保密文档-禁止展示'
    const secretLocator = 'kb-chunk://secret-locator-77'
    const raw = [
      { label: '产品白皮书 V2', locator: '第 3 章', revision_id: REV_OK, source_available: true },
      { label: secretTitle, locator: secretLocator, revision_id: REV_BAD, source_available: false },
      { label: '过期资料标题', revision_id: REV_BAD, source_available: false },
    ]
    const citations = normalizeCitations(raw)
    const w = mount(AiCitationList, { props: { citations, messageId: MID } })

    expect(w.find(`[data-test="ai-citation-toggle-${MID}"]`).exists()).toBe(true)
    expect(w.find('[data-test="ai-citation-list"]').exists()).toBe(false)

    await w.find(`[data-test="ai-citation-toggle-${MID}"]`).trigger('click')
    expect(w.find('[data-test="ai-citation-list"]').exists()).toBe(true)
    expect(w.text()).toContain('产品白皮书 V2')
    expect(w.text()).toContain('第 3 章')
    expect(w.text()).toContain('引用已失效')
    expect(w.findAll('.ai-cite__invalid-text')).toHaveLength(2)
    expect(w.find('[data-test="ai-citation-invalid-1"]').text()).toBe('引用已失效')

    const html = w.html()
    const text = w.text()
    for (const leak of [secretTitle, secretLocator, REV_BAD, '过期资料标题']) {
      expect(html).not.toContain(leak)
      expect(text).not.toContain(leak)
    }
    expect(html).not.toContain('<a ')

    // 有效引用点击 emit select 逐次核权；失效引用不可点击
    await w.find('[data-test="ai-citation-item-0"]').trigger('click')
    expect(w.emitted('select')).toHaveLength(1)
    expect((w.emitted('select')?.[0]?.[0] as AiCitationView).revisionId).toBe(REV_OK)

    // 无 revisionId 的有效引用渲染静态展示
    const w2 = mount(AiCitationList, { props: { citations: normalizeCitations([{ label: '静态出处', locator: 'L1' }]), defaultOpen: true } })
    expect(w2.find('button.ai-cite__open-btn').exists()).toBe(false)
    expect(w2.find('.ai-cite__static').text()).toContain('静态出处')
    expect(mount(AiCitationList, { props: { citations: [] } }).find('.ai-cite').exists()).toBe(false)
  })
})

describe('UI-12-05 / UI-12-06 错误提示组件 AiErrorAlert：未获准外发与额度已用/上限', () => {
  it('provider_blocked（503 12_024_PROVIDER_BLOCKED）渲染「未获准外发」、0 费用桩模式与无外发开关说明', async () => {
    const err = describeAiError({ status: 503, code: '12_024_PROVIDER_BLOCKED', message: '模型未获准外发' })
    const w = mount(AiErrorAlert, { props: { error: err } })
    expect(w.attributes('data-kind')).toBe('provider_blocked')
    expect(w.attributes('data-code')).toBe('12_024_PROVIDER_BLOCKED')
    expect(w.find('[data-test="ai-error-title"]').text()).toBe('未获准外发')
    expect(w.find('[data-test="ai-provider-blocked-badges"]').text()).toContain('页面不提供外发开关')
    expect(w.find('[data-test="ai-provider-blocked-badges"]').text()).toContain('模型费用：0（桩模式）')
    expect(w.find('[data-test="ai-error-manual"]').text()).toContain('人工协助')

    await w.find('[data-test="ai-error-manual"]').trigger('click')
    await w.find('[data-test="ai-error-help"]').trigger('click')
    await w.find('[data-test="ai-error-close"]').trigger('click')
    expect(w.emitted('manual')).toHaveLength(1)
    expect(w.emitted('help')).toHaveLength(1)
    expect(w.emitted('close')).toHaveLength(1)
    w.unmount()
  })

  it('budget_exhausted 展示已用/上限与不自动重试；普通可刷新错误触发 reload', async () => {
    const err = describeAiError({
      status: 409,
      code: '12_014_BUDGET_EXHAUSTED',
      details: { quota: { used: '5', cap: '5', unit: 'count' } },
    })
    const w = mount(AiErrorAlert, { props: { error: err } })
    expect(w.attributes('data-kind')).toBe('budget_exhausted')
    expect(w.find('[data-test="ai-budget-numbers"]').text()).toBe('已用 5 / 上限 5')
    expect(w.find('[data-test="ai-budget-card"]').text()).toContain('不自动重试')
    expect(w.find('[data-test="ai-error-reload"]').exists()).toBe(false)

    // 无数值时显示降级文案
    const noNum = describeAiError({ status: 409, code: '12_014_BUDGET_EXHAUSTED' })
    await w.setProps({ error: noNum })
    expect(w.find('[data-test="ai-budget-numbers"]').text()).toContain('未预占成功')

    // 412 stale_version 显示「同步最新会话状态」按钮并触发 reload
    const stale = describeAiError({ status: 412, code: '12_014_STALE_VERSION' })
    await w.setProps({ error: stale })
    await w.find('[data-test="ai-error-reload"]').trigger('click')
    expect(w.emitted('reload')).toHaveLength(1)

    await w.setProps({ error: null })
    expect(w.find('[data-test="ai-error-alert"]').exists()).toBe(false)
  })
})
