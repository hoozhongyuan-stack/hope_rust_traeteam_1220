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
  REQUIREMENT_STATE_OPTIONS,
  TASK_STATE_OPTIONS,
  buildProjectActionBody,
  buildRequirementBody,
  buildTaskBody,
  buildPatchTaskBody,
  describeProjectError,
  isMaskedField,
  pmText,
  pmTone,
  projectErrText,
  requirementActions,
  requirementLabel,
  taskActions,
  taskLabel,
  type ProjectActionOption,
} from '@/lib/projectLogic'

const session = useSessionStore()
const ctx = useP4Context()
const pctx = useP4Project()

const denied = computed(() => !session.can('API-04-064'))
const requirements = ref<Row[]>([])
const tasks = ref<Row[]>([])
const dependencies = ref<Row[]>([])
const loading = ref(false)
const loadedOnce = ref(false)
const listError = ref<unknown>(null)
const filters = reactive({ reqState: '', taskState: '' })

const detail = ref<Row | null>(null)
const detailKind = ref<'requirement' | 'task' | null>(null)
const detailError = ref('')

const reqVisible = ref(false)
const reqError = ref('')
const reqSaving = ref(false)
const reqForm = reactive({ title: '', detail: '', criteriaText: '', priority: '1' })

const taskVisible = ref(false)
const taskError = ref('')
const taskSaving = ref(false)
const taskForm = reactive({ title: '', ownerId: '', plannedHours: '8', startOn: '', dueOn: '', dependsText: '' })

const patchVisible = ref(false)
const patchError = ref('')
const patchSaving = ref(false)
const patchRow = ref<Row | null>(null)
const patchTitle = ref('')

const actionDialog = reactive({ visible: false, option: null as ProjectActionOption | null, row: null as Row | null, kind: '' as 'requirement' | 'task' })

const canCreateReq = () => ctx.canDo('pm.project.requirement')
const canCreateTask = () => ctx.canDo('pm.project.task')
const projectOpen = computed(() => {
  const p = pctx.project.value
  return Boolean(p && !['archived', 'ended'].includes(str(p, 'status')))
})
const taskIdSet = computed(() => new Set(tasks.value.map((t) => str(t, 'id'))))
const projectDeps = computed(() => dependencies.value.filter((d) => taskIdSet.value.has(str(d, 'task_id')) || taskIdSet.value.has(str(d, 'depends_id'))))

async function loadRequirements(): Promise<void> {
  if (denied.value) return
  const q: Record<string, string | number> = { limit: 50 }
  if (pctx.projectId.value) q.project_id = pctx.projectId.value
  if (filters.reqState) q.state = filters.reqState
  requirements.value = (await pmApi.listRequirements(q)).items
}

async function loadTasks(): Promise<void> {
  if (denied.value) return
  const q: Record<string, string | number> = { limit: 50 }
  if (pctx.projectId.value) q.project_id = pctx.projectId.value
  if (filters.taskState) q.state = filters.taskState
  tasks.value = (await pmApi.listTasks(q)).items
}

async function loadDependencies(): Promise<void> {
  if (denied.value || !session.can('API-04-066')) {
    dependencies.value = []
    return
  }
  try {
    dependencies.value = (await pmApi.listDependencies({ limit: 100 })).items
  } catch {
    dependencies.value = []
  }
}

async function loadAll(): Promise<void> {
  if (denied.value) return
  loading.value = true
  listError.value = null
  try {
    await loadRequirements()
    await loadTasks()
    await loadDependencies()
    loadedOnce.value = true
  } catch (err) {
    listError.value = err
  } finally {
    loading.value = false
  }
}

async function refreshAll(): Promise<void> {
  await pctx.refreshProject()
  await loadAll()
}

function openRequirementDetail(id: string): void {
  detailError.value = ''
  detailKind.value = 'requirement'
  if (!session.can('API-04-082')) {
    detailError.value = '当前账号缺少 API-04-082（项目需求详情读取），不发起详情请求。'
    detail.value = null
    return
  }
  pmApi
    .getRequirement(id)
    .then((row) => {
      detail.value = row
    })
    .catch((err) => {
      detail.value = null
      detailError.value = projectErrText(err)
    })
}

function openTaskDetail(id: string): void {
  detailError.value = ''
  detailKind.value = 'task'
  if (!session.can('API-04-083')) {
    detailError.value = '当前账号缺少 API-04-083（项目任务详情读取），不发起详情请求。'
    detail.value = null
    return
  }
  pmApi
    .getTask(id)
    .then((row) => {
      detail.value = row
    })
    .catch((err) => {
      detail.value = null
      detailError.value = projectErrText(err)
    })
}

function openCreateRequirement(): void {
  if (!canCreateReq()) {
    ElMessage.warning(ctx.decisionOf('pm.project.requirement').reason)
    return
  }
  if (!pctx.project.value) {
    ElMessage.warning('请先选择项目')
    return
  }
  reqError.value = ''
  reqForm.title = ''
  reqForm.detail = ''
  reqForm.criteriaText = ''
  reqForm.priority = '1'
  reqVisible.value = true
}

async function submitRequirement(): Promise<void> {
  reqError.value = ''
  const p = pctx.project.value
  if (!p) return
  const built = buildRequirementBody({ title: reqForm.title, detail: reqForm.detail, criteriaText: reqForm.criteriaText, priority: reqForm.priority })
  if (!built.ok) {
    reqError.value = built.error || '表单校验未通过'
    return
  }
  reqSaving.value = true
  try {
    const pid = str(p, 'id')
    const res = await ctx.runWrite<Row>({
      ruleId: 'pm.project.requirement',
      resource: 'pm-project',
      id: pid,
      row: p,
      send: (version) => pmApi.createRequirement(pid, built.body, version),
      successText: '项目需求已登记（验收依据必填）',
      throwOnError: true,
      onSuccess: refreshAll,
    })
    if (res === undefined) throw new Error('__P4_VERSION_HANDLED__')
    reqVisible.value = false
  } catch (err) {
    if (err instanceof Error && err.message === '__P4_VERSION_HANDLED__') {
      reqVisible.value = false
      return
    }
    reqError.value = describeProjectError(err as { status?: number; code?: string; message?: string })
  } finally {
    reqSaving.value = false
  }
}

function openCreateTask(): void {
  if (!canCreateTask()) {
    ElMessage.warning(ctx.decisionOf('pm.project.task').reason)
    return
  }
  if (!pctx.project.value) {
    ElMessage.warning('请先选择项目')
    return
  }
  taskError.value = ''
  taskForm.title = ''
  taskForm.ownerId = str(pctx.project.value, 'manager_id')
  taskForm.plannedHours = '8'
  taskForm.startOn = str(pctx.project.value, 'plan_start').slice(0, 10)
  taskForm.dueOn = str(pctx.project.value, 'plan_end').slice(0, 10)
  taskForm.dependsText = ''
  taskVisible.value = true
}

async function submitTask(): Promise<void> {
  taskError.value = ''
  const p = pctx.project.value
  if (!p) return
  const built = buildTaskBody({
    title: taskForm.title,
    ownerId: taskForm.ownerId,
    plannedHours: taskForm.plannedHours,
    startOn: taskForm.startOn,
    dueOn: taskForm.dueOn,
    dependsText: taskForm.dependsText,
  })
  if (!built.ok) {
    taskError.value = built.error || '表单校验未通过'
    return
  }
  taskSaving.value = true
  try {
    const pid = str(p, 'id')
    const res = await ctx.runWrite<Row>({
      ruleId: 'pm.project.task',
      resource: 'pm-project',
      id: pid,
      row: p,
      send: (version) => pmApi.createTask(pid, built.body, version),
      successText: '项目任务已拆分（负责人须属项目团队，前置依赖禁止跨项目/环路）',
      throwOnError: true,
      onSuccess: refreshAll,
    })
    if (res === undefined) throw new Error('__P4_VERSION_HANDLED__')
    taskVisible.value = false
  } catch (err) {
    if (err instanceof Error && err.message === '__P4_VERSION_HANDLED__') {
      taskVisible.value = false
      return
    }
    taskError.value = describeProjectError(err as { status?: number; code?: string; message?: string })
  } finally {
    taskSaving.value = false
  }
}

function openPatchTask(row: Row): void {
  if (!ctx.canDo('pm.task.update')) {
    ElMessage.warning(ctx.decisionOf('pm.task.update').reason)
    return
  }
  patchError.value = ''
  patchRow.value = row
  patchTitle.value = str(row, 'title')
  patchVisible.value = true
}

async function submitPatchTask(): Promise<void> {
  patchError.value = ''
  const row = patchRow.value
  if (!row) return
  if (isMaskedField(row.title)) {
    patchError.value = '任务标题按字段权限掩码，禁止回填修改。'
    return
  }
  const built = buildPatchTaskBody({ title: patchTitle.value })
  if (!built.ok) {
    patchError.value = built.error || '表单校验未通过'
    return
  }
  patchSaving.value = true
  try {
    const id = str(row, 'id')
    const res = await ctx.runWrite<Row>({
      ruleId: 'pm.task.update',
      resource: 'pm-task',
      id,
      row,
      localBody: { title: row.title, state: row.state },
      labels: { title: '任务标题', state: '任务状态' },
      send: (version) => pmApi.patchTask(id, built.body, version),
      successText: '任务标题已保存（仅提交变更字段）',
      throwOnError: true,
      onSuccess: refreshAll,
    })
    if (res === undefined) throw new Error('__P4_VERSION_HANDLED__')
    patchVisible.value = false
  } catch (err) {
    if (err instanceof Error && err.message === '__P4_VERSION_HANDLED__') {
      patchVisible.value = false
      return
    }
    patchError.value = describeProjectError(err as { status?: number; code?: string; message?: string })
  } finally {
    patchSaving.value = false
  }
}

function openReqAction(row: Row, option: ProjectActionOption): void {
  if (!ctx.canDo(option.ruleId)) {
    ElMessage.warning(ctx.decisionOf(option.ruleId).reason)
    return
  }
  actionDialog.row = row
  actionDialog.option = option
  actionDialog.kind = 'requirement'
  actionDialog.visible = true
}

function openTaskAction(row: Row, option: ProjectActionOption): void {
  if (!ctx.canDo(option.ruleId)) {
    ElMessage.warning(ctx.decisionOf(option.ruleId).reason)
    return
  }
  actionDialog.row = row
  actionDialog.option = option
  actionDialog.kind = 'task'
  actionDialog.visible = true
}

async function submitAction(payload: P4ActionPayload): Promise<void> {
  const option = actionDialog.option
  const row = actionDialog.row
  if (!option || !row) return
  const built = buildProjectActionBody({
    reason: payload.reason,
    evidenceText: payload.evidence_ids.join(','),
    approvalId: payload.approval_id || '',
    conclusion: payload.conclusion || '',
    ownerId: payload.owner_id || '',
    dueOn: payload.due_on || '',
  })
  if (!built.ok) throw new Error(built.error || '表单校验未通过')
  const id = str(row, 'id')
  const isReq = actionDialog.kind === 'requirement'
  const resource = isReq ? 'pm-requirement' : 'pm-task'
  const res = await ctx.runWrite<Row>({
    ruleId: option.ruleId,
    resource,
    id,
    row,
    localBody: isReq ? { state: row.state, title: row.title } : { state: row.state, title: row.title },
    labels: isReq ? { state: '需求状态 state', title: '需求标题' } : { state: '任务状态 state', title: '任务标题' },
    send: (version) => pmApi.transition(resource, id, option.act, built.body, version),
    successText: `${option.label}成功（${option.act}）`,
    throwOnError: true,
    onSuccess: refreshAll,
  })
  if (res === undefined) throw new Error('__P4_VERSION_HANDLED__')
}

watch(
  () => pctx.projectId.value,
  () => {
    detail.value = null
    void loadAll()
  },
)

onMounted(async () => {
  if (denied.value) return
  await pctx.initProject()
  await loadAll()
})
</script>

<template>
  <div class="p4-page">
    <PageHeader
      title="需求与任务看板"
      ui-code="UI-04-03"
      description="需求树、任务泳道、依赖关系与交付物抽屉；SM0406-1 需求核准/转变更/拒绝；SM0407-1 任务开始/阻塞/解除/提交/验证/退回/取消"
      extra-meta="REQ-04-2.2 / API-04-003/004/021/035～044/064～066/082～084"
    />

    <el-alert v-if="denied" type="error" :closable="false" show-icon data-test="p4-tasks-denied" title="当前账号无项目需求列表访问权限（API-04-064），未发起任何业务请求。" />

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

    <el-alert v-if="listError" type="error" :closable="false" show-icon :title="projectErrText(listError)" style="margin-bottom: 12px" data-test="p4-tasks-list-error" />

    <el-row :gutter="12">
      <el-col :xs="24" :lg="11">
        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-requirements-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>项目需求树（API-04-064/082；SM0406-1）</strong>
              <el-button type="primary" size="small" :disabled="!canCreateReq() || !projectOpen" data-test="p4-open-requirement" @click="openCreateRequirement">登记需求（API-04-003）</el-button>
            </div>
          </template>
          <div v-if="!canCreateReq()" class="b3-inline-reason" data-test="p4-req-create-reason">{{ ctx.decisionOf('pm.project.requirement').reason }}</div>
          <div class="b3-filters">
            <el-select v-model="filters.reqState" clearable placeholder="需求状态" data-test="p4-req-filter" style="width: 150px">
              <el-option v-for="o in REQUIREMENT_STATE_OPTIONS" :key="o.value" :label="`${o.label}（${o.value}）`" :value="o.value" />
            </el-select>
            <el-button type="primary" data-test="p4-req-search" @click="loadRequirements">查询需求</el-button>
          </div>
          <el-table v-loading="loading" :data="requirements" size="small" border style="margin-top: 8px" data-test="p4-requirements-table">
            <el-table-column label="编号" width="80"><template #default="{ row }"><span class="mono">{{ pmText(row.code) }}</span></template></el-table-column>
            <el-table-column label="标题" min-width="140"><template #default="{ row }">{{ pmText(row.title) }}</template></el-table-column>
            <el-table-column label="优先级" width="70"><template #default="{ row }">{{ pmText(row.priority) }}</template></el-table-column>
            <el-table-column label="状态" width="90">
              <template #default="{ row }"><el-tag size="small" :type="pmTone(row.state)">{{ requirementLabel(row.state) }}</el-tag></template>
            </el-table-column>
            <el-table-column label="操作" min-width="220">
              <template #default="{ row }">
                <el-button v-if="session.can('API-04-082')" size="small" type="primary" link :data-test="`p4-req-open-${row.id}`" @click="openRequirementDetail(String(row.id))">详情</el-button>
                <template v-for="opt in requirementActions(row)" :key="opt.act">
                  <el-button
                    size="small"
                    link
                    :type="opt.danger ? 'danger' : 'primary'"
                    :disabled="!ctx.canDo(opt.ruleId)"
                    :data-test="`p4-req-action-${opt.act}-${row.id}`"
                    @click="openReqAction(row, opt)"
                  >
                    {{ opt.label }}
                  </el-button>
                </template>
              </template>
            </el-table-column>
          </el-table>
          <EmptyBlock v-if="loadedOnce && !requirements.length && !loading" :filter-empty="Boolean(filters.reqState)" description="暂无项目需求" @clear="filters.reqState = ''; loadRequirements()" />
        </el-card>

        <el-card v-if="detail || detailError" shadow="never" style="margin-bottom: 12px" data-test="p4-task-detail-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>{{ detailKind === 'requirement' ? '需求详情（API-04-082）' : '任务详情（API-04-083）' }}</strong>
              <el-button size="small" text @click="detail = null; detailError = ''">关闭详情</el-button>
            </div>
          </template>
          <el-alert v-if="detailError" type="error" :closable="false" show-icon :title="detailError" data-test="p4-detail-error" />
          <el-descriptions v-else-if="detail" :column="2" size="small" border>
            <template v-if="detailKind === 'requirement'">
              <el-descriptions-item label="编号">{{ pmText(detail.code) }}</el-descriptions-item>
              <el-descriptions-item label="标题">{{ pmText(detail.title) }}</el-descriptions-item>
              <el-descriptions-item label="优先级">{{ pmText(detail.priority) }}</el-descriptions-item>
              <el-descriptions-item label="状态">{{ requirementLabel(detail.state) }}</el-descriptions-item>
              <el-descriptions-item label="作者 author_id"><span class="mono">{{ pmText(detail.author_id) }}</span></el-descriptions-item>
              <el-descriptions-item label="标的 line_id"><span class="mono">{{ pmText(detail.line_id) }}</span></el-descriptions-item>
              <el-descriptions-item label="创建/更新时间" :span="2">{{ pmText(detail.created_at) }} / {{ pmText(detail.updated_at) }}</el-descriptions-item>
            </template>
            <template v-else>
              <el-descriptions-item label="标题">{{ pmText(detail.title) }}</el-descriptions-item>
              <el-descriptions-item label="状态">{{ taskLabel(detail.state) }}</el-descriptions-item>
              <el-descriptions-item label="责任人 owner_id"><span class="mono">{{ pmText(detail.owner_id) }}</span></el-descriptions-item>
              <el-descriptions-item label="计划工时 planned_hours">{{ pmText(detail.planned_hours) }}</el-descriptions-item>
              <el-descriptions-item label="计划开始 start_on">{{ pmText(detail.start_on) }}</el-descriptions-item>
              <el-descriptions-item label="到期 due_on">{{ pmText(detail.due_on) }}</el-descriptions-item>
              <el-descriptions-item label="完成比例 progress">{{ pmText(detail.progress) }}</el-descriptions-item>
              <el-descriptions-item label="完成时间 finished_at">{{ pmText(detail.finished_at) }}</el-descriptions-item>
              <el-descriptions-item label="父任务 parent_id"><span class="mono">{{ pmText(detail.parent_id) }}</span></el-descriptions-item>
              <el-descriptions-item label="来源需求 requirement_id"><span class="mono">{{ pmText(detail.requirement_id) }}</span></el-descriptions-item>
            </template>
          </el-descriptions>
        </el-card>
      </el-col>

      <el-col :xs="24" :lg="13">
        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-tasks-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>任务泳道（API-04-065/083；SM0407-1）</strong>
              <el-button type="primary" size="small" :disabled="!canCreateTask() || !projectOpen" data-test="p4-open-task" @click="openCreateTask">拆分任务（API-04-004）</el-button>
            </div>
          </template>
          <div v-if="!canCreateTask()" class="b3-inline-reason" data-test="p4-task-create-reason">{{ ctx.decisionOf('pm.project.task').reason }}</div>
          <div class="b3-filters">
            <el-select v-model="filters.taskState" clearable placeholder="任务状态" data-test="p4-task-filter" style="width: 150px">
              <el-option v-for="o in TASK_STATE_OPTIONS" :key="o.value" :label="`${o.label}（${o.value}）`" :value="o.value" />
            </el-select>
            <el-button type="primary" data-test="p4-task-search" @click="loadTasks">查询任务</el-button>
            <el-button data-test="p4-task-reset" @click="filters.taskState = ''; loadTasks()">重置筛选</el-button>
          </div>
          <el-table v-loading="loading" :data="tasks" size="small" border style="margin-top: 8px" data-test="p4-tasks-table">
            <el-table-column label="任务标题" min-width="150"><template #default="{ row }"><span data-test="`p4-task-title-text-${row.id}`">{{ pmText(row.title) }}</span></template></el-table-column>
            <el-table-column label="状态" width="90">
              <template #default="{ row }"><el-tag size="small" :type="pmTone(row.state)" :data-test="`p4-task-state-${row.id}`">{{ taskLabel(row.state) }}</el-tag></template>
            </el-table-column>
            <el-table-column label="到期日" width="110"><template #default="{ row }">{{ pmText(row.due_on) }}</template></el-table-column>
            <el-table-column label="操作" min-width="260">
              <template #default="{ row }">
                <el-button v-if="session.can('API-04-083')" size="small" type="primary" link :data-test="`p4-task-open-${row.id}`" @click="openTaskDetail(String(row.id))">详情</el-button>
                <el-button size="small" link :disabled="!ctx.canDo('pm.task.update')" :data-test="`p4-task-patch-open-${row.id}`" @click="openPatchTask(row)">改名</el-button>
                <template v-for="opt in taskActions(row)" :key="opt.act">
                  <el-button
                    size="small"
                    link
                    :type="opt.danger ? 'danger' : 'primary'"
                    :disabled="!ctx.canDo(opt.ruleId)"
                    :data-test="`p4-task-action-${opt.act}-${row.id}`"
                    @click="openTaskAction(row, opt)"
                  >
                    {{ opt.label }}
                  </el-button>
                </template>
              </template>
            </el-table-column>
          </el-table>
          <div class="muted" style="font-size: 12px; margin-top: 8px">验证通过/退回须由非任务责任人执行（本人操作系统拒绝 409 04_042_GUARD / 04_043_GUARD）；阻塞须填写责任人与预计日期；取消校验运行中后续依赖。</div>
        </el-card>

        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-deps-card">
          <template #header><strong>任务依赖（API-04-066/084；禁止跨项目与环路）</strong></template>
          <el-table :data="projectDeps" size="small" border data-test="p4-deps-table">
            <el-table-column label="后续任务 task_id" min-width="200"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ pmText(row.task_id) }}</span></template></el-table-column>
            <el-table-column label="前置任务 depends_id" min-width="200"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ pmText(row.depends_id) }}</span></template></el-table-column>
          </el-table>
          <div v-if="!projectDeps.length" class="muted" style="font-size: 12px; margin-top: 6px">暂无依赖关系或缺少 API-04-066 权限。</div>
        </el-card>
      </el-col>
    </el-row>

    <P4DeferredCard />

    <el-dialog v-model="reqVisible" title="登记项目需求（API-04-003）" width="600px" style="max-width: calc(100vw - 32px)" :close-on-click-modal="false">
      <el-alert v-if="reqError" type="error" :closable="false" show-icon :title="reqError" style="margin-bottom: 10px" data-test="p4-req-create-error" />
      <el-form label-position="top">
        <el-form-item label="需求标题 title（≤180 字）" required>
          <el-input v-model="reqForm.title" maxlength="180" data-test="p4-req-title" />
        </el-form-item>
        <el-form-item label="说明 detail（≤4000 字）" required>
          <el-input v-model="reqForm.detail" type="textarea" :rows="3" maxlength="4000" data-test="p4-req-detail" />
        </el-form-item>
        <el-form-item label="验收依据 criteria（逗号/换行分隔，至少 1 项，缺项 422 04_003_REQUIREMENT）" required>
          <el-input v-model="reqForm.criteriaText" placeholder="界面可操作,数据核对一致" data-test="p4-req-criteria" />
        </el-form-item>
        <el-form-item label="优先级 priority（整数，数值越小越优先）" required>
          <el-input v-model="reqForm.priority" data-test="p4-req-priority" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="reqSaving" @click="reqVisible = false">取消</el-button>
        <el-button type="primary" :loading="reqSaving" data-test="p4-req-submit" @click="submitRequirement">登记需求</el-button>
      </template>
    </el-dialog>

    <el-dialog v-model="taskVisible" title="拆分项目任务（API-04-004）" width="640px" style="max-width: calc(100vw - 32px)" :close-on-click-modal="false">
      <el-alert v-if="taskError" type="error" :closable="false" show-icon :title="taskError" style="margin-bottom: 10px" data-test="p4-task-create-error" />
      <el-form label-position="top">
        <el-form-item label="任务标题 title（≤180 字）" required>
          <el-input v-model="taskForm.title" maxlength="180" data-test="p4-task-title" />
        </el-form-item>
        <el-row :gutter="10">
          <el-col :xs="24" :md="12">
            <el-form-item label="负责人 owner_id（须为项目经理或项目成员）" required>
              <el-input v-model="taskForm.ownerId" class="mono" data-test="p4-task-owner" />
            </el-form-item>
          </el-col>
          <el-col :xs="24" :md="12">
            <el-form-item label="计划工时 planned_hours（十进制文本）" required>
              <el-input v-model="taskForm.plannedHours" data-test="p4-task-hours" />
            </el-form-item>
          </el-col>
          <el-col :xs="12" :md="12">
            <el-form-item label="开始 start_on" required>
              <el-input v-model="taskForm.startOn" placeholder="YYYY-MM-DD" data-test="p4-task-start" />
            </el-form-item>
          </el-col>
          <el-col :xs="12" :md="12">
            <el-form-item label="截止 due_on" required>
              <el-input v-model="taskForm.dueOn" placeholder="YYYY-MM-DD" data-test="p4-task-due" />
            </el-form-item>
          </el-col>
        </el-row>
        <el-form-item label="前置任务 depends_ids（同项目 UUID，逗号/换行分隔，可空）">
          <el-input v-model="taskForm.dependsText" class="mono" type="textarea" :rows="2" data-test="p4-task-depends" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="taskSaving" @click="taskVisible = false">取消</el-button>
        <el-button type="primary" :loading="taskSaving" data-test="p4-task-submit" @click="submitTask">拆分任务</el-button>
      </template>
    </el-dialog>

    <el-dialog v-model="patchVisible" title="修改任务标题（API-04-021）" width="520px" style="max-width: calc(100vw - 32px)" :close-on-click-modal="false">
      <el-alert v-if="patchError" type="error" :closable="false" show-icon :title="patchError" style="margin-bottom: 10px" data-test="p4-task-patch-error" />
      <el-form label-position="top">
        <el-form-item label="任务标题 title（≤180 字；完成/取消或项目归档终止后冻结 409 04_021_LOCKED）" required>
          <el-input v-model="patchTitle" maxlength="180" data-test="p4-task-patch-input" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="patchSaving" @click="patchVisible = false">取消</el-button>
        <el-button type="primary" :loading="patchSaving" data-test="p4-task-patch-save" @click="submitPatchTask">保存标题</el-button>
      </template>
    </el-dialog>

    <P4ActionDialog
      v-model="actionDialog.visible"
      :title="actionDialog.option ? `${actionDialog.option.label}（${actionDialog.option.act}）` : '流转动作'"
      :target-summary="actionDialog.row ? `${str(actionDialog.row, 'title')} · ${actionDialog.kind === 'requirement' ? requirementLabel(actionDialog.row.state) : taskLabel(actionDialog.row.state)}` : ''"
      :impact-text="actionDialog.option?.impactText"
      :danger="Boolean(actionDialog.option?.danger)"
      :reason-default="actionDialog.option?.reasonDefault"
      :needs-evidence="Boolean(actionDialog.option?.needsEvidence)"
      :evidence-hint="actionDialog.option?.evidenceHint"
      :needs-approval="actionDialog.option?.needsApproval || 'none'"
      :approval-hint="actionDialog.option?.approvalHint"
      :needs-conclusion="Boolean(actionDialog.option?.needsConclusion)"
      :conclusion-hint="actionDialog.option?.conclusionHint"
      :needs-owner="Boolean(actionDialog.option?.needsOwner)"
      :needs-due-on="Boolean(actionDialog.option?.needsDueOn)"
      :submit="submitAction"
    />
  </div>
</template>
