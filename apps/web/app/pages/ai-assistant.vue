<script setup lang="ts">
// UI-12-05 官网智能咨询（公开 PC/H5 SSR 外壳 + 客户端会话；CT-13/CT-14/CT-15、B5-GATE-08/09/10/12）
// 契约：API-12-013/030/014/027/015/016/017/011 + API-01-025；附件 API-01-026~028 按 TBD-100 暂停边界禁用。
import { nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import {
  aiCharCount,
  aiConvStateLabel,
  aiRoleLabel,
  buildAiIdempotencyKey,
  describeAiError,
  INVALID_CITATION_TEXT,
  isAiUuid,
  maskContact,
  newVisitorKey,
  validateInquiryInput,
  type AiCitationView,
} from '#shared/utils/ai'
import { aiBffRequest } from '../utils/aiClient'
import { useAiConversation } from '../composables/useAiConversation'
import AiErrorAlert from '../components/ai/AiErrorAlert.vue'
import AiCitationList from '../components/ai/AiCitationList.vue'

useHead({
  title: '官网智能咨询',
  meta: [
    { name: 'robots', content: 'noindex,nofollow,noarchive' },
    { name: 'referrer', content: 'no-referrer' },
  ],
})

const route = useRoute()
const router = useRouter()

const channelInput = ref(typeof route.query.channel === 'string' ? route.query.channel : '')
const composerEl = ref<HTMLTextAreaElement | null>(null)
const messageListEl = ref<HTMLElement | null>(null)
const consentInputEl = ref<HTMLInputElement | null>(null)

const visitorKey = ref('')
let streamConnectedOnce = false

const chat = useAiConversation({
  bffBase: '/api/ai/public',
  visitorKey: () => visitorKey.value,
  onPersistRoute: (convId, chId) => {
    const q: Record<string, string> = {}
    const ch = chId || channelInput.value
    if (ch) q.channel = ch
    if (convId) q.conv = convId
    void router.replace({ path: '/ai-assistant', query: q })
  },
})

const QUICK_QUESTIONS = [
  '你们提供哪些软件与技术服务？',
  '如何预约产品演示或方案咨询？',
  '售后服务与工单支持流程是什么？',
  '如何联系人工客服协助处理？',
]

// 人工请求弹窗
const handoffOpen = ref(false)
const handoffReason = ref('')
const HANDOFF_CHIPS = ['看不懂回答', '需要人工报价', '投诉建议', '其他']
const modalError = ref<string | null>(null)

function openHandoff() {
  modalError.value = null
  if (!handoffReason.value) handoffReason.value = ''
  handoffOpen.value = true
}

async function submitHandoff() {
  modalError.value = null
  const ok = await chat.requestHandoff(handoffReason.value)
  if (ok) {
    handoffOpen.value = false
    handoffReason.value = ''
  } else {
    modalError.value = chat.inputError.value || chat.errorView.value?.hint || '提交未完成，您填写的原因已保留'
    await chat.refreshDetail()
  }
}

// 访客转咨询弹窗（011）：consent 未勾选禁用提交；成功仅展示回执编号与掩码联系方式，绝不展示既有客户资料
const inquiryOpen = ref(false)
const inquiryContact = ref('')
const inquiryConsent = ref(false)
const inquirySubmitting = ref(false)
const inquiryError = ref<ReturnType<typeof describeAiError> | null>(null)
const inquiryReceipt = ref<string | null>(null)
const inquiryMasked = ref('')
let inquiryIdemKey = ''

async function openInquiry() {
  inquiryError.value = null
  modalError.value = null
  if (!chat.conversationId.value) {
    if (!channelInput.value.trim()) {
      chat.inputError.value = '请先填写渠道 ID 并开启会话，再提交转咨询'
      return
    }
    const ok = await chat.startConversation(channelInput.value)
    if (!ok) return
  }
  inquiryReceipt.value = null
  inquiryError.value = null
  inquiryIdemKey = buildAiIdempotencyKey('011')
  inquiryOpen.value = true
}

async function submitInquiry() {
  if (inquirySubmitting.value) return
  inquiryError.value = null
  const v = validateInquiryInput({ contact: inquiryContact.value, consent: inquiryConsent.value })
  if (!v.ok) {
    inquiryError.value = describeAiError({ status: 422, code: v.field === 'consent' ? '12_011_CONSENT_REQUIRED' : '12_011_FIELD', message: v.message })
    if (v.field === 'consent') consentInputEl.value?.focus()
    return
  }
  const cid = chat.conversationId.value
  if (!cid) return
  inquirySubmitting.value = true
  try {
    const res = await aiBffRequest(`/api/ai/public/conversations/${cid}/inquiry`, {
      method: 'POST',
      body: { contact: v.value.contact, consent: true },
      ifMatch: chat.rowVersion.value > 0 ? chat.rowVersion.value : undefined,
      visitorKey: visitorKey.value,
      idempotencyKey: inquiryIdemKey,
    })
    if (res.ok) {
      inquiryReceipt.value = String(res.data?.receipt || res.data?.submission_id || '')
      inquiryMasked.value = maskContact(v.value.contact)
      inquiryContact.value = ''
      inquiryConsent.value = false
      inquiryIdemKey = ''
      void chat.postContextFailureHook(cid)
      return
    }
    inquiryError.value = describeAiError({
      status: res.status,
      code: res.code,
      message: res.message,
      errors: res.errors,
      data: res.data,
      details: res.details,
    })
    if (inquiryError.value.code.includes('CONSENT_REQUIRED')) {
      await nextTick()
      consentInputEl.value?.focus()
    }
  } finally {
    inquirySubmitting.value = false
  }
}

// 引用点击查看原文：每次实时调 API-11-013（经 BFF）逐次核权，失败仅提示失效，绝不展示本地缓存正文
const citationModal = ref<{ loading: boolean; title: string; body: string; error: string } | null>(null)

async function onCitationSelect(c: AiCitationView) {
  if (c.invalid || !c.sourceAvailable || !c.revisionId) return
  citationModal.value = { loading: true, title: c.label, body: '', error: '' }
  try {
    const r = await fetch(`/api/kb/public/revisions/${encodeURIComponent(c.revisionId)}`, {
      credentials: 'include',
      cache: 'no-store',
    })
    const json = (await r.json().catch(() => null)) as Record<string, unknown> | null
    const data = (json?.data || {}) as Record<string, unknown>
    if (!r.ok || typeof data.body !== 'string') {
      citationModal.value = { loading: false, title: '', body: '', error: '该引用资料已失效或当前不可查看' }
      return
    }
    citationModal.value = {
      loading: false,
      title: typeof data.title === 'string' ? data.title : c.label,
      body: data.body,
      error: '',
    }
  } catch {
    citationModal.value = { loading: false, title: '', body: '', error: '该引用资料已失效或当前不可查看' }
  }
}

function fillQuickQuestion(q: string) {
  chat.draft.value = q
  composerEl.value?.focus()
}

function scrollToBottom() {
  if (messageListEl.value) messageListEl.value.scrollTop = messageListEl.value.scrollHeight
}

async function onSend() {
  if (chat.sending.value || chat.starting.value || chat.convState.value === 'closed') return
  if (!chat.conversationId.value) {
    const ok = await chat.startConversation(channelInput.value)
    if (!ok) return
  }
  const ok = await chat.sendMessage()
  if (ok) {
    await nextTick()
    scrollToBottom()
  }
}

async function onStartFresh() {
  chat.clearConversationState({ keepDraft: false })
  chat.subject.value = ''
  chat.contextNotice.value = ''
  chat.handoffNotice.value = ''
  chat.streamNotice.value = ''
  streamConnectedOnce = false
  const q: Record<string, string> = {}
  if (channelInput.value.trim()) q.channel = channelInput.value.trim()
  await router.replace({ path: '/ai-assistant', query: q })
  if (channelInput.value.trim()) {
    await chat.startConversation(channelInput.value)
    await nextTick()
    scrollToBottom()
  } else {
    chat.inputError.value = '请填写投放渠道 ID（channel_id）后开启新会话'
  }
}

async function onReconnect() {
  const ok = await chat.reconnect()
  if (ok) {
    streamConnectedOnce = true
    await nextTick()
    scrollToBottom()
  }
}

function onErrorReload() {
  if (/^12_(015|020)_CHAT_SCOPE$/.test(chat.errorView.value?.code || '')) {
    chat.clearConversationState({ keepDraft: true })
    chat.contextNotice.value = '当前会话不可访问，已清空本地视图，请点击「开启新会话」重新咨询。'
    void router.replace({ path: '/ai-assistant', query: channelInput.value ? { channel: channelInput.value } : {} })
    return
  }
  void onReconnect()
}

function focusComposer() {
  composerEl.value?.scrollIntoView({ block: 'center' })
  composerEl.value?.focus()
}

function goHelpCenter() {
  window.location.href = '/help'
}

let onOffline: (() => void) | null = null
let onOnline: (() => void) | null = null
let onPageShow: ((e: PageTransitionEvent) => void) | null = null

onMounted(async () => {
  // 访客标识仅存 sessionStorage，不跨浏览器会话追踪、不含个人信息
  try {
    const saved = window.sessionStorage.getItem('ai_public_visitor_key')
    if (saved && /^[A-Za-z0-9_-]{8,96}$/.test(saved)) {
      visitorKey.value = saved
    } else {
      visitorKey.value = newVisitorKey()
      window.sessionStorage.setItem('ai_public_visitor_key', visitorKey.value)
    }
  } catch {
    visitorKey.value = newVisitorKey()
  }

  onOffline = () => {
    chat.streamNotice.value = '网络已断开，连接恢复后可点击「重连并补齐」（不会重复发送问题或扣费）。'
  }
  onOnline = () => {
    chat.streamNotice.value = '网络已恢复，点击「重连并补齐」同步最新消息。'
  }
  onPageShow = (e: PageTransitionEvent) => {
    if (e.persisted && chat.conversationId.value) void chat.reconnect()
  }
  window.addEventListener('offline', onOffline)
  window.addEventListener('online', onOnline)
  window.addEventListener('pageshow', onPageShow)

  // 仅在客户端水合后恢复深链会话；SSR 阶段不发起任何会话或消息请求
  const deepConv = typeof route.query.conv === 'string' && isAiUuid(route.query.conv) ? route.query.conv : ''
  if (deepConv) {
    const ok = await chat.restoreConversation(deepConv)
    if (ok) {
      streamConnectedOnce = true
      await nextTick()
      scrollToBottom()
    }
  }
})

onBeforeUnmount(() => {
  chat.abortStream()
  if (onOffline) window.removeEventListener('offline', onOffline)
  if (onOnline) window.removeEventListener('online', onOnline)
  if (onPageShow) window.removeEventListener('pageshow', onPageShow)
})
</script>

<template>
  <div class="ai-pub-page" data-ui-code="UI-12-05">
    <header class="ai-pub-topbar dark-zone">
      <div class="ai-pub-container ai-pub-topbar__inner">
        <a href="/" class="ai-pub-brand">智能咨询 · 官网服务</a>
        <nav class="ai-pub-nav" aria-label="官网服务导航">
          <a href="/">返回官网首页</a>
          <a href="/help">帮助中心</a>
          <a href="/contact">联系我们</a>
        </nav>
      </div>
    </header>

    <main class="ai-pub-container ai-pub-main">
      <section class="ai-pub-hero dark-zone" aria-labelledby="ai-pub-title">
        <p class="ai-pub-eyebrow">AI Agent · 公开资料智能问答</p>
        <h1 id="ai-pub-title">官网智能咨询</h1>
        <p class="ai-pub-lead">{{ chat.welcome.value || '您好，我是本站智能助手，仅使用本站公开资料为您解答软件与技术服务相关问题。' }}</p>
        <div class="ai-pub-status-row">
          <span
            class="ai-state-pill"
            :class="chat.convState.value === 'human' ? 'ai-state-pill--warn' : chat.convState.value === 'closed' ? 'ai-state-pill--neutral' : 'ai-state-pill--processing'"
            data-test="ai-conv-state"
          >{{ chat.conversationId.value ? aiConvStateLabel(chat.convState.value) : '待开启会话' }}</span>
          <span v-if="chat.handoffWaiting.value" class="ai-human-banner" data-test="ai-handoff-waiting-banner">转人工申请待坐席受理中（waiting）· 会话仍为机器人状态，期间消息按留言留存</span>
          <span v-if="chat.convState.value === 'human'" class="ai-human-banner" data-test="ai-human-mode-banner">人工坐席服务中（已暂停自动回答），您的消息将直接交给坐席</span>
          <span class="ai-fee-note" data-test="ai-fee-stub-note">模型费用：0（本地桩模式测试环境，未产生真实模型计费）</span>
        </div>
        <p class="ai-pub-policy-note">外部模型外发默认关闭且未获批准，本页面不提供外发开关。对话内容仅用于本次咨询服务，不会向未获准的外部模型传送。</p>
      </section>

      <!-- 渠道与开启会话 -->
      <section class="ai-card ai-channel-bar" aria-label="会话渠道">
        <label class="ai-field-label" for="ai-channel-input">投放渠道 ID（channel_id）</label>
        <div class="ai-channel-controls">
          <input
            id="ai-channel-input"
            v-model="channelInput"
            type="text"
            class="ai-input"
            maxlength="64"
            placeholder="由官网入口自动带入，或粘贴 visitor 渠道 UUID"
            data-test="ai-channel-input"
          />
          <button
            type="button"
            class="ai-btn ai-btn--primary"
            :disabled="chat.starting.value || chat.originBlocked.value"
            data-test="ai-start-conversation"
            @click="onStartFresh"
          >{{ chat.starting.value ? '正在开启…' : chat.conversationId.value ? '开启新会话' : '开启会话' }}</button>
        </div>
        <p class="ai-muted">会话创建与消息收发均在水合后通过同源 BFF 进行，响应 `Cache-Control: no-store`，不跨站共享 Cookie。</p>
      </section>

      <p v-if="chat.contextNotice.value" class="ai-banner ai-banner--info" role="status" data-test="ai-context-notice">{{ chat.contextNotice.value }}</p>
      <p v-if="chat.handoffNotice.value" class="ai-banner ai-banner--success" role="status" data-test="ai-handoff-notice">{{ chat.handoffNotice.value }}</p>

      <div v-if="chat.errorView.value">
        <AiErrorAlert
          :error="chat.errorView.value"
          @close="chat.errorView.value = null"
          @reload="onErrorReload"
          @manual="openHandoff"
          @help="goHelpCenter"
        />
        <div v-if="chat.errorView.value.kind === 'budget_exhausted'" class="ai-inline-links">
          <a class="ai-link-btn" href="/help" data-test="ai-budget-help-link">去帮助中心搜索</a>
          <button type="button" class="ai-link-btn" data-test="ai-budget-handoff-btn" @click="openHandoff">一键转人工（额度耗尽仍可转人工）</button>
        </div>
      </div>

      <!-- 停服空态：12_013_AGENT_OFFLINE -->
      <section v-if="chat.agentOffline.value" class="ai-card ai-empty-card" data-test="ai-agent-offline-card">
        <h2>当前智能咨询暂未开放（或非服务时段）</h2>
        <p>该渠道未开放、已停用或不在投放时段内。您仍可浏览帮助中心，或通过官网联系我们提交人工需求。</p>
        <div class="ai-inline-links">
          <a class="ai-btn ai-btn--primary" href="/help" data-test="ai-offline-help-link">浏览帮助中心</a>
          <a class="ai-btn ai-btn--outline" href="/contact" data-test="ai-offline-contact-link">转官网留言 / 联系我们</a>
        </div>
      </section>

      <!-- 对话主窗 -->
      <section class="ai-card ai-chat-card" aria-label="智能咨询对话窗口">
        <div class="ai-chat-toolbar">
          <div class="ai-chat-toolbar__left">
            <button type="button" class="ai-btn ai-btn--ghost" :disabled="!chat.conversationId.value" data-test="ai-handoff-open" @click="openHandoff">请求人工</button>
            <button type="button" class="ai-btn ai-btn--ghost" :disabled="chat.starting.value" data-test="ai-inquiry-open" @click="openInquiry">转咨询留言</button>
          </div>
          <div class="ai-chat-toolbar__right">
            <button
              type="button"
              class="ai-btn ai-btn--ghost"
              :disabled="!chat.conversationId.value || chat.syncing.value"
              data-test="ai-reconnect"
              @click="onReconnect"
            >{{ chat.syncing.value ? '同步中…' : '重连并补齐' }}</button>
          </div>
        </div>

        <div v-if="chat.streamNotice.value" class="ai-stream-notice" role="status" data-test="ai-stream-notice">
          <span>{{ chat.streamNotice.value }}</span>
          <button type="button" class="ai-inline-btn" :disabled="!chat.conversationId.value" @click="onReconnect">重新连接</button>
        </div>

        <div ref="messageListEl" class="ai-messages" data-test="ai-message-list">
          <div v-if="!chat.bubbles.value.length" class="ai-welcome-empty" data-test="ai-empty-welcome">
            <p class="ai-welcome-text">{{ chat.welcome.value || '您好，我是本站智能助手，仅使用本站公开资料为您解答。' }}</p>
            <p class="ai-muted">您可以点击下方常见问题快速填入，或直接输入您的问题。</p>
            <div class="ai-quick-grid">
              <button
                v-for="q in QUICK_QUESTIONS"
                :key="q"
                type="button"
                class="ai-quick-chip"
                data-test="ai-quick-question"
                @click="fillQuickQuestion(q)"
              >{{ q }}</button>
            </div>
          </div>

          <article
            v-for="b in chat.bubbles.value"
            :key="b.key"
            class="ai-bubble-row"
            :class="b.role === 'user' ? 'ai-bubble-row--user' : 'ai-bubble-row--other'"
            :data-seq="b.seq"
            :data-role="b.role"
            :data-message-id="b.messageId || undefined"
          >
            <div class="ai-bubble" :class="`ai-bubble--${b.role}`">
              <div class="ai-bubble__meta">
                <span class="ai-bubble__role">{{ aiRoleLabel(b.role) }}</span>
                <span v-if="b.provisional" class="ai-bubble__tag">接收中…</span>
              </div>
              <div class="ai-bubble__body" :data-test="`ai-bubble-body-${b.seq}`">
                <template v-if="b.state === 'purged' || b.body === null">该消息已过保留期不再展示</template>
                <template v-else>{{ b.body }}</template>
              </div>

              <AiCitationList
                v-if="b.state !== 'purged' && b.body !== null"
                :citations="b.citations"
                :message-id="b.messageId"
                @select="onCitationSelect"
              />

              <!-- 评价：仅已完成且非本人消息且正文非空可评价 -->
              <div
                v-if="b.role !== 'user' && b.body && !b.provisional && b.state !== 'purged' && b.messageId"
                class="ai-feedback"
              >
                <template v-if="chat.ratedMap.value[b.messageId]">
                  <span class="ai-rated-ok" :data-test="`ai-rated-${b.messageId}`">感谢您的反馈</span>
                </template>
                <template v-else>
                  <button
                    type="button"
                    class="ai-fb-btn"
                    :disabled="chat.feedbackPending.value.includes(b.messageId)"
                    :data-test="`ai-rate-up-${b.messageId}`"
                    @click="chat.submitFeedback(b.messageId, 'up')"
                  >有帮助</button>
                  <button
                    type="button"
                    class="ai-fb-btn"
                    :disabled="chat.feedbackPending.value.includes(b.messageId)"
                    :data-test="`ai-rate-down-${b.messageId}`"
                    @click="chat.downOpenFor.value = chat.downOpenFor.value === b.messageId ? null : b.messageId"
                  >没帮助</button>
                </template>
                <form
                  v-if="chat.downOpenFor.value === b.messageId && !chat.ratedMap.value[b.messageId]"
                  class="ai-fb-form"
                  @submit.prevent="chat.submitFeedback(b.messageId, 'down')"
                >
                  <label class="ai-field-label">补充说明（选填，≤1000 字）</label>
                  <textarea
                    v-model="chat.downDraft.value[b.messageId]"
                    class="ai-textarea"
                    maxlength="1000"
                    rows="2"
                    :data-test="`ai-feedback-detail-${b.messageId}`"
                  />
                  <button type="submit" class="ai-btn ai-btn--primary ai-btn--sm" :disabled="chat.feedbackPending.value.includes(b.messageId)" :data-test="`ai-feedback-submit-${b.messageId}`">提交评价</button>
                </form>
                <p v-if="chat.feedbackErrors.value[b.messageId]" class="ai-field-error" role="alert">{{ chat.feedbackErrors.value[b.messageId] }}</p>
              </div>
            </div>
          </article>

          <div v-if="chat.sending.value" class="ai-sending-hint" role="status" data-test="ai-sending-hint">正在处理您的问题（同步生成中，请勿重复提交）…</div>
        </div>

        <!-- 输入区 -->
        <div class="ai-composer">
          <p v-if="chat.inputError.value" class="ai-field-error" role="alert" data-test="ai-input-error">{{ chat.inputError.value }}</p>
          <p v-if="chat.convState.value === 'human'" class="ai-muted" data-test="ai-human-input-hint">人工坐席为您服务中，您可继续留言给坐席（本条消息不触发 AI 自动回答）。</p>
          <template v-if="chat.convState.value === 'closed'">
            <div class="ai-closed-box">
              <p>本会话已结束，点击下方按钮开启新咨询。</p>
              <button type="button" class="ai-btn ai-btn--primary" data-test="ai-closed-restart" @click="onStartFresh">开启新会话</button>
            </div>
          </template>
          <template v-else>
            <label for="ai-composer-text" class="sr-only">输入咨询问题</label>
            <textarea
              id="ai-composer-text"
              ref="composerEl"
              v-model="chat.draft.value"
              class="ai-textarea ai-composer__input"
              maxlength="8000"
              rows="3"
              placeholder="请输入咨询内容（1~8000 字），Ctrl/⌘ + Enter 发送"
              data-test="ai-composer-input"
              @keydown.enter.ctrl.prevent="onSend"
              @keydown.enter.meta.prevent="onSend"
            />
            <div class="ai-composer__bar">
              <span class="ai-counter" data-test="ai-char-count">{{ aiCharCount(chat.draft.value) }} / 8000</span>
              <div class="ai-composer__actions">
                <button type="button" class="ai-btn ai-btn--outline" disabled data-test="ai-attachment-disabled" title="会话附件安全绑定契约确认中，可先用文字描述问题">附件（暂停开放）</button>
                <button
                  type="button"
                  class="ai-btn ai-btn--send"
                  :disabled="chat.sending.value || chat.starting.value || !chat.draft.value.trim() || chat.originBlocked.value"
                  data-test="ai-send-button"
                  @click="onSend"
                >{{ chat.sending.value ? '发送中…' : '发送' }}</button>
              </div>
            </div>
            <p class="ai-muted">会话附件安全绑定契约确认中（TBD-100），附件功能暂停开放，可先用文字描述问题。模型费用：0（桩模式）。</p>
          </template>
        </div>
      </section>

      <footer class="ai-pub-footer">
        <p>隐私提示：本页对话仅供本次咨询使用；转人工与转咨询仅提交您确认的内容。匿名访客仅可转咨询留言，工单请在客户中心登录后办理。</p>
      </footer>
    </main>

    <!-- 右下悬浮锚点入口（#54E3ED 底 / #08162F 字，滚动定位并聚焦输入框） -->
    <button type="button" class="ai-self-fab" aria-label="定位到智能咨询输入框" data-test="ai-fab-anchor" @click="focusComposer">
      智能咨询
    </button>

    <!-- 请求人工弹窗 -->
    <div v-if="handoffOpen" class="ai-modal-mask" @click.self="handoffOpen = false">
      <section class="ai-modal" role="dialog" aria-modal="true" aria-labelledby="ai-ho-title" data-test="ai-handoff-dialog">
        <h2 id="ai-ho-title">请求人工服务</h2>
        <p class="ai-muted">请填写转接原因，提交后会话进入人工跟进流程，同一未结束接管无需重复提交。</p>
        <div class="ai-chips-row">
          <button v-for="chip in HANDOFF_CHIPS" :key="chip" type="button" class="ai-chip" @click="handoffReason = chip">{{ chip }}</button>
        </div>
        <label class="ai-field-label" for="ai-ho-reason">转接原因（1~300 字）</label>
        <textarea id="ai-ho-reason" v-model="handoffReason" class="ai-textarea" maxlength="300" rows="3" data-test="ai-handoff-reason" />
        <p v-if="modalError || chat.errorView.value?.kind === 'handoff_active'" class="ai-field-error" role="alert">{{ modalError || chat.errorView.value?.hint }}</p>
        <div class="ai-modal-actions">
          <button type="button" class="ai-btn ai-btn--outline" @click="handoffOpen = false">取消</button>
          <button type="button" class="ai-btn ai-btn--primary" :disabled="!handoffReason.trim() || chat.handoffSubmitting.value" data-test="ai-handoff-submit" @click="submitHandoff">
            {{ chat.handoffSubmitting.value ? '提交中…' : '提交转人工' }}
          </button>
        </div>
      </section>
    </div>

    <!-- 转咨询留言弹窗（API-12-011） -->
    <div v-if="inquiryOpen" class="ai-modal-mask" @click.self="inquiryOpen = false">
      <section class="ai-modal" role="dialog" aria-modal="true" aria-labelledby="ai-inq-title" data-test="ai-inquiry-dialog">
        <template v-if="inquiryReceipt">
          <h2 id="ai-inq-title">咨询请求已提交</h2>
          <p>已收到您的咨询请求，工作人员将通过您留下的联系方式与您联系。</p>
          <dl class="ai-receipt-box">
            <dt>回执编号</dt>
            <dd data-test="ai-inquiry-receipt">{{ inquiryReceipt }}</dd>
            <dt>联系方式（掩码）</dt>
            <dd data-test="ai-inquiry-masked">{{ inquiryMasked }}</dd>
          </dl>
          <div class="ai-modal-actions">
            <button type="button" class="ai-btn ai-btn--primary" data-test="ai-inquiry-done" @click="inquiryOpen = false">完成</button>
          </div>
        </template>
        <template v-else>
          <h2 id="ai-inq-title">转官网咨询 / 留言</h2>
          <p class="ai-muted">仅提交您主动留下的联系方式用于本次回访，系统不会展示或泄露其他客户资料。</p>
          <label class="ai-field-label" for="ai-inq-contact">联系电话或邮箱（≤120 字）</label>
          <input id="ai-inq-contact" v-model="inquiryContact" type="text" class="ai-input" maxlength="120" placeholder="如 13800001234 或 name@example.com" data-test="ai-inquiry-contact" />
          <label class="ai-consent-label" :class="{ 'ai-consent-label--error': inquiryError?.code.includes('CONSENT_REQUIRED') }">
            <input ref="consentInputEl" v-model="inquiryConsent" type="checkbox" data-test="ai-inquiry-consent" />
            <span>我已阅读并同意将上述问题与联系方式转交工作人员处理</span>
          </label>
          <AiErrorAlert v-if="inquiryError" :error="inquiryError" :show-manual="false" @close="inquiryError = null" />
          <div class="ai-modal-actions">
            <button type="button" class="ai-btn ai-btn--outline" @click="inquiryOpen = false">取消</button>
            <button
              type="button"
              class="ai-btn ai-btn--primary"
              :disabled="!inquiryConsent || !inquiryContact.trim() || inquirySubmitting"
              data-test="ai-inquiry-submit"
              @click="submitInquiry"
            >{{ inquirySubmitting ? '提交中…' : '提交转交' }}</button>
          </div>
        </template>
      </section>
    </div>

    <!-- 引用原文核权弹窗 -->
    <div v-if="citationModal" class="ai-modal-mask" @click.self="citationModal = null">
      <section class="ai-modal ai-modal--wide" role="dialog" aria-modal="true" data-test="ai-citation-modal">
        <h2>{{ citationModal.title || '出处原文' }}</h2>
        <p v-if="citationModal.loading">正在按当前权限核验原文…</p>
        <p v-else-if="citationModal.error" class="ai-citation-invalid" data-test="ai-citation-modal-invalid">{{ citationModal.error || INVALID_CITATION_TEXT }}</p>
        <div v-else class="ai-citation-body">{{ citationModal.body }}</div>
        <div class="ai-modal-actions">
          <button type="button" class="ai-btn ai-btn--primary" @click="citationModal = null">关闭</button>
        </div>
      </section>
    </div>
  </div>
</template>

<style scoped>
.ai-pub-page {
  min-height: 100vh;
  background: #f3f6fb;
  color: #17253d;
  display: flex;
  flex-direction: column;
}
.dark-zone {
  background: #08162f;
  color: #f5faff;
}
.ai-pub-container {
  width: 100%;
  max-width: 960px;
  margin: 0 auto;
  padding: 0 20px;
}
.ai-pub-topbar__inner {
  min-height: 64px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}
.ai-pub-brand {
  color: #f5faff;
  font-size: 18px;
  font-weight: 600;
  text-decoration: none;
  min-height: 44px;
  display: inline-flex;
  align-items: center;
}
.ai-pub-nav {
  display: flex;
  gap: 18px;
  flex-wrap: wrap;
}
.ai-pub-nav a {
  color: #d7e4f7;
  text-decoration: none;
  min-height: 44px;
  display: inline-flex;
  align-items: center;
  font-size: 14px;
}
.ai-pub-main {
  flex: 1;
  padding-top: 20px;
  padding-bottom: calc(64px + env(safe-area-inset-bottom, 0px));
  display: grid;
  gap: 16px;
  align-content: start;
}
.ai-pub-hero {
  border-radius: 14px;
  padding: 24px 28px;
}
.ai-pub-eyebrow {
  margin: 0 0 8px;
  color: #54e3ed;
  font-size: 13px;
  letter-spacing: 0.06em;
}
.ai-pub-hero h1 {
  margin: 0 0 10px;
  font-size: 28px;
  color: #f5faff;
}
.ai-pub-lead {
  margin: 0;
  color: #b6c8e2;
  font-size: 15px;
  line-height: 1.7;
}
.ai-pub-status-row {
  margin-top: 14px;
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  align-items: center;
}
.ai-fee-note {
  font-size: 12px;
  color: #54e3ed;
}
.ai-pub-policy-note {
  margin: 10px 0 0;
  font-size: 12px;
  color: #b6c8e2;
}
.ai-card {
  background: #fff;
  border: 1px solid #e1e8f4;
  border-radius: 12px;
  padding: 18px 20px;
}
.ai-channel-controls {
  display: flex;
  gap: 10px;
  margin-top: 6px;
}
.ai-channel-controls .ai-input {
  flex: 1;
}
.ai-field-label {
  display: block;
  font-size: 13px;
  font-weight: 600;
  color: #17253d;
  margin-bottom: 4px;
}
.ai-input,
.ai-textarea {
  width: 100%;
  border: 1px solid #c9d6ea;
  border-radius: 8px;
  padding: 10px 12px;
  font-size: 16px;
  line-height: 1.6;
  color: #17253d;
  background: #fff;
  box-sizing: border-box;
}
.ai-textarea {
  resize: vertical;
}
.ai-muted {
  margin: 6px 0 0;
  font-size: 12px;
  color: #52617a;
  line-height: 1.6;
}
.ai-btn {
  min-height: 44px;
  padding: 8px 16px;
  border-radius: 8px;
  font-size: 14px;
  cursor: pointer;
  border: 1px solid transparent;
  white-space: nowrap;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  text-decoration: none;
}
.ai-btn:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
.ai-btn--primary {
  background: #164db1;
  color: #fff;
}
.ai-btn--send {
  background: #54e3ed;
  color: #08162f;
  font-weight: 600;
  min-width: 104px;
}
.ai-btn--send:hover:not(:disabled) {
  background: #86f2f8;
}
.ai-btn--send:active:not(:disabled) {
  background: #2ac8d7;
}
.ai-btn--outline {
  background: #fff;
  border-color: #164db1;
  color: #164db1;
}
.ai-btn--ghost {
  background: #f5f8fd;
  border-color: #d4deee;
  color: #164db1;
}
.ai-btn--sm {
  min-height: 36px;
  padding: 4px 12px;
  font-size: 13px;
}
.ai-banner {
  margin: 0;
  padding: 12px 14px;
  border-radius: 10px;
  font-size: 14px;
  line-height: 1.6;
}
.ai-banner--info {
  background: #eaf1ff;
  color: #164db1;
  border: 1px solid #b8ccf5;
}
.ai-banner--success {
  background: #e2f7ed;
  color: #116341;
  border: 1px solid #a9e6c8;
}
.ai-state-pill {
  display: inline-flex;
  align-items: center;
  padding: 3px 10px;
  border-radius: 999px;
  font-size: 12px;
  font-weight: 600;
}
.ai-state-pill--processing {
  background: #eaf1ff;
  color: #164db1;
}
.ai-state-pill--warn {
  background: #fff2d8;
  color: #824500;
}
.ai-state-pill--neutral {
  background: #edf1f6;
  color: #45536a;
}
.ai-human-banner {
  font-size: 12px;
  color: #824500;
  background: #fff2d8;
  padding: 3px 8px;
  border-radius: 6px;
}
.ai-chat-card {
  padding: 0;
  overflow: hidden;
}
.ai-chat-toolbar {
  display: flex;
  justify-content: space-between;
  gap: 10px;
  flex-wrap: wrap;
  padding: 12px 16px;
  border-bottom: 1px solid #edf1f7;
}
.ai-chat-toolbar__left,
.ai-chat-toolbar__right {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}
.ai-stream-notice {
  padding: 10px 16px;
  background: #fff2d8;
  color: #824500;
  font-size: 13px;
  display: flex;
  justify-content: space-between;
  gap: 10px;
  align-items: center;
}
.ai-inline-btn {
  border: 1px solid currentColor;
  background: #fff;
  border-radius: 6px;
  padding: 4px 10px;
  cursor: pointer;
  color: inherit;
}
.ai-messages {
  max-height: 560px;
  min-height: 280px;
  overflow-y: auto;
  padding: 20px 16px;
  display: grid;
  gap: 14px;
  align-content: start;
}
.ai-welcome-empty {
  background: #f7faff;
  border: 1px dashed #c8d8f2;
  border-radius: 12px;
  padding: 20px;
}
.ai-welcome-text {
  margin: 0 0 6px;
  font-size: 15px;
  line-height: 1.7;
}
.ai-quick-grid {
  margin-top: 12px;
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}
.ai-quick-chip {
  text-align: left;
  background: #fff;
  border: 1px solid #d7e3f6;
  border-radius: 8px;
  padding: 10px 12px;
  min-height: 44px;
  color: #164db1;
  cursor: pointer;
  font-size: 13px;
  line-height: 1.5;
}
.ai-bubble-row {
  display: flex;
}
.ai-bubble-row--user {
  justify-content: flex-end;
}
.ai-bubble {
  max-width: 82%;
  padding: 12px 14px;
  border-radius: 12px;
  background: #f2f5fa;
  border: 1px solid #e1e8f4;
}
.ai-bubble--user {
  background: #eaf1ff;
  border-color: #c3d6fa;
}
.ai-bubble--staff {
  background: #e2f7ed;
  border-color: #b6e8cd;
}
.ai-bubble__meta {
  display: flex;
  gap: 8px;
  align-items: center;
  margin-bottom: 6px;
  font-size: 12px;
  color: #52617a;
}
.ai-bubble__tag {
  color: #164db1;
}
.ai-bubble__body {
  white-space: pre-wrap;
  word-break: break-word;
  font-size: 15px;
  line-height: 1.7;
}
.ai-feedback {
  margin-top: 10px;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}
.ai-fb-btn {
  min-height: 32px;
  padding: 3px 10px;
  font-size: 12px;
  border-radius: 6px;
  border: 1px solid #c9d6ea;
  background: #fff;
  color: #45536a;
  cursor: pointer;
}
.ai-rated-ok {
  font-size: 12px;
  color: #116341;
}
.ai-fb-form {
  width: 100%;
  display: grid;
  gap: 6px;
  justify-items: start;
}
.ai-field-error {
  margin: 4px 0;
  font-size: 13px;
  color: #a32032;
}
.ai-composer {
  border-top: 1px solid #edf1f7;
  padding: 14px 16px calc(14px + env(safe-area-inset-bottom, 0px));
  display: grid;
  gap: 8px;
}
.ai-composer__bar {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}
.ai-composer__actions {
  display: flex;
  gap: 8px;
}
.ai-counter {
  font-size: 12px;
  color: #52617a;
  font-variant-numeric: tabular-nums;
}
.ai-sending-hint {
  font-size: 13px;
  color: #164db1;
}
.ai-closed-box {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 12px;
  flex-wrap: wrap;
}
.ai-empty-card h2 {
  margin: 0 0 8px;
  font-size: 18px;
}
.ai-inline-links {
  margin-top: 12px;
  display: flex;
  gap: 12px;
  flex-wrap: wrap;
}
.ai-link-btn {
  background: #fff;
  border: 1px solid #164db1;
  color: #164db1;
  padding: 6px 12px;
  border-radius: 6px;
  text-decoration: none;
  font-size: 13px;
  cursor: pointer;
}
.ai-pub-footer {
  font-size: 12px;
  color: #52617a;
  line-height: 1.7;
}
.ai-self-fab {
  position: fixed;
  right: 20px;
  bottom: calc(24px + env(safe-area-inset-bottom, 0px));
  z-index: 20;
  background: #54e3ed;
  color: #08162f;
  border: 0;
  border-radius: 999px;
  min-height: 48px;
  padding: 10px 20px;
  font-weight: 700;
  font-size: 15px;
  box-shadow: 0 8px 24px rgba(8, 22, 47, 0.28);
  cursor: pointer;
}
.ai-self-fab:hover {
  background: #86f2f8;
}
.ai-modal-mask {
  position: fixed;
  inset: 0;
  z-index: 50;
  background: rgba(8, 22, 47, 0.55);
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 16px;
}
.ai-modal {
  background: #fff;
  border-radius: 14px;
  padding: 22px;
  width: 100%;
  max-width: 480px;
  max-height: 88vh;
  overflow-y: auto;
  display: grid;
  gap: 10px;
}
.ai-modal--wide {
  max-width: 680px;
}
.ai-modal h2 {
  margin: 0;
  font-size: 20px;
}
.ai-chips-row {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}
.ai-chip {
  min-height: 36px;
  padding: 4px 12px;
  border-radius: 999px;
  border: 1px solid #c9d6ea;
  background: #f5f8fd;
  color: #164db1;
  cursor: pointer;
}
.ai-consent-label {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  font-size: 14px;
  line-height: 1.6;
  cursor: pointer;
  padding: 8px;
  border-radius: 6px;
}
.ai-consent-label input {
  width: 18px;
  height: 18px;
  margin-top: 3px;
  flex-shrink: 0;
}
.ai-consent-label--error {
  background: #ffecef;
  color: #a32032;
}
.ai-modal-actions {
  display: flex;
  justify-content: flex-end;
  gap: 10px;
  margin-top: 6px;
}
.ai-receipt-box {
  display: grid;
  grid-template-columns: 110px 1fr;
  gap: 8px;
  background: #f5f8fd;
  padding: 12px;
  border-radius: 8px;
  font-size: 14px;
}
.ai-receipt-box dt {
  color: #52617a;
}
.ai-receipt-box dd {
  margin: 0;
  font-family: monospace;
  word-break: break-all;
}
.ai-citation-body {
  white-space: pre-wrap;
  line-height: 1.75;
  font-size: 14px;
}
.ai-citation-invalid {
  color: #45536a;
}
.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip: rect(0, 0, 0, 0);
}
@media (max-width: 640px) {
  .ai-pub-container {
    padding: 0 12px;
  }
  .ai-pub-main {
    padding-top: 10px;
  }
  .ai-pub-hero {
    padding: 16px;
  }
  .ai-pub-hero h1 {
    font-size: 22px;
  }
  .ai-quick-grid {
    grid-template-columns: 1fr;
  }
  .ai-bubble {
    max-width: 92%;
  }
  .ai-self-fab {
    bottom: calc(18px + env(safe-area-inset-bottom, 0px));
    right: 14px;
    min-height: 44px;
    padding: 8px 14px;
    font-size: 13px;
  }
}
</style>
