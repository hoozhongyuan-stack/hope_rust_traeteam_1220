<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import PageHeader from '@/components/PageHeader.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import P4ProjectBar from '@/components/p4/P4ProjectBar.vue'
import P4DeferredCard from '@/components/p4/P4DeferredCard.vue'
import { useSessionStore } from '@/stores/session'
import { useP4Context } from '@/composables/p4Context'
import { useP4Project } from '@/composables/p4Project'
import { pmApi } from '@/lib/apiProject'
import { str, type Row } from '@/lib/b2Types'
import { formatQuantity } from '@/lib/decimal'
import { todayInBusinessTz } from '@/lib/time'
import {
  buildWorklogBody,
  describeProjectError,
  pmText,
  projectErrText,
  taskLabel,
  worklogSettlement,
  worklogTotals,
} from '@/lib/projectLogic'

const session = useSessionStore()
const ctx = useP4Context()
const pctx = useP4Project()

const denied = computed(() => !session.can('API-04-067'))
const worklogs = ref<Row[]>([])
const tasks = ref<Row[]>([])
const loading = ref(false)
const loadedOnce = ref(false)
const listError = ref<unknown>(null)
const filters = reactive({ taskId: '', employeeId: '' })
const detail = ref<Row | null>(null)
const detailError = ref('')

const form = reactive({ taskId: '', workedOn: '', hours: '2', content: '' })
const saveError = ref('')
const saving = ref(false)

const canCreate = () => ctx.canDo('pm.task.worklog')
const canListTasks = () => session.can('API-04-065')
const selectedTask = computed<Row | null>(() => tasks.value.find((t) => str(t, 'id') === form.taskId) || null)
const totals = computed(() => worklogTotals(worklogs.value))

function worklogQuery(): Record<string, string | number> {
  const q: Record<string, string | number> = { limit: 50 }
  if (filters.taskId.trim()) q.task_id = filters.taskId.trim()
  if (filters.employeeId.trim()) q.employee_id = filters.employeeId.trim()
  return q
}

async function loadTasks(): Promise<void> {
  if (!canListTasks() || !pctx.projectId.value) {
    tasks.value = []
    return
  }
  try {
    tasks.value = (await pmApi.listTasks({ project_id: pctx.projectId.value, limit: 100 })).items
    if (!form.taskId && tasks.value.length) form.taskId = str(tasks.value[0], 'id')
  } catch {
    tasks.value = []
  }
}

async function loadWorklogs(): Promise<void> {
  if (denied.value) return
  loading.value = true
  listError.value = null
  try {
    const res = await pmApi.listWorklogs(worklogQuery())
    if (session.can('API-04-085')) {
      const details = await Promise.all(res.items.map((w) => pmApi.getWorklog(str(w, 'id')).catch(() => w)))
      worklogs.value = details
    } else {
      worklogs.value = res.items
    }
    loadedOnce.value = true
  } catch (err) {
    listError.value = err
    worklogs.value = []
  } finally {
    loading.value = false
  }
}

async function refreshAll(): Promise<void> {
  await pctx.refreshProject()
  await loadTasks()
  await loadWorklogs()
}

async function openDetail(id: string): Promise<void> {
  detailError.value = ''
  if (!session.can('API-04-085')) {
    detailError.value = '当前账号缺少 API-04-085（项目工时详情读取），不发起详情请求。'
    detail.value = null
    return
  }
  try {
    detail.value = await pmApi.getWorklog(id)
  } catch (err) {
    detail.value = null
    detailError.value = projectErrText(err)
  }
}

async function submitWorklog(): Promise<void> {
  saveError.value = ''
  if (!canCreate()) {
    saveError.value = ctx.decisionOf('pm.task.worklog').reason
    return
  }
  const task = selectedTask.value
  if (!task) {
    saveError.value = '请选择任务（需 API-04-065 任务列表与任务成员身份）'
    return
  }
  const built = buildWorklogBody({ workedOn: form.workedOn, hours: form.hours, content: form.content })
  if (!built.ok) {
    saveError.value = built.error || '表单校验未通过'
    return
  }
  saving.value = true
  try {
    const tid = str(task, 'id')
    const res = await ctx.runWrite<Row>({
      ruleId: 'pm.task.worklog',
      resource: 'pm-task',
      id: tid,
      row: task,
      localBody: { title: task.title, state: task.state },
      labels: { title: '任务标题', state: '任务状态' },
      send: (version) => pmApi.createWorklog(tid, built.body, version),
      successText: '工时已登记（派生结算为待确认，不计可结算量；审核/计费归 B4）',
      throwOnError: true,
      onSuccess: async () => {
        form.content = ''
        await refreshAll()
      },
    })
    if (res === undefined) throw new Error('__P4_VERSION_HANDLED__')
  } catch (err) {
    if (err instanceof Error && err.message === '__P4_VERSION_HANDLED__') return
    saveError.value = describeProjectError(err as { status?: number; code?: string; message?: string })
  } finally {
    saving.value = false
  }
}

watch(
  () => pctx.projectId.value,
  () => {
    detail.value = null
    form.taskId = ''
    void loadTasks()
    void loadWorklogs()
  },
)

onMounted(async () => {
  if (denied.value) return
  form.workedOn = todayInBusinessTz(new Date())
  await pctx.initProject()
  await loadTasks()
  await loadWorklogs()
})
</script>

<template>
  <div class="p4-page">
    <PageHeader
      title="工时填报"
      ui-code="UI-04-04"
      description="周历汇总、任务明细与工时合计；登记工时（If-Match 取任务版本）；待确认工时不计可结算量，工时审核与计费未挂载并注明归属 B4"
      extra-meta="REQ-04-2.2 / API-04-005/067/085"
    />

    <el-alert v-if="denied" type="error" :closable="false" show-icon data-test="p4-worklogs-denied" title="当前账号无项目工时列表访问权限（API-04-067），未发起任何业务请求。" />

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
      <el-col :xs="24" :lg="9">
        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-worklog-form-card">
          <template #header><strong>登记工时（API-04-005，If-Match 取任务 row_version）</strong></template>
          <el-alert v-if="saveError" type="error" :closable="false" show-icon :title="saveError" style="margin-bottom: 10px" data-test="p4-wl-error" />
          <el-form label-position="top">
            <el-form-item label="任务（同项目任务列表 API-04-065）" required>
              <el-select v-model="form.taskId" filterable placeholder="选择任务" data-test="p4-wl-task" style="width: 100%" :disabled="!tasks.length">
                <el-option v-for="t in tasks" :key="String(t.id)" :label="`${t.title}（${taskLabel(t.state)}）`" :value="String(t.id)" />
              </el-select>
              <div v-if="!canListTasks()" class="b3-inline-reason" data-test="p4-wl-task-denied">当前账号缺少 API-04-065（项目任务列表），无法选择任务。</div>
              <div v-else-if="!tasks.length" class="muted" style="font-size: 12px">当前项目暂无可选任务或缺少 API-04-065 权限。</div>
            </el-form-item>
            <el-row :gutter="10">
              <el-col :xs="12" :md="12">
                <el-form-item label="工作日期 worked_on" required>
                  <el-input v-model="form.workedOn" placeholder="YYYY-MM-DD" data-test="p4-wl-date" />
                </el-form-item>
              </el-col>
              <el-col :xs="12" :md="12">
                <el-form-item label="工时 hours（>0 且 ≤24）" required>
                  <el-input v-model="form.hours" data-test="p4-wl-hours" />
                </el-form-item>
              </el-col>
            </el-row>
            <el-form-item label="工作内容 content（≤2000 字）" required>
              <el-input v-model="form.content" type="textarea" :rows="2" maxlength="2000" show-word-limit data-test="p4-wl-content" />
            </el-form-item>
            <el-button type="primary" :loading="saving" :disabled="!canCreate() || !selectedTask" data-test="p4-wl-submit" @click="submitWorklog">登记工时</el-button>
            <div v-if="!canCreate()" class="b3-inline-reason" data-test="p4-wl-create-reason">{{ ctx.decisionOf('pm.task.worklog').reason }}</div>
            <div class="muted" style="font-size: 12px; margin-top: 6px">工作日期须在项目计划期间内且同一人员单日累计不超过 24 小时（422 04_005_HOURS）。</div>
          </el-form>
        </el-card>

        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-worklog-summary-card">
          <template #header><strong>工时合计（派生结算；不采用浮点运算）</strong></template>
          <el-descriptions :column="2" size="small" border>
            <el-descriptions-item label="合计工时"><span data-test="p4-wl-total">{{ formatQuantity(totals.totalHours) }}</span></el-descriptions-item>
            <el-descriptions-item label="可计费（已确认）"><span data-test="p4-wl-billable">{{ formatQuantity(totals.billableHours) }}</span></el-descriptions-item>
            <el-descriptions-item label="待确认（不计可结算量）"><span data-test="p4-wl-pending">{{ formatQuantity(totals.pendingHours) }}</span></el-descriptions-item>
            <el-descriptions-item label="已确认合计"><span data-test="p4-wl-approved">{{ formatQuantity(totals.approvedHours) }}</span></el-descriptions-item>
          </el-descriptions>
          <div class="actions-row" style="margin-top: 10px">
            <el-button size="small" disabled data-test="p4-wl-audit-disabled">工时审核 / 计费（未挂载）</el-button>
            <span class="b3-inline-reason" data-test="p4-wl-audit-note">无独立 API（B3-D-21）：派生结算按 approved_by/billable 计算，审核与浮动结算归属 B4 模块 06；本页不伪造确认或计费。</span>
          </div>
        </el-card>
      </el-col>

      <el-col :xs="24" :lg="15">
        <el-card shadow="never" style="margin-bottom: 12px">
          <template #header><strong>项目工时明细（API-04-067/085）</strong></template>
          <div class="b3-filters">
            <el-input v-model="filters.taskId" placeholder="任务 task_id" class="mono" data-test="p4-wl-filter-task" style="width: 240px" />
            <el-input v-model="filters.employeeId" placeholder="填报人 employee_id" class="mono" data-test="p4-wl-filter-emp" style="width: 240px" />
            <el-button type="primary" data-test="p4-wl-search" @click="loadWorklogs">查询</el-button>
            <el-button data-test="p4-wl-reset" @click="filters.taskId = ''; filters.employeeId = ''; loadWorklogs()">重置筛选</el-button>
          </div>
          <el-alert v-if="listError" type="error" :closable="false" show-icon :title="projectErrText(listError)" style="margin-top: 10px" data-test="p4-wl-list-error" />
          <el-table v-loading="loading" :data="worklogs" size="small" border style="margin-top: 10px" data-test="p4-worklogs-table">
            <el-table-column label="工作日期" width="115"><template #default="{ row }"><span data-test="`p4-wl-date-${row.id}`">{{ pmText(row.worked_on) }}</span></template></el-table-column>
            <el-table-column label="时长(h)" width="90"><template #default="{ row }"><span class="mono" data-test="`p4-wl-hours-${row.id}`">{{ pmText(row.hours) }}</span></template></el-table-column>
            <el-table-column label="任务" min-width="170"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ pmText(row.task_id) }}</span></template></el-table-column>
            <el-table-column label="填报人" min-width="170"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ pmText(row.employee_id) }}</span></template></el-table-column>
            <el-table-column label="结算（派生）" min-width="170">
              <template #default="{ row }">
                <el-tag size="small" :type="worklogSettlement(row).tone" :data-test="`p4-wl-settlement-${row.id}`">{{ worklogSettlement(row).label }}</el-tag>
              </template>
            </el-table-column>
            <el-table-column label="操作" width="90">
              <template #default="{ row }">
                <el-button v-if="session.can('API-04-085')" size="small" type="primary" link :data-test="`p4-wl-open-${row.id}`" @click="openDetail(String(row.id))">详情</el-button>
              </template>
            </el-table-column>
          </el-table>
          <EmptyBlock v-if="loadedOnce && !worklogs.length && !loading" :filter-empty="Boolean(filters.taskId || filters.employeeId)" description="暂无工时记录" @clear="filters.taskId = ''; filters.employeeId = ''; loadWorklogs()" />
        </el-card>

        <el-card v-if="detail || detailError" shadow="never" data-test="p4-worklog-detail-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>工时详情（API-04-085）</strong>
              <el-button size="small" text @click="detail = null; detailError = ''">关闭详情</el-button>
            </div>
          </template>
          <el-alert v-if="detailError" type="error" :closable="false" show-icon :title="detailError" data-test="p4-wl-detail-error" />
          <el-descriptions v-else-if="detail" :column="2" size="small" border>
            <el-descriptions-item label="工作日期 worked_on">{{ pmText(detail.worked_on) }}</el-descriptions-item>
            <el-descriptions-item label="小时数 hours">{{ pmText(detail.hours) }}</el-descriptions-item>
            <el-descriptions-item label="确认人 approved_by"><span class="mono">{{ detail.approved_by ? pmText(detail.approved_by) : '—（待确认）' }}</span></el-descriptions-item>
            <el-descriptions-item label="可结算 billable">{{ detail.billable === true ? '是' : '否' }}</el-descriptions-item>
            <el-descriptions-item label="派生结算" :span="2">{{ worklogSettlement(detail).label }}</el-descriptions-item>
            <el-descriptions-item label="任务 task_id" :span="2"><span class="mono">{{ pmText(detail.task_id) }}</span></el-descriptions-item>
            <el-descriptions-item label="创建/更新时间" :span="2">{{ pmText(detail.created_at) }} / {{ pmText(detail.updated_at) }}</el-descriptions-item>
          </el-descriptions>
        </el-card>
      </el-col>
    </el-row>

    <P4DeferredCard />
  </div>
</template>
