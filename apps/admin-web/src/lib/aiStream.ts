// SSE 帧解析与增量对话归并纯函数（CT-10 / UI-12-05/06/07）
// 按 after 游标增量拉取；通过 event_id 去重 + message_id/seq 主键归并保证断线重连不重复气泡。
import { AiLocalValidationError, normalizeCitation, normalizeMessageRow, type NormalizedCitation } from './aiRules'

// 后端契约（86fdeae）：after 仅接受非负整数字符串，非数值/负数返回 400。前端在本地拒绝非法游标，绝不发往服务端。
export function normalizeStreamAfterParam(after: string): string {
  const s = String(after ?? '').trim()
  if (!s) return ''
  if (!/^\d+$/.test(s)) throw new AiLocalValidationError('after 游标必须为非负整数', 'after')
  return s
}

function advanceEventCursor(state: StreamState, candidates: Array<string | number | undefined>): void {
  // 忽略 'done'/'meta-1' 等非数值标识，防止把 lastEventCursor 写成非数字导致下次 SSE after=... 触发 400；游标单调不回退
  for (const c of candidates) {
    const s = c === undefined || c === null ? '' : String(c)
    if (s && /^\d+$/.test(s) && Number.isSafeInteger(Number(s))) {
      const cur = /^\d+$/.test(state.lastEventCursor) ? Number(state.lastEventCursor) : 0
      if (Number(s) >= cur) state.lastEventCursor = s
      return
    }
  }
}

export interface SseFrame {
  id?: string
  event?: string
  data: string
}

export function parseSseFrames(buffer: string, flush = false): { frames: SseFrame[]; rest: string } {
  const normalized = buffer.replace(/\r\n/g, '\n').replace(/\r/g, '\n')
  const blocks = normalized.split('\n\n')
  let rest = flush ? '' : (blocks.pop() || '')
  const frames: SseFrame[] = []
  for (const block of blocks) {
    if (!block.trim()) continue
    const frame = parseSseBlock(block)
    if (frame) frames.push(frame)
  }
  if (flush && rest.trim()) {
    const frame = parseSseBlock(rest)
    if (frame) frames.push(frame)
    rest = ''
  }
  return { frames, rest }
}

function parseSseBlock(block: string): SseFrame | null {
  const lines = block.split('\n')
  let id: string | undefined
  let event: string | undefined
  const dataLines: string[] = []
  for (const rawLine of lines) {
    if (!rawLine || rawLine.startsWith(':')) continue
    const colon = rawLine.indexOf(':')
    const field = colon < 0 ? rawLine : rawLine.slice(0, colon)
    let value = colon < 0 ? '' : rawLine.slice(colon + 1)
    if (value.startsWith(' ')) value = value.slice(1)
    if (field === 'id') {
      if (!value.includes('\0')) id = value
    } else if (field === 'event') {
      event = value
    } else if (field === 'data') {
      dataLines.push(value)
    }
  }
  if (!dataLines.length) return null
  const out: SseFrame = { data: dataLines.join('\n') }
  if (id !== undefined) out.id = id
  if (event !== undefined) out.event = event
  return out
}

export interface ChatBubble {
  messageId: string
  seq: number
  role: string
  body: string | null
  liveText: string
  state: string
  streaming: boolean
  citations: NormalizedCitation[]
  localOnly?: boolean
}

export interface StreamState {
  bubbles: ChatBubble[]
  processedEventIds: string[]
  lastEventCursor: string
  lastMessageSeq: number
  streamEnded: boolean
}

export function createStreamState(): StreamState {
  return {
    bubbles: [],
    processedEventIds: [],
    lastEventCursor: '',
    lastMessageSeq: 0,
    streamEnded: false,
  }
}

export function resetStreamState(state: StreamState): void {
  state.bubbles = []
  state.processedEventIds = []
  state.lastEventCursor = ''
  state.lastMessageSeq = 0
  state.streamEnded = false
}

function compareBubbles(a: ChatBubble, b: ChatBubble): number {
  if (a.seq !== b.seq) return a.seq - b.seq
  return a.messageId.localeCompare(b.messageId)
}

function bubbleDisplayText(b: ChatBubble): string {
  return b.body !== null ? b.body : b.liveText
}

export function bubbleText(b: ChatBubble): string {
  return bubbleDisplayText(b)
}

// 015/020/025 增量或全量消息合并：按 message_id 唯一归并、seq 升序稳定排序、直接渲染服务端 body/role/seq/citations。
export function applyHistoryItems(state: StreamState, rawItems: unknown, options?: { preserveLocal?: boolean }): number {
  const items = Array.isArray(rawItems) ? rawItems : []
  const preserveLocal = options?.preserveLocal !== false
  let changed = 0
  const byId = new Map<string, ChatBubble>()
  for (const b of state.bubbles) byId.set(b.messageId, b)

  const merged: ChatBubble[] = []
  for (const raw of items) {
    if (!raw || typeof raw !== 'object') continue
    const n = normalizeMessageRow(raw as Record<string, unknown>, merged.length)
    const existing = byId.get(n.messageId)
    const next: ChatBubble = {
      messageId: n.messageId,
      seq: n.seq,
      role: n.role,
      body: n.body,
      liveText: n.body !== null ? n.body : existing?.liveText || '',
      state: n.state,
      streaming: n.state === 'generating',
      citations: n.citations.length ? n.citations : (existing?.citations || []),
      localOnly: false,
    }
    // 若本地有尚未归并到服务端 seq 的临时回答占位，迁移其流式预览文本避免闪烁（仅在服务端 body 为空时）
    if (existing) {
      const prevIdx = merged.findIndex((b) => b.messageId === n.messageId)
      if (prevIdx >= 0) merged[prevIdx] = next
      else merged.push(next)
      const oldBody = existing.body !== null ? existing.body : existing.liveText
      const newBody = next.body !== null ? next.body : next.liveText
      if (oldBody !== newBody || existing.state !== next.state) changed += 1
    } else {
      merged.push(next)
      changed += 1
    }
    byId.set(n.messageId, next)
    if (next.state !== 'generating' && next.seq > state.lastMessageSeq) {
      state.lastMessageSeq = next.seq
    }
  }

  const serverIds = new Set(merged.map((b) => b.messageId))
  if (preserveLocal) {
    for (const b of state.bubbles) {
      if (!serverIds.has(b.messageId)) {
        // 仅保留本地临时消息（localOnly）或新到达的流式增量气泡；其余未在服务端出现的非本地旧项保留以免断线闪烁
        merged.push(b)
      }
    }
  }
  merged.sort(compareBubbles)
  state.bubbles = merged
  advanceNumericCursor(state)
  return changed
}

function advanceNumericCursor(state: StreamState): void {
  if (state.lastMessageSeq <= 0) return
  const cur = /^\d+$/.test(state.lastEventCursor) ? Number(state.lastEventCursor) : 0
  if (state.lastMessageSeq > cur || !/^\d+$/.test(state.lastEventCursor)) {
    state.lastEventCursor = String(Math.max(cur, state.lastMessageSeq))
  }
}

export interface SseApplyResult {
  duplicate: boolean
  changed: boolean
  needsSync: boolean
  streamEnded: boolean
  ignored: boolean
}

export function applySseFrame(state: StreamState, frame: SseFrame): SseApplyResult {
  let payload: Record<string, unknown> | null = null
  try {
    const parsed: unknown = JSON.parse(frame.data)
    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) payload = parsed as Record<string, unknown>
  } catch {
    return { duplicate: false, changed: false, needsSync: false, streamEnded: false, ignored: true }
  }
  if (!payload) return { duplicate: false, changed: false, needsSync: false, streamEnded: false, ignored: true }

  const eventIdRaw = (typeof payload.event_id === 'string' && payload.event_id) || frame.id || ''
  const kind = String(payload.kind ?? frame.event ?? 'delta')
  const messageIdRaw = payload.message_id ?? (payload.item && typeof payload.item === 'object' ? (payload.item as Record<string, unknown>).message_id : undefined)
  const messageId = typeof messageIdRaw === 'string' && messageIdRaw ? messageIdRaw : ''

  // 终态 done 无 message_id：标记流结束并通知调用方通过 015/020/025 对齐权威结果
  if (!messageId && (kind === 'done' || frame.event === 'done')) {
    if (eventIdRaw && state.processedEventIds.includes(eventIdRaw)) {
      return { duplicate: true, changed: false, needsSync: false, streamEnded: true, ignored: false }
    }
    rememberEventId(state, eventIdRaw)
    state.streamEnded = true
    advanceNumericCursor(state)
    return { duplicate: false, changed: true, needsSync: true, streamEnded: true, ignored: false }
  }

  if (!messageId) {
    // 非消息类元数据事件（若带 event_id 仍去重记录，但不生成空气泡）
    if (eventIdRaw && state.processedEventIds.includes(eventIdRaw)) {
      return { duplicate: true, changed: false, needsSync: false, streamEnded: false, ignored: false }
    }
    rememberEventId(state, eventIdRaw)
    advanceEventCursor(state, [eventIdRaw, frame.id])
    return { duplicate: false, changed: false, needsSync: kind === 'done', streamEnded: false, ignored: false }
  }

  // event_id 重复到达：丢弃，不重复追加文本、不更新游标
  if (eventIdRaw && state.processedEventIds.includes(eventIdRaw)) {
    return { duplicate: true, changed: false, needsSync: false, streamEnded: false, ignored: false }
  }
  rememberEventId(state, eventIdRaw)
  advanceEventCursor(state, [eventIdRaw, frame.id, typeof payload.seq === 'number' ? payload.seq : undefined])

  let bubble = state.bubbles.find((b) => b.messageId === messageId)
  if (!bubble) {
    bubble = {
      messageId,
      seq: typeof payload.seq === 'number' ? payload.seq : state.bubbles.length + 1,
      role: typeof payload.role === 'string' ? payload.role : 'assistant',
      body: null,
      liveText: '',
      state: 'generating',
      streaming: true,
      citations: [],
      localOnly: false,
    }
    state.bubbles.push(bubble)
  }

  if (typeof payload.seq === 'number' && Number.isFinite(payload.seq) && payload.seq > 0) {
    bubble.seq = payload.seq
  }
  if (typeof payload.role === 'string' && payload.role) bubble.role = payload.role
  if (Array.isArray(payload.citations)) {
    bubble.citations = payload.citations.map(normalizeCitation)
  }

  // 后端 delta 若同时携带 body（快照全文）则替换 liveText，绝不追加重复段落；
  // 若仅有 text 且无 body 字段，则按增量 token 追加。
  const hasBodySnapshot = typeof payload.body === 'string' && payload.body.length > 0
  if (hasBodySnapshot) {
    bubble.liveText = payload.body as string
  } else if (typeof payload.text === 'string') {
    bubble.liveText = `${bubble.liveText || ''}${payload.text}`
  }

  const payloadState = typeof payload.state === 'string' ? payload.state : ''
  if (kind === 'done' || frame.event === 'done' || payloadState === 'done') {
    bubble.streaming = false
    bubble.state = 'done'
    if (bubble.body === null || hasBodySnapshot) bubble.body = bubble.liveText
    if (bubble.seq > state.lastMessageSeq) state.lastMessageSeq = bubble.seq
    state.streamEnded = true
  } else if (payloadState === 'failed') {
    bubble.streaming = false
    bubble.state = 'failed'
    bubble.body = bubble.liveText || null
    if (bubble.seq > state.lastMessageSeq) state.lastMessageSeq = bubble.seq
  } else {
    bubble.streaming = true
    bubble.state = payloadState || 'generating'
  }

  state.bubbles.sort(compareBubbles)
  return { duplicate: false, changed: true, needsSync: kind === 'done' || bubble.state === 'failed', streamEnded: bubble.state !== 'generating' && bubble.streaming === false, ignored: false }
}

function rememberEventId(state: StreamState, eventId: string): void {
  if (!eventId) return
  state.processedEventIds.push(eventId)
  if (state.processedEventIds.length > 500) {
    state.processedEventIds.splice(0, state.processedEventIds.length - 500)
  }
}

// SSE after 游标（字符串）：始终返回非负整数（优先后端数值事件游标，否则回退最大已落地消息 seq）。
export function streamAfterCursor(state: StreamState): string {
  if (state.lastEventCursor && /^\d+$/.test(state.lastEventCursor)) return state.lastEventCursor
  return state.lastMessageSeq > 0 ? String(state.lastMessageSeq) : '0'
}

// 仅重置游标以重新对齐（保留已有气泡用于 message_id 去重，不重复渲染气泡）
export function resetStreamCursor(state: StreamState): void {
  state.lastEventCursor = ''
  state.lastMessageSeq = 0
  state.processedEventIds = []
  state.streamEnded = false
}

// 断线重连 / done 对齐参数：015/020/025 用已落地消息 seq 增量补拉。
export function historyAfterSeq(state: StreamState): number {
  return state.lastMessageSeq
}

export function uniqueBubblesByMessage(state: StreamState): ChatBubble[] {
  const seen = new Set<string>()
  return state.bubbles.filter((b) => {
    if (seen.has(b.messageId)) return false
    seen.add(b.messageId)
    return true
  })
}

export function partialOrFallbackBody(item: Record<string, unknown>): string {
  if (item.body !== null && item.body !== undefined) return String(item.body)
  if (typeof item.text === 'string') return item.text
  return ''
}

export { bubbleDisplayText }
