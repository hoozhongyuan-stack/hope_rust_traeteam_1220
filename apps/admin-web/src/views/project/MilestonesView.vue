<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import P4ProjectBar from '@/components/p4/P4ProjectBar.vue'
import P4ActionDialog, { type P4ActionPayload } from '@/components/p4/P4ActionDialog.vue'
import P4ContractFactsCard from '@/components/p4/P4ContractFactsCard.vue'
import P4DeferredCard from '@/components/p4/P4DeferredCard.vue'
import { useSessionStore } from '@/stores/session'
import { useP4Context } from '@/composables/p4Context'
import { useP4Project } from '@/composables/p4Project'
import { pmApi } from '@/lib/apiProject'
import { str, type Row } from '@/lib/b2Types'
import {
  ACCEPTANCE_CONCLUSION_OPTIONS,
  MILESTONE_RESULT_OPTIONS,
  buildMilestoneBody,
  buildProjectActionBody,
  describeProjectError,
  milestoneActions,
  milestoneLabel,
  milestoneProgress,
  pmText,
  pmTone,
  projectErrText,
  projectEventKindLabel,
  type ProjectActionOption,
} from '@/lib/projectLogic'

const session = useSessionStore()
const ctx = useP4Context()
const pctx = useP4Project()

const denied = computed(() => !session.can('API-04-063'))
const milestones = ref<Row[]>([])
const acceptances = ref<Row[]>([])
const events = ref<Row[]>([])
const loading = ref(false)
const loadedOnce = ref(false)
const listError = ref<unknown>(null)
const accError = ref<unknown>(null)
const accFilter = reactive({ result: '', conclusion: '' })

const detail = ref<Row | null>(null)
const detailError = ref('')

const createVisible = ref(false)
const createError = ref('')
const creating = ref(false)
const form = reactive({ code: '', title: '', ownerId: '', dueOn: '', criteriaText: '', weight: '1' })

const actionDialog = reactive({ visible: false, option: null as ProjectActionOption | null, row: null as Row | null })

const canCreate = () => ctx.canDo('pm.project.milestone')
const canReadDetail = () => session.can('API-04-081')
const progress = computed(() => milestoneProgress(milestones.value))
const contractId = computed(() => (pctx.project.value ? str(pctx.project.value, 'contract_id') : ''))

function milestoneQuery(): Record<string, string | number> {
  const q: Record<string, string | number> = { limit: 50 }
  if (pctx.projectId.value) q.project_id = pctx.projectId.value
  if (accFilter.result) q.result = accFilter.result
  return q
}

async function loadMilestones(): Promise<void> {
  if (denied.value) return
  loading.value = true
  listError.value = null
  try {
    const res = await pmApi.listMilestones(milestoneQuery())
    // 列表最小字段投影不含 weight/baseline_on：有详情读取权限时逐条补齐，用于加权进度与原基线展示
    milestones.value = canReadDetail()
      ? await Promise.all(res.items.map((m) => pmApi.getMilestone(str(m, 'id')).catch(() => m)))
      : res.items
    loadedOnce.value = true
  } catch (err) {
    listError.value = err
    milestones.value = []
  } finally {
    loading.value = false
  }
}

async function loadAcceptances(): Promise<void> {
  if (denied.value || !session.can('API-04-073')) {
    acceptances.value = []
    return
  }
  accError.value = null
  try {
    const q: Record<string, string | number> = { limit: 50 }
    if (pctx.projectId.value) q.project_id = pctx.projectId.value
    if (accFilter.conclusion) q.conclusion = accFilter.conclusion
    acceptances.value = (await pmApi.listAcceptances(q)).items
  } catch (err) {
    accError.value = err
    acceptances.value = []
  }
}

async function loadEvents(): Promise<void> {
  if (denied.value || !session.can('API-04-075') || !pctx.projectId.value) {
    events.value = []
    return
  }
  try {
    events.value = (await pmApi.listEvents({ project_id: pctx.projectId.value, limit: 30 })).items
  } catch {
    events.value = []
  }
}

async function refreshAll(): Promise<void> {
  await pctx.refreshProject()
  await loadMilestones()
  await loadAcceptances()
  await loadEvents()
}

function openDetail(id: string): void {
  detailError.value = ''
  if (!canReadDetail()) {
    detailError.value = '当前账号缺少 API-04-081（里程碑详情读取），不发起详情请求。'
    detail.value = null
    return
  }
  pmApi
    .getMilestone(id)
    .then((row) => {
      detail.value = row
    })
    .catch((err) => {
      detail.value = null
      detailError.value = projectErrText(err)
    })
}

function openCreate(): void {
  if (!canCreate()) {
    ElMessage.warning(ctx.decisionOf('pm.project.milestone').reason)
    return
  }
  if (!pctx.project.value) {
    ElMessage.warning('请先选择项目')
    return
  }
  createError.value = ''
  form.code = ''
  form.title = ''
  form.ownerId = ''
  form.dueOn = ''
  form.criteriaText = ''
  form.weight = '1'
  createVisible.value = true
}

async function submitCreate(): Promise<void> {
  createError.value = ''
  const p = pctx.project.value
  if (!p) return
  const built = buildMilestoneBody({
    code: form.code,
    title: form.title,
    ownerId: form.ownerId,
    dueOn: form.dueOn,
    criteriaText: form.criteriaText,
    weight: form.weight,
  })
  if (!built.ok) {
    createError.value = built.error || '表单校验未通过'
    return
  }
  creating.value = true
  try {
    const pid = str(p, 'id')
    const res = await ctx.runWrite<Row>({
      ruleId: 'pm.project.milestone',
      resource: 'pm-project',
      id: pid,
      row: p,
      localBody: { plan_start: p.plan_start, plan_end: p.plan_end },
      labels: { plan_start: '计划开始', plan_end: '计划结束' },
      send: (version) => pmApi.createMilestone(pid, built.body, version),
      successText: '里程碑已设定（权重合计不得超过 100%，否则 422 04_002_WEIGHT）',
      throwOnError: true,
      onSuccess: refreshAll,
    })
    if (res === undefined) throw new Error('__P4_VERSION_HANDLED__')
    createVisible.value = false
  } catch (err) {
    if (err instanceof Error && err.message === '__P4_VERSION_HANDLED__') {
      createVisible.value = false
      return
    }
    createError.value = describeProjectError(err as { status?: number; code?: string; message?: string })
  } finally {
    creating.value = false
  }
}

function openAction(row: Row, option: ProjectActionOption): void {
  if (!ctx.canDo(option.ruleId)) {
    ElMessage.warning(ctx.decisionOf(option.ruleId).reason)
    return
  }
  actionDialog.row = row
  actionDialog.option = option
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
  })
  if (!built.ok) throw new Error(built.error || '表单校验未通过')
  const id = str(row, 'id')
  const res = await ctx.runWrite<Row>({
    ruleId: option.ruleId,
    resource: 'pm-milestone',
    id,
    row,
    localBody: { result: row.result, title: row.title, due_on: row.due_on },
    labels: { result: '里程碑状态 result', title: '节点名称', due_on: '当前目标日' },
    send: (version) => pmApi.transition('pm-milestone', id, option.act, built.body, version),
    successText: `${option.label}成功（SM0405-1 ${option.act}）`,
    throwOnError: true,
    onSuccess: async () => {
      await refreshAll()
      if (detail.value && str(detail.value, 'id') === id) openDetail(id)
    },
  })
  if (res === undefined) throw new Error('__P4_VERSION_HANDLED__')
}

watch(
  () => pctx.projectId.value,
  () => {
    detail.value = null
    void loadMilestones()
    void loadAcceptances()
    void loadEvents()
  },
)

onMounted(async () => {
  if (denied.value) return
  await pctx.initProject()
  await loadMilestones()
  await loadAcceptances()
  await loadEvents()
})
</script>

<template>
  <div class="p4-page">
    <PageHeader
      title="里程碑与项目进度"
      ui-code="UI-04-02"
      description="进度时间轴、阶段权重与达成凭据；SM0405-1 确认/撤销/取消；合同收款节点触发与调整事实（CT-06 只写事实）"
      extra-meta="REQ-04-2.2 / API-04-002/032～034/063/073/081/091"
    />

    <el-alert v-if="denied" type="error" :closable="false" show-icon data-test="p4-milestones-denied" title="当前账号无里程碑列表访问权限（API-04-063），未发起任何业务请求。" />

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

    <P4ContractFactsCard v-if="contractId" :contract-id="contractId" />

    <el-row :gutter="12">
      <el-col :xs="24" :lg="15">
        <el-card shadow="never" style="margin-bottom: 12px">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>里程碑列表（API-04-063/081）</strong>
              <div class="actions-row">
                <el-tag type="info" data-test="p4-milestone-progress">加权进度 {{ canReadDetail() ? progress.percent : '—（需 API-04-081）' }}</el-tag>
                <el-button type="primary" size="small" :disabled="!canCreate()" data-test="p4-open-milestone" @click="openCreate">设定里程碑（API-04-002）</el-button>
              </div>
            </div>
          </template>
          <div v-if="!canCreate()" class="b3-inline-reason" data-test="p4-milestone-create-reason">{{ ctx.decisionOf('pm.project.milestone').reason }}</div>
          <div class="b3-filters">
            <el-select v-model="accFilter.result" clearable placeholder="里程碑状态" data-test="p4-milestone-filter" style="width: 150px">
              <el-option v-for="o in MILESTONE_RESULT_OPTIONS" :key="o.value" :label="`${o.label}（${o.value}）`" :value="o.value" />
            </el-select>
            <el-button type="primary" data-test="p4-milestone-search" @click="loadMilestones">查询</el-button>
            <el-button data-test="p4-milestone-reset" @click="accFilter.result = ''; loadMilestones()">重置筛选</el-button>
          </div>
          <el-alert v-if="listError" type="error" :closable="false" show-icon :title="projectErrText(listError)" style="margin-top: 10px" data-test="p4-milestone-error" />
          <el-table v-loading="loading" :data="milestones" size="small" border data-test="p4-milestones-table" style="margin-top: 10px">
            <el-table-column label="节点编号" width="100"><template #default="{ row }"><span class="mono">{{ pmText(row.code) }}</span></template></el-table-column>
            <el-table-column label="节点名称" min-width="140"><template #default="{ row }">{{ pmText(row.title) }}</template></el-table-column>
            <el-table-column label="当前目标日" width="120"><template #default="{ row }">{{ pmText(row.due_on) }}</template></el-table-column>
            <el-table-column label="状态" width="90">
              <template #default="{ row }"><el-tag size="small" :type="pmTone(row.result)">{{ milestoneLabel(row.result) }}</el-tag></template>
            </el-table-column>
            <el-table-column label="操作" min-width="230">
              <template #default="{ row }">
                <el-button v-if="session.can('API-04-081')" size="small" type="primary" link :data-test="`p4-milestone-open-${row.id}`" @click="openDetail(String(row.id))">详情</el-button>
                <template v-for="opt in milestoneActions(row)" :key="opt.act">
                  <el-button
                    size="small"
                    link
                    :type="opt.danger ? 'danger' : 'primary'"
                    :disabled="!ctx.canDo(opt.ruleId)"
                    :data-test="`p4-milestone-action-${opt.act}-${row.id}`"
                    @click="openAction(row, opt)"
                  >
                    {{ opt.label }}
                  </el-button>
                </template>
                <span v-if="!milestoneActions(row).length" class="muted" style="font-size: 12px">终态</span>
              </template>
            </el-table-column>
          </el-table>
          <EmptyBlock v-if="loadedOnce && !milestones.length && !loading" :filter-empty="Boolean(accFilter.result)" description="暂无里程碑（先设定里程碑以形成权重基线）" @clear="accFilter.result = ''; loadMilestones()" />
          <div class="muted" style="font-size: 12px; margin-top: 8px">节点达成须核验凭据文件；撤销/取消须审批依据；确认达成写交付节点事实并评估合同收款节点（CT-06）。</div>
        </el-card>

        <el-card v-if="detail || detailError" shadow="never" style="margin-bottom: 12px" data-test="p4-milestone-detail-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>里程碑详情（API-04-081）</strong>
              <el-button size="small" text @click="detail = null; detailError = ''">关闭详情</el-button>
            </div>
          </template>
          <el-alert v-if="detailError" type="error" :closable="false" show-icon :title="detailError" data-test="p4-milestone-detail-error" />
          <el-descriptions v-else-if="detail" :column="2" size="small" border>
            <el-descriptions-item label="节点编号">{{ pmText(detail.code) }}</el-descriptions-item>
            <el-descriptions-item label="节点名称">{{ pmText(detail.title) }}</el-descriptions-item>
            <el-descriptions-item label="原基线日 baseline_on"><span data-test="p4-milestone-baseline">{{ pmText(detail.baseline_on) }}</span></el-descriptions-item>
            <el-descriptions-item label="当前目标日 due_on"><span data-test="p4-milestone-due">{{ pmText(detail.due_on) }}</span></el-descriptions-item>
            <el-descriptions-item label="权重 weight">{{ pmText(detail.weight) }}</el-descriptions-item>
            <el-descriptions-item label="状态 result">{{ milestoneLabel(detail.result) }}</el-descriptions-item>
            <el-descriptions-item label="确认时间 confirmed_at">{{ pmText(detail.confirmed_at) }}</el-descriptions-item>
            <el-descriptions-item label="达成凭据 proof_id"><span class="mono">{{ pmText(detail.proof_id) }}</span></el-descriptions-item>
            <el-descriptions-item label="责任人 owner_id"><span class="mono">{{ pmText(detail.owner_id) }}</span></el-descriptions-item>
            <el-descriptions-item label="创建/更新时间">{{ pmText(detail.created_at) }} / {{ pmText(detail.updated_at) }}</el-descriptions-item>
          </el-descriptions>
        </el-card>
      </el-col>

      <el-col :xs="24" :lg="9">
        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-acc-round-card">
          <template #header><strong>验收轮次概览（API-04-073/091；完整办理见 UI-04-08）</strong></template>
          <div class="b3-filters">
            <el-select v-model="accFilter.conclusion" clearable placeholder="验收结论" data-test="p4-acc-filter" style="width: 150px">
              <el-option v-for="o in ACCEPTANCE_CONCLUSION_OPTIONS" :key="o.value" :label="`${o.label}（${o.value}）`" :value="o.value" />
            </el-select>
            <el-button type="primary" size="small" data-test="p4-acc-search" @click="loadAcceptances">查询</el-button>
          </div>
          <el-alert v-if="accError" type="error" :closable="false" show-icon :title="projectErrText(accError)" style="margin-top: 8px" />
          <el-table :data="acceptances" size="small" border data-test="p4-acc-table" style="margin-top: 8px">
            <el-table-column label="提验号" min-width="110"><template #default="{ row }"><span class="mono">{{ pmText(row.request_no) }}</span></template></el-table-column>
            <el-table-column label="轮次" width="60"><template #default="{ row }">第 {{ pmText(row.round_no) }} 轮</template></el-table-column>
            <el-table-column label="截止" width="110"><template #default="{ row }">{{ pmText(row.due_on) }}</template></el-table-column>
            <el-table-column label="结论" width="90"><template #default="{ row }"><span data-test="`p4-acc-conclusion-${row.id}`">{{ pmText(row.conclusion) }}</span></template></el-table-column>
          </el-table>
          <div v-if="!acceptances.length" class="muted" style="font-size: 12px; margin-top: 6px">暂无验收轮次或缺少 API-04-073 权限。</div>
        </el-card>

        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-milestone-event-card">
          <template #header><strong>项目动态（API-04-075）</strong></template>
          <el-table :data="events" size="small" border data-test="p4-milestone-events">
            <el-table-column label="事件" min-width="180"><template #default="{ row }">{{ projectEventKindLabel(row.kind) }}</template></el-table-column>
            <el-table-column label="更新时间" min-width="150"><template #default="{ row }">{{ pmText(row.updated_at) }}</template></el-table-column>
          </el-table>
        </el-card>
      </el-col>
    </el-row>

    <P4DeferredCard />

    <el-dialog v-model="createVisible" title="设定里程碑（API-04-002）" width="620px" style="max-width: calc(100vw - 32px)" :close-on-click-modal="false">
      <el-alert v-if="createError" type="error" :closable="false" show-icon :title="createError" style="margin-bottom: 10px" data-test="p4-milestone-create-error" />
      <el-form label-position="top">
        <el-row :gutter="10">
          <el-col :xs="24" :md="8">
            <el-form-item label="节点编号 code（≤48 字）" required>
              <el-input v-model="form.code" maxlength="48" data-test="p4-ms-code" />
            </el-form-item>
          </el-col>
          <el-col :xs="24" :md="16">
            <el-form-item label="节点名称 title（≤160 字；关键字用于收款节点匹配）" required>
              <el-input v-model="form.title" maxlength="160" data-test="p4-ms-title" />
            </el-form-item>
          </el-col>
          <el-col :xs="24" :md="12">
            <el-form-item label="责任人 owner_id（员工 UUID）" required>
              <el-input v-model="form.ownerId" class="mono" data-test="p4-ms-owner" />
            </el-form-item>
          </el-col>
          <el-col :xs="12" :md="6">
            <el-form-item label="期限 due_on" required>
              <el-input v-model="form.dueOn" placeholder="YYYY-MM-DD" data-test="p4-ms-due" />
            </el-form-item>
          </el-col>
          <el-col :xs="12" :md="6">
            <el-form-item label="权重 weight（0~1）" required>
              <el-input v-model="form.weight" data-test="p4-ms-weight" />
            </el-form-item>
          </el-col>
        </el-row>
        <el-form-item label="达成条件 criteria（逗号/换行分隔，至少 1 项）" required>
          <el-input v-model="form.criteriaText" placeholder="上线完成,验收签字" data-test="p4-ms-criteria" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="creating" @click="createVisible = false">取消</el-button>
        <el-button type="primary" :loading="creating" data-test="p4-ms-submit" @click="submitCreate">保存里程碑</el-button>
      </template>
    </el-dialog>

    <P4ActionDialog
      v-model="actionDialog.visible"
      :title="actionDialog.option ? `${actionDialog.option.label}（${actionDialog.option.act}）` : '里程碑动作'"
      :target-summary="actionDialog.row ? `${str(actionDialog.row, 'code')} · ${str(actionDialog.row, 'title')}` : ''"
      :impact-text="actionDialog.option?.impactText"
      :danger="Boolean(actionDialog.option?.danger)"
      :reason-default="actionDialog.option?.reasonDefault"
      :needs-evidence="Boolean(actionDialog.option?.needsEvidence)"
      :evidence-hint="actionDialog.option?.evidenceHint"
      :needs-approval="actionDialog.option?.needsApproval || 'none'"
      :approval-hint="actionDialog.option?.approvalHint"
      :needs-conclusion="Boolean(actionDialog.option?.needsConclusion)"
      :conclusion-hint="actionDialog.option?.conclusionHint"
      :submit="submitAction"
    />
  </div>
</template>
