<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import {
  createContextConversation, createStaffConversation, feedbackStaff, getAiMessage, getMyOperations,
  getStaffConversationDetail, listAiChannels, listAiConversations, listAiQuotas, readStaffMessages,
  sendStaffMessage, streamStaffEvents, type AiRow,
} from '@/lib/apiAi'
import {
  aiStaleVersionCompare, charLength, computeBudgetMetrics, describeAiError, formatAiDateTime, isUuid,
  modelFeeView, normalizeCitations, shortId, validateConversationCreateForm,
  validateFeedbackForm, validateG14Input, validateMessageInput, AI_FEEDBACK_RATING_OPTIONS,
  type FieldErrors,
} from '@/lib/aiRules'
import { G14_RESOURCES, stateLabel } from '@/lib/aiCatalog'
import {
  applyHistoryItems, applySseFrame, bubbleText, createStreamState, historyAfterSeq, resetStreamCursor,
  resetStreamState, streamAfterCursor, type ChatBubble,
} from '@/lib/aiStream'
import AiErrorAlert from '@/components/ai/AiErrorAlert.vue'
import AiCitationPanel from '@/components/ai/AiCitationPanel.vue'

const route = useRoute()
const router = useRouter()
const session = useSessionStore()
const can = (perm: string) => session.can(perm)
const describeAiErrorLocal = describeAiError

// ---------------- 渠道与开会话 ----------------
const channels = ref<AiRow[]>([])
const channelsLoading = ref(false)
const channelsNote = ref('')
const selectedChannelId = ref(String(route.query.channel || ''))
const subjectInput = ref('')
const openCreating = ref(false)
const openError = ref<unknown | null>(null)

async function loadChannels() {
  if (!can('api.12.053')) {
    channels.value = []
    channelsNote.value = '当前账号无 api.12.053（渠道台账查询）权限：可在上方直接粘贴已投放的员工渠道 channel_id（或从员工入口深链携带 channel 参数进入）。'
    return
  }
  channelsLoading.value = true
  try {
    const res = await listAiChannels({ limit: 100 })
    channels.value = res.items.filter((c) => c.channel === 'staff' && c.enabled !== false)
    channelsNote.value = channels.value.length ? '' : '暂无启用中的员工（staff）渠道；请先由管理员在「智能体与投放」发布并开启 staff 渠道，或直接输入 channel_id。'
  } catch (e) {
    channels.value = []
    channelsNote.value = `员工渠道列表加载失败（${(e as Error).message || '无权限'}），仍可手动输入 channel_id。`
  } finally {
    channelsLoading.value = false
  }
}

const staffChannelOptions = computed(() =>
  channels.value.map((c) => ({
    value: String(c.id),
    label: `${stateLabel('channelType', c.channel)} · ${shortId(c.id)} · ${c.starts_at ? String(c.starts_at).slice(0, 10) : ''} 起`,
  })),
)

// ---------------- G14 业务上下文带入（087） ----------------
const g14Open = ref(route.query.resource !== undefined)
const g14Form = reactive({
  resource: String(route.query.resource || 'crm_customer'),
  object_id: String(route.query.object_id || ''),
  source_version: String(route.query.source_version || '1'),
  field_keys: String(route.query.field_keys || '').split(',').map((s) => s.trim()).filter(Boolean) as string[],
  channel_id: String(route.query.channel || ''),
})
const g14Saving = ref(false)
const g14Error = ref<unknown | null>(null)
const g14FieldErrors = ref<FieldErrors>({})
const g14AllowedFields = computed(() => G14_RESOURCES.find((r) => r.value === g14Form.resource)?.fields || [])

async function openContextConversation() {
  g14Error.value = null
  g14FieldErrors.value = {}
  let payload: ReturnType<typeof validateG14Input>
  try {
    payload = validateG14Input({ ...g14Form, source_version: Number(g14Form.source_version), field_keys: [...g14Form.field_keys] })
  } catch (e) {
    g14Error.value = e
    return
  }
  g14Saving.value = true
  try {
    const res = await createContextConversation(payload)
    const cid = String(res.data.conversation_id || res.data.id || '')
    if (!isUuid(cid)) throw new Error('服务端未返回会话 ID')
    contextRefMap[cid] = {
      resource: String(payload.resource),
      object_id: String(payload.object_id),
      source_version: Number(payload.source_version),
      field_keys: [...payload.field_keys],
    }
    ElMessage.success('已基于授权字段开启业务上下文会话')
    g14Open.value = false
    await openConversation(cid, { reset: true })
  } catch (e) {
    g14Error.value = e
  } finally {
    g14Saving.value = false
  }
}

// 后台「从业务详情问 AI」跳转时，若仅带 channel/resource/object_id，用户确认版本与字段后再提交（不自动扣额度/建会话）

async function createNormalConversation() {
  openError.value = null
  let body: { channel_id: string; subject?: string }
  try {
    body = validateConversationCreateForm(selectedChannelId.value, subjectInput.value)
  } catch (e) {
    openError.value = e
    return
  }
  openCreating.value = true
  try {
    const res = await createStaffConversation(body)
    const cid = String(res.data.conversation_id || res.data.id || '')
    convRowVersion.value = Number(res.data.row_version || 1)
    convState.value = String(res.data.state || 'bot')
    welcomeNote.value = typeof res.data.welcome === 'string' ? res.data.welcome : ''
    ElMessage.success('员工智能会话已开启')
    await openConversation(cid, { reset: true, knownRowVersion: Number(res.data.row_version || 1) })
    subjectInput.value = ''
  } catch (e) {
    openError.value = e
  } finally {
    openCreating.value = false
  }
}

// ---------------- 我的会话列表（058，可选权限） ----------------
const myConvs = ref<AiRow[]>([])
const myConvsLoading = ref(false)
const myConvsError = ref<unknown | null>(null)
async function loadMyConversations() {
  myConvsError.value = null
  if (!can('api.12.058')) {
    myConvs.value = []
    return
  }
  myConvsLoading.value = true
  try {
    const res = await listAiConversations({ limit: 20 })
    myConvs.value = res.items
  } catch (e) {
    myConvsError.value = e
  } finally {
    myConvsLoading.value = false
  }
}

const deepLinkConvId = ref(String(route.query.conversation_id || route.query.conv || ''))

// ---------------- 会话详情、SSE 与双游标消息同步 ----------------
const streamState = reactive(createStreamState())
const convId = ref('')
const convState = ref('')
const convRowVersion = ref<number | null>(null)
const convLastSeq = ref(0)
const detailLoading = ref(false)
const detailError = ref<unknown | null>(null)
const historyError = ref<unknown | null>(null)
const welcomeNote = ref('')

const streamRunning = ref(false)
const streamStatus = ref('未连接实时流（发送消息或点击「同步/重连 SSE」获取增量）')
const lastReconnectCount = ref(0)
const syncInFlight = ref(false)
let streamAbort: AbortController | null = null
let activeConvToken = 0

const drafts = reactive<Record<string, string>>({})
const draftKey = computed(() => convId.value || '__new__')
const inputText = computed({
  get: () => drafts[draftKey.value] ?? '',
  set: (v: string) => { drafts[draftKey.value] = v },
})
const fileIdsText = ref('')
const sending = ref(false)
const sendError = ref<unknown | null>(null)
const sendNotice = ref('')
const streamError = ref<unknown | null>(null)
const composerBlocked = ref(false)
// 087 上下文会话引用快照（仅存 resource/object_id/source_version/field_keys，不存字段明文）
const contextRefMap = reactive<Record<string, { resource: string; object_id: string; source_version: number; field_keys: string[] }>>({})
const contextRefInfo = computed(() => contextRefMap[convId.value] || null)
const sendCompareRows = ref<Array<{ field: string; label: string; mine: string; theirs: string }>>([])
const messageListEl = ref<HTMLElement | null>(null)

const bubbles = computed<ChatBubble[]>(() => streamState.bubbles)
const remainingChars = computed(() => 8000 - charLength(inputText.value))

const composerDisabledReason = computed(() => {
  if (!convId.value) return '请先开启或选择一个员工会话后再提问。'
  if (!can('api.12.024')) return '当前账号缺少 api.12.024（员工发消息）权限，输入框已禁用。'
  if (convState.value === 'closed') return '会话已结束（state=closed），不能继续发送消息；草稿已保留供复制到新会话。'
  if (detailError.value) return '会话详情加载失败或访问权限已失效（401/403），已暂停发送以保护上下文数据。'
  if (composerBlocked.value) return '上下文原单版本或读取权限已变化（调岗/转交/撤权），该旧会话不可继续发送；草稿已保留供复制到新会话。'
  if (convState.value === 'human') return '会话正在人工接管中；当前服务端不会触发模型推理，如需模型回复请待会话交回机器人。'
  return ''
})

const feeInfo = modelFeeView(0, 'CNY')

const quotas = ref<AiRow[]>([])
const quotaRows = computed(() =>
  quotas.value.map((q) => ({
    id: String(q.id),
    unit: String(q.unit || ''),
    scope_key: String(q.scope_key || ''),
    used: String(q.used ?? '0'),
    cap: String(q.cap ?? '0'),
    metrics: computeBudgetMetrics({ cap: q.cap, used: q.used, reserved: q.reserved, warnRatio: q.warn_ratio }),
  })),
)

async function loadQuotas() {
  if (!can('api.12.064')) {
    quotas.value = []
    return
  }
  try {
    const res = await listAiQuotas({ limit: 20 })
    quotas.value = res.items
  } catch {
    quotas.value = []
  }
}

function applyDetail(row: AiRow, etag?: number) {
  convState.value = String(row.state || convState.value || 'bot')
  const rv = row.row_version !== undefined ? Number(row.row_version) : undefined
  const nextVer = etag ?? rv
  if (nextVer && Number.isSafeInteger(nextVer) && nextVer > 0) convRowVersion.value = nextVer
  convLastSeq.value = Number(row.last_seq || streamState.lastMessageSeq || 0)
  if (typeof row.welcome === 'string' && row.welcome) welcomeNote.value = row.welcome
}

async function refreshDetail(): Promise<boolean> {
  if (!convId.value) return false
  try {
    const res = await getStaffConversationDetail(convId.value)
    applyDetail(res.row, res.etagVersion)
    detailError.value = null
    return true
  } catch (e) {
    detailError.value = e
    const info = describeForUi(e)
    if (info.clearSessionView) clearConversationView()
    return false
  }
}

function describeForUi(e: unknown) {
  return describeAiError(e)
}

function enrichBudgetError(e: unknown): unknown {
  const info = describeAiErrorLocal(e)
  if (info.kind !== 'budget' || info.budget) return e
  const q = quotaRows.value.find((x) => Number(x.used) >= 0) || quotaRows.value[0]
  if (!q) return e
  const base = (e && typeof e === 'object' ? e : {}) as Record<string, unknown>
  return {
    status: info.status || 409,
    code: info.code,
    message: info.message,
    requestId: info.requestId || undefined,
    details: { ...(base.details && typeof base.details === 'object' ? (base.details as Record<string, unknown>) : {}), quota: { used: q.used, cap: q.cap, unit: q.unit } },
  }
}

async function syncHistory() {
  const cid = convId.value
  if (!cid || syncInFlight.value) return
  syncInFlight.value = true
  historyError.value = null
  const afterFixed = historyAfterSeq(streamState)
  let cursor: string | null = null
  try {
    for (let pageIdx = 0; pageIdx < 20; pageIdx += 1) {
      const res = await readStaffMessages(cid, afterFixed, cursor)
      applyHistoryItems(streamState, res.items, { preserveLocal: true })
      if (!res.hasMore || !res.nextCursor || res.nextCursor === cursor) break
      cursor = res.nextCursor
    }
    convLastSeq.value = Math.max(convLastSeq.value, streamState.lastMessageSeq)
    await nextTick()
    scrollToBottom()
  } catch (e) {
    historyError.value = e
    const info = describeAiErrorLocal(e)
    if (info.clearSessionView || info.kind === 'context_changed') {
      streamAbort?.abort()
      streamAbort = null
      streamRunning.value = false
      resetStreamState(streamState)
      streamStatus.value = '会话访问范围或权限已失效，已停止增量同步与实时流并隐藏原会话内容'
    }
  } finally {
    syncInFlight.value = false
  }
}

function scrollToBottom() {
  if (messageListEl.value) messageListEl.value.scrollTop = messageListEl.value.scrollHeight
}

async function connectStream(opts: { background?: boolean } = {}) {
  const cid = convId.value
  if (!cid || !can('api.12.029')) {
    if (!can('api.12.029')) streamStatus.value = '当前账号无 api.12.029（实时流）权限，消息通过 025 增量拉取展示。'
    await syncHistory()
    return
  }
  streamAbort?.abort()
  const controller = new AbortController()
  streamAbort = controller
  streamRunning.value = true
  streamError.value = null
  streamStatus.value = `正在按 after=${streamAfterCursor(streamState) || '0（首连）'} 拉取增量事件（API-12-029）…`
  let frameCount = 0
  try {
    await streamStaffEvents(cid, streamAfterCursor(streamState), controller.signal, {
      onFrame: (frame) => {
        if (controller.signal.aborted || convId.value !== cid) return
        frameCount += 1
        const res = applySseFrame(streamState, frame)
        if (res.changed) void nextTick(scrollToBottom)
      },
    })
    if (controller.signal.aborted || convId.value !== cid) return
    streamStatus.value = `实时流本轮同步完成（接收 ${frameCount} 帧，after 游标已推进至 ${streamAfterCursor(streamState) || '—'}），已按 seq 对齐权威正文与引用。`
  } catch (e) {
    if (controller.signal.aborted) return
    const errInfo = describeAiErrorLocal(e)
    const rawCode = String((e as { code?: unknown })?.code || '')
    const rawStatus = Number((e as { status?: unknown })?.status || 0)
    if (errInfo.kind === 'chat_ended' || (rawStatus === 409 && rawCode === '12_029_STREAM')) {
      // 会话已关闭：SSE 409 STREAM 为终态，绝不自动重连
      streamError.value = e
      convState.value = 'closed'
      streamStatus.value = '会话已结束（409 STREAM），实时流订阅已终止且系统不会自动重连'
      return
    }
    if (errInfo.kind === 'cursor' || rawStatus === 400) {
      // after 参数非法（400）：不重试同一非法游标，等待用户重置游标
      streamError.value = e
      streamStatus.value = 'after 游标参数无效（400），已停止自动重连；请点击「重置游标并同步」重新对齐'
      return
    }
    if (errInfo.clearSessionView || errInfo.kind === 'context_changed') {
      streamError.value = e
      resetStreamState(streamState)
      streamStatus.value = '会话访问权限或上下文已失效，已停止实时流与自动补拉并隐藏原会话内容'
      return
    }
    streamStatus.value = `实时流中断（${(e as Error).message || '网络错误'}），不重复发送消息、不重复计费；正在以当前游标安全重连并补拉…`
    // 有限次数自动重连：沿用 after 事件游标 + lastMessageSeq 补拉，绝不重发 024
    for (let attempt = 1; attempt <= 2; attempt += 1) {
      if (controller.signal.aborted || convId.value !== cid) return
      lastReconnectCount.value += 1
      try {
        await streamStaffEvents(cid, streamAfterCursor(streamState), controller.signal, {
          onFrame: (frame) => {
            if (controller.signal.aborted || convId.value !== cid) return
            frameCount += 1
            applySseFrame(streamState, frame)
          },
        })
        break
      } catch (err2) {
        if (controller.signal.aborted || attempt === 2) {
          streamStatus.value = `实时流暂不可用：${(err2 as Error).message || '连接失败'}。已保留全部已收气泡与游标，可点击「重连 SSE」手动继续（不会重复气泡）。`
        }
      }
    }
  } finally {
    if (streamAbort === controller) streamRunning.value = false
  }
  if (!controller.signal.aborted && convId.value === cid) {
    await syncHistory()
  }
}

function manualReconnect() {
  void connectStream()
}

async function resetStreamCursorAndReload() {
  if (!convId.value) return
  streamError.value = null
  resetStreamCursor(streamState)
  await syncHistory()
  await connectStream({ background: true })
}

function clearConversationView() {
  streamAbort?.abort()
  streamAbort = null
  streamRunning.value = false
  convId.value = ''
  convState.value = ''
  convRowVersion.value = null
  convLastSeq.value = 0
  resetStreamState(streamState)
  citationTarget.value = null
}

async function openConversation(id: string, opts: { reset?: boolean; knownRowVersion?: number } = {}) {
  const cid = String(id || '').trim()
  if (!isUuid(cid)) {
    openError.value = { status: 0, code: 'LOCAL_VALIDATION', message: '会话 ID 须为有效 UUID' }
    return
  }
  openError.value = null
  {
    streamAbort?.abort()
    streamAbort = null
    streamRunning.value = false
    resetStreamState(streamState)
    sendError.value = null
    sendNotice.value = ''
    streamError.value = null
    historyError.value = null
    detailError.value = null
    composerBlocked.value = false
    welcomeNote.value = ''
    citationTarget.value = null
  }
  convId.value = cid
  activeConvToken += 1
  const token = activeConvToken
  detailLoading.value = true
  try {
    const res = await getStaffConversationDetail(cid)
    if (token !== activeConvToken) return
    applyDetail(res.row, res.etagVersion)
    detailError.value = null
    if (!opts.knownRowVersion && res.row.row_version) convRowVersion.value = Number(res.row.row_version)
    const qObjId = String(route.query.object_id || '')
    if (String(route.query.conversation_id || route.query.conv || '') === cid && route.query.resource && qObjId && !contextRefMap[cid]) {
      contextRefMap[cid] = {
        resource: String(route.query.resource),
        object_id: qObjId,
        source_version: Number(route.query.source_version || 1),
        field_keys: String(route.query.field_keys || '').split(',').map((s) => s.trim()).filter(Boolean),
      }
    }
  } catch (e) {
    if (token !== activeConvToken) return
    resetStreamState(streamState)
    detailError.value = e
    return
  } finally {
    if (token === activeConvToken) detailLoading.value = false
  }
  if (token !== activeConvToken) return
  await syncHistory()
  void connectStream({ background: true })
  // AdminLayout <router-view :key="route.fullPath#..."> 在 query 变化时会整页重挂载并丢失会话内草稿/提示；用 replaceState 仅镜像深链地址
  const params = new URLSearchParams(window.location.search)
  params.set('conversation_id', cid)
  params.delete('conv')
  const qs = params.toString()
  window.history.replaceState(window.history.state ?? null, '', `${window.location.pathname}${qs ? `?${qs}` : ''}${window.location.hash}`)
}

async function onRefreshKeepInput() {
  sendError.value = null
  sendCompareRows.value = []
  await refreshDetail()
  await syncHistory()
}

async function sendMessage() {
  sendError.value = null
  sendNotice.value = ''
  sendCompareRows.value = []
  if (composerDisabledReason.value) {
    sendError.value = { status: 0, code: 'LOCAL_VALIDATION', message: composerDisabledReason.value }
    return
  }
  const files = fileIdsText.value.split(/[\s,，;；]+/).map((s) => s.trim()).filter(Boolean)
  let payload: { body: string; file_ids?: string[] }
  try {
    payload = validateMessageInput(inputText.value, files)
  } catch (e) {
    sendError.value = e
    return
  }
  const cid = convId.value
  sending.value = true
  try {
    const res = await sendStaffMessage(cid, payload, convRowVersion.value ?? undefined)
    // 成功后清空当前会话草稿；row_version 取服务端返回值，保证下一次 If-Match 精确一致
    drafts[cid] = ''
    fileIdsText.value = ''
    if (res.data.row_version !== undefined) {
      convRowVersion.value = Number(res.data.row_version)
    } else if (convRowVersion.value !== null) {
      convRowVersion.value = convRowVersion.value + 1
    }
    // 注意：024 响应里的 state 是消息状态（如 done），不是会话状态；会话状态一律从 032 详情刷新，避免把会话误置为 done
    await refreshDetail()
    if (!res.data.route) {
      sendNotice.value = convState.value === 'human'
        ? '消息已作为人工会话留言留存（未调用模型、不计费）。'
        : '消息已按留言留存：当前会话待坐席受理（waiting，fallback=leave_message）或处于人工通道，本次未触发 AI 模型调用、不产生模型费用。'
    }
    // 发送是同步完成的：先按 after 游标消费 029 事件帧增量渲染，再用 025 对齐完整 body 与引用
    await connectStream({ background: true })
    await loadMyConversations()
  } catch (e) {
    // 所有失败均保留输入框草稿与附件输入，不自动重试计费调用
    const enriched = enrichBudgetError(e)
    sendError.value = enriched
    const info = describeAiErrorLocal(enriched)
    if (info.kind === 'chat_ended') {
      convState.value = 'closed'
      streamAbort?.abort()
      streamAbort = null
      streamRunning.value = false
      streamStatus.value = '会话已结束（409 CHAT_ENDED），实时流已停止且不会自动重连'
    }
    if (info.kind === 'context_changed') {
      // 原单快照版本变化或读取权限收回：禁用发送并保留当前上下文/引用横幅与草稿供核对；
      // 不在此处立即调 032（087 快照失效时 032 会返回 401 12_032_SESSION 清空视图，掩盖本次发送的具体原因）
      composerBlocked.value = true
    }
    if (info.kind === 'stale_version' && convId.value) {
      const submitted = { body: payload.body, IfMatch: convRowVersion.value }
      try {
        const d = await getStaffConversationDetail(convId.value)
        sendCompareRows.value = aiStaleVersionCompare(enriched, submitted, { body: '（以服务端已落库消息为准，草稿已保留在输入框）', IfMatch: d.etagVersion ?? d.row.row_version })
        convRowVersion.value = d.etagVersion ?? Number(d.row.row_version || convRowVersion.value || 1)
        convState.value = String(d.row.state || convState.value)
      } catch {
        // 保留原错误提示
      }
    } else if (info.clearSessionView) {
      clearConversationView()
    }
  } finally {
    sending.value = false
  }
}

// ---------------- 引用侧栏（按消息展开，061） ----------------
const citationTarget = ref<{ messageId: string; citations: unknown } | null>(null)
function openCitations(b: ChatBubble) {
  citationTarget.value = { messageId: b.messageId, citations: b.citations }
}
const selectedCitationMessageId = computed(() => citationTarget.value?.messageId || null)

// 077 单条消息详情核验（有 api.12.077 权限时）
const msg077Visible = ref(false)
const msg077Loading = ref(false)
const msg077Error = ref<unknown | null>(null)
const msg077Row = ref<AiRow | null>(null)
async function openMessage077(messageId: string) {
  msg077Visible.value = true
  msg077Loading.value = true
  msg077Error.value = null
  msg077Row.value = null
  try {
    const res = await getAiMessage(messageId)
    msg077Row.value = res.row
  } catch (e) {
    msg077Error.value = e
  } finally {
    msg077Loading.value = false
  }
}

// ---------------- 评价（026） ----------------
const fbVisible = ref(false)
const fbSaving = ref(false)
const fbError = ref<unknown | null>(null)
const fbForm = reactive({ message_id: '', rating: 'up', detail: '' })
const ratedIds = reactive<Record<string, string>>({})
function openFeedback(b: ChatBubble, rating = 'up') {
  fbError.value = null
  fbForm.message_id = b.messageId
  fbForm.rating = rating
  fbForm.detail = ''
  fbVisible.value = true
}
async function submitFeedback() {
  fbError.value = null
  let body: { message_id: string; rating: string; detail?: string }
  try {
    body = validateFeedbackForm(fbForm)
  } catch (e) {
    fbError.value = e
    return
  }
  fbSaving.value = true
  try {
    await feedbackStaff(body)
    ratedIds[body.message_id] = body.rating
    fbVisible.value = false
    ElMessage.success('评价已提交（API-12-026）')
  } catch (e) {
    fbError.value = e
  } finally {
    fbSaving.value = false
  }
}

// ---------------- 我的待确认操作（092） ----------------
const myOps = ref<AiRow[]>([])
const myOpsLoading = ref(false)
const myOpsError = ref<unknown | null>(null)
const myOpsLoaded = ref(false)
async function loadMyOps() {
  myOpsError.value = null
  myOpsLoaded.value = true
  if (!can('api.12.092')) {
    myOps.value = []
    return
  }
  myOpsLoading.value = true
  try {
    const res = await getMyOperations(null, 10)
    myOps.value = res.items
  } catch (e) {
    myOpsError.value = e
  } finally {
    myOpsLoading.value = false
  }
}

onMounted(async () => {
  void loadChannels()
  void loadMyConversations()
  void loadQuotas()
  void loadMyOps()
  if (isUuid(deepLinkConvId.value)) {
    await openConversation(deepLinkConvId.value, { reset: true })
  }
})

onBeforeUnmount(() => {
  streamAbort?.abort()
  streamAbort = null
})
</script>

<template>
  <div class="page-container ai-workspace" data-test="ui-12-07-page">
    <div class="ws-header">
      <div>
        <h1 style="margin: 0; font-size: 24px">员工智能工作区</h1>
        <p style="margin: 6px 0 0; color: var(--el-text-color-secondary); font-size: 13px">
          <el-tag size="small" effect="plain">UI-12-07</el-tag>
          API-12-023 / 087 / 032 / 024 / 025 / 029 / 026 / 061（核验 077 / 092）· G14 业务上下文按显式勾选字段带入
        </p>
      </div>
      <div class="ws-header__meta">
        <el-tag type="info" effect="dark">默认禁止外发</el-tag>
        <span class="fee-text" data-test="workspace-model-fee">{{ feeInfo.text }} · {{ feeInfo.note }}</span>
      </div>
    </div>

    <div class="ws-grid" :class="{ 'ws-grid--with-cite': Boolean(citationTarget) }">
      <!-- 左栏：渠道、开会话、G14、会话列表、待确认操作 -->
      <aside class="ws-side">
        <el-card shadow="never" class="ws-card">
          <template #header><b>开启员工会话（API-12-023）</b></template>
          <AiErrorAlert v-if="openError" :error="openError" :show-actions="false" @close="openError = null" />
          <el-form label-position="top" size="small" @submit.prevent>
            <el-form-item label="员工渠道（channel_id，须为 staff 类型）">
              <el-select
                v-if="staffChannelOptions.length"
                v-model="selectedChannelId"
                filterable
                allow-create
                clearable
                placeholder="选择已投放员工渠道或粘贴 channel_id"
                style="width: 100%"
                data-test="ws-channel-select"
              >
                <el-option v-for="opt in staffChannelOptions" :key="opt.value" :label="opt.label" :value="opt.value" />
              </el-select>
              <el-input
                v-else
                v-model="selectedChannelId"
                placeholder="粘贴员工渠道 channel_id（UUID）"
                clearable
                data-test="ws-channel-input"
              />
            </el-form-item>
            <p v-if="channelsNote" class="hint-text" data-test="ws-channel-note">{{ channelsNote }}</p>
            <el-form-item label="会话主题（选填，≤120 字）">
              <el-input v-model="subjectInput" maxlength="120" show-word-limit placeholder="例如：合同回款与交付条款咨询" data-test="ws-subject-input" />
            </el-form-item>
            <el-button
              type="primary"
              style="width: 100%"
              :loading="openCreating"
              :disabled="!can('api.12.023')"
              data-test="ws-open-conv-btn"
              @click="createNormalConversation"
            >
              {{ can('api.12.023') ? '开启会话（023）' : '缺少 api.12.023 权限' }}
            </el-button>
          </el-form>
        </el-card>

        <el-card shadow="never" class="ws-card">
          <template #header>
            <div style="display: flex; justify-content: space-between; align-items: center">
              <b>从业务记录开启（087 · G14）</b>
              <el-button link size="small" data-test="ws-g14-toggle" @click="g14Open = !g14Open">{{ g14Open ? '收起' : '展开' }}</el-button>
            </div>
          </template>
          <div v-if="g14Open" data-test="ws-g14-panel">
            <p class="hint-text">需同时具备员工渠道使用权、原单读取权限及所选字段读取权限；服务端 087 强制逐字段核验，不降级为全字段快照。</p>
            <AiErrorAlert v-if="g14Error" :error="g14Error" :show-actions="false" @close="g14Error = null" />
            <el-form label-position="top" size="small" @submit.prevent>
              <el-form-item label="员工渠道 channel_id">
                <el-input v-model="g14Form.channel_id" placeholder="staff 渠道 UUID（同上方渠道）" data-test="g14-channel-input" />
                <el-button link size="small" type="primary" @click="g14Form.channel_id = selectedChannelId">填入上方所选渠道</el-button>
              </el-form-item>
              <el-form-item label="业务资源类型（白名单）">
                <el-select v-model="g14Form.resource" style="width: 100%" data-test="g14-resource-select">
                  <el-option v-for="r in G14_RESOURCES" :key="r.value" :label="`${r.label}（${r.value}）`" :value="r.value" />
                </el-select>
              </el-form-item>
              <el-form-item label="业务对象 object_id（UUID）">
                <el-input v-model="g14Form.object_id" placeholder="原单 UUID" data-test="g14-object-input" />
              </el-form-item>
              <el-form-item label="原单当前版本 source_version（服务端强校验一致）">
                <el-input v-model="g14Form.source_version" placeholder="正整数 row_version" data-test="g14-version-input" />
              </el-form-item>
              <el-form-item :label="`带入字段（已选 ${g14Form.field_keys.length} 项，禁止默认全选）`">
                <el-checkbox-group v-model="g14Form.field_keys" data-test="g14-fields-group">
                  <el-checkbox v-for="f in g14AllowedFields" :key="f.key" :value="f.key">{{ f.label }}（{{ f.key }}）</el-checkbox>
                </el-checkbox-group>
              </el-form-item>
              <el-button
                type="success"
                plain
                style="width: 100%"
                :loading="g14Saving"
                :disabled="!can('api.12.087')"
                data-test="g14-submit-btn"
                @click="openContextConversation"
              >
                {{ can('api.12.087') ? '创建带上下文会话（087）' : '缺少 api.12.087 权限' }}
              </el-button>
            </el-form>
          </div>
        </el-card>

        <el-card shadow="never" class="ws-card">
          <template #header>
            <div style="display: flex; justify-content: space-between; align-items: center">
              <b>我的会话与恢复</b>
              <el-button link size="small" :loading="myConvsLoading" @click="loadMyConversations">刷新</el-button>
            </div>
          </template>
          <div style="display: flex; gap: 6px; margin-bottom: 8px">
            <el-input v-model="deepLinkConvId" size="small" placeholder="按 conversation_id 打开会话" data-test="ws-deep-conv-input" />
            <el-button size="small" type="primary" plain data-test="ws-deep-conv-btn" @click="openConversation(deepLinkConvId)">打开</el-button>
          </div>
          <AiErrorAlert v-if="myConvsError" :error="myConvsError" :show-actions="false" />
          <el-empty v-if="!myConvs.length && !myConvsError" :image-size="48" description="暂无可列出的历史会话（可直接开会话或按 ID 打开）" />
          <ul v-else class="conv-list" data-test="ws-conv-list">
            <li
              v-for="c in myConvs"
              :key="String(c.id)"
              :class="{ active: String(c.id) === convId }"
              class="conv-item"
              @click="openConversation(String(c.id))"
            >
              <div>
                <el-tag size="small" :type="c.state === 'bot' ? 'primary' : c.state === 'human' ? 'warning' : 'info'" effect="plain">
                  {{ stateLabel('conversation', c.state) }}
                </el-tag>
                <span class="mono"> {{ shortId(c.id) }}</span>
              </div>
              <small>{{ formatAiDateTime(c.opened_at || c.created_at) }}</small>
            </li>
          </ul>
        </el-card>

        <el-card shadow="never" class="ws-card">
          <template #header>
            <div style="display: flex; justify-content: space-between; align-items: center">
              <b>我的待确认操作（092）</b>
              <div>
                <el-button link size="small" :loading="myOpsLoading" @click="loadMyOps">刷新</el-button>
                <el-button link size="small" type="primary" data-test="ws-go-operations" @click="router.push('/ai/operations')">进入确认页 →</el-button>
              </div>
            </div>
          </template>
          <p v-if="!can('api.12.092') && myOpsLoaded" class="hint-text">本人操作单列表接口（092）权限点 api.12.092 未授予；您仍可通过深链打开已知 operation_id。</p>
          <AiErrorAlert v-if="myOpsError" :error="myOpsError" :show-actions="false" />
          <el-empty v-else-if="myOpsLoaded && !myOps.length && can('api.12.092')" :image-size="48" description="您暂无待确认的智能操作申请" />
          <ul v-else class="ops-list">
            <li v-for="op in myOps" :key="String(op.id || op.operation_id)" class="ops-item">
              <span>{{ stateLabel('operation', op.state) }} · {{ String(op.tool_code || shortId(op.tool_id)) }}</span>
              <el-button link size="small" type="primary" @click="router.push({ path: '/ai/operations', query: { operation_id: String(op.id || op.operation_id) } })">查看</el-button>
            </li>
          </ul>
        </el-card>

        <el-card v-if="quotaRows.length" shadow="never" class="ws-card" data-test="ws-quota-cards">
          <template #header><b>额度概览（064）</b></template>
          <div v-for="q in quotaRows.slice(0, 3)" :key="q.id" class="quota-line">
            <div><b>{{ q.unit }}</b> <small class="mono">{{ q.scope_key }}</small></div>
            <div data-test="ws-quota-usage">已用 {{ q.used }} / 上限 {{ q.cap }}（{{ q.metrics?.usedPct || '—' }}）</div>
          </div>
        </el-card>
      </aside>

      <!-- 中栏：对话主区 -->
      <section class="ws-chat" data-test="ws-chat-area">
        <el-card shadow="never" class="ws-chat__card">
          <template #header>
            <div class="chat-toolbar">
              <div>
                <b>{{ convId ? `会话 ${shortId(convId)}` : '尚未选择会话' }}</b>
                <el-tag v-if="convState" size="small" style="margin-left: 8px" :type="convState === 'bot' ? 'primary' : convState === 'human' ? 'warning' : 'info'">
                  {{ stateLabel('conversation', convState) }}（{{ convState }}）
                </el-tag>
              </div>
              <div v-if="convId" class="chat-toolbar__actions">
                <span class="mono hint-text">If-Match: "{{ convRowVersion ?? '—' }}" · last_seq: {{ convLastSeq }}</span>
                <el-button size="small" :loading="detailLoading" data-test="ws-refresh-detail" @click="refreshDetail().then(syncHistory)">刷新详情（032）</el-button>
                <el-button size="small" type="primary" plain :loading="streamRunning" data-test="ws-reconnect-sse" @click="manualReconnect">
                  重连 SSE（029，after 游标）
                </el-button>
              </div>
            </div>
          </template>

          <div v-if="convId" class="stream-status-bar" data-test="ws-stream-status">
            <span>{{ streamStatus }}</span>
            <span class="mono">已处理消息 seq≤{{ streamState.lastMessageSeq }} · 事件游标 {{ streamState.lastEventCursor || '—' }} · 重连 {{ lastReconnectCount }} 次</span>
            <el-button size="small" link type="primary" data-test="ws-reset-cursor-btn" @click="resetStreamCursorAndReload">重置游标并同步</el-button>
          </div>

          <el-alert
            v-if="contextRefInfo"
            type="info"
            :closable="false"
            show-icon
            style="margin-bottom: 10px"
            data-test="ws-context-ref-banner"
          >
            <template #title>
              087 上下文引用快照：{{ contextRefInfo.resource }} / {{ contextRefInfo.object_id }} · 源版本 v{{ contextRefInfo.source_version }} · 授权字段：{{ contextRefInfo.field_keys.join('、') }}
            </template>
            <p style="margin: 4px 0 0; font-size: 12px">
              服务端仅保存引用与源版本快照（记录 ai.context.created 事件），不落字段明文值；每次读取/发送均实时重验原单权限与版本（会话响应 no-store）。若调岗、转交、撤权或原单 row_version 更新，旧会话读取返回 401/422、发送返回 403/422，系统将隐藏旧会话内容并拒绝调用模型。
            </p>
          </el-alert>
          <AiErrorAlert v-if="detailError" :error="detailError" style="margin-bottom: 10px" @retry="openConversation(convId)" @close="detailError = null" />
          <AiErrorAlert v-if="historyError" :error="historyError" style="margin-bottom: 10px" @retry="syncHistory" @reset-cursor="resetStreamCursorAndReload" @close="historyError = null" />
          <AiErrorAlert v-if="streamError" :error="streamError" style="margin-bottom: 10px" data-test="ws-stream-error" @reset-cursor="resetStreamCursorAndReload" @close="streamError = null" />
          <el-alert v-if="sendNotice" :title="sendNotice" type="info" :closable="true" show-icon style="margin-bottom: 10px" data-test="ws-send-notice" @close="sendNotice = ''" />
          <AiErrorAlert
            v-if="sendError"
            :error="sendError"
            style="margin-bottom: 10px"
            :compare-rows="sendCompareRows.length ? sendCompareRows : undefined"
            :can-open-quota="can('api.12.064')"
            data-test="ws-send-error"
            @refresh="onRefreshKeepInput"
            @retry="sendMessage"
            @open-quota="router.push('/ai/quotas')"
            @close="sendError = null"
          />

          <div ref="messageListEl" class="chat-scroll" data-test="ws-message-list">
            <div v-if="welcomeNote" class="welcome-card" data-test="ws-welcome">{{ welcomeNote }}</div>
            <el-empty
              v-if="!bubbles.length"
              :image-size="90"
              :description="convId ? '会话已开启。发送第一条问题后，助手回答将通过实时流与增量读取呈现（SSE 不重复气泡）。' : '请先在左侧开启员工会话，或通过 URL ?conversation_id= 深链进入。'"
            />
            <article
              v-for="b in bubbles"
              :key="b.messageId"
              class="chat-bubble"
              :class="[`chat-bubble--${b.role}`, { 'is-selected': citationTarget?.messageId === b.messageId }]"
              :data-message-id="b.messageId"
              :data-seq="b.seq"
              :data-role="b.role"
              data-test="ws-bubble"
            >
              <header class="chat-bubble__meta">
                <div>
                  <el-tag size="small" effect="plain" :type="b.role === 'assistant' ? 'primary' : b.role === 'staff' ? 'success' : 'info'">
                    {{ stateLabel('role', b.role) }}（{{ b.role }}）
                  </el-tag>
                  <span class="mono seq-tag">seq #{{ b.seq }}</span>
                  <el-tag size="small" type="info" effect="plain">{{ stateLabel('message', b.state) }}</el-tag>
                </div>
                <div class="chat-bubble__ops">
                  <el-button size="small" link type="primary" :data-message-id="b.messageId" data-test="ws-open-citations" @click="openCitations(b)">
                    引用追踪{{ b.citations.length ? `（${b.citations.length}）` : '' }}
                  </el-button>
                  <el-button v-if="can('api.12.077')" size="small" link @click="openMessage077(b.messageId)">核验（077）</el-button>
                  <template v-if="b.role === 'assistant' || b.role === 'staff'">
                    <el-button
                      v-if="!ratedIds[b.messageId]"
                      size="small"
                      link
                      type="success"
                      :disabled="!can('api.12.026')"
                      @click="openFeedback(b, 'up')"
                    >有帮助</el-button>
                    <el-button
                      v-if="!ratedIds[b.messageId]"
                      size="small"
                      link
                      type="warning"
                      :disabled="!can('api.12.026')"
                      @click="openFeedback(b, 'down')"
                    >无帮助</el-button>
                    <el-tag v-else size="small" type="success" effect="plain">已评价</el-tag>
                  </template>
                </div>
              </header>
              <div class="chat-bubble__body" data-test="ws-bubble-body">
                <template v-if="b.body !== null || b.liveText">{{ bubbleText(b) }}</template>
                <em v-else class="muted">正文未对当前账号开放或已按留存策略清理</em>
              </div>
              <!-- 已内联的引用仅展示 source_available=true 的标签或「引用已失效」占位，侧栏通过 061 逐消息核验 -->
              <div v-if="b.citations.length" class="chat-bubble__cites">
                <template v-for="(c, idx) in normalizeCitations(b.citations)" :key="idx">
                  <el-tag v-if="c.sourceAvailable" size="small" type="info" effect="plain" style="margin-right: 4px">引用：{{ c.label }}</el-tag>
                  <span v-else class="invalid-cite" data-test="ws-citation-invalid-inline">引用已失效</span>
                </template>
              </div>
            </article>
          </div>

          <div class="composer" data-test="ws-composer">
            <el-input
              v-model="inputText"
              type="textarea"
              :rows="3"
              maxlength="8000"
              placeholder="输入您的问题（≤8000 字符）。支持快捷键 Ctrl+Enter 发送；发生版本冲突、额度不足或未获准外发时输入均保留。"
              :disabled="Boolean(composerDisabledReason) || sending"
              data-test="ws-input"
              @keydown.ctrl.enter.prevent="sendMessage"
            />
            <div class="composer__bar">
              <div class="composer__hint">
                <span :class="{ 'text-danger': remainingChars < 0 }">剩余 {{ remainingChars }} 字</span>
                <span v-if="composerDisabledReason" class="warn-text" data-test="ws-composer-disabled-reason">{{ composerDisabledReason }}</span>
                <el-input v-model="fileIdsText" size="small" placeholder="已核验 file_ids（选填，UUID 逗号分隔，≤5 个）" style="max-width: 320px" data-test="ws-file-ids" />
              </div>
              <el-button
                type="primary"
                :loading="sending"
                :disabled="Boolean(composerDisabledReason) || !inputText.trim()"
                data-test="ws-send-btn"
                @click="sendMessage"
              >发送（024）</el-button>
            </div>
          </div>
        </el-card>
      </section>

      <!-- 右栏：按消息展开的引用侧栏 -->
      <aside v-if="citationTarget" class="ws-cite" data-test="ws-citation-sidebar">
        <el-card shadow="never">
          <template #header>
            <div style="display: flex; justify-content: space-between; align-items: center">
              <b>引用侧栏（按消息展开）</b>
              <el-button link size="small" data-test="ws-close-citations" @click="citationTarget = null">关闭</el-button>
            </div>
          </template>
          <p class="hint-text">点击左侧任意消息气泡的「引用追踪」即切换为该消息核验引用；仅展示 source_available=true 的来源，失效引用仅显示「引用已失效」。</p>
          <AiCitationPanel
            :key="selectedCitationMessageId || 'none'"
            :message-id="selectedCitationMessageId"
            :initial-citations="citationTarget.citations"
            :auto-load="true"
          />
        </el-card>
      </aside>
    </div>

    <!-- 077 单条消息详情 -->
    <el-dialog v-model="msg077Visible" title="消息详情（API-12-077，直接渲染 seq/role/body）" width="680px">
      <AiErrorAlert v-if="msg077Error" :error="msg077Error" :show-actions="false" />
      <div v-loading="msg077Loading">
        <el-descriptions v-if="msg077Row" :column="1" border>
          <el-descriptions-item label="id / message_id">{{ msg077Row.id || msg077Row.message_id }}</el-descriptions-item>
          <el-descriptions-item label="seq">{{ msg077Row.seq }}</el-descriptions-item>
          <el-descriptions-item label="role">{{ msg077Row.role }}（{{ stateLabel('role', msg077Row.role) }}）</el-descriptions-item>
          <el-descriptions-item label="state">{{ stateLabel('message', msg077Row.state) }}</el-descriptions-item>
          <el-descriptions-item label="body">
            <pre class="body-pre" data-test="ws-msg077-body">{{ msg077Row.body ?? '（正文未返回 / 已清理）' }}</pre>
          </el-descriptions-item>
        </el-descriptions>
      </div>
    </el-dialog>

    <!-- 评价弹窗（026） -->
    <el-dialog v-model="fbVisible" title="评价本次回答（API-12-026）" width="520px" :close-on-click-modal="false">
      <AiErrorAlert v-if="fbError" :error="fbError" :show-actions="false" @close="fbError = null" />
      <el-form label-position="top">
        <el-form-item label="评价结论">
          <el-radio-group v-model="fbForm.rating" data-test="ws-fb-rating">
            <el-radio v-for="opt in AI_FEEDBACK_RATING_OPTIONS" :key="opt.value" :value="opt.value">{{ opt.label }}</el-radio>
          </el-radio-group>
        </el-form-item>
        <el-form-item label="补充说明（选填，≤1000 字）">
          <el-input v-model="fbForm.detail" type="textarea" :rows="3" maxlength="1000" show-word-limit data-test="ws-fb-detail" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="fbVisible = false">取消</el-button>
        <el-button type="primary" :loading="fbSaving" data-test="ws-fb-submit" @click="submitFeedback">提交评价</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<style scoped>
.ai-workspace { padding-bottom: 24px; }
.ws-header { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 12px; align-items: flex-start; margin-bottom: 14px; }
.ws-header__meta { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
.fee-text { font-size: 12px; color: var(--el-color-success); font-weight: 600; }
.ws-grid { display: grid; grid-template-columns: 340px minmax(0, 1fr); gap: 14px; align-items: start; }
.ws-grid--with-cite { grid-template-columns: 320px minmax(0, 1fr) 360px; }
.ws-side { display: flex; flex-direction: column; gap: 12px; }
.ws-card :deep(.el-card__header) { padding: 10px 14px; font-size: 14px; }
.ws-card :deep(.el-card__body) { padding: 12px 14px; }
.hint-text { font-size: 12px; color: var(--el-text-color-secondary); margin: 4px 0; line-height: 1.5; }
.conv-list, .ops-list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; }
.conv-item { padding: 6px 8px; border-radius: 6px; cursor: pointer; border: 1px solid transparent; display: flex; flex-direction: column; }
.conv-item:hover, .conv-item.active { background: var(--el-color-primary-light-9); border-color: var(--el-color-primary-light-5); }
.conv-item small { color: var(--el-text-color-secondary); }
.ops-item { display: flex; justify-content: space-between; align-items: center; font-size: 12px; padding: 4px 0; border-bottom: 1px dashed var(--el-border-color-lighter); }
.quota-line { font-size: 12px; padding: 4px 0; border-bottom: 1px dashed var(--el-border-color-lighter); }
.ws-chat__card { min-height: 72vh; }
.chat-toolbar { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 8px; align-items: center; }
.chat-toolbar__actions { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
.stream-status-bar { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 8px; font-size: 12px; color: var(--el-color-primary); background: var(--el-color-primary-light-9); padding: 6px 10px; border-radius: 6px; margin-bottom: 10px; }
.chat-scroll { max-height: 54vh; min-height: 300px; overflow-y: auto; padding: 4px 4px 12px; }
.welcome-card { padding: 10px 14px; background: var(--el-fill-color-light); border-left: 3px solid var(--el-color-primary); border-radius: 6px; margin-bottom: 12px; white-space: pre-wrap; }
.chat-bubble { border: 1px solid var(--el-border-color-lighter); border-radius: 10px; padding: 10px 12px; margin-bottom: 10px; background: #fff; }
.chat-bubble--assistant, .chat-bubble--staff { background: var(--el-fill-color-blank); border-color: var(--el-color-primary-light-7); }
.chat-bubble.is-selected { border-color: var(--el-color-primary); box-shadow: 0 0 0 1px var(--el-color-primary-light-5); }
.chat-bubble__meta { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 8px; align-items: center; margin-bottom: 6px; }
.chat-bubble__ops { display: flex; align-items: center; gap: 4px; flex-wrap: wrap; }
.seq-tag { font-size: 12px; color: var(--el-text-color-secondary); margin: 0 6px; }
.chat-bubble__body { white-space: pre-wrap; word-break: break-word; line-height: 1.65; font-size: 14px; }
.chat-bubble__cites { margin-top: 6px; display: flex; flex-wrap: wrap; gap: 4px; align-items: center; }
.invalid-cite { font-size: 12px; color: var(--el-text-color-placeholder); font-style: italic; }
.muted { color: var(--el-text-color-placeholder); font-size: 13px; }
.composer { border-top: 1px solid var(--el-border-color-lighter); padding-top: 10px; margin-top: 8px; }
.composer__bar { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 10px; margin-top: 8px; align-items: center; }
.composer__hint { display: flex; flex-wrap: wrap; gap: 10px; align-items: center; font-size: 12px; }
.warn-text, .text-danger { color: var(--el-color-danger); }
.body-pre { white-space: pre-wrap; word-break: break-word; margin: 0; font-family: inherit; }
.mono { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 12px; }
@media (max-width: 1400px) {
  .ws-grid--with-cite { grid-template-columns: 300px minmax(0, 1fr); }
  .ws-cite { grid-column: 1 / -1; }
}
@media (max-width: 992px) {
  .ws-grid, .ws-grid--with-cite { grid-template-columns: 1fr; }
}
</style>
