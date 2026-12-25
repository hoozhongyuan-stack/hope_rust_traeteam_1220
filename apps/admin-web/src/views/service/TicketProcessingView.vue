<script setup lang="ts">
// UI-05-07 工单处理与解决：对客公开回复与内部备注分栏（发送前确认可见性）、工时登记（等待不计/重叠校验）、
// A03 索取信息、远程授权与附件只读视图、解决方案提交（根因/方案/验证、close_due 与自动关闭资格如实说明）
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute } from 'vue-router'
import type { Row } from '@/lib/b2Types'
import PageHeader from '@/components/PageHeader.vue'
import TicketFeedback from '@/components/ticket/TicketFeedback.vue'
import TicketActionBar from '@/components/ticket/TicketActionBar.vue'
import { createTicketContext, provideTicketContext } from '@/composables/ticketContext'
import { useTicketLookups } from '@/composables/ticketLookups'
import { listSvc, getSvc, getSvcDetails, staffMessage, submitWorklog, submitSolution } from '@/lib/apiTicket'
import {
  formatBeijing,
  nowBeijingLocalInput,
  validateStaffMessageInput,
  validateWorklogInput,
  validateSolutionInput,
  autoCloseAssessment,
  ticketStatusLabel,
} from '@/lib/ticketLogic'
import { CLOSE_TYPE_LABELS } from '@/lib/ticketCatalog'

const ctx = provideTicketContext(createTicketContext())
const lookups = useTicketLookups()
const route = useRoute()

const statusTab = ref<'working' | 'input' | 'verify' | 'all'>('working')
const ticketList = ref<Row[]>([])
const listLoading = ref(false)
const selectedId = ref('')
const ticket = ref<Row | null>(null)
const detailLoading = ref(false)
const detailError = ref('')

const messages = ref<Row[]>([])
const messagesLoading = ref(false)
const messageForm = reactive({ visibility: 'internal', body: '', file_ids_text: '' })
const messageErrors = ref<string[]>([])
const messageResult = ref<Row | null>(null)

const worklogs = ref<Row[]>([])
const worklogForm = reactive<{ starts_at: string; ends_at: string; content: string }>({ starts_at: '', ends_at: '', content: '' })
const worklogErrors = ref<string[]>([])
const worklogResult = ref('')

const remotes = ref<Row[]>([])
const attachments = ref<Row[]>([])
const solutions = ref<Row[]>([])
const scopeRows = ref<Row[]>([])
const categoryDetail = ref<Row | null>(null)

const solutionForm = reactive({ cause: '', solution: '', verification: '', proof_id: '', release_id: '' })
const solutionErrors = ref<string[]>([])
const lastSolutionResult = ref<Row | null>(null)

const publicMessages = computed(() => messages.value.filter((m) => m.visibility === 'public'))
const internalMessages = computed(() => messages.value.filter((m) => m.visibility === 'internal'))

const latestScopeResult = computed(() => {
  const sorted = [...scopeRows.value].sort((a, b) => Number(b.revision || 0) - Number(a.revision || 0))
  return sorted.length ? String(sorted[0].result || '') : ''
})

const closeAssessment = computed(() =>
  autoCloseAssessment({
    priority: String(ticket.value?.priority || ''),
    complaint: Boolean(categoryDetail.value?.complaint),
    scopeResult: latestScopeResult.value,
    openCharge: false,
  }),
)

async function loadTickets() {
  if (!ctx.canRead('API-05-045') && !ctx.canRead('API-05-064')) return
  listLoading.value = true
  try {
    if (ctx.canRead('API-05-045')) {
      const filters: Record<string, unknown> = { limit: 30 }
      if (statusTab.value !== 'all') filters.status = statusTab.value
      ticketList.value = (await listSvc('svc-ticket', filters)).items
    }
  } finally {
    listLoading.value = false
  }
}

async function loadMessages(tid: string) {
  messages.value = []
  if (!tid || !ctx.canRead('API-05-049')) return
  messagesLoading.value = true
  try {
    const page = await listSvc('svc-message', { ticket_id: tid, limit: 30 })
    const merged = ctx.canRead('API-05-068')
      ? (await getSvcDetails('svc-message', page.items.map((r) => String(r.id)), 6)).byId
      : {}
    messages.value = page.items
      .map((r) => ({ ...r, ...(merged[String(r.id)] || {}) }))
      .sort((a, b) => Number(a.seq || 0) - Number(b.seq || 0))
  } finally {
    messagesLoading.value = false
  }
}

async function loadSubResources(tid: string) {
  worklogs.value = []
  remotes.value = []
  attachments.value = []
  solutions.value = []
  scopeRows.value = []
  if (ctx.canRead('API-05-055')) {
    try {
      const p = await listSvc('svc-worklog', { ticket_id: tid, limit: 20 })
      let byId: Record<string, Row> = {}
      if (ctx.canRead('API-05-074')) { byId = (await getSvcDetails('svc-worklog', p.items.map((r) => String(r.id)), 4)).byId }
      worklogs.value = p.items.map((r) => ({ ...r, ...(byId[String(r.id)] || {}) }))
    } catch {
      worklogs.value = []
    }
  }
  if (ctx.canRead('API-05-056')) {
    try {
      const p = await listSvc('svc-remote', { ticket_id: tid, limit: 20 })
      let byId: Record<string, Row> = {}
      if (ctx.canRead('API-05-075')) { byId = (await getSvcDetails('svc-remote', p.items.map((r) => String(r.id)), 4)).byId }
      remotes.value = p.items.map((r) => ({ ...r, ...(byId[String(r.id)] || {}) }))
    } catch {
      remotes.value = []
    }
  }
  if (ctx.canRead('API-05-050')) {
    try {
      const p = await listSvc('svc-attachment', { ticket_id: tid, limit: 20 })
      let byId: Record<string, Row> = {}
      if (ctx.canRead('API-05-069')) { byId = (await getSvcDetails('svc-attachment', p.items.map((r) => String(r.id)), 4)).byId }
      attachments.value = p.items.map((r) => ({ ...r, ...(byId[String(r.id)] || {}) }))
    } catch {
      attachments.value = []
    }
  }
  if (ctx.canRead('API-05-058')) {
    try {
      const p = await listSvc('svc-solution', { ticket_id: tid, limit: 20 })
      let byId: Record<string, Row> = {}
      if (ctx.canRead('API-05-077')) { byId = (await getSvcDetails('svc-solution', p.items.map((r) => String(r.id)), 4)).byId }
      solutions.value = p.items.map((r) => ({ ...r, ...(byId[String(r.id)] || {}) }))
    } catch {
      solutions.value = []
    }
  }
  if (ctx.canRead('API-05-046')) {
    try {
      scopeRows.value = (await listSvc('svc-scope', { ticket_id: tid, limit: 10 })).items
    } catch {
      scopeRows.value = []
    }
  }
}

async function pickTicket(row: Row) {
  // 同一工单刷新（如提交回复/方案后）须保留刚写入的结果横幅；仅切换工单时清空旧结果
  const switchingTicket = String(row.id) !== String(selectedId.value)
  selectedId.value = String(row.id)
  detailLoading.value = true
  detailError.value = ''
  ctx.clearFeedback()
  if (switchingTicket) {
    messageResult.value = null
    lastSolutionResult.value = null
  }
  try {
    ticket.value = ctx.canRead('API-05-064') ? await getSvc('svc-ticket', selectedId.value) : { ...row }
    categoryDetail.value = null
    if (ticket.value.category_id && ctx.canRead('API-05-062')) {
      try {
        categoryDetail.value = await getSvc('svc-category', String(ticket.value.category_id))
      } catch {
        categoryDetail.value = null
      }
    }
  } catch (err) {
    detailError.value = err instanceof Error ? err.message : '工单不可见或无权读取详情'
    ticket.value = { ...row }
  } finally {
    detailLoading.value = false
  }
  await Promise.all([loadMessages(selectedId.value), loadSubResources(selectedId.value)])
}

async function refreshCurrent() {
  await loadTickets()
  if (selectedId.value && ticket.value) await pickTicket(ticket.value)
}

async function submitMessage() {
  if (!ticket.value) return
  const v = validateStaffMessageInput(messageForm)
  messageErrors.value = v.errors
  if (!v.ok) return
  await ctx.runWrite({
    ruleId: 'ticket.staffMessage',
    label: v.body.visibility === 'public' ? '对客公开回复' : '内部备注',
    row: ticket.value,
    localCompare: { status: ticket.value.status },
    labels: { status: '工单状态' },
    refetch: async () => {
      const fresh = await getSvc('svc-ticket', selectedId.value)
      ticket.value = fresh
      return fresh
    },
    send: (version) => staffMessage(selectedId.value, v.body, version),
    onSuccess: async (r) => {
      messageResult.value = r
      messageForm.body = ''
      messageForm.file_ids_text = ''
      await refreshCurrent()
    },
  })
}

async function submitWork() {
  if (!ticket.value) return
  const v = validateWorklogInput(worklogForm)
  worklogErrors.value = v.errors
  if (!v.ok) return
  await ctx.runWrite({
    ruleId: 'ticket.worklog',
    label: '登记服务工时',
    row: ticket.value,
    localCompare: { status: ticket.value.status },
    refetch: async () => {
      const fresh = await getSvc('svc-ticket', selectedId.value)
      ticket.value = fresh
      return fresh
    },
    send: (version) => submitWorklog(selectedId.value, v.body, version),
    onSuccess: async () => {
      worklogForm.content = ''
      worklogResult.value = `工时已于 ${formatBeijing(new Date())} 登记成功（与既有区间重叠会被服务端 422 拒绝）。`
      // 服务端登记工时会递增 svc_ticket.row_version，须同步刷新 ticket 版本避免后续写误报 412
      await refreshCurrent()
    },
  })
}

async function submitSol() {
  if (!ticket.value) return
  const v = validateSolutionInput(solutionForm)
  solutionErrors.value = v.errors
  if (!v.ok) return
  await ctx.runWrite({
    ruleId: 'ticket.solution',
    label: '提交解决方案',
    row: ticket.value,
    localCompare: { status: ticket.value.status },
    labels: { status: '工单状态' },
    refetch: async () => {
      const fresh = await getSvc('svc-ticket', selectedId.value)
      ticket.value = fresh
      return fresh
    },
    send: (version) => submitSolution(selectedId.value, v.body, version),
    onSuccess: async (r) => {
      lastSolutionResult.value = r
      await refreshCurrent()
    },
  })
}

function remoteExpired(row: Row): boolean {
  if (row.revoked_at) return true
  if (!row.ends_at) return false
  return new Date(String(row.ends_at)).getTime() <= Date.now()
}

onMounted(async () => {
  void lookups.loadAll()
  worklogForm.starts_at = nowBeijingLocalInput(new Date(Date.now() - 30 * 60_000))
  worklogForm.ends_at = nowBeijingLocalInput(new Date(Date.now() - 10 * 60_000))
  await loadTickets()
  const initialId = String(route.query.ticketId || '')
  if (initialId) {
    await pickTicket({ id: initialId })
  } else if (ticketList.value.length) {
    await pickTicket(ticketList.value[0])
  }
})
</script>

<template>
  <div class="page-wrap" data-test="ticket-processing-page" data-ui-code="UI-05-07">
    <PageHeader
      title="工单处理与解决"
      ui-code="UI-05-07"
      description="对话与内部备注分栏（发送前确认可见性，内部备注绝不对客泄露）；工时、远程授权、解决方案与自动关闭规则"
      extra-meta="API-05-008/010/013/032/045/049/050/055/056/058"
    />

    <TicketFeedback />

    <el-row :gutter="12">
      <el-col :xs="24" :lg="5">
        <el-card shadow="never" v-loading="listLoading">
          <template #header><strong>处理队列</strong></template>
          <el-radio-group v-model="statusTab" style="margin-bottom: 10px; display: flex; flex-wrap: wrap" data-test="proc-status-tabs" @change="loadTickets">
            <el-radio-button value="working">处理中</el-radio-button>
            <el-radio-button value="input">待补充</el-radio-button>
            <el-radio-button value="verify">待确认</el-radio-button>
            <el-radio-button value="all">全部</el-radio-button>
          </el-radio-group>
          <div style="display: flex; flex-direction: column; gap: 6px" data-test="proc-ticket-list">
            <div
              v-for="t in ticketList"
              :key="String(t.id)"
              class="queue-item"
              :class="{ active: selectedId === String(t.id) }"
              :data-test="`proc-item-${t.ticket_no}`"
              @click="pickTicket(t)"
            >
              <div class="mono" style="font-size: 12px">{{ t.ticket_no }}</div>
              <div style="font-weight: 600; font-size: 13px">{{ t.title }}</div>
              <div style="font-size: 12px" class="muted">{{ ticketStatusLabel(String(t.status)) }} · {{ t.priority }}</div>
            </div>
            <p v-if="!ticketList.length" class="muted" data-test="proc-list-empty">队列中暂无工单，可切换「全部」或输入工单号查询。</p>
          </div>
        </el-card>
      </el-col>

      <el-col :xs="24" :lg="12">
        <el-card v-if="ticket" shadow="never" v-loading="detailLoading" style="margin-bottom: 12px" data-test="proc-ticket-card">
          <template #header>
            <div style="display: flex; justify-content: space-between; flex-wrap: wrap; gap: 8px">
              <strong>{{ ticket.ticket_no }} · {{ ticket.title }}</strong>
              <el-tag size="small">{{ ticketStatusLabel(String(ticket.status)) }}</el-tag>
            </div>
          </template>
          <div v-if="detailError" class="muted" style="margin-bottom: 8px; font-size: 12px">{{ detailError }}</div>
          <div style="font-size: 12px" class="muted" data-test="proc-ticket-meta">
            优先级 {{ ticket.priority || '—' }} ｜ 分类 {{ lookups.categoryLabel(ticket.category_id) }} ｜ 主办 {{ lookups.employeeLabel(ticket.owner_id) }} ｜ 提交 {{ formatBeijing(ticket.submitted_at) }} ｜ v{{ ticket.row_version }}
          </div>
          <div style="margin-top: 10px">
            <TicketActionBar :ticket="ticket" @done="refreshCurrent" />
          </div>
          <div class="muted" style="font-size: 12px; margin-top: 6px">
            A03 索取信息须为主办且合同允许暂停解决钟（否则服务端 409 05_032_GUARD 如实拒绝）；客户补充材料后自动恢复处理。
          </div>
        </el-card>

        <el-row v-if="ticket" :gutter="10" style="margin-bottom: 12px">
          <el-col :xs="24" :md="12">
            <el-card shadow="never" v-loading="messagesLoading" data-test="proc-public-stream">
              <template #header><strong>对客公开对话（{{ publicMessages.length }}）</strong></template>
              <div v-if="publicMessages.length">
                <div v-for="m in publicMessages" :key="String(m.id)" class="msg-bubble public-msg" :data-test="`proc-msg-${m.id}`">
                  <div style="font-size: 12px" class="muted">
                    #{{ m.seq || '—' }} · {{ formatBeijing(m.sent_at || m.updated_at) }}
                    <el-tag v-if="m.valid_reply" size="small" type="success" style="margin-left: 6px">有效响应</el-tag>
                  </div>
                  <div style="margin-top: 4px; white-space: pre-wrap" class="msg-body">{{ m.body || '（无正文或字段受限）' }}</div>
                </div>
              </div>
              <p v-else class="muted" data-test="proc-public-empty">暂无可公开消息；自动回执与内部派单不计首响。</p>
            </el-card>
          </el-col>
          <el-col :xs="24" :md="12">
            <el-card shadow="never" v-loading="messagesLoading" data-test="proc-internal-stream">
              <template #header><strong>内部备注（仅内部可见 · {{ internalMessages.length }}）</strong></template>
              <div v-if="internalMessages.length">
                <div v-for="m in internalMessages" :key="String(m.id)" class="msg-bubble internal-msg" :data-test="`proc-internal-msg-${m.id}`">
                  <div style="font-size: 12px" class="muted">内部 #{{ m.seq || '—' }} · {{ formatBeijing(m.sent_at || m.updated_at) }}</div>
                  <div style="margin-top: 4px; white-space: pre-wrap" class="msg-body">{{ m.body || '（无正文或字段受限）' }}</div>
                </div>
              </div>
              <p v-else class="muted" data-test="proc-internal-empty">暂无内部备注。</p>
            </el-card>
          </el-col>
        </el-row>

        <el-card v-if="ticket" shadow="never" style="margin-bottom: 12px" data-test="proc-reply-card">
          <template #header><strong>登记服务回复（API-05-008）</strong></template>
          <el-form label-position="top">
            <el-form-item label="可见性开关 visibility（发送前请确认对客范围）" required>
              <el-radio-group v-model="messageForm.visibility" data-test="reply-visibility">
                <el-radio value="internal">内部备注（internal，仅内部可见，绝不对客披露）</el-radio>
                <el-radio value="public">对客公开回复（public，客户门户可见；有效说明可停止首响钟）</el-radio>
              </el-radio-group>
            </el-form-item>
            <el-alert
              v-if="messageForm.visibility === 'public'"
              type="warning"
              :closable="false"
              show-icon
              title="即将向客户公开：请勿写入内部成本、人员评价、其他客户信息或未确认承诺。"
              style="margin-bottom: 10px"
              data-test="reply-public-warning"
            />
            <el-form-item label="回复正文 body" required>
              <el-input v-model="messageForm.body" type="textarea" :rows="3" maxlength="8000" show-word-limit data-test="reply-body" />
            </el-form-item>
            <el-form-item label="附件 file_ids（可选，多个 UUID 用逗号分隔，须已核验）">
              <el-input v-model="messageForm.file_ids_text" placeholder="留空表示不带附件" data-test="reply-files" />
            </el-form-item>
          </el-form>
          <el-alert v-if="messageErrors.length" type="error" :closable="false" style="margin-bottom: 10px" data-test="reply-local-errors">
            <div v-for="(e, i) in messageErrors" :key="i">· {{ e }}</div>
          </el-alert>
          <el-button type="primary" :loading="ctx.busy.value" :disabled="!ctx.canDo('ticket.staffMessage')" data-test="reply-submit-btn" @click="submitMessage">
            {{ messageForm.visibility === 'public' ? '发送对客公开回复' : '保存内部备注' }}
          </el-button>
          <div v-if="!ctx.canDo('ticket.staffMessage')" class="muted" style="font-size: 12px; margin-top: 6px">{{ ctx.decisionOf('ticket.staffMessage').reason }}</div>
          <el-alert v-if="messageResult" type="success" :closable="false" style="margin-top: 10px" data-test="reply-result">
            已写入消息（message_id={{ messageResult.message_id || '—' }}）。{{ messageResult.valid_reply ? '本次计为有效对客响应，首响钟已按规则停止。' : messageForm.visibility === 'public' ? '已公开送达客户。' : '内部备注已保存，仅内部可见。' }}
          </el-alert>
        </el-card>

        <el-card v-if="ticket" shadow="never" data-test="proc-solution-card">
          <template #header><strong>解决方案编辑器（API-05-013，提交后转待客户确认）</strong></template>
          <div class="muted" style="font-size: 12px; margin-bottom: 8px">
            要求：工单处于处理中（working）且由主办人提交；关联必需子单须已完成；临时绕行不能替代最终方案；退回保留原轮次、重开新轮次续计时钟。
          </div>
          <div class="muted" style="font-size: 12px; margin-bottom: 10px" data-test="solution-autoclose-note">{{ closeAssessment.policyText }}</div>
          <el-form label-position="top">
            <el-form-item label="根因 cause" required>
              <el-input v-model="solutionForm.cause" type="textarea" :rows="2" maxlength="2000" data-test="sol-cause" />
            </el-form-item>
            <el-form-item label="最终解决方案 solution" required>
              <el-input v-model="solutionForm.solution" type="textarea" :rows="3" maxlength="8000" data-test="sol-solution" />
            </el-form-item>
            <el-form-item label="验证说明 verification" required>
              <el-input v-model="solutionForm.verification" type="textarea" :rows="2" maxlength="2000" data-test="sol-verification" />
            </el-form-item>
            <el-row :gutter="10">
              <el-col :span="12">
                <el-form-item label="验证凭据文件 proof_id（可选 UUID）">
                  <el-input v-model="solutionForm.proof_id" data-test="sol-proof" />
                </el-form-item>
              </el-col>
              <el-col :span="12">
                <el-form-item label="修复版本 release_id（可选 UUID）">
                  <el-input v-model="solutionForm.release_id" data-test="sol-release" />
                </el-form-item>
              </el-col>
            </el-row>
          </el-form>
          <el-alert v-if="solutionErrors.length" type="error" :closable="false" style="margin-bottom: 10px" data-test="solution-local-errors">
            <div v-for="(e, i) in solutionErrors" :key="i">· {{ e }}</div>
          </el-alert>
          <el-button type="success" :disabled="!ctx.canDo('ticket.solution')" :loading="ctx.busy.value" data-test="solution-submit-btn" @click="submitSol">提交解决方案</el-button>
          <div v-if="!ctx.canDo('ticket.solution')" class="muted" style="font-size: 12px; margin-top: 6px">{{ ctx.decisionOf('ticket.solution').reason }}</div>
          <el-alert v-if="lastSolutionResult" type="success" :closable="false" show-icon style="margin-top: 10px" data-test="solution-success">
            <template #title>解决方案已提交：solution_id = {{ lastSolutionResult.solution_id }}</template>
            <div data-test="solution-close-due">自动关闭参考期限 close_due：<b>{{ formatBeijing(lastSolutionResult.close_due) }}</b>（北京时间）</div>
          </el-alert>
        </el-card>
      </el-col>

      <el-col :xs="24" :lg="7">
        <el-card v-if="ticket" shadow="never" style="margin-bottom: 12px" data-test="proc-worklog-card">
          <template #header><strong>服务工时登记（API-05-010）</strong></template>
          <p class="muted" style="font-size: 12px; margin-top: 0">等待时间不计工时；同一人时间区间重叠由服务端 422 拒绝并如实展示。</p>
          <el-form label-position="top" size="small">
            <el-form-item label="开始时间 starts_at（北京时间）" required>
              <el-input v-model="worklogForm.starts_at" placeholder="YYYY-MM-DDTHH:mm（北京）" data-test="wl-start" />
            </el-form-item>
            <el-form-item label="结束时间 ends_at（北京时间）" required>
              <el-input v-model="worklogForm.ends_at" placeholder="YYYY-MM-DDTHH:mm（北京）" data-test="wl-end" />
            </el-form-item>
            <el-form-item label="处理内容 content" required>
              <el-input v-model="worklogForm.content" type="textarea" :rows="2" data-test="wl-content" />
            </el-form-item>
          </el-form>
          <el-alert v-if="worklogErrors.length" type="error" :closable="false" style="margin-bottom: 8px" data-test="worklog-local-errors">
            <div v-for="(e, i) in worklogErrors" :key="i">· {{ e }}</div>
          </el-alert>
          <el-button size="small" type="primary" :disabled="!ctx.canDo('ticket.worklog')" :loading="ctx.busy.value" data-test="worklog-submit-btn" @click="submitWork">登记工时</el-button>
          <el-alert v-if="worklogResult" type="success" :closable="false" style="margin-top: 8px">{{ worklogResult }}</el-alert>
          <el-table :data="worklogs" size="small" style="margin-top: 10px" data-test="worklog-table">
            <el-table-column label="起止" min-width="150">
              <template #default="{ row }">
                <div style="font-size: 11px">{{ formatBeijing(row.starts_at) }}</div>
                <div style="font-size: 11px">至 {{ formatBeijing(row.ends_at) }}</div>
              </template>
            </el-table-column>
            <el-table-column label="确认分钟" width="80">
              <template #default="{ row }">{{ row.confirmed_minutes ?? '待确认' }}</template>
            </el-table-column>
          </el-table>
        </el-card>

        <el-card v-if="ticket" shadow="never" style="margin-bottom: 12px" data-test="proc-remote-card">
          <template #header><strong>远程操作授权（只读 · API-05-056）</strong></template>
          <p class="muted" style="font-size: 12px; margin-top: 0">客户授权时段过期或被撤销后须停止操作；本页不代替客户授权确认。</p>
          <el-table :data="remotes" size="small" data-test="remote-table">
            <el-table-column label="被授权工程师" min-width="110">
              <template #default="{ row }">{{ lookups.employeeLabel(row.employee_id) }}</template>
            </el-table-column>
            <el-table-column label="授权截止时间" width="155">
              <template #default="{ row }">{{ formatBeijing(row.ends_at) }}</template>
            </el-table-column>
            <el-table-column label="状态" width="120">
              <template #default="{ row }">
                <el-tag size="small" :type="remoteExpired(row) ? 'info' : 'success'">{{ remoteExpired(row) ? '已失效/过期' : '授权期内' }}</el-tag>
              </template>
            </el-table-column>
          </el-table>
          <p v-if="!remotes.length" class="muted">客户尚未授予远程操作权限。</p>
        </el-card>

        <el-card v-if="ticket" shadow="never" style="margin-bottom: 12px" data-test="proc-attachment-card">
          <template #header><strong>工单附件（API-05-050 / 069）</strong></template>
          <el-table :data="attachments" size="small">
            <el-table-column prop="file_id" label="文件 file_id" min-width="140" show-overflow-tooltip />
            <el-table-column label="可见性" width="110">
              <template #default="{ row }">
                <el-tag size="small" :type="row.visible ? 'success' : 'warning'">{{ row.visible ? '对客可见' : '内部附件' }}</el-tag>
              </template>
            </el-table-column>
          </el-table>
          <p v-if="!attachments.length" class="muted">暂无附件记录。</p>
        </el-card>

        <el-card v-if="ticket" shadow="never" data-test="proc-solutions-history">
          <template #header><strong>解决与关闭记录（API-05-058 / 077）</strong></template>
          <el-table :data="solutions" size="small">
            <el-table-column prop="round_no" label="轮次" width="60" />
            <el-table-column label="关闭方式" min-width="130">
              <template #default="{ row }">{{ CLOSE_TYPE_LABELS[String(row.close_type || '')] || (row.closed_at ? '已关闭' : '待客户反馈') }}</template>
            </el-table-column>
            <el-table-column label="close_due" width="165">
              <template #default="{ row }">{{ formatBeijing(row.close_due) }}</template>
            </el-table-column>
          </el-table>
          <p v-if="!solutions.length" class="muted">尚未提交过解决方案。</p>
        </el-card>
      </el-col>
    </el-row>
  </div>
</template>

<style scoped>
.queue-item {
  border: 1px solid #e4e7ed;
  border-radius: 6px;
  padding: 8px 10px;
  cursor: pointer;
}
.queue-item.active {
  border-color: #409eff;
  background: #ecf5ff;
}
.msg-bubble {
  padding: 8px 10px;
  border-radius: 6px;
  margin-bottom: 8px;
  border: 1px solid #ebeef5;
}
.public-msg {
  background: #f5f9ff;
}
.internal-msg {
  background: #fdf6ec;
  border-color: #faecd8;
}
</style>
