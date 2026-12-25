<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import TransitionActionGroup from '@/components/b2/TransitionActionGroup.vue'
import RecordField from '@/components/b2/RecordField.vue'
import ExportCsvDialog from '@/components/b2/ExportCsvDialog.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import { listRecords, crmB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { ApiClientError } from '@/lib/http'
import { buildFailedAssignRetry, buildPatchBody, leadMatrix, leadTimers, type BatchAssignItem, type TransitionOption } from '@/lib/b2Logic'
import { paginate } from '@/lib/collection'
import { INVALID_LEAD_REASONS } from '@/lib/b2Catalog'
import { useSessionStore } from '@/stores/session'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { isMaskedValue } from '@/lib/mask'
import { formatDateTime } from '@/lib/time'

const route = useRoute()
const router = useRouter()
const ctx = provideB2Context()

const leads = ref<Row[]>([])
const products = ref<Row[]>([])
const employees = ref<Row[]>([])
const pools = ref<Row[]>([])
const intents = ref<Row[]>([])
const follows = ref<Row[]>([])
const loading = ref(true)
const error = ref<unknown>(null)
const nowMs = ref(Date.now())

const viewTab = ref(typeof route.query.view === 'string' ? route.query.view : 'all')
const statusFilter = ref('')
const keyword = ref('')
const page = ref(1)
const pageSize = ref(20)
const selectedIds = ref<string[]>([])

// 新建线索
const createOpen = ref(false)
const createSaving = ref(false)
const createForm = reactive({ title: '', source: route.query.source === 'chat' ? '在线客服' : '手工录入', company: '', phone: '', email: '', product_ids: [] as string[] })
const createError = ref<unknown>(null)
const createPrecheck = ref('')
const dupDialogOpen = ref(false)
const dupSourceLead = ref<Row | null>(null)
const appealForm = reactive({ customer_id: '', reason: '' })

// 编辑线索
const editOpen = ref(false)
const editTarget = ref<Row | null>(null)
const editForm = reactive({ company: '', person: '', region: '' })
const editError = ref('')

// 批量分配
const assignOpen = ref(false)
const assignReason = ref('主管按区域/行业分配线索')
const assignEmployeeId = ref('')
const assignSaving = ref(false)
const assignError = ref<unknown>(null)
const assignResults = ref<Row[]>([])
const failedRetryItems = ref<BatchAssignItem[]>([])

// 详情
const detailOpen = ref(false)
const detailLead = ref<Row | null>(null)

// 合并线索
const mergeOpen = ref(false)
const mergeTarget = ref<Row | null>(null)
const mergeForm = reactive({ target_lead_id: '', reason: '' })
const mergeError = ref('')
const mergeSaving = ref(false)

// 通用流转
const actOpen = ref(false)
const actReason = ref('')
const actInvalidType = ref(INVALID_LEAD_REASONS[0])
const actPoolId = ref('')
const actTarget = ref<{ row: Row; opt: TransitionOption } | null>(null)
const actSaving = ref(false)

// 导出
const exportOpen = ref(false)

const filtered = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return leads.value.filter((l) => {
    const status = str(l, 'status')
    const assignment = str(l, 'assignment')
    if (viewTab.value === 'mine' && str(l, 'owner_id') !== ownerEmployeeId.value) return false
    if (viewTab.value === 'pending' && assignment !== 'pending') return false
    if (viewTab.value === 'pool' && assignment !== 'pool') return false
    if (viewTab.value === 'invalid' && status !== 'invalid') return false
    if (statusFilter.value && status !== statusFilter.value) return false
    if (kw && !`${str(l, 'code')} ${str(l, 'title')} ${str(l, 'company')} ${str(l, 'person')}`.toLowerCase().includes(kw)) return false
    return true
  })
})

const session = useSessionStore()
const ownerEmployeeId = computed(() => session.me?.employee_id || '')

const paged = computed(() => paginate(filtered.value, page.value, pageSize.value))
const selectedRows = computed(() => leads.value.filter((l) => selectedIds.value.includes(str(l, 'id'))))
const assignableEmployeeOptions = computed(() => employees.value.filter((e) => e.deleted_at !== true))

const nonTerminalLeads = computed(() =>
  leads.value.filter((l) => !['converted', 'invalid'].includes(str(l, 'status')) && str(l, 'id') !== str(mergeTarget.value, 'id')),
)

const leadPools = computed(() => pools.value.filter((p) => str(p, 'kind') === 'lead'))

async function loadAll() {
  loading.value = true
  error.value = null
  nowMs.value = Date.now()
  try {
    await Promise.all([
      ctx.guardedLoad('crm-lead', () => listRecords('crm-lead'), (r) => (leads.value = r), (e) => (error.value = e)),
      ctx.guardedLoad('pr-product', () => listRecords('pr-product'), (r) => (products.value = r)),
      ctx.guardedLoad('org-employee', () => listRecords('org-employee'), (r) => (employees.value = r)),
      ctx.guardedLoad('crm-pool', () => listRecords('crm-pool'), (r) => (pools.value = r)),
      ctx.guardedLoad('crm-intent', () => listRecords('crm-intent'), (r) => (intents.value = r)),
      ctx.guardedLoad('crm-follow', () => listRecords('crm-follow'), (r) => (follows.value = r)),
    ])
  } finally {
    loading.value = false
  }
}

onMounted(() => {
  void loadAll().then(() => {
    if (route.query.create === '1' && ctx.canDo('lead.create')) openCreate()
    const focus = typeof route.query.focus === 'string' ? route.query.focus : ''
    if (focus) {
      const found = leads.value.find((l) => str(l, 'id') === focus)
      if (found) openDetail(found)
    }
  })
})

function productNames(ids: unknown): string {
  const idSet = Array.isArray(ids) ? ids : []
  return intents.value
    .filter((it) => idSet.length ? idSet.includes(it.product_id) : false)
    .map((it) => str(products.value.find((p) => str(p, 'id') === str(it, 'product_id')) || {}, 'name') || str(it, 'product_id'))
    .join('、')
}

function openCreate() {
  Object.assign(createForm, {
    title: '',
    source: route.query.source === 'chat' ? '在线客服' : '手工录入',
    company: '',
    phone: '',
    email: '',
    product_ids: [],
  })
  createError.value = null
  createPrecheck.value = ''
  createOpen.value = true
}

async function submitCreate() {
  createError.value = null
  createPrecheck.value = ''
  if (!createForm.title.trim()) {
    createPrecheck.value = '线索名称必填（企业名/联系人 + 需求生成或手工填写）'
    return
  }
  if (!createForm.source.trim()) {
    createPrecheck.value = '首次来源 source 必填，建档后不可改写'
    return
  }
  if (!createForm.phone.trim() && !createForm.email.trim()) {
    createPrecheck.value = '手机或邮箱至少填写一种有效联系方式（否则服务端拒绝 409 02_002_CONTACT）'
    return
  }
  createSaving.value = true
  try {
    const body: Row = {
      title: createForm.title.trim(),
      source: createForm.source.trim(),
      ...(createForm.company.trim() ? { company: createForm.company.trim() } : {}),
      ...(createForm.phone.trim() ? { phone: createForm.phone.trim() } : {}),
      ...(createForm.email.trim() ? { email: createForm.email.trim() } : {}),
      product_ids: createForm.product_ids,
    }
    await ctx.runAction('lead.create', () => crmB2Api.createLead(body), {
      throwOnError: true,
      onSuccess: async () => {
        createOpen.value = false
        ElMessage.success('线索已建档（初态 new / 待分配 pending）；主管分配负责人后进入销售私海并生成首跟待办')
        await loadAll()
      },
    })
  } catch (err) {
    createError.value = err
    if (err instanceof ApiClientError && (err.code === '02_002_MATCH' || err.code === '02_007_CREDIT')) {
      dupSourceLead.value = null
      appealForm.reason = `撞单核验后申请协作/归属核实：拟建客户「${createForm.company || createForm.title}」`
      dupDialogOpen.value = true
    }
  } finally {
    createSaving.value = false
  }
}

async function submitAppeal(kind: 'collaboration' | 'ownership') {
  if (!appealForm.customer_id.trim()) {
    ElMessage.warning('请选择或填写要申请协作/申诉的目标客户 ID（或关联线索 ID）')
    return
  }
  try {
    await ctx.runAction(kind === 'collaboration' ? 'review.collaborationRequest' : 'review.ownershipAppeal', () =>
      kind === 'collaboration'
        ? crmB2Api.collaborationRequest({ customer_id: appealForm.customer_id.trim(), proposed_employee_id: session.me?.employee_id, role: 'collaborator', grants: ['view', 'follow'], reason: appealForm.reason.trim() || '员工撞单申请协作跟进' })
        : crmB2Api.ownershipAppeal({ customer_id: appealForm.customer_id.trim(), proposed_employee_id: session.me?.employee_id, reason: appealForm.reason.trim() || '员工提出归属申诉' }),
      { throwOnError: true },
    )
    ElMessage.success('申请已进入 crm_review 待复核队列，等待主管裁定（申请人本人可在「归属与重复客户处理」查看）')
    dupDialogOpen.value = false
  } catch (err) {
    ElMessage.error(err instanceof Error ? err.message : '申请提交失败')
  }
}

function openEdit(row: Row) {
  editTarget.value = row
  Object.assign(editForm, { company: str(row, 'company'), person: str(row, 'person'), region: str(row, 'region') })
  editError.value = ''
  editOpen.value = true
}

async function submitEdit() {
  if (!editTarget.value) return
  editError.value = ''
  const patch = buildPatchBody(editForm, editTarget.value, ['company', 'person', 'region'])
  if (!patch.ok) {
    editError.value = patch.error || '无变更'
    return
  }
  const row = editTarget.value
  const res = await ctx.runAction('lead.update', () => crmB2Api.patchLead(str(row, 'id'), patch.body, Number(row.row_version || 1)), {
    onSuccess: async () => {
      editOpen.value = false
      await loadAll()
    },
    localBody: patch.body,
    latestLoader: () => listRecords('crm-lead').then((rs) => rs.find((x) => str(x, 'id') === str(row, 'id')) || {}),
    retryTask: (nv) => crmB2Api.patchLead(str(row, 'id'), patch.body, nv),
    fieldLabels: { company: '企业名称', person: '联系人姓名', region: '所在地区' },
  })
  if (res === undefined && ctx.conflict.value) return
}

function openAssign() {
  assignReason.value = '主管分配线索负责人'
  assignEmployeeId.value = ''
  assignError.value = null
  assignResults.value = []
  failedRetryItems.value = []
  assignOpen.value = true
}

async function executeAssign(items: BatchAssignItem[], scope: string) {
  const res = await crmB2Api.batchAssign(items as unknown as Row[], assignReason.value.trim(), scope)
  const fresh = await listRecords('crm-lead').catch(() => leads.value)
  const freshMap = new Map(fresh.map((l) => [str(l, 'id'), l]))
  const summary = buildFailedAssignRetry(items, res, freshMap)
  assignResults.value = summary.results
  failedRetryItems.value = summary.retryItems
  selectedIds.value = summary.failedLeadIds
  await loadAll()
  return summary
}

async function submitAssign(isRetry = false) {
  assignError.value = null
  const targets: BatchAssignItem[] = isRetry
    ? failedRetryItems.value.map((x) => ({ ...x }))
    : selectedRows.value
        .filter((r) => leadMatrix(r).canAssign)
        .map((r) => ({ lead_id: str(r, 'id'), row_version: Number(r.row_version || 1), employee_id: assignEmployeeId.value.trim() }))

  if (!targets.length) {
    assignError.value = new Error('没有符合分配条件的已勾选线索（已转化/已无效/公海池记录不可直接私海分配）')
    return
  }
  if (!isRetry && !assignEmployeeId.value.trim()) {
    assignError.value = new Error('请选择或输入接任人 employee_id')
    return
  }
  if (!assignReason.value.trim()) {
    assignError.value = new Error('分配原因必填（≤500 字）')
    return
  }
  assignSaving.value = true
  try {
    const summary = await ctx.runAction('lead.assign', () =>
      executeAssign(targets, isRetry ? `crm.assign.retry:${crypto.randomUUID()}` : `crm.assign.batch:${targets.map((t) => t.lead_id).join(',')}:${assignEmployeeId.value}`),
      { throwOnError: true },
    )
    if (summary) {
      if (failedRetryItems.value.length) ElMessage.warning(`部分完成：失败 ${failedRetryItems.value.length} 项已保留勾选，可修正后单独重试失败项`)
      else ElMessage.success(`批量分配成功（${summary.results.length} 项全部成功），已启动/保持首跟计时与待办`)
    }
  } catch (err) {
    assignError.value = err
  } finally {
    assignSaving.value = false
  }
}

function openDetail(row: Row) {
  detailLead.value = row
  detailOpen.value = true
}

function openMerge(row: Row) {
  mergeTarget.value = row
  mergeForm.target_lead_id = ''
  mergeForm.reason = ''
  mergeError.value = ''
  mergeOpen.value = true
}

async function submitMerge() {
  mergeError.value = ''
  if (!mergeTarget.value || !mergeForm.target_lead_id) {
    mergeError.value = '请选择要合并到的目标线索（不能与自身相同）'
    return
  }
  if (!mergeForm.reason.trim()) {
    mergeError.value = '合并原因必填（1~500 字）'
    return
  }
  mergeSaving.value = true
  try {
    const sourceId = str(mergeTarget.value, 'id')
    const targetId = mergeForm.target_lead_id
    const ver = Number(mergeTarget.value.row_version || 1)
    await ctx.runAction('lead.merge', () => crmB2Api.mergeLead(sourceId, targetId, mergeForm.reason.trim(), ver), {
      throwOnError: true,
      onSuccess: async () => {
        mergeOpen.value = false
        ElMessage.success('线索合并完成：源线索已标记 merged_to 并退出分配，原咨询与来源记录保留可追溯')
        await loadAll()
      },
    })
  } catch (err) {
    mergeError.value = err instanceof Error ? err.message : String(err)
  } finally {
    mergeSaving.value = false
  }
}

function openLeadAction(row: Row, opt: TransitionOption) {
  actTarget.value = { row, opt }
  actReason.value = opt.reasonDefault || ''
  actInvalidType.value = INVALID_LEAD_REASONS[0]
  actPoolId.value = leadPools.value[0] ? str(leadPools.value[0], 'id') : ''
  actOpen.value = true
}

async function submitLeadAction() {
  if (!actTarget.value) return
  const { row, opt } = actTarget.value
  let finalReason = actReason.value.trim()
  if (opt.ruleId === 'lead.invalidate') {
    if (!finalReason) finalReason = actInvalidType.value
    else finalReason = `${actInvalidType.value}：${finalReason}`
  }
  if (finalReason.length < 1 || finalReason.length > 500) {
    ElMessage.warning('请填写办理原因（1~500 字；判无效必填原因）')
    return
  }
  const body: { reason: string; pool_id?: string } = { reason: finalReason }
  if (opt.bodyKind === 'leadPool' && actPoolId.value) body.pool_id = actPoolId.value

  actSaving.value = true
  try {
    await ctx.runAction(opt.ruleId, () => crmB2Api.leadAction(str(row, 'id'), opt.act, body, Number(row.row_version || 1)), {
      throwOnError: true,
      onSuccess: async () => {
        actOpen.value = false
        ElMessage.success(`${opt.label}成功`)
        await loadAll()
      },
    })
  } catch (err) {
    ElMessage.error(err instanceof Error ? err.message : String(err))
  } finally {
    actSaving.value = false
  }
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="线索池及建档"
      ui-code="UI-02-02"
      description="业务状态（SM0201-1）与归属状态（SM0201-2）独立展示；转交不重置 assigned_at 与首跟/回收时钟；首次真实来源不可改写"
    >
      <template #breadcrumb>员工 PC 后台 / CRM 客户管理 / 线索池及建档</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <ActionButton rule-id="file.export" label="受控导出" plain @click="exportOpen = true" />
        <ActionButton rule-id="lead.assign" label="批量分配 / 转交" plain :disabled-reason="!selectedIds.length ? '请先勾选本页要分配的线索' : ''" test-id="batch-assign-btn" @click="openAssign" />
        <ActionButton rule-id="lead.create" label="新建线索" test-id="create-lead-btn" @click="openCreate" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G09', 'B2-FE-G12', 'B2-FE-G13']" />

    <div class="panel">
      <el-tabs v-model="viewTab" @tab-change="page = 1">
        <el-tab-pane :label="`全部可见（${leads.length}）`" name="all" />
        <el-tab-pane :label="`我的线索（${leads.filter((l) => str(l, 'owner_id') === ownerEmployeeId).length}）`" name="mine" />
        <el-tab-pane :label="`待分配（${leads.filter((l) => str(l, 'assignment') === 'pending').length}）`" name="pending" />
        <el-tab-pane :label="`线索公海（${leads.filter((l) => str(l, 'assignment') === 'pool').length}）`" name="pool" />
        <el-tab-pane :label="`无效线索（${leads.filter((l) => str(l, 'status') === 'invalid').length}）`" name="invalid" />
      </el-tabs>

      <div class="query-bar">
        <el-select v-model="statusFilter" clearable placeholder="按业务状态筛选" class="small" style="width: 165px" @change="page = 1">
          <el-option v-for="s in ['new', 'working', 'valid', 'deferred', 'converted', 'invalid']" :key="s" :label="enumLabel(s)" :value="s" />
        </el-select>
        <el-input v-model="keyword" clearable placeholder="搜索编号 / 标题 / 企业 / 联系人" @input="page = 1" />
        <span class="muted" style="font-size: 12px">视图筛选在前端对已按数据范围裁剪的结果执行（服务端通用列表不支持过滤参数，B2-FE-G12）。</span>
      </div>

      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />
      <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

      <el-table v-if="paged.items.length || loading" :data="paged.items" v-loading="loading" row-key="id" @selection-change="(rows: Row[]) => (selectedIds = rows.map((r) => str(r, 'id')))">
        <el-table-column type="selection" width="42" />
        <el-table-column label="线索编号 / 标题" min-width="200" fixed="left">
          <template #default="{ row }">
            <el-button link type="primary" style="font-weight: 600; padding: 0" @click="openDetail(row)">{{ row.title || row.code }}</el-button>
            <div class="mono muted" style="font-size: 11px">{{ row.code }}</div>
            <el-tag v-if="row.merged_to" size="small" type="info" style="margin-top: 2px">已合并</el-tag>
          </template>
        </el-table-column>
        <el-table-column label="企业 / 联系人" min-width="150">
          <template #default="{ row }">{{ row.company || '—' }} <span class="muted">{{ row.person || '' }}</span></template>
        </el-table-column>
        <el-table-column label="手机（掩码）" width="150"><template #default="{ row }"><RecordField field="mobile" :value="row.mobile" /></template></el-table-column>
        <el-table-column label="邮箱（掩码）" min-width="160"><template #default="{ row }"><RecordField field="email" :value="row.email" /></template></el-table-column>
        <el-table-column label="业务状态" width="110"><template #default="{ row }"><StatusPill :value="row.status" :label="enumLabel(row.status)" /></template></el-table-column>
        <el-table-column label="归属状态" width="110"><template #default="{ row }"><StatusPill :value="row.assignment" :label="enumLabel(row.assignment)" /></template></el-table-column>
        <el-table-column label="首跟 / 回收时钟" min-width="185">
          <template #default="{ row }">
            <div :style="{ color: leadTimers(row, nowMs).firstOverdue ? '#d93026' : 'inherit', fontSize: '12px' }">{{ leadTimers(row, nowMs).firstFollow }}</div>
            <div class="muted" style="font-size: 11px">{{ leadTimers(row, nowMs).reclaim }}</div>
          </template>
        </el-table-column>
        <el-table-column label="首次来源（只读）" width="120"><template #default="{ row }">{{ row.first_source || '—' }}</template></el-table-column>
        <el-table-column label="操作" width="390" fixed="right">
          <template #default="{ row }">
            <div class="actions-row" style="gap: 4px">
              <ActionButton rule-id="lead.update" label="编辑" link @click="openEdit(row)" />
              <ActionButton
                rule-id="lead.convert"
                label="转化"
                link
                :disabled-reason="leadMatrix(row).canConvert ? '' : '需先核实为 valid 有效线索（当前状态：' + enumLabel(row.status) + '）'"
                @click="router.push({ path: '/crm/conversions', query: { lead: str(row, 'id') } })"
              />
              <ActionButton rule-id="lead.merge" label="合并" link :disabled-reason="leadMatrix(row).canMerge ? '' : leadMatrix(row).assignHint" @click="openMerge(row)" />
              <TransitionActionGroup kind="lead" :row="row" @trigger="openLeadAction(row, $event)" />
            </div>
          </template>
        </el-table-column>
      </el-table>

      <EmptyBlock
        v-else
        :filter-empty="Boolean(statusFilter || keyword) || viewTab !== 'all'"
        :description="viewTab === 'pool' ? '公海暂无可领取线索' : '当前数据范围内暂无线索（销售可见本人/协作线索与公海可领 shared 掩码记录；未分配 pending 线索仅主管可见，他人私海不可见）'"
        :can-create="ctx.canDo('lead.create')"
        create-label="新建线索"
        @clear="statusFilter = ''; keyword = ''; viewTab = 'all'"
        @create="openCreate"
      />

      <div v-if="filtered.length" class="pager-bar">
        <el-pagination v-model:current-page="page" v-model:page-size="pageSize" :total="filtered.length" :page-sizes="[20, 40, 50]" layout="total, sizes, prev, pager, next" @size-change="page = 1" />
      </div>
    </div>

    <!-- 新建线索 -->
    <el-dialog v-model="createOpen" title="手工新建线索（API-02-002）" width="600px" style="max-width: calc(100vw - 32px)" data-test="create-lead-dialog">
      <ErrorBanner :error="createError" title="线索未创建（保留已填写的非敏感内容）" @close="createError = null" />
      <div v-if="createPrecheck" class="field-error-msg" role="alert" data-test="lead-create-precheck">{{ createPrecheck }}</div>
      <el-form label-position="top" style="margin-top: 8px" @submit.prevent="submitCreate">
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="线索名称 title（必填）"><el-input v-model="createForm.title" maxlength="200" data-test="lead-title" placeholder="如 某企业 CRM 采购意向" /></el-form-item>
          <el-form-item label="首次来源 source（必填，建档后禁改）" required><el-select v-model="createForm.source" filterable allow-create style="width: 100%" data-test="lead-source"><el-option v-for="s in ['手工录入', '官网表单', '电话咨询', '展会活动', '转介绍', '在线客服', '其他']" :key="s" :label="s" :value="s" /></el-select></el-form-item>
          <el-form-item label="企业名称 company"><el-input v-model="createForm.company" maxlength="180" data-test="lead-company" /></el-form-item>
          <el-form-item label="手机 phone（与邮箱至少一项）"><el-input v-model="createForm.phone" maxlength="32" data-test="lead-phone" placeholder="5~32 位数字/+/-" /></el-form-item>
          <el-form-item label="邮箱 email（与手机至少一项）"><el-input v-model="createForm.email" maxlength="254" data-test="lead-email" placeholder="name@example.com" /></el-form-item>
        </div>
        <el-form-item label="意向产品 product_ids（写入 crm_intent，来自只读产品目录）">
          <el-select v-model="createForm.product_ids" multiple filterable style="width: 100%" data-test="lead-products">
            <el-option v-for="p in products.filter((x) => x.active !== false)" :key="str(p, 'id')" :value="str(p, 'id')" :label="`${str(p, 'name')}（${str(p, 'code')}）`" />
          </el-select>
        </el-form-item>
        <p class="muted" style="font-size: 12px">疑似重复（相同电话/邮箱已有未转化线索或命中已有客户联系方式）时服务端返回 409 <code>02_002_MATCH</code>，不会强行建档，可发起协作申请或归属申诉。</p>
      </el-form>
      <template #footer>
        <el-button :disabled="createSaving" @click="createOpen = false">取消</el-button>
        <ActionButton rule-id="lead.create" label="提交建档" :loading="createSaving" test-id="submit-lead-btn" @click="submitCreate" />
      </template>
    </el-dialog>

    <!-- 撞单提示 + 申请协作/归属申诉 -->
    <el-dialog v-model="dupDialogOpen" title="撞单 / 疑似重复最小提示" width="560px" data-test="lead-dup-dialog">
      <el-alert type="warning" :closable="false" show-icon title="已存在疑似相同身份线索或客户（02_002_MATCH）" description="为保护归属与客户隐私，此处不展示对方完整信用代码、联系方式或内部跟进记录。您可以向主管提交协作申请或归属申诉，由主管裁定后生效。" style="margin-bottom: 14px" />
      <el-form label-position="top">
        <el-form-item label="目标已存在客户 ID（customer_id，须为您可见客户）" required>
          <el-input v-model="appealForm.customer_id" class="mono" placeholder="输入已有客户 UUID，或由主管线下核实后处理" />
        </el-form-item>
        <el-form-item label="申请说明 reason（1~500 字）"><el-input v-model="appealForm.reason" type="textarea" :rows="3" maxlength="500" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="dupDialogOpen = false">关闭</el-button>
        <ActionButton rule-id="review.ownershipAppeal" label="提交归属申诉" plain @click="submitAppeal('ownership')" />
        <ActionButton rule-id="review.collaborationRequest" label="提交协作申请" @click="submitAppeal('collaboration')" />
      </template>
    </el-dialog>

    <!-- 编辑线索 -->
    <el-drawer v-model="editOpen" title="修改线索基础资料（API-02-030）" size="560px">
      <template v-if="editTarget">
        <div class="field-error-msg" v-if="editError" role="alert">{{ editError }}</div>
        <el-alert type="info" :closable="false" show-icon title="字段修改边界（PatchLead DTO）" description="后端仅允许修改 company、person、region 三项；手机号/邮箱/首次来源/业务状态/归属负责人不在 PatchLead 中，禁止假修改。" style="margin-bottom: 14px" />
        <el-form label-position="top">
          <el-form-item label="企业名称 company"><el-input v-model="editForm.company" maxlength="180" data-test="edit-lead-company" /></el-form-item>
          <el-form-item label="联系人姓名 person"><el-input v-model="editForm.person" maxlength="100" data-test="edit-lead-person" /></el-form-item>
          <el-form-item label="地区 region"><el-input v-model="editForm.region" maxlength="100" data-test="edit-lead-region" /></el-form-item>
          <el-form-item label="当前手机（只读掩码）"><RecordField field="mobile" :value="editTarget.mobile" /></el-form-item>
          <el-form-item label="首次来源（只读）"><span>{{ editTarget.first_source }}</span></el-form-item>
          <el-form-item label="row_version"><span class="mono">{{ editTarget.row_version }}</span></el-form-item>
        </el-form>
      </template>
      <template #footer>
        <el-button @click="editOpen = false">取消</el-button>
        <ActionButton rule-id="lead.update" label="保存变更（If-Match）" test-id="submit-lead-edit" @click="submitEdit" />
      </template>
    </el-drawer>

    <!-- 批量分配 -->
    <el-dialog v-model="assignOpen" title="批量分配 / 转交线索（API-02-003）" width="760px" style="max-width: calc(100vw - 32px)" data-test="assign-leads-dialog">
      <ErrorBanner :error="assignError" @close="assignError = null" />
      <el-alert type="info" :closable="false" show-icon title="逐项锁定与部分失败处理" description="服务端逐项校验在职/接单资格与持有上限并返回 results[]；首次分配记录 assigned_at 启动 24h 首跟时钟，后续转交不重置 assigned_at 和首跟时限。部分失败仅保留失败项勾选并重新读取最新 row_version 后重试。" style="margin-bottom: 12px" />
      <p style="font-size: 13px">已勾选 <strong>{{ selectedRows.length }}</strong> 条（仅提交勾选的明确 lead_id 集合，绝不跨页盲选）。</p>
      <el-form label-position="top" @submit.prevent="submitAssign(false)">
        <el-form-item label="接任人 employee_id" required>
          <el-select v-if="assignableEmployeeOptions.length" v-model="assignEmployeeId" filterable allow-create style="width: 100%" data-test="assign-employee-select">
            <el-option v-for="e in assignableEmployeeOptions" :key="str(e, 'id')" :value="str(e, 'id')" :label="`${str(e, 'name') || str(e, 'staff_no')}（${str(e, 'staff_no')} · ${str(e, 'id').slice(0, 8)}…）`" />
          </el-select>
          <el-input v-else v-model="assignEmployeeId" class="mono" placeholder="当前账号无员工目录读权限，输入接任人 employee_id UUID" data-test="assign-employee-input" />
        </el-form-item>
        <el-form-item label="分配原因 reason（≤500 字）" required><el-input v-model="assignReason" type="textarea" :rows="2" maxlength="500" data-test="assign-reason" /></el-form-item>
      </el-form>

      <el-table v-if="assignResults.length" :data="assignResults" size="small" border max-height="260" style="margin-top: 10px">
        <el-table-column label="线索 ID" min-width="200"><template #default="{ row }"><span class="mono">{{ row.id }}</span></template></el-table-column>
        <el-table-column label="结果" width="90"><template #default="{ row }"><el-tag size="small" :type="row.ok ? 'success' : 'danger'">{{ row.ok ? '成功' : '失败' }}</el-tag></template></el-table-column>
        <el-table-column label="错误码" min-width="150"><template #default="{ row }">{{ row.code || '—' }}</template></el-table-column>
      </el-table>

      <template #footer>
        <el-button :disabled="assignSaving" @click="assignOpen = false">关闭</el-button>
        <el-button v-if="failedRetryItems.length" type="warning" plain :loading="assignSaving" data-test="retry-failed-assign-btn" @click="submitAssign(true)">仅重试失败项（{{ failedRetryItems.length }} 项，已刷新版本号）</el-button>
        <ActionButton rule-id="lead.assign" label="提交分配批次" :loading="assignSaving" test-id="submit-assign-btn" @click="submitAssign(false)" />
      </template>
    </el-dialog>

    <!-- 线索合并 -->
    <el-dialog v-model="mergeOpen" title="合并线索（POST /staff/leads/{id}/merge）" width="560px">
      <el-alert type="warning" :closable="false" show-icon title="合并可追溯说明（服务端实现口径）" description="后端 merge_lead 将源线索写 merged_to 目标并置 status=invalid（移出分配并关闭其 open 待办），保留原咨询、来源与归属流水可追溯；不是物理删除。" style="margin-bottom: 12px" />
      <p style="font-size: 13px">源线索（被合并）：<strong>{{ mergeTarget?.code }} · {{ mergeTarget?.title }}</strong></p>
      <div v-if="mergeError" class="field-error-msg" role="alert">{{ mergeError }}</div>
      <el-form label-position="top" @submit.prevent="submitMerge">
        <el-form-item label="目标线索 target_lead_id（合并后保留）" required>
          <el-select v-model="mergeForm.target_lead_id" filterable style="width: 100%" data-test="merge-target-select">
            <el-option v-for="l in nonTerminalLeads" :key="str(l, 'id')" :value="str(l, 'id')" :label="`${str(l, 'code')} · ${str(l, 'title')}（${enumLabel(l.status)}）`" />
          </el-select>
        </el-form-item>
        <el-form-item label="合并原因 reason（1~500 字）" required><el-input v-model="mergeForm.reason" type="textarea" :rows="3" maxlength="500" data-test="merge-reason" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="mergeOpen = false">取消</el-button>
        <ActionButton rule-id="lead.merge" label="确认合并" :loading="mergeSaving" test-id="submit-merge-btn" @click="submitMerge" />
      </template>
    </el-dialog>

    <!-- 线索状态流转 -->
    <el-dialog v-model="actOpen" :title="`线索操作 · ${actTarget?.opt.label || ''}`" width="520px">
      <p class="mono muted" style="font-size: 12px">{{ actTarget?.row.code }} · 当前 {{ actTarget?.row.status }} / {{ actTarget?.row.assignment }} · 动作码 {{ actTarget?.opt.act }} · If-Match=v{{ actTarget?.row.row_version }}</p>
      <el-form label-position="top" @submit.prevent="submitLeadAction">
        <el-form-item v-if="actTarget?.opt.ruleId === 'lead.invalidate'" label="无效原因类别（必选）" required>
          <el-select v-model="actInvalidType" style="width: 100%" data-test="lead-invalid-category">
            <el-option v-for="r in INVALID_LEAD_REASONS" :key="r" :label="r" :value="r" />
          </el-select>
        </el-form-item>
        <el-form-item label="办理原因 reason（1~500 字）" :required="true">
          <el-input v-model="actReason" type="textarea" :rows="3" maxlength="500" show-word-limit data-test="lead-act-reason" :placeholder="actTarget?.opt.ruleId === 'lead.invalidate' ? '补充无效事实依据（与所选原因一并写入 invalid_reason）' : '填写操作依据'" />
        </el-form-item>
        <el-form-item v-if="actTarget?.opt.bodyKind === 'leadPool'" label="目标公海池（可选；留空由服务端选默认启用线索池）">
          <el-select v-model="actPoolId" clearable style="width: 100%">
            <el-option v-for="p in leadPools" :key="str(p, 'id')" :value="str(p, 'id')" :label="str(p, 'name') || str(p, 'code')" />
          </el-select>
          <div class="muted" style="font-size: 12px">保护期内的线索服务端拒绝入池（409 02_038_PROTECTED）。</div>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="actSaving" @click="actOpen = false">取消</el-button>
        <el-button :type="actTarget?.opt.danger ? 'danger' : 'primary'" :loading="actSaving" data-test="submit-lead-act" @click="submitLeadAction">确认执行</el-button>
      </template>
    </el-dialog>

    <!-- 线索详情抽屉 -->
    <el-drawer v-model="detailOpen" :title="`线索详情 · ${str(detailLead, 'code')}`" size="700px">
      <template v-if="detailLead">
        <div class="actions-row" style="margin-bottom: 12px">
          <StatusPill :value="detailLead.status" :label="`业务：${enumLabel(detailLead.status)}`" />
          <StatusPill :value="detailLead.assignment" :label="`归属：${enumLabel(detailLead.assignment)}`" />
          <ActionButton rule-id="lead.update" label="写跟进（跳跟进页）" plain @click="router.push({ path: '/crm/follows', query: { lead: str(detailLead, 'id'), create: '1' } })" />
        </div>
        <el-descriptions :column="2" border size="small">
          <el-descriptions-item label="企业">{{ detailLead.company || '—' }}</el-descriptions-item>
          <el-descriptions-item label="联系人">{{ detailLead.person || '—' }}</el-descriptions-item>
          <el-descriptions-item label="手机"><RecordField field="mobile" :value="detailLead.mobile" /></el-descriptions-item>
          <el-descriptions-item label="邮箱"><RecordField field="email" :value="detailLead.email" /></el-descriptions-item>
          <el-descriptions-item label="首次来源">{{ detailLead.first_source }}</el-descriptions-item>
          <el-descriptions-item label="负责人">{{ detailLead.owner_id || '未分配' }}</el-descriptions-item>
          <el-descriptions-item label="首次分配时间">{{ formatDateTime(str(detailLead, 'assigned_at')) }}</el-descriptions-item>
          <el-descriptions-item label="首次真实尝试">{{ formatDateTime(str(detailLead, 'first_attempt_at')) }}</el-descriptions-item>
          <el-descriptions-item label="首次有效响应">{{ formatDateTime(str(detailLead, 'first_response_at')) }}</el-descriptions-item>
          <el-descriptions-item label="下次跟进">{{ formatDateTime(str(detailLead, 'next_due_at')) }}</el-descriptions-item>
          <el-descriptions-item v-if="detailLead.invalid_reason" label="无效原因" :span="2">{{ detailLead.invalid_reason }}</el-descriptions-item>
        </el-descriptions>

        <el-divider content-position="left">意向产品（crm_intent 只读；手工增删接口未开放 TBD-22）</el-divider>
        <p style="font-size: 13px">
          {{ intents.filter((it) => str(it, 'lead_id') === str(detailLead, 'id')).map((it) => str(products.find((p) => str(p, 'id') === str(it, 'product_id')) || {}, 'name') || str(it, 'product_id').slice(0, 8)).join('、') || '暂无意向产品记录' }}
        </p>

        <el-divider content-position="left">跟进时间线（真实 crm_follow 回读）</el-divider>
        <div v-for="f in follows.filter((x) => str(x, 'lead_id') === str(detailLead, 'id'))" :key="str(f, 'id')" class="follow-item">
          <div class="actions-row" style="font-size: 12px">
            <strong>{{ enumLabel(f.method) }} · {{ f.outcome }}</strong>
            <el-tag size="small" :type="f.is_valid ? 'success' : 'info'">{{ f.is_valid ? '有效沟通' : '未计有效沟通' }}</el-tag>
            <el-tag size="small" effect="plain">{{ f.actual_attempt ? '真实尝试' : '非外呼尝试' }}</el-tag>
          </div>
          <div style="font-size: 13px; margin-top: 4px; white-space: pre-wrap">{{ f.body }}</div>
          <div class="muted" style="font-size: 11px">发生 {{ formatDateTime(str(f, 'happened_at')) }} · 录入 {{ formatDateTime(str(f, 'created_at')) }}</div>
        </div>
        <EmptyBlock v-if="!follows.some((x) => str(x, 'lead_id') === str(detailLead, 'id'))" description="暂无跟进记录，写第一条实际跟进记录 24h 首跟动作" />
      </template>
    </el-drawer>

    <ExportCsvDialog v-model="exportOpen" object-type="crm-lead" object-label="销售线索" />
  </div>
</template>

<style scoped>
.follow-item {
  border-bottom: 1px solid #eef2f7;
  padding: 10px 0;
}
</style>
