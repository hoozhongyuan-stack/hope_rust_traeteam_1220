<script setup lang="ts">
// UI-05-06 分派与接单：待派/在办队列、按服务组排班候选与当前负荷、派单/转派（接任前原主办继续负责）、
// 分派接收/退回/终止（If-Match 取 svc_assignment.row_version）、工单 A02 接单与 A10 重派（权限与状态裁剪）
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import type { Row } from '@/lib/b2Types'
import PageHeader from '@/components/PageHeader.vue'
import TicketFeedback from '@/components/ticket/TicketFeedback.vue'
import TicketActionBar from '@/components/ticket/TicketActionBar.vue'
import { createTicketContext, provideTicketContext } from '@/composables/ticketContext'
import { useTicketLookups } from '@/composables/ticketLookups'
import { listSvc, getSvc, getSvcDetails, assignTicket, postAssignmentAction } from '@/lib/apiTicket'
import {
  formatBeijing,
  validateAssignInput,
  validateActionReasonInput,
  availableAssignmentActions,
  ticketStatusLabel,
} from '@/lib/ticketLogic'
import { ASSIGNMENT_STATUS_LABELS } from '@/lib/ticketCatalog'
import { useSessionStore } from '@/stores/session'

const session = useSessionStore()
const ctx = provideTicketContext(createTicketContext())
const lookups = useTicketLookups()
const route = useRoute()

const queueFilter = ref<'queued' | 'working' | 'all'>('queued')
const groupFilter = ref('')
const loading = ref(false)
const items = ref<Row[]>([])
const hasMore = ref(false)
const nextCursor = ref<string | null>(null)

const selectedId = ref('')
const ticketDetail = ref<Row | null>(null)
const detailLoading = ref(false)

const assignments = ref<Row[]>([])
const assignmentsLoading = ref(false)
const groupShifts = ref<Row[]>([])
const shiftDetails = ref<Record<string, Row>>({})

const assignForm = reactive({ group_id: '', employee_id: '', role: 'primary', reason: '' })
const assignErrors = ref<string[]>([])
const lastAssignResult = ref<Row | null>(null)

const candidateLoad = ref<{ pending: number; accepted: number } | null>(null)
const candidateLoadLoading = ref(false)

const asgDialog = ref(false)
const asgTarget = ref<{ row: Row; action: { code: 'sm0508-1-a01' | 'sm0508-1-a02' | 'sm0508-1-a03'; ruleId: string; label: string } } | null>(null)
const asgReason = ref('')
const asgErrors = ref<string[]>([])

const myAssignments = computed(() =>
  session.me?.employee_id
    ? assignments.value.filter((a) => String(a.employee_id || '') === session.me?.employee_id)
    : [],
)

async function loadTickets(mode: 'reset' | 'more' = 'reset') {
  if (!ctx.canRead('API-05-045')) return
  loading.value = true
  const f: Record<string, unknown> = { limit: 20 }
  if (queueFilter.value !== 'all') f.status = queueFilter.value
  if (groupFilter.value) f.group_id = groupFilter.value
  await ctx.guardedLoad('svc-ticket', async () => {
    const page = await listSvc('svc-ticket', f, mode === 'more' ? nextCursor.value : null, 20)
    items.value = mode === 'more' ? [...items.value, ...page.items] : page.items
    hasMore.value = page.hasMore
    nextCursor.value = page.nextCursor
  })
  loading.value = false
}

async function loadAssignments(tid: string) {
  if (!ctx.canRead('API-05-048') || !tid) {
    assignments.value = []
    return
  }
  assignmentsLoading.value = true
  try {
    const page = await listSvc('svc-assignment', { ticket_id: tid, limit: 50 })
    const { byId } = await getSvcDetails('svc-assignment', page.items.map((r) => String(r.id)), 4)
    assignments.value = page.items.map((r) => ({ ...r, ...(byId[String(r.id)] || {}) }))
  } finally {
    assignmentsLoading.value = false
  }
}

async function loadGroupShifts(groupId: string) {
  groupShifts.value = []
  shiftDetails.value = {}
  if (!groupId || !ctx.canRead('API-05-042')) return
  try {
    const page = await listSvc('svc-shift', { group_id: groupId, limit: 50 })
    groupShifts.value = page.items
    if (ctx.canRead('API-05-061')) {
      const { byId } = await getSvcDetails('svc-shift', page.items.map((r) => String(r.id)), 4)
      shiftDetails.value = byId
    }
  } catch {
    groupShifts.value = []
  }
}

async function pickTicket(row: Row) {
  selectedId.value = String(row.id)
  lastAssignResult.value = null
  ctx.clearFeedback()
  detailLoading.value = true
  try {
    ticketDetail.value = ctx.canRead('API-05-064') ? await getSvc('svc-ticket', selectedId.value) : { ...row }
  } catch {
    ticketDetail.value = { ...row }
  } finally {
    detailLoading.value = false
  }
  if (ticketDetail.value.group_id && !assignForm.group_id) {
    assignForm.group_id = String(ticketDetail.value.group_id)
  }
  if (assignForm.group_id) void loadGroupShifts(assignForm.group_id)
  await loadAssignments(selectedId.value)
}

watch(() => assignForm.group_id, (gid) => {
  if (gid) void loadGroupShifts(gid)
})

watch(() => assignForm.employee_id, async (eid) => {
  candidateLoad.value = null
  if (!isCandidateUuid(eid)) return
  candidateLoadLoading.value = true
  try {
    const [p, a] = await Promise.all([
      listSvc('svc-assignment', { employee_id: eid.trim(), status: 'pending', limit: 100 }),
      listSvc('svc-assignment', { employee_id: eid.trim(), status: 'accepted', limit: 100 }),
    ])
    candidateLoad.value = { pending: p.items.length + (p.hasMore ? 1 : 0), accepted: a.items.length + (a.hasMore ? 1 : 0) }
  } catch {
    candidateLoad.value = null
  } finally {
    candidateLoadLoading.value = false
  }
})

function isCandidateUuid(s: string): boolean {
  return /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(s.trim())
}

async function submitAssign() {
  if (!ticketDetail.value) return
  const v = validateAssignInput(assignForm)
  assignErrors.value = v.errors
  if (!v.ok) return
  await ctx.runWrite({
    ruleId: 'ticket.assign',
    label: '派单/转派',
    row: ticketDetail.value,
    localCompare: { owner_id: ticketDetail.value.owner_id },
    labels: { owner_id: '当前主办人' },
    refetch: async () => {
      const fresh = await getSvc('svc-ticket', selectedId.value)
      ticketDetail.value = fresh
      return fresh
    },
    send: (version) => assignTicket(selectedId.value, v.body, version),
    onSuccess: async (r) => {
      lastAssignResult.value = r
      await refreshAll()
      assignForm.reason = ''
    },
  })
}

async function refreshAll() {
  await loadTickets('reset')
  if (selectedId.value) {
    ticketDetail.value = ctx.canRead('API-05-064') ? await getSvc('svc-ticket', selectedId.value) : ticketDetail.value
    await loadAssignments(selectedId.value)
  }
}

function assignmentActionsFor(row: Row) {
  return availableAssignmentActions(session.me, String(row.status), ctx.deniedRules)
}

function openAsgAction(row: Row, action: { code: 'sm0508-1-a01' | 'sm0508-1-a02' | 'sm0508-1-a03'; ruleId: string; label: string }) {
  asgTarget.value = { row: { ...row }, action }
  asgReason.value = action.code === 'sm0508-1-a01' ? '确认接收分派任务' : action.code === 'sm0508-1-a03' ? '交接完成，结束分派' : ''
  asgErrors.value = []
  asgDialog.value = true
}

async function submitAsgAction() {
  const target = asgTarget.value
  if (!target) return
  const v = validateActionReasonInput(asgReason.value)
  asgErrors.value = v.errors
  if (!v.ok) return
  await ctx.runWrite({
    ruleId: target.action.ruleId,
    label: `分派${target.action.label}`,
    row: target.row,
    localCompare: { status: target.row.status },
    labels: { status: '分派状态' },
    refetch: async () => {
      const fresh = await getSvc('svc-assignment', String(target.row.id))
      assignments.value = assignments.value.map((r) => (r.id === fresh.id ? { ...r, ...fresh } : r))
      return fresh
    },
    send: (version) =>
      postAssignmentAction(String(target.row.id), target.action.code, { reason: v.body.reason as string }, version),
    onSuccess: async () => {
      asgDialog.value = false
      await refreshAll()
    },
  })
}

onMounted(async () => {
  void lookups.loadAll()
  await loadTickets('reset')
  const initialId = String(route.query.ticketId || '')
  if (initialId) {
    await pickTicket({ id: initialId })
  } else if (items.value.length) {
    await pickTicket(items.value[0])
  }
})
</script>

<template>
  <div class="page-wrap" data-test="ticket-dispatch-page" data-ui-code="UI-05-06">
    <PageHeader
      title="分派与接单"
      ui-code="UI-05-06"
      description="待派与在办队列、按服务组排班候选与当前负荷、主协办与转派；接任前原主办继续负责、转派不重置计时；A02 接单由主办执行"
      extra-meta="API-05-007/031/033/035～037/048/067"
    />

    <TicketFeedback />

    <el-card shadow="never" style="margin-bottom: 12px">
      <div class="query-bar" style="display: flex; gap: 12px; flex-wrap: wrap; align-items: center">
        <el-radio-group v-model="queueFilter" data-test="disp-queue-radio" @change="loadTickets('reset')">
          <el-radio-button value="queued">待接单队列</el-radio-button>
          <el-radio-button value="working">在办队列</el-radio-button>
          <el-radio-button value="all">全部工单</el-radio-button>
        </el-radio-group>
        <el-select v-model="groupFilter" placeholder="按服务组筛选（全部）" clearable style="width: 220px" data-test="disp-group-filter" @change="loadTickets('reset')">
          <el-option v-for="g in lookups.groups.value" :key="String(g.id)" :label="String(g.name)" :value="String(g.id)" />
        </el-select>
        <el-button :loading="loading" data-test="disp-refresh-btn" @click="refreshAll">刷新队列</el-button>
      </div>
    </el-card>

    <el-row :gutter="12">
      <el-col :xs="24" :lg="13">
        <el-card shadow="never" v-loading="loading">
          <el-table :data="items" size="small" highlight-current-row data-test="disp-ticket-table" @row-click="pickTicket">
            <el-table-column prop="ticket_no" label="单号" width="150" />
            <el-table-column prop="title" label="标题" min-width="160" show-overflow-tooltip />
            <el-table-column label="优先级" width="80">
              <template #default="{ row }">
                <el-tag size="small" :type="row.priority === 'P1' ? 'danger' : row.priority === 'P2' ? 'warning' : 'info'">{{ row.priority }}</el-tag>
              </template>
            </el-table-column>
            <el-table-column label="状态" width="105">
              <template #default="{ row }">{{ ticketStatusLabel(String(row.status)) }}</template>
            </el-table-column>
            <el-table-column label="版本" width="80">
              <template #default="{ row }">v{{ row.row_version }}</template>
            </el-table-column>
          </el-table>
          <div v-if="!items.length && !loading" class="muted" style="padding: 20px; text-align: center" data-test="disp-empty">当前筛选条件下无工单。</div>
          <div style="margin-top: 10px; text-align: right">
            <el-button v-if="hasMore && nextCursor" size="small" data-test="disp-load-more" @click="loadTickets('more')">加载更多</el-button>
          </div>
        </el-card>

        <el-card v-if="ticketDetail" shadow="never" style="margin-top: 12px" v-loading="detailLoading" data-test="disp-ticket-detail">
          <template #header>
            <strong>{{ ticketDetail.ticket_no }} · 当前工单状态与工单动作</strong>
          </template>
          <p style="margin: 0 0 10px; font-size: 13px">
            状态：<b>{{ ticketStatusLabel(String(ticketDetail.status)) }}</b>（{{ ticketDetail.status }}）；主办：{{ lookups.employeeLabel(ticketDetail.owner_id) }}；
            版本 <span class="mono">v{{ ticketDetail.row_version }}</span>
          </p>
          <TicketActionBar :ticket="ticketDetail" @done="refreshAll" />
          <div class="muted" style="font-size: 12px; margin-top: 8px">
            A02 接单前置条件：分派已被主办人接收（accepted）；A10 重派仅用于已关闭工单重开回队列并须指定接任人员（继承已耗时重新起钟）。
          </div>
        </el-card>
      </el-col>

      <el-col :xs="24" :lg="11">
        <el-card shadow="never" style="margin-bottom: 12px" data-test="disp-form-card">
          <template #header><strong>派单及转派（API-05-007，If-Match 取工单版本）</strong></template>
          <el-form label-position="top">
            <el-form-item label="服务组 group_id" required>
              <el-select v-model="assignForm.group_id" filterable allow-create style="width: 100%" data-test="assign-group-select">
                <el-option v-for="g in lookups.groups.value" :key="String(g.id)" :label="`${g.name}（${g.active === false ? '已停用' : '启用'}）`" :value="String(g.id)" />
              </el-select>
            </el-form-item>
            <el-form-item label="候选人 employee_id" required>
              <el-select v-model="assignForm.employee_id" filterable allow-create style="width: 100%" data-test="assign-employee-select">
                <el-option v-for="e in lookups.employees.value" :key="String(e.id)" :label="`${e.name}（${e.staff_no || ''}）`" :value="String(e.id)" />
              </el-select>
              <div v-if="candidateLoad" style="font-size: 12px; margin-top: 6px" data-test="candidate-load">
                当前候选负荷：待接收 <b>{{ candidateLoad.pending }}</b> 项 / 已接收在办 <b>{{ candidateLoad.accepted }}</b> 项
                <span v-if="candidateLoadLoading">（刷新中…）</span>
              </div>
            </el-form-item>
            <el-form-item label="分派角色 role" required>
              <el-radio-group v-model="assignForm.role" data-test="assign-role">
                <el-radio-button value="primary">主办（primary）</el-radio-button>
                <el-radio-button value="assistant">协办（assistant）</el-radio-button>
              </el-radio-group>
            </el-form-item>
            <el-form-item label="派单/转派理由 reason" required>
              <el-input v-model="assignForm.reason" type="textarea" :rows="2" maxlength="500" placeholder="说明派单或转派原因（留痕到分派交接）" data-test="assign-reason" />
            </el-form-item>
          </el-form>
          <el-alert v-if="assignErrors.length" type="error" :closable="false" style="margin-bottom: 10px" data-test="assign-local-errors">
            <div v-for="(e, i) in assignErrors" :key="i">· {{ e }}</div>
          </el-alert>
          <el-button type="primary" :disabled="!ticketDetail || !ctx.canDo('ticket.assign')" :loading="ctx.busy.value" data-test="assign-submit-btn" @click="submitAssign">
            {{ assignForm.role === 'primary' ? '提交派单/转派' : '添加协办' }}
          </el-button>
          <div v-if="!ctx.canDo('ticket.assign')" class="muted" style="font-size: 12px; margin-top: 6px" data-test="assign-denied-reason">
            {{ ctx.decisionOf('ticket.assign').reason }}
          </div>
          <el-alert v-if="lastAssignResult" type="success" :closable="false" style="margin-top: 10px" data-test="assign-success">
            已创建分派记录（assignment_id：<span class="mono">{{ lastAssignResult.assignment_id }}</span>）。原未结分派保留至接任或按规则交接，请通知被分派人及时接收。
          </el-alert>
        </el-card>

        <el-card shadow="never" style="margin-bottom: 12px" v-loading="assignmentsLoading" data-test="disp-assignments-card">
          <template #header><strong>转派与分派记录（当前工单 {{ myAssignments.length ? `· 本人相关 ${myAssignments.length} 项` : '' }}）</strong></template>
          <el-table :data="assignments" size="small" data-test="disp-assignment-table">
            <el-table-column label="员工" min-width="110">
              <template #default="{ row }">{{ lookups.employeeLabel(row.employee_id || '') }}</template>
            </el-table-column>
            <el-table-column label="角色" width="80">
              <template #default="{ row }">{{ row.role === 'primary' ? '主办' : row.role === 'assistant' ? '协办' : row.role || '—' }}</template>
            </el-table-column>
            <el-table-column label="状态" width="105">
              <template #default="{ row }">
                <el-tag size="small" :type="row.status === 'accepted' ? 'success' : row.status === 'declined' ? 'danger' : 'info'">
                  {{ ASSIGNMENT_STATUS_LABELS[String(row.status)] || row.status }}
                </el-tag>
              </template>
            </el-table-column>
            <el-table-column label="接收时间" width="165">
              <template #default="{ row }">{{ formatBeijing(row.accepted_at) }}</template>
            </el-table-column>
            <el-table-column label="动作" min-width="180">
              <template #default="{ row }">
                <el-button
                  v-for="a in assignmentActionsFor(row)"
                  :key="a.code"
                  size="small"
                  :type="a.code === 'sm0508-1-a02' ? 'warning' : a.code === 'sm0508-1-a03' ? 'danger' : 'primary'"
                  :data-test="`asg-act-${a.code}-${row.id}`"
                  @click="openAsgAction(row, a)"
                >{{ a.label }}</el-button>
              </template>
            </el-table-column>
          </el-table>
          <p v-if="!assignments.length" class="muted" data-test="disp-assignments-empty">当前工单暂无分派记录。</p>
        </el-card>

        <el-card v-if="groupShifts.length" shadow="never" data-test="disp-shifts-card">
          <template #header><strong>所选服务组排班（值班参考）</strong></template>
          <el-table :data="groupShifts" size="small">
            <el-table-column label="值班人" min-width="120">
              <template #default="{ row }">{{ lookups.employeeLabel(row.employee_id) }}</template>
            </el-table-column>
            <el-table-column label="开始（北京）" width="165">
              <template #default="{ row }">{{ formatBeijing(row.starts_at) }}</template>
            </el-table-column>
            <el-table-column label="结束（北京）" width="165">
              <template #default="{ row }">{{ formatBeijing(row.ends_at) }}</template>
            </el-table-column>
          </el-table>
        </el-card>
      </el-col>
    </el-row>

    <el-dialog v-model="asgDialog" :title="`分派${asgTarget?.action.label || ''}`" width="460px" append-to-body data-test="asg-action-dialog">
      <el-form label-position="top">
        <el-form-item label="办理原因 reason" required>
          <el-input v-model="asgReason" type="textarea" :rows="3" maxlength="500" placeholder="接收/退回/终止原因（退回请写明交接或退回原因）" data-test="asg-action-reason" />
        </el-form-item>
      </el-form>
      <el-alert v-if="asgErrors.length" type="error" :closable="false" style="margin-bottom: 10px">
        <div v-for="(e, i) in asgErrors" :key="i">· {{ e }}</div>
      </el-alert>
      <template #footer>
        <el-button @click="asgDialog = false">取消</el-button>
        <el-button type="primary" :loading="ctx.busy.value" data-test="asg-action-confirm" @click="submitAsgAction">确认</el-button>
      </template>
    </el-dialog>
  </div>
</template>
