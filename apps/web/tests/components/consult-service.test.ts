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

describe('UI-01-11 在线客服：API-01-025 会话 + 006~008 消息 + 426 轮询降级（TECH §13.2/§13.3）', () => {
  it('默认显示人工/留言入口与 AI 未启用说明，不伪造机器人或坐席在线状态', () => {
    const w = mount(ConsultService, { props: { formId: FORM_ID } })
    expect(w.text()).toContain('AI 自动应答未启用')
    expect(w.text()).toContain('人工服务 / 留言留资')
    expect(w.text()).not.toContain('人工坐席服务中')
    expect(w.find('.chat-bubble.agent').exists()).toBe(false)
    w.unmount()
  })

  it('访客会话初始化命中后端 403 ORIGIN_FORBIDDEN / 409 SITE_UNAVAILABLE 时显示真实码，不伪造会话也不自动提交留言', async () => {
    for (const [status, code] of [[403, 'ORIGIN_FORBIDDEN'], [409, 'SITE_UNAVAILABLE']] as const) {
      const httpClient = vi.fn(async (url: string) => {
        if (url === '/api/public/visitor-sessions') return res(status, { code, message: '后端安全拒绝' })
        if (url.startsWith('/api/public/forms/')) return res(200, { code: 'OK', data: defPayload })
        return res(404, {})
      })
      const w = mount(ConsultService, { props: { formId: FORM_ID, httpClient } })
      await w.findAll('button').find((b) => b.text().includes('接入人工咨询会话'))!.trigger('click')
      await flushPromises()
      await flushPromises()

      expect(w.find('[data-testid="service-status-error"]').text()).toContain(code)
      expect(w.find('[data-testid="service-status-error"]').text()).toContain(`HTTP ${status}`)
      expect(w.text()).not.toContain('会话标识')
      expect(w.find('.chat-bubble.agent').exists()).toBe(false)
      w.unmount()
    }
  })

  it('真实会话全流程：visitor-sessions → chats → socket(426) 切 REST 轮询并提示实时性受限 → 消息发送/幂等重试/拉取回显，不宣称坐席在线', async () => {
    vi.useFakeTimers()
    const urls: string[] = []
    let sendAttempts = 0
    const sendKeys: string[] = []
    let pullCalls = 0
    const humanFlags: unknown[] = []
    const httpClient = vi.fn(async (url: string, init?: RequestInit) => {
      const method = init?.method || 'GET'
      urls.push(`${method} ${url}`)
      if (url === '/api/public/visitor-sessions') {
        expect(method).toBe('POST')
        expect(JSON.parse(String(init?.body))).toEqual({})
        return res(200, { code: 'OK', data: { expires_at: '2026-12-26 00:00:00' } })
      }
      if (url === '/api/public/chats' && method === 'POST') {
        return res(200, { code: 'OK', data: { chat_id: CHAT_ID, mode: 'human' } })
      }
      if (url === `/api/public/chats/${CHAT_ID}/socket` && method === 'GET') {
        return res(426, { code: '01_024_REST_POLLING', message: 'WebSocket 未启用（B2 降级）：请使用 GET /api/v1/public/chats/{id}/messages 轮询' })
      }
      if (url.includes('/messages') && method === 'POST') {
        sendAttempts++
        sendKeys.push(((init?.headers || {}) as Record<string, string>)['Idempotency-Key'])
        const parsed = JSON.parse(String(init?.body))
        humanFlags.push(parsed.human)
        if (sendAttempts === 1) return res(503, { code: 'UNAVAILABLE', message: '临时网络波动' })
        return res(200, { code: 'OK', data: { seq: 1, mode: 'human' } })
      }
      if (url.includes('/messages') && method === 'GET') {
        pullCalls++
        return res(200, {
          code: 'OK',
          data: {
            items: [
              { seq: 1, sender: 'visitor', text: '请问报价流程？', sent_at: '2026-12-25 10:01:00（UTC+8）' },
              { seq: 2, sender: 'employee', text: '您好，我是人工坐席小李（服务端落库回复）', sent_at: '2026-12-25 10:01:30（UTC+8）' },
              { seq: 3, sender: 'internal', text: '内部机密备注：底价五折', sent_at: '2026-12-25 10:01:40（UTC+8）' },
            ],
          },
          page: { has_more: false, next_cursor: null },
        })
      }
      return res(404, {})
    })

    const w = mount(ConsultService, { props: { formId: FORM_ID, httpClient, pollIntervalMs: 2000 } })
    await w.findAll('button').find((b) => b.text().includes('接入人工咨询会话'))!.trigger('click')
    await flushPromises()
    await flushPromises()

    expect(urls.some((u) => u === 'POST /api/public/visitor-sessions')).toBe(true)
    expect(urls.some((u) => u === 'POST /api/public/chats')).toBe(true)
    expect(urls.some((u) => u === `GET /api/public/chats/${CHAT_ID}/socket`)).toBe(true)
    expect(w.find('[data-testid="chat-rest-polling-note"]').exists()).toBe(true)
    expect(w.find('[data-testid="chat-rest-polling-note"]').text()).toContain('实时性受限')
    expect(w.text()).toContain('01_024_REST_POLLING')
    expect(w.text()).toContain('不代表人工坐席已在线')
    expect(w.text()).not.toContain('人工坐席服务中')
    expect(w.text()).toContain(CHAT_ID.slice(0, 8))

    // 发送首试失败 → 重试沿用同一 Idempotency-Key，不重复生成键
    await w.find('#chat-text-input').setValue('请问报价流程？')
    await w.find('form.chat-input-row').trigger('submit')
    await flushPromises()
    expect(w.text()).toContain('发送失败')
    await w.findAll('button').find((b) => b.text() === '重试')!.trigger('click')
    await flushPromises()
    await flushPromises()

    expect(sendAttempts).toBe(2)
    expect(sendKeys[1]).toBe(sendKeys[0])
    expect(w.text()).toContain('您好，我是人工坐席小李（服务端落库回复）')
    expect(w.text()).not.toContain('内部机密备注') // internal 备注绝不展示

    // 定时 REST 轮询持续拉取
    const beforePolls = pullCalls
    await vi.advanceTimersByTimeAsync(2100)
    await flushPromises()
    expect(pullCalls).toBeGreaterThan(beforePolls)

    // 转人工 human=true 提交后进入 routing（UI 明确坐席尚未接入，不显示在线）
    await w.findAll('button').find((b) => b.text() === '转人工')!.trigger('click')
    await flushPromises()
    expect(humanFlags.some((v) => v === true)).toBe(true)
    expect(w.text()).toContain('路由中')
    expect(w.text()).not.toContain('人工坐席服务中')

    w.unmount()
    vi.useRealTimers()
  })

  it('坐席入口关闭（422 01_006_CHAT）时如实提示并进入留言留资，用户可正常提交表单', async () => {
    const httpClient = vi.fn(async (url: string, init?: RequestInit) => {
      if (url === '/api/public/visitor-sessions') return res(200, { code: 'OK', data: {} })
      if (url === '/api/public/chats') return res(422, { code: '01_006_CHAT', message: '客服入口关闭' })
      if (url.startsWith('/api/public/forms/') && init?.method === 'POST') {
        return res(200, { code: 'OK', data: { receipt: 'msg-receipt-001', message: '留言已受理' } })
      }
      if (url.startsWith('/api/public/forms/')) return res(200, { code: 'OK', data: defPayload })
      return res(404, {})
    })
    const w = mount(ConsultService, { props: { formId: FORM_ID, httpClient } })
    await w.findAll('button').find((b) => b.text().includes('接入人工咨询会话'))!.trigger('click')
    await flushPromises()
    await flushPromises()

    expect(w.find('[data-testid="chat-notice"]').text()).toContain('01_006_CHAT')
    expect(w.find('[data-testid="offline-lead-form"]').exists()).toBe(true)
    expect(w.text()).not.toContain('会话标识')

    const phoneInput = w.find('[data-testid="offline-lead-form"] input[type="tel"]')
    await phoneInput.setValue('13900139000')
    await w.find('[data-testid="offline-lead-form"] .consent-box input').setValue(true)
    await w.find('[data-testid="offline-lead-form"] form').trigger('submit')
    await flushPromises()
    expect(w.find('[data-testid="receipt-code"]').text()).toBe('msg-receipt-001')
    expect(w.text()).toContain('留言已受理')
    w.unmount()
  })

  it('会话 closed 后发送返回 409 01_007_CLOSED 提示已结束并可发起新会话', async () => {
    const httpClient = vi.fn(async (url: string, init?: RequestInit) => {
      if (url === '/api/public/visitor-sessions') return res(200, { code: 'OK', data: {} })
      if (url === '/api/public/chats' && init?.method === 'POST') return res(200, { code: 'OK', data: { chat_id: CHAT_ID, mode: 'human' } })
      if (url.endsWith('/socket')) return res(426, { code: '01_024_REST_POLLING', message: 'REST 轮询' })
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
    expect(w.find('[data-testid="chat-notice"]').text()).toContain('01_007_CLOSED')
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
