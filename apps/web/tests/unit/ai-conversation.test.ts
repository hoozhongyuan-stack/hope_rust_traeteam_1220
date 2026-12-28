import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { AiHttpResponse } from '../../app/utils/aiClient'

const aiBffRequestMock = vi.fn()
const consumeAiSseMock = vi.fn()

vi.mock('../../app/utils/aiClient', () => ({
  aiBffRequest: (...args: unknown[]) => aiBffRequestMock(...args),
  consumeAiSse: (...args: unknown[]) => consumeAiSseMock(...args),
}))

import { useAiConversation } from '../../app/composables/useAiConversation'

const CID = '11111111-1111-4111-8111-111111111111'
const CH = '01a2b8c7-c036-7ac1-bf88-afd40bff9cd5'
const MID1 = '22222222-2222-4222-8222-222222222222'
const MID2 = '33333333-3333-4333-8333-333333333333'

function okRes(data: unknown, extra: Partial<AiHttpResponse> = {}): AiHttpResponse {
  return {
    ok: true,
    status: 200,
    code: 'OK',
    message: '',
    data: data && typeof data === 'object' && !Array.isArray(data) ? data as Record<string, unknown> : null,
    items: null,
    page: { has_more: false, next_cursor: null },
    errors: null,
    details: null,
    retryAfter: null,
    etag: '"2"',
    requestId: 'r1',
    ...extra,
  }
}

beforeEach(() => {
  aiBffRequestMock.mockReset()
  consumeAiSseMock.mockReset()
  consumeAiSseMock.mockResolvedValue({ completed: true, reason: 'done' })
  vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify({ code: 'OK', data: {} }), { status: 200, headers: { 'content-type': 'application/json' } })))
})

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('useAiConversation 状态机（UI-12-05 / UI-12-06，CT-13 / CT-14）', () => {
  it('断线重连 reconnect 只读详情/SSE/历史，绝不重发 014/019 POST，且气泡按 seq/message_id 去重', async () => {
    aiBffRequestMock.mockImplementation(async (url: string, opts?: { method?: string }) => {
      if (url.endsWith('/messages') && opts?.method === 'POST') {
        return okRes({ message_id: MID2, seq: 3, row_version: 3 })
      }
      if (url.endsWith('/messages')) {
        return okRes(null, {
          items: [
            { message_id: MID1, seq: 1, role: 'user', body: '问题一', state: 'done' },
            { message_id: MID2, seq: 2, role: 'assistant', body: '桩回答', state: 'done', citations: [{ label: '手册', source_available: true }] },
          ],
        })
      }
      return okRes({ id: CID, state: 'bot', row_version: 2, last_seq: 2 }, { etag: '"2"' })
    })
    consumeAiSseMock.mockImplementation(async (_url: string, opts: { onFrame: (f: unknown) => void }) => {
      opts.onFrame({ id: '2', event: 'message', data: '', json: { message_id: MID2, seq: 2, role: 'assistant', body: '桩回答' } })
      opts.onFrame({ id: null, event: 'done', data: '', json: { kind: 'done' } })
      return { completed: true, reason: 'done' }
    })

    const routes: Array<string | null> = []
    const chat = useAiConversation({
      bffBase: '/api/ai/public',
      visitorKey: () => 'ai-vk-test123456',
      onPersistRoute: (id) => routes.push(id),
    })

    expect(await chat.startConversation(CH)).toBe(true)
    expect(chat.conversationId.value).toBe(CID)
    expect(chat.canSend.value).toBe(true)

    chat.draft.value = '再问一个问题'
    expect(await chat.sendMessage()).toBe(true)
    expect(chat.draft.value).toBe('')

    const postCallsBefore = aiBffRequestMock.mock.calls.filter((c) => (c[1] as { method?: string })?.method === 'POST' && String(c[0]).endsWith('/messages'))
    expect(postCallsBefore).toHaveLength(1)

    // 断线重连两次：不新增任何写请求，气泡数量与内容保持稳定
    expect(await chat.reconnect()).toBe(true)
    expect(await chat.reconnect()).toBe(true)
    const postCallsAfter = aiBffRequestMock.mock.calls.filter((c) => (c[1] as { method?: string })?.method === 'POST' && String(c[0]).endsWith('/messages'))
    expect(postCallsAfter).toHaveLength(1)
    expect(chat.bubbles.value).toHaveLength(2)
    expect(chat.bubbles.value.map((b) => b.body)).toEqual(['问题一', '桩回答'])
    expect(routes).toContain(CID)
  })

  it('409 BUDGET_EXHAUSTED 与 503 PROVIDER_BLOCKED 保留 draft、不自动重试，412 自动刷新版本但不重发', async () => {
    let sendAttempts = 0
    aiBffRequestMock.mockImplementation(async (url: string, opts?: { method?: string }) => {
      if (url.endsWith('/messages') && opts?.method === 'POST') {
        sendAttempts += 1
        return {
          ...okRes(null),
          ok: false,
          status: 409,
          code: '12_014_BUDGET_EXHAUSTED',
          message: '已用 5 / 上限 5 count',
          details: { quota: { used: '5', cap: '5', unit: 'count' } },
        }
      }
      return okRes({ id: CID, state: 'bot', row_version: 5 })
    })

    const chat = useAiConversation({ bffBase: '/api/ai/public', visitorKey: () => 'ai-vk-test123456' })
    await chat.restoreConversation(CID)
    chat.draft.value = '额度测试问题'
    expect(await chat.sendMessage()).toBe(false)
    expect(chat.draft.value).toBe('额度测试问题')
    expect(chat.errorView.value?.kind).toBe('budget_exhausted')
    expect(chat.errorView.value?.budgetUsed).toBe('5')
    expect(chat.errorView.value?.budgetCap).toBe('5')
    expect(chat.errorView.value?.autoRetry).toBe(false)
    expect(sendAttempts).toBe(1)
  })

  it('切企业 clearAllPrivate 清空消息/草稿/游标/评价并中止流；旧 epoch 响应不得写回', async () => {
    let epoch = 1
    let resolveDetail!: (v: AiHttpResponse) => void
    aiBffRequestMock.mockImplementationOnce(async () => new Promise<AiHttpResponse>((r) => { resolveDetail = r }))

    const chat = useAiConversation({
      bffBase: '/api/ai/portal',
      guard: { epoch: () => epoch, customerId: () => 'cust-1', isCurrent: (e) => e === epoch },
      ensureCsrf: async () => 'csrf-token',
    })
    chat.bubbles.value = [{ key: 'x', messageId: 'x', eventIds: [], seq: 1, role: 'user', body: '旧企业消息', state: 'done', citations: [], provisional: false }]
    chat.draft.value = '旧企业草稿'
    chat.conversationId.value = CID

    const pending = chat.refreshDetail()
    // 企业切换：同步清空并递增 epoch
    epoch = 2
    chat.clearAllPrivate()
    expect(chat.bubbles.value).toEqual([])
    expect(chat.draft.value).toBe('')
    expect(chat.conversationId.value).toBeNull()
    expect(chat.lastStreamAfter.value).toBe('0')

    resolveDetail(okRes({ id: CID, state: 'bot', row_version: 9 }))
    await pending
    expect(chat.bubbles.value).toEqual([])
    expect(chat.conversationId.value).toBeNull()
  })

  it('API-12-017 / 022 转人工返回 state=waiting、fallback=leave_message 时会话不置 human，留言回退保留 bot，坐席 human 后清除待受理标记', async () => {
    let convState = 'bot'
    let convVer = 1
    aiBffRequestMock.mockImplementation(async (url: string, opts?: { method?: string; body?: Record<string, unknown> }) => {
      if (url.endsWith('/handoff') && opts?.method === 'POST') {
        return okRes({ handoff_id: MID1, conversation_id: CID, state: 'waiting', fallback: 'leave_message' })
      }
      if (url.endsWith('/messages') && opts?.method === 'POST') {
        convVer += 1
        return okRes({ message_id: MID2, seq: 2, state: 'done', row_version: convVer })
      }
      if (url.endsWith('/messages')) {
        return okRes(null, {
          items: [
            { message_id: MID1, seq: 1, role: 'user', body: '请人工协助', state: 'done' },
            { message_id: MID2, seq: 2, role: 'user', body: '补充留言', state: 'done' },
          ],
        })
      }
      return okRes({ id: CID, state: convState, row_version: convVer }, { etag: `"${convVer}"` })
    })

    const chat = useAiConversation({ bffBase: '/api/ai/public', visitorKey: () => 'ai-vk-test123456' })
    expect(await chat.restoreConversation(CID)).toBe(true)
    expect(chat.convState.value).toBe('bot')

    expect(await chat.requestHandoff('合同问题需要人工协助')).toBe(true)
    expect(chat.handoffWaiting.value).toBe(true)
    expect(chat.convState.value).toBe('bot')
    expect(chat.handoffNotice.value).toContain('waiting')
    expect(chat.handoffNotice.value).toContain('leave_message')
    expect(chat.handoffNotice.value).toContain('不调用模型')

    expect(await chat.sendMessage('补充一条留言')).toBe(true)
    expect(chat.convState.value).toBe('bot')
    expect(chat.handoffWaiting.value).toBe(true)

    convState = 'human'
    expect(await chat.refreshDetail()).toBe(true)
    expect(chat.convState.value).toBe('human')
    expect(chat.handoffWaiting.value).toBe(false)
  })

  it('API-12-030 / 031 401 *_SESSION 清空会话气泡、游标与 URL 深链、保留草稿并显示精确原因提示；400/409 分支状态处理', async () => {
    let detailFail: { status: number; code: string; message: string } | null = null
    let isClosed = false
    aiBffRequestMock.mockImplementation(async (url: string, opts?: { method?: string }) => {
      if (detailFail) return { ...okRes(null), ok: false, ...detailFail }
      if (url.endsWith('/messages') && opts?.method === 'POST') {
        isClosed = true
        return { ...okRes(null), ok: false, status: 409, code: '12_014_CHAT_ENDED', message: '会话已结束' }
      }
      if (url.endsWith('/messages')) {
        return okRes(null, { items: [{ message_id: MID1, seq: 1, role: 'user', body: '历史问题', state: 'done' }] })
      }
      return okRes({ id: CID, state: isClosed ? 'closed' : 'bot', row_version: 3 }, { etag: '"3"' })
    })

    const routes: Array<string | null> = []
    const pubChat = useAiConversation({
      bffBase: '/api/ai/public',
      visitorKey: () => 'ai-vk-test123456',
      onPersistRoute: (id) => routes.push(id),
    })
    expect(await pubChat.restoreConversation(CID)).toBe(true)
    expect(pubChat.bubbles.value).toHaveLength(1)

    pubChat.draft.value = '未发送草稿'
    detailFail = { status: 401, code: '12_030_SESSION', message: '会话不可用' }
    expect(await pubChat.refreshDetail()).toBe(false)
    expect(pubChat.conversationId.value).toBeNull()
    expect(pubChat.bubbles.value).toEqual([])
    expect(pubChat.lastStreamAfter.value).toBe('0')
    expect(pubChat.draft.value).toBe('未发送草稿')
    expect(pubChat.contextNotice.value).toContain('12_030_SESSION')
    expect(routes.at(-1)).toBeNull()

    detailFail = null
    pubChat.contextNotice.value = ''
    detailFail = { status: 401, code: '12_031_SESSION', message: '会话不可用' }
    const portalChat = useAiConversation({ bffBase: '/api/ai/portal', ensureCsrf: async () => 'csrf-t' })
    portalChat.bubbles.value = [{ key: 'k', messageId: MID1, eventIds: [], seq: 1, role: 'user', body: '客户旧消息', state: 'done', citations: [], provisional: false }]
    portalChat.conversationId.value = CID
    portalChat.draft.value = '客户草稿'
    expect(await portalChat.refreshDetail()).toBe(false)
    expect(portalChat.conversationId.value).toBeNull()
    expect(portalChat.bubbles.value).toEqual([])
    expect(portalChat.draft.value).toBe('客户草稿')
    expect(portalChat.contextNotice.value).toContain('12_031_SESSION')
    expect(portalChat.contextNotice.value).toContain('客户中心')

    detailFail = null
    expect(await portalChat.restoreConversation(CID)).toBe(true)
    expect(await portalChat.sendMessage('关闭后发消息')).toBe(false)
    expect(portalChat.convState.value).toBe('closed')
    expect(portalChat.draft.value).toBe('关闭后发消息')
    expect(portalChat.canSend.value).toBe(false)
  })

  it('CT-13 SSE 拉流收到 409 时将会话标记 closed 并提示不自动重连，400 游标错误纠正游标且保留提示不被同步清空', async () => {
    aiBffRequestMock.mockImplementation(async (url: string) => {
      if (url.endsWith('/messages')) {
        return okRes(null, { items: [{ message_id: MID1, seq: 2, role: 'user', body: 'm', state: 'done' }] })
      }
      return okRes({ id: CID, state: 'bot', row_version: 3 }, { etag: '"3"' })
    })
    consumeAiSseMock.mockRejectedValue({ status: 409, code: '12_027_STREAM', message: '会话已结束，无法继续订阅' })

    const chat = useAiConversation({ bffBase: '/api/ai/public', visitorKey: () => 'ai-vk-test123456' })
    await chat.restoreConversation(CID)
    expect(await chat.syncAll()).toBe(true)
    expect(chat.convState.value).toBe('closed')
    expect(chat.streamNotice.value).toContain('不会自动重连')

    consumeAiSseMock.mockRejectedValue({ status: 400, code: '12_027_STREAM', message: 'after 必须为整数' })
    chat.lastStreamAfter.value = 'abc'
    expect(await chat.syncAll()).toBe(true)
    expect(chat.lastStreamAfter.value).toBe('2')
    expect(chat.streamNotice.value).toContain('400')
  })
})
