<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import P4ProjectBar from '@/components/p4/P4ProjectBar.vue'
import P4ActionDialog, { type P4ActionPayload } from '@/components/p4/P4ActionDialog.vue'
import P4DeferredCard from '@/components/p4/P4DeferredCard.vue'
import { useSessionStore } from '@/stores/session'
import { useP4Context } from '@/composables/p4Context'
import { useP4Project } from '@/composables/p4Project'
import { pmApi } from '@/lib/apiProject'
import { str, type Row } from '@/lib/b2Types'
import {
  CT05_NOTE,
  PROJECT_SCOPE_NOTE,
  PROJECT_STATUS_OPTIONS,
  buildCreateProjectBody,
  buildPatchProjectBody,
  buildProjectActionBody,
  buildTemplateBody,
  describeProjectError,
  dirtyFields,
  isMaskedField,
  pmText,
  pmTone,
  projectActions,
  projectErrText,
  projectEventKindLabel,
  projectLabel,
  templateActions,
  templateActiveLabel,
  type ProjectActionOption,
} from '@/lib/projectLogic'

const session = useSessionStore()
const ctx = useP4Context()
const pctx = useP4Project()

const denied = computed(() => !session.can('API-04-059'))
const filters = reactive({ contractId: '', customerId: '', status: '' })
const items = ref<Row[]>([])
const hasMore = ref(false)
const nextCursor = ref<string | null>(null)
const loading = ref(false)
const loadedOnce = ref(false)
const listError = ref<unknown>(null)

const scopes = ref<Row[]>([])
const members = ref<Row[]>([])
const events = ref<Row[]>([])
const subLoading = ref(false)

// 新建项目
const createVisible = ref(false)
const createError = ref('')
const creating = ref(false)
const newProject = reactive({
  contractId: '',
  name: '',
  managerId: '',
  target: '',
  planStart: '',
  planEnd: '',
  earlyApprovalId: '',
})
const newScopes = ref<Array<{ lineId: string; quantity: string; scope: string }>>([{ lineId: '', quantity: '1', scope: '' }])

// 项目模板
const templates = ref<Row[]>([])
const templateVisible = ref(false)
const templateError = ref('')
const savingTemplate = ref(false)
const newTemplate = reactive({ code: '', name: '', phasesText: '', durationDays: '30', tasksText: '', acceptanceText: '' })
const tplAction = reactive({ visible: false, option: null as ProjectActionOption | null, row: null as Row | null })

// 项目资料修改
const patchForm = reactive({ name: '', planStart: '', planEnd: '' })
const patchError = ref('')
const savingPatch = ref(false)

// 项目动作
const actionDialog = reactive({ visible: false, option: null as ProjectActionOption | null })

const canCreateProject = () => ctx.canDo('pm.project.create')
const canCreateTemplate = () => ctx.canDo('pm.template.create')
const canListTemplates = () => session.can('API-04-062')
const canAddChild = computed(() => {
  const p = pctx.project.value
  return Boolean(p && !['archived', 'ended'].includes(str(p, 'status')))
})
const projectActionOptions = computed<ProjectActionOption[]>(() => (pctx.project.value ? projectActions(pctx.project.value) : []))
const patchLockedReason = computed(() => {
  const p = pctx.project.value
  if (!p) return '未选择项目'
  if (!ctx.canDo('pm.project.update')) return ctx.decisionOf('pm.project.update').reason
  if (!['draft', 'planned'].includes(str(p, 'status'))) return '项目资料已冻结（409 04_020_LOCKED）：仅立项/计划阶段可修改基础资料'
  if (isMaskedField(p.name)) return '项目名称按字段权限掩码，禁止回填修改'
  return ''
})

function projectQuery(cursor?: string | null): Record<string, string | number> {
  const q: Record<string, string | number> = { limit: 20 }
  if (filters.contractId.trim()) q.contract_id = filters.contractId.trim()
  if (filters.customerId.trim()) q.customer_id = filters.customerId.trim()
  if (filters.status) q.status = filters.status
  if (cursor) q.cursor = cursor
  return q
}

async function loadProjects(reset = true): Promise<void> {
  if (denied.value) {
    items.value = []
    return
  }
  loading.value = true
  listError.value = null
  try {
    const res = await pmApi.listProjects(projectQuery(reset ? null : nextCursor.value))
    items.value = reset ? res.items : [...items.value, ...res.items]
    hasMore.value = res.hasMore
    nextCursor.value = res.nextCursor
    loadedOnce.value = true
  } catch (err) {
    listError.value = err
    if (reset) items.value = []
  } finally {
    loading.value = false
  }
}

async function loadMore(): Promise<void> {
  if (!hasMore.value || loading.value) return
  await loadProjects(false)
}

function resetFilters(): void {
  filters.contractId = ''
  filters.customerId = ''
  filters.status = ''
  void loadProjects(true)
}

async function loadTemplates(): Promise<void> {
  if (!canListTemplates()) {
    templates.value = []
    return
  }
  try {
    const res = await pmApi.listTemplates({ limit: 50 })
    templates.value = res.items
  } catch {
    templates.value = []
  }
}

async function loadSubResources(): Promise<void> {
  const pid = pctx.projectId.value
  scopes.value = []
  members.value = []
  events.value = []
  if (!pid) return
  subLoading.value = true
  try {
    if (session.can('API-04-060')) scopes.value = (await pmApi.listScopes({ project_id: pid, limit: 50 })).items
    if (session.can('API-04-061')) members.value = (await pmApi.listMembers({ project_id: pid, limit: 50 })).items
    if (session.can('API-04-075')) events.value = (await pmApi.listEvents({ project_id: pid, limit: 30 })).items
  } catch {
    // 子列表失败不阻断主流程；权限与错误由服务端判
  } finally {
    subLoading.value = false
  }
}

function applyPatchForm(): void {
  const p = pctx.project.value
  patchForm.name = p ? str(p, 'name') : ''
  patchForm.planStart = p ? str(p, 'plan_start').slice(0, 10) : ''
  patchForm.planEnd = p ? str(p, 'plan_end').slice(0, 10) : ''
  patchError.value = ''
}

async function refreshAll(): Promise<void> {
  await pctx.refreshProject()
  await loadProjects(true)
  await loadSubResources()
}

function openCreateProject(): void {
  if (!canCreateProject()) {
    ElMessage.warning(ctx.decisionOf('pm.project.create').reason)
    return
  }
  createError.value = ''
  newProject.contractId = ''
  newProject.name = ''
  newProject.managerId = ''
  newProject.target = ''
  newProject.planStart = ''
  newProject.planEnd = ''
  newProject.earlyApprovalId = ''
  newScopes.value = [{ lineId: '', quantity: '1', scope: '' }]
  createVisible.value = true
}

function addScopeRow(): void {
  newScopes.value = [...newScopes.value, { lineId: '', quantity: '1', scope: '' }]
}

function removeScopeRow(index: number): void {
  if (newScopes.value.length <= 1) return
  newScopes.value = newScopes.value.filter((_, i) => i !== index)
}

async function submitCreateProject(): Promise<void> {
  createError.value = ''
  const built = buildCreateProjectBody({
    contractId: newProject.contractId,
    name: newProject.name,
    managerId: newProject.managerId,
    target: newProject.target,
    planStart: newProject.planStart,
    planEnd: newProject.planEnd,
    scopes: newScopes.value.map((s) => ({ lineId: s.lineId, quantity: s.quantity, scope: s.scope })),
    earlyApprovalId: newProject.earlyApprovalId,
  })
  if (!built.ok) {
    createError.value = built.error || '表单校验未通过'
    return
  }
  creating.value = true
  try {
    const res = await ctx.runWrite<Row>({
      ruleId: 'pm.project.create',
      resource: 'pm-project',
      id: '',
      row: { row_version: 1 },
      send: () => pmApi.createProject(built.body),
      successText: '立项成功：已领取项目类履约待办并登记项目经理成员',
      throwOnError: true,
    })
    createVisible.value = false
    await pctx.loadProjects()
    await loadProjects(true)
    const newId = res ? str(res, 'project_id') : ''
    if (newId) {
      pctx.pickProject(newId)
      await pctx.selectProject(newId)
      await loadSubResources()
    }
  } catch (err) {
    createError.value = describeProjectError(err as { status?: number; code?: string; message?: string })
  } finally {
    creating.value = false
  }
}

function openTemplateDialog(): void {
  if (!canCreateTemplate()) {
    ElMessage.warning(ctx.decisionOf('pm.template.create').reason)
    return
  }
  templateError.value = ''
  newTemplate.code = ''
  newTemplate.name = ''
  newTemplate.phasesText = ''
  newTemplate.durationDays = '30'
  newTemplate.tasksText = ''
  newTemplate.acceptanceText = ''
  templateVisible.value = true
}

async function submitTemplate(): Promise<void> {
  templateError.value = ''
  const built = buildTemplateBody({
    code: newTemplate.code,
    name: newTemplate.name,
    phasesText: newTemplate.phasesText,
    durationDays: newTemplate.durationDays,
    tasksText: newTemplate.tasksText,
    acceptanceText: newTemplate.acceptanceText,
  })
  if (!built.ok) {
    templateError.value = built.error || '表单校验未通过'
    return
  }
  savingTemplate.value = true
  try {
    await ctx.runWrite<Row>({
      ruleId: 'pm.template.create',
      resource: 'pm-template',
      id: '',
      row: { row_version: 1 },
      send: () => pmApi.createTemplate(built.body),
      successText: '项目模板已登记（初态停用，启用后开放新项目引用）',
      throwOnError: true,
    })
    templateVisible.value = false
    await loadTemplates()
  } catch (err) {
    templateError.value = describeProjectError(err as { status?: number; code?: string; message?: string })
  } finally {
    savingTemplate.value = false
  }
}

function openTemplateAction(row: Row): void {
  const opts = templateActions(row)
  const opt = opts[0]
  if (!opt) return
  if (!ctx.canDo(opt.ruleId)) {
    ElMessage.warning(ctx.decisionOf(opt.ruleId).reason)
    return
  }
  tplAction.row = row
  tplAction.option = opt
  tplAction.visible = true
}

async function submitTemplateAction(payload: P4ActionPayload): Promise<void> {
  const opt = tplAction.option
  const row = tplAction.row
  if (!opt || !row) return
  const built = buildProjectActionBody({ reason: payload.reason, evidenceText: payload.evidence_ids.join(','), approvalId: payload.approval_id || '' })
  if (!built.ok) throw new Error(built.error || '表单校验未通过')
  const id = str(row, 'id')
  const res = await ctx.runWrite<Row>({
    ruleId: opt.ruleId,
    resource: 'pm-template',
    id,
    row,
    localBody: { active: row.active, name: row.name },
    labels: { active: '启用状态 active', name: '模板名称 name' },
    send: (version) => pmApi.transition('pm-template', id, opt.act, built.body, version),
    successText: `${opt.label}成功（SM0404-1 ${opt.act}）`,
    throwOnError: true,
    onSuccess: () => loadTemplates(),
  })
  if (res === undefined) throw new Error('__P4_VERSION_HANDLED__')
}

function openProjectAction(option: ProjectActionOption): void {
  if (!pctx.project.value) return
  if (!ctx.canDo(option.ruleId)) {
    ElMessage.warning(ctx.decisionOf(option.ruleId).reason)
    return
  }
  actionDialog.option = option
  actionDialog.visible = true
}

async function submitProjectAction(payload: P4ActionPayload): Promise<void> {
  const option = actionDialog.option
  const p = pctx.project.value
  if (!option || !p) return
  const built = buildProjectActionBody({
    reason: payload.reason,
    evidenceText: payload.evidence_ids.join(','),
    approvalId: payload.approval_id || '',
    until: payload.until || '',
    conclusion: payload.conclusion || '',
  })
  if (!built.ok) throw new Error(built.error || '表单校验未通过')
  const id = str(p, 'id')
  const res = await ctx.runWrite<Row>({
    ruleId: option.ruleId,
    resource: 'pm-project',
    id,
    row: p,
    localBody: { status: p.status, name: p.name, plan_start: p.plan_start, plan_end: p.plan_end },
    labels: { status: '项目状态 status', name: '项目名称 name', plan_start: '计划开始', plan_end: '计划结束' },
    send: (version) => pmApi.transition('pm-project', id, option.act, built.body, version),
    successText: `${option.label}成功（SM0401-1 ${option.act}）`,
    throwOnError: true,
    onSuccess: refreshAll,
  })
  if (res === undefined) throw new Error('__P4_VERSION_HANDLED__')
}

async function savePatch(): Promise<void> {
  patchError.value = ''
  const p = pctx.project.value
  if (!p) return
  if (patchLockedReason.value) {
    patchError.value = patchLockedReason.value
    return
  }
  const original: Row = { name: str(p, 'name'), plan_start: str(p, 'plan_start').slice(0, 10), plan_end: str(p, 'plan_end').slice(0, 10) }
  const changed = dirtyFields(
    original,
    { name: patchForm.name, plan_start: patchForm.planStart, plan_end: patchForm.planEnd },
    ['name', 'plan_start', 'plan_end'],
  )
  const built = buildPatchProjectBody({
    name: 'name' in changed ? String(changed.name) : undefined,
    planStart: 'plan_start' in changed ? String(changed.plan_start) : undefined,
    planEnd: 'plan_end' in changed ? String(changed.plan_end) : undefined,
  })
  if (!built.ok) {
    patchError.value = built.error || '表单校验未通过'
    return
  }
  savingPatch.value = true
  try {
    const id = str(p, 'id')
    const res = await ctx.runWrite<Row>({
      ruleId: 'pm.project.update',
      resource: 'pm-project',
      id,
      row: p,
      localBody: original,
      labels: { name: '项目名称', plan_start: '计划开始', plan_end: '计划结束' },
      send: (version) => pmApi.patchProject(id, built.body, version),
      successText: '项目基础资料已保存（仅提交变更字段，状态/归属/冻结字段不可直改）',
      throwOnError: true,
      onSuccess: async () => {
        await refreshAll()
      },
    })
    if (res === undefined) throw new Error('__P4_VERSION_HANDLED__')
  } catch (err) {
    if (err instanceof Error && err.message === '__P4_VERSION_HANDLED__') return
    patchError.value = projectErrText(err)
  } finally {
    savingPatch.value = false
  }
}

watch(
  () => pctx.projectId.value,
  () => {
    applyPatchForm()
    void loadSubResources()
  },
)

onMounted(async () => {
  await loadTemplates()
  await pctx.initProject()
  applyPatchForm()
  await loadProjects(true)
  await loadSubResources()
})
</script>

<template>
  <div class="p4-page">
    <PageHeader
      title="项目立项与概览"
      ui-code="UI-04-01"
      description="项目列表、按合同立项、合同分配与成员动态；项目状态机 SM0401-1、模板 SM0404-1；提前开工与首款只写事实（CT-05）"
      extra-meta="REQ-04-2.1 / API-04-001/019/020/022～031/059～062/075/077～080/093"
    />

    <el-alert v-if="denied" type="error" :closable="false" show-icon data-test="p4-projects-denied" title="当前账号无交付项目列表访问权限（API-04-059），未发起任何业务请求。" />

    <VersionConflictCard v-if="ctx.conflict.value" :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

    <P4ProjectBar
      :projects="pctx.projects.value"
      :project-id="pctx.projectId.value"
      :project="pctx.project.value"
      :loading="pctx.loadingProject.value"
      :can-list="pctx.canListProjects()"
      :can-read="pctx.canReadProject()"
      :project-error="pctx.projectError.value"
      @update:project-id="pctx.pickProject"
      @refresh="refreshAll"
    />

    <el-row :gutter="12">
      <el-col :xs="24" :lg="14">
        <el-card shadow="never" style="margin-bottom: 12px">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>交付项目列表（API-04-059/077）</strong>
              <el-button type="primary" size="small" :disabled="!canCreateProject()" data-test="p4-open-create" @click="openCreateProject">
                按合同立项（API-04-001）
              </el-button>
            </div>
          </template>
          <div v-if="!canCreateProject()" class="b3-inline-reason" data-test="p4-create-disabled-reason">{{ ctx.decisionOf('pm.project.create').reason }}</div>
          <div class="b3-filters">
            <el-input v-model="filters.contractId" placeholder="主合同 contract_id" class="mono" data-test="p4-filter-contract" style="width: 220px" />
            <el-input v-model="filters.customerId" placeholder="客户 customer_id" class="mono" data-test="p4-filter-customer" style="width: 200px" />
            <el-select v-model="filters.status" clearable placeholder="状态" data-test="p4-filter-status" style="width: 130px">
              <el-option v-for="o in PROJECT_STATUS_OPTIONS" :key="o.value" :label="`${o.label}（${o.value}）`" :value="o.value" />
            </el-select>
            <el-button type="primary" data-test="p4-projects-search" @click="loadProjects(true)">查询</el-button>
            <el-button data-test="p4-projects-reset" @click="resetFilters">重置筛选</el-button>
          </div>
          <el-alert v-if="listError" type="error" :closable="false" show-icon :title="projectErrText(listError)" style="margin-top: 10px" data-test="p4-projects-error" />
          <el-table v-loading="loading" :data="items" size="small" border data-test="p4-projects-table" style="margin-top: 10px">
            <el-table-column label="项目号" min-width="150"><template #default="{ row }"><span class="mono">{{ pmText(row.project_no) }}</span></template></el-table-column>
            <el-table-column label="项目名称" min-width="160"><template #default="{ row }">{{ pmText(row.name) }}</template></el-table-column>
            <el-table-column label="状态" width="90">
              <template #default="{ row }"><el-tag size="small" :type="pmTone(row.status)">{{ projectLabel(row.status) }}</el-tag></template>
            </el-table-column>
            <el-table-column label="版本" width="70"><template #default="{ row }"><span class="mono">v{{ pmText(row.row_version) }}</span></template></el-table-column>
            <el-table-column label="更新时间" min-width="170"><template #default="{ row }">{{ pmText(row.updated_at) }}</template></el-table-column>
            <el-table-column label="操作" width="100">
              <template #default="{ row }">
                <el-button size="small" type="primary" link :data-test="`p4-open-${row.id}`" @click="pctx.pickProject(String(row.id))">查看详情</el-button>
              </template>
            </el-table-column>
          </el-table>
          <EmptyBlock
            v-if="loadedOnce && !items.length && !loading"
            :filter-empty="Boolean(filters.contractId || filters.customerId || filters.status)"
            description="暂无可见交付项目"
            @clear="resetFilters"
          />
          <div v-if="hasMore" style="margin-top: 10px; text-align: center">
            <el-button :loading="loading" data-test="p4-projects-more" @click="loadMore">加载更多</el-button>
          </div>
        </el-card>

        <el-card v-if="pctx.project.value" shadow="never" style="margin-bottom: 12px" data-test="p4-project-detail-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>项目状态机动作（SM0401-1，真实状态边与精确动作码）</strong>
              <span class="muted" style="font-size: 12px">{{ CT05_NOTE }}</span>
            </div>
          </template>
          <div class="actions-row" style="flex-wrap: wrap">
            <div v-for="opt in projectActionOptions" :key="opt.act" class="p4-action-cell">
              <el-button
                size="small"
                :type="opt.danger ? 'danger' : 'primary'"
                :disabled="!ctx.canDo(opt.ruleId) || Boolean(opt.disabledReason)"
                :data-test="`p4-project-action-${opt.act}`"
                @click="openProjectAction(opt)"
              >
                {{ opt.label }}（{{ opt.act }}）
              </el-button>
              <div v-if="!ctx.canDo(opt.ruleId)" class="b3-inline-reason" :data-test="`p4-action-denied-${opt.act}`">{{ ctx.decisionOf(opt.ruleId).reason }}</div>
              <div v-else-if="opt.disabledReason" class="b3-inline-reason" :data-test="`p4-action-reason-${opt.act}`">{{ opt.disabledReason }}</div>
            </div>
            <span v-if="!projectActionOptions.length" class="muted" data-test="p4-project-no-actions">当前状态无可用人工动作（终态或只读范围）。</span>
          </div>
        </el-card>

        <el-card v-if="pctx.project.value" shadow="never" style="margin-bottom: 12px" data-test="p4-patch-card">
          <template #header><strong>修改项目基础资料（API-04-020，仅提交脏字段；冻结阶段 409 04_020_LOCKED）</strong></template>
          <el-alert v-if="patchError" type="error" :closable="false" show-icon :title="patchError" style="margin-bottom: 10px" data-test="p4-patch-error" />
          <div v-if="patchLockedReason" class="b3-inline-reason" data-test="p4-patch-locked">{{ patchLockedReason }}</div>
          <el-form label-position="top">
            <el-row :gutter="10">
              <el-col :xs="24" :md="10">
                <el-form-item label="项目名称 name（≤180 字）">
                  <el-input v-model="patchForm.name" :disabled="Boolean(patchLockedReason)" maxlength="180" data-test="p4-patch-name" />
                </el-form-item>
              </el-col>
              <el-col :xs="12" :md="7">
                <el-form-item label="计划开始 plan_start">
                  <el-input v-model="patchForm.planStart" :disabled="Boolean(patchLockedReason)" placeholder="YYYY-MM-DD" data-test="p4-patch-start" />
                </el-form-item>
              </el-col>
              <el-col :xs="12" :md="7">
                <el-form-item label="计划结束 plan_end">
                  <el-input v-model="patchForm.planEnd" :disabled="Boolean(patchLockedReason)" placeholder="YYYY-MM-DD" data-test="p4-patch-end" />
                </el-form-item>
              </el-col>
            </el-row>
            <el-button type="primary" :loading="savingPatch" :disabled="Boolean(patchLockedReason)" data-test="p4-patch-save" @click="savePatch">
              保存基础资料（API-04-020）
            </el-button>
            <span class="muted" style="font-size: 12px; margin-left: 8px">掩码字段禁止回填；未改动字段不提交。</span>
          </el-form>
        </el-card>
      </el-col>

      <el-col :xs="24" :lg="10">
        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-template-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>项目模板（API-04-062/080；登记 019；SM0404-1 启停 030/031）</strong>
              <el-button type="primary" size="small" :disabled="!canCreateTemplate()" data-test="p4-open-template" @click="openTemplateDialog">
                新建模板（API-04-019）
              </el-button>
            </div>
          </template>
          <el-alert v-if="!canCreateTemplate()" type="info" :closable="false" :title="ctx.decisionOf('pm.template.create').reason" style="margin-bottom: 8px" data-test="p4-template-disabled-reason" />
          <el-table :data="templates" size="small" border data-test="p4-templates-table">
            <el-table-column label="模板号" min-width="110"><template #default="{ row }"><span class="mono">{{ pmText(row.code) }}</span></template></el-table-column>
            <el-table-column label="版次" width="60"><template #default="{ row }">v{{ pmText(row.revision) }}</template></el-table-column>
            <el-table-column label="名称" min-width="120"><template #default="{ row }">{{ pmText(row.name) }}</template></el-table-column>
            <el-table-column label="状态" width="80">
              <template #default="{ row }"><el-tag size="small" :type="row.active ? 'success' : 'info'">{{ templateActiveLabel(row.active) }}</el-tag></template>
            </el-table-column>
            <el-table-column label="操作" width="100">
              <template #default="{ row }">
                <el-button
                  v-for="opt in templateActions(row)"
                  :key="opt.act"
                  size="small"
                  :type="opt.danger ? 'danger' : 'primary'"
                  link
                  :disabled="!ctx.canDo(opt.ruleId)"
                  :data-test="`p4-template-action-${opt.act}-${row.id}`"
                  @click="openTemplateAction(row)"
                >
                  {{ opt.label }}
                </el-button>
              </template>
            </el-table-column>
          </el-table>
          <div v-if="!templates.length" class="muted" style="font-size: 12px; margin-top: 6px">暂无可见模板（需 API-04-062 列表权限）。</div>
        </el-card>

        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-scope-card">
          <template #header><strong>项目标的分配（API-04-060，累计分配不超合同数量）</strong></template>
          <div class="muted" style="font-size: 12px; margin-bottom: 6px">{{ PROJECT_SCOPE_NOTE }}</div>
          <el-table v-loading="subLoading" :data="scopes" size="small" border data-test="p4-scopes-table">
            <el-table-column label="标的 line_id" min-width="200"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ pmText(row.line_id) }}</span></template></el-table-column>
            <el-table-column label="版本" width="70"><template #default="{ row }"><span class="mono">v{{ pmText(row.row_version) }}</span></template></el-table-column>
            <el-table-column label="更新时间" min-width="150"><template #default="{ row }">{{ pmText(row.updated_at) }}</template></el-table-column>
          </el-table>
          <div v-if="!scopes.length" class="muted" style="font-size: 12px; margin-top: 6px">暂无标的分配记录或缺少 API-04-060 权限。</div>
        </el-card>

        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-member-card">
          <template #header><strong>项目成员（API-04-061；pm_member 无写接口 B3-D-18）</strong></template>
          <el-table :data="members" size="small" border data-test="p4-members-table">
            <el-table-column label="成员 id" min-width="190"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ pmText(row.id) }}</span></template></el-table-column>
            <el-table-column label="生效" min-width="150"><template #default="{ row }">{{ pmText(row.starts_at) }}</template></el-table-column>
            <el-table-column label="撤权" min-width="150"><template #default="{ row }">{{ pmText(row.ends_at) }}</template></el-table-column>
          </el-table>
          <div v-if="!members.length" class="muted" style="font-size: 12px; margin-top: 6px">暂无成员记录或缺少 API-04-061 权限。</div>
        </el-card>

        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-event-card">
          <template #header><strong>项目动态（API-04-075/093；发布无接口 B3-D-30）</strong></template>
          <el-table :data="events" size="small" border data-test="p4-events-table">
            <el-table-column label="事件类型" min-width="180"><template #default="{ row }">{{ projectEventKindLabel(row.kind) }}</template></el-table-column>
            <el-table-column label="更新时间" min-width="160"><template #default="{ row }">{{ pmText(row.updated_at) }}</template></el-table-column>
          </el-table>
          <div v-if="!events.length" class="muted" style="font-size: 12px; margin-top: 6px">暂无动态或缺少 API-04-075 权限。</div>
        </el-card>
      </el-col>
    </el-row>

    <P4DeferredCard />

    <el-dialog v-model="createVisible" title="按合同立项（API-04-001）" width="720px" style="max-width: calc(100vw - 32px)" :close-on-click-modal="false">
      <el-alert v-if="createError" type="error" :closable="false" show-icon :title="createError" style="margin-bottom: 10px" data-test="p4-new-error" />
      <el-alert type="info" :closable="false" show-icon :title="`${PROJECT_SCOPE_NOTE} 未生效合同须提供已通过的提前开工批准（CT-05）。`" style="margin-bottom: 10px" />
      <el-form label-position="top">
        <el-row :gutter="10">
          <el-col :xs="24" :md="12">
            <el-form-item label="主合同 contract_id（须生效或带提前开工批准）" required>
              <el-input v-model="newProject.contractId" class="mono" placeholder="ct_contract UUID" data-test="p4-new-contract" />
            </el-form-item>
          </el-col>
          <el-col :xs="24" :md="12">
            <el-form-item label="项目名称 name（≤180 字）" required>
              <el-input v-model="newProject.name" maxlength="180" data-test="p4-new-name" />
            </el-form-item>
          </el-col>
          <el-col :xs="24" :md="12">
            <el-form-item label="项目经理 manager_id（员工 UUID）" required>
              <el-input v-model="newProject.managerId" class="mono" placeholder="org_employee UUID" data-test="p4-new-manager" />
            </el-form-item>
          </el-col>
          <el-col :xs="12" :md="6">
            <el-form-item label="计划开始 plan_start" required>
              <el-input v-model="newProject.planStart" placeholder="YYYY-MM-DD" data-test="p4-new-start" />
            </el-form-item>
          </el-col>
          <el-col :xs="12" :md="6">
            <el-form-item label="计划结束 plan_end" required>
              <el-input v-model="newProject.planEnd" placeholder="YYYY-MM-DD" data-test="p4-new-end" />
            </el-form-item>
          </el-col>
        </el-row>
        <el-form-item label="项目目标 target（≤1000 字）" required>
          <el-input v-model="newProject.target" type="textarea" :rows="2" maxlength="1000" show-word-limit data-test="p4-new-target" />
        </el-form-item>
        <el-form-item label="合同标的分配 scopes（每行 line_id + quantity + 交付边界 scope）" required>
          <div v-for="(sc, idx) in newScopes" :key="idx" class="p4-scope-row">
            <el-input v-model="sc.lineId" class="mono" placeholder="标的 line_id UUID" :data-test="`p4-new-scope-line-${idx}`" />
            <el-input v-model="sc.quantity" placeholder="数量（十进制文本）" :data-test="`p4-new-scope-qty-${idx}`" style="width: 130px" />
            <el-input v-model="sc.scope" placeholder="交付边界 scope（≤2000 字）" :data-test="`p4-new-scope-text-${idx}`" />
            <el-button size="small" :disabled="newScopes.length <= 1" :data-test="`p4-new-scope-remove-${idx}`" @click="removeScopeRow(idx)">移除</el-button>
          </div>
          <el-button size="small" data-test="p4-new-scope-add" @click="addScopeRow">增加标的行</el-button>
        </el-form-item>
        <el-form-item label="提前开工批准 early_approval_id（未生效合同必填，已通过并一次性消费）">
          <el-input v-model="newProject.earlyApprovalId" class="mono" placeholder="wf_instance UUID（可空）" data-test="p4-new-early" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="creating" @click="createVisible = false">取消</el-button>
        <el-button type="primary" :loading="creating" data-test="p4-new-submit" @click="submitCreateProject">提交立项</el-button>
      </template>
    </el-dialog>

    <el-dialog v-model="templateVisible" title="新建项目模板（API-04-019）" width="620px" style="max-width: calc(100vw - 32px)" :close-on-click-modal="false">
      <el-alert v-if="templateError" type="error" :closable="false" show-icon :title="templateError" style="margin-bottom: 10px" data-test="p4-template-error" />
      <el-form label-position="top">
        <el-row :gutter="10">
          <el-col :xs="24" :md="12">
            <el-form-item label="模板号 code（≤48 字，同 code 递增版次）" required>
              <el-input v-model="newTemplate.code" maxlength="48" data-test="p4-template-code" />
            </el-form-item>
          </el-col>
          <el-col :xs="24" :md="12">
            <el-form-item label="名称 name（≤100 字）" required>
              <el-input v-model="newTemplate.name" maxlength="100" data-test="p4-template-name" />
            </el-form-item>
          </el-col>
        </el-row>
        <el-form-item label="阶段顺序 phases（逗号/换行分隔，至少 1 项）" required>
          <el-input v-model="newTemplate.phasesText" type="textarea" :rows="2" placeholder="启动,实施,验收" data-test="p4-template-phases" />
        </el-form-item>
        <el-row :gutter="10">
          <el-col :xs="24" :md="8">
            <el-form-item label="时长 duration_days（非负整数）" required>
              <el-input v-model="newTemplate.durationDays" data-test="p4-template-duration" />
            </el-form-item>
          </el-col>
          <el-col :xs="24" :md="16">
            <el-form-item label="验收条件 acceptance（逗号/换行分隔，至少 1 项）" required>
              <el-input v-model="newTemplate.acceptanceText" placeholder="上线验证通过,客户验收通过" data-test="p4-template-acceptance" />
            </el-form-item>
          </el-col>
        </el-row>
        <el-form-item label="任务模板 tasks（每行一个任务：纯文本或 JSON 对象）">
          <el-input v-model="newTemplate.tasksText" type="textarea" :rows="3" placeholder="部署实施" data-test="p4-template-tasks" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="savingTemplate" @click="templateVisible = false">取消</el-button>
        <el-button type="primary" :loading="savingTemplate" data-test="p4-template-submit" @click="submitTemplate">登记模板</el-button>
      </template>
    </el-dialog>

    <P4ActionDialog
      v-model="actionDialog.visible"
      :title="actionDialog.option ? `${actionDialog.option.label}（${actionDialog.option.act}）` : '项目动作'"
      :target-summary="pctx.project.value ? `${str(pctx.project.value, 'project_no')} · ${str(pctx.project.value, 'name')}` : ''"
      :impact-text="actionDialog.option?.impactText"
      :danger="Boolean(actionDialog.option?.danger)"
      :reason-default="actionDialog.option?.reasonDefault"
      :needs-evidence="Boolean(actionDialog.option?.needsEvidence)"
      :evidence-hint="actionDialog.option?.evidenceHint"
      :needs-approval="actionDialog.option?.needsApproval || 'none'"
      :approval-hint="actionDialog.option?.approvalHint"
      :needs-conclusion="Boolean(actionDialog.option?.needsConclusion)"
      :conclusion-hint="actionDialog.option?.conclusionHint"
      :submit="submitProjectAction"
    />

    <P4ActionDialog
      v-model="tplAction.visible"
      :title="tplAction.option ? `${tplAction.option.label}模板（${tplAction.option.act}）` : '模板动作'"
      :target-summary="tplAction.row ? `${str(tplAction.row, 'code')} v${str(tplAction.row, 'revision')} · ${str(tplAction.row, 'name')}` : ''"
      :danger="Boolean(tplAction.option?.danger)"
      :reason-default="tplAction.option?.reasonDefault"
      :submit="submitTemplateAction"
    />
  </div>
</template>

<style scoped>
.p4-action-cell {
  display: inline-flex;
  flex-direction: column;
  align-items: flex-start;
  margin: 0 8px 8px 0;
}
.p4-scope-row {
  display: flex;
  gap: 6px;
  margin-bottom: 6px;
  flex-wrap: wrap;
  width: 100%;
}
.p4-scope-row > :first-child {
  flex: 1;
  min-width: 220px;
}
.p4-scope-row > :nth-child(3) {
  flex: 1;
  min-width: 200px;
}
</style>
