<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import {
  getWfSimulation,
  getWfVersion,
  listWfSimulations,
  listWfTemplates,
  listWfVersions,
  publishWfVersion,
  simulateWfVersion,
} from '@/lib/apiWorkflow'
import {
  WF_VERSION_STATE_META,
  metaOf,
  wfPerm,
} from '@/lib/workflowCatalog'
import {
  cursorNavCanPrev,
  cursorNavInit,
  cursorNavNext,
  cursorNavPrev,
  cursorNavReset,
  describeWfError,
  formatDateTime,
  isStaleVersionError,
  isUuid,
  shortUuid,
  WfLocalValidationError,
  validateReasonText,
  validateSampleObject,
  type CursorNav,
} from '@/lib/workflowRules'
import WfErrorAlert from '@/components/workflow/WfErrorAlert.vue'
import WfTag from '@/components/workflow/WfTag.vue'
import WfSmPanel from '@/components/workflow/WfSmPanel.vue'

interface VerRow {
  id: string
  template_id: string
  revision: number
  state: string
  priority: number
  owner_id: string
  row_version: number
  starts_at?: string
  [key: string]: unknown
}

const route = useRoute()
const router = useRouter()
const session = useSessionStore()
const can = (code: string) => session.can(code)

const tplOptions = ref<Array<{ id: string; code: string; name: string }>>([])
const tplLoading = ref(false)
const selectedTemplateId = ref('')
const versions = ref<VerRow[]>([])
const verListLoading = ref(false)
const selectedVersionId = ref('')
const selectedVersion = ref<VerRow | null>(null)
const directVersionInput = ref('')
const pageError = ref<unknown>(null)

async function loadTemplateOptions() {
  if (!can(wfPerm(22))) return
  tplLoading.value = true
  try {
    const res = await listWfTemplates({}, { limit: 100 })
    tplOptions.value = res.items.map((t) => ({ id: String(t.id), code: String(t.code || ''), name: String(t.name || '') }))
  } catch (e) {
    pageError.value = e
  } finally {
    tplLoading.value = false
  }
}

async function onTemplateChange(tid: string, autoSelectFirst = false) {
  selectedTemplateId.value = tid
  versions.value = []
  if (!tid || !can(wfPerm(23))) return
  verListLoading.value = true
  try {
    const res = await listWfVersions({ template_id: tid }, { limit: 100 })
    versions.value = res.items as VerRow[]
    if (autoSelectFirst && versions.value.length > 0) {
      await selectVersionById(versions.value[0].id, versions.value[0])
    }
  } catch (e) {
    pageError.value = e
  } finally {
    verListLoading.value = false
  }
}

async function selectVersionById(versionId: string, known?: VerRow) {
  if (!versionId || !isUuid(versionId)) {
    pageError.value = Object.assign(new Error('版本 ID 须为合法 UUID'), { code: 'INVALID_FIELD', status: 422 })
    return
  }
  pageError.value = null
  selectedVersionId.value = versionId
  simResult.value = null
  pubResult.value = null
  if (known) {
    selectedVersion.value = known
  } else if (can(wfPerm(37))) {
    try {
      const res = await getWfVersion(versionId)
      selectedVersion.value = res.data as VerRow
    } catch (e) {
      pageError.value = e
      return
    }
  } else {
    selectedVersion.value = { id: versionId, template_id: selectedTemplateId.value, revision: 0, state: 'draft', priority: 0, owner_id: '', row_version: 1 }
  }
  if (selectedVersion.value.template_id && selectedTemplateId.value !== selectedVersion.value.template_id) {
    await onTemplateChange(selectedVersion.value.template_id)
  }
  await loadSimHistory(true)
}

function pickVersion(v: VerRow) {
  void selectVersionById(v.id, v)
}

async function loadDirectVersion() {
  const v = directVersionInput.value.trim()
  if (!v) return
  await selectVersionById(v)
  void router.replace({ query: { ...route.query, version_id: v } })
}

async function refreshSelectedVersion() {
  if (!selectedVersion.value || !can(wfPerm(37))) return
  try {
    const res = await getWfVersion(selectedVersion.value.id)
    selectedVersion.value = res.data as VerRow
    versions.value = versions.value.map((v) => (v.id === selectedVersion.value!.id ? (res.data as VerRow) : v))
  } catch (e) {
    pageError.value = e
  }
}

const simCompareRows = ref<Array<{ field: string; before: unknown; after: unknown; critical: boolean }>>([])
const simRefreshNotice = ref('')
const pubCompareRows = ref<Array<{ field: string; before: unknown; after: unknown; critical: boolean }>>([])
const pubRefreshNotice = ref('')

function buildSimCompareRows(serverRv?: number): Array<{ field: string; before: unknown; after: unknown; critical: boolean }> {
  return [
    {
      field: 'If-Match 版本 row_version',
      before: `本地缓存 row_version=${selectedVersion.value?.row_version ?? '—'}`,
      after: serverRv !== undefined ? `服务端当前 row_version=${serverRv}` : '待重新读取服务端版本号',
      critical: true,
    },
    {
      field: '本地模拟样本 sample（amount / applicant_id）',
      before: `${sAmount.value} / ${sApplicantId.value || '—'}`,
      after: '本地输入样本（保留不覆盖）',
      critical: false,
    },
  ]
}

async function handleSimRefresh() {
  await refreshSelectedVersion()
  simCompareRows.value = buildSimCompareRows(Number(selectedVersion.value?.row_version || 0) || undefined)
  const localRvNote = describeWfError(simError.value).currentRowVersion
  simRefreshNotice.value = `已读取服务端最新版本 row_version=${selectedVersion.value?.row_version ?? '—'}${localRvNote !== undefined ? `（412 返回服务端版本号为 ${localRvNote}）` : ''}（未自动重新执行模拟）。样本输入已保留，请核对后手动点击「执行模拟（003）」。`
  simError.value = null
}

async function handlePubRefresh() {
  await refreshSelectedVersion()
  pubCompareRows.value = [
    { field: 'If-Match 版本 row_version', before: '原提交版本号已过期', after: `已刷新为服务端最新 row_version=${selectedVersion.value?.row_version ?? '—'}`, critical: true },
    { field: '当前版本状态 state', before: '见此前提交时状态', after: `${selectedVersion.value?.state || '—'}（仅 draft 可发布）`, critical: true },
  ]
  pubConfirmed.value = false
  pubRefreshNotice.value = '已读取服务端最新版本 row_version 与状态（未自动重新发布）。若版本仍为草稿，请重新勾选复核确认后手动点击「确认发布」；若已被他人发布或状态变更，请关闭本弹窗。'
  pubError.value = null
}

const canQueryTemplatesUi = computed(() => can(wfPerm(22)) && can(wfPerm(23)))

onMounted(async () => {
  sApplicantId.value = session.me?.account_id || ''
  syncSampleText()
  await loadTemplateOptions()
  const qVer = String(route.query.version_id || '').trim()
  const qTpl = String(route.query.template_id || '').trim()
  if (qTpl) {
    selectedTemplateId.value = qTpl
    await onTemplateChange(qTpl)
  }
  if (qVer) {
    directVersionInput.value = qVer
    await selectVersionById(qVer)
  } else if (selectedTemplateId.value && versions.value.length > 0) {
    await selectVersionById(versions.value[0].id, versions.value[0])
  }
})

// ---------- 样本模拟（003） ----------
const sDeptId = ref('')
const sAmount = ref('6000.00')
const sEntityId = ref('')
const sApplicantId = ref('')
const sampleText = ref('')
const sampleMode = ref<'form' | 'json'>('form')
const simRunning = ref(false)
const simError = ref<unknown>(null)
const simResult = ref<Record<string, unknown> | null>(null)
let lastSimRetry: (() => Promise<void>) | null = null

function formSampleObject(): Record<string, unknown> {
  return {
    dept_id: sDeptId.value.trim(),
    amount: sAmount.value.trim(),
    entity_id: sEntityId.value.trim(),
    applicant_id: sApplicantId.value.trim(),
  }
}

function syncSampleText() {
  sampleText.value = JSON.stringify(formSampleObject(), null, 2)
}

function fillSamplePreset() {
  sDeptId.value = '01900000-0000-7000-8000-000000009901'
  sAmount.value = '6000.00'
  sEntityId.value = '01900000-0000-7000-8000-000000009900'
  sApplicantId.value = session.me?.account_id || ''
  syncSampleText()
}

function fillMyselfApplicant() {
  sApplicantId.value = session.me?.account_id || ''
  syncSampleText()
}

// 边界样本快捷模板（整数分运算，禁止浮点数参与金额计算）
function fillBoundaryPreset(kind: 'below' | 'threshold' | 'above' | 'self') {
  sEntityId.value = '01900000-0000-7000-8000-000000009900'
  sDeptId.value = kind === 'below' ? '01900000-0000-7000-8000-000000009902' : '01900000-0000-7000-8000-000000009901'
  sAmount.value = kind === 'below' ? '4999.99' : kind === 'threshold' ? '5000.00' : kind === 'above' ? '5000.01' : '6000.00'
  sApplicantId.value = session.me?.account_id || ''
  sampleMode.value = 'form'
  syncSampleText()
  ElMessage.info('已填入边界样本模板（金额按整数分精确计算），可直接编辑后点击模拟；空值边界因后端强制非空会触发本地预检提示。')
}

function currentSample(): Record<string, unknown> {
  if (sampleMode.value === 'json') {
    const parsed = JSON.parse(sampleText.value || '{}') as unknown
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) throw new Error('样本 JSON 必须为对象')
    return parsed as Record<string, unknown>
  }
  return formSampleObject()
}

const traceRows = computed(() => {
  const r = simResult.value
  return r && Array.isArray(r.trace) ? (r.trace as Array<Record<string, unknown>>) : []
})
const issueList = computed(() => {
  const r = simResult.value
  return r && Array.isArray(r.issues) ? r.issues : []
})

async function runSimulate() {
  if (simRunning.value || !selectedVersion.value) return
  simError.value = null
  let sample: Record<string, unknown>
  try {
    sample = currentSample()
  } catch (e) {
    simError.value = Object.assign(new Error(`样本 JSON 解析失败：${(e as Error).message}`), { code: 'INVALID_FIELD', status: 422 })
    return
  }
  const invalid = validateSampleObject(sample)
  if (invalid) {
    // 本地预检拦截如实标 LOCAL_VALIDATION（未发送 HTTP 请求，不伪造服务端 10_003_SAMPLE_INCOMPLETE）
    simError.value = new WfLocalValidationError(`${invalid}（若提交至服务端将对应 10_003_SAMPLE_INCOMPLETE；本次未发出请求）`, 'sample')
    return
  }
  lastSimRetry = () => executeSimulate(sample)
  await executeSimulate(sample)
}

async function executeSimulate(sample: Record<string, unknown>) {
  const v = selectedVersion.value
  if (!v || simRunning.value) return
  simRunning.value = true
  simError.value = null
  try {
    const res = await simulateWfVersion(v.id, sample, v.row_version)
    simResult.value = res.data
    if (res.data.passed) {
      ElMessage.success('模拟通过（passed=true），可作为发布依据')
      const sid = String(res.data.simulation_id || res.data.id || '')
      if (sid) pubForm.simulation_id = sid
    } else {
      ElMessage.warning('模拟未通过（passed=false），不可用于发布')
    }
    await loadSimHistory(true)
  } catch (e) {
    simRefreshNotice.value = ''
    simError.value = e
    simCompareRows.value = isStaleVersionError(e) ? buildSimCompareRows(describeWfError(e).currentRowVersion) : []
  } finally {
    simRunning.value = false
  }
}

function retryLastSim() {
  if (lastSimRetry) void lastSimRetry()
}

// ---------- 模拟历史列表（026）与详情（040） ----------
const simFilters = reactive({ passed: '' as '' | 'true' | 'false', limit: 10 })
const simHistory = ref<Array<Record<string, unknown>>>([])
const simListLoading = ref(false)
const simListError = ref<unknown>(null)
const simHasMore = ref(false)
const simCursor = ref<string | null>(null)
const simNav = ref<CursorNav>(cursorNavInit())

async function loadSimHistory(reset = false) {
  const vid = selectedVersionId.value
  if (!vid || !can(wfPerm(26))) {
    simHistory.value = []
    return
  }
  if (reset) {
    simNav.value = cursorNavReset()
    simCursor.value = null
  }
  simListLoading.value = true
  simListError.value = null
  try {
    const res = await listWfSimulations({
      version_id: vid,
      ...(simFilters.passed ? { passed: simFilters.passed === 'true' } : {}),
    }, { limit: simFilters.limit, cursor: simCursor.value })
    simHistory.value = res.items
    simHasMore.value = res.hasMore
    simCursor.value = res.nextCursor
  } catch (e) {
    simListError.value = e
  } finally {
    simListLoading.value = false
  }
}

function simPageNext() {
  if (!simHasMore.value || !simCursor.value) return
  simNav.value = cursorNavNext(simNav.value, simCursor.value)
  simCursor.value = simNav.value.current
  void loadSimHistory(false)
}
function simPagePrev() {
  simNav.value = cursorNavPrev(simNav.value)
  simCursor.value = simNav.value.current
  void loadSimHistory(false)
}

const simDetailVisible = ref(false)
const simDetailLoading = ref(false)
const simDetail = ref<Record<string, unknown> | null>(null)
const simDetailError = ref<unknown>(null)
let simDetailTargetId = ''

async function openSimDetail(row: Record<string, unknown>) {
  if (!can(wfPerm(40))) return
  simDetailTargetId = String(row.id)
  simDetailVisible.value = true
  simDetailLoading.value = true
  simDetailError.value = null
  try {
    const res = await getWfSimulation(simDetailTargetId)
    simDetail.value = res.data
  } catch (e) {
    simDetailError.value = e
  } finally {
    simDetailLoading.value = false
  }
}

function useSimulationForPublish(simId: string, rowVersion?: number) {
  pubForm.simulation_id = simId
  if (rowVersion !== undefined) selectedSimulationRowVersion.value = rowVersion
  simDetailVisible.value = false
  ElMessage.info('已填入发布表单 simulation_id，请补充发布原因后提交复核')
}

// ---------- 复核发布（004） ----------
const pubForm = reactive({ simulation_id: '', reason: '' })

const passedSimulationOptions = computed(() => {
  const vid = selectedVersionId.value
  const out: Array<{ id: string; label: string }> = []
  const seen = new Set<string>()
  if (simResult.value && simResult.value.passed) {
    const sid = String(simResult.value.simulation_id || simResult.value.id || '')
    if (isUuid(sid)) {
      seen.add(sid)
      out.push({ id: sid, label: `${shortUuid(sid)} · 本次模拟通过（passed=true）` })
    }
  }
  for (const row of simHistory.value) {
    const rid = String(row.id || '')
    if (row.passed && isUuid(rid) && !seen.has(rid) && (!vid || String(row.version_id) === vid)) {
      seen.add(rid)
      out.push({ id: rid, label: `${shortUuid(rid)} · 历史模拟通过（${formatDateTime(row.created_at)}）` })
    }
  }
  return out
})
const pubDialogVisible = ref(false)
const pubRunning = ref(false)
const pubError = ref<unknown>(null)
const pubResult = ref<Record<string, unknown> | null>(null)
const pubConfirmed = ref(false)
const selectedSimulationRowVersion = ref<number | null>(null)

const reasonError = computed(() => (pubForm.reason ? validateReasonText(pubForm.reason, '发布原因', 300) : null))

const pubLocalWarnings = computed(() => {
  const out: string[] = []
  const v = selectedVersion.value
  if (!v) return out
  if (v.state !== 'draft') out.push(`当前版本状态为「${metaOf(WF_VERSION_STATE_META, v.state).label}（${v.state}）」，非草稿状态发布将被服务端拒绝（422 10_004_STATE）。`)
  if (v.owner_id && session.me?.employee_id && v.owner_id === session.me.employee_id) {
    out.push('当前登录人与版本编制人（owner_id）为同一员工，服务端可能按职责分离拦截（409 10_004_MATCH_CONFLICT）；请由独立复核人账号执行发布。')
  }
  if (v.priority !== undefined) {
    out.push('提示：版本优先级须严格高于同资源当前已发布的最高优先级（否则服务端返回 409 10_004_MATCH_CONFLICT）；该版本 owner_id 与模板 owner_id 的任职分离由后端最终校验。')
  }
  return out
})

function openPublishDialog(simId?: string) {
  if (simId) pubForm.simulation_id = simId
  pubError.value = null
  pubConfirmed.value = false
  pubDialogVisible.value = true
}

let lastPubRetry: (() => Promise<void>) | null = null

async function submitPublish() {
  const v = selectedVersion.value
  if (!v || pubRunning.value) return
  pubError.value = null
  if (!isUuid(pubForm.simulation_id)) {
    pubError.value = Object.assign(new Error('请填写或选取合法的模拟记录 UUID（simulation_id）'), { code: 'INVALID_FIELD', status: 422 })
    return
  }
  const rErr = validateReasonText(pubForm.reason, '发布原因', 300)
  if (rErr) {
    pubError.value = Object.assign(new Error(rErr), { code: 'INVALID_FIELD', status: 422 })
    return
  }
  lastPubRetry = () => executePublish()
  await executePublish()
}

async function executePublish() {
  const v = selectedVersion.value
  if (!v || pubRunning.value) return
  pubRunning.value = true
  pubError.value = null
  try {
    const res = await publishWfVersion(v.id, pubForm.simulation_id.trim(), pubForm.reason.trim(), v.row_version)
    pubResult.value = res.data
    ElMessage.success('版本已发布成功')
    pubDialogVisible.value = false
    if (can(wfPerm(37))) {
      await refreshSelectedVersion()
    } else {
      selectedVersion.value = { ...v, state: String(res.data.state || 'published'), row_version: typeof res.data.row_version === 'number' ? res.data.row_version : v.row_version + 1 }
    }
  } catch (e) {
    pubRefreshNotice.value = ''
    pubError.value = e
    if (isStaleVersionError(e)) {
      const rv = describeWfError(e).currentRowVersion
      pubCompareRows.value = [
        { field: 'If-Match 版本 row_version', before: `提交时 row_version=${selectedVersion.value?.row_version ?? '—'}`, after: rv !== undefined ? `服务端当前 row_version=${rv}` : '服务端版本已变更', critical: true },
        { field: '依据模拟 simulation_id', before: pubForm.simulation_id || '—', after: '本地发布依据保留（不自动重提）', critical: false },
      ]
    } else {
      pubCompareRows.value = []
    }
  } finally {
    pubRunning.value = false
  }
}

function retryLastPub() {
  if (lastPubRetry) void lastPubRetry()
}
</script>

<template>
  <div class="page" data-ui-code="UI-10-02" data-test="ui-10-02">
    <div class="page-header">
      <div>
        <h2>模拟路径与发布 <el-tag size="small" effect="plain" type="info">UI-10-02</el-tag></h2>
        <p class="muted">样本试算、路径轨迹、模拟历史查询与独立复核发布 · 发布权限 <code>api.10.004</code>（复核职责分离，管理员亦无默认发布权）</p>
      </div>
      <div class="header-actions">
        <el-button v-if="selectedVersionId" :disabled="verListLoading" @click="refreshSelectedVersion">刷新当前版本</el-button>
      </div>
    </div>

    <el-alert v-if="!can('api.10.026')" type="info" :closable="false" show-icon class="mb12"
      title="当前账号未授模拟列表权限（api.10.026），仍可执行已授权的版本模拟或发布操作" />

    <WfErrorAlert v-if="pageError" :error="pageError" @close="pageError = null" @refresh="loadTemplateOptions" />

    <el-card shadow="never" class="mb12">
      <template #header><span>选择目标版本（辅助定位复用 API-10-022 / 023 / 037，支持深链 ?version_id=）</span></template>
      <div v-if="canQueryTemplatesUi" class="tpl-select-grid">
        <div>
          <div class="lbl">流程模板（{{ tplOptions.length }}）</div>
          <el-select v-model="selectedTemplateId" filterable clearable placeholder="选择模板" style="width: 100%" :loading="tplLoading" @change="(v: string) => onTemplateChange(v, true)">
            <el-option v-for="t in tplOptions" :key="t.id" :label="`${t.name}（${t.code}）`" :value="t.id" />
          </el-select>
        </div>
        <div>
          <div class="lbl">版本列表（点击选择） · 共 {{ versions.length }} 个</div>
          <div class="ver-chip-box" v-loading="verListLoading">
            <el-check-tag v-for="v in versions" :key="v.id" :checked="v.id === selectedVersionId" class="ver-chip" @change="() => pickVersion(v)">
              rev {{ v.revision }} · {{ metaOf(WF_VERSION_STATE_META, v.state).label }} · p{{ v.priority }}
            </el-check-tag>
            <span v-if="!versions.length" class="muted small">暂无版本，或选择左侧模板加载</span>
          </div>
        </div>
      </div>
      <div class="direct-row mt12">
        <el-input v-model="directVersionInput" placeholder="直接输入版本 UUID 读取详情并模拟/查看（无需 051 编辑器权限）" style="max-width: 460px" clearable />
        <el-button @click="loadDirectVersion">按版本 ID 加载</el-button>
      </div>
    </el-card>

    <template v-if="selectedVersion">
      <el-card shadow="never" class="mb12">
        <template #header>
          <div class="card-head">
            <span>
              版本详情：<strong>{{ shortUuid(selectedVersion.id) }}</strong>（完整 <code class="small">{{ selectedVersion.id }}</code>）
            </span>
            <div class="btn-group">
              <WfTag :label="metaOf(WF_VERSION_STATE_META, selectedVersion.state).label" :type="metaOf(WF_VERSION_STATE_META, selectedVersion.state).type" :code="selectedVersion.state" />
              <span class="small muted">revision {{ selectedVersion.revision }} · priority {{ selectedVersion.priority }} · row_version {{ selectedVersion.row_version }}</span>
            </div>
          </div>
        </template>

        <el-row :gutter="16">
          <el-col :span="13" :xs="24" :md="13">
            <h4 class="sub-title">样本试算（API-10-003 · api.10.003）</h4>
            <p class="muted small">后端样本关键四键 <code>dept_id / amount / entity_id / applicant_id</code> 均不可为 null；其中 <code>applicant_id</code> 为<strong>申请人账号 UUID（iam_account.id）</strong>，后端会自动解析员工并排除其本人作为审批人（自审回避）。</p>
            <div class="btn-group mb8">
              <el-button size="small" @click="fillSamplePreset">填入合成样本预设</el-button>
              <el-button size="small" @click="fillMyselfApplicant">将申请人设为本登录账号</el-button>
              <el-dropdown trigger="click" size="small" @command="(k: string) => fillBoundaryPreset(k as 'below' | 'threshold' | 'above' | 'self')">
                <el-button size="small" plain>边界样本模板 ▾</el-button>
                <template #dropdown>
                  <el-dropdown-menu>
                    <el-dropdown-item command="below">低于阈值 0.01（amount=4999.99）</el-dropdown-item>
                    <el-dropdown-item command="threshold">临界阈值（amount=5000.00）</el-dropdown-item>
                    <el-dropdown-item command="above">高于阈值 0.01（amount=5000.01）</el-dropdown-item>
                    <el-dropdown-item command="self">自审冲突样本（applicant_id=本人账号，测回避）</el-dropdown-item>
                  </el-dropdown-menu>
                </template>
              </el-dropdown>
              <el-button size="small" text type="primary" @click="sampleMode = sampleMode === 'form' ? 'json' : 'form'; sampleMode === 'json' && syncSampleText()">
                切换为{{ sampleMode === 'form' ? 'JSON 编辑' : '字段表单' }}
              </el-button>
            </div>
            <template v-if="sampleMode === 'form'">
              <el-form label-position="top" size="small">
                <div class="two-col">
                  <el-form-item label="dept_id（部门 UUID）" required><el-input v-model="sDeptId" placeholder="部门 UUID" /></el-form-item>
                  <el-form-item label="amount（金额字符串，不可为 null）" required><el-input v-model="sAmount" placeholder="如 6000.00" /></el-form-item>
                  <el-form-item label="entity_id（主体标识）" required><el-input v-model="sEntityId" placeholder="主体 UUID" /></el-form-item>
                  <el-form-item label="applicant_id（申请人账号 UUID）" required><el-input v-model="sApplicantId" placeholder="iam_account.id" /></el-form-item>
                </div>
              </el-form>
            </template>
            <el-input v-else v-model="sampleText" type="textarea" :rows="7" class="mb8" />

            <WfErrorAlert v-if="simError" :error="simError" :compare-rows="simCompareRows.length ? simCompareRows : null" @close="simError = null" @retry="retryLastSim" @refresh="handleSimRefresh" @discard="simError = null" />
            <el-alert v-if="simRefreshNotice" class="mb8" type="success" :closable="true" show-icon :title="simRefreshNotice" data-test="sim-refresh-notice" />
            <el-button v-if="can('api.10.003')" type="primary" :loading="simRunning" :disabled="simRunning" data-test="run-simulate" @click="runSimulate">执行模拟（003）</el-button>
            <span v-else class="muted small">当前账号无模拟权限（api.10.003），仅可查看历史模拟记录或执行复核发布。</span>
          </el-col>

          <el-col :span="11" :xs="24" :md="11">
            <h4 class="sub-title">本次模拟结果（API-10-003 返回）</h4>
            <el-empty v-if="!simResult" description="尚未在本页运行模拟；可在下方历史列表选择「轨迹 040」查看历史模拟" :image-size="70" />
            <template v-else>
              <div class="sim-sum mb8">
                <WfTag :label="simResult.passed ? '模拟通过（passed=true）' : '模拟未通过（passed=false）'" :type="simResult.passed ? 'success' : 'danger'" />
                <div class="small mono mt6">simulation_id：<code>{{ simResult.simulation_id || simResult.id }}</code></div>
              </div>
              <el-alert v-if="issueList.length" type="error" :closable="false" class="mb8" title="阻断问题（issues）">
                <ul class="issue-ul">
                  <li v-for="(iss, i) in issueList" :key="i">{{ String(iss) }}</li>
                </ul>
              </el-alert>
              <h5 class="mt0 mb4">路径高亮与轨迹 trace（命中路径加粗 #1553C7；未命中分支灰显虚线 #DCE3ED 示意）</h5>
              <div class="trace-graph mb8" data-test="sim-path-graph">
                <template v-for="(t, idx) in traceRows" :key="idx">
                  <span v-if="idx > 0" class="trace-arrow" aria-hidden="true">━▶</span>
                  <span class="trace-node-hit">{{ String(t.node) }}</span>
                </template>
                <span v-if="!traceRows.length" class="muted small">（本次未返回路径节点）</span>
              </div>
              <div class="small muted mb8" aria-hidden="true">
                <span class="trace-ghost">未命中分支（虚线灰显示意）</span>
                <span class="ml6">说明：后端 003 trace 返回本次命中的节点序列及 reason（不含未命中分支全图），下方提供等价的屏幕阅读器文字清单。</span>
              </div>
              <el-table :data="traceRows" size="small" border max-height="260">
                <el-table-column type="index" width="48" />
                <el-table-column prop="node" label="节点编码 node" width="120" />
                <el-table-column prop="reason" label="路径原因 reason" min-width="220" />
              </el-table>
              <div v-if="simResult.passed && can('api.10.004')" class="mt8">
                <el-button size="small" type="success" plain @click="openPublishDialog(String(simResult.simulation_id || simResult.id))">以此模拟结果发起发布（004）</el-button>
              </div>
            </template>
          </el-col>
        </el-row>
      </el-card>

      <el-card shadow="never" class="mb12" v-loading="simListLoading">
        <template #header>
          <div class="card-head">
            <span>模拟历史列表（API-10-026 · 白名单筛选 version_id / passed）</span>
            <div class="btn-group">
              <el-select v-model="simFilters.passed" size="small" clearable placeholder="passed 全部" style="width: 140px" @change="loadSimHistory(true)">
                <el-option label="通过 true" value="true" />
                <el-option label="未通过 false" value="false" />
              </el-select>
              <el-select v-model="simFilters.limit" size="small" style="width: 90px" @change="loadSimHistory(true)">
                <el-option v-for="n in [10, 20, 50]" :key="n" :label="`${n} 条`" :value="n" />
              </el-select>
              <el-button size="small" @click="loadSimHistory(true)">刷新</el-button>
              <el-button size="small" :disabled="!cursorNavCanPrev(simNav) || simListLoading" @click="simPagePrev">上一页</el-button>
              <el-button size="small" :disabled="!simHasMore || !simCursor || simListLoading" @click="simPageNext">下一页</el-button>
            </div>
          </div>
        </template>
        <WfErrorAlert v-if="simListError" :error="simListError" @close="simListError = null" @refresh="loadSimHistory(true)" @reset-cursor="loadSimHistory(true)" />
        <el-table :data="simHistory" size="small" border empty-text="该版本暂无模拟记录">
          <el-table-column label="模拟 ID" min-width="120">
            <template #default="{ row }"><code>{{ shortUuid(row.id) }}</code></template>
          </el-table-column>
          <el-table-column label="结果" width="120">
            <template #default="{ row }"><WfTag :label="row.passed ? '通过' : '未通过'" :type="row.passed ? 'success' : 'danger'" /></template>
          </el-table-column>
          <el-table-column label="轨迹步数" width="90">
            <template #default="{ row }">{{ Array.isArray(row.trace) ? row.trace.length : 0 }}</template>
          </el-table-column>
          <el-table-column label="测试人 tester_id" min-width="130">
            <template #default="{ row }"><code>{{ shortUuid(row.tester_id) }}</code></template>
          </el-table-column>
          <el-table-column label="时间 created_at" min-width="160">
            <template #default="{ row }">{{ formatDateTime(row.created_at) }}</template>
          </el-table-column>
          <el-table-column label="操作" min-width="230">
            <template #default="{ row }">
              <el-button v-if="can('api.10.040')" size="small" text type="primary" @click="openSimDetail(row)">查看轨迹（040）</el-button>
              <el-button v-if="row.passed && can('api.10.004')" size="small" text type="success" @click="useSimulationForPublish(String(row.id))">选作发布依据</el-button>
            </template>
          </el-table-column>
        </el-table>
      </el-card>

      <el-card shadow="never" class="mb12" data-test="publish-section">
        <template #header><span>独立复核发布（API-10-004 · api.10.004 · SM1002-1-A01）</span></template>
        <el-alert type="warning" :closable="false" class="mb12"
          title="G18 发布与测试权限分离"
          description="系统按服务端权限点判定：只有具备 api.10.004 的独立复核账号可见并可提交发布；同一人不能既编制又复核发布；发布后旧已发布版本按优先级规则决定匹配（高 priority 优先），不追溯改写已在途实例。" />
        <div v-for="(w, i) in pubLocalWarnings" :key="i" class="pub-warn">{{ w }}</div>
        <template v-if="can('api.10.004')">
          <el-form label-position="top" size="small" style="max-width: 780px">
            <el-form-item label="用于发布的模拟记录 simulation_id（仅从本版本模拟历史 026 中选择 passed=true 的记录，不允许手填任意 UUID）" required>
              <el-select v-model="pubForm.simulation_id" filterable placeholder="请选择本版本模拟通过的 simulation_id" style="width: 100%" data-test="pub-sim-id">
                <el-option v-for="opt in passedSimulationOptions" :key="opt.id" :label="opt.label" :value="opt.id" />
              </el-select>
              <p v-if="!passedSimulationOptions.length" class="muted small mb0">当前已加载列表中暂无 passed=true 模拟记录（若历史筛选设为 passed=false 或分页未覆盖，请先运行一次通过模拟或清空筛选加载）。</p>
            </el-form-item>
            <el-form-item label="发布原因 reason（1～300 字符）" required :error="reasonError || ''">
              <el-input v-model="pubForm.reason" type="textarea" :rows="3" maxlength="300" show-word-limit placeholder="请写明复核依据与业务影响" data-test="pub-reason" />
            </el-form-item>
            <el-button type="success" :disabled="selectedVersion.state !== 'draft' || pubRunning" data-test="open-publish-dialog" @click="openPublishDialog()">提交复核发布（004）</el-button>
            <span v-if="selectedVersion.state !== 'draft'" class="muted small ml8">非草稿状态不可发布</span>
          </el-form>
        </template>
        <el-alert v-else type="info" :closable="false" title="当前账号未具备 api.10.004 发布复核权限" description="发布按钮按权限点隐藏。请切换独立复核角色账号（服务端权限点含 wf_version:publish）执行发布；本页可正常进行模拟测试。" />

        <WfErrorAlert v-if="pubError" :error="pubError" class="mt12" :compare-rows="pubCompareRows.length ? pubCompareRows : null" @close="pubError = null" @retry="retryLastPub" @refresh="handlePubRefresh" @discard="pubError = null" />
        <el-alert v-if="pubRefreshNotice" class="mt12" type="success" :closable="true" show-icon :title="pubRefreshNotice" data-test="pub-refresh-notice" />

        <el-result v-if="pubResult" icon="success" title="版本发布成功（SM1002-1-A01）" :sub-title="`版本 ID：${selectedVersion.id} · 新 row_version：${pubResult.row_version ?? selectedVersion.row_version} · 审计记录 history_id：${pubResult.history_id || '—'}`">
          <template #extra>
            <el-button size="small" @click="pubResult = null">收起发布结果</el-button>
          </template>
        </el-result>
      </el-card>
    </template>

    <WfSmPanel :sm-ids="['SM1002-1']" :current-state="selectedVersion?.state" />

    <el-drawer v-model="simDetailVisible" title="模拟记录详情（API-10-040 · api.10.040）" size="52%">
      <WfErrorAlert v-if="simDetailError" :error="simDetailError" @close="simDetailError = null" @refresh="() => simDetailTargetId && openSimDetail({ id: simDetailTargetId })" />
      <div v-loading="simDetailLoading">
        <template v-if="simDetail">
          <div class="mb12">
            <WfTag :label="simDetail.passed ? '通过 passed=true' : '未通过 passed=false'" :type="simDetail.passed ? 'success' : 'danger'" />
            <div class="mono small mt6">id：<code>{{ simDetail.id }}</code> · version_id：<code>{{ simDetail.version_id }}</code></div>
          </div>
          <h4>路径轨迹 trace</h4>
          <el-table :data="Array.isArray(simDetail.trace) ? simDetail.trace : []" size="small" border>
            <el-table-column type="index" width="48" />
            <el-table-column prop="node" label="节点 node" width="120" />
            <el-table-column prop="reason" label="reason" min-width="240" />
          </el-table>
          <h4>issues</h4>
          <pre class="json-pre">{{ JSON.stringify(simDetail.issues, null, 2) }}</pre>
          <h4>样本 sample</h4>
          <pre class="json-pre">{{ JSON.stringify(simDetail.sample, null, 2) }}</pre>
          <el-collapse>
            <el-collapse-item title="完整原始返回字段" name="raw">
              <pre class="json-pre">{{ JSON.stringify(simDetail, null, 2) }}</pre>
            </el-collapse-item>
          </el-collapse>
          <div class="mt12" v-if="simDetail.passed && can('api.10.004')">
            <el-button type="success" @click="useSimulationForPublish(String(simDetail.id)); pubDialogVisible = true">用作发布依据并打开发布确认</el-button>
          </div>
        </template>
      </div>
    </el-drawer>

    <el-dialog v-model="pubDialogVisible" title="确认发布流程版本（API-10-004）" width="600px" :close-on-click-modal="!pubRunning">
      <WfErrorAlert v-if="pubError" :error="pubError" :compare-rows="pubCompareRows.length ? pubCompareRows : null" @close="pubError = null" @retry="retryLastPub" @refresh="handlePubRefresh" @discard="pubError = null" />
      <el-alert v-if="pubRefreshNotice" class="mt12" type="success" :closable="true" show-icon :title="pubRefreshNotice" data-test="pub-refresh-notice" />
      <el-descriptions :column="1" border size="small">
        <el-descriptions-item label="版本 ID">{{ selectedVersion?.id }}</el-descriptions-item>
        <el-descriptions-item label="版本状态 / priority">{{ selectedVersion?.state }} / {{ selectedVersion?.priority }}</el-descriptions-item>
        <el-descriptions-item label="当前 If-Match row_version">{{ selectedVersion?.row_version }}</el-descriptions-item>
        <el-descriptions-item label="依据模拟 simulation_id">{{ pubForm.simulation_id }}</el-descriptions-item>
        <el-descriptions-item label="发布原因">{{ pubForm.reason }}</el-descriptions-item>
      </el-descriptions>
      <el-alert type="warning" :closable="false" class="mt12" title="发布属于敏感配置变更：提交后即刻参与新申请匹配，并写入不可篡改审计事件。服务端强制要求版本至少包含 1 个「审批（approve）」节点（否则 422 10_004_GRAPH_INVALID）。" />
      <el-checkbox v-model="pubConfirmed" class="mt12">本人确认已完成独立复核并批准发布（后端将校验编制/复核分离与优先级冲突）</el-checkbox>
      <template #footer>
        <el-button :disabled="pubRunning" @click="pubDialogVisible = false">取消</el-button>
        <el-button type="success" :loading="pubRunning" :disabled="!pubConfirmed || pubRunning" data-test="confirm-publish" @click="submitPublish">确认发布</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<style scoped>
.trace-graph { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; padding: 10px; border: 1px solid #1553C7; border-radius: 6px; background: rgba(21, 83, 199, 0.05); }
.trace-node-hit { background: #1553C7; color: #fff; font-weight: 700; padding: 4px 10px; border-radius: 4px; font-size: 12px; border: 2px solid #1553C7; }
.trace-arrow { color: #1553C7; font-weight: 700; }
.trace-ghost { border: 1px dashed #DCE3ED; color: #98a2b3; background: #fafbfd; padding: 2px 8px; border-radius: 4px; }
.ml6 { margin-left: 6px; }
.page { padding: 4px 2px 24px; }
.page-header { display: flex; justify-content: space-between; align-items: flex-start; gap: 12px; flex-wrap: wrap; margin-bottom: 14px; }
.page-header h2 { margin: 0 0 6px; display: flex; align-items: center; gap: 8px; }
.muted { color: var(--el-text-color-secondary); }
.small { font-size: 12px; }
.mono { font-family: ui-monospace, monospace; }
.mb12 { margin-bottom: 12px; }
.mb8 { margin-bottom: 8px; }
.mt12 { margin-top: 12px; }
.mt6 { margin-top: 6px; }
.mt0 { margin-top: 0; }
.mb4 { margin-bottom: 4px; }
.ml8 { margin-left: 8px; }
.header-actions, .btn-group { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
.card-head { display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px; }
.tpl-select-grid { display: grid; grid-template-columns: 1fr 2fr; gap: 16px; align-items: start; }
@media (max-width: 1000px) { .tpl-select-grid { grid-template-columns: 1fr; } }
.lbl { font-size: 12px; color: var(--el-text-color-secondary); margin-bottom: 6px; }
.ver-chip-box { display: flex; flex-wrap: wrap; gap: 8px; min-height: 32px; }
.ver-chip { margin-right: 0; }
.direct-row { display: flex; gap: 8px; flex-wrap: wrap; }
.two-col { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
.two-col .el-form-item { margin-bottom: 8px; }
.sub-title { margin: 4px 0 6px; font-size: 13px; }
.issue-ul { margin: 0; padding-left: 18px; }
.json-pre { font-size: 12px; max-height: 220px; overflow: auto; background: var(--el-fill-color-light); padding: 8px; border-radius: 4px; }
.pub-warn { background: var(--el-color-warning-light-9); color: var(--el-color-warning-dark-2); padding: 8px 10px; border-radius: 4px; font-size: 12px; margin-bottom: 6px; }
</style>
