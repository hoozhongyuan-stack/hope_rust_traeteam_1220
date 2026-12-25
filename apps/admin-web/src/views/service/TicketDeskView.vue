<script setup lang="ts">
// UI-05-04 服务受理台（员工端）：代录、定级、受理 A01、取消 A11 路由、状态与优先级轨迹；权限裁剪、无导出按钮、412/428 处理
import { computed, onMounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import type { Row } from '@/lib/b2Types'
import PageHeader from '@/components/PageHeader.vue'
import TicketFeedback from '@/components/ticket/TicketFeedback.vue'
import TicketActionBar from '@/components/ticket/TicketActionBar.vue'
import { createTicketContext, provideTicketContext } from '@/composables/ticketContext'
import { useTicketLookups } from '@/composables/ticketLookups'
import { listSvc, getSvc, getSvcDetails, createStaffTicket, changePriority } from '@/lib/apiTicket'
import {
  formatBeijing,
  validateStaffTicketInput,
  validatePriorityInput,
  ticketStatusLabel,
  ticketPriorityLabel,
} from '@/lib/ticketLogic'
import { TICKET_STATUS_LABELS, TICKET_STATUS_TAGS, TICKET_PRIORITY_LABELS, TICKET_CHANNEL_OPTIONS, URGENCY_OPTIONS } from '@/lib/ticketCatalog'

const ctx = provideTicketContext(createTicketContext())
const lookups = useTicketLookups()
const router = useRouter()

const queueTab = ref<'new' | 'queued' | 'all'>('new')
const priorityFilter = ref('')
const customerFilter = ref('')
const loading = ref(false)
const loadingMore = ref(false)
const items = ref<Row[]>([])
const hasMore = ref(false)
const nextCursor = ref<string | null>(null)

const selected = ref<Row | null>(null)
const detailLoading = ref(false)
const detailError = ref('')

const createDrawer = ref(false)
const createForm = reactive({
  customer_id: '',
  contact_id: '',
  channel: 'phone',
  source_ref: '',
  category_id: '',
  title: '',
  details: '',
  urgency: '普通',
  asset_id: '',
})
const createErrors = ref<string[]>([])
const createResult = ref<{ id: string; ticket_no: string } | null>(null)

const priorityDrawer = ref(false)
const priorityForm = reactive({ priority: 'P2', reason: '', approval_id: '' })
const priorityTarget = ref<Row | null>(null)
const priorityErrors = ref<string[]>([])

const transitionDrawer = ref(false)
const transitionList = ref<Row[]>([])
const transitionLoading = ref(false)
const transitionTicketNo = ref('')

const isReadOnly = computed(() => !ctx.canDo('ticket.create') && !ctx.canDo('ticket.accept') && !ctx.canDo('ticket.cancel') && !ctx.canDo('ticket.changePriority'))

function filtersFor(tab: string): Record<string, unknown> {
  const f: Record<string, unknown> = {}
  if (tab !== 'all') f.status = tab
  if (priorityFilter.value) f.priority = priorityFilter.value
  if (customerFilter.value.trim()) f.customer_id = customerFilter.value.trim()
  return f
}

async function loadList(mode: 'reset' | 'more' = 'reset') {
  if (mode === 'more') {
    if (loadingMore.value || !hasMore.value || !nextCursor.value) return
    loadingMore.value = true
  } else {
    loading.value = true
    nextCursor.value = null
    hasMore.value = false
  }
  await ctx.guardedLoad('svc-ticket', async () => {
    const page = await listSvc('svc-ticket', filtersFor(queueTab.value), mode === 'more' ? nextCursor.value : null, 20)
    items.value = mode === 'more' ? [...items.value, ...page.items] : page.items
    hasMore.value = page.hasMore
    nextCursor.value = page.nextCursor
  })
  loading.value = false
  loadingMore.value = false
}

function switchTab(tab: 'new' | 'queued' | 'all') {
  queueTab.value = tab
  selected.value = null
  void loadList('reset')
}

async function openDetail(row: Row) {
  if (!ctx.canRead('API-05-064')) {
    detailError.value = '当前账号缺少工单详情权限 API-05-064（svc_ticket read），仅展示列表可见字段。'
    selected.value = { ...row }
    return
  }
  detailLoading.value = true
  detailError.value = ''
  try {
    selected.value = await getSvc('svc-ticket', String(row.id))
  } catch (err) {
    detailError.value = err instanceof Error ? err.message : '加载工单详情失败'
    selected.value = { ...row }
  } finally {
    detailLoading.value = false
  }
}

async function refreshSelectedAndList() {
  await loadList('reset')
  if (selected.value) await openDetail(selected.value)
}

function openCreate() {
  createErrors.value = []
  createResult.value = null
  createDrawer.value = true
}

async function submitCreate() {
  const v = validateStaffTicketInput(createForm)
  createErrors.value = v.errors
  if (!v.ok) return
  const res = await ctx.runWrite({
    ruleId: 'ticket.create',
    label: '代录客户工单',
    row: null,
    send: () => createStaffTicket(v.body),
    successText: (r) => `代录成功：${String(r.ticket_no || '')}（工单已提交，待核权受理）`,
    onSuccess: (r) => {
      createResult.value = { id: String(r.id), ticket_no: String(r.ticket_no || '') }
      void loadList('reset')
    },
  })
  void res
}

function openPriority(row: Row) {
  priorityTarget.value = { ...row }
  priorityForm.priority = String(row.priority || 'P3')
  priorityForm.reason = ''
  priorityForm.approval_id = ''
  priorityErrors.value = []
  priorityDrawer.value = true
}

async function submitPriority() {
  const target = priorityTarget.value
  if (!target) return
  const v = validatePriorityInput(priorityForm, String(target.priority || ''))
  priorityErrors.value = v.errors
  if (!v.ok) return
  await ctx.runWrite({
    ruleId: 'ticket.changePriority',
    label: '变更服务优先级',
    row: target,
    localCompare: { priority: target.priority },
    labels: { priority: '优先级', row_version: '工单版本' },
    refetch: async () => {
      const fresh = await getSvc('svc-ticket', String(target.id))
      priorityTarget.value = fresh
      return fresh
    },
    send: (version) => changePriority(String(target.id), v.body, version),
    successText: '优先级已变更；已按原提交时刻重算时钟并保留历史超时',
    onSuccess: async () => {
      priorityDrawer.value = false
      await refreshSelectedAndList()
    },
  })
}

async function openTransitions(row: Row) {
  transitionTicketNo.value = String(row.ticket_no || '')
  transitionDrawer.value = true
  transitionList.value = []
  if (!ctx.canRead('API-05-051')) {
    detailError.value = '缺少状态轨迹列表权限 API-05-051，无法加载轨迹。'
    return
  }
  transitionLoading.value = true
  try {
    const page = await listSvc('svc-transition', { ticket_id: String(row.id), limit: 50 })
    const sorted = [...page.items].sort((a, b) => String(b.happened_at || b.updated_at || '').localeCompare(String(a.happened_at || a.updated_at || '')))
    if (ctx.canRead('API-05-070')) {
      const { byId } = await getSvcDetails('svc-transition', sorted.map((r) => String(r.id)), 4)
      transitionList.value = sorted.map((r) => ({ ...r, ...(byId[String(r.id)] || {}) }))
    } else {
      transitionList.value = sorted
    }
  } catch (err) {
    detailError.value = err instanceof Error ? err.message : '加载轨迹失败'
  } finally {
    transitionLoading.value = false
  }
}

function goService(path: string, id: string) {
  void router.push({ path, query: { ticketId: id } })
}

onMounted(async () => {
  void lookups.loadAll()
  await loadList('reset')
})
</script>

<template>
  <div class="page-wrap" data-test="ticket-desk-page" data-ui-code="UI-05-04">
    <PageHeader
      title="服务受理台"
      ui-code="UI-05-04"
      description="左侧队列/待受理列表、代录与定级、状态与优先级轨迹；权限按 me.permissions 精确裁剪，工单不开放导出"
      extra-meta="REQ-05 / API-05-002/009/030/034/045/051/064"
    >
      <template #actions>
        <el-button :loading="loading" data-test="desk-refresh" @click="loadList('reset')">刷新队列</el-button>
        <el-button
          v-if="ctx.canDo('ticket.create')"
          type="primary"
          data-test="desk-open-create"
          @click="openCreate"
        >代录客户工单</el-button>
      </template>
    </PageHeader>

    <TicketFeedback />

    <div v-if="isReadOnly" class="panel" style="padding: 10px 14px; margin-bottom: 10px" data-test="desk-readonly-banner">
      <span class="muted">当前账号仅有读取权限（或受限权限点）：写操作按钮已按权限裁剪，不渲染写入口。</span>
    </div>

    <el-card shadow="never" style="margin-bottom: 12px">
      <div class="query-bar" style="display: flex; gap: 12px; flex-wrap: wrap; align-items: center">
        <el-radio-group :model-value="queueTab" data-test="desk-queue-tabs" @change="(v: string | number | boolean) => switchTab(String(v) as 'new' | 'queued' | 'all')">
          <el-radio-button value="new">待受理队列</el-radio-button>
          <el-radio-button value="queued">待接单队列</el-radio-button>
          <el-radio-button value="all">全部状态</el-radio-button>
        </el-radio-group>
        <el-select v-model="priorityFilter" placeholder="优先级（全部）" clearable style="width: 150px" data-test="desk-priority-filter" @change="loadList('reset')">
          <el-option v-for="(label, key) in TICKET_PRIORITY_LABELS" :key="key" :label="label" :value="key" />
        </el-select>
        <el-input v-model="customerFilter" placeholder="客户 UUID 精确筛选（可选）" clearable style="width: 260px" data-test="desk-customer-filter" @keyup.enter="loadList('reset')" />
        <el-button data-test="desk-apply-filter" @click="loadList('reset')">应用筛选</el-button>
        <el-tag v-if="priorityFilter === 'P1'" type="danger" effect="dark" data-test="desk-p1-hint">P1 提交即时告警值班与主管</el-tag>
      </div>
      <el-alert v-if="ctx.resourceErrors['svc-ticket']" type="error" :closable="false" show-icon style="margin-top: 10px"
        :title="ctx.resourceErrors['svc-ticket'].title" :description="ctx.resourceErrors['svc-ticket'].detail" data-test="desk-list-error" />
    </el-card>

    <el-row :gutter="12">
      <el-col :xs="24" :lg="selected ? 14 : 24">
        <el-card shadow="never" v-loading="loading">
          <el-table :data="items" row-key="id" size="default" data-test="desk-table" @row-click="openDetail">
            <el-table-column prop="ticket_no" label="单号" width="165">
              <template #default="{ row }">
                <el-button link type="primary" :data-test="`desk-row-${row.ticket_no}`" @click.stop="openDetail(row)">{{ row.ticket_no }}</el-button>
              </template>
            </el-table-column>
            <el-table-column prop="title" label="标题" min-width="180" show-overflow-tooltip />
            <el-table-column label="优先级" width="100">
              <template #default="{ row }">
                <el-tag :type="row.priority === 'P1' ? 'danger' : row.priority === 'P2' ? 'warning' : 'info'" size="small">{{ row.priority }}</el-tag>
              </template>
            </el-table-column>
            <el-table-column label="状态" width="110">
              <template #default="{ row }">
                <el-tag :type="(TICKET_STATUS_TAGS[String(row.status)] as never) || 'info'" size="small" :data-test="`desk-status-${row.ticket_no}`">
                  {{ TICKET_STATUS_LABELS[String(row.status)] || row.status }}
                </el-tag>
              </template>
            </el-table-column>
            <el-table-column label="客户" min-width="150" show-overflow-tooltip>
              <template #default="{ row }">{{ lookups.customerLabel(row.customer_id) }}</template>
            </el-table-column>
            <el-table-column label="更新时间（北京）" width="180">
              <template #default="{ row }">{{ formatBeijing(row.updated_at) }}</template>
            </el-table-column>
            <el-table-column label="操作" min-width="240" fixed="right">
              <template #default="{ row }">
                <div class="row-actions" @click.stop>
                  <TicketActionBar :ticket="row" compact @done="refreshSelectedAndList" />
                  <el-button v-if="ctx.canDo('ticket.changePriority')" size="small" :data-test="`desk-priority-btn-${row.ticket_no}`" @click="openPriority(row)">定级</el-button>
                  <el-button v-if="ctx.canRead('API-05-051')" size="small" link type="primary" :data-test="`desk-trans-btn-${row.ticket_no}`" @click="openTransitions(row)">轨迹</el-button>
                </div>
              </template>
            </el-table-column>
          </el-table>
          <div v-if="!loading && !items.length" class="empty-block" data-test="desk-empty">
            <p>当前筛选条件下暂无工单记录。</p>
            <el-button v-if="ctx.canDo('ticket.create')" type="primary" size="small" @click="openCreate">代录第一笔工单</el-button>
          </div>
          <div class="pager-bar" style="margin-top: 12px; display: flex; justify-content: space-between; align-items: center">
            <span class="muted" style="font-size: 12px">已加载 {{ items.length }} 条（游标分页，筛选条件变化从首页重取）</span>
            <el-button v-if="hasMore && nextCursor" size="small" :loading="loadingMore" data-test="desk-load-more" @click="loadList('more')">加载更多</el-button>
          </div>
        </el-card>
      </el-col>

      <el-col v-if="selected" :xs="24" :lg="10">
        <el-card shadow="never" v-loading="detailLoading" data-test="desk-detail-panel">
          <template #header>
            <div style="display: flex; justify-content: space-between; align-items: center">
              <strong>{{ selected.ticket_no }} · 受理详情</strong>
              <el-button size="small" link @click="selected = null">关闭</el-button>
            </div>
          </template>
          <div v-if="detailError" class="muted" style="margin-bottom: 8px; font-size: 12px">{{ detailError }}</div>
          <el-descriptions :column="1" size="small" border>
            <el-descriptions-item label="标题">{{ selected.title || '—' }}</el-descriptions-item>
            <el-descriptions-item label="状态 / 优先级">{{ ticketStatusLabel(String(selected.status)) }} / {{ ticketPriorityLabel(String(selected.priority)) }}</el-descriptions-item>
            <el-descriptions-item label="渠道 / 紧急度">{{ selected.channel || '—' }} / {{ selected.urgency || '—' }}</el-descriptions-item>
            <el-descriptions-item label="分类">{{ lookups.categoryLabel(selected.category_id) }}</el-descriptions-item>
            <el-descriptions-item label="主办 / 服务组">{{ lookups.employeeLabel(selected.owner_id) }} / {{ lookups.groupLabel(selected.group_id) }}</el-descriptions-item>
            <el-descriptions-item label="提交时间（北京）">{{ formatBeijing(selected.submitted_at) }}</el-descriptions-item>
            <el-descriptions-item label="首次响应时间">{{ formatBeijing(selected.feedback_at) }}</el-descriptions-item>
            <el-descriptions-item label="row_version"><span class="mono" data-test="desk-detail-rv">v{{ selected.row_version }}</span></el-descriptions-item>
          </el-descriptions>
          <div style="margin-top: 12px">
            <TicketActionBar :ticket="selected" @done="refreshSelectedAndList" />
          </div>
          <div style="margin-top: 12px; display: flex; gap: 8px; flex-wrap: wrap">
            <el-button size="small" data-test="desk-go-eligibility" @click="goService('/service/eligibility', String(selected.id))">前往资格核权（UI-05-05）</el-button>
            <el-button size="small" data-test="desk-go-dispatch" @click="goService('/service/dispatch', String(selected.id))">前往分派（UI-05-06）</el-button>
            <el-button size="small" data-test="desk-go-processing" @click="goService('/service/processing', String(selected.id))">前往处理（UI-05-07）</el-button>
          </div>
        </el-card>
      </el-col>
    </el-row>

    <el-drawer v-model="createDrawer" title="代录客户工单（API-05-002）" size="560px" data-test="desk-create-drawer">
      <el-alert type="info" :closable="false" show-icon style="margin-bottom: 12px"
        title="须核实原渠道与身份；AI 咨询转工单须已确认会员身份，匿名咨询服务端返回 409 05_002_IDENTITY_UNVERIFIED。描述禁止夹带密码/密钥/令牌。" />
      <el-form label-position="top">
        <el-form-item label="客户 customer_id" required>
          <el-select
            v-if="lookups.customers.value.length"
            v-model="createForm.customer_id"
            filterable
            allow-create
            default-first-option
            placeholder="选择客户或输入客户 UUID"
            data-test="create-customer-select"
            style="width: 100%"
          >
            <el-option v-for="c in lookups.customers.value" :key="String(c.id)" :label="`${c.name}（${c.code || c.id}）`" :value="String(c.id)" />
          </el-select>
          <el-input v-else v-model="createForm.customer_id" placeholder="客户 UUID（缺少 API-02-079 只读权限时可手工填写）" data-test="create-customer-input" />
        </el-form-item>
        <el-form-item label="联系人 contact_id" required>
          <el-input v-model="createForm.contact_id" placeholder="客户联系人 UUID（crm_contact.id）" data-test="create-contact-input" />
        </el-form-item>
        <el-row :gutter="10">
          <el-col :span="12">
            <el-form-item label="来源渠道 channel" required>
              <el-select v-model="createForm.channel" filterable allow-create style="width: 100%" data-test="create-channel">
                <el-option v-for="c in TICKET_CHANNEL_OPTIONS" :key="c.value" :label="c.label" :value="c.value" />
              </el-select>
            </el-form-item>
          </el-col>
          <el-col :span="12">
            <el-form-item label="渠道来源标识 source_ref" required>
              <el-input v-model="createForm.source_ref" placeholder="来电编号/会话 ID/来源单号" data-test="create-source-ref" />
            </el-form-item>
          </el-col>
        </el-row>
        <el-form-item label="工单分类 category_id" required>
          <el-select
            v-if="lookups.categories.value.length"
            v-model="createForm.category_id"
            filterable
            allow-create
            default-first-option
            placeholder="选择启用分类（仅 active=true 可提交）"
            data-test="create-category-select"
            style="width: 100%"
          >
            <el-option v-for="cat in lookups.categories.value.filter((x) => x.active !== false)" :key="String(cat.id)" :label="`${cat.name}（${cat.code}）`" :value="String(cat.id)" />
          </el-select>
          <el-input v-else v-model="createForm.category_id" placeholder="启用的工单分类 UUID" data-test="create-category-input" />
        </el-form-item>
        <el-form-item label="紧急度 urgency" required>
          <el-radio-group v-model="createForm.urgency" data-test="create-urgency">
            <el-radio-button v-for="u in URGENCY_OPTIONS" :key="u" :value="u">{{ u }}</el-radio-button>
          </el-radio-group>
        </el-form-item>
        <el-form-item label="标题 title" required>
          <el-input v-model="createForm.title" maxlength="200" show-word-limit data-test="create-title" />
        </el-form-item>
        <el-form-item label="问题说明 details（禁止凭据）" required>
          <el-input v-model="createForm.details" type="textarea" :rows="4" maxlength="8000" show-word-limit data-test="create-details" />
        </el-form-item>
        <el-form-item label="软件资产 asset_id（可选）">
          <el-input v-model="createForm.asset_id" placeholder="无资产可留空，登记独立服务" data-test="create-asset" />
        </el-form-item>
      </el-form>
      <el-alert v-if="createErrors.length" type="error" :closable="false" style="margin-bottom: 12px" data-test="create-local-errors">
        <div v-for="(e, i) in createErrors" :key="i">· {{ e }}</div>
      </el-alert>
      <el-alert v-if="createResult" type="success" :closable="false" show-icon style="margin-bottom: 12px" data-test="create-success-result">
        <template #title>已建单：{{ createResult.ticket_no }}</template>
        <el-button size="small" type="primary" link data-test="create-view-eligibility" @click="createDrawer = false; goService('/service/eligibility', createResult!.id)">去核权 →</el-button>
      </el-alert>
      <div style="display: flex; gap: 10px; justify-content: flex-end">
        <el-button @click="createDrawer = false">关闭</el-button>
        <el-button type="primary" :loading="ctx.busy.value" data-test="create-submit-btn" @click="submitCreate">提交代录</el-button>
      </div>
    </el-drawer>

    <el-drawer v-model="priorityDrawer" title="变更服务优先级（API-05-009）" size="480px" data-test="desk-priority-drawer">
      <p class="muted" style="font-size: 13px">以原提交时刻（{{ formatBeijing(priorityTarget?.submitted_at) }}）重算 SLA 时钟并保留历史超时；降级须主管审批单号，P1 变更即时通知值班与主管。</p>
      <el-form label-position="top">
        <el-form-item label="新优先级 priority" required>
          <el-radio-group v-model="priorityForm.priority" data-test="priority-radio">
            <el-radio-button v-for="p in ['P1', 'P2', 'P3', 'P4']" :key="p" :value="p">{{ p }}</el-radio-button>
          </el-radio-group>
        </el-form-item>
        <el-form-item label="调整理由 reason" required>
          <el-input v-model="priorityForm.reason" type="textarea" :rows="3" maxlength="500" data-test="priority-reason" />
        </el-form-item>
        <el-form-item label="主管审批单号 approval_id（降级必填）">
          <el-input v-model="priorityForm.approval_id" placeholder="审批单 UUID" data-test="priority-approval" />
        </el-form-item>
      </el-form>
      <el-alert v-if="priorityErrors.length" type="error" :closable="false" style="margin-bottom: 12px" data-test="priority-local-errors">
        <div v-for="(e, i) in priorityErrors" :key="i">· {{ e }}</div>
      </el-alert>
      <div style="display: flex; justify-content: flex-end; gap: 10px">
        <el-button @click="priorityDrawer = false">取消</el-button>
        <el-button type="primary" :loading="ctx.busy.value" data-test="priority-submit-btn" @click="submitPriority">确认调整</el-button>
      </div>
    </el-drawer>

    <el-drawer v-model="transitionDrawer" :title="`状态与优先级轨迹 · ${transitionTicketNo}`" size="560px" data-test="desk-transition-drawer">
      <div v-loading="transitionLoading">
        <el-timeline v-if="transitionList.length" data-test="desk-transition-timeline">
          <el-timeline-item v-for="t in transitionList" :key="String(t.id)" :timestamp="formatBeijing(t.happened_at || t.updated_at)" placement="top">
            <el-card shadow="never" size="small">
              <div>
                状态：{{ TICKET_STATUS_LABELS[String(t.old_status || '')] || t.old_status || '（新建）' }} →
                <b>{{ TICKET_STATUS_LABELS[String(t.new_status || '')] || t.new_status || '—' }}</b>
              </div>
              <div class="muted" style="font-size: 12px">
                优先级：{{ t.old_priority || '—' }} → {{ t.priority || '—' }}；操作人：{{ t.actor_id || '系统' }}；序号 #{{ t.seq || '—' }}
              </div>
            </el-card>
          </el-timeline-item>
        </el-timeline>
        <p v-else-if="!transitionLoading" class="muted" data-test="desk-transition-empty">暂无轨迹记录（或列表仅含部分可见字段）。</p>
      </div>
    </el-drawer>
  </div>
</template>

<style scoped>
.row-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  align-items: center;
}
.empty-block {
  text-align: center;
  padding: 24px 0;
  color: #909399;
}
</style>
