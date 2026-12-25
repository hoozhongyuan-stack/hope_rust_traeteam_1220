<script setup lang="ts">
// UI-05-03 工单进度与确认（客户门户：进度步骤、公开沟通记录、补充材料/催办、远程协助授权、费用确认、
// 方案确认/退回、自动关闭与 manual_confirm 说明、7 天重开、1～5 星评价每轮一次；412 双栏对照、428 刷新重取）
import { computed, reactive, ref } from 'vue'
import {
  PORTAL_RATING_DIMENSIONS,
  PORTAL_SLA_FACTS,
  formatPortalBeijing,
  isTicketUuid,
  normalizePortalTicketList,
  normalizePortalTicketView,
  nowPortalBeijingInput,
  portalAutoCloseText,
  portalHttpErrorView,
  portalTicketBadgeClass,
  portalTicketProgressSteps,
  portalTicketStatusLabel,
  validatePortalChargeConfirm,
  validatePortalFeedback,
  validatePortalMessage,
  validatePortalRating,
  validatePortalReopen,
  validatePortalRemote,
  PortalTicketHttpError,
  type PortalTicketErrorView,
  type PortalTicketListItem,
  type PortalTicketView,
} from '#shared/utils/ticket-portal'
import { usePortalTicketClient } from '../../../composables/usePortalTicketClient'

definePageMeta({ middleware: 'portal-guard' })
useHead({
  title: '工单进度与确认 · 客户中心',
  meta: [{ name: 'robots', content: 'noindex, nofollow' }],
})

const route = useRoute()
const ticketId = String(Array.isArray(route.params.id) ? route.params.id[0] : route.params.id || '')

const view = ref<PortalTicketView | null>(null)
const listItem = ref<PortalTicketListItem | null>(null)
const loading = ref(false)
const loadError = ref<PortalTicketErrorView | null>(null)
const hiddenScope = ref(false)
const submitting = ref(false)

interface ActionError extends PortalTicketErrorView {
  code: string
}

const actionError = ref<ActionError | null>(null)
const actionSuccess = ref('')
const localErrors = ref<string[]>([])

interface PortalConflictState {
  kind: '412' | '428'
  local: Record<string, string | number>
  latest: Record<string, string | number>
  retry: () => Promise<void>
}

const conflict = ref<PortalConflictState | null>(null)
const networkRetry = ref<{ text: string; retry: () => Promise<void> } | null>(null)

const messageForm = reactive({ kind: 'supplement', body: '', file_ids_text: '' })
const remoteForm = reactive({ employee_id: '', env_id: '', scope: '', starts_at: '', ends_at: '' })
const chargeForm = reactive({ charge_id: '', amount: '' })
const feedbackReason = ref('')
const reopenReason = ref('')
const ratingForm = reactive({ attitude: 5, speed: 5, outcome: 5, overall: 5, comment: '' })
const ratedDone = ref(false)
const ratedSummary = ref('')

const steps = computed(() => (view.value ? portalTicketProgressSteps(view.value.status) : []))
const canPostMessage = computed(() => Boolean(view.value && view.value.status !== 'closed' && view.value.status !== 'cancelled'))
const canFeedback = computed(() => Boolean(view.value && view.value.status === 'verify' && view.value.solution_id))

const { transport, initIdentityKey, resetCount } = usePortalTicketClient(async () => {
  // 切换客户或站点：清空全部详情与表单内存状态，重新按新身份加载
  view.value = null
  listItem.value = null
  messageForm.body = ''
  messageForm.file_ids_text = ''
  remoteForm.employee_id = ''
  remoteForm.env_id = ''
  remoteForm.scope = ''
  chargeForm.charge_id = ''
  chargeForm.amount = ''
  feedbackReason.value = ''
  reopenReason.value = ''
  ratingForm.comment = ''
  ratedDone.value = false
  conflict.value = null
  networkRetry.value = null
  actionError.value = null
  actionSuccess.value = ''
  await loadAll()
})

function latestSnapshot(v: PortalTicketView | null): Record<string, string | number> {
  if (!v) return { row_version: 0 }
  return {
    row_version: v.row_version,
    status: `${portalTicketStatusLabel(v.status)}（${v.status}）`,
    solution_id: v.solution_id || '—',
    messages_count: v.messages.length,
  }
}

async function loadView(): Promise<boolean> {
  if (!isTicketUuid(ticketId)) {
    hiddenScope.value = true
    view.value = null
    return false
  }
  const res = await transport.read<unknown>(`/api/portal/tickets/${encodeURIComponent(ticketId)}`)
  view.value = normalizePortalTicketView(res.data)
  return true
}

async function loadListMeta(): Promise<void> {
  listItem.value = null
  try {
    const res = await transport.read<{ items?: unknown[] }>('/api/portal/tickets?limit=100')
    const list = normalizePortalTicketList(res.data?.items)
    listItem.value = list.find((x) => x.id === ticketId) || null
  } catch {
    listItem.value = null
  }
}

async function loadAll() {
  loading.value = true
  loadError.value = null
  hiddenScope.value = false
  try {
    if (!isTicketUuid(ticketId)) {
      hiddenScope.value = true
      return
    }
    await loadView()
    await loadListMeta()
  } catch (err) {
    const v = portalHttpErrorView(err)
    if (v.kind === 'hidden' || v.kind === 'forbidden') {
      hiddenScope.value = true
      view.value = null
    } else {
      loadError.value = v
    }
  } finally {
    loading.value = false
  }
}

function clearActionFeedback() {
  actionError.value = null
  actionSuccess.value = ''
  localErrors.value = []
  conflict.value = null
  networkRetry.value = null
}

async function executeWrite(spec: {
  url: string
  body: unknown
  label: string
  successText: string
  explicitKey?: string
  onSuccess?: () => void
}): Promise<boolean> {
  if (submitting.value) return false
  const base = view.value
  if (!base) return false
  clearActionFeedback()
  submitting.value = true
  try {
    await transport.write<Record<string, unknown>>(spec.url, spec.body, base.row_version, spec.explicitKey)
    actionSuccess.value = spec.successText
    if (spec.onSuccess) spec.onSuccess()
    await loadView()
    await loadListMeta()
    return true
  } catch (err) {
    const viewErr = portalHttpErrorView(err)
    const code = err instanceof PortalTicketHttpError ? err.code : ''
    actionError.value = { ...viewErr, code }
    const localSnap = {
      row_version: base.row_version,
      status: `${portalTicketStatusLabel(base.status)}（${base.status}）`,
      本次操作: spec.label,
    }
    if (viewErr.kind === 'stale') {
      await loadView().catch(() => false)
      const latestSnap = latestSnapshot(view.value)
      conflict.value = {
        kind: '412',
        local: localSnap,
        latest: latestSnap,
        retry: async () => {
          conflict.value = null
          await executeWrite({ ...spec, explicitKey: undefined })
        },
      }
    } else if (viewErr.kind === 'version-required') {
      await loadView().catch(() => false)
      const latestSnap = latestSnapshot(view.value)
      conflict.value = {
        kind: '428',
        local: localSnap,
        latest: latestSnap,
        retry: async () => {
          conflict.value = null
          await executeWrite({ ...spec, explicitKey: undefined })
        },
      }
    } else if (viewErr.kind === 'network') {
      const key = err instanceof PortalTicketHttpError ? err.idempotencyKey : spec.explicitKey
      networkRetry.value = {
        text: `本次「${spec.label}」请求未确认是否已写入。使用原幂等键重试同一请求，服务端若已处理将直接返回首次结果，不会重复执行。`,
        retry: async () => {
          await executeWrite({ ...spec, explicitKey: key || undefined })
        },
      }
    } else if (code === '05_016_RATED') {
      ratedDone.value = true
      ratedSummary.value = '服务端确认本轮已完成评价，本次重复提交已被拦截。'
      await loadView().catch(() => false)
    } else if (code === '05_012_CHARGE_CHANGED') {
      await loadView().catch(() => false)
    }
    return false
  } finally {
    submitting.value = false
  }
}

async function submitMessage() {
  if (!view.value || !canPostMessage.value) return
  const v = validatePortalMessage(messageForm)
  localErrors.value = v.errors
  if (!v.ok) return
  const ok = await executeWrite({
    url: `/api/portal/tickets/${encodeURIComponent(ticketId)}/messages`,
    body: v.body,
    label: messageForm.kind === 'urge' ? '催办' : '补充材料',
    successText: messageForm.kind === 'urge' ? '已提交催办提醒，服务团队将尽快跟进。' : '补充材料已提交（若工单处于待补充状态，将自动恢复处理）。',
    onSuccess: () => {
      messageForm.body = ''
      messageForm.file_ids_text = ''
    },
  })
  void ok
}

async function submitRemote() {
  if (!view.value) return
  const v = validatePortalRemote(remoteForm)
  localErrors.value = v.errors
  if (!v.ok) return
  await executeWrite({
    url: `/api/portal/tickets/${encodeURIComponent(ticketId)}/remote-grants`,
    body: v.body,
    label: '远程协助授权',
    successText: '远程协助授权已确认。请注意授权时段，过期或撤销后工程师须停止操作。',
    onSuccess: () => {
      remoteForm.scope = ''
    },
  })
}

async function submitCharge() {
  if (!view.value) return
  const v = validatePortalChargeConfirm(chargeForm)
  localErrors.value = v.errors
  if (!v.ok) return
  await executeWrite({
    url: `/api/portal/tickets/${encodeURIComponent(ticketId)}/charge-confirmations`,
    body: v.body,
    label: '额外服务费确认',
    successText: '额外服务费报价已确认，将按合同与商务流程核清。',
    onSuccess: () => {
      chargeForm.charge_id = ''
      chargeForm.amount = ''
    },
  })
}

async function submitFeedback(resolved: boolean) {
  if (!view.value) return
  const v = validatePortalFeedback({ solution_id: view.value.solution_id || '', resolved, reason: feedbackReason.value })
  localErrors.value = v.errors
  if (!v.ok) return
  await executeWrite({
    url: `/api/portal/tickets/${encodeURIComponent(ticketId)}/feedback`,
    body: v.body,
    label: resolved ? '确认解决方案已解决' : '退回解决方案',
    successText: resolved ? '已确认问题解决，工单正式关闭。感谢您使用我们的服务，欢迎对本单进行评价。' : '已将您的反馈退回处理团队，工单继续处理。',
    onSuccess: () => {
      feedbackReason.value = ''
    },
  })
}

async function submitReopen() {
  if (!view.value) return
  const v = validatePortalReopen({ solution_id: view.value.solution_id || '', reason: reopenReason.value })
  localErrors.value = v.errors
  if (!v.ok) return
  await executeWrite({
    url: `/api/portal/tickets/${encodeURIComponent(ticketId)}/reopen`,
    body: v.body,
    label: '申请原问题重开',
    successText: '原问题重开申请已通过，工单已重新进入处理流程（继承原处理进度，不重复扣次）。',
    onSuccess: () => {
      reopenReason.value = ''
    },
  })
}

async function submitRating() {
  if (!view.value || ratedDone.value) return
  const v = validatePortalRating({ ...ratingForm, solution_id: view.value.solution_id || '' })
  localErrors.value = v.errors
  if (!v.ok) return
  await executeWrite({
    url: `/api/portal/tickets/${encodeURIComponent(ticketId)}/ratings`,
    body: v.body,
    label: '提交服务评价',
    successText: '',
    onSuccess: () => {
      ratedDone.value = true
      ratedSummary.value = `已提交评价：态度 ${ratingForm.attitude} 星、速度 ${ratingForm.speed} 星、效果 ${ratingForm.outcome} 星、综合 ${ratingForm.overall} 星。感谢您的反馈！`
    },
  })
}

function fillDefaultRemoteWindow() {
  remoteForm.starts_at = nowPortalBeijingInput(new Date(Date.now() + 10 * 60_000))
  remoteForm.ends_at = nowPortalBeijingInput(new Date(Date.now() + 60 * 60_000))
}

await initIdentityKey()
await loadAll()
</script>

<template>
  <main class="container portal-detail-page" data-test="portal-ticket-detail-page" data-ui-code="UI-05-03">
    <p class="crumb">
      <NuxtLink to="/portal">客户中心</NuxtLink> / <NuxtLink to="/portal/tickets">我的工单</NuxtLink> / 工单进度与确认
    </p>

    <div v-if="loading && !view" class="box-card center" data-test="portal-detail-loading">正在加载工单进度…</div>

    <div v-else-if="hiddenScope" class="box-card center scope-hidden" data-test="portal-detail-hidden">
      <h1>未找到可查看的工单</h1>
      <p>该工单不存在、未向您所在企业/站点开放，或不在您当前成员的披露范围内。为保护信息安全，不展示更多细节。</p>
      <NuxtLink to="/portal/tickets" class="btn btn-primary">返回我的工单</NuxtLink>
    </div>

    <div v-else-if="loadError" class="box-card center error-box" data-test="portal-detail-load-error">
      <h1>{{ loadError.title }}</h1>
      <p>{{ loadError.detail }}</p>
      <div class="action-row center-actions">
        <button type="button" class="btn btn-outline" data-test="portal-detail-retry" @click="loadAll">重新加载</button>
        <NuxtLink to="/portal/tickets" class="btn btn-outline">返回我的工单</NuxtLink>
      </div>
    </div>

    <template v-else-if="view">
      <div class="page-top">
        <div>
          <h1 data-test="portal-detail-ticket-no">{{ view.ticket_no }}</h1>
          <p v-if="listItem" class="subtitle" data-test="portal-detail-title">{{ listItem.title }}</p>
          <p class="meta-line">
            <span class="status-pill" :class="portalTicketBadgeClass(view.status)" data-test="portal-detail-status">{{ portalTicketStatusLabel(view.status) }}</span>
            <span>提交时间：{{ formatPortalBeijing(listItem?.submitted_at) }}</span>
            <span>最近有效响应：{{ formatPortalBeijing(view.feedback_at) }}</span>
            <span class="mono">当前版本 v{{ view.row_version }}</span>
          </p>
        </div>
        <div class="top-actions">
          <button type="button" class="btn btn-outline btn-sm" :disabled="loading" data-test="portal-detail-refresh" @click="loadAll">刷新进度</button>
          <NuxtLink to="/portal/tickets/new" class="btn btn-primary btn-sm" data-test="portal-detail-new-link">提交新工单</NuxtLink>
        </div>
      </div>

      <ol class="steps-bar" data-test="portal-progress-steps">
        <li v-for="(s, idx) in steps" :key="s.key" class="step-item" :class="[`is-${s.state}`]" :data-test="`portal-step-${idx}`">
          <span class="step-dot">{{ idx + 1 }}</span>
          <span class="step-label">{{ s.label }}</span>
        </li>
      </ol>

      <div v-if="resetCount > 0" class="info-banner" data-test="portal-detail-context-reset">
        已检测到企业或站点切换，页面本地内容已清空并按当前身份重新加载。
      </div>

      <div v-if="actionError && !conflict" class="error-box action-msg" role="alert" data-test="portal-action-error" :data-error-code="actionError.code" :data-error-kind="actionError.kind">
        <strong>{{ actionError.title }}</strong>
        <p data-test="portal-action-error-detail">{{ actionError.detail }}</p>
        <div v-if="actionError.kind === 'rated'" class="muted-line" data-test="portal-rating-duplicate">已按每轮次仅一次评价规则锁定本表。</div>
        <div v-if="actionError.code === '05_015_NEW_TICKET_REQUIRED'" class="action-row">
          <NuxtLink :to="`/portal/tickets/new`" class="btn btn-primary btn-sm" data-test="portal-new-instead">新建关联工单（引用 {{ view.ticket_no }}）</NuxtLink>
        </div>
      </div>

      <div v-if="localErrors.length" class="error-box action-msg" role="alert" data-test="portal-local-errors">
        <ul><li v-for="(e, i) in localErrors" :key="i">{{ e }}</li></ul>
      </div>

      <div v-if="actionSuccess" class="success-banner action-msg" role="status" data-test="portal-action-success">{{ actionSuccess }}</div>

      <div v-if="networkRetry" class="info-banner action-msg" data-test="portal-network-retry-box">
        <p>{{ networkRetry.text }}</p>
        <button type="button" class="btn btn-primary btn-sm" data-test="portal-network-retry-btn" @click="networkRetry.retry">用原幂等键重试本次请求</button>
      </div>

      <div
        v-if="conflict"
        class="box-card conflict-box"
        :data-test="conflict.kind === '412' ? 'portal-conflict-412' : 'portal-refresh-428'"
      >
        <h2>{{ conflict.kind === '412' ? '412 版本冲突：本地与服务端最新对照' : '428 版本重取：已刷新最新进度' }}</h2>
        <p v-if="conflict.kind === '412'">
          您打开页面后工单已有新进展。我们<strong>不会自动覆盖</strong>；请对照下方本地基准与服务端最新状态，确认后点击重提。
        </p>
        <p v-else>已重新读取服务端最新 row_version 与进度，请核对后重新提交。</p>
        <table class="compare-table" data-test="portal-conflict-table">
          <thead><tr><th>项目</th><th>本地操作基准</th><th>服务端最新值</th></tr></thead>
          <tbody>
            <tr>
              <td>row_version</td>
              <td data-test="portal-local-rv">{{ conflict.local.row_version }}</td>
              <td data-test="portal-latest-rv">{{ conflict.latest.row_version }}</td>
            </tr>
            <tr>
              <td>工单状态</td>
              <td>{{ conflict.local.status }}</td>
              <td data-test="portal-latest-status">{{ conflict.latest.status }}</td>
            </tr>
            <tr v-for="(val, key) in conflict.local" :key="key" v-show="key !== 'row_version' && key !== 'status'">
              <td>{{ key }}</td>
              <td>{{ val }}</td>
              <td>—</td>
            </tr>
          </tbody>
        </table>
        <div class="action-row">
          <button type="button" class="btn btn-primary" :disabled="submitting" data-test="portal-conflict-retry" @click="conflict.retry">
            已核对最新进度，按 v{{ conflict.latest.row_version }} 重新提交
          </button>
          <button type="button" class="btn btn-outline" data-test="portal-conflict-dismiss" @click="conflict = null">暂不提交</button>
        </div>
      </div>

      <div class="detail-grid">
        <div class="main-col">
          <section class="box-card" data-test="portal-messages-card">
            <div class="card-head">
              <h2>公开沟通记录（{{ view.messages.length }}）</h2>
              <span class="privacy-tag">仅显示对客公开内容</span>
            </div>
            <p class="privacy-note">内部备注、内部分派与内部处理记录不会在客户门户展示。</p>
            <div v-if="view.messages.length" class="msg-list" data-test="portal-message-list">
              <article v-for="(m, i) in view.messages" :key="i" class="msg-item" :data-test="`portal-msg-item-${i}`">
                <div class="msg-time">{{ formatPortalBeijing(m.sent_at) }}</div>
                <div class="msg-body">{{ m.body }}</div>
                <div v-if="m.file_ids.length" class="msg-files">关联附件 {{ m.file_ids.length }} 个</div>
              </article>
            </div>
            <p v-else class="muted-line" data-test="portal-messages-empty">暂未收到对客公开回复；自动回执与内部派单不作为正式响应。</p>
          </section>

          <section class="box-card" data-test="portal-message-form-card">
            <h2>补充材料 / 催办</h2>
            <template v-if="canPostMessage">
              <p v-if="view.status === 'input'" class="tip-line" data-test="portal-input-hint">工程师正在等待您补充资料：提交补充说明后工单将自动恢复处理。</p>
              <div class="radio-row" role="radiogroup" aria-label="沟通类型">
                <label><input v-model="messageForm.kind" type="radio" value="supplement" data-test="portal-kind-supplement" /> 补充材料</label>
                <label><input v-model="messageForm.kind" type="radio" value="urge" data-test="portal-kind-urge" /> 催办（频率受系统保护限制）</label>
              </div>
              <div class="field">
                <label for="pt-msg-body">留言内容 <span class="req">*</span></label>
                <textarea id="pt-msg-body" v-model="messageForm.body" rows="3" maxlength="8000" placeholder="补充排查信息或填写催办说明（请勿填写密码令牌）" data-test="portal-message-body" />
              </div>
              <div class="field">
                <label for="pt-msg-files">已核验附件 file_ids（可选）</label>
                <input id="pt-msg-files" v-model="messageForm.file_ids_text" type="text" placeholder="多个文件 UUID 用逗号分隔" data-test="portal-message-files" />
              </div>
              <button type="button" class="btn btn-primary" :disabled="submitting" data-test="portal-message-submit" @click="submitMessage">
                {{ messageForm.kind === 'urge' ? '提交催办' : '提交补充材料' }}
              </button>
            </template>
            <p v-else class="muted-line" data-test="portal-msg-closed-note">工单已关闭或取消，不再接受补充或催办；如问题重现请在有效期内申请重开或新建工单。</p>
          </section>

          <section class="box-card" data-test="portal-solution-card">
            <h2>解决方案与客户确认</h2>
            <div v-if="view.solution_id && view.solution" class="solution-box" data-test="portal-solution-box">
              <h3>工程师提交的解决方案</h3>
              <p class="solution-text" data-test="portal-solution-text">{{ view.solution }}</p>
            </div>
            <p v-else class="muted-line" data-test="portal-solution-pending">工程师尚未提交正式解决方案，请您关注处理进度。</p>

            <p class="policy-line" data-test="portal-autoclose-text">{{ portalAutoCloseText() }}</p>
            <p class="policy-line muted-line">
              服务日历：默认工作日 {{ PORTAL_SLA_FACTS.workWindow }}（合同日历优先），提前 {{ PORTAL_SLA_FACTS.remindWorkdaysBefore }} 个工作日提醒（适用自动关闭场景）。
            </p>

            <div v-if="canFeedback" class="feedback-zone" data-test="portal-feedback-zone">
              <div class="field">
                <label for="pt-feedback-reason">反馈说明（选择「退回继续处理」时必填）</label>
                <textarea id="pt-feedback-reason" v-model="feedbackReason" rows="2" maxlength="500" placeholder="若问题未解决，请说明现象；确认已解决可留空" data-test="portal-feedback-reason" />
              </div>
              <div class="action-row">
                <button type="button" class="btn btn-primary" :disabled="submitting || !view.solution_id" data-test="portal-feedback-confirm" @click="submitFeedback(true)">确认已解决，关闭工单</button>
                <button type="button" class="btn btn-outline" :disabled="submitting || !view.solution_id" data-test="portal-feedback-return" @click="submitFeedback(false)">尚未解决，退回继续处理</button>
              </div>
            </div>

            <div v-if="view.status === 'closed'" class="closed-extra">
              <h3>重开与满意度评价</h3>
              <div class="reopen-zone" data-test="portal-reopen-zone">
                <p class="muted-line">关闭后 {{ PORTAL_SLA_FACTS.reopenNaturalDays }} 个自然日内同问题可原单重开（不重复扣次）；超期请新建工单。</p>
                <div class="field">
                  <label for="pt-reopen-reason">重开原因说明</label>
                  <textarea id="pt-reopen-reason" v-model="reopenReason" rows="2" maxlength="500" placeholder="说明原问题重现的现象与影响" data-test="portal-reopen-reason" />
                </div>
                <button type="button" class="btn btn-outline" :disabled="submitting || !view.solution_id" data-test="portal-reopen-submit" @click="submitReopen">申请原问题重开</button>
              </div>

              <div class="rating-zone" data-test="portal-rating-zone">
                <h3>服务评价（每轮次一次）</h3>
                <div v-if="ratedDone" class="success-banner" data-test="portal-rating-done">{{ ratedSummary }}</div>
                <template v-else>
                  <div class="rating-grid">
                    <div v-for="d in PORTAL_RATING_DIMENSIONS" :key="d.key" class="field">
                      <label :for="`pt-rate-${d.key}`">{{ d.label }}</label>
                      <select :id="`pt-rate-${d.key}`" v-model.number="ratingForm[d.key]" :data-test="`portal-rate-${d.key}`">
                        <option :value="5">5 星（非常满意）</option>
                        <option :value="4">4 星（满意）</option>
                        <option :value="3">3 星（一般）</option>
                        <option :value="2">2 星（不满意）</option>
                        <option :value="1">1 星（很不满意）</option>
                      </select>
                    </div>
                  </div>
                  <div class="field">
                    <label for="pt-rate-comment">评价留言（可选）</label>
                    <textarea id="pt-rate-comment" v-model="ratingForm.comment" rows="2" maxlength="1000" placeholder="留下您的服务建议或评价" data-test="portal-rate-comment" />
                  </div>
                  <button type="button" class="btn btn-primary" :disabled="submitting || !view.solution_id" data-test="portal-rating-submit" @click="submitRating">提交服务评价</button>
                </template>
              </div>
            </div>
          </section>
        </div>

        <aside class="side-col">
          <details class="box-card side-details" open data-test="portal-remote-card">
            <summary><strong>远程协助授权</strong></summary>
            <p class="muted-line">指定被授权工程师、目标环境与操作范围；时段过期即失效，请按工程师指引填写编号。</p>
            <div class="field">
              <label for="pt-remote-emp">被授权工程师 employee_id <span class="req">*</span></label>
              <input id="pt-remote-emp" v-model="remoteForm.employee_id" type="text" placeholder="工程师 UUID（可向客服核对）" data-test="portal-remote-emp" />
            </div>
            <div class="field">
              <label for="pt-remote-env">目标环境 env_id <span class="req">*</span></label>
              <input id="pt-remote-env" v-model="remoteForm.env_id" type="text" placeholder="环境编号 UUID" data-test="portal-remote-env" />
            </div>
            <div class="field">
              <label for="pt-remote-scope">允许的操作范围 scope（每行一项）<span class="req">*</span></label>
              <textarea id="pt-remote-scope" v-model="remoteForm.scope" rows="3" placeholder="例如：&#10;查看应用日志（只读）&#10;重启应用服务" data-test="portal-remote-scope" />
            </div>
            <div class="field">
              <label for="pt-remote-start">开始时间（北京时间）<span class="req">*</span></label>
              <input id="pt-remote-start" v-model="remoteForm.starts_at" type="datetime-local" data-test="portal-remote-start" />
            </div>
            <div class="field">
              <label for="pt-remote-end">结束时间（北京时间）<span class="req">*</span></label>
              <input id="pt-remote-end" v-model="remoteForm.ends_at" type="datetime-local" data-test="portal-remote-end" />
            </div>
            <div class="action-row">
              <button type="button" class="btn btn-primary btn-sm" :disabled="submitting" data-test="portal-remote-submit" @click="submitRemote">确认授权范围</button>
              <button type="button" class="btn btn-outline btn-sm" data-test="portal-remote-default-time" @click="fillDefaultRemoteWindow">填入未来 1 小时时段</button>
            </div>
          </details>

          <details class="box-card side-details" open data-test="portal-charge-card">
            <summary><strong>额外费用确认</strong></summary>
            <p class="muted-line">仅确认客服已向您报价的额外服务；确认金额与报价版本必须一致，如有变化将提示核对最新报价。</p>
            <div class="field">
              <label for="pt-charge-id">收费确认单编号 charge_id <span class="req">*</span></label>
              <input id="pt-charge-id" v-model="chargeForm.charge_id" type="text" placeholder="以客服报价通知中的编号为准（UUID）" data-test="portal-charge-id" />
            </div>
            <div class="field">
              <label for="pt-charge-amount">确认金额（元）<span class="req">*</span></label>
              <input id="pt-charge-amount" v-model="chargeForm.amount" type="text" placeholder="例如 800.00" data-test="portal-charge-amount" />
            </div>
            <button type="button" class="btn btn-primary btn-sm" :disabled="submitting" data-test="portal-charge-submit" @click="submitCharge">确认该项费用</button>
          </details>
        </aside>
      </div>
    </template>
  </main>
</template>

<style scoped>
.portal-detail-page {
  padding-top: 24px;
  padding-bottom: 48px;
}
.crumb {
  font-size: 13px;
  color: #5b6b7f;
  margin-bottom: 12px;
}
.crumb a {
  color: #1d64d8;
  text-decoration: none;
}
.page-top {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  flex-wrap: wrap;
  gap: 14px;
  margin-bottom: 18px;
}
h1 {
  font-size: 26px;
  margin: 0 0 6px;
}
.subtitle {
  font-size: 16px;
  margin: 0 0 8px;
  color: #2d3b4e;
}
.meta-line {
  display: flex;
  gap: 14px;
  flex-wrap: wrap;
  align-items: center;
  font-size: 13px;
  color: #5b6b7f;
  margin: 0;
}
.top-actions,
.action-row {
  display: flex;
  gap: 10px;
  flex-wrap: wrap;
}
.top-actions a,
.action-row a,
.scope-hidden a {
  text-decoration: none;
}
.steps-bar {
  list-style: none;
  padding: 16px 20px;
  margin: 0 0 18px;
  display: flex;
  justify-content: space-between;
  background: #fff;
  border: 1px solid #e3e8ef;
  border-radius: 12px;
  flex-wrap: wrap;
  gap: 12px;
}
.step-item {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 14px;
  color: #7b8898;
}
.step-dot {
  width: 26px;
  height: 26px;
  border-radius: 50%;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  background: #edf0f5;
  font-size: 13px;
  font-weight: 600;
}
.step-item.is-done {
  color: #237a45;
}
.step-item.is-done .step-dot {
  background: #dcf5e5;
  color: #237a45;
}
.step-item.is-current {
  color: #1d64d8;
  font-weight: 700;
}
.step-item.is-current .step-dot {
  background: #1d64d8;
  color: #fff;
}
.step-item.is-cancelled {
  color: #b03232;
  font-weight: 700;
}
.step-item.is-cancelled .step-dot {
  background: #fde2e2;
  color: #b03232;
}
.box-card {
  background: #fff;
  border: 1px solid #e3e8ef;
  border-radius: 12px;
  padding: 20px;
}
.box-card h2 {
  font-size: 17px;
  margin: 0 0 12px;
}
.box-card h3 {
  font-size: 15px;
  margin: 0 0 8px;
}
.center {
  text-align: center;
  padding: 36px 20px;
  line-height: 1.7;
}
.scope-hidden {
  border-color: #ffe0b2;
  background: #fffcf7;
}
.center-actions {
  justify-content: center;
}
.detail-grid {
  display: grid;
  grid-template-columns: minmax(0, 2fr) minmax(290px, 1fr);
  gap: 18px;
  align-items: start;
}
.main-col,
.side-col {
  display: flex;
  flex-direction: column;
  gap: 16px;
}
.card-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}
.card-head h2 {
  margin-bottom: 0;
}
.privacy-tag {
  font-size: 12px;
  background: #eef6ff;
  color: #1d64d8;
  padding: 3px 8px;
  border-radius: 999px;
}
.privacy-note {
  font-size: 12px;
  color: #6b7a90;
  margin: 10px 0 14px;
}
.msg-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.msg-item {
  border: 1px solid #e8edf5;
  background: #f8fbff;
  border-radius: 8px;
  padding: 10px 12px;
}
.msg-time {
  font-size: 12px;
  color: #6b7a90;
  margin-bottom: 4px;
}
.msg-body {
  font-size: 14px;
  line-height: 1.7;
  white-space: pre-wrap;
  word-break: break-word;
}
.msg-files {
  font-size: 12px;
  color: #1d64d8;
  margin-top: 4px;
}
.radio-row {
  display: flex;
  gap: 20px;
  font-size: 14px;
  margin-bottom: 12px;
  flex-wrap: wrap;
}
.field {
  margin-bottom: 12px;
}
.field label {
  display: block;
  font-size: 13px;
  font-weight: 600;
  margin-bottom: 5px;
}
.req {
  color: #d33;
}
.field input,
.field textarea,
.field select {
  width: 100%;
  box-sizing: border-box;
  padding: 8px 10px;
  border: 1px solid #cfd8e3;
  border-radius: 6px;
  font: inherit;
  font-size: 14px;
}
.tip-line {
  background: #fff8eb;
  border: 1px solid #f5dfa8;
  color: #7a5b12;
  font-size: 13px;
  padding: 8px 10px;
  border-radius: 6px;
}
.policy-line {
  font-size: 13px;
  color: #3f4f63;
  line-height: 1.7;
  margin: 10px 0 0;
}
.solution-box {
  background: #f4fbf6;
  border: 1px solid #cfead7;
  border-radius: 8px;
  padding: 12px 14px;
}
.solution-text {
  white-space: pre-wrap;
  line-height: 1.7;
  margin: 0;
  font-size: 14px;
}
.feedback-zone {
  margin-top: 16px;
  border-top: 1px dashed #d8e0ea;
  padding-top: 14px;
}
.closed-extra {
  margin-top: 16px;
  border-top: 1px dashed #d8e0ea;
  padding-top: 14px;
}
.reopen-zone {
  padding: 10px 12px;
  border-radius: 8px;
  background: #fafbfd;
  margin-bottom: 14px;
}
.rating-zone {
  padding: 10px 12px;
  border-radius: 8px;
  background: #f8fbff;
}
.rating-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}
.side-details summary {
  cursor: pointer;
  font-size: 15px;
  padding: 2px 0;
  margin-bottom: 8px;
}
.muted-line {
  font-size: 12px;
  color: #6b7a90;
  line-height: 1.6;
}
.action-msg {
  margin-bottom: 14px;
}
.error-box {
  background: #fff5f5;
  border: 1px solid #ffd1d1;
  color: #a13232;
  border-radius: 10px;
  padding: 14px 16px;
  font-size: 14px;
  line-height: 1.6;
}
.error-box ul {
  margin: 0;
  padding-left: 20px;
}
.success-banner {
  background: #f1fbf4;
  border: 1px solid #bce8ca;
  color: #21693d;
  border-radius: 10px;
  padding: 12px 14px;
  font-size: 14px;
  line-height: 1.6;
}
.info-banner {
  background: #eef6ff;
  border: 1px solid #c9dfff;
  color: #1d4f9e;
  border-radius: 10px;
  padding: 12px 14px;
  margin-bottom: 14px;
  font-size: 13px;
}
.conflict-box {
  margin-bottom: 16px;
  border-color: #f0c36d;
  background: #fffdf6;
}
.compare-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 13px;
  margin: 10px 0 14px;
}
.compare-table th,
.compare-table td {
  border: 1px solid #eadfc8;
  padding: 8px 10px;
  text-align: left;
}
@media (max-width: 960px) {
  .detail-grid {
    grid-template-columns: 1fr;
  }
}
@media (max-width: 560px) {
  .rating-grid {
    grid-template-columns: 1fr;
  }
}
</style>
