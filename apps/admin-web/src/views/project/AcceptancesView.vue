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
  NO_AUTO_PASS_NOTE,
  OFFLINE_DUAL_REVIEW_NOTE,
  acceptanceActions,
  acceptanceLabel,
  acceptItemLabel,
  buildAcceptanceBody,
  buildHandoverBody,
  buildProjectActionBody,
  handoverReceiptLabel,
  isOverdueDate,
  pmText,
  pmTone,
  projectErrText,
  describeProjectError,
  type ProjectActionOption,
} from '@/lib/projectLogic'
import { todayInBusinessTz } from '@/lib/time'

const session = useSessionStore()
const ctx = useP4Context()
const pctx = useP4Project()

const denied = computed(() => !session.can('API-04-073'))
const today = todayInBusinessTz(new Date())

const acceptances = ref<Row[]>([])
const handovers = ref<Row[]>([])
const items = ref<Row[]>([])
const deliveries = ref<Row[]>([])
const loading = ref(false)
const loadedOnce = ref(false)
const listError = ref<unknown>(null)
const filters = reactive({ conclusion: '', selectedAcceptanceId: '' })
const detail = ref<Row | null>(null)
const detailError = ref('')

const accVisible = ref(false)
const accError = ref('')
const accSaving = ref(false)
const accForm = reactive({ milestoneId: '', deliveryIdsText: '', dueOn: '' })

const hoVisible = ref(false)
const hoError = ref('')
const hoSaving = ref(false)
const hoForm = reactive({ groupId: '', packageId: '' })

const actionDialog = reactive({ visible: false, option: null as ProjectActionOption | null, row: null as Row | null })

const canCreateAcceptance = () => ctx.canDo('pm.project.acceptance')
const canCreateHandover = () => ctx.canDo('pm.project.handover')
const contractId = computed(() => (pctx.project.value ? str(pctx.project.value, 'contract_id') : ''))
const projectStatus = computed(() => (pctx.project.value ? str(pctx.project.value, 'status') : ''))
const canCreateAcceptanceStage = computed(() => ['running', 'review'].includes(projectStatus.value))
const overduePending = computed(() => acceptances.value.some((a) => str(a, 'conclusion') === 'pending' && isOverdueDate(a.due_on, today)))

async function loadAcceptances(): Promise<void> {
  if (denied.value) return
  const q: Record<string, string | number> = { limit: 50 }
  if (pctx.projectId.value) q.project_id = pctx.projectId.value
  if (filters.conclusion) q.conclusion = filters.conclusion
  acceptances.value = (await pmApi.listAcceptances(q)).items
}

async function loadHandovers(): Promise<void> {
  if (denied.value || !session.can('API-04-074')) {
    handovers.value = []
    return
  }
  const q: Record<string, string | number> = { limit: 50 }
  if (pctx.projectId.value) q.project_id = pctx.projectId.value
  const res = await pmApi.listHandovers(q)
  if (session.can('API-04-092')) {
    handovers.value = await Promise.all(res.items.map((h) => pmApi.getHandover(str(h, 'id')).catch(() => h)))
  } else {
    handovers.value = res.items
  }
}

async function loadDeliveries(): Promise<void> {
  if (!session.can('API-04-072') || !pctx.projectId.value) {
    deliveries.value = []
    return
  }
  try {
    deliveries.value = (await pmApi.listDeliveries({ project_id: pctx.projectId.value, limit: 100 })).items
  } catch {
    deliveries.value = []
  }
}

async function loadAcceptItems(acceptanceId: string): Promise<void> {
  filters.selectedAcceptanceId = acceptanceId
  if (!acceptanceId || !session.can('API-04-076')) {
    items.value = []
    return
  }
  try {
    const res = await pmApi.listAcceptItems({ acceptance_id: acceptanceId, limit: 100 })
    if (session.can('API-04-094')) {
      items.value = await Promise.all(res.items.map((i) => pmApi.getAcceptItem(str(i, 'id')).catch(() => i)))
    } else {
      items.value = res.items
    }
  } catch {
    items.value = []
  }
}

async function loadAll(): Promise<void> {
  if (denied.value) return
  loading.value = true
  listError.value = null
  try {
    await loadAcceptances()
    await loadHandovers()
    await loadDeliveries()
    if (filters.selectedAcceptanceId) await loadAcceptItems(filters.selectedAcceptanceId)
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

function openDetail(id: string): void {
  detailError.value = ''
  if (!session.can('API-04-091')) {
    detailError.value = '当前账号缺少 API-04-091（验收轮次详情读取），不发起详情请求。'
    detail.value = null
    return
  }
  pmApi
    .getAcceptance(id)
    .then((row) => {
      detail.value = row
    })
    .catch((err) => {
      detail.value = null
      detailError.value = projectErrText(err)
    })
}

function openCreateAcceptance(): void {
  if (!canCreateAcceptance()) {
    ElMessage.warning(ctx.decisionOf('pm.project.acceptance').reason)
    return
  }
  if (!pctx.project.value) {
    ElMessage.warning('请先选择项目')
    return
  }
  accError.value = ''
  accForm.milestoneId = ''
  accForm.deliveryIdsText = deliveries.value.map((d) => str(d, 'id')).join(',')
  accForm.dueOn = ''
  accVisible.value = true
}

async function submitAcceptance(): Promise<void> {
  accError.value = ''
  const p = pctx.project.value
  if (!p) return
  const built = buildAcceptanceBody({ milestoneId: accForm.milestoneId, deliveryIdsText: accForm.deliveryIdsText, dueOn: accForm.dueOn })
  if (!built.ok) {
    accError.value = built.error || '表单校验未通过'
    return
  }
  accSaving.value = true
  try {
    const pid = str(p, 'id')
    const res = await ctx.runWrite<Row>({
      ruleId: 'pm.project.acceptance',
      resource: 'pm-project',
      id: pid,
      row: p,
      send: (version) => pmApi.createAcceptance(pid, built.body, version),
      successText: '验收轮次已发起（冻结交付清单与授权验收人；逾期不自动通过）',
      throwOnError: true,
      onSuccess: refreshAll,
    })
    if (res === undefined) throw new Error('__P4_VERSION_HANDLED__')
    accVisible.value = false
    const newId = res ? str(res, 'acceptance_id') : ''
    if (newId) await loadAcceptItems(newId)
  } catch (err) {
    if (err instanceof Error && err.message === '__P4_VERSION_HANDLED__') {
      accVisible.value = false
      return
    }
    accError.value = describeProjectError(err as { status?: number; code?: string; message?: string })
  } finally {
    accSaving.value = false
  }
}

function openCreateHandover(): void {
  if (!canCreateHandover()) {
    ElMessage.warning(ctx.decisionOf('pm.project.handover').reason)
    return
  }
  if (!pctx.project.value) {
    ElMessage.warning('请先选择项目')
    return
  }
  hoError.value = ''
  hoForm.groupId = ''
  hoForm.packageId = ''
  hoVisible.value = true
}

async function submitHandover(): Promise<void> {
  hoError.value = ''
  const p = pctx.project.value
  if (!p) return
  const built = buildHandoverBody({ groupId: hoForm.groupId, packageId: hoForm.packageId })
  if (!built.ok) {
    hoError.value = built.error || '表单校验未通过'
    return
  }
  hoSaving.value = true
  try {
    const pid = str(p, 'id')
    const res = await ctx.runWrite<Row>({
      ruleId: 'pm.project.handover',
      resource: 'pm-project',
      id: pid,
      row: p,
      send: (version) => pmApi.createHandover(pid, built.body, version),
      successText: '售后移交已登记（同事务记录接收人与接收时间，receipt=accepted）',
      throwOnError: true,
      onSuccess: refreshAll,
    })
    if (res === undefined) throw new Error('__P4_VERSION_HANDLED__')
    hoVisible.value = false
  } catch (err) {
    if (err instanceof Error && err.message === '__P4_VERSION_HANDLED__') {
      hoVisible.value = false
      return
    }
    hoError.value = describeProjectError(err as { status?: number; code?: string; message?: string })
  } finally {
    hoSaving.value = false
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
    resource: 'pm-acceptance',
    id,
    row,
    localBody: { conclusion: row.conclusion, request_no: row.request_no },
    labels: { conclusion: '验收结论 conclusion', request_no: '提验号' },
    send: (version) => pmApi.transition('pm-acceptance', id, option.act, built.body, version),
    successText: `${option.label}成功（SM0415-1 ${option.act}）`,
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
    filters.selectedAcceptanceId = ''
    items.value = []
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
      title="项目验收与售后移交"
      ui-code="UI-04-08"
      description="验收轮次、逐项结果与移交清单；发起验收冻结清单/授权验收人；SM0415-1 撤销（审批+调整事实）；登记售后移交；逾期不自动通过、线下凭据双人复核"
      extra-meta="REQ-04-2.4 / API-04-011/015/058/073/074/076/091/092/094"
    />

    <el-alert v-if="denied" type="error" :closable="false" show-icon data-test="p4-acceptances-denied" title="当前账号无验收轮次列表访问权限（API-04-073），未发起任何业务请求。" />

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

    <el-alert type="warning" :closable="false" show-icon :title="NO_AUTO_PASS_NOTE" style="margin-bottom: 10px" data-test="p4-no-auto-pass-note" />
    <el-alert type="info" :closable="false" show-icon :title="OFFLINE_DUAL_REVIEW_NOTE" style="margin-bottom: 12px" data-test="p4-offline-note" />

    <P4ContractFactsCard v-if="contractId" :contract-id="contractId" />

    <el-alert v-if="listError" type="error" :closable="false" show-icon :title="projectErrText(listError)" style="margin-bottom: 12px" data-test="p4-acc-list-error" />

    <el-row :gutter="12">
      <el-col :xs="24" :lg="13">
        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-acceptances-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>验收轮次（API-04-073/091；SM0415-1）</strong>
              <div class="actions-row">
                <el-tag v-if="overduePending" type="warning" data-test="p4-acc-overdue-tag">存在已逾期待确认轮次（不自动通过）</el-tag>
                <el-button type="primary" size="small" :disabled="!canCreateAcceptance()" data-test="p4-open-acceptance" @click="openCreateAcceptance">发起验收（API-04-011）</el-button>
              </div>
            </div>
          </template>
          <div v-if="!canCreateAcceptance()" class="b3-inline-reason" data-test="p4-acc-create-reason">{{ ctx.decisionOf('pm.project.acceptance').reason }}</div>
          <div v-if="pctx.project.value && !canCreateAcceptanceStage" class="b3-inline-reason" data-test="p4-acc-stage-warning">
            当前项目状态「{{ projectStatus }}」不可发起验收（须实施 running 或提验 review，否则 409 04_011_ACCEPTANCE）。
          </div>
          <div class="b3-filters">
            <el-select v-model="filters.conclusion" clearable placeholder="验收结论" data-test="p4-acc-filter" style="width: 150px">
              <el-option v-for="o in ACCEPTANCE_CONCLUSION_OPTIONS" :key="o.value" :label="`${o.label}（${o.value}）`" :value="o.value" />
            </el-select>
            <el-button type="primary" data-test="p4-acc-search" @click="loadAcceptances">查询</el-button>
            <el-button data-test="p4-acc-reset" @click="filters.conclusion = ''; loadAcceptances()">重置筛选</el-button>
          </div>
          <el-table v-loading="loading" :data="acceptances" size="small" border style="margin-top: 8px" data-test="p4-acceptances-table">
            <el-table-column label="提验号" min-width="120"><template #default="{ row }"><span class="mono">{{ pmText(row.request_no) }}</span></template></el-table-column>
            <el-table-column label="轮次" width="70"><template #default="{ row }">第 {{ pmText(row.round_no) }} 轮</template></el-table-column>
            <el-table-column label="期望回复日" width="110"><template #default="{ row }">{{ pmText(row.due_on) }}</template></el-table-column>
            <el-table-column label="结论" width="90">
              <template #default="{ row }"><el-tag size="small" :type="pmTone(row.conclusion)" :data-test="`p4-acc-row-conclusion-${row.id}`">{{ acceptanceLabel(row.conclusion) }}</el-tag></template>
            </el-table-column>
            <el-table-column label="操作" min-width="220">
              <template #default="{ row }">
                <el-button v-if="session.can('API-04-091')" size="small" type="primary" link :data-test="`p4-acc-open-${row.id}`" @click="openDetail(String(row.id))">详情</el-button>
                <el-button v-if="session.can('API-04-076')" size="small" link :data-test="`p4-acc-items-${row.id}`" @click="loadAcceptItems(String(row.id))">逐项明细</el-button>
                <template v-for="opt in acceptanceActions(row)" :key="opt.act">
                  <el-button
                    size="small"
                    link
                    :type="opt.danger ? 'danger' : 'primary'"
                    :disabled="!ctx.canDo(opt.ruleId)"
                    :data-test="`p4-acc-action-${opt.act}-${row.id}`"
                    @click="openAction(row, opt)"
                  >
                    {{ opt.label }}
                  </el-button>
                </template>
              </template>
            </el-table-column>
          </el-table>
          <EmptyBlock v-if="loadedOnce && !acceptances.length && !loading" :filter-empty="Boolean(filters.conclusion)" description="暂无验收轮次" @clear="filters.conclusion = ''; loadAcceptances()" />
          <div class="muted" style="font-size: 12px; margin-top: 8px">
            客户在线逐项确认/退回（SM0415-1-A01/A02）由客户中心 UI-04-10（API-04-014）驱动；退回生成整改任务并把提验中的项目退回实施；员工侧不提供替代客户确认按钮。
          </div>
        </el-card>

        <el-card v-if="detail || detailError" shadow="never" style="margin-bottom: 12px" data-test="p4-acc-detail-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>验收轮次详情（API-04-091）</strong>
              <el-button size="small" text @click="detail = null; detailError = ''">关闭详情</el-button>
            </div>
          </template>
          <el-alert v-if="detailError" type="error" :closable="false" show-icon :title="detailError" data-test="p4-acc-detail-error" />
          <el-descriptions v-else-if="detail" :column="2" size="small" border>
            <el-descriptions-item label="提验号">{{ pmText(detail.request_no) }}</el-descriptions-item>
            <el-descriptions-item label="轮次">第 {{ pmText(detail.round_no) }} 轮</el-descriptions-item>
            <el-descriptions-item label="提验时间 requested_at">{{ pmText(detail.requested_at) }}</el-descriptions-item>
            <el-descriptions-item label="期望回复日 due_on">{{ pmText(detail.due_on) }}</el-descriptions-item>
            <el-descriptions-item label="结论 conclusion"><span data-test="p4-acc-detail-conclusion">{{ acceptanceLabel(detail.conclusion) }}</span></el-descriptions-item>
            <el-descriptions-item label="结论时间 decided_at">{{ pmText(detail.decided_at) }}</el-descriptions-item>
            <el-descriptions-item label="客户确认人 reviewer_id"><span class="mono" data-test="p4-acc-detail-reviewer">{{ pmText(detail.reviewer_id) }}</span></el-descriptions-item>
            <el-descriptions-item label="线下凭据 signed_file_id"><span class="mono" data-test="p4-acc-detail-signed">{{ pmText(detail.signed_file_id) }}</span></el-descriptions-item>
            <el-descriptions-item label="线下复核人 verified_by" :span="2"><span class="mono" data-test="p4-acc-detail-verified">{{ detail.verified_by ? pmText(detail.verified_by) : '—（缺失复核人将拒绝通过）' }}</span></el-descriptions-item>
          </el-descriptions>
        </el-card>

        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-accept-items-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>验收明细（API-04-076/094；逐项结果与整改任务）</strong>
              <span class="muted" style="font-size: 12px">{{ filters.selectedAcceptanceId ? `轮次 ${filters.selectedAcceptanceId}` : '点击上方「逐项明细」加载' }}</span>
            </div>
          </template>
          <el-table :data="items" size="small" border data-test="p4-accept-items-table">
            <el-table-column label="交付版本 delivery_id" min-width="180"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ pmText(row.delivery_id) }}</span></template></el-table-column>
            <el-table-column label="判断" width="120">
              <template #default="{ row }"><el-tag size="small" :type="row.passed === true ? 'success' : row.passed === false ? 'danger' : 'info'" :data-test="`p4-item-judge-${row.id}`">{{ acceptItemLabel(row) }}</el-tag></template>
            </el-table-column>
            <el-table-column label="整改任务 fix_task_id" min-width="180"><template #default="{ row }"><span class="mono" style="font-size: 11px" :data-test="`p4-item-fix-${row.id}`">{{ row.fix_task_id ? pmText(row.fix_task_id) : '—' }}</span></template></el-table-column>
          </el-table>
          <div v-if="!items.length" class="muted" style="font-size: 12px; margin-top: 6px">暂无验收明细或缺少 API-04-076 权限。</div>
        </el-card>
      </el-col>

      <el-col :xs="24" :lg="11">
        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-handovers-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>售后移交（API-04-074/092；登记 015）</strong>
              <el-button type="primary" size="small" :disabled="!canCreateHandover()" data-test="p4-open-handover" @click="openCreateHandover">登记售后移交（API-04-015）</el-button>
            </div>
          </template>
          <div v-if="!canCreateHandover()" class="b3-inline-reason" data-test="p4-ho-create-reason">{{ ctx.decisionOf('pm.project.handover').reason }}</div>
          <el-table :data="handovers" size="small" border data-test="p4-handovers-table">
            <el-table-column label="接收服务组 group_id" min-width="180"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ pmText(row.group_id) }}</span></template></el-table-column>
            <el-table-column label="移交材料 package_id" min-width="180"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ pmText(row.package_id) }}</span></template></el-table-column>
            <el-table-column label="接收状态" min-width="200"><template #default="{ row }"><span data-test="`p4-ho-receipt-${row.id}`">{{ handoverReceiptLabel(row) }}</span></template></el-table-column>
          </el-table>
          <div v-if="!handovers.length" class="muted" style="font-size: 12px; margin-top: 6px">暂无移交记录或缺少 API-04-074 权限。</div>
          <div class="actions-row" style="margin-top: 10px">
            <el-button size="small" disabled data-test="p4-handover-receipt-disabled">售后独立接收（未挂载）</el-button>
            <span class="b3-inline-reason" data-test="p4-handover-receipt-note">独立接收动作（SM0416-1-A01）无独立接口（B3-D-20）：登记移交时同事务记录接收人=经办人与接收时间（receipt=accepted）；独立待接收流属后续批次。归档须移交完成且无阻断缺陷遗留。</span>
          </div>
        </el-card>
      </el-col>
    </el-row>

    <P4DeferredCard />

    <el-dialog v-model="accVisible" title="发起验收（API-04-011）" width="640px" style="max-width: calc(100vw - 32px)" :close-on-click-modal="false">
      <el-alert v-if="accError" type="error" :closable="false" show-icon :title="accError" style="margin-bottom: 10px" data-test="p4-acc-create-error" />
      <el-alert type="info" :closable="false" show-icon :title="`发起验收冻结交付版本清单与授权验收人，并开放客户可见；存在未决轮次时拒绝（409 04_011_ACCEPTANCE）。${NO_AUTO_PASS_NOTE}`" style="margin-bottom: 10px" />
      <el-form label-position="top">
        <el-form-item label="交付版本 delivery_ids（UUID 多行/逗号分隔，至少 1 个且不重复）" required>
          <el-input v-model="accForm.deliveryIdsText" class="mono" type="textarea" :rows="3" data-test="p4-acc-delivery-ids" />
          <div v-if="deliveries.length" class="muted" style="font-size: 12px; margin-top: 4px">当前项目交付版本：{{ deliveries.map((d) => `${d.code} v${d.revision}`).join('、') }}</div>
          <div v-else class="muted" style="font-size: 12px; margin-top: 4px">未加载到交付版本列表（需 API-04-072），已默认留空。</div>
        </el-form-item>
        <el-row :gutter="10">
          <el-col :xs="24" :md="12">
            <el-form-item label="关联里程碑 milestone_id（可空）">
              <el-input v-model="accForm.milestoneId" class="mono" data-test="p4-acc-milestone" />
            </el-form-item>
          </el-col>
          <el-col :xs="24" :md="12">
            <el-form-item label="期望回复日 due_on（逾期不自动通过）" required>
              <el-input v-model="accForm.dueOn" placeholder="YYYY-MM-DD" data-test="p4-acc-due" />
            </el-form-item>
          </el-col>
        </el-row>
      </el-form>
      <template #footer>
        <el-button :disabled="accSaving" @click="accVisible = false">取消</el-button>
        <el-button type="primary" :loading="accSaving" data-test="p4-acc-submit" @click="submitAcceptance">发起验收</el-button>
      </template>
    </el-dialog>

    <el-dialog v-model="hoVisible" title="登记售后移交（API-04-015）" width="560px" style="max-width: calc(100vw - 32px)" :close-on-click-modal="false">
      <el-alert v-if="hoError" type="error" :closable="false" show-icon :title="hoError" style="margin-bottom: 10px" data-test="p4-ho-create-error" />
      <el-alert type="info" :closable="false" show-icon title="仅项目处于验收/通过阶段且移交材料（sys_file ready）齐备时可登记（422 04_015_HANDOVER）；同事务记录接收人=经办人与接收时间。" style="margin-bottom: 10px" />
      <el-form label-position="top">
        <el-form-item label="接收服务组 group_id（UUID，不可为空；服务组属 B3 S3 工单）" required>
          <el-input v-model="hoForm.groupId" class="mono" data-test="p4-ho-group" />
        </el-form-item>
        <el-form-item label="移交材料 package_id（UUID，sys_file ready）" required>
          <el-input v-model="hoForm.packageId" class="mono" data-test="p4-ho-package" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="hoSaving" @click="hoVisible = false">取消</el-button>
        <el-button type="primary" :loading="hoSaving" data-test="p4-ho-submit" @click="submitHandover">登记移交</el-button>
      </template>
    </el-dialog>

    <P4ActionDialog
      v-model="actionDialog.visible"
      :title="actionDialog.option ? `${actionDialog.option.label}（${actionDialog.option.act}）` : '验收动作'"
      :target-summary="actionDialog.row ? `${str(actionDialog.row, 'request_no')} · 第 ${str(actionDialog.row, 'round_no')} 轮 · ${acceptanceLabel(actionDialog.row.conclusion)}` : ''"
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
