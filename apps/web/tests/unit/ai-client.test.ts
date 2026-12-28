import { afterEach, describe, expect, it, vi } from 'vitest'
import { aiBffRequest, consumeAiSse } from '../../app/utils/aiClient'
import type { AiSseFrame } from '../../shared/utils/ai'

afterEach(() => {
  vi.unstubAllGlobals()
})

function jsonResponse(body: unknown, status = 200, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json', ...headers } })
}

describe('aiClient.aiBffRequest：同源 BFF 请求与响应解析（UI-12-05 / UI-12-06）', () => {
  it('GET 拼接 query 并跳过空值，解析 data/items/page/etag/details/retryAfter', async () => {
    const fetchMock = vi.fn(async (_url: string, _init?: RequestInit) => jsonResponse(
      { code: 'OK', data: { items: [{ seq: 1, body: 'a' }], page: { has_more: true, next_cursor: '9' } }, details: { quota: { used: '1' } } },
      200,
      { etag: '"4"', 'retry-after': '5', 'x-request-id': 'rid-1' },
    ))
    vi.stubGlobal('fetch', fetchMock)
    const res = await aiBffRequest('/api/ai/public/conversations/c1/messages', {
      query: { after: 0, cursor: '9', empty: undefined, blank: '' },
      visitorKey: 'ai-vk-12345678',
    })
    expect(res.ok).toBe(true)
    expect(res.items).toEqual([{ seq: 1, body: 'a' }])
    expect(res.page).toEqual({ has_more: true, next_cursor: '9' })
    expect(res.etag).toBe('"4"')
    expect(res.retryAfter).toBe('5')
    expect(res.requestId).toBe('rid-1')
    expect(res.details).toEqual({ quota: { used: '1' } })
    const [url, init] = fetchMock.mock.calls[0] as [string, RequestInit]
    expect(url).toBe('/api/ai/public/conversations/c1/messages?after=0&cursor=9')
    expect((init.headers as Record<string, string>)['X-Visitor-Key']).toBe('ai-vk-12345678')
    expect(init.cache).toBe('no-store')
  })

  it('POST 自动带 CSRF/If-Match/幂等头，data 为数组时解析到 items，非对象响应回退默认码', async () => {
    const fetchMock = vi.fn()
      .mockResolvedValueOnce(jsonResponse({ code: 'OK', data: [{ seq: 1 }, { seq: 2 }] }, 200))
      .mockResolvedValueOnce(jsonResponse('not-object', 500))
    vi.stubGlobal('fetch', fetchMock)

    const r1 = await aiBffRequest('/api/ai/portal/conversations/c1/messages', {
      method: 'POST',
      body: { body: '你好' },
      csrfToken: 'csrf-x',
      ifMatch: 3,
      idempotencyKey: 'my-idem-123456',
    })
    expect(r1.items).toHaveLength(2)
    const [, init] = fetchMock.mock.calls[0] as [string, RequestInit]
    const h = init.headers as Record<string, string>
    expect(h['Content-Type']).toBe('application/json')
    expect(h['X-CSRF-Token']).toBe('csrf-x')
    expect(h['If-Match']).toBe('3')
    expect(h['Idempotency-Key']).toBe('my-idem-123456')
    expect(init.body).toBe(JSON.stringify({ body: '你好' }))

    const r2 = await aiBffRequest('/x', { method: 'POST' })
    expect(r2.ok).toBe(false)
    expect(r2.code).toBe('UPSTREAM_ERROR')
    const [, init2] = fetchMock.mock.calls[1] as [string, RequestInit]
    expect((init2.headers as Record<string, string>)['Idempotency-Key']).toBeTruthy()
  })

  it('网络异常返回 503 NETWORK_UNAVAILABLE 不抛错，AbortError 继续抛出', async () => {
    const fetchMock = vi.fn()
      .mockRejectedValueOnce(new TypeError('fetch failed'))
      .mockRejectedValueOnce(Object.assign(new Error('aborted'), { name: 'AbortError' }))
    vi.stubGlobal('fetch', fetchMock)
    const r = await aiBffRequest('/api/ai/public/conversations', { method: 'POST', body: { channel_id: 'x' } })
    expect(r.ok).toBe(false)
    expect(r.status).toBe(503)
    expect(r.code).toBe('NETWORK_UNAVAILABLE')
    expect(r.message).toContain('未自动重发')
    await expect(aiBffRequest('/x')).rejects.toThrow('aborted')
  })
})

function sseStreamResponse(chunks: string[], status = 200): Response {
  const encoder = new TextEncoder()
  const stream = new ReadableStream<Uint8Array>({
    start(controller) {
      for (const c of chunks) controller.enqueue(encoder.encode(c))
      controller.close()
    },
  })
  return new Response(stream, { status, headers: { 'content-type': 'text/event-stream' } })
}

describe('consumeAiSse：按 after 游标拉流并在 done 帧停止读取（API-12-027 / 028）', () => {
  it('跨 chunk 拼接帧，收到 event: done 后主动 cancel 并返回 reason=done', async () => {
    let cancelled = false
    const encoder = new TextEncoder()
    const chunks = [
      'id: 2\nevent: message\r\ndata: {"seq":2,"body":"你"}\r\n\r\nid: 3\ndata: {"seq":',
      '3,"body":"好"}\n\nevent: done\ndata: {"kind":"done"}\n\nid: 4\ndata: {"seq":4}\n\n',
    ]
    const stream = new ReadableStream<Uint8Array>({
      start(controller) {
        for (const c of chunks) controller.enqueue(encoder.encode(c))
      },
      cancel() {
        cancelled = true
      },
    })
    const fetchMock = vi.fn(async (_url: string, _init?: RequestInit) => new Response(stream, { status: 200 }))
    vi.stubGlobal('fetch', fetchMock)

    const frames: AiSseFrame[] = []
    const r = await consumeAiSse('/api/ai/public/conversations/c1/stream', {
      after: 1,
      visitorKey: 'ai-vk-12345678',
      onFrame: (f) => frames.push(f),
    })
    expect(r).toEqual({ completed: true, reason: 'done' })
    expect(cancelled).toBe(true)
    expect(frames.filter((f) => f.event !== 'done').map((f) => f.id)).toEqual(['2', '3'])
    expect(frames[frames.length - 1]?.event).toBe('done')
    const [url, init] = fetchMock.mock.calls[0] as [string, RequestInit]
    expect(url).toBe('/api/ai/public/conversations/c1/stream?after=1')
    expect((init.headers as Record<string, string>).Accept).toBe('text/event-stream')
  })

  it('无 done 帧读到末尾返回 end 并 flush 尾帧；空 body 与非 200 JSON 错误抛出带 code/status 的 Error', async () => {
    const fetchMock = vi.fn()
      .mockResolvedValueOnce(sseStreamResponse(['data: {"seq":9}\n\n']))
      .mockResolvedValueOnce(new Response(null, { status: 204 }))
      .mockResolvedValueOnce(jsonResponse({ code: '12_027_STREAM', message: '游标失效' }, 409))
      .mockResolvedValueOnce(new Response('bad', { status: 503 }))
    vi.stubGlobal('fetch', fetchMock)

    const seen: number[] = []
    const r1 = await consumeAiSse('/s', { onFrame: (f) => seen.push(Number(f.json?.seq)) })
    expect(r1).toEqual({ completed: true, reason: 'end' })
    expect(seen).toEqual([9])

    // 200/204 无 body 流时抛出带 status 的错误
    await expect(consumeAiSse('/s', { onFrame: () => {} })).rejects.toMatchObject({ status: 204 })

    await expect(consumeAiSse('/s', { onFrame: () => {} })).rejects.toMatchObject({ status: 409, code: '12_027_STREAM', message: '游标失效' })
    await expect(consumeAiSse('/s', { onFrame: () => {} })).rejects.toMatchObject({ status: 503 })
  })

  it('fetch AbortError 返回 aborted，其他网络错误抛出', async () => {
    const fetchMock = vi.fn()
      .mockRejectedValueOnce(Object.assign(new Error('aborted'), { name: 'AbortError' }))
      .mockRejectedValueOnce(new TypeError('offline'))
    vi.stubGlobal('fetch', fetchMock)
    expect(await consumeAiSse('/s', { onFrame: () => {} })).toEqual({ completed: false, reason: 'aborted' })
    await expect(consumeAiSse('/s', { onFrame: () => {} })).rejects.toThrow('offline')

    // reader.read() 抛非 AbortError 原样抛出
    const errStream = new ReadableStream<Uint8Array>({
      pull() { throw new Error('stream broken') },
    })
    vi.stubGlobal('fetch', vi.fn(async () => new Response(errStream, { status: 200 })))
    await expect(consumeAiSse('/s', { onFrame: () => {} })).rejects.toThrow('stream broken')
  })
})
