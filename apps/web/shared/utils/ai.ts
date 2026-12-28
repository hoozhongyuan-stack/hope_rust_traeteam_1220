// 模块 12 官网智能咨询（UI-12-05）与客户智能服务与转工单（UI-12-06）共享纯规则库
// 契约依据：REQ-12、CT-13、API-12-011～022、027/028、030/031
// 规则：本文件不依赖 window / Nuxt server API，可在 SSR 与 vitest 中确定性执行；
// 会话与消息直接渲染服务端字段（id/conversation_id、seq、role、body、citations），不自行拼接指令或伪造字段。

export const AI_UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

export function isAiUuid(v: unknown): v is string {
  return typeof v === 'string' && AI_UUID_RE.test(v.trim())
}

export function aiCharCount(v: unknown): number {
  return Array.from(String(v ?? '')).length
}

export function aiRoleLabel(role: string): string {
  switch (role) {
    case 'user':
      return '我'
    case 'assistant':
      return '智能助手'
    case 'staff':
      return '人工坐席'
    case 'system':
      return '系统'
    default:
      return role || '未知角色'
  }
}

export function aiConvStateLabel(state: string): string {
  switch (state) {
    case 'bot':
      return '智能服务中'
    case 'human':
      return '人工服务中'
    case 'closed':
      return '会话已结束'
    default:
      return state || '状态确认中'
  }
}

export function isRateInvalidOrDuplicate(code: string): boolean {
  return code.includes('RATING_INVALID') || code.endsWith('_DUPLICATE')
}

// ---------------------------------------------------------------------------
// 引用规范化（API-12-015/020 内联 citations 与 API-12-061 引用侧栏同口径）
// 失效引用（source_available === false）只显示「引用已失效」，不展示标题、locator、revision_id 或链接。
// ---------------------------------------------------------------------------

export interface AiCitationView {
  key: string
  label: string
  locator: string | null
  revisionId: string | null
  sourceAvailable: boolean
  invalid: boolean
}

export const INVALID_CITATION_TEXT = '引用已失效'

export function normalizeCitation(raw: unknown, index = 0): AiCitationView {
  const r = (raw && typeof raw === 'object' ? raw : {}) as Record<string, unknown>
  const availableFlag = r.source_available ?? r.sourceAvailable
  const explicitlyInvalid = availableFlag === false || r.label === INVALID_CITATION_TEXT
  if (explicitlyInvalid) {
    return {
      key: `invalid-${index}`,
      label: INVALID_CITATION_TEXT,
      locator: null,
      revisionId: null,
      sourceAvailable: false,
      invalid: true,
    }
  }
  const label = typeof r.label === 'string' && r.label.trim() ? r.label.trim() : '出处'
  const locator = typeof r.locator === 'string' && r.locator.trim() ? r.locator.trim() : null
  const rev = typeof r.revision_id === 'string' ? r.revision_id : typeof r.revisionId === 'string' ? r.revisionId : null
  return {
    key: `${rev || label}-${locator || index}`,
    label,
    locator,
    revisionId: rev,
    sourceAvailable: availableFlag === undefined ? true : Boolean(availableFlag),
    invalid: false,
  }
}

export function normalizeCitations(raw: unknown): AiCitationView[] {
  if (!Array.isArray(raw)) return []
  return raw.map((item, i) => normalizeCitation(item, i))
}

// ---------------------------------------------------------------------------
// 会话与消息规范化（API-12-013/018 返回 data.id；030/031 返回 {id,state,last_seq,row_version}）
// ---------------------------------------------------------------------------

export interface AiConversationMeta {
  id: string
  state: string
  lastSeq: number
  rowVersion: number
  welcome: string | null
}

export function extractConversationId(data: unknown): string {
  const d = (data && typeof data === 'object' ? data : {}) as Record<string, unknown>
  const id = d.conversation_id ?? d.id
  return typeof id === 'string' && isAiUuid(id) ? id.trim() : ''
}

export function normalizeConversationDetail(data: unknown, etag?: string | null): AiConversationMeta {
  const d = (data && typeof data === 'object' ? data : {}) as Record<string, unknown>
  const etagNum = etag ? Number(etag.replace(/"/g, '').trim()) : NaN
  const rowVersionRaw = d.row_version ?? (Number.isInteger(etagNum) && etagNum > 0 ? etagNum : 0)
  const lastSeqRaw = Number(d.last_seq)
  return {
    id: extractConversationId(d),
    state: typeof d.state === 'string' ? d.state : '',
    lastSeq: Number.isSafeInteger(lastSeqRaw) && lastSeqRaw >= 0 ? lastSeqRaw : 0,
    rowVersion: Number.isSafeInteger(Number(rowVersionRaw)) && Number(rowVersionRaw) > 0 ? Number(rowVersionRaw) : 0,
    welcome: typeof d.welcome === 'string' && d.welcome.trim() ? d.welcome.trim() : null,
  }
}

export interface AiMessageBubble {
  key: string
  messageId: string
  eventIds: string[]
  seq: number
  role: string
  body: string | null
  state: string | null
  citations: AiCitationView[]
  provisional: boolean
}

function pickBody(d: Record<string, unknown>): string | null {
  if (typeof d.body === 'string') return d.body
  if (d.body === null && 'body' in d) return null
  if (typeof d.text === 'string' && d.text) return d.text
  if (d.state === 'purged') return null
  return typeof d.body === 'undefined' ? '' : null
}

export function normalizeHistoryMessage(raw: unknown, index = 0): AiMessageBubble {
  const d = (raw && typeof raw === 'object' ? raw : {}) as Record<string, unknown>
  const messageId = typeof d.message_id === 'string' ? d.message_id : typeof d.id === 'string' ? d.id : ''
  const seq = Number.isSafeInteger(Number(d.seq)) ? Number(d.seq) : 0
  const role = typeof d.role === 'string' ? d.role : 'assistant'
  const body = d.state === 'purged' ? null : pickBody(d)
  const key = messageId || `seq-${seq}-${index}`
  return {
    key,
    messageId,
    eventIds: [],
    seq,
    role,
    body,
    state: typeof d.state === 'string' ? d.state : null,
    citations: normalizeCitations(d.citations),
    provisional: false,
  }
}

// ---------------------------------------------------------------------------
// SSE 解析与增量/补拉去重（API-12-027/028 + 015/020 双游标）
// 后端当前 SSE 为快照帧（id: {seq}, event: message, data 含 message_id/seq/body/citations，末尾 event: done），
// 同时兼容标准 delta 增量帧：按 message_id + event_id + seq 去重，重连仅带 after 游标拉流并补拉历史，绝不重发消息。
// ---------------------------------------------------------------------------

export interface AiSseFrame {
  id: string | null
  event: string
  data: string
  json: Record<string, unknown> | null
}

export function parseAiSseChunk(buffer: string): { frames: AiSseFrame[]; remainder: string } {
  const normalized = buffer.replace(/\r\n/g, '\n')
  const parts = normalized.split('\n\n')
  const hasTrailingBoundary = normalized.endsWith('\n\n')
  const remainder = hasTrailingBoundary ? '' : (parts.pop() ?? '')
  const frames: AiSseFrame[] = []
  for (const block of parts) {
    if (!block.trim()) continue
    let id: string | null = null
    let event = 'message'
    let hasField = false
    const dataLines: string[] = []
    for (const line of block.split('\n')) {
      if (!line || line.startsWith(':')) continue
      const colon = line.indexOf(':')
      const field = colon === -1 ? line : line.slice(0, colon)
      let value = colon === -1 ? '' : line.slice(colon + 1)
      if (value.startsWith(' ')) value = value.slice(1)
      if (field === 'id') { id = value; hasField = true }
      else if (field === 'event') { event = value || 'message'; hasField = true }
      else if (field === 'data') { dataLines.push(value); hasField = true }
    }
    if (!hasField) continue
    const data = dataLines.join('\n')
    let json: Record<string, unknown> | null = null
    try {
      const parsed = JSON.parse(data)
      if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) json = parsed as Record<string, unknown>
    } catch {
      json = null
    }
    frames.push({ id, event, data, json })
  }
  return { frames, remainder }
}

export function sortBubbles(list: AiMessageBubble[]): AiMessageBubble[] {
  return [...list].sort((a, b) => {
    if (a.seq !== b.seq) return a.seq - b.seq
    return a.key.localeCompare(b.key)
  })
}

export function applySseFrame(list: AiMessageBubble[], frame: AiSseFrame): AiMessageBubble[] {
  const d = frame.json
  if (frame.event === 'done' || (d && d.kind === 'done' && !d.message_id)) return list
  if (!d) return list
  const messageId = typeof d.message_id === 'string' ? d.message_id : ''
  const idNum = frame.id && /^\d+$/.test(frame.id.trim()) ? Number(frame.id.trim()) : 0
  const seq = Number.isSafeInteger(Number(d.seq)) && Number(d.seq) > 0 ? Number(d.seq) : idNum
  const eventId = typeof d.event_id === 'string' && d.event_id ? d.event_id : frame.id ? frame.id : ''
  const role = typeof d.role === 'string' ? d.role : 'assistant'
  const kind = typeof d.kind === 'string' ? d.kind : 'delta'

  const idx = list.findIndex((b) => (messageId && b.messageId === messageId) || (seq > 0 && b.seq === seq))
  if (idx >= 0) {
    const cur = list[idx]!
    if (eventId && cur.eventIds.includes(eventId)) return list
    const next = [...list]
    const incomingText = pickBody(d)
    let mergedBody = cur.body
    if (cur.provisional) {
      if (incomingText !== null) {
        if (kind === 'delta' && d.body === undefined && d.text !== undefined && !frame.id) {
          mergedBody = (cur.body || '') + incomingText
        } else if (incomingText.length >= (cur.body || '').length) {
          mergedBody = incomingText
        }
      }
    } else if (incomingText !== null && incomingText.length > (cur.body || '').length) {
      mergedBody = incomingText
    }
    next[idx] = {
      ...cur,
      messageId: cur.messageId || messageId,
      eventIds: eventId ? [...cur.eventIds, eventId] : cur.eventIds,
      seq: cur.seq || seq,
      role: cur.role || role,
      body: mergedBody,
      citations: cur.citations.length ? cur.citations : normalizeCitations(d.citations),
    }
    return sortBubbles(next)
  }

  const citations = normalizeCitations(d.citations)
  return sortBubbles([
    ...list,
    {
      key: messageId || `seq-${seq || eventId || list.length}`,
      messageId,
      eventIds: eventId ? [eventId] : [],
      seq: seq || list.length + 1,
      role,
      body: pickBody(d),
      state: typeof d.state === 'string' ? d.state : null,
      citations,
      provisional: true,
    },
  ])
}

export function applySseFrames(list: AiMessageBubble[], frames: AiSseFrame[]): AiMessageBubble[] {
  return frames.reduce((acc, f) => applySseFrame(acc, f), list)
}

export function applyHistoryItems(list: AiMessageBubble[], rawItems: unknown): AiMessageBubble[] {
  if (!Array.isArray(rawItems)) return list
  let next = [...list]
  for (let i = 0; i < rawItems.length; i++) {
    const b = normalizeHistoryMessage(rawItems[i], i)
    const idx = next.findIndex((x) => (b.messageId && x.messageId === b.messageId) || (b.seq > 0 && x.seq === b.seq))
    if (idx >= 0) {
      const cur = next[idx]!
      next[idx] = {
        ...cur,
        ...b,
        key: cur.messageId || b.key,
        eventIds: cur.eventIds,
      }
    } else {
      next.push(b)
    }
  }
  next = sortBubbles(next)
  // 防御：确保同 message_id 绝不出现两条气泡
  const seen = new Set<string>()
  return next.filter((b) => {
    const k = b.messageId || b.key
    if (seen.has(k)) return false
    seen.add(k)
    return true
  })
}

// 流式 after 游标：取 SSE 帧 id 或 seq 的最大整数游标（后端 stream after 参数按整数 seq 过滤）
export function nextStreamAfter(list: AiMessageBubble[], currentAfter: string | number = 0): string {
  let maxSeq = typeof currentAfter === 'number' ? currentAfter : Number(currentAfter) || 0
  for (const b of list) {
    if (b.seq > maxSeq) maxSeq = b.seq
  }
  return String(maxSeq)
}

// 历史补拉 after 游标（整数 seq 的最大已落值；分页循环内固定使用同一个 after，避免翻页漏数据）
export function historyAfterSeq(list: AiMessageBubble[], currentAfter = 0): number {
  let maxSeq = Number.isSafeInteger(currentAfter) && currentAfter > 0 ? currentAfter : 0
  for (const b of list) {
    if (b.seq > maxSeq) maxSeq = b.seq
  }
  return maxSeq
}

// 发送响应同步本地 row_version（013/014/019 返回 data.row_version）
export function nextRowVersionFromSend(data: unknown, fallback: number): number {
  const d = (data && typeof data === 'object' ? data : {}) as Record<string, unknown>
  const n = Number(d.row_version)
  return Number.isSafeInteger(n) && n > 0 ? n : fallback
}

// ---------------------------------------------------------------------------
// 输入校验（与逐字段设计 UI-12-05 / UI-12-06 上限对齐）
// ---------------------------------------------------------------------------

export type AiValidationResult<T> = { ok: true; value: T } | { ok: false; message: string; field: string }

export function validateChannelId(raw: unknown): AiValidationResult<string> {
  const s = String(raw ?? '').trim()
  if (!s) return { ok: false, field: 'channel_id', message: '请填写或从入口带入投放渠道 ID（channel_id）' }
  if (!isAiUuid(s)) return { ok: false, field: 'channel_id', message: '渠道 ID 须为有效的 UUID' }
  return { ok: true, value: s.toLowerCase() }
}

export function validateConversationSubject(raw: unknown): AiValidationResult<string | undefined> {
  const s = String(raw ?? '').trim()
  if (!s) return { ok: true, value: undefined }
  if (aiCharCount(s) > 120) return { ok: false, field: 'subject', message: '会话主题不能超过 120 字' }
  return { ok: true, value: s }
}

export function validateMessageBody(raw: unknown): AiValidationResult<string> {
  const s = String(raw ?? '').trim()
  if (!s) return { ok: false, field: 'body', message: '请输入问题内容后再发送' }
  if (aiCharCount(s) > 8000) return { ok: false, field: 'body', message: '问题内容不能超过 8000 字，请精简后再发送' }
  return { ok: true, value: s }
}

export function validateFeedbackInput(input: { messageId?: unknown; rating?: unknown; detail?: unknown }): AiValidationResult<{ message_id: string; rating: 'up' | 'down'; detail?: string }> {
  const messageId = String(input.messageId ?? '').trim()
  if (!isAiUuid(messageId)) return { ok: false, field: 'message_id', message: '缺少有效的回答消息标识，无法评价' }
  const rating = input.rating === 'up' || input.rating === 'down' ? input.rating : null
  if (!rating) return { ok: false, field: 'rating', message: '请选择「有帮助」或「没帮助」' }
  const detailRaw = typeof input.detail === 'string' ? input.detail : ''
  if (aiCharCount(detailRaw) > 1000) return { ok: false, field: 'detail', message: '补充说明不能超过 1000 字' }
  const detail = detailRaw.trim()
  return { ok: true, value: detail ? { message_id: messageId, rating, detail } : { message_id: messageId, rating } }
}

export function validateHandoffReason(raw: unknown): AiValidationResult<string> {
  const s = String(raw ?? '').trim()
  if (!s) return { ok: false, field: 'reason', message: '请填写转人工原因（至少 1 字）' }
  if (aiCharCount(s) > 300) return { ok: false, field: 'reason', message: '转接原因不能超过 300 字' }
  return { ok: true, value: s }
}

export function validateInquiryInput(input: { contact?: unknown; consent?: unknown }): AiValidationResult<{ contact: string; consent: true }> {
  if (input.consent !== true) {
    return { ok: false, field: 'consent', message: '请阅读并勾选同意授权后，再将联系方式转交工作人员' }
  }
  const contact = String(input.contact ?? '').trim()
  if (!contact) return { ok: false, field: 'contact', message: '请填写有效的联系电话或邮箱' }
  if (aiCharCount(contact) > 120) return { ok: false, field: 'contact', message: '联系方式不能超过 120 字' }
  if (!isValidContactFormat(contact)) {
    return { ok: false, field: 'contact', message: '请填写有效的手机号、座机号或邮箱地址' }
  }
  return { ok: true, value: { contact, consent: true } }
}

export function isValidContactFormat(contact: string): boolean {
  const s = contact.trim()
  if (/^[^\s@]+@[^\s@]+\.[^\s@]{2,}$/.test(s)) return true
  const digits = s.replace(/[^0-9]/g, '')
  if (/^[+\d][\d\s()-]{5,23}$/.test(s) && digits.length >= 7 && digits.length <= 15) return true
  return false
}

export function validateTicketInput(input: { title?: unknown; summary?: unknown; confirmed?: unknown }): AiValidationResult<{ title: string; summary: string; confirmed: true }> {
  const title = String(input.title ?? '').trim()
  const summary = String(input.summary ?? '').trim()
  if (!title) return { ok: false, field: 'title', message: '请填写工单标题' }
  if (aiCharCount(title) > 160) return { ok: false, field: 'title', message: '工单标题不能超过 160 字' }
  if (!summary) return { ok: false, field: 'summary', message: '请填写确认提交的必要摘要' }
  if (aiCharCount(summary) > 2000) return { ok: false, field: 'summary', message: '工单摘要不能超过 2000 字' }
  if (input.confirmed !== true) return { ok: false, field: 'confirmed', message: '请先勾选确认：提交必要摘要并由原工单服务受理' }
  return { ok: true, value: { title, summary, confirmed: true } }
}

export function buildConversationBody(input: { channelId: string; subject?: string }): { channel_id: string; subject?: string } {
  const body: { channel_id: string; subject?: string } = { channel_id: input.channelId }
  const subject = input.subject?.trim()
  if (subject) body.subject = subject
  return body
}

export function maskContact(contact: string): string {
  const s = contact.trim()
  if (s.includes('@')) {
    const [local, domain] = s.split('@')
    if (!local || !domain) return '***'
    const head = local.slice(0, 1)
    return `${head}***@${domain}`
  }
  const digits = s.replace(/\D/g, '')
  if (digits.length >= 11) return `${digits.slice(0, 3)}****${digits.slice(-4)}`
  if (digits.length >= 6) return `${digits.slice(0, 2)}****${digits.slice(-2)}`
  return '****'
}

export function buildAiIdempotencyKey(prefix: string): string {
  const safePrefix = prefix.replace(/[^a-zA-Z0-9-]/g, '').slice(0, 24) || 'ai'
  const uuid = typeof globalThis.crypto?.randomUUID === 'function'
    ? globalThis.crypto.randomUUID()
    : `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`
  return `ai-${safePrefix}-${uuid}`.slice(0, 96)
}

// 访客键（x-visitor-key 头，后端 ai.rs visitor_key_for 优先读取该头，避免 cookie token 与 visitor_key 混淆）：
// 仅作当前浏览器会话内访客标识，不存放任何个人敏感信息。
export function isValidVisitorKey(v: unknown): v is string {
  return typeof v === 'string' && /^[A-Za-z0-9_-]{8,96}$/.test(v)
}

export function newVisitorKey(): string {
  return `ai-vk-${buildAiIdempotencyKey('visitor').slice(0, 40)}`.replace(/[^A-Za-z0-9_-]/g, '').slice(0, 80)
}

// ---------------------------------------------------------------------------
// 错误映射（统一 AiErrorAlert 语义）
// keepInput 恒为 true（写失败保留非敏感输入）；autoRetry 恒为 false（任何失败绝不自动重发写请求或重复扣费）
// provider_blocked → 「未获准外发」而非故障；budget_exhausted → 展示已用/上限且不自动重试。
// ---------------------------------------------------------------------------

export interface AiErrorInput {
  status?: number
  code?: string
  message?: string
  errors?: unknown
  data?: unknown
  details?: unknown
  retryAfter?: string | null
}

export type AiErrorKind =
  | 'provider_blocked'
  | 'budget_exhausted'
  | 'constraint'
  | 'reference'
  | 'confirm_required'
  | 'handoff_active'
  | 'stale_version'
  | 'chat_ended'
  | 'agent_offline'
  | 'scope_forbidden'
  | 'login_required'
  | 'validation'
  | 'rate_limit'
  | 'unavailable'

export interface AiErrorView {
  status: number
  code: string
  kind: AiErrorKind
  title: string
  hint: string
  keepInput: true
  autoRetry: false
  refreshVersion: boolean
  reloadConversation: boolean
  showBudget: boolean
  providerBlocked: boolean
  budgetUsed: string | null
  budgetCap: string | null
  budgetUnit: string | null
  field: string | null
}

export function extractFieldFromErrors(errors: unknown): string | null {
  if (!Array.isArray(errors) || !errors.length) return null
  const first = errors[0]
  if (first && typeof first === 'object') {
    const f = (first as Record<string, unknown>).field
    if (typeof f === 'string' && f) return f
  }
  return null
}

function extractBudgetNumbers(input: AiErrorInput): { used: string | null; cap: string | null; unit: string | null } {
  const d = (input.data && typeof input.data === 'object' ? input.data : {}) as Record<string, unknown>
  const det = (input.details && typeof input.details === 'object' ? input.details : {}) as Record<string, unknown>
  const quotaObj = (det.quota && typeof det.quota === 'object'
    ? det.quota
    : d.quota && typeof d.quota === 'object'
      ? d.quota
      : d.budget && typeof d.budget === 'object'
        ? d.budget
        : det) as Record<string, unknown>
  const usedRaw = quotaObj.used ?? quotaObj.used_amount
  const capRaw = quotaObj.cap ?? quotaObj.limit
  let used = usedRaw !== undefined && usedRaw !== null && typeof usedRaw !== 'object' ? String(usedRaw) : null
  let cap = capRaw !== undefined && capRaw !== null && typeof capRaw !== 'object' ? String(capRaw) : null
  const unit = typeof quotaObj.unit === 'string' && quotaObj.unit ? quotaObj.unit : null
  if ((!used || !cap) && typeof input.message === 'string') {
    const m = input.message.match(/(?:已用|用量)\s*([0-9]+(?:\.[0-9]+)?)\s*[/／]\s*(?:上限)?\s*([0-9]+(?:\.[0-9]+)?)/)
    if (m) {
      used = used || m[1] || null
      cap = cap || m[2] || null
    }
  }
  return { used, cap, unit }
}

export function budgetDisplayText(error: Pick<AiErrorView, 'budgetUsed' | 'budgetCap'> & { budgetUnit?: string | null }): string {
  if (!error.budgetUsed && !error.budgetCap) return ''
  return `已用 ${error.budgetUsed ?? '—'} / 上限 ${error.budgetCap ?? '—'}`
}

export function describeAiError(input: AiErrorInput): AiErrorView {
  const status = Number(input.status || 0)
  const code = String(input.code || '')
  const rawMsg = typeof input.message === 'string' ? input.message.trim() : ''
  const field = extractFieldFromErrors(input.errors)
  const base: AiErrorView = {
    status,
    code,
    kind: 'validation',
    title: '操作未完成',
    hint: rawMsg || '请核对输入后重试，您的输入已保留。',
    keepInput: true,
    autoRetry: false,
    refreshVersion: false,
    reloadConversation: false,
    showBudget: false,
    providerBlocked: false,
    budgetUsed: null,
    budgetCap: null,
    budgetUnit: null,
    field,
  }

  if (code.includes('PROVIDER_BLOCKED') || code === '12_024_PROVIDER_BLOCKED') {
    return {
      ...base,
      kind: 'provider_blocked',
      title: '未获准外发',
      hint: '真实供应方模式（real|external）或供应方清单尚未获准，系统已全局阻断模型调用与外发（含本地主模型直连外部配置），不会把您的内容传送外部模型，也不产生费用与额度占用（当前桩模式下模型费用 0 元，仍同样受全局阻断保护）。您的输入已保留，页面不提供外发开关且不会自动重试；您可转人工服务或提交留言（人工与留言通道不受影响）。',
      providerBlocked: true,
    }
  }

  if (code.includes('BUDGET_EXHAUSTED')) {
    const b = extractBudgetNumbers(input)
    const quotaText = b.used && b.cap
      ? `当前已用 ${b.used}${b.unit ? ` ${b.unit}` : ''}，额度上限 ${b.cap}${b.unit ? ` ${b.unit}` : ''}。`
      : rawMsg
        ? `额度信息：${rawMsg}。`
        : '请联系管理员查看当前额度用量与上限。'
    return {
      ...base,
      kind: 'budget_exhausted',
      title: 'AI 调用额度已用尽',
      hint: `${quotaText} 本次未预占成功、未产生计费调用，系统不会自动重试，您的输入已保留。可转人工服务或使用人工办理通道。`,
      showBudget: true,
      budgetUsed: b.used,
      budgetCap: b.cap,
      budgetUnit: b.unit,
    }
  }

  if (code.includes('12_033_CONSTRAINT')) {
    return {
      ...base,
      kind: 'constraint',
      title: '不符合工具约束或命中硬禁规则',
      hint: `${rawMsg || '参数格式、必填字段不满足，或操作属于系统硬禁动作（审批/授权/资金/退款等不可由 AI 执行）。'} 已填内容已保留，请修改后重试。`,
    }
  }
  if (code.includes('12_033_REFERENCE')) {
    return {
      ...base,
      kind: 'reference',
      title: '工具方法或权限点引用未登记',
      hint: `${rawMsg || '所选业务方法不在受控工具白名单内，或权限点未在权限目录登记。'} 已填内容已保留，请调整后再提交。`,
    }
  }
  if (code.includes('CONFIRM_REQUIRED')) {
    return {
      ...base,
      kind: 'confirm_required',
      title: '须由本人明确确认后才能执行',
      hint: rawMsg
        ? `${rawMsg} 未勾选确认时操作不会执行，输入已保留；若提示非本人操作，请由原确认人登录后处理。`
        : '操作预览必须由原确认人本人勾选确认。未确认不会执行任何业务变更，输入已保留。',
    }
  }
  if (code.includes('TICKET_CONFIRM')) {
    if (rawMsg.includes('分类')) {
      return {
        ...base,
        kind: 'constraint',
        title: '工单分类暂未配置',
        hint: '服务端尚未配置可用的工单分类，暂时无法直接生成工单。您的标题与摘要已保留，可先使用「请求人工」由坐席协助登记。',
      }
    }
    if (status === 422 && (rawMsg.includes('160') || rawMsg.includes('2000') || rawMsg.includes('字符') || rawMsg.includes('字'))) {
      return {
        ...base,
        kind: 'validation',
        title: '工单标题或摘要超长（422）',
        hint: `${rawMsg}。标题须不超过 160 字、摘要须不超过 2000 字；您填写的标题与摘要已保留，本次未创建工单，请精简后重新确认提交。`,
      }
    }
    return {
      ...base,
      kind: 'confirm_required',
      title: '转工单须明确确认',
      hint: rawMsg ? `${rawMsg} 请核对标题与必要摘要并勾选确认后再提交。` : '请先勾选确认必要摘要后再提交工单，当前编辑内容已保留。',
    }
  }
  if (code.includes('CONSENT_REQUIRED')) {
    return {
      ...base,
      kind: 'confirm_required',
      title: '须取得明确授权',
      hint: `${rawMsg || '请勾选同意授权并填写有效联系方式。'} 未获授权不会转交您的联系方式，已填内容已保留。`,
    }
  }
  if (code.includes('HANDOFF_EXISTS')) {
    return {
      ...base,
      kind: 'handoff_active',
      title: '人工服务已在处理中',
      hint: '该会话已有一条进行中的人工服务请求（无需重复提交）。正在为您同步最新会话状态，后续消息将由人工坐席跟进。',
      reloadConversation: true,
    }
  }
  if (code.includes('CHAT_ENDED') || code.includes('HANDOFF_ENDED') || (status === 409 && /^12_0(27|28|29)_STREAM$/.test(code))) {
    const isClosedStream = status === 409 && /^12_0(27|28|29)_STREAM$/.test(code)
    return {
      ...base,
      kind: 'chat_ended',
      title: code.includes('HANDOFF_ENDED') ? '人工接管已结束或归属已变更' : '会话已结束',
      hint: isClosedStream
        ? `${rawMsg || '会话已关闭'}。实时流订阅已终止且不会自动重连；您的输入已保留，如需继续智能问答请开启新会话。`
        : rawMsg ? `${rawMsg} 会话已结束、不能继续发送，实时流同步已停止且不会自动重发；如需继续智能问答，请重新开启新会话（输入已保留）。` : '会话状态已变化，输入已保留；如需继续智能问答，请重新开启新会话。',
      reloadConversation: true,
    }
  }
  if (status === 412 || status === 428 || code.includes('STALE_VERSION') || code.includes('VERSION_CONFLICT') || code.includes('VERSION_MISMATCH') || code === 'VERSION_REQUIRED') {
    return {
      ...base,
      kind: 'stale_version',
      title: '会话版本已更新',
      hint: '会话已在其他窗口或人工坐席侧发生变化。系统不会自动重发本次问题（避免重复扣减额度），正在为您刷新最新版本号；您的输入已保留，请确认后手动再次发送。',
      refreshVersion: true,
      reloadConversation: true,
    }
  }
  if (code.includes('AGENT_OFFLINE') || code.includes('MODEL_UNAVAILABLE') || code === '12_013_AGENT_OFFLINE') {
    return {
      ...base,
      kind: 'agent_offline',
      title: '智能服务入口当前不可用',
      hint: '该入口未开放、已停用、不在投放时段或模型连接暂不可用。您可以检查渠道 ID，或使用下方「转咨询留言 / 转人工」由工作人员跟进。',
    }
  }
  if (code.includes('ORIGIN_FORBIDDEN') || code.includes('01_025_ORIGIN') || code === 'SITE_UNAVAILABLE') {
    return {
      ...base,
      kind: 'scope_forbidden',
      title: code === 'SITE_UNAVAILABLE' ? '站点当前未开放智能服务' : '当前访问来源未获授权',
      hint: code === 'SITE_UNAVAILABLE'
        ? '站点尚未发布或暂不可用，请稍后再试。'
        : '当前访问来源未获授权，请通过已核准的官网域名访问本服务。系统已停止后续自动请求。',
    }
  }
  if (status === 400 && (code.includes('_CURSOR') || code.includes('_STREAM') || rawMsg.includes('after'))) {
    return {
      ...base,
      kind: 'validation',
      title: '读取游标 after 参数无效（400）',
      hint: `${rawMsg || 'after 须为非负整数'}。系统不会发送非法游标也不会重发问题；请点击「重连并补齐」从有效消息序号重新同步。`,
      reloadConversation: false,
    }
  }
  if (code.includes('_STREAM') || code.includes('CURSOR_INVALID')) {
    return {
      ...base,
      kind: 'unavailable',
      title: '流式连接已中断或游标失效',
      hint: '系统不会重发您的问题；请点击「重连并补齐」通过消息序号游标拉取已落库内容，避免重复气泡与重复计费。',
      reloadConversation: false,
    }
  }
  if (code.includes('ANSWER_INVALID')) {
    return {
      ...base,
      kind: 'validation',
      title: '该回答当前不可评价',
      hint: `${rawMsg ? `${rawMsg} ` : ''}目标回答可能不存在、已被清理、非智能体/坐席回答或不属于当前会话（不会透露他人记录是否存在）。您的评价文字已保留，已同步最新会话消息，请重新选择回答。`,
      reloadConversation: true,
    }
  }
  if (code === '12_017_CHAT_SCOPE' || code === '12_022_CHAT_SCOPE') {
    if (rawMsg.includes('不可访问') || rawMsg.includes('权限已失效')) {
      return {
        ...base,
        kind: 'scope_forbidden',
        title: '会话或资料访问受限',
        hint: `${rawMsg}。会话归属或访问权限已失效，为保护隐私已清空当前会话内容；请重新开启新会话（输入已保留）。`,
        reloadConversation: true,
      }
    }
    return {
      ...base,
      kind: 'validation',
      title: '转人工原因不符合要求',
      hint: `${rawMsg || '转接原因须为 1~300 字'}。请填写 1~300 字原因后重新提交，本次未创建重复接管申请，您的输入已保留。`,
    }
  }
  if (code === '12_030_SESSION' || code === '12_031_SESSION') {
    return {
      ...base,
      kind: 'scope_forbidden',
      title: code === '12_030_SESSION' ? '公开会话凭证已失效（401 12_030_SESSION）' : '客户会话访问已失效（401 12_031_SESSION）',
      hint: rawMsg || '会话身份或归属已变化，为保护隐私已清空当前会话内容；请开启新会话（输入已保留）。',
      reloadConversation: true,
    }
  }
  if (code.includes('CHAT_SCOPE') || code.includes('FIELD_DENIED') || code.includes('SOURCE_CHANGED')) {
    return {
      ...base,
      kind: 'scope_forbidden',
      title: code.includes('SOURCE_CHANGED') ? '原业务记录已变更' : '会话或资料访问受限',
      hint: rawMsg || '会话仅限当前身份与所属企业访问；若您切换了访客身份或企业上下文，请开启新会话。',
      reloadConversation: true,
    }
  }
  if (isRateInvalidOrDuplicate(code)) {
    return {
      ...base,
      kind: 'validation',
      title: code.endsWith('_DUPLICATE') ? '该回答已评价' : '评价内容不符合要求',
      hint: rawMsg || '每条回答只能提交一次评价，请勿重复提交。',
      reloadConversation: true,
    }
  }
  if (status === 429 || code.includes('RATE') || code.includes('LIMIT')) {
    const retryText = input.retryAfter ? `请于约 ${input.retryAfter} 秒后手动重试。` : '请稍候片刻后手动重试。'
    return {
      ...base,
      kind: 'rate_limit',
      title: '请求过于频繁',
      hint: `平台已对当前来源限频以保护服务稳定。${retryText} 输入已保留，系统不会自动重发。`,
    }
  }
  if (status === 401 || code.includes('SESSION_REQUIRED') || code.includes('LOGIN_REQUIRED')) {
    return {
      ...base,
      kind: 'login_required',
      title: '登录状态已失效',
      hint: '请先登录客户中心后再继续使用客户智能服务。',
      reloadConversation: true,
    }
  }
  if (status === 403 || code === 'FORBIDDEN' || code.includes('_FORBIDDEN') && status !== 503) {
    return {
      ...base,
      kind: 'scope_forbidden',
      title: '当前身份无权执行该操作',
      hint: rawMsg || '服务端按当前账号、企业与权限点拒绝了本次请求，已填输入已保留。',
    }
  }
  if (status === 404 || code === 'NOT_FOUND' || code.includes('_HIDDEN')) {
    return {
      ...base,
      kind: 'scope_forbidden',
      title: '对象不存在或不可见',
      hint: '未找到对应会话或该对象不在您的授权范围内。',
    }
  }
  if (status === 422 || status === 400) {
    return {
      ...base,
      kind: 'validation',
      title: '请检查填写内容',
      hint: rawMsg || '填写内容未通过服务端校验，请核对标红字段（输入已保留）。',
    }
  }
  if (status >= 500 || status === 0 || code === 'UPSTREAM_UNAVAILABLE' || code === 'UPSTREAM_ERROR') {
    return {
      ...base,
      kind: 'unavailable',
      title: '服务暂时不可用',
      hint: rawMsg
        ? `${rawMsg}（本次结果未确认，系统不会自动重发，避免重复记账或重复提交；您的输入已保留。）`
        : '后端服务暂不可用，本次结果未确认。系统不会自动重发以避免重复计费或重复提交；您的输入已保留，请稍后手动重试或转人工。',
    }
  }
  return base
}

export function canSendInConversation(state: string, sending: boolean): boolean {
  // human（人工接管中）允许继续发送给人工坐席（后端在 human 下仅落消息不调用模型）；
  // closed 不允许发送；sending 中防重复提交。
  return !sending && state !== 'closed' && state !== ''
}
