// UI-12-05 / UI-12-06 共享会话状态机与双游标同步组合式（CT-13 / CT-14 / B5M12-18）
// 硬约束：
// 1) 写失败（含 12_014/019_BUDGET_EXHAUSTED、12_024_PROVIDER_BLOCKED、412/428、12_011_CONSENT_REQUIRED）保留草稿输入，绝不自动重发写请求；
// 2) SSE 按 after 游标增量渲染并按 event_id/message_id/seq 去重，断线重连只拉 stream + messages，绝不重调 014/019；
// 3) 企业切换或会话撤权时中止全部连接并同步清空消息、游标、草稿、引用与评价状态。
import { computed, ref } from 'vue'
import {
  applyHistoryItems,
  applySseFrame,
  buildAiIdempotencyKey,
  buildConversationBody,
  canSendInConversation,
  describeAiError,
  extractConversationId,
  historyAfterSeq,
  nextRowVersionFromSend,
  normalizeConversationDetail,
  type AiConversationMeta,
  type AiErrorView,
  type AiMessageBubble,
  validateChannelId,
  validateConversationSubject,
  validateFeedbackInput,
  validateHandoffReason,
  validateMessageBody,
} from '#shared/utils/ai'
import { aiBffRequest, consumeAiSse, type AiHttpResponse } from '../utils/aiClient'

export interface AiScopeGuard {
  epoch: () => number
  customerId: () => string | null
  isCurrent: (epoch: number, customerId: string | null, signal?: AbortSignal) => boolean
}

export interface UseAiConversationOptions {
  bffBase: '/api/ai/public' | '/api/ai/portal'
  visitorKey?: () => string
  ensureCsrf?: () => Promise<string>
  guard?: AiScopeGuard
  onPersistRoute?: (conversationId: string | null, channelId?: string) => void
}

export function useAiConversation(options: UseAiConversationOptions) {
  const conversationId = ref<string | null>(null)
  const convState = ref('')
  const rowVersion = ref(0)
  const lastSeq = ref(0)
  const welcome = ref<string | null>(null)
  const bubbles = ref<AiMessageBubble[]>([])
  const draft = ref('')
  const subject = ref('')

  const starting = ref(false)
  const sending = ref(false)
  const syncing = ref(false)
  const handoffSubmitting = ref(false)
  const feedbackPending = ref<string[]>([])

  const errorView = ref<AiErrorView | null>(null)
  const inputError = ref<string | null>(null)
  const streamNotice = ref('')
  const handoffNotice = ref('')
  const handoffWaiting = ref(false)
  const contextNotice = ref('')
  const agentOffline = ref(false)
  const originBlocked = ref(false)
  const visitorSessionReady = ref(false)

  const ratedMap = ref<Record<string, 'up' | 'down'>>({})
  const feedbackErrors = ref<Record<string, string>>({})
  const downDraft = ref<Record<string, string>>({})
  const downOpenFor = ref<string | null>(null)

  const lastStreamAfter = ref('0')
  const lastHistorySeq = ref(0)

  let streamAbort: AbortController | null = null
  let opSeq = 0
  let sendIdemKey = ''
  let sendFingerprint = ''
  let startIdemKey = ''
  let handoffIdemKey = ''
  const fbIdemKeys: Record<string, string> = {}

  const canSend = computed(() => canSendInConversation(convState.value, sending.value) && !originBlocked.value && Boolean(conversationId.value))

  function snapshotScope() {
    return {
      epoch: options.guard ? options.guard.epoch() : 0,
      customerId: options.guard ? options.guard.customerId() : null,
      op: opSeq,
    }
  }

  function scopeStillValid(s: { epoch: number; customerId: string | null; op: number }, signal?: AbortSignal): boolean {
    if (s.op !== opSeq) return false
    if (signal?.aborted) return false
    if (!options.guard) return true
    return options.guard.isCurrent(s.epoch, s.customerId, signal)
  }

  function abortStream() {
    if (streamAbort) {
      streamAbort.abort()
      streamAbort = null
    }
  }

  function toErrorView(res: { status: number; code: string; message: string; errors?: unknown; data?: unknown; details?: Record<string, unknown> | null; retryAfter?: string | null }): AiErrorView {
    return describeAiError({
      status: res.status,
      code: res.code,
      message: res.message,
      errors: res.errors,
      data: res.data,
      details: res.details,
      retryAfter: res.retryAfter,
    })
  }

  async function setPortalCsrfHeader(): Promise<string> {
    if (!options.ensureCsrf) return ''
    return options.ensureCsrf()
  }

  function clearConversationState(opts: { keepDraft?: boolean } = {}) {
    opSeq += 1
    abortStream()
    conversationId.value = null
    convState.value = ''
    rowVersion.value = 0
    lastSeq.value = 0
    welcome.value = null
    bubbles.value = []
    if (!opts.keepDraft) draft.value = ''
    lastStreamAfter.value = '0'
    lastHistorySeq.value = 0
    ratedMap.value = {}
    feedbackErrors.value = {}
    downDraft.value = {}
    downOpenFor.value = null
    handoffNotice.value = ''
    handoffWaiting.value = false
    handoffIdemKey = ''
    sendIdemKey = ''
    sendFingerprint = ''
    agentOffline.value = false
    for (const k of Object.keys(fbIdemKeys)) delete fbIdemKeys[k]
  }

  function clearAllPrivate() {
    clearConversationState()
    subject.value = ''
    errorView.value = null
    inputError.value = null
    streamNotice.value = ''
    contextNotice.value = ''
    originBlocked.value = false
    visitorSessionReady.value = false
  }

  // API-01-025 建立本站访客会话 Cookie（仅公开域）；01_025_ORIGIN 失败时停止一切后续请求
  async function ensureVisitorSession(force = false): Promise<boolean> {
    if (!options.visitorKey || options.bffBase !== '/api/ai/public') return true
    if (!force && (visitorSessionReady.value || (typeof document !== 'undefined' && document.cookie.includes('hope_visitor=')))) {
      visitorSessionReady.value = true
      return true
    }
    try {
      const res = await fetch('/api/public/visitor-sessions', {
        method: 'POST',
        credentials: 'include',
        cache: 'no-store',
        headers: {
          'Content-Type': 'application/json',
          Accept: 'application/json',
          'Idempotency-Key': buildAiIdempotencyKey('025'),
          'X-Request-ID': globalThis.crypto?.randomUUID?.() || buildAiIdempotencyKey('req'),
        },
        body: JSON.stringify({}),
      })
      const body = (await res.json().catch(() => null)) as Record<string, unknown> | null
      const code = typeof body?.code === 'string' ? body.code : res.ok ? 'OK' : 'UPSTREAM_ERROR'
      const message = typeof body?.message === 'string' ? body.message : ''
      if (!res.ok) {
        errorView.value = describeAiError({ status: res.status, code, message })
        if (code.includes('01_025_ORIGIN') || code.includes('ORIGIN_FORBIDDEN')) originBlocked.value = true
        return false
      }
      visitorSessionReady.value = true
      return true
    } catch {
      errorView.value = describeAiError({
        status: 503,
        code: 'NETWORK_UNAVAILABLE',
        message: '建立本站访客会话时网络异常，本次未继续发送任何会话请求',
      })
      return false
    }
  }

  async function refreshDetail(): Promise<boolean> {
    const cid = conversationId.value
    if (!cid || originBlocked.value) return false
    const s = snapshotScope()
    const res = await aiBffRequest(`${options.bffBase}/conversations/${cid}`, {
      visitorKey: options.visitorKey?.(),
    })
    if (!scopeStillValid(s)) return false
    if (!res.ok) {
      handleReadFailure(res)
      return false
    }
    applyDetail(res.data, res.etag)
    return true
  }

  function applyDetail(data: unknown, etag?: string | null) {
    const meta: AiConversationMeta = normalizeConversationDetail(data, etag)
    if (meta.state) convState.value = meta.state
    if (meta.state === 'human' || meta.state === 'closed') handoffWaiting.value = false
    if (meta.rowVersion > 0) rowVersion.value = meta.rowVersion
    if (meta.lastSeq >= 0) lastSeq.value = meta.lastSeq
    if (meta.welcome) welcome.value = meta.welcome
  }

  function handleReadFailure(res: { status: number; code: string; message: string; errors?: unknown; details?: Record<string, unknown> | null }) {
    const view = toErrorView(res)
    const isSessionRevokedScope = res.status === 422 && res.code.endsWith('_CHAT_SCOPE') && /不可访问|权限已失效/.test(res.message || '')
    if (res.status === 401 || isSessionRevokedScope) {
      // 401（12_030_SESSION / 12_031_SESSION / PORTAL_LOGIN_REQUIRED）或 422 会话范围失效：
      // 立即清空会话内容与本地游标（不残留他人/旧企业消息），保留输入草稿供复制，URL 移除旧 conv 深链
      clearConversationState({ keepDraft: true })
      errorView.value = null
      if (options.bffBase === '/api/ai/public' && options.visitorKey) visitorSessionReady.value = false
      options.onPersistRoute?.(null)
      if (isSessionRevokedScope) {
        contextNotice.value = `当前会话访问范围或权限已失效（${res.code}），已停止同步并隐藏原会话内容；您的输入已保留，可开启新会话或联系工作人员。`
      } else if (options.bffBase === '/api/ai/portal') {
        contextNotice.value = `客户会话访问已失效（${res.code || '12_031_SESSION'}）：登录状态、企业上下文或会话归属已变更。为保护数据安全已清空当前会话内容，请重新登录客户中心或确认所选企业后重新开启会话；您的输入已保留。`
      } else {
        contextNotice.value = `公开会话凭证已失效或不属于当前浏览器（${res.code || '12_030_SESSION'}），为保护隐私已清空原会话内容与本地游标；您的输入已保留，请点击「开启新会话」重新咨询。`
      }
      return
    }
    errorView.value = view
  }

  async function pullHistory(afterSeq?: number): Promise<boolean> {
    const cid = conversationId.value
    if (!cid || originBlocked.value) return false
    const s = snapshotScope()
    const afterFixed = afterSeq !== undefined ? afterSeq : historyAfterSeq(bubbles.value, lastHistorySeq.value)
    let cursor: string | null = null
    try {
      for (let pageIdx = 0; pageIdx < 50; pageIdx += 1) {
        const res: AiHttpResponse = await aiBffRequest(`${options.bffBase}/conversations/${cid}/messages`, {
          query: { after: afterFixed, cursor: cursor || undefined, limit: 50 },
          visitorKey: options.visitorKey?.(),
        })
        if (!scopeStillValid(s)) return false
        if (!res.ok) {
          handleReadFailure(res)
          return false
        }
        bubbles.value = applyHistoryItems(bubbles.value, res.items || [])
        for (const b of bubbles.value) {
          if (b.seq > lastHistorySeq.value) lastHistorySeq.value = b.seq
          if (String(b.seq) > String(Number(lastStreamAfter.value)) && b.seq > Number(lastStreamAfter.value)) {
            lastStreamAfter.value = String(b.seq)
          }
        }
        lastSeq.value = Math.max(lastSeq.value, lastHistorySeq.value)
        const page = res.page
        if (!page?.has_more || !page.next_cursor || page.next_cursor === cursor) break
        cursor = page.next_cursor
      }
      return true
    } catch {
      if (!scopeStillValid(s)) return false
      streamNotice.value = '网络连接中断，消息可能未完全同步。请点击「重连并补齐」，系统不会重复发送问题。'
      return false
    }
  }

  async function pullStream(): Promise<boolean> {
    const cid = conversationId.value
    if (!cid || originBlocked.value) return false
    const s = snapshotScope()
    abortStream()
    const ctrl = new AbortController()
    streamAbort = ctrl
    try {
      const r = await consumeAiSse(`${options.bffBase}/conversations/${cid}/stream`, {
        visitorKey: options.visitorKey?.(),
        after: lastStreamAfter.value,
        signal: ctrl.signal,
        onFrame: (frame) => {
          if (!scopeStillValid(s, ctrl.signal)) return
          if (frame.id && /^\d+$/.test(frame.id.trim())) {
            const n = Number(frame.id.trim())
            if (n > Number(lastStreamAfter.value)) lastStreamAfter.value = String(n)
          }
          bubbles.value = applySseFrame(bubbles.value, frame)
        },
      })
      if (!scopeStillValid(s, ctrl.signal)) return false
      return r.completed
    } catch (e) {
      if ((e as Error)?.name === 'AbortError') return false
      if (!scopeStillValid(s)) return false
      const err = e as Error & { status?: number; code?: string }
      // 409 *_STREAM 为会话已结束终态：绝不自动重连；400 after 非法：纠正游标后按消息序号补拉，绝不重发消息
      if (err?.status === 409) {
        convState.value = 'closed'
        streamNotice.value = `会话已结束或实时订阅已终止（${err.code || '12_0xx_STREAM'} 409），系统不会自动重连流式推送；下方仅按消息序号补拉已落库消息（不会重复发送问题），您可开启新会话继续咨询。`
      } else if (err?.status === 400) {
        streamNotice.value = `流式游标 after 参数无效（400，${err.message || 'after 须为非负整数'}），已纠正游标并改用消息序号同步（不会重发问题）。`
        lastStreamAfter.value = String(Math.max(0, lastHistorySeq.value))
      } else {
        streamNotice.value = '流式连接暂时中断，正在按消息序号补拉；也可手动点击「重连并补齐」。'
      }
      return false
    } finally {
      if (streamAbort === ctrl) streamAbort = null
    }
  }

  async function syncAll(): Promise<boolean> {
    if (!conversationId.value || syncing.value) return false
    syncing.value = true
    try {
      const stOk = await pullStream()
      if (!conversationId.value) return false
      const ok = await pullHistory(lastHistorySeq.value)
      if (ok && stOk) streamNotice.value = ''
      return ok
    } finally {
      syncing.value = false
    }
  }

  async function startConversation(channelIdRaw: string, subjectRaw?: string): Promise<boolean> {
    if (starting.value || originBlocked.value) return false
    const ch = validateChannelId(channelIdRaw)
    if (!ch.ok) {
      inputError.value = ch.message
      return false
    }
    const sub = validateConversationSubject(subjectRaw !== undefined ? subjectRaw : subject.value)
    if (!sub.ok) {
      inputError.value = sub.message
      return false
    }
    if (options.bffBase === '/api/ai/public') {
      const okVisitor = await ensureVisitorSession(false)
      if (!okVisitor) return false
    }

    const s = snapshotScope()
    starting.value = true
    inputError.value = null
    errorView.value = null
    startIdemKey ||= buildAiIdempotencyKey('start')
    try {
      const csrfToken = await setPortalCsrfHeader()
      if (!scopeStillValid(s)) return false
      const res = await aiBffRequest(`${options.bffBase}/conversations`, {
        method: 'POST',
        body: buildConversationBody({ channelId: ch.value, subject: sub.value }),
        csrfToken,
        visitorKey: options.visitorKey?.(),
        idempotencyKey: startIdemKey,
      })
      if (!scopeStillValid(s)) return false
      if (!res.ok) {
        const view = toErrorView(res)
        errorView.value = view
        if (view.kind === 'agent_offline') agentOffline.value = true
        return false
      }
      const newId = extractConversationId(res.data) || (typeof res.data?.conversation_id === 'string' ? res.data.conversation_id : '')
      if (!newId) {
        errorView.value = describeAiError({ status: 502, code: 'UPSTREAM_ERROR', message: '服务端未返回有效会话标识，请稍后重试' })
        return false
      }
      clearConversationState({ keepDraft: true })
      contextNotice.value = ''
      conversationId.value = newId
      const d = (res.data || {}) as Record<string, unknown>
      convState.value = typeof d.state === 'string' && d.state ? d.state : 'bot'
      rowVersion.value = nextRowVersionFromSend(d, 1)
      if (typeof d.welcome === 'string' && d.welcome) welcome.value = d.welcome
      startIdemKey = ''
      options.onPersistRoute?.(newId, ch.value)
      await refreshDetail()
      if (!scopeStillValid(s)) return true
      await syncAll()
      return true
    } finally {
      starting.value = false
    }
  }

  async function restoreConversation(convIdRaw: string): Promise<boolean> {
    const id = String(convIdRaw || '').trim()
    if (!validateChannelId(id).ok) return false
    if (options.bffBase === '/api/ai/public') {
      const okVisitor = await ensureVisitorSession(false)
      if (!okVisitor) return false
    }
    clearConversationState()
    conversationId.value = id
    const s = snapshotScope()
    const ok = await refreshDetail()
    if (!scopeStillValid(s)) return false
    if (!ok) {
      // 深链会话不可访问：清空本地所有痕迹并提示新开会话，不泄露任何片段（保留 handleReadFailure 已写入的精确 401 原因）
      clearConversationState({ keepDraft: true })
      contextNotice.value = contextNotice.value || '当前会话不可访问或不属于当前身份，请开启新对话。'
      options.onPersistRoute?.(null)
      return false
    }
    await pullHistory(0)
    return true
  }

  async function sendMessage(textOverride?: string): Promise<boolean> {
    if (sending.value || originBlocked.value) return false
    if (textOverride !== undefined) draft.value = textOverride
    const v = validateMessageBody(draft.value)
    if (!v.ok) {
      inputError.value = v.message
      return false
    }
    inputError.value = null
    errorView.value = null

    // human（人工接管中）允许继续给坐席留言（后端不调模型、不预占额度），closed 禁发
    if (conversationId.value && convState.value === 'closed') {
      inputError.value = '本会话已结束，请开启新会话后继续咨询'
      return false
    }
    if (conversationId.value && convState.value === '' ) {
      await refreshDetail()
      if (!conversationId.value) return false
    }

    const s = snapshotScope()
    sending.value = true
    const fp = `${conversationId.value || 'new'}:${v.value}`
    if (!sendIdemKey || sendFingerprint !== fp) {
      sendIdemKey = buildAiIdempotencyKey('send')
      sendFingerprint = fp
    }

    try {
      const csrfToken = await setPortalCsrfHeader()
      if (!scopeStillValid(s)) return false
      // 未开会话时若草稿已就绪，先经 refreshDetail 补齐版本号
      if (rowVersion.value < 1) await refreshDetail()
      if (!scopeStillValid(s)) return false

      const res = await aiBffRequest(`${options.bffBase}/conversations/${conversationId.value}/messages`, {
        method: 'POST',
        body: { body: v.value },
        ifMatch: rowVersion.value > 0 ? rowVersion.value : null,
        csrfToken,
        visitorKey: options.visitorKey?.(),
        idempotencyKey: sendIdemKey,
      })
      if (!scopeStillValid(s)) return false

      if (!res.ok) {
        const view = toErrorView(res)
        errorView.value = view
        if (res.status === 401) {
          handleReadFailure(res)
          return false
        }
        if (view.kind === 'chat_ended') convState.value = 'closed'
        if (view.refreshVersion || view.reloadConversation) {
          await refreshDetail()
        }
        // 草稿 draft.value 原样保留，不自动重发
        return false
      }

      sendIdemKey = ''
      sendFingerprint = ''
      draft.value = ''
      rowVersion.value = nextRowVersionFromSend(res.data, rowVersion.value + 1)
      await refreshDetail()
      if (!scopeStillValid(s)) return true
      await syncAll()
      return true
    } catch {
      if (!scopeStillValid(s)) return false
      errorView.value = describeAiError({
        status: 503,
        code: 'NETWORK_UNAVAILABLE',
        message: '发送请求未确认送达（网络异常），系统未自动重发，您的输入已保留',
      })
      return false
    } finally {
      sending.value = false
    }
  }

  async function reconnect(): Promise<boolean> {
    if (!conversationId.value) return false
    errorView.value = null
    await refreshDetail()
    return syncAll()
  }

  async function submitFeedback(messageId: string, rating: 'up' | 'down', detailRaw?: string): Promise<boolean> {
    if (feedbackPending.value.includes(messageId)) return false
    const detail = detailRaw !== undefined ? detailRaw : rating === 'down' ? downDraft.value[messageId] || '' : ''
    const v = validateFeedbackInput({ messageId, rating, detail })
    if (!v.ok) {
      feedbackErrors.value = { ...feedbackErrors.value, [messageId]: v.message }
      return false
    }
    feedbackPending.value = [...feedbackPending.value, messageId]
    feedbackErrors.value = { ...feedbackErrors.value, [messageId]: '' }
    const fbKeyName = `${messageId}:${rating}`
    fbIdemKeys[fbKeyName] ||= buildAiIdempotencyKey('fb')
    try {
      const csrfToken = await setPortalCsrfHeader()
      const res = await aiBffRequest(`${options.bffBase}/feedback`, {
        method: 'POST',
        body: v.value,
        csrfToken,
        visitorKey: options.visitorKey?.(),
        idempotencyKey: fbIdemKeys[fbKeyName],
      })
      if (res.ok) {
        ratedMap.value = { ...ratedMap.value, [messageId]: rating }
        delete fbIdemKeys[fbKeyName]
        downOpenFor.value = null
        downDraft.value = { ...downDraft.value, [messageId]: '' }
        return true
      }
      if (res.code.endsWith('_DUPLICATE')) {
        ratedMap.value = { ...ratedMap.value, [messageId]: rating }
        feedbackErrors.value = { ...feedbackErrors.value, [messageId]: '该回答已评价，感谢您的反馈' }
        downOpenFor.value = null
        return true
      }
      const view = toErrorView(res)
      feedbackErrors.value = { ...feedbackErrors.value, [messageId]: `${view.title}：${view.hint}` }
      if (view.reloadConversation) await pullHistory(historyAfterSeq(bubbles.value, lastHistorySeq.value))
      return false
    } finally {
      feedbackPending.value = feedbackPending.value.filter((id) => id !== messageId)
    }
  }

  async function requestHandoff(reasonRaw: string): Promise<boolean> {
    if (handoffSubmitting.value || !conversationId.value) {
      if (!conversationId.value) inputError.value = '请先开启会话后再请求人工服务'
      return false
    }
    const v = validateHandoffReason(reasonRaw)
    if (!v.ok) {
      inputError.value = v.message
      return false
    }
    const s = snapshotScope()
    handoffSubmitting.value = true
    handoffIdemKey ||= buildAiIdempotencyKey('ho')
    try {
      const csrfToken = await setPortalCsrfHeader()
      const res = await aiBffRequest(`${options.bffBase}/conversations/${conversationId.value}/handoff`, {
        method: 'POST',
        body: { reason: v.value },
        ifMatch: rowVersion.value > 0 ? rowVersion.value : undefined,
        csrfToken,
        visitorKey: options.visitorKey?.(),
        idempotencyKey: handoffIdemKey,
      })
      if (!scopeStillValid(s)) return false
      if (res.ok) {
        handoffIdemKey = ''
        const d = (res.data || {}) as Record<string, unknown>
        const st = typeof d.state === 'string' && d.state ? d.state : 'waiting'
        handoffWaiting.value = st === 'waiting'
        // 新契约（86fdeae）：017/022 仅创建 waiting 接管单并返回 fallback=leave_message，不把会话置 human
        handoffNotice.value = st === 'waiting'
          ? `已提交转人工请求，当前为待坐席受理状态（waiting，fallback=${typeof d.fallback === 'string' ? d.fallback : 'leave_message'}）。坐席受理前会话仍保持原状态（机器人侧），此期间您继续发送的消息将作为留言留存、不调用模型也不产生模型费用；坐席受理后会话进入人工处理（human）并在此回复您。`
          : '已提交转人工请求，坐席接入后将在此会话直接回复您（无需重复提交）。'
        errorView.value = null
        await refreshDetail()
        await pullHistory(historyAfterSeq(bubbles.value, lastHistorySeq.value))
        return true
      }
      const view = toErrorView(res)
      if (view.kind === 'handoff_active') {
        handoffIdemKey = ''
        handoffNotice.value = '人工服务已在处理中（无需重复提交），坐席接入后将在此回复。'
        errorView.value = null
        await refreshDetail()
        await pullHistory(historyAfterSeq(bubbles.value, lastHistorySeq.value))
        return true
      }
      errorView.value = view
      return false
    } finally {
      handoffSubmitting.value = false
    }
  }

  function postContextFailureHook(convId: string): Promise<void> {
    // 供转咨询成功后触发一次历史补齐（若有系统消息）
    if (conversationId.value !== convId) return Promise.resolve()
    return pullHistory(historyAfterSeq(bubbles.value, lastHistorySeq.value)).then(() => undefined)
  }

  return {
    conversationId,
    convState,
    rowVersion,
    lastSeq,
    welcome,
    bubbles,
    draft,
    subject,
    starting,
    sending,
    syncing,
    handoffSubmitting,
    feedbackPending,
    errorView,
    inputError,
    streamNotice,
    handoffNotice,
    handoffWaiting,
    contextNotice,
    agentOffline,
    originBlocked,
    visitorSessionReady,
    ratedMap,
    feedbackErrors,
    downDraft,
    downOpenFor,
    lastStreamAfter,
    lastHistorySeq,
    canSend,
    startConversation,
    restoreConversation,
    refreshDetail,
    sendMessage,
    syncAll,
    reconnect,
    submitFeedback,
    requestHandoff,
    clearConversationState,
    clearAllPrivate,
    abortStream,
    ensureVisitorSession,
    postContextFailureHook,
  }
}
