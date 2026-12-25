<script setup lang="ts">
// UI-05-11 共性故障与关联工单：内部故障事件（新建、修复/复发/归档状态机与权限裁剪）、
// 关联工单列表（svc-link）与状态时间轴（svc-transition）；内部事件修复不替客户确认、不跨企业披露
import { computed, onMounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import type { Row } from '@/lib/b2Types'
import PageHeader from '@/components/PageHeader.vue'
import TicketFeedback from '@/components/ticket/TicketFeedback.vue'
import { createTicketContext, provideTicketContext } from '@/composables/ticketContext'
import { useTicketLookups } from '@/composables/ticketLookups'
import { listSvc, getSvc, getSvcDetails, createSvcDef, postDefTransition } from '@/lib/apiTicket'
import { formatBeijing, nowBeijingLocalInput, validateIncidentCreateInput, validateActionReasonInput, incidentStatusLabel, ticketStatusLabel } from '@/lib/ticketLogic'
import { useSessionStore } from '@/stores/session'

const session = useSessionStore()
const ctx = provideTicketContext(createTicketContext())
const lookups = useTicketLookups()
const router = useRouter()

const statusFilter = ref('')
const loading = ref(false)
const incidents = ref<Row[]>([])
const selectedIncident = ref<Row | null>(null)

const createVisible = ref(false)
const createForm = reactive({ code: '', title: '', lead_id: '', started_at: '' })
const createErrors = ref<string[]>([])

const actionDialog = ref(false)
const actionTarget = ref<{ row: Row; action: string; label: string; ruleId: string } | null>(null)
const actionReason = ref('')
const actionErrors = ref<string[]>([])

const links = ref<Row[]>([])
const linksLoading = ref(false)
const linkTicketFilter = ref('')

const timelineTicketId = ref('')
const timelineRows = ref<Row[]>([])
const timelineLoading = ref(false)
const timelineTicket = ref<Row | null>(null)

const linkedTicketIds = computed(() => {
  const ids = new Set<string>()
  for (const l of links.value) {
    if (l.ticket_id) ids.add(String(l.ticket_id))
    if (l.related_id) ids.add(String(l.related_id))
  }
  return Array.from(ids)
})

async function loadIncidents() {
  loading.value = true
  const filters: Record<string, unknown> = {}
  if (statusFilter.value) filters.status = statusFilter.value
  await ctx.guardedLoad('svc-incident', async () => {
    const page = await listSvc('svc-incident', filters, null, 50)
    let byId: Record<string, Row> = {}
    if (ctx.canRead('API-05-063')) { byId = (await getSvcDetails('svc-incident', page.items.map((r) => String(r.id)), 4)).byId }
    incidents.value = page.items.map((r) => ({ ...r, ...(byId[String(r.id)] || {}) }))
  })
  loading.value = false
}

function incidentActions(row: Row) {
  const all: Array<{ action: string; label: string; ruleId: string }> = []
  if (row.status === 'open') all.push({ action: 'sm0504-1-a01', label: '标记修复', ruleId: 'ticket.incidentFix' })
  if (row.status === 'fixed') {
    all.push({ action: 'sm0504-1-a02', label: '复发重开', ruleId: 'ticket.incidentRecur' })
    all.push({ action: 'sm0504-1-a03', label: '归档', ruleId: 'ticket.incidentClose' })
  }
  return all.filter((a) => ctx.canDo(a.ruleId))
}

function openIncidentAction(row: Row, a: { action: string; label: string; ruleId: string }) {
  selectedIncident.value = row
  actionTarget.value = { row: { ...row }, ...a }
  actionReason.value = a.action === 'sm0504-1-a01' ? '根因已修复并完成验证' : a.action === 'sm0504-1-a02' ? '故障再次出现，重新跟进' : '事件归档关闭'
  actionErrors.value = []
  actionDialog.value = true
}

async function submitIncidentAction() {
  const target = actionTarget.value
  if (!target) return
  const v = validateActionReasonInput(actionReason.value)
  actionErrors.value = v.errors
  if (!v.ok) return
  await ctx.runWrite({
    ruleId: target.ruleId,
    label: target.label,
    row: target.row,
    localCompare: { status: target.row.status },
    labels: { status: '事件状态' },
    refetch: async () => {
      const fresh = await getSvc('svc-incident', String(target.row.id))
      incidents.value = incidents.value.map((r) => (r.id === fresh.id ? { ...r, ...fresh } : r))
      selectedIncident.value = { ...selectedIncident.value, ...fresh }
      return { ...target.row, ...fresh }
    },
    send: (version) => postDefTransition('svc-incident', String(target.row.id), target.action, { reason: v.body.reason as string }, version),
    onSuccess: async () => {
      actionDialog.value = false
      await loadIncidents()
    },
  })
}

function openCreate() {
  createForm.code = `INC-${Date.now().toString(36).slice(-6).toUpperCase()}`
  createForm.title = ''
  createForm.lead_id = session.me?.employee_id || ''
  createForm.started_at = nowBeijingLocalInput()
  createErrors.value = []
  createVisible.value = true
}

async function submitCreate() {
  const v = validateIncidentCreateInput(createForm)
  createErrors.value = v.errors
  if (!v.ok) return
  await ctx.runWrite({
    ruleId: 'ticket.incidentCreate',
    label: '新建内部故障事件',
    row: null,
    send: () => createSvcDef('svc-incident', v.body),
    onSuccess: async () => {
      createVisible.value = false
      await loadIncidents()
    },
  })
}

async function loadLinks() {
  linksLoading.value = true
  try {
    if (!ctx.canRead('API-05-047')) {
      links.value = []
      return
    }
    const filters: Record<string, unknown> = {}
    if (linkTicketFilter.value.trim()) filters.ticket_id = linkTicketFilter.value.trim()
    const page = await listSvc('svc-link', filters, null, 30)
    let byId: Record<string, Row> = {}
    if (ctx.canRead('API-05-066')) { byId = (await getSvcDetails('svc-link', page.items.map((r) => String(r.id)), 4)).byId }
    links.value = page.items.map((r) => ({ ...r, ...(byId[String(r.id)] || {}) }))
  } finally {
    linksLoading.value = false
  }
}

async function loadTimeline(tid?: string) {
  const target = (tid || timelineTicketId.value).trim()
  if (!target) return
  timelineTicketId.value = target
  timelineLoading.value = true
  timelineRows.value = []
  timelineTicket.value = null
  linkTicketFilter.value = target
  try {
    if (ctx.canRead('API-05-064')) {
      try {
        timelineTicket.value = await getSvc('svc-ticket', target)
      } catch {
        timelineTicket.value = null
      }
    }
    if (ctx.canRead('API-05-051')) {
      const page = await listSvc('svc-transition', { ticket_id: target }, null, 50)
      let byId: Record<string, Row> = {}
      if (ctx.canRead('API-05-070')) { byId = (await getSvcDetails('svc-transition', page.items.map((r) => String(r.id)), 4)).byId }
      timelineRows.value = page.items
        .map((r) => ({ ...r, ...(byId[String(r.id)] || {}) }))
        .sort((a, b) => String(b.happened_at || '').localeCompare(String(a.happened_at || '')))
    }
  } finally {
    timelineLoading.value = false
  }
  await loadLinks()
}

onMounted(async () => {
  void lookups.loadAll()
  await Promise.all([loadIncidents(), loadLinks()])
})
</script>

<template>
  <div class="page-wrap" data-test="ticket-incidents-page" data-ui-code="UI-05-11">
    <PageHeader
      title="共性故障与关联工单"
      ui-code="UI-05-11"
      description="内部故障事件状态与关联单时间轴；内部事件修复不能替代客户确认，不跨企业披露；复发可重新跟进"
      extra-meta="API-05-021/027/028/029/044/047/051"
    >
      <template #actions>
        <el-button :loading="loading" data-test="inc-refresh-btn" @click="loadIncidents">刷新事件</el-button>
        <el-button v-if="ctx.canDo('ticket.incidentCreate')" type="primary" data-test="inc-open-create" @click="openCreate">新建内部故障事件</el-button>
      </template>
    </PageHeader>

    <TicketFeedback />

    <el-alert type="info" :closable="false" show-icon style="margin-bottom: 12px" data-test="inc-privacy-note">
      <template #title>披露边界</template>
      内部故障事件（svc_incident）仅对授权内部人员可见，绝不通过客户中心接口暴露；事件标记「已修复」仅代表内部修复完成，客户工单仍须客户确认或按自动关闭规则结案。
    </el-alert>

    <el-card shadow="never" style="margin-bottom: 12px" v-loading="loading">
      <div class="query-bar" style="display: flex; gap: 10px; align-items: center; margin-bottom: 10px">
        <el-radio-group v-model="statusFilter" data-test="inc-status-radio" @change="loadIncidents">
          <el-radio-button value="">全部</el-radio-button>
          <el-radio-button value="open">跟进中</el-radio-button>
          <el-radio-button value="fixed">已修复</el-radio-button>
          <el-radio-button value="closed">已归档</el-radio-button>
        </el-radio-group>
      </div>
      <el-table :data="incidents" size="small" highlight-current-row data-test="inc-table" @row-click="(r: Row) => { selectedIncident = r }">
        <el-table-column prop="code" label="事件号" width="140" />
        <el-table-column prop="title" label="标题" min-width="200" />
        <el-table-column label="负责人" min-width="120">
          <template #default="{ row }">{{ lookups.employeeLabel(row.lead_id) }}</template>
        </el-table-column>
        <el-table-column label="状态" width="100">
          <template #default="{ row }">
            <el-tag size="small" :type="row.status === 'open' ? 'danger' : row.status === 'fixed' ? 'warning' : 'info'" :data-test="`inc-status-${row.code}`">{{ incidentStatusLabel(String(row.status)) }}</el-tag>
          </template>
        </el-table-column>
        <el-table-column label="发生时间（北京）" width="185">
          <template #default="{ row }">{{ formatBeijing(row.started_at) }}</template>
        </el-table-column>
        <el-table-column label="操作" min-width="220" fixed="right">
          <template #default="{ row }">
            <el-button
              v-for="a in incidentActions(row)"
              :key="a.action"
              size="small"
              :type="a.action === 'sm0504-1-a02' ? 'warning' : 'primary'"
              :data-test="`inc-act-${a.action}-${row.code}`"
              @click.stop="openIncidentAction(row, a)"
            >{{ a.label }}</el-button>
          </template>
        </el-table-column>
      </el-table>
      <p v-if="!incidents.length && !loading" class="muted" data-test="inc-empty">暂无内部故障事件记录。</p>
      <el-alert v-if="ctx.resourceErrors['svc-incident']" type="error" :closable="false" style="margin-top: 8px" :title="ctx.resourceErrors['svc-incident'].title" />
    </el-card>

    <el-row :gutter="12">
      <el-col :xs="24" :lg="12">
        <el-card shadow="never" v-loading="linksLoading" data-test="inc-links-card">
          <template #header>
            <div style="display: flex; justify-content: space-between; align-items: center; gap: 8px; flex-wrap: wrap">
              <strong>工单关联列表（svc-link · 已载入涉及工单 {{ linkedTicketIds.length }} 个）</strong>
              <el-button size="small" link @click="loadLinks">刷新关联</el-button>
            </div>
          </template>
          <div style="display: flex; gap: 8px; margin-bottom: 10px">
            <el-input v-model="linkTicketFilter" placeholder="按工单 UUID 过滤关联（留空查全部可见）" clearable size="small" data-test="inc-link-filter" @keyup.enter="loadLinks" />
            <el-button size="small" data-test="inc-link-apply" @click="loadLinks">查询</el-button>
          </div>
          <el-table :data="links" size="small" data-test="inc-link-table">
            <el-table-column prop="kind" label="关联类型" width="110" />
            <el-table-column label="原工单" min-width="110">
              <template #default="{ row }">
                <el-button link type="primary" size="small" @click="loadTimeline(String(row.ticket_id))">{{ String(row.ticket_id || '').slice(0, 8) }}…</el-button>
              </template>
            </el-table-column>
            <el-table-column label="关联工单" min-width="110">
              <template #default="{ row }">
                <el-button link type="primary" size="small" @click="loadTimeline(String(row.related_id))">{{ String(row.related_id || '').slice(0, 8) }}…</el-button>
              </template>
            </el-table-column>
            <el-table-column label="强关联" width="80">
              <template #default="{ row }">{{ row.mandatory ? '是' : row.mandatory === false ? '否' : '—' }}</template>
            </el-table-column>
          </el-table>
          <p v-if="!links.length" class="muted" data-test="inc-links-empty">暂无关联记录（或缺少 API-05-047 读取权限）。</p>
        </el-card>
      </el-col>

      <el-col :xs="24" :lg="12">
        <el-card shadow="never" data-test="inc-timeline-card">
          <template #header><strong>关联单状态时间轴</strong></template>
          <div style="display: flex; gap: 8px; margin-bottom: 10px">
            <el-input v-model="timelineTicketId" placeholder="输入工单 UUID 查看状态与优先级时间轴" size="small" data-test="inc-timeline-input" @keyup.enter="loadTimeline()" />
            <el-button size="small" type="primary" :loading="timelineLoading" data-test="inc-timeline-load" @click="loadTimeline()">加载时间轴</el-button>
          </div>
          <div v-if="timelineTicket" style="margin-bottom: 8px; font-size: 13px" data-test="inc-timeline-ticket">
            {{ timelineTicket.ticket_no }} · {{ timelineTicket.title }}（当前 {{ ticketStatusLabel(String(timelineTicket.status)) }}）
            <el-button link type="primary" size="small" @click="router.push({ path: '/service/processing', query: { ticketId: String(timelineTicket!.id) } })">去处理台</el-button>
          </div>
          <el-timeline v-if="timelineRows.length" data-test="inc-timeline-list">
            <el-timeline-item v-for="t in timelineRows" :key="String(t.id)" :timestamp="formatBeijing(t.happened_at || t.updated_at)" placement="top">
              <div>
                {{ ticketStatusLabel(String(t.old_status || '')) }} → <b>{{ ticketStatusLabel(String(t.new_status || '')) }}</b>
              </div>
              <div class="muted" style="font-size: 12px">优先级 {{ t.old_priority || '—' }} → {{ t.priority || '—' }}</div>
            </el-timeline-item>
          </el-timeline>
          <p v-else class="muted" data-test="inc-timeline-empty">点击左侧关联记录或输入工单 UUID 加载时间轴。</p>
        </el-card>
      </el-col>
    </el-row>

    <el-dialog v-model="createVisible" title="新建内部故障事件（API-05-021）" width="500px" append-to-body data-test="inc-create-dialog">
      <el-form label-position="top" size="small">
        <el-form-item label="事件编码 code" required><el-input v-model="createForm.code" data-test="inc-form-code" /></el-form-item>
        <el-form-item label="事件标题 title" required><el-input v-model="createForm.title" placeholder="例如：华东区网关连接超时共性故障" data-test="inc-form-title" /></el-form-item>
        <el-form-item label="负责人 lead_id" required>
          <el-select v-if="lookups.employees.value.length" v-model="createForm.lead_id" filterable style="width: 100%" data-test="inc-lead-select">
            <el-option v-for="e in lookups.employees.value" :key="String(e.id)" :label="String(e.name)" :value="String(e.id)" />
          </el-select>
          <el-input v-else v-model="createForm.lead_id" data-test="inc-form-lead" />
        </el-form-item>
        <el-form-item label="发生时间 started_at（北京时间）" required><el-input v-model="createForm.started_at" data-test="inc-form-started" /></el-form-item>
      </el-form>
      <el-alert v-if="createErrors.length" type="error" :closable="false" style="margin-bottom: 10px" data-test="inc-create-errors">
        <div v-for="(e, i) in createErrors" :key="i">· {{ e }}</div>
      </el-alert>
      <template #footer>
        <el-button @click="createVisible = false">取消</el-button>
        <el-button type="primary" :loading="ctx.busy.value" data-test="inc-create-submit" @click="submitCreate">创建事件</el-button>
      </template>
    </el-dialog>

    <el-dialog v-model="actionDialog" :title="`${actionTarget?.label || ''} · ${actionTarget?.row.code || ''}`" width="460px" append-to-body data-test="inc-action-dialog">
      <el-form label-position="top">
        <el-form-item label="办理原因 reason" required>
          <el-input v-model="actionReason" type="textarea" :rows="3" maxlength="500" data-test="inc-action-reason" />
        </el-form-item>
      </el-form>
      <el-alert v-if="actionErrors.length" type="error" :closable="false" style="margin-bottom: 10px">
        <div v-for="(e, i) in actionErrors" :key="i">· {{ e }}</div>
      </el-alert>
      <template #footer>
        <el-button @click="actionDialog = false">取消</el-button>
        <el-button type="primary" :loading="ctx.busy.value" data-test="inc-action-confirm" @click="submitIncidentAction">确认</el-button>
      </template>
    </el-dialog>
  </div>
</template>
