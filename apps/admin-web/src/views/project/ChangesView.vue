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
  CHANGE_BASELINE_NOTE,
  CHANGE_STATUS_OPTIONS,
  buildProjectActionBody,
  buildProjectChangeBody,
  changeActions,
  changeLabel,
  describeProjectError,
  pmMoney,
  pmText,
  pmTone,
  projectErrText,
  type ProjectActionOption,
} from '@/lib/projectLogic'

const session = useSessionStore()
const ctx = useP4Context()
const pctx = useP4Project()

const denied = computed(() => !session.can('API-04-069'))
const changes = ref<Row[]>([])
const loading = ref(false)
const loadedOnce = ref(false)
const listError = ref<unknown>(null)
const filters = reactive({ status: '' })
const detail = ref<Row | null>(null)
const detailError = ref('')

const createVisible = ref(false)
const createError = ref('')
const creating = ref(false)
const form = reactive({ scope: '', endsOn: '', milestonesText: '', delta: '0.00' })

const actionDialog = reactive({ visible: false, option: null as ProjectActionOption | null, row: null as Row | null })

const canCreate = () => ctx.canDo('pm.project.change')
const canReadDetail = () => session.can('API-04-087')
const projectStatus = computed(() => (pctx.project.value ? str(pctx.project.value, 'status') : ''))
const baselineReady = computed(() => ['planned', 'running', 'review', 'paused'].includes(projectStatus.value))

function changeQuery(): Record<string, string | number> {
  const q: Record<string, string | number> = { limit: 50 }
  if (pctx.projectId.value) q.project_id = pctx.projectId.value
  if (filters.status) q.status = filters.status
  return q
}

async function loadChanges(): Promise<void> {
  if (denied.value) return
  loading.value = true
  listError.value = null
  try {
    const res = await pmApi.listChanges(changeQuery())
    if (canReadDetail()) {
      changes.value = await Promise.all(res.items.map((c) => pmApi.getChange(str(c, 'id')).catch(() => c)))
    } else {
      changes.value = res.items
    }
    loadedOnce.value = true
  } catch (err) {
    listError.value = err
    changes.value = []
  } finally {
    loading.value = false
  }
}

async function refreshAll(): Promise<void> {
  await pctx.refreshProject()
  await loadChanges()
}

function openDetail(id: string): void {
  detailError.value = ''
  if (!canReadDetail()) {
    detailError.value = '当前账号缺少 API-04-087（项目变更详情读取），不发起详情请求。'
    detail.value = null
    return
  }
  pmApi
    .getChange(id)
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
    ElMessage.warning(ctx.decisionOf('pm.project.change').reason)
    return
  }
  if (!pctx.project.value) {
    ElMessage.warning('请先选择项目')
    return
  }
  createError.value = ''
  form.scope = ''
  form.endsOn = str(pctx.project.value, 'plan_end').slice(0, 10)
  form.milestonesText = ''
  form.delta = '0.00'
  createVisible.value = true
}

async function submitCreate(): Promise<void> {
  createError.value = ''
  const p = pctx.project.value
  if (!p) return
  const built = buildProjectChangeBody({
    scope: form.scope,
    endsOn: form.endsOn,
    milestonesText: form.milestonesText,
    delta: form.delta,
  })
  if (!built.ok) {
    createError.value = built.error || '表单校验未通过'
    return
  }
  creating.value = true
  try {
    const pid = str(p, 'id')
    const res = await ctx.runWrite<Row>({
      ruleId: 'pm.project.change',
      resource: 'pm-project',
      id: pid,
      row: p,
      localBody: { status: p.status, plan_end: p.plan_end },
      labels: { status: '项目状态', plan_end: '计划结束' },
      send: (version) => pmApi.createChange(pid, built.body, version),
      successText: '范围变更草稿已拟定（原基线由服务端冻结）',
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
    resource: 'pm-change',
    id,
    row,
    localBody: { status: row.status, request_no: row.request_no, delta: row.delta },
    labels: { status: '变更单状态 status', request_no: '变更单号', delta: '预计价差 delta' },
    send: (version) => pmApi.transition('pm-change', id, option.act, built.body, version),
    successText: `${option.label}成功（SM0411-1 ${option.act}）`,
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
    void loadChanges()
  },
)

onMounted(async () => {
  if (denied.value) return
  await pctx.initProject()
  await loadChanges()
})
</script>

<template>
  <div class="p4-page">
    <PageHeader
      title="范围变更与延期"
      ui-code="UI-04-06"
      description="拟定范围变更（服务端冻结原基线）、影响预览与客户确认记录；SM0411-1 申请/驳回/请求确认/内部调整/确认/关闭；金额差额以生效合同变更为准（B3 模块 03）"
      extra-meta="REQ-04-2.3 / API-04-007/045～050/069/087"
    />

    <el-alert v-if="denied" type="error" :closable="false" show-icon data-test="p4-changes-denied" title="当前账号无项目变更列表访问权限（API-04-069），未发起任何业务请求。" />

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

    <el-alert type="info" :closable="false" show-icon :title="CHANGE_BASELINE_NOTE" style="margin-bottom: 12px" data-test="p4-change-baseline-note" />

    <el-row :gutter="12">
      <el-col :xs="24" :lg="15">
        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-changes-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>项目变更列表（API-04-069/087；SM0411-1）</strong>
              <el-button type="primary" size="small" :disabled="!canCreate()" data-test="p4-open-change" @click="openCreate">拟定范围变更（API-04-007）</el-button>
            </div>
          </template>
          <div v-if="!canCreate()" class="b3-inline-reason" data-test="p4-change-create-reason">{{ ctx.decisionOf('pm.project.change').reason }}</div>
          <div v-if="pctx.project.value && !baselineReady" class="b3-inline-reason" data-test="p4-change-baseline-warning">
            当前项目状态「{{ projectStatus }}」不满足拟定变更条件（须 planned/running/review/paused 且已设定里程碑，否则 409 04_007_BASELINE）。
          </div>
          <div class="b3-filters">
            <el-select v-model="filters.status" clearable placeholder="变更状态" data-test="p4-change-filter" style="width: 150px">
              <el-option v-for="o in CHANGE_STATUS_OPTIONS" :key="o.value" :label="`${o.label}（${o.value}）`" :value="o.value" />
            </el-select>
            <el-button type="primary" data-test="p4-change-search" @click="loadChanges">查询</el-button>
            <el-button data-test="p4-change-reset" @click="filters.status = ''; loadChanges()">重置筛选</el-button>
          </div>
          <el-alert v-if="listError" type="error" :closable="false" show-icon :title="projectErrText(listError)" style="margin-top: 10px" data-test="p4-change-list-error" />
          <el-table v-loading="loading" :data="changes" size="small" border style="margin-top: 10px" data-test="p4-changes-table">
            <el-table-column label="变更单号" min-width="130"><template #default="{ row }"><span class="mono">{{ pmText(row.request_no) }}</span></template></el-table-column>
            <el-table-column label="状态" width="90">
              <template #default="{ row }"><el-tag size="small" :type="pmTone(row.status)" :data-test="`p4-change-status-${row.id}`">{{ changeLabel(row.status) }}</el-tag></template>
            </el-table-column>
            <el-table-column label="预计价差 delta" min-width="120"><template #default="{ row }"><span class="mono">{{ pmMoney(row.delta) }}</span></template></el-table-column>
            <el-table-column label="版本" width="70"><template #default="{ row }"><span class="mono">v{{ pmText(row.row_version) }}</span></template></el-table-column>
            <el-table-column label="操作" min-width="260">
              <template #default="{ row }">
                <el-button v-if="canReadDetail()" size="small" type="primary" link :data-test="`p4-change-open-${row.id}`" @click="openDetail(String(row.id))">详情</el-button>
                <template v-for="opt in changeActions(row)" :key="opt.act">
                  <el-button
                    size="small"
                    link
                    :type="opt.danger ? 'danger' : 'primary'"
                    :disabled="!ctx.canDo(opt.ruleId)"
                    :data-test="`p4-change-action-${opt.act}-${row.id}`"
                    @click="openAction(row, opt)"
                  >
                    {{ opt.label }}
                  </el-button>
                </template>
                <span v-if="!changeActions(row).length" class="muted" style="font-size: 12px">终态</span>
              </template>
            </el-table-column>
          </el-table>
          <EmptyBlock v-if="loadedOnce && !changes.length && !loading" :filter-empty="Boolean(filters.status)" description="暂无项目变更" @clear="filters.status = ''; loadChanges()" />
          <div class="muted" style="font-size: 12px; margin-top: 8px">
            客户确认/退回（SM0411-1-A05/A06）由客户中心 UI-04-11（API-04-016）驱动，员工侧不提供客户确认替代按钮；请求确认须已有内审记录或携带绑定审批单（否则 422 04_047_EVIDENCE）。
          </div>
        </el-card>

        <el-card v-if="detail || detailError" shadow="never" style="margin-bottom: 12px" data-test="p4-change-detail-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>项目变更详情（API-04-087）</strong>
              <el-button size="small" text @click="detail = null; detailError = ''">关闭详情</el-button>
            </div>
          </template>
          <el-alert v-if="detailError" type="error" :closable="false" show-icon :title="detailError" data-test="p4-change-detail-error" />
          <el-descriptions v-else-if="detail" :column="2" size="small" border>
            <el-descriptions-item label="变更单号 request_no">{{ pmText(detail.request_no) }}</el-descriptions-item>
            <el-descriptions-item label="状态 status">{{ changeLabel(detail.status) }}</el-descriptions-item>
            <el-descriptions-item label="预计价差 delta"><span class="mono" data-test="p4-change-delta">{{ pmMoney(detail.delta) }}</span></el-descriptions-item>
            <el-descriptions-item label="关联需求 requirement_id"><span class="mono">{{ pmText(detail.requirement_id) }}</span></el-descriptions-item>
            <el-descriptions-item label="合同变更 contract_change_id"><span class="mono" data-test="p4-change-contract-change">{{ pmText(detail.contract_change_id) }}</span></el-descriptions-item>
            <el-descriptions-item label="审批 approval_id"><span class="mono">{{ pmText(detail.approval_id) }}</span></el-descriptions-item>
            <el-descriptions-item label="客户确认凭据 client_proof_id"><span class="mono">{{ pmText(detail.client_proof_id) }}</span></el-descriptions-item>
            <el-descriptions-item label="行版本 row_version"><span class="mono">v{{ pmText(detail.row_version) }}</span></el-descriptions-item>
            <el-descriptions-item label="创建/更新时间" :span="2">{{ pmText(detail.created_at) }} / {{ pmText(detail.updated_at) }}</el-descriptions-item>
          </el-descriptions>
          <div class="muted" style="font-size: 12px; margin-top: 8px" data-test="p4-change-detail-note">
            服务端最小字段投影未返回 before_spec / after_spec 明细：原基线由服务端冻结、对客范围摘要由客户门户 API-04-018 返回；生效后排期以项目详情 plan_end 为准，金额差额以生效合同变更（API-03-030）为准，员工端不伪造基线对照。
          </div>
        </el-card>
      </el-col>

      <el-col :xs="24" :lg="9">
        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-change-impact-card">
          <template #header><strong>影响与客户确认口径</strong></template>
          <ul class="p4-note-list">
            <li>拟定变更：服务端冻结原范围与里程碑基线，写入 before_spec / after_spec；结束后日期不得早于计划开始。</li>
            <li>申请（A01）：未携带审批单进入 review 挂起待 B5 审批中心；携带已通过审批单一次性消费并登记。</li>
            <li>请求确认（A03）：改变对客承诺前须已有内审记录或携带绑定审批；随后客户在 UI-04-11 确认或退回。</li>
            <li>内部调整（A04）：范围内无承诺变化，须审批依据；按新排期更新项目 plan_end 基线。</li>
            <li>确认（A05）：客户同意且必要协议生效后更新基线；差额非零写 contract_change_pending 事实，不改合同金额。</li>
            <li>关闭（A07）：调整已验证，须审批依据；关闭后不可再次申请（422 04_045_STATE）。</li>
          </ul>
        </el-card>
      </el-col>
    </el-row>

    <P4DeferredCard />

    <el-dialog v-model="createVisible" title="拟定范围变更（API-04-007）" width="640px" style="max-width: calc(100vw - 32px)" :close-on-click-modal="false">
      <el-alert v-if="createError" type="error" :closable="false" show-icon :title="createError" style="margin-bottom: 10px" data-test="p4-chg-create-error" />
      <el-form label-position="top">
        <el-form-item label="新范围说明 after_spec.scope（≤4000 字）" required>
          <el-input v-model="form.scope" type="textarea" :rows="3" maxlength="4000" data-test="p4-chg-scope" />
        </el-form-item>
        <el-row :gutter="10">
          <el-col :xs="12" :md="12">
            <el-form-item label="新结束日期 after_spec.ends_on（不早于计划开始）" required>
              <el-input v-model="form.endsOn" placeholder="YYYY-MM-DD" data-test="p4-chg-ends" />
            </el-form-item>
          </el-col>
          <el-col :xs="12" :md="12">
            <el-form-item label="预计价差 delta（金额文本，可为负）" required>
              <el-input v-model="form.delta" placeholder="0.00" data-test="p4-chg-delta" />
            </el-form-item>
          </el-col>
        </el-row>
        <el-form-item label="受影响里程碑 UUID（after_spec.milestones，逗号/换行分隔，可空）">
          <el-input v-model="form.milestonesText" class="mono" type="textarea" :rows="2" data-test="p4-chg-milestones" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="creating" @click="createVisible = false">取消</el-button>
        <el-button type="primary" :loading="creating" data-test="p4-chg-submit" @click="submitCreate">保存变更草稿</el-button>
      </template>
    </el-dialog>

    <P4ActionDialog
      v-model="actionDialog.visible"
      :title="actionDialog.option ? `${actionDialog.option.label}（${actionDialog.option.act}）` : '变更动作'"
      :target-summary="actionDialog.row ? `${str(actionDialog.row, 'request_no')} · ${changeLabel(actionDialog.row.status)}` : ''"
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

<style scoped>
.p4-note-list {
  margin: 0;
  padding-left: 18px;
  font-size: 13px;
  line-height: 22px;
  color: var(--el-text-color-regular);
}
</style>
