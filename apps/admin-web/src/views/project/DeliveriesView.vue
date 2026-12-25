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
import { localInputToRfc3339 } from '@/lib/time'
import {
  DEPLOYMENT_RESULT_OPTIONS,
  LAUNCH_NOT_ACCEPT_NOTE,
  buildDeploymentBody,
  buildDeliveryBody,
  buildProjectActionBody,
  deliverySignLabel,
  deploymentActions,
  deploymentLabel,
  describeProjectError,
  pmTone,
  pmText,
  projectErrText,
  type ProjectActionOption,
} from '@/lib/projectLogic'

const session = useSessionStore()
const ctx = useP4Context()
const pctx = useP4Project()

const denied = computed(() => !session.can('API-04-071'))
const deployments = ref<Row[]>([])
const deliveries = ref<Row[]>([])
const loading = ref(false)
const loadedOnce = ref(false)
const listError = ref<unknown>(null)
const filters = reactive({ result: '' })

const depVisible = ref(false)
const depError = ref('')
const depSaving = ref(false)
const depForm = reactive({
  windowAt: '',
  rollbackPlan: '',
  checklist: [{ item: '备份完成', passed: true, remark: '' }],
})

const delVisible = ref(false)
const delError = ref('')
const delSaving = ref(false)
const delForm = reactive({ code: '', fileId: '' })

const actionDialog = reactive({ visible: false, option: null as ProjectActionOption | null, row: null as Row | null })

const canCreateDeployment = () => ctx.canDo('pm.project.deployment')
const canCreateDelivery = () => ctx.canDo('pm.project.delivery')
const canListDeliveries = () => session.can('API-04-072')
const readyDeployments = computed(() => deployments.value.filter((d) => d.result === 'success').length)

async function loadDeployments(): Promise<void> {
  if (denied.value) return
  const q: Record<string, string | number> = { limit: 50 }
  if (pctx.projectId.value) q.project_id = pctx.projectId.value
  if (filters.result) q.result = filters.result
  const res = await pmApi.listDeployments(q)
  if (session.can('API-04-089')) {
    deployments.value = await Promise.all(res.items.map((d) => pmApi.getDeployment(str(d, 'id')).catch(() => d)))
  } else {
    deployments.value = res.items
  }
}

async function loadDeliveries(): Promise<void> {
  if (denied.value || !canListDeliveries()) {
    deliveries.value = []
    return
  }
  const q: Record<string, string | number> = { limit: 50 }
  if (pctx.projectId.value) q.project_id = pctx.projectId.value
  const res = await pmApi.listDeliveries(q)
  if (session.can('API-04-090')) {
    deliveries.value = await Promise.all(res.items.map((d) => pmApi.getDelivery(str(d, 'id')).catch(() => d)))
  } else {
    deliveries.value = res.items
  }
}

async function loadAll(): Promise<void> {
  if (denied.value) return
  loading.value = true
  listError.value = null
  try {
    await loadDeployments()
    await loadDeliveries()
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

function openCreateDeployment(): void {
  if (!canCreateDeployment()) {
    ElMessage.warning(ctx.decisionOf('pm.project.deployment').reason)
    return
  }
  if (!pctx.project.value) {
    ElMessage.warning('请先选择项目')
    return
  }
  depError.value = ''
  depForm.windowAt = ''
  depForm.rollbackPlan = ''
  depForm.checklist = [{ item: '备份完成', passed: true, remark: '' }]
  depVisible.value = true
}

function addChecklistRow(): void {
  depForm.checklist = [...depForm.checklist, { item: '', passed: true, remark: '' }]
}

function removeChecklistRow(idx: number): void {
  if (depForm.checklist.length <= 1) return
  depForm.checklist = depForm.checklist.filter((_, i) => i !== idx)
}

async function submitDeployment(): Promise<void> {
  depError.value = ''
  const p = pctx.project.value
  if (!p) return
  const built = buildDeploymentBody({
    windowAt: localInputToRfc3339(depForm.windowAt),
    checklist: depForm.checklist.map((c) => ({ item: c.item, passed: c.passed, remark: c.remark || undefined })),
    rollbackPlan: depForm.rollbackPlan,
  })
  if (!built.ok) {
    depError.value = built.error || '表单校验未通过'
    return
  }
  depSaving.value = true
  try {
    const pid = str(p, 'id')
    const res = await ctx.runWrite<Row>({
      ruleId: 'pm.project.deployment',
      resource: 'pm-project',
      id: pid,
      row: p,
      send: (version) => pmApi.createDeployment(pid, built.body, version),
      successText: '上线窗口已申请（检查清单全部通过；部署须审批与无阻断）',
      throwOnError: true,
      onSuccess: refreshAll,
    })
    if (res === undefined) throw new Error('__P4_VERSION_HANDLED__')
    depVisible.value = false
  } catch (err) {
    if (err instanceof Error && err.message === '__P4_VERSION_HANDLED__') {
      depVisible.value = false
      return
    }
    depError.value = describeProjectError(err as { status?: number; code?: string; message?: string })
  } finally {
    depSaving.value = false
  }
}

function openCreateDelivery(): void {
  if (!canCreateDelivery()) {
    ElMessage.warning(ctx.decisionOf('pm.project.delivery').reason)
    return
  }
  if (!pctx.project.value) {
    ElMessage.warning('请先选择项目')
    return
  }
  delError.value = ''
  delForm.code = ''
  delForm.fileId = ''
  delVisible.value = true
}

async function submitDelivery(): Promise<void> {
  delError.value = ''
  const p = pctx.project.value
  if (!p) return
  const built = buildDeliveryBody({ code: delForm.code, fileId: delForm.fileId })
  if (!built.ok) {
    delError.value = built.error || '表单校验未通过'
    return
  }
  delSaving.value = true
  try {
    const pid = str(p, 'id')
    const res = await ctx.runWrite<Row>({
      ruleId: 'pm.project.delivery',
      resource: 'pm-project',
      id: pid,
      row: p,
      send: (version) => pmApi.createDelivery(pid, built.body, version),
      successText: '交付版本已登记（同编码递增 revision，旧版保留；客户可见须发起验收开放）',
      throwOnError: true,
      onSuccess: refreshAll,
    })
    if (res === undefined) throw new Error('__P4_VERSION_HANDLED__')
    delVisible.value = false
  } catch (err) {
    if (err instanceof Error && err.message === '__P4_VERSION_HANDLED__') {
      delVisible.value = false
      return
    }
    delError.value = describeProjectError(err as { status?: number; code?: string; message?: string })
  } finally {
    delSaving.value = false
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
    resource: 'pm-deployment',
    id,
    row,
    localBody: { result: row.result, window_at: row.window_at },
    labels: { result: '上线状态 result', window_at: '实施窗口 window_at' },
    send: (version) => pmApi.transition('pm-deployment', id, option.act, built.body, version),
    successText: `${option.label}成功（SM0413-1 ${option.act}）`,
    throwOnError: true,
    onSuccess: async () => {
      await refreshAll()
      if (option.act === 'sm0413-1-a02' || option.act === 'sm0413-1-a05') {
        ElMessage.info('节点事实与收款节点评估已写入合同模块（CT-06）；仅写事实，应收/开票归 B4。')
      }
    },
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
      title="上线与交付版本"
      ui-code="UI-04-07"
      description="部署窗口、检查清单与回退方案；SM0413-1 部署（审批+无阻断）/验证成功（凭据）/失败/回退；交付版本登记与版本递增；已上线不代表已验收"
      extra-meta="REQ-04-2.4 / API-04-009/010/054～057/071/072/089/090"
    />

    <el-alert v-if="denied" type="error" :closable="false" show-icon data-test="p4-deliveries-denied" title="当前账号无项目上线批次列表访问权限（API-04-071），未发起任何业务请求。" />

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

    <el-alert type="warning" :closable="false" show-icon :title="LAUNCH_NOT_ACCEPT_NOTE" style="margin-bottom: 12px" data-test="p4-launch-note" />

    <el-alert v-if="listError" type="error" :closable="false" show-icon :title="projectErrText(listError)" style="margin-bottom: 12px" data-test="p4-deliveries-list-error" />

    <el-row :gutter="12">
      <el-col :xs="24" :lg="12">
        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-deployments-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>上线批次（API-04-071/089；SM0413-1）</strong>
              <div class="actions-row">
                <el-tag type="success" data-test="p4-dep-success-count">成功批次 {{ readyDeployments }}</el-tag>
                <el-button type="primary" size="small" :disabled="!canCreateDeployment()" data-test="p4-open-deployment" @click="openCreateDeployment">申请上线窗口（API-04-009）</el-button>
              </div>
            </div>
          </template>
          <div v-if="!canCreateDeployment()" class="b3-inline-reason" data-test="p4-dep-create-reason">{{ ctx.decisionOf('pm.project.deployment').reason }}</div>
          <div class="b3-filters">
            <el-select v-model="filters.result" clearable placeholder="上线状态" data-test="p4-dep-filter" style="width: 150px">
              <el-option v-for="o in DEPLOYMENT_RESULT_OPTIONS" :key="o.value" :label="`${o.label}（${o.value}）`" :value="o.value" />
            </el-select>
            <el-button type="primary" data-test="p4-dep-search" @click="loadDeployments">查询</el-button>
          </div>
          <el-table v-loading="loading" :data="deployments" size="small" border style="margin-top: 8px" data-test="p4-deployments-table">
            <el-table-column label="状态" width="90">
              <template #default="{ row }"><el-tag size="small" :type="pmTone(row.result)" :data-test="`p4-dep-result-${row.id}`">{{ deploymentLabel(row.result) }}</el-tag></template>
            </el-table-column>
            <el-table-column label="实施窗口" min-width="150"><template #default="{ row }">{{ pmText(row.window_at) }}</template></el-table-column>
            <el-table-column label="执行时刻" min-width="150"><template #default="{ row }">{{ row.actual_at ? pmText(row.actual_at) : '—' }}</template></el-table-column>
            <el-table-column label="操作" min-width="200">
              <template #default="{ row }">
                <template v-for="opt in deploymentActions(row)" :key="opt.act">
                  <el-button
                    size="small"
                    link
                    :type="opt.danger ? 'danger' : 'primary'"
                    :disabled="!ctx.canDo(opt.ruleId)"
                    :data-test="`p4-dep-action-${opt.act}-${row.id}`"
                    @click="openAction(row, opt)"
                  >
                    {{ opt.label }}
                  </el-button>
                </template>
                <span v-if="!deploymentActions(row).length" class="muted" style="font-size: 12px">终态</span>
              </template>
            </el-table-column>
          </el-table>
          <EmptyBlock v-if="loadedOnce && !deployments.length && !loading" :filter-empty="Boolean(filters.result)" description="暂无上线批次" @clear="filters.result = ''; loadDeployments()" />
          <div class="muted" style="font-size: 12px; margin-top: 8px">
            部署（A01）须审批依据、检查清单全部通过且无未关闭阻断缺陷/风险；验证成功（A02）须凭据与结论；回退已成功批次（A05）写收款节点调整事实并保留原触发事实。
          </div>
        </el-card>
      </el-col>

      <el-col :xs="24" :lg="12">
        <el-card shadow="never" style="margin-bottom: 12px" data-test="p4-deliveries-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>交付版本（API-04-072/090；交付与签收/验收分离）</strong>
              <el-button type="primary" size="small" :disabled="!canCreateDelivery()" data-test="p4-open-delivery" @click="openCreateDelivery">登记交付版本（API-04-010）</el-button>
            </div>
          </template>
          <div v-if="!canCreateDelivery()" class="b3-inline-reason" data-test="p4-del-create-reason">{{ ctx.decisionOf('pm.project.delivery').reason }}</div>
          <el-table v-loading="loading" :data="deliveries" size="small" border data-test="p4-deliveries-table">
            <el-table-column label="交付编码" min-width="120"><template #default="{ row }"><span class="mono" data-test="`p4-del-code-${row.id}`">{{ pmText(row.code) }}</span></template></el-table-column>
            <el-table-column label="版本" width="70"><template #default="{ row }">v{{ pmText(row.revision) }}</template></el-table-column>
            <el-table-column label="客户可见" width="90"><template #default="{ row }">{{ row.visible === true ? '可见' : '未开放' }}</template></el-table-column>
            <el-table-column label="交付/签收" min-width="170"><template #default="{ row }"><span :data-test="`p4-del-sign-${row.id}`">{{ deliverySignLabel(row) }}</span></template></el-table-column>
          </el-table>
          <div v-if="!deliveries.length" class="muted" style="font-size: 12px; margin-top: 6px">暂无交付版本或缺少 API-04-072 权限。</div>
          <div class="actions-row" style="margin-top: 10px">
            <el-button size="small" disabled data-test="p4-del-sign-disabled">交付签收（未挂载）</el-button>
            <span class="b3-inline-reason" data-test="p4-del-sign-note">交付签收（SM0414-1-A02）无独立接口（B3-D-22）；登记交付版本仅记 delivered_at，signed_at 由后续签收接口写入；验收不等于签收。</span>
          </div>
        </el-card>
      </el-col>
    </el-row>

    <P4DeferredCard />

    <el-dialog v-model="depVisible" title="申请上线窗口（API-04-009）" width="680px" style="max-width: calc(100vw - 32px)" :close-on-click-modal="false">
      <el-alert v-if="depError" type="error" :closable="false" show-icon :title="depError" style="margin-bottom: 10px" data-test="p4-dep-create-error" />
      <el-form label-position="top">
        <el-form-item label="执行窗口 window_at（RFC3339，本地时间输入）" required>
          <el-input v-model="depForm.windowAt" type="datetime-local" data-test="p4-dep-window" />
        </el-form-item>
        <el-form-item label="上线检查清单 checklist（缺项或不通过阻断上线 409 04_009_CHECKLIST）" required>
          <div v-for="(c, idx) in depForm.checklist" :key="idx" class="p4-check-row">
            <input v-model="c.passed" type="checkbox" :data-test="`p4-dep-check-passed-${idx}`" aria-label="通过" />
            <el-input v-model="c.item" placeholder="检查项（≤160 字）" :data-test="`p4-dep-check-item-${idx}`" />
            <el-input v-model="c.remark" placeholder="备注（可选）" :data-test="`p4-dep-check-remark-${idx}`" />
            <el-button size="small" :disabled="depForm.checklist.length <= 1" :data-test="`p4-dep-check-remove-${idx}`" @click="removeChecklistRow(idx)">移除</el-button>
          </div>
          <el-button size="small" data-test="p4-dep-add-check" @click="addChecklistRow">增加检查项</el-button>
        </el-form-item>
        <el-form-item label="回退步骤 rollback_plan（≤4000 字）" required>
          <el-input v-model="depForm.rollbackPlan" type="textarea" :rows="3" maxlength="4000" data-test="p4-dep-rollback" />
        </el-form-item>
        <div class="muted" style="font-size: 12px">申请上线窗口要求项目处于实施/提验阶段且无未关闭阻断缺陷或阻断风险。</div>
      </el-form>
      <template #footer>
        <el-button :disabled="depSaving" @click="depVisible = false">取消</el-button>
        <el-button type="primary" :loading="depSaving" data-test="p4-dep-submit" @click="submitDeployment">提交上线申请</el-button>
      </template>
    </el-dialog>

    <el-dialog v-model="delVisible" title="登记交付版本（API-04-010）" width="560px" style="max-width: calc(100vw - 32px)" :close-on-click-modal="false">
      <el-alert v-if="delError" type="error" :closable="false" show-icon :title="delError" style="margin-bottom: 10px" data-test="p4-del-create-error" />
      <el-form label-position="top">
        <el-form-item label="交付编码 code（同编码递增 revision，旧版保留）" required>
          <el-input v-model="delForm.code" maxlength="48" data-test="p4-del-code" />
        </el-form-item>
        <el-form-item label="交付文件 file_id（sys_file 就绪文件 UUID，否则 422 04_010_ARTIFACT）" required>
          <el-input v-model="delForm.fileId" class="mono" data-test="p4-del-file" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="delSaving" @click="delVisible = false">取消</el-button>
        <el-button type="primary" :loading="delSaving" data-test="p4-del-submit" @click="submitDelivery">登记交付版本</el-button>
      </template>
    </el-dialog>

    <P4ActionDialog
      v-model="actionDialog.visible"
      :title="actionDialog.option ? `${actionDialog.option.label}（${actionDialog.option.act}）` : '上线批次动作'"
      :target-summary="actionDialog.row ? `${str(actionDialog.row, 'id')} · ${deploymentLabel(actionDialog.row.result)}` : ''"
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
.p4-check-row {
  display: flex;
  gap: 6px;
  align-items: center;
  margin-bottom: 6px;
  width: 100%;
  flex-wrap: wrap;
}
.p4-check-row > :nth-child(2) {
  flex: 1;
  min-width: 180px;
}
.p4-check-row > :nth-child(3) {
  flex: 1;
  min-width: 140px;
}
</style>
