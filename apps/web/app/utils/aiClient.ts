// 客户端 AI BFF 调用助手（仅访问同源 /api/ai/*，credentials: 'include'，no-store）
import { buildAiIdempotencyKey, type AiSseFrame, parseAiSseChunk } from '#shared/utils/ai'

export interface AiHttpResponse<T = Record<string, unknown>> {
  ok: boolean
  status: number
  code: string
  message: string
  data: T | null
  items: T[] | null
  page: { has_more: boolean; next_cursor: string | null } | null
  errors: unknown
  details: Record<string, unknown> | null
  retryAfter: string | null
  etag: string | null
  requestId: string | null
}

async function parseJsonSafe(res: Response): Promise<Record<string, unknown> | null> {
  try {
    const parsed = await res.json()
    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) return parsed as Record<string, unknown>
    return null
  } catch {
    return null
  }
}

export async function aiBffRequest<T = Record<string, unknown>>(
  path: string,
  opts: {
    method?: 'GET' | 'POST'
    query?: Record<string, string | number | undefined>
    body?: unknown
    csrfToken?: string
    idempotencyKey?: string
    ifMatch?: number | string | null
    visitorKey?: string
    signal?: AbortSignal
  } = {},
): Promise<AiHttpResponse<T>> {
  const method = opts.method || 'GET'
  const qs = new URLSearchParams()
  for (const [k, v] of Object.entries(opts.query || {})) {
    if (v !== undefined && v !== null && String(v) !== '') qs.set(k, String(v))
  }
  const url = qs.size ? `${path}?${qs.toString()}` : path
  const headers: Record<string, string> = { Accept: 'application/json' }
  if (method !== 'GET') headers['Content-Type'] = 'application/json'
  if (opts.visitorKey) headers['X-Visitor-Key'] = opts.visitorKey
  if (opts.csrfToken) headers['X-CSRF-Token'] = opts.csrfToken
  if (opts.idempotencyKey) headers['Idempotency-Key'] = opts.idempotencyKey
  else if (method !== 'GET') headers['Idempotency-Key'] = buildAiIdempotencyKey('req')
  if (opts.ifMatch !== undefined && opts.ifMatch !== null && String(opts.ifMatch) !== '') headers['If-Match'] = String(opts.ifMatch)

  let res: Response
  try {
    res = await fetch(url, {
      method,
      headers,
      body: method !== 'GET' ? JSON.stringify(opts.body ?? {}) : undefined,
      credentials: 'include',
      cache: 'no-store',
      signal: opts.signal,
    })
  } catch (e) {
    if ((e as Error)?.name === 'AbortError') throw e
    return {
      ok: false,
      status: 503,
      code: 'NETWORK_UNAVAILABLE',
      message: '网络连接异常，本次请求未确认送达（系统未自动重发），您的输入已保留',
      data: null,
      items: null,
      page: null,
      errors: null,
      details: null,
      retryAfter: null,
      etag: null,
      requestId: null,
    }
  }

  const parsed = await parseJsonSafe(res)
  const d = parsed?.data
  const items = parsed && Array.isArray((parsed.data as Record<string, unknown> | null)?.items)
    ? ((parsed.data as Record<string, unknown>).items as T[])
    : Array.isArray(d)
      ? (d as T[])
      : null
  const pageRaw = (parsed?.page || ((parsed?.data as Record<string, unknown> | undefined)?.page)) as Record<string, unknown> | undefined
  const page = pageRaw
    ? { has_more: pageRaw.has_more === true, next_cursor: typeof pageRaw.next_cursor === 'string' ? pageRaw.next_cursor : null }
    : null

  return {
    ok: res.ok && (parsed?.code === undefined || parsed.code === 'OK' || res.status === 200),
    status: res.status,
    code: typeof parsed?.code === 'string' ? parsed.code : res.ok ? 'OK' : 'UPSTREAM_ERROR',
    message: typeof parsed?.message === 'string' ? parsed.message : '',
    data: (d && typeof d === 'object' && !Array.isArray(d) ? d : null) as T | null,
    items,
    page,
    errors: parsed?.errors ?? null,
    details: parsed?.details && typeof parsed.details === 'object' ? (parsed.details as Record<string, unknown>) : null,
    retryAfter: res.headers.get('retry-after'),
    etag: res.headers.get('etag'),
    requestId: res.headers.get('x-request-id'),
  }
}

// 读取 SSE 流并按帧回调（收到 event: done 或无剩余字节结束；AbortSignal 可中止）
export async function consumeAiSse(
  url: string,
  opts: {
    visitorKey?: string
    after?: string | number
    signal?: AbortSignal
    onFrame: (frame: AiSseFrame) => void
  },
): Promise<{ completed: boolean; reason: 'done' | 'end' | 'aborted' }> {
  const qs = new URLSearchParams()
  if (opts.after !== undefined && String(opts.after) !== '') qs.set('after', String(opts.after))
  const fullUrl = qs.size ? `${url}?${qs.toString()}` : url
  const headers: Record<string, string> = { Accept: 'text/event-stream' }
  if (opts.visitorKey) headers['X-Visitor-Key'] = opts.visitorKey

  let res: Response
  try {
    res = await fetch(fullUrl, { method: 'GET', headers, credentials: 'include', cache: 'no-store', signal: opts.signal })
  } catch (e) {
    if ((e as Error)?.name === 'AbortError') return { completed: false, reason: 'aborted' }
    throw e
  }
  if (!res.ok || !res.body) {
    let message = `流式连接失败（HTTP ${res.status}）`
    try {
      const p = (await res.json()) as Record<string, unknown>
      if (typeof p.message === 'string' && p.message) message = p.message
      const err = new Error(message) as Error & { status?: number; code?: string }
      err.status = res.status
      err.code = typeof p.code === 'string' ? p.code : ''
      throw err
    } catch (e) {
      if ((e as Error & { status?: number }).status) throw e
      const err = new Error(message) as Error & { status?: number }
      err.status = res.status
      throw err
    }
  }

  const reader = res.body.getReader()
  const decoder = new TextDecoder('utf-8')
  let buffer = ''
  try {
    for (;;) {
      const { value, done } = await reader.read()
      if (done) {
        buffer += decoder.decode()
        const last = parseAiSseChunk(buffer.endsWith('\n\n') ? buffer : `${buffer}\n\n`)
        for (const f of last.frames) opts.onFrame(f)
        return { completed: true, reason: 'end' }
      }
      buffer += decoder.decode(value, { stream: true })
      const parsed = parseAiSseChunk(buffer)
      buffer = parsed.remainder
      for (const f of parsed.frames) {
        opts.onFrame(f)
        if (f.event === 'done' || f.json?.kind === 'done' && !f.json?.message_id) {
          await reader.cancel().catch(() => undefined)
          return { completed: true, reason: 'done' }
        }
      }
    }
  } catch (e) {
    if ((e as Error)?.name === 'AbortError') return { completed: false, reason: 'aborted' }
    throw e
  } finally {
    reader.releaseLock()
  }
}
