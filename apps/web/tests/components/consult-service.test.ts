import { afterEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import ConsultService from '../../app/components/ConsultService.vue'
import ConsultToolbar from '../../app/components/ConsultToolbar.vue'

const FORM_ID = '11111111-1111-4111-8111-111111111111'
const CHAT_ID = '33333333-3333-4333-8333-333333333333'

afterEach(() => {
  document.body.innerHTML = ''
  vi.useRealTimers()
})

function res(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } })
}

const defPayload = {
  revision: 1,
  fields: [{ key: 'phone', type: 'mobile', required: true, options: [] }],
}

describe('UI-01-11 在线客服与坐席留资（REQ-01-1.10、TBD-04）', () => {
  it('默认显示人工/留言模式与 AI 未启用说明，不伪造机器人气泡', () => {
    const w = mount(ConsultService, { props: { formId: FORM_ID } })
    expect(w.text()).toContain('AI 自动应答未启用')
    expect(w.text()).toContain('人工服务 / 离线留言')
    expect(w.find('.chat-bubble.agent').exists()).toBe(false)
    w.unmount()
  })

  it('后端未开放聊天接口（503 CHAT_UPSTREAM_UNAVAILABLE）时如实降级到真实坐席留资表单', async () => {
    const httpClient = vi.fn(async (url: string) => {
      if (url === '/api/public/chats') return res(503, { code: 'CHAT_UPSTREAM_UNAVAILABLE', message: '未开放' })
      if (url.startsWith('/api/public/forms/')) return res(200, { code: 'OK', data: defPayload })
      return res(404, {})
    })
    const w = mount(ConsultService, { props: { formId: FORM_ID, httpClient } })
    const startBtn = w.findAll('button').find((b) => b.text().includes('接入人工咨询会话'))!
    await startBtn.trigger('click')
    await flushPromises()
    await flushPromises()

    expect(w.find('[data-testid="chat-notice"]').text()).toContain('留言留资')
    expect(w.find('[data-testid="offline-lead-form"]').exists()).toBe(true)
    expect(w.find('[data-testid="form-submit"]').exists()).toBe(true)
    expect(w.text()).not.toContain('会话标识') // 未伪造会话号
    w.unmount()
  })

  it('直接留言留资走 API-01-003/004 链路，成功展示公开回执', async () => {
    const httpClient = vi.fn(async (url: string, init?: RequestInit) => {
      if (url.startsWith('/api/public/forms/') && init?.method === 'POST') {
        return res(200, { code: 'OK', data: { receipt: 'msg-receipt-001', message: '留言已受理' } })
      }
      if (url.startsWith('/api/public/forms/')) return res(200, { code: 'OK', data: defPayload })
      return res(404, {})
    })
    const w = mount(ConsultService, { props: { formId: FORM_ID, httpClient } })
    await w.findAll('button').find((b) => b.text() === '直接留言留资')!.trigger('click')
    await flushPromises()
    await flushPromises()

    const phoneInput = w.find('[data-testid="offline-lead-form"] input[type="tel"]')
    await phoneInput.setValue('13900139000')
    await w.find('[data-testid="offline-lead-form"] .consent-box input').setValue(true)
    await w.find('[data-testid="offline-lead-form"] form').trigger('submit')
    await flushPromises()

    expect(w.find('[data-testid="receipt-code"]').text()).toBe('msg-receipt-001')
    expect(w.text()).toContain('留言已受理')
    w.unmount()
  })

  it('契约可用链路：会话接入、发送重试沿用幂等键、人工接管后无本地自动回复、过滤内部备注', async () => {
    vi.useFakeTimers()
    let sendAttempts = 0
    const sendKeys: string[] = []
    let pullCalls = 0
    const httpClient = vi.fn(async (url: string, init?: RequestInit) => {
      if (url === '/api/public/chats' && init?.method === 'POST') {
        return res(200, { code: 'OK', data: { chat_id: CHAT_ID, mode: 'open' } })
      }
      if (url.includes('/messages') && init?.method === 'POST') {
        sendAttempts++
        sendKeys.push((init.headers as Record<string, string>)['Idempotency-Key'])
        if (sendAttempts === 1) return res(503, { code: 'UNAVAILABLE', message: '临时网络波动' })
        return res(200, { code: 'OK', data: { seq: 1, mode: 'human' } })
      }
      if (url.includes('/messages') && (!init || !init.method || init.method === 'GET')) {
        pullCalls++
        return res(200, {
          code: 'OK',
          data: {
            items: [
              { seq: 1, sender: 'agent', text: '您好，我是人工坐席小李', sent_at: '2026-01-05T10:01:00+08:00' },
              { seq: 2, sender: 'internal_note', text: '内部机密备注：底价五折', sent_at: '2026-01-05T10:01:05+08:00', internal: true },
            ],
          },
          page: { has_more: false },
        })
      }
      return res(404, {})
    })

    const w = mount(ConsultService, { props: { formId: FORM_ID, httpClient, pollIntervalMs: 60000 } })
    await w.findAll('button').find((b) => b.text().includes('接入人工咨询会话'))!.trigger('click')
    await flushPromises()
    expect(w.text()).toContain(CHAT_ID.slice(0, 8))

    await w.find('#chat-text-input').setValue('请问报价流程？')
    await w.find('form.chat-input-row').trigger('submit')
    await flushPromises()

    // 第一次失败保留正文并显示重试
    expect(w.text()).toContain('发送失败')
    await w.findAll('button').find((b) => b.text() === '重试')!.trigger('click')
    await flushPromises()

    expect(sendAttempts).toBe(2)
    expect(sendKeys[1]).toBe(sendKeys[0]) // 重试沿用同一幂等键
    expect(w.text()).toContain('您好，我是人工坐席小李')
    expect(w.text()).not.toContain('内部机密备注') // 内部备注绝不展示
    expect(pullCalls).toBeGreaterThan(0)
    w.unmount()
    vi.useRealTimers()
  })

  it('会话 closed 后发送返回 409 01_007_CLOSED 提示已结束并可发起新会话', async () => {
    const httpClient = vi.fn(async (url: string, init?: RequestInit) => {
      if (url === '/api/public/chats' && init?.method === 'POST') return res(200, { code: 'OK', data: { chat_id: CHAT_ID, mode: 'human' } })
      if (url.includes('/messages') && init?.method === 'POST') return res(409, { code: '01_007_CLOSED', message: '会话已结束' })
      if (url.includes('/messages')) return res(200, { code: 'OK', data: { items: [] }, page: { has_more: false } })
      return res(404, {})
    })
    const w = mount(ConsultService, { props: { formId: FORM_ID, httpClient, pollIntervalMs: 600000 } })
    await w.findAll('button').find((b) => b.text().includes('接入人工咨询会话'))!.trigger('click')
    await flushPromises()

    await w.find('#chat-text-input').setValue('还在吗？')
    await w.find('form.chat-input-row').trigger('submit')
    await flushPromises()
    expect(w.find('[data-testid="chat-notice"]').text()).toContain('会话已结束')
    await w.findAll('button').find((b) => b.text() === '发起新会话')!.trigger('click')
    expect(w.text()).toContain('接入人工咨询会话')
    w.unmount()
  })
})

describe('ConsultToolbar 悬浮咨询入口与弹窗可访问性', () => {
  it('打开模态框聚焦标题、Esc 关闭返回触发按钮', async () => {
    const w = mount(ConsultToolbar, {
      props: { contacts: { phones: ['400-800-1234'] }, formId: FORM_ID, consultEnabled: true },
      attachTo: document.body,
    })
    expect(w.find('a[href="tel:4008001234"]').exists()).toBe(true)
    const trigger = w.find('button[aria-label="打开在线咨询"]')
    await trigger.trigger('click')
    expect(w.find('[role="dialog"]').exists()).toBe(true)

    await w.find('[role="dialog"]').trigger('keydown', { key: 'Escape' })
    expect(w.find('[role="dialog"]').exists()).toBe(false)
    expect(document.activeElement?.getAttribute('aria-label')).toBe('打开在线咨询')
    w.unmount()
  })
})
