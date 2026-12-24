<script setup lang="ts">
// UI-01-11 / REQ-01-1.10：人工在线咨询（API-01-006/007/008）+ 坐席留言留资（API-01-003/004）
// AI 模块 12 属 B5：不显示伪造机器人气泡；坐席接口未开放时明确降级到真实留资表单。
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import type { ChatMessage } from '#shared/types/cms'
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
    formTitle: '坐席留言与咨询留资',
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

// mode: entry | connecting | human/routing/open | offline_message | closed
const mode = ref<string>('entry')
const chatId = ref('')
const contact = ref('')
const draft = ref('')
const messages = ref<ChatMessage[]>([])
const notice = ref<{ type: 'info' | 'warn' | 'error'; text: string } | null>(null)
const starting = ref(false)
const sending = ref(false)
const humanRequested = ref(false)
const showMessagePanel = ref(false)
const clientIds = new Map<string, { idem: string; text: string }>()
let pollTimer: ReturnType<typeof setInterval> | null = null

const modeLabel = computed(() => {
  switch (mode.value) {
    case 'human':
      return '人工坐席服务中'
    case 'routing':
      return '正在转接人工坐席'
    case 'offline_message':
      return '离线留言（坐席离线/通道未开放）'
    case 'closed':
      return '会话已结束'
    case 'open':
    case 'bot':
      return '在线咨询会话'
    default:
      return '人工服务 / 离线留言'
  }
})

const canUseLiveChat = computed(() => Boolean(chatId.value) && ['open', 'human', 'routing', 'bot'].includes(mode.value))
const sortedMessages = computed(() =>
  [...messages.value].filter((m) => (m as ChatMessage & { internal?: boolean }).internal !== true).sort((a, b) => a.seq - b.seq),
)

function mergeServerMessages(list: ChatMessage[]) {
  const bySeq = new Map<number, ChatMessage>()
  for (const m of messages.value) if (!m.pending && !m.failed) bySeq.set(m.seq, m)
  for (const m of list) {
    const raw = m as ChatMessage & { internal?: boolean; type?: string }
    if (raw.internal === true || raw.sender === 'internal_note' || raw.type === 'note') continue // 内部备注绝不展示给访客
    if (typeof m.text !== 'string') continue
    bySeq.set(m.seq, { seq: m.seq, sender: String(m.sender || 'agent'), text: m.text, sent_at: m.sent_at })
  }
  // 保留尚未确认入列的本地待发/失败消息
  for (const m of messages.value) if (m.pending || m.failed) bySeq.set(m.seq, m)
  messages.value = [...bySeq.values()].sort((a, b) => a.seq - b.seq)
}

async function startChat() {
  if (starting.value) return
  starting.value = true
  notice.value = null
  try {
    const idem = `chat-start-${uuid()}`
    const res = await requestFetch('/api/public/chats', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'Idempotency-Key': idem },
      body: JSON.stringify({ path: props.pagePath || '/service', contact: contact.value.trim() || undefined }),
    })
    const json = (await res.json().catch(() => ({}))) as Record<string, unknown>
    if (res.status === 200 && json.data && typeof json.data === 'object' && typeof (json.data as Record<string, unknown>).chat_id === 'string') {
      const d = json.data as Record<string, unknown>
      chatId.value = String(d.chat_id)
      mode.value = typeof d.mode === 'string' ? d.mode : 'human'
      messages.value = []
      humanRequested.value = false
      showMessagePanel.value = false
      startPolling()
      return
    }
    // 后端未开放 API-01-025/006 或客服入口关闭：明确说明并进入离线留资，绝不伪造会话号
    mode.value = 'offline_message'
    showMessagePanel.value = true
    notice.value = {
      type: 'info',
      text:
        json.code === 'CHAT_UPSTREAM_UNAVAILABLE'
          ? '在线坐席实时会话通道暂未在后端开放，已切换为留言留资。请留下有效联系方式与需求，客服团队将按线索流程跟进。'
          : String(json.message || '客服坐席当前离线，请使用下方留言留资。'),
    }
  } catch {
    mode.value = 'offline_message'
    showMessagePanel.value = true
    notice.value = { type: 'warn', text: '暂时无法连接在线坐席，已切换为留言留资，您的联系方式与需求将正常保存。' }
  } finally {
    starting.value = false
  }
}

async function sendMessage(isRetry = false, failedMsg?: ChatMessage) {
  if (sending.value) return
  const text = (failedMsg ? failedMsg.text : draft.value).trim()
  if (!text || !chatId.value) return
  if (!canUseLiveChat.value) return

  sending.value = true
  const msgKey = failedMsg ? failedMsg.client_id! : uuid()
  const existing = clientIds.get(msgKey)
  const idem = existing && existing.text === text ? existing.idem : uuid()
  clientIds.set(msgKey, { idem, text })

  if (!isRetry || !failedMsg) {
    messages.value.push({
      seq: 900000000 + messages.value.length,
      sender: 'visitor',
      text,
      client_id: msgKey,
      pending: true,
    })
  } else {
    messages.value = messages.value.map((m) => (m.client_id === msgKey ? { ...m, pending: true, failed: false } : m))
  }

  try {
    const res = await requestFetch(`/api/public/chats/${encodeURIComponent(chatId.value)}/messages`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        'Idempotency-Key': idem,
        'If-Match': '"1"',
      },
      body: JSON.stringify({ text, human: humanRequested.value || undefined }),
    })
    const json = (await res.json().catch(() => ({}))) as Record<string, unknown>
    if (res.status === 200 && json.data && typeof json.data === 'object') {
      const d = json.data as Record<string, unknown>
      const seq = typeof d.seq === 'number' ? d.seq : null
      messages.value = messages.value.filter((m) => !(m.client_id === msgKey && m.pending))
      if (seq !== null) mergeServerMessages([{ seq, sender: 'visitor', text }])
      if (typeof d.mode === 'string' && d.mode) mode.value = d.mode
      if (!isRetry) draft.value = ''
      await pullMessages()
      return
    }
    if (res.status === 409 && json.code === '01_007_CLOSED') {
      markFailed(msgKey)
      mode.value = 'closed'
      stopPolling()
      notice.value = { type: 'warn', text: '本次咨询会话已结束。您的输入已保留，可点击下方「发起新会话」继续咨询。' }
      return
    }
    markFailed(msgKey)
    notice.value = { type: 'error', text: String(json.message || '消息发送未成功，可点击消息下方「重试」，不会重复发送。') }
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
  try {
    const res = await requestFetch(
      `/api/public/chats/${encodeURIComponent(chatId.value)}/messages?after_seq=${maxSeq}&limit=50`,
      { method: 'GET' },
    )
    if (res.status !== 200) return
    const json = (await res.json().catch(() => null)) as Record<string, unknown> | null
    if (json && json.data && typeof json.data === 'object' && Array.isArray((json.data as Record<string, unknown>).items)) {
      const items = (json.data as Record<string, unknown>).items as ChatMessage[]
      mergeServerMessages(items)
      const humanSender = items.some((i) => i.sender === 'human' || i.sender === 'agent' || i.sender === 'staff')
      if (humanSender) {
        mode.value = 'human' // 人工接管后仅展示服务端坐席消息，绝不产生任何本地自动回复
      }
    }
  } catch {
    // 拉取失败静默保留已读游标，下轮按 after_seq 补齐
  }
}

function startPolling() {
  stopPolling()
  if (typeof window === 'undefined') return
  pollTimer = setInterval(() => {
    if (typeof document !== 'undefined' && document.hidden) return
    void pullMessages()
  }, props.pollIntervalMs)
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
  humanRequested.value = false
  notice.value = null
  clientIds.clear()
}

function enterMessageMode() {
  stopPolling()
  mode.value = 'offline_message'
  showMessagePanel.value = true
}

onMounted(() => {
  if (mode.value !== 'entry') startPolling()
})

onBeforeUnmount(() => stopPolling())
</script>

<template>
  <div class="consult-service" data-testid="consult-service">
    <div class="service-mode-bar">
      <span class="status-pill" :class="mode === 'human' ? 'status-success' : mode === 'offline_message' ? 'status-warn' : 'status-processing'">
        ● {{ modeLabel }}
      </span>
      <span class="req-note">AI 自动应答未启用（模块 12 后续批次），当前为人工/留言服务</span>
    </div>

    <div v-if="notice" class="alert" :class="`alert-${notice.type}`" role="status" style="margin-top: 12px" data-testid="chat-notice">
      {{ notice.text }}
    </div>

    <div v-if="mode === 'entry' || mode === 'connecting' || starting" class="form-card" style="margin-top: 12px">
      <h3 style="margin-bottom: 8px">在线咨询与人工坐席</h3>
      <p style="color: #52617a; line-height: 24px">
        可尝试接入人工在线会话；若坐席不在线或会话通道暂未开放，可留下电话、微信或邮箱，客服团队将按留言规则核实并跟进。
      </p>
      <div class="form-field" style="margin-top: 12px">
        <label class="form-label" for="consult-contact-input">您的联系方式（选填，便于坐席回呼）</label>
        <input id="consult-contact-input" v-model="contact" type="text" class="form-input" maxlength="120" placeholder="手机号 / 微信号 / 邮箱" />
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

        <div class="chat-messages" aria-live="polite" aria-label="会话消息列表" data-testid="chat-messages">
          <p v-if="!messages.length" class="req-note">暂无消息，请在下方输入您想咨询的问题。</p>
          <div
            v-for="m in sortedMessages"
            :key="m.client_id || m.seq"
            class="chat-bubble"
            :class="m.sender === 'visitor' ? 'visitor' : 'agent'"
            :data-seq="m.seq"
          >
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
          <button v-if="!showMessagePanel" type="button" class="btn btn-outline btn-sm" @click="showMessagePanel = true">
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
