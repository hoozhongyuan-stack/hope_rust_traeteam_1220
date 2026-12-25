<script setup lang="ts">
// UI-01-11 / REQ-01-1.10：在线咨询走真实 API-01-025 访客会话（hope_visitor Cookie）+ API-01-006/007/008 会话与消息；
// API-01-024 GET .../socket 返回 426（01_024_REST_POLLING）时明确切换 REST 轮询并提示实时性受限；
// 不伪造在线坐席或机器人回复（坐席后台在线接入/回复属后续批次，见 TECH §13.5），保留 API-01-003/004 留言留资补充入口。
import { computed, onBeforeUnmount, ref } from 'vue'
import type { ChatMessage } from '#shared/types/cms'
import { str } from '#shared/utils/snapshot'
import LeadForm from './LeadForm.vue'

type HttpClient = (url: string, init?: RequestInit) => Promise<Response>

const props = withDefaults(
  defineProps<{
    formId?: string
    formTitle?: string
    contacts?: { phones?: string[]; emails?: string[] }
    pagePath?: string
    httpClient?: HttpClient
    pollIntervalMs?: number
  }>(),
  {
    formId: '',
    formTitle: '坐席留言与回访请求',
    contacts: undefined,
    pagePath: '/service',
    httpClient: undefined,
    pollIntervalMs: 4000,
  },
)

const requestFetch: HttpClient = (url, init) =>
  props.httpClient ? props.httpClient(url, init) : fetch(url, { credentials: 'same-origin', cache: 'no-store', ...init })

function uuid(): string {
  if (typeof crypto !== 'undefined' && crypto.randomUUID) return crypto.randomUUID()
  return `msg-${Date.now()}-${Math.random().toString(16).slice(2)}`
}

// mode: entry | open/human（已建立会话，channel=human 仅代表非 AI 通道）| routing（已请求转人工）| offline_message | closed
const mode = ref<string>('entry')
const chatId = ref('')
const contact = ref('')
const draft = ref('')
const messages = ref<ChatMessage[]>([])
const notice = ref<{ type: 'info' | 'warn' | 'error'; text: string } | null>(null)
const statusError = ref<{ status: number; code: string; message: string } | null>(null)
const transport = ref<'none' | 'rest'>('none')
const starting = ref(false)
const sending = ref(false)
const humanRequested = ref(false)
const showMessagePanel = ref(false)
const clientIds = new Map<string, { idem: string; text: string }>()
let pollTimer: ReturnType<typeof setInterval> | null = null

const pollSecondsLabel = computed(() => {
  const s = Math.max(1, Math.round(props.pollIntervalMs / 1000))
  return `${s}`
})

const modeLabel = computed(() => {
  switch (mode.value) {
    case 'routing':
      return '已申请转人工（路由中，坐席尚未接入）'
    case 'closed':
      return '会话已结束'
    case 'offline_message':
      return '留言留资'
    case 'open':
    case 'human':
    case 'bot':
      return '在线咨询会话（人工通道 · 非 AI）'
    default:
      return '人工服务 / 留言留资'
  }
})

const pillClass = computed(() => {
  if (mode.value === 'closed') return 'status-neutral'
  if (mode.value === 'offline_message' || mode.value === 'routing') return 'status-warn'
  if (canUseLiveChat.value) return 'status-processing'
  return 'status-neutral'
})

const canUseLiveChat = computed(() => Boolean(chatId.value) && ['open', 'human', 'routing', 'bot'].includes(mode.value))
const sortedMessages = computed(() =>
  [...messages.value]
    .filter((m) => (m as ChatMessage & { internal?: boolean }).internal !== true)
    .sort((a, b) => a.seq - b.seq),
)

function senderTag(sender: string): string {
  if (sender === 'employee' || sender === 'human' || sender === 'agent') return '坐席'
  if (sender === 'system') return '系统'
  return ''
}

function mergeServerMessages(list: ChatMessage[]) {
  const bySeq = new Map<number, ChatMessage>()
  for (const m of messages.value) if (!m.pending && !m.failed) bySeq.set(m.seq, m)
  for (const m of list) {
    const raw = m as ChatMessage & { internal?: boolean; type?: string }
    // 内部备注绝不展示给访客：显式排除 internal/internal_note 并白名单发送者角色
    const allowedSenders = new Set(['visitor', 'employee', 'system', 'human', 'agent'])
    if (raw.internal === true || raw.sender === 'internal' || raw.sender === 'internal_note' || raw.type === 'note' || !allowedSenders.has(String(raw.sender))) continue
    if (typeof m.text !== 'string') continue
    bySeq.set(m.seq, { seq: m.seq, sender: String(m.sender || 'employee'), text: m.text, sent_at: m.sent_at })
  }
  for (const m of messages.value) if (m.pending || m.failed) bySeq.set(m.seq, m)
  messages.value = [...bySeq.values()].sort((a, b) => a.seq - b.seq)
}

function applyStatusOrFallback(res: { status: number; json: Record<string, unknown> }, prefix: string): boolean {
  const code = str(res.json.code, 64) || String(res.status)
  const message = str(res.json.message, 200)
  if (code === 'ORIGIN_FORBIDDEN' || res.status === 403 || code === 'SITE_UNAVAILABLE') {
    const resolvedCode = code === 'SITE_UNAVAILABLE' || code === 'ORIGIN_FORBIDDEN' ? code : res.status === 403 ? 'ORIGIN_FORBIDDEN' : code
    statusError.value = { status: res.status, code: resolvedCode, message: message || '请求被后端安全策略拒绝' }
    return false
  }
  mode.value = 'offline_message'
  showMessagePanel.value = true
  notice.value = {
    type: 'warn',
    text: `${prefix}（HTTP ${res.status} ${code}）${message ? '：' + message : ''}。可改用下方表单留言留资。`,
  }
  return false
}

async function ensureVisitorSession(): Promise<boolean> {
  const res = await requestFetch('/api/public/visitor-sessions', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'Idempotency-Key': `vs-${uuid()}` },
    body: '{}',
  })
  const json = (await res.json().catch(() => ({}))) as Record<string, unknown>
  if (res.status === 200) return true
  return applyStatusOrFallback({ status: res.status, json }, '访客会话初始化未成功')
}

async function startChat() {
  if (starting.value) return
  starting.value = true
  notice.value = null
  statusError.value = null
  stopPolling()
  try {
    // 1. API-01-025 建立访客会话（服务端下发 hope_visitor Cookie）
    if (!(await ensureVisitorSession())) return

    // 2. API-01-006 创建本站咨询会话（浏览器自动携带 hope_visitor Cookie）
    const idem = `chat-start-${uuid()}`
    const reqBody: Record<string, unknown> = { path: props.pagePath || '/service' }
    if (contact.value.trim()) reqBody.contact = contact.value.trim()
    const res = await requestFetch('/api/public/chats', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'Idempotency-Key': idem },
      body: JSON.stringify(reqBody),
    })
    const json = (await res.json().catch(() => ({}))) as Record<string, unknown>
    if (res.status === 200 && json.data && typeof json.data === 'object' && typeof (json.data as Record<string, unknown>).chat_id === 'string') {
      const d = json.data as Record<string, unknown>
      chatId.value = String(d.chat_id)
      mode.value = typeof d.mode === 'string' && d.mode !== 'closed' ? d.mode : 'open'
      messages.value = []
      humanRequested.value = false
      showMessagePanel.value = false
      transport.value = 'none'

      // 3. API-01-024 探测实时通道：返回 426 时切 REST 轮询并明确说明实时性受限
      let socketRes: Response | null = null
      try {
        socketRes = await requestFetch(`/api/public/chats/${encodeURIComponent(chatId.value)}/socket`, { method: 'GET' })
      } catch {
        socketRes = null
      }
      transport.value = 'rest'
      if (socketRes && socketRes.status === 426) {
        const sj = (await socketRes.json().catch(() => ({}))) as Record<string, unknown>
        notice.value = {
          type: 'info',
          text: `实时推送未启用（HTTP 426 · ${str(sj.code, 48) || '01_024_REST_POLLING'}），已切换 REST 轮询接收消息，实时性受限（每 ${pollSecondsLabel.value} 秒拉取一次）。`,
        }
      } else {
        notice.value = {
          type: 'info',
          text: `实时推送通道当前不可用，已按 REST 轮询接收消息（每 ${pollSecondsLabel.value} 秒拉取一次），实时性受限。`,
        }
      }
      startPolling()
      await pullMessages()
      return
    }
    applyStatusOrFallback({ status: res.status, json }, '在线会话接入未成功')
  } catch {
    statusError.value = { status: 503, code: 'NETWORK_ERROR', message: '网络连接异常，暂时无法建立在线会话，请稍后重试或使用留言留资。' }
  } finally {
    starting.value = false
  }
}

async function sendMessage(isRetry = false, failedMsg?: ChatMessage) {
  const text = (isRetry && failedMsg ? failedMsg.text : draft.value).trim()
  if (!text || !chatId.value || sending.value) return
  const msgKey = (isRetry && failedMsg?.client_id) || `c-${uuid()}`
  if (!clientIds.has(msgKey)) clientIds.set(msgKey, { idem: `msg-${uuid()}`, text })
  const idem = clientIds.get(msgKey)!.idem

  const failedEntry = isRetry && failedMsg
  if (!failedEntry) {
    messages.value.push({ seq: 900000000 + messages.value.length, sender: 'visitor', text, client_id: msgKey, pending: true })
  } else {
    messages.value = messages.value.map((m) => (m.client_id === msgKey ? { ...m, pending: true, failed: false } : m))
  }

  sending.value = true
  try {
    const body: Record<string, unknown> = { text }
    if (humanRequested.value) body.human = true
    const res = await requestFetch(`/api/public/chats/${encodeURIComponent(chatId.value)}/messages`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'Idempotency-Key': idem },
      body: JSON.stringify(body),
    })
    const json = (await res.json().catch(() => ({}))) as Record<string, unknown>
    if (res.status === 200 && json.data && typeof json.data === 'object') {
      const d = json.data as Record<string, unknown>
      const seq = typeof d.seq === 'number' ? d.seq : null
      messages.value = messages.value.filter((m) => !(m.client_id === msgKey && m.pending))
      if (seq !== null) mergeServerMessages([{ seq, sender: 'visitor', text }])
      if (humanRequested.value && mode.value !== 'closed') mode.value = 'routing'
      if (!isRetry) draft.value = ''
      await pullMessages()
      return
    }
    const code = str(json.code, 64)
    markFailed(msgKey)
    if (code === '01_007_CLOSED') {
      mode.value = 'closed'
      stopPolling()
      notice.value = { type: 'warn', text: '本次咨询会话已结束（01_007_CLOSED）。您的输入已保留，可点击下方「发起新会话」继续咨询。' }
      return
    }
    notice.value = { type: 'error', text: `消息未发送成功（${code || res.status}）${json.message ? '：' + String(json.message) : ''}。可点击「重试」，沿用原消息标识不重复发送。` }
  } catch {
    markFailed(msgKey)
    notice.value = { type: 'warn', text: '网络异常，消息结果未知。请点击「重试」，系统将沿用原消息标识防止重复发送。' }
  } finally {
    sending.value = false
  }
}

function markFailed(msgKey: string) {
  messages.value = messages.value.map((m) => (m.client_id === msgKey ? { ...m, pending: false, failed: true } : m))
}

async function pullMessages() {
  if (!chatId.value || !canUseLiveChat.value) return
  const maxSeq = sortedMessages.value.filter((m) => !m.pending && !m.failed).reduce((acc, m) => Math.max(acc, m.seq), 0)
  let cursor = ''
  for (let pageIdx = 0; pageIdx < 5; pageIdx++) {
    try {
      const q = new URLSearchParams({ after_seq: String(maxSeq), limit: '50' })
      if (cursor) q.set('cursor', cursor)
      const res = await requestFetch(`/api/public/chats/${encodeURIComponent(chatId.value)}/messages?${q.toString()}`, { method: 'GET' })
      if (res.status !== 200) return
      const json = (await res.json().catch(() => null)) as Record<string, unknown> | null
      if (json && json.data && typeof json.data === 'object' && Array.isArray((json.data as Record<string, unknown>).items)) {
        const items = (json.data as Record<string, unknown>).items as ChatMessage[]
        mergeServerMessages(items)
      }
      const page = json && json.page && typeof json.page === 'object' ? (json.page as Record<string, unknown>) : {}
      if (page.has_more === true && typeof page.next_cursor === 'string' && page.next_cursor) cursor = page.next_cursor
      else break
    } catch {
      // 拉取失败静默保留已读游标，下轮按 after_seq 补齐
      break
    }
  }
}

function startPolling() {
  stopPolling()
  if (typeof window === 'undefined') return
  pollTimer = setInterval(() => {
    if (typeof document !== 'undefined' && document.hidden) return
    void pullMessages()
  }, Math.max(500, props.pollIntervalMs))
}

function stopPolling() {
  if (pollTimer) clearInterval(pollTimer)
  pollTimer = null
}

function requestHuman() {
  humanRequested.value = true
  if (canUseLiveChat.value) {
    mode.value = 'routing'
    if (!draft.value.trim()) draft.value = '您好，我想转人工坐席咨询。'
    void sendMessage()
  } else {
    void startChat()
  }
}

function startNewSession() {
  stopPolling()
  chatId.value = ''
  messages.value = []
  mode.value = 'entry'
  transport.value = 'none'
  humanRequested.value = false
  notice.value = null
  statusError.value = null
  clientIds.clear()
}

function enterMessageMode() {
  stopPolling()
  chatId.value = ''
  mode.value = 'offline_message'
  showMessagePanel.value = true
}

onBeforeUnmount(() => stopPolling())
</script>

<template>
  <div class="consult-service" data-testid="consult-service">
    <div class="service-mode-bar">
      <span class="status-pill" :class="pillClass" data-testid="service-mode-pill">● {{ modeLabel }}</span>
      <span class="req-note">AI 自动应答未启用（模块 12 后续批次）；不伪造在线坐席</span>
    </div>

    <div v-if="statusError" class="alert alert-error" role="alert" style="margin-top: 12px" data-testid="service-status-error">
      <div><strong>HTTP {{ statusError.status }} · {{ statusError.code }}</strong>：{{ statusError.message }}</div>
      <button type="button" class="btn btn-outline btn-sm" style="margin-top: 8px" @click="statusError = null">返回重新操作</button>
    </div>

    <div v-if="notice" class="alert" :class="`alert-${notice.type}`" role="status" style="margin-top: 12px" data-testid="chat-notice">
      {{ notice.text }}
    </div>

    <div v-if="(mode === 'entry' || mode === 'connecting' || starting) && !statusError" class="form-card" style="margin-top: 12px">
      <h3 style="margin-bottom: 8px">在线咨询与人工坐席</h3>
      <p style="color: #52617a; line-height: 24px">
        点击「接入人工咨询会话」将建立本站访客会话并创建真实咨询单（非 AI 机器人应答）。当前 WebSocket 实时推送未启用，会话消息通过 REST 轮询同步且实时性受限；人工坐席后台在线回复功能属后续批次开放，留言联系方式将帮助客服后续跟进。
      </p>
      <div class="form-field" style="margin-top: 12px">
        <label class="form-label" for="consult-contact-input">您的联系方式（选填，便于坐席回呼）</label>
        <input id="consult-contact-input" v-model="contact" data-allow-mismatch="style,attribute,class" type="text" class="form-input" maxlength="120" placeholder="手机号 / 微信号 / 邮箱" />
      </div>
      <div style="display: flex; flex-wrap: wrap; gap: 12px; margin-top: 16px">
        <button type="button" class="btn btn-primary" :disabled="starting" @click="startChat">
          {{ starting ? '正在接入…' : '接入人工咨询会话' }}
        </button>
        <button type="button" class="btn btn-outline" @click="enterMessageMode">直接留言留资</button>
      </div>
    </div>

    <template v-if="canUseLiveChat || mode === 'closed'">
      <div class="form-card" style="margin-top: 12px; padding: 20px">
        <div style="display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px; margin-bottom: 12px">
          <span class="req-note">会话标识 {{ chatId.slice(0, 8) }}…（仅本人本站可见）</span>
          <div style="display: flex; gap: 8px; flex-wrap: wrap">
            <button v-if="canUseLiveChat" type="button" class="btn btn-outline btn-sm" :disabled="humanRequested" @click="requestHuman">
              {{ humanRequested ? '已申请转人工' : '转人工' }}
            </button>
            <button v-if="mode === 'closed'" type="button" class="btn btn-primary btn-sm" @click="startNewSession">发起新会话</button>
          </div>
        </div>

        <div v-if="transport === 'rest' && canUseLiveChat" class="alert alert-info" style="margin-bottom: 12px" data-testid="chat-rest-polling-note">
          实时性受限说明：实时双向推送（WebSocket）当前返回 426 未启用（01_024_REST_POLLING），本窗口每 {{ pollSecondsLabel }} 秒通过 REST 轮询拉取一次服务端消息，非实时秒达。
        </div>

        <p class="req-note" style="margin-bottom: 12px" data-testid="chat-agent-honesty-note">
          说明：mode=human 表示非 AI 的人工服务通道（区别于 AI 自动回复机器人），不代表人工坐席已在线。后台坐席在线回复本批未开放；您的消息已持久化保存，补充下方联系方式可便于坐席后续回访。
        </p>

        <div class="chat-messages" aria-live="polite" aria-label="会话消息列表" data-testid="chat-messages">
          <p v-if="!messages.length" class="req-note">暂无消息，请在下方输入您想咨询的问题。</p>
          <div
            v-for="m in sortedMessages"
            :key="m.client_id || m.seq"
            class="chat-bubble"
            :class="m.sender === 'visitor' ? 'visitor' : 'agent'"
            :data-seq="m.seq"
          >
            <div v-if="m.sender !== 'visitor' && senderTag(m.sender)" class="req-note" style="font-size: 12px; margin-bottom: 2px">{{ senderTag(m.sender) }}</div>
            <div>{{ m.text }}</div>
            <div v-if="m.pending" style="font-size: 12px; color: #52617a; margin-top: 4px">发送中…</div>
            <div v-if="m.failed" style="font-size: 12px; margin-top: 4px">
              <span style="color: #a32032">发送失败</span>
              <button type="button" class="btn btn-secondary btn-sm" style="margin-left: 8px; min-height: 28px; height: 28px" @click="sendMessage(true, m)">重试</button>
            </div>
          </div>
        </div>

        <form v-if="canUseLiveChat" class="chat-input-row" @submit.prevent="sendMessage(false)">
          <label for="chat-text-input" class="sr-only">咨询内容</label>
          <input
            id="chat-text-input"
            data-allow-mismatch="style,attribute,class"
            v-model="draft"
            type="text"
            class="form-input"
            maxlength="4000"
            placeholder="请输入咨询内容（最多 4000 字）"
            @input="notice = null"
          />
          <button type="submit" class="btn btn-primary" :disabled="sending || !draft.trim()">发送</button>
        </form>

        <div v-if="formId && (mode === 'closed' || canUseLiveChat)" style="margin-top: 20px; border-top: 1px solid #dce3ed; padding-top: 16px">
          <button v-if="!showMessagePanel" type="button" class="btn btn-outline btn-sm" data-testid="toggle-lead-form" @click="showMessagePanel = true">
            补充坐席留资联系方式
          </button>
          <LeadForm
            v-if="showMessagePanel"
            :form-id="formId"
            :title="formTitle"
            :page-path="pagePath"
            entry-source="agent_message"
            :contacts="contacts"
            :http-client="httpClient"
            style="margin-top: 12px"
          />
        </div>
      </div>
    </template>

    <div v-if="mode === 'offline_message' && formId" style="margin-top: 16px" data-testid="offline-lead-form">
      <LeadForm
        :form-id="formId"
        :title="formTitle"
        :page-path="pagePath"
        entry-source="agent_message"
        :contacts="contacts"
        :http-client="httpClient"
      />
    </div>

    <div v-else-if="mode === 'offline_message' && !formId" class="alert alert-warn" style="margin-top: 12px">
      当前页面未配置留言表单。请通过下方公开联系方式与我们联系：
      <div v-if="contacts?.phones?.length">电话：<a v-for="p in contacts.phones" :key="p" :href="'tel:' + p.replace(/[^0-9+]/g, '')" style="margin-right: 12px">{{ p }}</a></div>
      <div v-if="contacts?.emails?.length">邮箱：<a v-for="e in contacts.emails" :key="e" :href="'mailto:' + e" style="margin-right: 12px">{{ e }}</a></div>
    </div>
  </div>
</template>

<style scoped>
.service-mode-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
}
</style>
