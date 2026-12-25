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
import { todayInBusinessTz } from '@/lib/time'
import {
  DEFECT_STATUS_OPTIONS,
  buildDefectBody,
  buildProjectActionBody,
  buildRiskBody,
  defectActions,
  defectLabel,
  describeProjectError,
  isOverdueDate,
  pmTone,
  pmText,
  projectErrText,
  riskResolution,
  type ProjectActionOption,
} from '@/lib/projectLogic'

const session = useSessionStore()
const ctx = useP4Context()
const pctx = useP4Project()

const denied = computed(() => !session.can('API-04-068'))
const today = todayInBusinessTz(new Date())

const risks = ref<Row[]>([])
const defects = ref<Row[]>([])
const loading = ref(false)
const loadedOnce = ref(false)
const listError = ref<unknown>(null)
const defectFilter = reactive({ status: '' })

const riskVisible = ref(false)
const riskError = ref('')
const riskSaving = ref(false)
const riskForm = reactive({ ownerId: '', severity: '中', description: '', mitigation: '', dueOn: '' })

const defectVisible = ref(false)
const defectError = ref('')
const defectSaving = ref(false)
const defectForm = reactive({ foundVersion: '', environment: '', detail: '', severity: '阻断', ownerId: '' })

const actionDialog = reactive({ visible: false, option: null as ProjectActionOption | null, row: null as Row | null })

const canCreateRisk = () => ctx.canDo('pm.project.risk')
const canCreateDefect = () => ctx.canDo('pm.project.defect')
const openBlockingDefects = computed(() => defects.value.filter((d) => ['open', 'retest', 'reopened'].includes(str(d, 'status'))).length)
const openRisks = computed(() => risks.value.filter((r) => !r.closed_at).length)

async function loadRisks(): Promise<void> {
  if (denied.value) return
  const q: Record<string, string | number> = { limit: 50 }
  if (pctx.projectId.value) q.project_id = pctx.projectId.value
  const res = await pmApi.listRisks(q)
  if (session.can('API-04-086')) {
    risks.value = await Promise.all(res.items.map((r) => pmApi.getRisk(str(r, 'id')).catch(() => r)))
  } else {
    risks.value = res.items
  }
}

async function loadDefects(): Promise<void> {
  if (denied.value || !session.can('API-04-070')) {
    defects.value = []
    return
  }
  const q: Record<string, string | number> = { limit: 50 }
  if (pctx.projectId.value) q.project_id = pctx.projectId.value
  if (defectFilter.status) q.status = defectFilter.status
  const res = await pmApi.listDefects(q)
  if (session.can('API-04-088')) {
    defects.value = await Promise.all(res.items.map((d) => pmApi.getDefect(str(d, 'id')).catch(() => d)))
  } else {
    defects.value = res.items
  }
}

async function loadAll(): Promise<void> {
  if (denied.value) return
  loading.value = true
  listError.value = null
  try {
    await loadRisks()
    await loadDefects()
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

function openCreateRisk(): void {
  if (!canCreateRisk()) {
    ElMessage.warning(ctx.decisionOf('pm.project.risk').reason)
    return
  }
  if (!pctx.project.value) {
    ElMessage.warning('请先选择项目')
    return
  }
  riskError.value = ''
  riskForm.ownerId = ''
  riskForm.severity = '中'
  riskForm.description = ''
  riskForm.mitigation = ''
  riskForm.dueOn = ''
  riskVisible.value = true
}

async function submitRisk(): Promise<void> {
  riskError.value = ''
  const p = pctx.project.value
  if (!p) return
  const built = buildRiskBody({
    ownerId: riskForm.ownerId,
    severity: riskForm.severity,
    description: riskForm.description,
    mitigation: riskForm.mitigation,
    dueOn: riskForm.dueOn,
  })
  if (!built.ok) {
    riskError.value = built.error || '表单校验未通过'
    return
  }
  riskSaving.value = true
  try {
    const pid = str(p, 'id')
    const res = await ctx.runWrite<Row>({
      ruleId: 'pm.project.risk',
      resource: 'pm-project',
      id: pid,
      row: p,
      send: (version) => pmApi.createRisk(pid, built.body, version),
      successText: '交付风险已登记（责任人须有效在职；解除与到期巡检归 B4/B6）',
      throwOnError: true,
      onSuccess: refreshAll,
    })
    if (res === undefined) throw new Error('__P4_VERSION_HANDLED__')
    riskVisible.value = false
  } catch (err) {
    if (err instanceof Error && err.message === '__P4_VERSION_HANDLED__') {
      riskVisible.value = false
      return
    }
    riskError.value = describeProjectError(err as { status?: number; code?: string; message?: string })
  } finally {
    riskSaving.value = false
  }
}

function openCreateDefect(): void {
  if (!canCreateDefect()) {
    ElMessage.warning(ctx.decisionOf('pm.project.defect').reason)
    return
  }
  if (!pctx.project.value) {
    ElMessage.warning('请先选择项目')
    return
  }
  defectError.value = ''
  defectForm.foundVersion = ''
  defectForm.environment = ''
  defectForm.detail = ''
  defectForm.severity = '阻断'
  defectForm.ownerId = ''
  defectVisible.value = true
}

async function submitDefect(): Promise<void> {
  defectError.value = ''
  const p = pctx.project.value
  if (!p) return
  const built = buildDefectBody({
    foundVersion: defectForm.foundVersion,
    environment: defectForm.environment,
    detail: defectForm.detail,
    severity: defectForm.severity,
    ownerId: defectForm.ownerId,
  })
  if (!built.ok) {
    defectError.value = built.error || '表单校验未通过'
    return
  }
  defectSaving.value = true
  try {
    const pid = str(p, 'id')
    const res = await ctx.runWrite<Row>({
      ruleId: 'pm.project.defect',
      resource: 'pm-project',
      id: pid,
      row: p,
      send: (version) => pmApi.createDefect(pid, built.body, version),
      successText: '缺陷已登记（阻断缺陷须复测通过后关闭，期间禁止上线与提验）',
      throwOnError: true,
      onSuccess: refreshAll,
    })
    if (res === undefined) throw new Error('__P4_VERSION_HANDLED__')
    defectVisible.value = false
  } catch (err) {
    if (err instanceof Error && err.message === '__P4_VERSION_HANDLED__') {
      defectVisible.value = false
      return
    }
    defectError.value = describeProjectError(err as { status?: number; code?: string; message?: string })
  } finally {
    defectSaving.value = false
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
    resource: 'pm-defect',
    id,
    row,
    localBody: { status: row.status, severity: row.severity },
    labels: { status: '缺陷状态 status', severity: '严重度' },
    send: (version) => pmApi.transition('pm-defect', id, option.act, built.body, version),
    successText: `${option.label}成功（SM0412-1 ${option.act}）`,
    throwOnError: true,
    onSuccess: refreshAll,
  })
  if (res === undefined) throw new Error('__P4_VERSION_HANDLED__')
}

watch(
  () => pctx.projectId.value,
  () => {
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
      title="风险与缺陷"
      ui-code="UI-04-05"
      description="风险清单、缺陷队列与整改轨迹；SM0412-1 修复（须凭据）/复测通过（复测人≠责任人）/重开；风险解除与到期巡检未挂载，派生处理状态并注明归属 B4/B6"
      extra-meta="REQ-04-2.3 / API-04-006/008/051～053/068/070/086/088"
    />

    <el-alert v-if="denied" type="error" :closable="false" show-icon data-test="p4-risks-denied" title="当前账号无风险与阻塞列表访问权限（API-04-068），未发起任何业务请求。" />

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

    <el-alert v-if="listError" type="error" :closable="false" show-icon :title="projectErrText(listError)" style="margin-bottom: 12px" data-test="p4-risks-list-error" />

    <el-card shadow="never" style="margin-bottom: 12px">
      <div class="actions-row">
        <el-tag type="warning" data-test="p4-risk-open-count">未解除风险 {{ openRisks }}</el-tag>
        <el-tag type="danger" data-test="p4-defect-open-count">未关闭阻断缺陷 {{ openBlockingDefects }}</el-tag>
        <span class="muted" style="font-size: 12px">未关闭阻断缺陷或阻断风险禁止申请上线/部署与项目整体提验（409 04_009_CHECKLIST / 04_024_GUARD）。</span>
      </div>
    </el-card>

    <el-row :gutter="12">
      <el-col :xs="24" :lg="12">
        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-risks-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>风险清单（API-04-068/086；派生处理状态）</strong>
              <el-button type="primary" size="small" :disabled="!canCreateRisk()" data-test="p4-open-risk" @click="openCreateRisk">登记风险（API-04-006）</el-button>
            </div>
          </template>
          <div v-if="!canCreateRisk()" class="b3-inline-reason" data-test="p4-risk-create-reason">{{ ctx.decisionOf('pm.project.risk').reason }}</div>
          <el-table v-loading="loading" :data="risks" size="small" border data-test="p4-risks-table">
            <el-table-column label="等级" width="70"><template #default="{ row }">{{ pmText(row.severity) }}</template></el-table-column>
            <el-table-column label="责任人" min-width="150"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ pmText(row.owner_id) }}</span></template></el-table-column>
            <el-table-column label="处理期限" width="110"><template #default="{ row }">{{ pmText(row.due_on) }}</template></el-table-column>
            <el-table-column label="派生处理状态" min-width="190">
              <template #default="{ row }">
                <el-tag size="small" :type="riskResolution(row, today).tone" :data-test="`p4-risk-resolution-${row.id}`">{{ riskResolution(row, today).label }}</el-tag>
              </template>
            </el-table-column>
            <el-table-column label="解除时间" min-width="150"><template #default="{ row }">{{ row.closed_at ? pmText(row.closed_at) : '—' }}</template></el-table-column>
          </el-table>
          <EmptyBlock v-if="loadedOnce && !risks.length && !loading" description="暂无风险记录" />
          <div class="actions-row" style="margin-top: 10px">
            <el-button size="small" disabled data-test="p4-risk-resolve-disabled">解除风险（未挂载）</el-button>
            <span class="b3-inline-reason" data-test="p4-risk-resolve-note">风险解除（SM0410-1）无独立 API（B3-D-21）；本页仅登记并按 closed_at/due_on 派生处理状态，解除与到期巡检 Worker 归属 B4/B6；到期不自动解除。</span>
          </div>
        </el-card>
      </el-col>

      <el-col :xs="24" :lg="12">
        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-defects-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>缺陷队列（API-04-070/088；SM0412-1）</strong>
              <el-button type="primary" size="small" :disabled="!canCreateDefect()" data-test="p4-open-defect" @click="openCreateDefect">登记缺陷（API-04-008）</el-button>
            </div>
          </template>
          <div v-if="!canCreateDefect()" class="b3-inline-reason" data-test="p4-defect-create-reason">{{ ctx.decisionOf('pm.project.defect').reason }}</div>
          <div class="b3-filters">
            <el-select v-model="defectFilter.status" clearable placeholder="缺陷状态" data-test="p4-defect-filter" style="width: 150px">
              <el-option v-for="o in DEFECT_STATUS_OPTIONS" :key="o.value" :label="`${o.label}（${o.value}）`" :value="o.value" />
            </el-select>
            <el-button type="primary" size="small" data-test="p4-defect-search" @click="loadDefects">查询缺陷</el-button>
          </div>
          <el-table v-loading="loading" :data="defects" size="small" border style="margin-top: 8px" data-test="p4-defects-table">
            <el-table-column label="发现版本" width="100"><template #default="{ row }">{{ pmText(row.found_version) }}</template></el-table-column>
            <el-table-column label="环境" width="90"><template #default="{ row }">{{ pmText(row.environment) }}</template></el-table-column>
            <el-table-column label="严重度" width="70"><template #default="{ row }">{{ pmText(row.severity) }}</template></el-table-column>
            <el-table-column label="状态" width="80">
              <template #default="{ row }"><el-tag size="small" :type="pmTone(row.status)" :data-test="`p4-defect-status-${row.id}`">{{ defectLabel(row.status) }}</el-tag></template>
            </el-table-column>
            <el-table-column label="操作" min-width="170">
              <template #default="{ row }">
                <template v-for="opt in defectActions(row)" :key="opt.act">
                  <el-button
                    size="small"
                    link
                    :type="opt.danger ? 'danger' : 'primary'"
                    :disabled="!ctx.canDo(opt.ruleId)"
                    :data-test="`p4-defect-action-${opt.act}-${row.id}`"
                    @click="openAction(row, opt)"
                  >
                    {{ opt.label }}
                  </el-button>
                </template>
                <span v-if="!defectActions(row).length" class="muted" style="font-size: 12px">终态</span>
              </template>
            </el-table-column>
          </el-table>
          <div class="muted" style="font-size: 12px; margin-top: 8px">修复须提交已就绪凭据（evidence_ids）；复测通过须填结论且复测人不得为缺陷责任人本人（409 04_052_GUARD）；复测不通过或复现可重开并恢复阻断。</div>
        </el-card>
      </el-col>
    </el-row>

    <P4DeferredCard />

    <el-dialog v-model="riskVisible" title="登记交付风险（API-04-006）" width="600px" style="max-width: calc(100vw - 32px)" :close-on-click-modal="false">
      <el-alert v-if="riskError" type="error" :closable="false" show-icon :title="riskError" style="margin-bottom: 10px" data-test="p4-risk-create-error" />
      <el-form label-position="top">
        <el-row :gutter="10">
          <el-col :xs="24" :md="12">
            <el-form-item label="责任人 owner_id（有效在职员工 UUID）" required>
              <el-input v-model="riskForm.ownerId" class="mono" data-test="p4-risk-owner" />
            </el-form-item>
          </el-col>
          <el-col :xs="12" :md="6">
            <el-form-item label="等级 severity（≤16 字）" required>
              <el-input v-model="riskForm.severity" maxlength="16" data-test="p4-risk-severity" />
            </el-form-item>
          </el-col>
          <el-col :xs="12" :md="6">
            <el-form-item label="处理期限 due_on" required>
              <el-input v-model="riskForm.dueOn" placeholder="YYYY-MM-DD" data-test="p4-risk-due" />
            </el-form-item>
          </el-col>
        </el-row>
        <el-form-item label="风险说明 description（≤2000 字）" required>
          <el-input v-model="riskForm.description" type="textarea" :rows="2" maxlength="2000" data-test="p4-risk-desc" />
        </el-form-item>
        <el-form-item label="应对措施 mitigation（≤2000 字）" required>
          <el-input v-model="riskForm.mitigation" type="textarea" :rows="2" maxlength="2000" data-test="p4-risk-mitigation" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="riskSaving" @click="riskVisible = false">取消</el-button>
        <el-button type="primary" :loading="riskSaving" data-test="p4-risk-submit" @click="submitRisk">登记风险</el-button>
      </template>
    </el-dialog>

    <el-dialog v-model="defectVisible" title="登记缺陷（API-04-008）" width="620px" style="max-width: calc(100vw - 32px)" :close-on-click-modal="false">
      <el-alert v-if="defectError" type="error" :closable="false" show-icon :title="defectError" style="margin-bottom: 10px" data-test="p4-defect-create-error" />
      <el-form label-position="top">
        <el-row :gutter="10">
          <el-col :xs="12" :md="8">
            <el-form-item label="发现版本 found_version" required>
              <el-input v-model="defectForm.foundVersion" maxlength="64" data-test="p4-defect-version" />
            </el-form-item>
          </el-col>
          <el-col :xs="12" :md="8">
            <el-form-item label="环境 environment" required>
              <el-input v-model="defectForm.environment" maxlength="80" data-test="p4-defect-env" />
            </el-form-item>
          </el-col>
          <el-col :xs="12" :md="8">
            <el-form-item label="严重度 severity（如 阻断）" required>
              <el-input v-model="defectForm.severity" maxlength="16" data-test="p4-defect-severity" />
            </el-form-item>
          </el-col>
        </el-row>
        <el-form-item label="复现过程 detail（≤4000 字）" required>
          <el-input v-model="defectForm.detail" type="textarea" :rows="3" maxlength="4000" data-test="p4-defect-detail" />
        </el-form-item>
        <el-form-item label="责任人 owner_id（有效在职员工 UUID；复测人须另选他人）" required>
          <el-input v-model="defectForm.ownerId" class="mono" data-test="p4-defect-owner" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="defectSaving" @click="defectVisible = false">取消</el-button>
        <el-button type="primary" :loading="defectSaving" data-test="p4-defect-submit" @click="submitDefect">登记缺陷</el-button>
      </template>
    </el-dialog>

    <P4ActionDialog
      v-model="actionDialog.visible"
      :title="actionDialog.option ? `${actionDialog.option.label}（${actionDialog.option.act}）` : '缺陷动作'"
      :target-summary="actionDialog.row ? `${str(actionDialog.row, 'found_version')} · ${defectLabel(actionDialog.row.status)}` : ''"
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
