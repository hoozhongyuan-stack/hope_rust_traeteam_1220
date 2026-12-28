<script setup lang="ts">
// UI-12-06 客户智能服务与转工单（客户中心 PC/H5；CT-13/CT-14、B5-GATE-08/09/11）
// 契约：API-12-018/031/019/028/020/021/022/012；附件 API-15-021/022/024 按 TBD-100 暂停边界禁用。
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import {
  aiCharCount,
  aiConvStateLabel,
  aiRoleLabel,
  buildAiIdempotencyKey,
  describeAiError,
  INVALID_CITATION_TEXT,
  isAiUuid,
  validateTicketInput,
  type AiCitationView,
} from '#shared/utils/ai'
import { aiBffRequest } from '../../utils/aiClient'
import { useAiConversation } from '../../composables/useAiConversation'
import { useKbPortalContext } from '../../composables/useKbPortalContext'
import KbPortalContextBar from '../../components/knowledge/KbPortalContextBar.vue'
import AiErrorAlert from '../../components/ai/AiErrorAlert.vue'
import AiCitationList from '../../components/ai/AiCitationList.vue'

definePageMeta({ middleware: 'portal-guard' })
useHead({
  title: '客户智能服务与转工单',
  meta: [
    { name: 'robots', content: 'noindex,nofollow,noarchive' },
    { name: 'referrer', content: 'no-referrer' },
  ],
})

const route = useRoute()
const router = useRouter()
const ctx = useKbPortalContext()

const channelInput = ref(typeof route.query.channel === 'string' ? route.query.channel : '')
const composerEl = ref<HTMLTextAreaElement | null>(null)
const messageListEl = ref<HTMLElement | null>(null)
const contextBanner = ref('')

const chat = useAiConversation({
  bffBase: '/api/ai/portal',
  ensureCsrf: () => ctx.ensureCsrf(),
  guard: {
    epoch: () => ctx.contextEpoch.value,
    customerId: () => ctx.customerId.value,
    isCurrent: (e, c, s) => ctx.isCurrent(e, c, s),
  },
  onPersistRoute: (convId, chId) => {
    const q: Record<string, string> = {}
    const ch = chId || channelInput.value
    if (ch) q.channel = ch
    if (convId) q.conv = convId
    void router.replace({ path: '/portal/ai-assistant', query: q })
  },
})

function clearTicketDrafts() {
  ticketOpen.value = false
  ticketTitle.value = ''
  ticketSummary.value = ''
  ticketConfirmed.value = false
  ticketResult.value = null
  ticketError.value = null
  ticketIdemKey = ''
}

// 会话被清空（如 401 12_031_SESSION 会话归属失效或主动关闭视图）时同步清理本页工单草稿与旧工单卡片，避免跨会话残留
watch(() => chat.conversationId.value, (val, oldVal) => {
  if (!val && oldVal) clearTicketDrafts()
})

function clearForEnterpriseSwitch(notice: string) {
  chat.clearAllPrivate()
  clearTicketDrafts()
  handoffOpen.value = false
  handoffReason.value = ''
  citationModal.value = null
  contextBanner.value = notice
  // 清除浏览器历史栈当前项中的旧企业会话参数，防止后退恢复旧 conversation_id
  if (typeof window !== 'undefined') {
    const url = new URL(window.location.href)
    url.searchParams.delete('conv')
    window.history.replaceState(window.history.state, '', url.pathname + url.search)
  }
}

watch(
  () => ctx.contextEpoch.value,
  () => {
    clearForEnterpriseSwitch(ctx.switching.value
      ? '正在切换企业上下文，原企业会话、草稿、引用与转工单表单已立即清空…'
      : '企业上下文已变化，原企业会话、草稿与转工单表单已清空，请在新企业下重新开启会话。')
  },
  { flush: 'sync' },
)

const QUICK_QUESTIONS = [
  '如何查看本企业的合同与服务进度？',
  '工单处理进度与确认流程是怎样的？',
  '服务账单与发票如何核对？',
  '如何申请人工客服协助？',
]

// 请求人工（022）
const handoffOpen = ref(false)
const handoffReason = ref('')
const modalError = ref<string | null>(null)
const HANDOFF_CHIPS = ['产品使用咨询', '合同/项目进度', '账单与发票', '故障与服务支持']

function openHandoff() {
  if (!chat.conversationId.value) {
    chat.inputError.value = '请先开启会话后再请求人工服务'
    return
  }
  modalError.value = null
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

// 转工单（012）
const ticketOpen = ref(false)
const ticketTitle = ref('')
const ticketSummary = ref('')
const ticketConfirmed = ref(false)
const ticketSubmitting = ref(false)
const ticketError = ref<ReturnType<typeof describeAiError> | null>(null)
const ticketResult = ref<{ id: string; ticketNo: string; label: string } | null>(null)
const ticketConfirmedEl = ref<HTMLInputElement | null>(null)
let ticketIdemKey = ''

function buildTicketDrafts() {
  const firstUser = chat.bubbles.value.find((b) => b.role === 'user' && b.body)
  const rawTitle = firstUser?.body ? firstUser.body.trim() : chat.subject.value.trim()
  ticketTitle.value = Array.from(rawTitle || '客户智能服务转工单').slice(0, 60).join('')
  // 仅汇总当前界面可见的提问与答复气泡文本（剔除 system/空正文），绝不包含系统提示词或内部备注
  const visible = chat.bubbles.value
    .filter((b) => (b.role === 'user' || b.role === 'assistant' || b.role === 'staff') && b.body && b.state !== 'purged')
    .slice(-6)
  let s = visible.map((b) => `${b.role === 'user' ? '客户提问' : b.role === 'staff' ? '人工坐席答复' : '智能助手答复'}：${(b.body || '').slice(0, 600)}`).join('\n')
  ticketSummary.value = Array.from(s).slice(0, 1900).join('')
  ticketConfirmed.value = false
  ticketError.value = null
  ticketIdemKey = buildAiIdempotencyKey('012')
}

function openTicket() {
  if (!chat.conversationId.value) {
    chat.inputError.value = '请先开启会话并咨询后再转工单'
    return
  }
  buildTicketDrafts()
  ticketOpen.value = true
}

async function submitTicket() {
  if (ticketSubmitting.value || !chat.conversationId.value) return
  ticketError.value = null
  const v = validateTicketInput({ title: ticketTitle.value, summary: ticketSummary.value, confirmed: ticketConfirmed.value })
  if (!v.ok) {
    ticketError.value = describeAiError({ status: v.field === 'confirmed' ? 409 : 422, code: '12_012_TICKET_CONFIRM', message: v.message })
    if (v.field === 'confirmed') {
      ticketConfirmedEl.value?.focus()
    } else {
      void nextTick(() => document.getElementById(v.field === 'title' ? 'ai-ticket-title-input' : 'ai-ticket-summary-input')?.focus())
    }
    return
  }

  const cid = chat.conversationId.value
  const reqEpoch = ctx.contextEpoch.value
  const reqCustomer = ctx.customerId.value
  ticketSubmitting.value = true
  try {
    const csrfToken = await ctx.ensureCsrf()
    if (!ctx.isCurrent(reqEpoch, reqCustomer)) return
    const res = await aiBffRequest(`/api/ai/portal/conversations/${cid}/ticket`, {
      method: 'POST',
      body: { title: v.value.title, summary: v.value.summary, confirmed: true },
      csrfToken,
      ifMatch: chat.rowVersion.value > 0 ? chat.rowVersion.value : undefined,
      idempotencyKey: ticketIdemKey,
    })
    if (!ctx.isCurrent(reqEpoch, reqCustomer)) return

    if (res.ok) {
      const tid = String(res.data?.ticket_id || '')
      const tno = typeof res.data?.ticket_no === 'string' ? res.data.ticket_no : ''
      ticketResult.value = { id: tid, ticketNo: tno, label: tno || tid }
      ticketOpen.value = false
      ticketIdemKey = ''
      // 转工单不改变会话 3 态机，但必须同步最新 ETag/row_version 供下次 If-Match 使用
      await chat.refreshDetail()
      if (!ctx.isCurrent(reqEpoch, reqCustomer)) return
      await nextTick()
      scrollToBottom()
      return
    }

    const view = describeAiError({
      status: res.status,
      code: res.code,
      message: res.message,
      errors: res.errors,
      data: res.data,
      details: res.details,
    })
    if (res.status === 403) {
      view.hint = `当前企业成员资格或服务权限已变更，无法提交工单（${res.message || '服务端拒绝'}）。您的标题与摘要已保留，可长按复制。`
    }
    ticketError.value = view
    if (view.kind === 'confirm_required' && view.code.includes('12_012_TICKET_CONFIRM')) {
      await nextTick()
      ticketConfirmedEl.value?.focus()
    } else if (view.field === 'title' || view.field === 'summary') {
      await nextTick()
      document.getElementById(view.field === 'title' ? 'ai-ticket-title-input' : 'ai-ticket-summary-input')?.focus()
    }
  } finally {
    ticketSubmitting.value = false
  }
}

// 引用逐次核权（客户中心阅读 API-11-016，经既有 BFF）
const citationModal = ref<{ loading: boolean; title: string; body: string; error: string } | null>(null)

async function onCitationSelect(c: AiCitationView) {
  if (c.invalid || !c.sourceAvailable || !c.revisionId) return
  const reqEpoch = ctx.contextEpoch.value
  const reqCustomer = ctx.customerId.value
  citationModal.value = { loading: true, title: c.label, body: '', error: '' }
  try {
    const r = await fetch(`/api/kb/portal/revisions/${encodeURIComponent(c.revisionId)}`, {
      credentials: 'include',
      cache: 'no-store',
    })
    if (!ctx.isCurrent(reqEpoch, reqCustomer)) {
      citationModal.value = null
      return
    }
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
    if (ctx.isCurrent(reqEpoch, reqCustomer)) {
      citationModal.value = { loading: false, title: '', body: '', error: '该引用资料已失效或当前不可查看' }
    }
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
  if (!ctx.memberId.value) {
    chat.inputError.value = '当前未完成企业成员上下文确认，请先选择或切换至您的企业'
    return
  }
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
  if (!ctx.memberId.value) {
    chat.inputError.value = '请先选择或切换至您的企业'
    return
  }
  chat.clearConversationState()
  chat.contextNotice.value = ''
  chat.handoffNotice.value = ''
  ticketResult.value = null
  contextBanner.value = ''
  const ch = channelInput.value.trim()
  const q: Record<string, string> = {}
  if (ch) q.channel = ch
  await router.replace({ path: '/portal/ai-assistant', query: q })
  if (ch) {
    const ok = await chat.startConversation(ch)
    if (ok) {
      await nextTick()
      scrollToBottom()
    }
  } else {
    chat.inputError.value = '请填写客户渠道 ID（channel_id）后开启会话'
  }
}

async function onSwitchEnterprise(memberId: string) {
  const res = await ctx.switchEnterprise(memberId)
  if (res.ok) {
    contextBanner.value = `已切换到「${res.company}」，旧企业会话、草稿、引用与转工单表单已全部清空，请重新开启新会话。`
    void router.replace({ path: '/portal/ai-assistant', query: channelInput.value ? { channel: channelInput.value } : {} })
  }
}

function onRetryContexts() {
  void ctx.refreshContextsAndCsrf()
}

function onErrorReload() {
  if (chat.errorView.value?.kind === 'login_required') {
    void navigateTo({ path: '/portal/login', query: { return_path: route.fullPath || '/portal/ai-assistant' } })
    return
  }
  if (/^12_(015|020)_CHAT_SCOPE$/.test(chat.errorView.value?.code || '')) {
    chat.clearConversationState({ keepDraft: true })
    contextBanner.value = '原会话不在当前企业可访问范围内，已为您清空会话视图；请点击「开启会话」新建当前企业会话。'
    void router.replace({ path: '/portal/ai-assistant', query: channelInput.value ? { channel: channelInput.value } : {} })
    return
  }
  void chat.reconnect()
}

function focusComposer() {
  composerEl.value?.scrollIntoView({ block: 'center' })
  composerEl.value?.focus()
}

function goPortalHelp() {
  window.location.href = '/portal/help'
}

let onPageShow: ((e: PageTransitionEvent) => void) | null = null
let onFocus: (() => void) | null = null

onMounted(async () => {
  onPageShow = (e: PageTransitionEvent) => {
    if (!e.persisted) return
    void ctx.verifyIdentityOnResume().then((changed) => {
      if (changed) {
        clearForEnterpriseSwitch('检测到登录企业或成员上下文已变化，已清空原企业会话数据，请重新开启会话。')
      }
    })
  }
  onFocus = () => {
    if (ctx.switching.value) return
    void ctx.verifyIdentityOnResume().then((changed) => {
      if (changed) {
        clearForEnterpriseSwitch('窗口切回时检测到企业或成员上下文已变化，已清空原企业会话数据。')
      }
    })
  }
  window.addEventListener('pageshow', onPageShow)
  window.addEventListener('focus', onFocus)

  const ok = await ctx.refreshContextsAndCsrf()
  if (!ok) return
  const deepConv = typeof route.query.conv === 'string' && isAiUuid(route.query.conv) ? route.query.conv : ''
  if (deepConv && ctx.memberId.value) {
    const restored = await chat.restoreConversation(deepConv)
    if (restored) {
      await nextTick()
      scrollToBottom()
    }
  }
})

onBeforeUnmount(() => {
  chat.clearAllPrivate()
  if (onPageShow) window.removeEventListener('pageshow', onPageShow)
  if (onFocus) window.removeEventListener('focus', onFocus)
})
</script>

<template>
  <div class="portal-ai-page" data-ui-code="UI-12-06">
    <header class="portal-ai-topbar">
      <div class="portal-ai-container portal-ai-topbar__inner">
        <a href="/portal" class="portal-ai-brand">客户中心 · 智能服务</a>
        <nav class="portal-ai-nav" aria-label="客户中心导航">
          <a href="/portal">客户工作台</a>
          <a href="/portal/tickets">我的工单</a>
          <a href="/portal/tickets/new">提交工单</a>
          <a href="/portal/help">帮助中心</a>
        </nav>
      </div>
    </header>

    <div class="portal-ai-layout">
      <aside class="portal-ai-side" aria-label="客户中心功能菜单">
        <p class="portal-ai-side__title">客户服务</p>
        <a href="/portal" class="portal-ai-side__link">客户工作台</a>
        <a href="/portal/ai-assistant" class="portal-ai-side__link portal-ai-side__link--active" aria-current="page">智能服务与转工单</a>
        <a href="/portal/help" class="portal-ai-side__link">客户帮助中心</a>
        <a href="/portal/tickets" class="portal-ai-side__link">我的工单</a>
        <a href="/portal/tickets/new" class="portal-ai-side__link">直接提交工单</a>
      </aside>

      <main class="portal-ai-main">
        <KbPortalContextBar
          :company="ctx.company.value"
          :site-label="ctx.siteLabel.value"
          :customer-id="ctx.customerId.value"
          :member-id="ctx.memberId.value"
          :switching="ctx.switching.value"
          :contexts="ctx.contexts.value"
          :open="ctx.switcherOpen.value"
          :error="ctx.contextError.value || ctx.contextsError.value"
          @open-switcher="ctx.switcherOpen.value = true"
          @close-switcher="ctx.switcherOpen.value = false"
          @switch="onSwitchEnterprise"
          @retry-contexts="onRetryContexts"
        />

        <section class="ai-p-card ai-portal-head">
          <div>
            <h1>客户智能服务与转工单</h1>
            <p class="ai-p-muted">按当前企业、有效成员与站点授权提供服务；切换企业自动结束并清空当前会话与草稿。</p>
          </div>
          <div class="ai-portal-head__badges">
            <span
              class="ai-state-pill"
              :class="chat.convState.value === 'human' ? 'ai-state-pill--warn' : chat.convState.value === 'closed' ? 'ai-state-pill--neutral' : 'ai-state-pill--processing'"
              data-test="ai-portal-conv-state"
            >{{ chat.conversationId.value ? aiConvStateLabel(chat.convState.value) : '未开启会话' }}</span>
            <span class="ai-p-fee" data-test="ai-portal-fee-stub">模型费用：0（桩模式）</span>
          </div>
        </section>

        <p class="ai-p-policy">外部模型外发未获批准，本页面不提供外发开关；不会把非公开企业资料发送给未获准的外部模型。</p>

        <div v-if="ctx.switching.value" class="ai-switch-mask" role="status" data-test="ai-switching-mask">正在切换企业上下文，已清空旧企业数据…</div>

        <p v-if="contextBanner || chat.contextNotice.value" class="ai-p-banner ai-p-banner--info" role="status" data-test="ai-portal-context-notice">{{ [contextBanner, chat.contextNotice.value].filter(Boolean).join('；') }}</p>
        <p v-if="chat.handoffWaiting.value" class="ai-p-banner ai-p-banner--info" role="status" data-test="ai-portal-handoff-waiting">接管申请待坐席受理（waiting）：会话暂未切换为人工处理，期间发送的消息作为留言留存、不调用模型。</p>
        <p v-if="chat.handoffNotice.value" class="ai-p-banner ai-p-banner--success" role="status" data-test="ai-portal-handoff-notice">{{ chat.handoffNotice.value }}</p>

        <div v-if="!ctx.memberId.value && ctx.ready.value" class="ai-p-card" role="alert" data-test="ai-no-member-card">
          <h2>请先选择或切换至您的企业</h2>
          <p class="ai-p-muted">智能服务与客户工单需要有效的当前企业成员上下文。</p>
          <button type="button" class="ai-p-btn ai-p-btn--primary" @click="ctx.switcherOpen.value = true">选择企业</button>
        </div>

        <template v-else>
          <section class="ai-p-card">
            <label for="ai-portal-channel" class="ai-p-label">客户渠道 ID（channel_id）</label>
            <div class="ai-p-channel-row">
              <input id="ai-portal-channel" v-model="channelInput" type="text" class="ai-p-input" maxlength="64" placeholder="客户中心投放渠道 UUID" data-test="ai-portal-channel-input" />
              <button type="button" class="ai-p-btn ai-p-btn--primary" :disabled="chat.starting.value || ctx.switching.value" data-test="ai-portal-start" @click="onStartFresh">
                {{ chat.starting.value ? '正在开启…' : '开启新会话' }}
              </button>
            </div>
          </section>

          <div v-if="chat.errorView.value">
            <AiErrorAlert
              :error="chat.errorView.value"
              @close="chat.errorView.value = null"
              @reload="onErrorReload"
              @manual="openHandoff"
              @help="goPortalHelp"
            />
            <div v-if="chat.errorView.value.kind === 'budget_exhausted'" class="ai-p-inline-actions">
              <button type="button" class="ai-p-btn ai-p-btn--primary" data-test="ai-budget-portal-handoff" @click="openHandoff">转人工处理</button>
              <button type="button" class="ai-p-btn ai-p-btn--outline" :disabled="!chat.conversationId.value" data-test="ai-budget-portal-ticket" @click="openTicket">转工单处理</button>
            </div>
          </div>

          <section v-if="chat.agentOffline.value" class="ai-p-card" data-test="ai-portal-offline-card">
            <h2>当前站点暂未开放智能服务</h2>
            <p class="ai-p-muted">智能服务不可用不影响传统人工工单通道，您仍可前往帮助中心检索或直接提交工单。</p>
            <div class="ai-p-inline-actions">
              <a href="/portal/help" class="ai-p-btn ai-p-btn--primary" data-test="ai-portal-offline-help">前往客户帮助中心</a>
              <a href="/portal/tickets/new" class="ai-p-btn ai-p-btn--outline" data-test="ai-portal-offline-ticket-new">直接提交工单</a>
            </div>
          </section>

          <section class="ai-p-card ai-p-chat-card" aria-label="客户智能会话">
            <div class="ai-p-toolbar">
              <div class="ai-p-toolbar__group">
                <button type="button" class="ai-p-btn ai-p-btn--ghost" :disabled="!chat.conversationId.value" data-test="ai-portal-handoff-open" @click="openHandoff">请求人工</button>
                <button type="button" class="ai-p-btn ai-p-btn--ghost" :disabled="!chat.conversationId.value" data-test="ai-open-ticket" @click="openTicket">转工单</button>
              </div>
              <button type="button" class="ai-p-btn ai-p-btn--ghost" :disabled="!chat.conversationId.value || chat.syncing.value" data-test="ai-portal-reconnect" @click="chat.reconnect">
                {{ chat.syncing.value ? '同步中…' : '重连并补齐' }}
              </button>
            </div>

            <div v-if="chat.streamNotice.value" class="ai-stream-notice" role="status" data-test="ai-portal-stream-notice">
              <span>{{ chat.streamNotice.value }}</span>
              <button type="button" class="ai-inline-btn" :disabled="!chat.conversationId.value" @click="chat.reconnect">点击重试同步消息</button>
            </div>

            <div ref="messageListEl" class="ai-messages" data-test="ai-portal-message-list">
              <div v-if="!chat.bubbles.value.length" class="ai-welcome-empty" data-test="ai-portal-empty">
                <p class="ai-welcome-text">{{ chat.welcome.value || '您好，我是客户中心智能助手。当前企业上下文有效时，可为您解答服务问题并协助转人工或转工单。' }}</p>
                <div class="ai-quick-grid">
                  <button v-for="q in QUICK_QUESTIONS" :key="q" type="button" class="ai-quick-chip" data-test="ai-portal-quick" @click="fillQuickQuestion(q)">{{ q }}</button>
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
                    <span>{{ aiRoleLabel(b.role) }}</span>
                    <span v-if="b.provisional" class="ai-bubble__tag">接收中…</span>
                  </div>
                  <div class="ai-bubble__body" :data-test="`ai-portal-bubble-${b.seq}`">
                    <template v-if="b.state === 'purged' || b.body === null">该消息已过保留期不再展示</template>
                    <template v-else>{{ b.body }}</template>
                  </div>

                  <AiCitationList
                    v-if="b.state !== 'purged' && b.body !== null"
                    :citations="b.citations"
                    :message-id="b.messageId"
                    @select="onCitationSelect"
                  />

                  <div v-if="b.role !== 'user' && b.body && !b.provisional && b.state !== 'purged' && b.messageId" class="ai-feedback">
                    <span v-if="chat.ratedMap.value[b.messageId]" class="ai-rated-ok" :data-test="`ai-portal-rated-${b.messageId}`">感谢您的反馈</span>
                    <template v-else>
                      <button
                        type="button"
                        class="ai-fb-btn"
                        :disabled="chat.feedbackPending.value.includes(b.messageId)"
                        :data-test="`ai-portal-rate-up-${b.messageId}`"
                        @click="chat.submitFeedback(b.messageId, 'up')"
                      >有帮助</button>
                      <button
                        type="button"
                        class="ai-fb-btn"
                        :disabled="chat.feedbackPending.value.includes(b.messageId)"
                        :data-test="`ai-portal-rate-down-${b.messageId}`"
                        @click="chat.downOpenFor.value = chat.downOpenFor.value === b.messageId ? null : b.messageId"
                      >没帮助</button>
                    </template>
                    <form v-if="chat.downOpenFor.value === b.messageId && !chat.ratedMap.value[b.messageId]" class="ai-fb-form" @submit.prevent="chat.submitFeedback(b.messageId, 'down')">
                      <textarea v-model="chat.downDraft.value[b.messageId]" class="ai-p-textarea" maxlength="1000" rows="2" placeholder="补充说明（选填，≤1000 字）" :data-test="`ai-portal-feedback-detail-${b.messageId}`" />
                      <button type="submit" class="ai-p-btn ai-p-btn--primary ai-p-btn--sm" :disabled="chat.feedbackPending.value.includes(b.messageId)" :data-test="`ai-portal-feedback-submit-${b.messageId}`">提交评价</button>
                    </form>
                    <p v-if="chat.feedbackErrors.value[b.messageId]" class="ai-field-error" role="alert">{{ chat.feedbackErrors.value[b.messageId] }}</p>
                  </div>
                </div>
              </article>

              <!-- 工单已创建系统卡片（不改变会话 3 态机） -->
              <div v-if="ticketResult" class="ai-ticket-created" role="status" data-test="ai-ticket-created-card">
                <strong>工单已创建</strong>
                <p>工单号（ticket_no）：<code data-test="ai-ticket-no">{{ ticketResult.ticketNo || ticketResult.label }}</code></p>
                <p v-if="ticketResult.id" class="ai-p-muted">工单内部标识（ticket_id）：<code data-test="ai-ticket-id">{{ ticketResult.id }}</code></p>
                <div class="ai-p-inline-actions">
                  <a v-if="ticketResult.id" :href="`/portal/tickets/${ticketResult.id}`" class="ai-p-btn ai-p-btn--primary ai-p-btn--sm" data-test="ai-ticket-detail-link">查看工单进度</a>
                  <a href="/portal/tickets" class="ai-p-btn ai-p-btn--outline ai-p-btn--sm" data-test="ai-ticket-list-link">查看我的工单</a>
                </div>
              </div>

              <div v-if="chat.sending.value" class="ai-sending-hint" role="status">正在处理（请勿重复提交）…</div>
            </div>

            <div class="ai-composer">
              <p v-if="chat.inputError.value" class="ai-field-error" role="alert" data-test="ai-portal-input-error">{{ chat.inputError.value }}</p>
              <p v-if="chat.convState.value === 'human'" class="ai-p-muted">人工客服已接入，自动回答已暂停；您发送的文字将直接转给人工坐席。</p>
              <template v-if="chat.convState.value === 'closed'">
                <div class="ai-p-inline-actions">
                  <p>本会话已结束。</p>
                  <button type="button" class="ai-p-btn ai-p-btn--primary" data-test="ai-portal-closed-restart" @click="onStartFresh">开启新会话</button>
                </div>
              </template>
              <template v-else>
                <label for="ai-portal-composer" class="sr-only">输入咨询内容</label>
                <textarea
                  id="ai-portal-composer"
                  ref="composerEl"
                  v-model="chat.draft.value"
                  class="ai-p-textarea"
                  maxlength="8000"
                  rows="3"
                  placeholder="请输入咨询内容（1~8000 字）"
                  data-test="ai-portal-composer-input"
                  @keydown.enter.ctrl.prevent="onSend"
                  @keydown.enter.meta.prevent="onSend"
                />
                <div class="ai-p-composer-bar">
                  <span class="ai-p-counter" data-test="ai-portal-char-count">{{ aiCharCount(chat.draft.value) }} / 8000</span>
                  <div class="ai-p-composer-btns">
                    <button type="button" class="ai-p-btn ai-p-btn--outline" disabled data-test="ai-portal-attachment-disabled">附件安全核验基座待开放</button>
                    <button
                      type="button"
                      class="ai-p-btn ai-p-btn--primary"
                      :disabled="chat.sending.value || chat.starting.value || !chat.draft.value.trim() || ctx.switching.value"
                      data-test="ai-portal-send"
                      @click="onSend"
                    >{{ chat.sending.value ? '发送中…' : '发送' }}</button>
                  </div>
                </div>
                <p class="ai-p-muted">附件上传链路（API-15-021/022/024）待 TBD-100 裁决开放，未就绪文件 ID 不会被挂载。</p>
              </template>
            </div>
          </section>
        </template>
      </main>
    </div>

    <!-- 请求人工弹窗 -->
    <div v-if="handoffOpen" class="ai-p-modal-mask" @click.self="handoffOpen = false">
      <section class="ai-p-modal" role="dialog" aria-modal="true" aria-labelledby="ai-portal-ho-title" data-test="ai-portal-handoff-dialog">
        <h2 id="ai-portal-ho-title">请求人工服务</h2>
        <p class="ai-p-muted">坐席接入后将在此会话直接回复，请填写转接原因（≤300 字）。</p>
        <div class="ai-chips-row">
          <button v-for="chip in HANDOFF_CHIPS" :key="chip" type="button" class="ai-chip" @click="handoffReason = chip">{{ chip }}</button>
        </div>
        <textarea v-model="handoffReason" class="ai-p-textarea" maxlength="300" rows="3" data-test="ai-portal-handoff-reason" />
        <p v-if="modalError" class="ai-field-error" role="alert">{{ modalError }}</p>
        <div class="ai-p-modal-actions">
          <button type="button" class="ai-p-btn ai-p-btn--outline" @click="handoffOpen = false">取消</button>
          <button type="button" class="ai-p-btn ai-p-btn--primary" :disabled="!handoffReason.trim() || chat.handoffSubmitting.value" data-test="ai-portal-handoff-submit" @click="submitHandoff">
            {{ chat.handoffSubmitting.value ? '提交中…' : '提交转人工' }}
          </button>
        </div>
      </section>
    </div>

    <!-- 转工单确认弹窗（012） -->
    <div v-if="ticketOpen" class="ai-p-modal-mask" @click.self="ticketOpen = false">
      <section class="ai-p-modal" role="dialog" aria-modal="true" aria-labelledby="ai-ticket-title-h" data-test="ai-ticket-dialog">
        <h2 id="ai-ticket-title-h">确认转工单</h2>
        <p class="ai-p-muted">当前企业：{{ ctx.customerId.value }}。提交后由模块 05 原工单服务受理，不改变当前会话的 3 态状态机。</p>

        <label class="ai-p-label" for="ai-ticket-title-input">工单标题（≤160 字）</label>
        <input id="ai-ticket-title-input" v-model="ticketTitle" type="text" class="ai-p-input" maxlength="160" data-test="ai-ticket-title" />

        <label class="ai-p-label" for="ai-ticket-summary-input">可编辑摘要（≤2000 字，仅含界面可见问答要点）</label>
        <textarea id="ai-ticket-summary-input" v-model="ticketSummary" class="ai-p-textarea" maxlength="2000" rows="7" data-test="ai-ticket-summary" />
        <p class="ai-p-muted">请勿填写内部意见或他人资料；禁止传递系统提示词、内部审批意见。</p>

        <label class="ai-p-consent">
          <input ref="ticketConfirmedEl" v-model="ticketConfirmed" type="checkbox" data-test="ai-ticket-confirmed" />
          <span>我确认提交以上摘要为客户服务工单，并知晓仅提交勾选确认的必要内容</span>
        </label>

        <AiErrorAlert v-if="ticketError" :error="ticketError" :show-manual="false" @close="ticketError = null" />

        <div class="ai-p-modal-actions">
          <button type="button" class="ai-p-btn ai-p-btn--outline" @click="ticketOpen = false">暂不提交</button>
          <button
            type="button"
            class="ai-p-btn ai-p-btn--primary"
            :disabled="!ticketConfirmed || !ticketTitle.trim() || !ticketSummary.trim() || ticketSubmitting"
            data-test="ai-ticket-submit"
            @click="submitTicket"
          >{{ ticketSubmitting ? '创建中…' : '确认并创建工单' }}</button>
        </div>
      </section>
    </div>

    <!-- 引用原文核权弹窗 -->
    <div v-if="citationModal" class="ai-p-modal-mask" @click.self="citationModal = null">
      <section class="ai-p-modal ai-p-modal--wide" role="dialog" aria-modal="true" data-test="ai-portal-citation-modal">
        <h2>{{ citationModal.title || '出处原文' }}</h2>
        <p v-if="citationModal.loading">正在按当前企业权限核验原文…</p>
        <p v-else-if="citationModal.error" data-test="ai-portal-citation-invalid">{{ citationModal.error }}</p>
        <div v-else class="ai-citation-body">{{ citationModal.body }}</div>
        <div class="ai-p-modal-actions">
          <button type="button" class="ai-p-btn ai-p-btn--primary" @click="citationModal = null">关闭</button>
        </div>
      </section>
    </div>
  </div>
</template>

<style scoped>
.portal-ai-page {
  min-height: 100vh;
  background: #f3f6fb;
  color: #17253d;
}
.portal-ai-container {
  width: 100%;
  max-width: 1280px;
  margin: 0 auto;
  padding: 0 20px;
}
.portal-ai-topbar {
  background: #08162f;
  color: #f5faff;
}
.portal-ai-topbar__inner {
  min-height: 64px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}
.portal-ai-brand {
  color: #f5faff;
  text-decoration: none;
  font-weight: 600;
  font-size: 18px;
  min-height: 44px;
  display: inline-flex;
  align-items: center;
}
.portal-ai-nav {
  display: flex;
  gap: 16px;
  flex-wrap: wrap;
}
.portal-ai-nav a {
  color: #d7e4f7;
  text-decoration: none;
  min-height: 44px;
  display: inline-flex;
  align-items: center;
  font-size: 14px;
}
.portal-ai-layout {
  max-width: 1280px;
  margin: 0 auto;
  padding: 20px;
  display: grid;
  grid-template-columns: 210px minmax(0, 1fr);
  gap: 20px;
  align-items: start;
}
.portal-ai-side {
  background: #fff;
  border: 1px solid #e1e8f4;
  border-radius: 12px;
  padding: 14px;
  display: grid;
  gap: 4px;
}
.portal-ai-side__title {
  margin: 0 0 8px;
  font-weight: 600;
  color: #52617a;
  font-size: 13px;
}
.portal-ai-side__link {
  min-height: 44px;
  display: flex;
  align-items: center;
  padding: 8px 10px;
  border-radius: 8px;
  color: #17253d;
  text-decoration: none;
  font-size: 14px;
}
.portal-ai-side__link--active {
  background: #eaf1ff;
  color: #164db1;
  font-weight: 600;
}
.portal-ai-main {
  display: grid;
  gap: 14px;
  padding-bottom: calc(40px + env(safe-area-inset-bottom, 0px));
}
.ai-p-card {
  background: #fff;
  border: 1px solid #e1e8f4;
  border-radius: 12px;
  padding: 18px 20px;
}
.ai-portal-head {
  display: flex;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  align-items: flex-start;
}
.ai-portal-head h1 {
  margin: 0 0 6px;
  font-size: 24px;
}
.ai-portal-head__badges {
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 6px;
}
.ai-p-fee {
  font-size: 12px;
  color: #116341;
}
.ai-p-policy {
  margin: 0;
  font-size: 12px;
  color: #52617a;
}
.ai-p-label {
  display: block;
  font-size: 13px;
  font-weight: 600;
  margin-bottom: 6px;
}
.ai-p-input,
.ai-p-textarea {
  width: 100%;
  box-sizing: border-box;
  border: 1px solid #c9d6ea;
  border-radius: 8px;
  padding: 10px 12px;
  font-size: 16px;
  line-height: 1.6;
  background: #fff;
  color: #17253d;
}
.ai-p-textarea {
  resize: vertical;
}
.ai-p-channel-row {
  display: flex;
  gap: 10px;
}
.ai-p-channel-row .ai-p-input {
  flex: 1;
}
.ai-p-btn {
  min-height: 44px;
  padding: 8px 16px;
  border-radius: 8px;
  border: 1px solid transparent;
  font-size: 14px;
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  text-decoration: none;
  white-space: nowrap;
}
.ai-p-btn:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
.ai-p-btn--primary {
  background: #164db1;
  color: #fff;
}
.ai-p-btn--outline {
  background: #fff;
  border-color: #164db1;
  color: #164db1;
}
.ai-p-btn--ghost {
  background: #f5f8fd;
  border-color: #d4deee;
  color: #164db1;
}
.ai-p-btn--sm {
  min-height: 36px;
  padding: 4px 12px;
  font-size: 13px;
}
.ai-p-muted {
  margin: 4px 0 0;
  font-size: 12px;
  color: #52617a;
  line-height: 1.6;
}
.ai-p-banner {
  margin: 0;
  padding: 12px 14px;
  border-radius: 10px;
  font-size: 14px;
  line-height: 1.6;
}
.ai-p-banner--info {
  background: #eaf1ff;
  border: 1px solid #b8ccf5;
  color: #164db1;
}
.ai-p-banner--success {
  background: #e2f7ed;
  border: 1px solid #a9e6c8;
  color: #116341;
}
.ai-switch-mask {
  background: #fff2d8;
  color: #824500;
  padding: 14px;
  border-radius: 10px;
  font-weight: 600;
}
.ai-state-pill {
  display: inline-flex;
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
.ai-p-chat-card {
  padding: 0;
  overflow: hidden;
}
.ai-p-toolbar {
  display: flex;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 10px;
  padding: 12px 16px;
  border-bottom: 1px solid #edf1f7;
}
.ai-p-toolbar__group,
.ai-p-inline-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}
.ai-stream-notice {
  padding: 10px 16px;
  background: #fff2d8;
  color: #824500;
  font-size: 13px;
  display: flex;
  justify-content: space-between;
  gap: 10px;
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
  max-height: 540px;
  min-height: 260px;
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
  padding: 18px;
}
.ai-welcome-text {
  margin: 0 0 10px;
  line-height: 1.7;
}
.ai-quick-grid {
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
  font-size: 12px;
  color: #52617a;
  margin-bottom: 6px;
  display: flex;
  gap: 8px;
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
  gap: 8px;
  align-items: center;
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
.ai-fb-form {
  width: 100%;
  display: grid;
  gap: 6px;
  justify-items: start;
}
.ai-rated-ok {
  font-size: 12px;
  color: #116341;
}
.ai-field-error {
  margin: 4px 0;
  font-size: 13px;
  color: #a32032;
}
.ai-ticket-created {
  border: 1px solid #a9e6c8;
  background: #e2f7ed;
  color: #116341;
  padding: 14px 16px;
  border-radius: 12px;
  display: grid;
  gap: 8px;
  font-size: 14px;
}
.ai-ticket-created p {
  margin: 0;
}
.ai-composer {
  border-top: 1px solid #edf1f7;
  padding: 14px 16px calc(14px + env(safe-area-inset-bottom, 0px));
  display: grid;
  gap: 8px;
}
.ai-p-composer-bar {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}
.ai-p-composer-btns {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}
.ai-p-counter {
  font-size: 12px;
  color: #52617a;
}
.ai-sending-hint {
  font-size: 13px;
  color: #164db1;
}
.ai-p-modal-mask {
  position: fixed;
  inset: 0;
  z-index: 60;
  background: rgba(8, 22, 47, 0.55);
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 16px;
}
.ai-p-modal {
  background: #fff;
  border-radius: 14px;
  padding: 22px;
  width: 100%;
  max-width: 560px;
  max-height: 90vh;
  overflow-y: auto;
  display: grid;
  gap: 10px;
}
.ai-p-modal--wide {
  max-width: 720px;
}
.ai-p-modal h2 {
  margin: 0;
  font-size: 20px;
}
.ai-p-modal-actions {
  display: flex;
  justify-content: flex-end;
  gap: 10px;
  margin-top: 6px;
}
.ai-p-consent {
  display: flex;
  gap: 8px;
  align-items: flex-start;
  font-size: 14px;
  line-height: 1.6;
  cursor: pointer;
  padding: 10px;
  border-radius: 8px;
  background: #f5f8fd;
}
.ai-p-consent input {
  width: 18px;
  height: 18px;
  margin-top: 3px;
  flex-shrink: 0;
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
.ai-citation-body {
  white-space: pre-wrap;
  line-height: 1.75;
  font-size: 14px;
}
.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip: rect(0, 0, 0, 0);
}
@media (max-width: 900px) {
  .portal-ai-layout {
    grid-template-columns: 1fr;
    padding: 12px;
  }
  .portal-ai-side {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .portal-ai-side__title {
    width: 100%;
  }
  .ai-quick-grid {
    grid-template-columns: 1fr;
  }
  .ai-bubble {
    max-width: 92%;
  }
  .ai-portal-head__badges {
    align-items: flex-start;
  }
}
</style>
