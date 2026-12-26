<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import FinStatusPill from '@/components/finance/FinStatusPill.vue'
import FinErrorAlert from '@/components/finance/FinErrorAlert.vue'
import FinActionDialog, { type FinActionKind, type FinActionTarget } from '@/components/finance/FinActionDialog.vue'
import CreatePlanDialog from '@/components/finance/CreatePlanDialog.vue'
import UsageCreateDialog from '@/components/finance/UsageCreateDialog.vue'
import { finApi, getFinRecord, fetchLookup, downloadFinanceFile, saveBlobDownload, type FinRow } from '@/lib/apiFinance'
import { isUuid, strOrEmpty, formatBeijingTime, triggerTypeLabel, checkBatchPlanAction } from '@/lib/financeRules'
import { useSessionStore } from '@/stores/session'
import { useCursorList } from '@/composables/useCursorList'
import { useLookups } from '@/composables/useLookups'

const route = useRoute()
const router = useRouter()
const session = useSessionStore()
const lookups = useLookups()

const canPlanList = computed(() => session.can('API-06-041') || session.canResource('fin_plan', 'list'))
const canTriggerList = computed(() => session.can('API-06-042') || session.canResource('fin_trigger', 'list'))
const canUsageList = computed(() => session.can('API-06-043') || session.canResource('fin_usage', 'list'))
const canPlanRead = computed(() => session.can('API-06-066') || session.canResource('fin_plan', 'read'))
const canTriggerRead = computed(() => session.can('API-06-067') || session.canResource('fin_trigger', 'read'))
const canUsageRead = computed(() => session.can('API-06-068') || session.canResource('fin_usage', 'read'))
const canCreatePlan = computed(() => session.can('API-06-001') || session.canResource('fin_plan', 'create'))
const canCreateUsage = computed(() => session.can('API-06-002') || session.canResource('fin_usage', 'create'))
const canBook = computed(() => session.can('API-06-023') || session.canResource('fin_plan', 'sm0602-1-a01'))
const canCancel = computed(() => session.can('API-06-024') || session.canResource('fin_plan', 'sm0602-1-a02'))

const activeTab = ref<'plans' | 'triggers' | 'usages'>('plans')

const plansList = useCursorList('fin_plan', 20, true)
const triggersList = useCursorList('fin_trigger', 20, true)
const usagesList = useCursorList('fin_usage', 20, true)

const planFilters = reactive({ version_id: '', contract_id: '', status: '' })
const triggerFilters = reactive({ plan_id: '', project_id: '' })
const usageFilters = reactive({ line_id: '', proof_id: '' })

const selectedPlans = ref<FinRow[]>([])
const boundaryError = ref('')

// 合同上下文卡
const selectedContractId = ref('')
const selectedVersionId = ref('')
const contextContract = ref<FinRow | null>(null)
const contextVersion = ref<FinRow | null>(null)
const contextError = ref('')
const contextLoading = ref(false)
const contractVersions = ref<FinRow[]>([])
const customerDetailName = ref('')

async function loadContractContext() {
  contextError.value = ''
  contextContract.value = null
  contextVersion.value = null
  customerDetailName.value = ''
  const cid = selectedContractId.value.trim()
  const vid = selectedVersionId.value.trim()
  if (!cid && !vid) return
  contextLoading.value = true
  try {
    let resolvedCid = cid
    if (vid) {
      if (!isUuid(vid)) {
        contextError.value = 'version_id 格式须为合法 UUID'
        return
      }
      try {
        const vr = await finApiGetCt('ct-version', vid)
        contextVersion.value = vr
        resolvedCid = resolvedCid || strOrEmpty(vr.contract_id)
      } catch (err) {
        contextError.value = `未读取到合同版本（可能无合同读权限，列表仅展示计划摘要字段）：${err instanceof Error ? err.message : String(err)}`
      }
    }
    if (resolvedCid && isUuid(resolvedCid)) {
      try {
        contextContract.value = await finApiGetCt('ct-contract', resolvedCid)
      } catch {
        if (!contextError.value) contextError.value = '无合同台账读取权限（403/404），仅展示计划返回的摘要字段'
      }
      try {
        const vres = await fetchLookup('ct-version', { contract_id: resolvedCid })
        contractVersions.value = vres.items
      } catch {
        contractVersions.value = []
      }
      const custId = strOrEmpty(contextContract.value?.customer_id)
      if (custId) {
        try {
          const cd = await finApiGetCt('crm-customer', custId)
          customerDetailName.value = strOrEmpty(cd.name || cd.legal_name || cd.short_name)
        } catch {
          customerDetailName.value = ''
        }
      }
    }
  } finally {
    contextLoading.value = false
  }
}

async function finApiGetCt(resource: string, id: string): Promise<FinRow> {
  const { apiRequest } = await import('@/lib/http')
  const r = await apiRequest<FinRow>('GET', `/api/v1/staff/records/${resource}/${encodeURIComponent(id)}`)
  return r.data
}

function applyContextToList() {
  planFilters.contract_id = selectedContractId.value.trim()
  planFilters.version_id = selectedVersionId.value.trim()
  void plansList.reload(buildPlanFilters(), true)
}

function clearContext() {
  selectedContractId.value = ''
  selectedVersionId.value = ''
  contextContract.value = null
  contextVersion.value = null
  contextError.value = ''
  planFilters.contract_id = ''
  planFilters.version_id = ''
  void plansList.reload(buildPlanFilters(), true)
}

function paymentTermsList(c: FinRow | null): FinRow[] {
  const pt = c?.payment_terms
  if (Array.isArray(pt)) return pt as FinRow[]
  return []
}

// 详情抽屉与触发条件核对
const detailDrawer = ref(false)
const detailResource = ref<'fin_plan' | 'fin_trigger' | 'fin_usage'>('fin_plan')
const detailRow = ref<FinRow | null>(null)
const detailLoading = ref(false)
const detailError = ref<unknown | null>(null)
const planTriggers = ref<FinRow[]>([])
const planTriggersError = ref<unknown | null>(null)
const planReceivablesLinkNote = ref('')

function conditionsRequiredKeys(c: unknown): string[] {
  if (Array.isArray(c)) return []
  if (c && typeof c === 'object') {
    const obj = c as Record<string, unknown>
    const keys = obj.required_keys
    if (Array.isArray(keys)) return keys.map(String)
  }
  return []
}

interface ConditionCheckItem {
  key: string
  state: 'ok' | 'revoked' | 'pending'
  label: string
  time?: string
}

const conditionChecklist = computed<ConditionCheckItem[]>(() => {
  if (detailResource.value !== 'fin_plan' || !detailRow.value) return []
  const req = conditionsRequiredKeys(detailRow.value.conditions)
  const triggers = planTriggers.value
  const items: ConditionCheckItem[] = []
  const keysToCheck = req.length > 0 ? req : Array.from(new Set(triggers.map((t) => strOrEmpty(t.condition_key)).filter(Boolean)))
  for (const key of keysToCheck) {
    const matched = triggers.filter((t) => strOrEmpty(t.condition_key) === key)
    const valid = matched.find((t) => !t.revoked_at)
    if (valid) {
      items.push({ key, state: 'ok', label: '已满足', time: formatBeijingTime(valid.occurred_at) })
    } else if (matched.length > 0) {
      items.push({ key, state: 'revoked', label: '原触发已撤销', time: formatBeijingTime(matched[matched.length - 1].revoked_at) })
    } else {
      items.push({ key, state: 'pending', label: '待满足' })
    }
  }
  return items
})

async function openDetail(resource: 'fin_plan' | 'fin_trigger' | 'fin_usage', row: FinRow) {
  detailResource.value = resource
  detailDrawer.value = true
  detailRow.value = row
  detailLoading.value = true
  detailError.value = null
  planTriggers.value = []
  planTriggersError.value = null
  planReceivablesLinkNote.value = ''
  try {
    const id = strOrEmpty(row.id)
    detailRow.value = await getFinRecord(resource, id)
    if (resource === 'fin_plan') {
      if (canTriggerList.value) {
        try {
          const { findManyFinRecords } = await import('@/lib/apiFinance')
          const tr = await findManyFinRecords('fin_trigger', { plan_id: id }, { maxItems: 100, hydrateDetails: true })
          planTriggers.value = tr.items
        } catch (err) {
          planTriggersError.value = err
        }
      } else {
        planReceivablesLinkNote.value = '当前角色无触发依据列表权限（API-06-042），无法逐项核对条件清单。'
      }
    }
  } catch (err) {
    detailError.value = err
  } finally {
    detailLoading.value = false
  }
}

function jumpToTriggers(planId: string) {
  detailDrawer.value = false
  activeTab.value = 'triggers'
  triggerFilters.plan_id = planId
  void loadTriggers(true)
}

// 用量凭据下载与名称
const fileError = ref<unknown | null>(null)
const lineNameCache = ref<Record<string, string>>({})

async function downloadProof(fileId: string) {
  if (!isUuid(fileId)) return
  fileError.value = null
  try {
    const { blob, filename } = await downloadFinanceFile(fileId)
    saveBlobDownload(blob, filename)
  } catch (err) {
    fileError.value = err
  }
}

async function loadLineNames() {
  if (!canUsageList.value) return
  const uniqueLines = Array.from(new Set(usagesList.rows.value.map((r) => strOrEmpty(r.line_id)).filter(Boolean)))
  for (const lid of uniqueLines.slice(0, 30)) {
    if (lineNameCache.value[lid]) continue
    try {
      const d = await finApiGetCt('ct-line', lid)
      lineNameCache.value = { ...lineNameCache.value, [lid]: strOrEmpty(d.item_name || d.name || d.title || lid.slice(0, 8) + '…') }
    } catch {
      lineNameCache.value = { ...lineNameCache.value, [lid]: lid.slice(0, 8) + '…' }
    }
  }
}

function sourceTypeOfTrigger(row: FinRow): string {
  if (row.milestone_id) return '里程碑'
  if (row.acceptance_id) return '验收'
  if (row.usage_id) return '用量'
  if (row.project_id) return '项目'
  const k = strOrEmpty(row.condition_key)
  if (k.startsWith('contract') || k.startsWith('contract.')) return '合同生效'
  if (k.startsWith('date:')) return '固定日期'
  if (k.startsWith('cycle')) return '周期服务'
  return '合同/计划条件'
}

function copyText(text: string) {
  if (!text || text === '—') return
  void navigator.clipboard?.writeText(text)
  ElMessage.success('已复制')
}

// 动作弹窗
const actionDialog = reactive({
  visible: false,
  kind: 'plan-book' as FinActionKind,
  items: [] as FinActionTarget[],
  title: '',
})

function openPlanAction(kind: 'plan-book' | 'plan-cancel', rows: FinRow[]) {
  boundaryError.value = ''
  const mapKind: FinActionKind = kind
  actionDialog.kind = mapKind
  actionDialog.title = kind === 'plan-book' ? (rows.length > 1 ? '批量入账确认' : '计划入账确认（SM0602-1-A01）') : rows.length > 1 ? '批量取消确认' : '计划取消确认（SM0602-1-A02）'
  actionDialog.items = rows.map((r) => ({
    id: strOrEmpty(r.id),
    label: `第 ${strOrEmpty(r.installment)} 期 · ${strOrEmpty(r.amount)}`,
    rowVersion: Number(r.row_version) || 1,
    subtitle: `合同 ${strOrEmpty(r.contract_id).slice(0, 8)} · 状态 ${strOrEmpty(r.status)}`,
    meta: r,
  }))
  actionDialog.visible = true
}

function handleBatchBook() {
  const chk = checkBatchPlanAction('book', selectedPlans.value)
  if (!chk.ok) {
    boundaryError.value = chk.reason
    return
  }
  openPlanAction('plan-book', selectedPlans.value)
}

function handleBatchCancel() {
  const chk = checkBatchPlanAction('cancel', selectedPlans.value)
  if (!chk.ok) {
    boundaryError.value = chk.reason
    return
  }
  openPlanAction('plan-cancel', selectedPlans.value)
}

async function onPlanActionDone(summary?: { succeeded?: number; failed?: number }) {
  selectedPlans.value = []
  if (!summary || summary.succeeded === undefined || summary.succeeded > 0) {
    await Promise.all([loadPlans(false), loadTriggers(false)])
    if (selectedContractId.value.trim() || selectedVersionId.value.trim()) {
      await loadContractContext()
    }
  }
  if (detailDrawer.value && detailRow.value) {
    await openDetail(detailResource.value, detailRow.value)
  }
}

function buildPlanFilters(): Record<string, string> {
  const f: Record<string, string> = {}
  if (planFilters.version_id.trim()) f.version_id = planFilters.version_id.trim()
  if (planFilters.contract_id.trim()) f.contract_id = planFilters.contract_id.trim()
  if (planFilters.status) f.status = planFilters.status
  return f
}

async function loadPlans(reset = false) {
  boundaryError.value = ''
  const valid: Record<string, string> = {}
  for (const [k, v] of Object.entries(buildPlanFilters())) {
    if ((k.endsWith('_id')) && !isUuid(v)) {
      ElMessage.warning(`筛选 ${k} 须为合法 UUID`)
      return
    }
    valid[k] = v
  }
  await plansList.reload(valid, reset)
}

async function loadTriggers(reset = false) {
  const f: Record<string, string> = {}
  if (triggerFilters.plan_id.trim()) {
    if (!isUuid(triggerFilters.plan_id.trim())) {
      ElMessage.warning('plan_id 须为合法 UUID')
      return
    }
    f.plan_id = triggerFilters.plan_id.trim()
  }
  if (triggerFilters.project_id.trim()) {
    if (!isUuid(triggerFilters.project_id.trim())) {
      ElMessage.warning('project_id 须为合法 UUID')
      return
    }
    f.project_id = triggerFilters.project_id.trim()
  }
  await triggersList.reload(f, reset)
}

async function loadUsages(reset = false) {
  const f: Record<string, string> = {}
  if (usageFilters.line_id.trim()) {
    if (!isUuid(usageFilters.line_id.trim())) {
      ElMessage.warning('line_id 须为合法 UUID')
      return
    }
    f.line_id = usageFilters.line_id.trim()
  }
  if (usageFilters.proof_id.trim()) {
    if (!isUuid(usageFilters.proof_id.trim())) {
      ElMessage.warning('proof_id 须为合法 UUID')
      return
    }
    f.proof_id = usageFilters.proof_id.trim()
  }
  await usagesList.reload(f, reset)
  await loadLineNames()
}

const createPlanVisible = ref(false)
const usageCreateVisible = ref(false)

const availableTabs = computed(() => [
  ...(canPlanList.value ? [{ key: 'plans' as const, label: '分期收款计划' }] : []),
  ...(canTriggerList.value ? [{ key: 'triggers' as const, label: '计划触发依据（触发条件清单）' }] : []),
  ...(canUsageList.value ? [{ key: 'usages' as const, label: '浮动用量（按量服务结算）' }] : []),
])

watch(availableTabs, (tabs) => {
  if (tabs.length && !tabs.some((t) => t.key === activeTab.value)) activeTab.value = tabs[0].key
}, { immediate: true })

watch(activeTab, (t) => {
  if (t === 'triggers' && !triggersList.rows.value.length) void loadTriggers(true)
  if (t === 'usages' && !usagesList.rows.value.length) void loadUsages(true)
})

watch(
  () => session.contextEpoch,
  () => {
    selectedPlans.value = []
    detailDrawer.value = false
    detailRow.value = null
    boundaryError.value = ''
    void refreshCurrent(true)
  },
)

async function onUsageCreated() {
  activeTab.value = 'usages'
  await loadUsages(true)
}

async function refreshCurrent(reset = false) {
  if (activeTab.value === 'plans') await loadPlans(reset)
  else if (activeTab.value === 'triggers') await loadTriggers(reset)
  else await loadUsages(reset)
}

onMounted(async () => {
  await Promise.all([
    lookups.loadEmployees(),
    lookups.loadCustomers(),
    lookups.loadEntities(),
    lookups.loadContracts(),
  ])
  const q = route.query
  if (typeof q.contract_id === 'string') {
    selectedContractId.value = q.contract_id
    planFilters.contract_id = q.contract_id
  }
  if (typeof q.version_id === 'string') {
    selectedVersionId.value = q.version_id
    planFilters.version_id = q.version_id
  }
  if (selectedContractId.value || selectedVersionId.value) await loadContractContext()
  if (canPlanList.value) await loadPlans(true)
})
</script>

<template>
  <div class="fin-page" data-testid="page-UI-06-01">
    <PageHeader
      title="收款计划与用量"
      ui-code="UI-06-01"
      description="合同上下文、分期计划、触发条件核对与浮动用量结算（REQ-06-4.2）"
    >
      <template #actions>
        <el-space wrap>
          <el-button v-if="canCreatePlan" type="primary" data-testid="btn-create-plan" @click="createPlanVisible = true">建立分期收款计划</el-button>
          <el-button v-if="canCreateUsage" type="success" plain data-testid="btn-create-usage" @click="usageCreateVisible = true">登记浮动用量</el-button>
        </el-space>
      </template>
    </PageHeader>

    <!-- 顶部合同上下文卡 -->
    <el-card shadow="never" class="mb12" data-testid="contract-context-card">
      <template #header>
        <div class="card-head">
          <span>合同上下文</span>
          <span class="muted-sm">未选合同时展示全部授权范围内计划列表；无合同读权限时仅显示计划返回摘要字段</span>
        </div>
      </template>
      <el-form inline label-position="top" @submit.prevent>
        <el-form-item label="合同（授权可读）">
          <el-select v-model="selectedContractId" filterable clearable placeholder="全部合同 / 手工输入" style="width: 250px" @change="(v: string) => { if (v) { selectedVersionId = ''; loadContractContext() } }">
            <el-option v-for="c in lookups.contracts.value" :key="strOrEmpty(c.id)" :label="`${strOrEmpty(c.contract_no)} · ${strOrEmpty(c.title)}`" :value="strOrEmpty(c.id)" />
          </el-select>
        </el-form-item>
        <el-form-item label="合同版本（version_id）">
          <el-select v-if="contractVersions.length" v-model="selectedVersionId" filterable clearable placeholder="选择合同版本" style="width: 210px" @change="loadContractContext">
            <el-option v-for="v in contractVersions" :key="strOrEmpty(v.id)" :label="`V${strOrEmpty(v.revision)} · ${strOrEmpty(v.state)}`" :value="strOrEmpty(v.id)" />
          </el-select>
          <el-input v-else v-model="selectedVersionId" placeholder="合同版本 UUID" style="width: 240px" @change="loadContractContext" />
        </el-form-item>
        <el-form-item>
          <el-button size="small" type="primary" plain :loading="contextLoading" @click="() => { loadContractContext().then(applyContextToList) }">加载上下文并筛选计划</el-button>
          <el-button size="small" @click="clearContext">清除合同筛选</el-button>
        </el-form-item>
      </el-form>

      <el-alert v-if="lookups.contractsForbidden.value" type="info" :closable="false" title="当前角色无合同台账列表权限（403）：可通过 version_id/contract_id 筛选，或在上方输入版本 UUID 加载（若详情可读）。" class="mb8" />
      <p v-if="contextError" class="muted-sm">{{ contextError }}</p>

      <el-descriptions v-if="contextContract || contextVersion" :column="4" border size="small" class="mt8">
        <el-descriptions-item label="合同号">{{ strOrEmpty(contextContract?.contract_no || '—') }}</el-descriptions-item>
        <el-descriptions-item label="合同名称">{{ strOrEmpty(contextContract?.title || '—') }}</el-descriptions-item>
        <el-descriptions-item label="客户">{{ customerDetailName || lookups.customerLabel(contextContract?.customer_id) }}</el-descriptions-item>
        <el-descriptions-item label="签约主体">{{ lookups.entityLabel(contextContract?.entity_id) }}</el-descriptions-item>
        <el-descriptions-item label="合同版本">V{{ strOrEmpty(contextVersion?.revision || '—') }}（{{ strOrEmpty(contextVersion?.state || '—') }}）</el-descriptions-item>
        <el-descriptions-item label="币种">{{ strOrEmpty(contextVersion?.currency || contextContract?.currency || '—') }}</el-descriptions-item>
        <el-descriptions-item label="锁定/固定金额摘要">{{ strOrEmpty(contextVersion?.fixed_amount || '—') }}</el-descriptions-item>
        <el-descriptions-item label="版本状态">{{ strOrEmpty(contextVersion?.state || '—') }}</el-descriptions-item>
      </el-descriptions>

      <el-collapse v-if="contextVersion" class="mt8">
        <el-collapse-item title="原合同 payment_terms 对照展开（只读：trigger 触发文案与 term_days）" name="pt">
          <el-table v-if="paymentTermsList(contextVersion).length" :data="paymentTermsList(contextVersion)" size="small" border>
            <el-table-column label="期次" width="80">
              <template #default="{ row }">{{ strOrEmpty(row.installment) }}</template>
            </el-table-column>
            <el-table-column label="金额" width="120">
              <template #default="{ row }">{{ strOrEmpty(row.amount) }}</template>
            </el-table-column>
            <el-table-column label="原触发文案（trigger）" min-width="200">
              <template #default="{ row }">{{ strOrEmpty(row.trigger) }}</template>
            </el-table-column>
            <el-table-column label="账期天数（term_days）" width="140">
              <template #default="{ row }">{{ strOrEmpty(row.term_days ?? '—') }}</template>
            </el-table-column>
          </el-table>
          <pre v-else class="pre-json">{{ JSON.stringify(contextVersion.payment_terms ?? [], null, 2) }}</pre>
        </el-collapse-item>
      </el-collapse>
    </el-card>

    <el-tabs v-model="activeTab" class="fin-tabs">
      <!-- 页签 1：分期收款计划 -->
      <el-tab-pane v-if="canPlanList" label="分期收款计划" name="plans">
        <el-card shadow="never" class="mb12">
          <el-form inline label-position="top" @submit.prevent>
            <el-form-item label="计划状态（status）">
              <el-select v-model="planFilters.status" clearable placeholder="全部状态" style="width: 150px">
                <el-option label="待触发（waiting）" value="waiting" />
                <el-option label="已入账（booked）" value="booked" />
                <el-option label="已取消（cancelled）" value="cancelled" />
              </el-select>
            </el-form-item>
            <el-form-item label="合同 ID（contract_id）">
              <el-input v-model="planFilters.contract_id" clearable placeholder="UUID" style="width: 240px" />
            </el-form-item>
            <el-form-item label="版本 ID（version_id）">
              <el-input v-model="planFilters.version_id" clearable placeholder="UUID" style="width: 240px" />
            </el-form-item>
            <el-form-item>
              <el-button type="primary" :loading="plansList.loading.value" data-testid="plan-filter-submit" @click="loadPlans(true)">查询</el-button>
              <el-button @click="() => { planFilters.version_id = ''; planFilters.contract_id = ''; planFilters.status = ''; loadPlans(true) }">重置</el-button>
            </el-form-item>
          </el-form>

          <ErrorBanner :error="plansList.error.value" :retryable="true" @retry="loadPlans(false)" />

          <div class="batch-bar mb8" data-testid="plan-batch-bar">
            <el-space wrap>
              <span>已勾选 {{ selectedPlans.length }} 项</span>
              <el-button size="small" type="primary" plain :disabled="!canBook || selectedPlans.length === 0" data-testid="btn-batch-book" @click="handleBatchBook">批量入账</el-button>
              <el-button size="small" type="warning" plain :disabled="!canCancel || selectedPlans.length === 0" data-testid="btn-batch-cancel" @click="handleBatchCancel">批量取消</el-button>
              <el-button size="small" @click="loadPlans(false)">刷新本页</el-button>
            </el-space>
            <span class="muted-sm">边界：批量入账须同合同、同币种且各期金额一致；批量取消须同状态（且为待触发 waiting），异构批次拒绝执行</span>
          </div>
          <el-alert v-if="boundaryError" type="error" :title="`批量边界拒绝：${boundaryError}`" :closable="true" show-icon class="mb8" data-testid="batch-boundary-error" @close="boundaryError = ''" />

          <el-table
            :data="plansList.rows.value"
            v-loading="plansList.loading.value"
            row-key="id"
            stripe
            border
            data-testid="plans-table"
            @selection-change="(rows: FinRow[]) => (selectedPlans = rows)"
            @row-click="(row: FinRow) => canPlanRead && openDetail('fin_plan', row)"
          >
            <el-table-column type="selection" width="46" @click.stop />
            <el-table-column label="期次" width="70">
              <template #default="{ row }">{{ strOrEmpty(row.installment) }}</template>
            </el-table-column>
            <el-table-column label="触发方式" min-width="155">
              <template #default="{ row }">{{ triggerTypeLabel(row.trigger_type) }}</template>
            </el-table-column>
            <el-table-column label="计划金额" width="125">
              <template #default="{ row }"><span class="mono">{{ strOrEmpty(row.amount) }}</span></template>
            </el-table-column>
            <el-table-column label="账期天数" width="90">
              <template #default="{ row }">{{ strOrEmpty(row.term_days) }}</template>
            </el-table-column>
            <el-table-column label="预计触发/到期参考" min-width="160">
              <template #default="{ row }">{{ row.expected_on ? strOrEmpty(row.expected_on) : '触发后按账期计算' }}</template>
            </el-table-column>
            <el-table-column label="负责人" width="115">
              <template #default="{ row }">{{ lookups.employeeName(row.owner_id) }}</template>
            </el-table-column>
            <el-table-column label="状态" width="95">
              <template #default="{ row }"><FinStatusPill kind="plan" :value="row.status" /></template>
            </el-table-column>
            <el-table-column label="替代链关系" width="120">
              <template #default="{ row }">
                <el-tag v-if="row.replaces_id" size="small" type="info">替代旧计划</el-tag>
                <span v-else class="muted-sm">—</span>
              </template>
            </el-table-column>
            <el-table-column label="操作" width="230" fixed="right">
              <template #default="{ row }">
                <el-space size="small" @click.stop>
                  <el-button v-if="canPlanRead" link size="small" type="primary" @click="openDetail('fin_plan', row)">详情</el-button>
                  <el-button v-if="row.status === 'waiting' && canBook" link size="small" type="success" data-testid="plan-book-btn" @click="openPlanAction('plan-book', [row])">入账</el-button>
                  <el-button v-if="row.status === 'booked'" link size="small" type="primary" data-testid="plan-view-ar-btn" @click="router.push({ path: '/finance/receivables', query: { plan_id: String(row.id) } })">查看应收</el-button>
                  <el-button v-if="row.status === 'waiting' && canCancel" link size="small" type="warning" data-testid="plan-cancel-btn" @click="openPlanAction('plan-cancel', [row])">取消</el-button>
                </el-space>
              </template>
            </el-table-column>
          </el-table>

          <div class="pager">
            <span class="muted-sm">游标分页：第 {{ plansList.pageIndex.value }} 页 · 本页 {{ plansList.rows.value.length }} 条 · {{ plansList.hasMore.value ? '还有下一页' : '已到末页' }}（接口不返回总数）</span>
            <el-space>
              <el-select v-model="plansList.limit.value" size="small" style="width: 90px" @change="loadPlans(true)">
                <el-option :value="20" label="20/页" />
                <el-option :value="50" label="50/页" />
                <el-option :value="100" label="100/页" />
              </el-select>
              <el-button size="small" :disabled="plansList.pageIndex.value <= 1 || plansList.loading.value" @click="plansList.prev(buildPlanFilters())">上一页</el-button>
              <el-button size="small" :disabled="!plansList.hasMore.value || plansList.loading.value" data-testid="plans-next-page" @click="plansList.next(buildPlanFilters())">下一页</el-button>
            </el-space>
          </div>
        </el-card>
      </el-tab-pane>

      <!-- 页签 2：计划触发依据 -->
      <el-tab-pane v-if="canTriggerList" label="计划触发依据（触发条件清单）" name="triggers">
        <el-card shadow="never">
          <el-form inline label-position="top" @submit.prevent>
            <el-form-item label="计划 ID（plan_id）">
              <el-input v-model="triggerFilters.plan_id" clearable placeholder="UUID" style="width: 260px" />
            </el-form-item>
            <el-form-item label="项目 ID（project_id）">
              <el-input v-model="triggerFilters.project_id" clearable placeholder="UUID" style="width: 260px" />
            </el-form-item>
            <el-form-item>
              <el-button type="primary" @click="loadTriggers(true)">查询</el-button>
              <el-button @click="() => { triggerFilters.plan_id = ''; triggerFilters.project_id = ''; loadTriggers(true) }">重置</el-button>
            </el-form-item>
          </el-form>
          <ErrorBanner :error="triggersList.error.value" :retryable="true" @retry="loadTriggers(false)" />
          <el-table :data="triggersList.rows.value" v-loading="triggersList.loading.value" stripe border data-testid="triggers-table" @row-click="(row: FinRow) => canTriggerRead && openDetail('fin_trigger', row)">
            <el-table-column label="条件键 condition_key" min-width="160" prop="condition_key" />
            <el-table-column label="来源类型" width="110">
              <template #default="{ row }">{{ sourceTypeOfTrigger(row) }}</template>
            </el-table-column>
            <el-table-column label="满足金额" width="110">
              <template #default="{ row }">{{ row.amount !== undefined ? strOrEmpty(row.amount) : '—（接口未返回）' }}</template>
            </el-table-column>
            <el-table-column label="触发时间（北京时间）" width="165">
              <template #default="{ row }">{{ formatBeijingTime(row.occurred_at) }}</template>
            </el-table-column>
            <el-table-column label="状态" min-width="160">
              <template #default="{ row }">
                <el-tag v-if="row.revoked_at" size="small" type="info">已撤销 {{ formatBeijingTime(row.revoked_at) }}</el-tag>
                <el-tag v-else size="small" type="success">有效</el-tag>
              </template>
            </el-table-column>
            <el-table-column label="来源事件编号" min-width="180">
              <template #default="{ row }">
                <span class="mono">{{ strOrEmpty(row.event_ref || row.id) }}</span>
                <el-button link size="small" @click.stop="copyText(strOrEmpty(row.event_ref || row.id))">复制</el-button>
              </template>
            </el-table-column>
          </el-table>
          <div class="pager">
            <span class="muted-sm">第 {{ triggersList.pageIndex.value }} 页 · 本页 {{ triggersList.rows.value.length }} 条 · {{ triggersList.hasMore.value ? '还有下一页' : '已到末页' }}</span>
            <el-space>
              <el-button size="small" :disabled="triggersList.pageIndex.value <= 1" @click="triggersList.prev({ plan_id: triggerFilters.plan_id || undefined, project_id: triggerFilters.project_id || undefined } as Record<string, string>)">上一页</el-button>
              <el-button size="small" :disabled="!triggersList.hasMore.value" @click="triggersList.next({ plan_id: triggerFilters.plan_id || undefined, project_id: triggerFilters.project_id || undefined } as Record<string, string>)">下一页</el-button>
            </el-space>
          </div>
        </el-card>
      </el-tab-pane>

      <!-- 页签 3：浮动用量 -->
      <el-tab-pane v-if="canUsageList" label="浮动用量（按量服务结算）" name="usages">
        <el-card shadow="never">
          <div class="flex-between mb8">
            <el-form inline label-position="top" @submit.prevent>
              <el-form-item label="合同项 ID（line_id）">
                <el-input v-model="usageFilters.line_id" clearable placeholder="UUID" style="width: 250px" />
              </el-form-item>
              <el-form-item label="凭据文件 ID（proof_id）">
                <el-input v-model="usageFilters.proof_id" clearable placeholder="UUID" style="width: 250px" />
              </el-form-item>
              <el-form-item>
                <el-button type="primary" @click="loadUsages(true)">查询</el-button>
                <el-button @click="() => { usageFilters.line_id = ''; usageFilters.proof_id = ''; loadUsages(true) }">重置</el-button>
              </el-form-item>
            </el-form>
            <el-button v-if="canCreateUsage" type="primary" plain @click="usageCreateVisible = true">登记浮动用量</el-button>
          </div>
          <ErrorBanner :error="usagesList.error.value" :retryable="true" @retry="loadUsages(false)" />
          <el-table :data="usagesList.rows.value" v-loading="usagesList.loading.value" stripe border data-testid="usages-table" @row-click="(row: FinRow) => canUsageRead && openDetail('fin_usage', row)">
            <el-table-column label="用量批次" prop="batch_no" min-width="140" />
            <el-table-column label="合同项（标的）" min-width="170">
              <template #default="{ row }">{{ lineNameCache[strOrEmpty(row.line_id)] || strOrEmpty(row.line_id).slice(0, 8) + '…' }}</template>
            </el-table-column>
            <el-table-column label="数量" prop="quantity" width="100" />
            <el-table-column label="单价" prop="unit_price" width="110" />
            <el-table-column label="金额" prop="amount" width="120" />
            <el-table-column label="确认时间" min-width="155">
              <template #default="{ row }">{{ formatBeijingTime(row.confirmed_at) }}</template>
            </el-table-column>
            <el-table-column label="客户凭据" width="130">
              <template #default="{ row }">
                <el-button v-if="row.proof_id" link size="small" type="primary" @click.stop="downloadProof(strOrEmpty(row.proof_id))">受控下载</el-button>
                <span v-else>—</span>
              </template>
            </el-table-column>
          </el-table>
          <div class="pager">
            <span class="muted-sm">第 {{ usagesList.pageIndex.value }} 页 · 本页 {{ usagesList.rows.value.length }} 条 · {{ usagesList.hasMore.value ? '还有下一页' : '已到末页' }}</span>
            <el-space>
              <el-button size="small" :disabled="usagesList.pageIndex.value <= 1" @click="usagesList.prev()">上一页</el-button>
              <el-button size="small" :disabled="!usagesList.hasMore.value" @click="usagesList.next()">下一页</el-button>
            </el-space>
          </div>
        </el-card>
      </el-tab-pane>
    </el-tabs>

    <FinErrorAlert :error="fileError" title="凭据下载" @clear="fileError = null" />

    <!-- 详情抽屉 -->
    <el-drawer v-model="detailDrawer" :title="detailResource === 'fin_plan' ? '收款计划详情（API-06-066）' : detailResource === 'fin_trigger' ? '触发依据详情（API-06-067）' : '用量记录详情（API-06-068）'" size="560px" data-testid="plan-detail-drawer">
      <div v-loading="detailLoading">
        <FinErrorAlert :error="detailError" title="读取详情" @clear="detailError = null" />
        <template v-if="detailRow">
          <el-descriptions :column="1" border size="small">
            <el-descriptions-item v-for="(val, key) in detailRow" :key="String(key)" :label="String(key)">
              <span v-if="typeof val === 'object' && val !== null" class="pre-json-inline">{{ JSON.stringify(val) }}</span>
              <span v-else class="mono">{{ strOrEmpty(val) }}</span>
            </el-descriptions-item>
          </el-descriptions>

          <template v-if="detailResource === 'fin_plan'">
            <h4 class="mt12">只读触发条件（conditions）</h4>
            <pre class="pre-json">{{ JSON.stringify(detailRow.conditions, null, 2) }}</pre>

            <h4 class="mt12">本计划触发条件核对清单</h4>
            <FinErrorAlert :error="planTriggersError" title="触发记录加载" @clear="planTriggersError = null" />
            <p v-if="planReceivablesLinkNote" class="muted-sm">{{ planReceivablesLinkNote }}</p>
            <ul class="check-list" data-testid="condition-checklist">
              <li v-for="c in conditionChecklist" :key="c.key" :class="`st-${c.state}`">
                <span class="mono">{{ c.key }}</span>
                <el-tag size="small" :type="c.state === 'ok' ? 'success' : c.state === 'revoked' ? 'danger' : 'info'">{{ c.label }}</el-tag>
                <span v-if="c.time" class="muted-sm">{{ c.time }}</span>
              </li>
              <li v-if="conditionChecklist.length === 0" class="muted-sm">无 required_keys 或当前无触发记录</li>
            </ul>
            <el-space wrap class="mt12">
              <el-button size="small" type="primary" plain @click="jumpToTriggers(strOrEmpty(detailRow.id))">查看本计划触发事实列表（API-06-042）</el-button>
              <el-button v-if="detailRow.status === 'booked'" size="small" type="success" plain @click="() => { detailDrawer = false; router.push({ path: '/finance/receivables', query: { plan_id: String(detailRow?.id) } }) }">查看关联应收（UI-06-02）</el-button>
            </el-space>
          </template>

          <div v-if="detailResource === 'fin_usage' && detailRow.proof_id" class="mt12">
            <el-button type="primary" plain size="small" @click="downloadProof(strOrEmpty(detailRow.proof_id))">受控下载客户凭据（proof_id）</el-button>
          </div>
        </template>
      </div>
    </el-drawer>

    <CreatePlanDialog
      v-model="createPlanVisible"
      :initial-version-id="selectedVersionId"
      :initial-contract-id="selectedContractId"
      :employees="lookups.employees.value"
      :employees-forbidden="lookups.employeesForbidden.value"
      @done="loadPlans(true)"
    />
    <UsageCreateDialog v-model="usageCreateVisible" @done="onUsageCreated" />

    <FinActionDialog
      v-model="actionDialog.visible"
      :kind="actionDialog.kind"
      :title="actionDialog.title"
      :items="actionDialog.items"
      resource="fin_plan"
      @done="onPlanActionDone"
    />
  </div>
</template>

<style scoped>
.fin-page {
  padding: 4px 0 24px;
}
.mb12 {
  margin-bottom: 12px;
}
.mb8 {
  margin-bottom: 8px;
}
.mt8 {
  margin-top: 8px;
}
.mt12 {
  margin-top: 12px;
}
.card-head {
  display: flex;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 8px;
  font-weight: 600;
}
.muted-sm {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.pre-json {
  background: var(--el-fill-color-light);
  padding: 10px;
  border-radius: 4px;
  font-size: 12px;
  max-height: 240px;
  overflow: auto;
}
.pre-json-inline {
  font-size: 12px;
  word-break: break-all;
}
.batch-bar {
  display: flex;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}
.pager {
  margin-top: 10px;
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}
.flex-between {
  display: flex;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 8px;
}
.mono {
  font-family: var(--hope-font-mono, monospace);
}
.check-list {
  list-style: none;
  padding: 0;
  margin: 0;
}
.check-list li {
  display: flex;
  gap: 10px;
  align-items: center;
  padding: 6px 8px;
  border-bottom: 1px solid var(--el-border-color-lighter);
  font-size: 12px;
}
.check-list li.st-revoked {
  color: var(--el-color-danger);
}
.check-list li.st-pending {
  color: var(--el-text-color-secondary);
}
</style>
