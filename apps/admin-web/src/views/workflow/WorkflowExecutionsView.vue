<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute } from 'vue-router'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import {
  getWfExecution,
  getWfInstance,
  listWfAttachments,
  listWfExecutions,
  retryWfExecution,
  verifyWfExecution,
} from '@/lib/apiWorkflow'
import { WF_EXECUTION_STATE_META, approvalSpecOf, metaOf, wfPerm } from '@/lib/workflowCatalog'
import {
  cursorNavCanPrev,
  cursorNavInit,
  cursorNavNext,
  cursorNavPrev,
  cursorNavReset,
  formatDateTime,
  isUuid,
  objLabel,
  shortUuid,
  toErrorLike,
  validateReasonText,
  type CursorNav,
  type FieldDiff,
} from '@/lib/workflowRules'
import WfErrorAlert from '@/components/workflow/WfErrorAlert.vue'
import WfTag from '@/components/workflow/WfTag.vue'
import WfSmPanel from '@/components/workflow/WfSmPanel.vue'

const route = useRoute()
const session = useSessionStore()
const can = (code: string) => session.can(code)

interface ExecRow {
  id: string
  instance_id: string
  operation_key?: string
  state: string
  attempts?: number
  business_ref?: string | null
  evidence_id?: string | null
  last_error?: string | null
  completed_at?: string | null
  created_at?: string
  updated_at?: string
  row_version: number
  [key: string]: unknown
}

// ---------- 列表（035）----------
const filters = reactive({
  state: '' as '' | 'pending' | 'running' | 'success' | 'failed' | 'unknown',
  instance_id: '',
})
const limit = ref(20)
const loading = ref(false)
const listError = ref<unknown>(null)
const rows = ref<ExecRow[]>([])
const hasMore = ref(false)
const nextCursor = ref<string | null>(null)
const nav = ref<CursorNav>(cursorNavInit())

const filterActive = computed(() => Boolean(filters.state || filters.instance_id.trim()))
const listEmptyText = computed(() => {
  if (filters.state === 'unknown') return '当前没有「结果待核实（unknown）」的执行项'
  if (filterActive.value) return '没有符合当前筛选条件的执行记录（可点击「重置筛选」）'
  return '当前筛选条件下暂无批准后执行项（审批通过后将自动生成执行项；批准≠执行成功）'
})

async function loadList(resetPage = false) {
  if (!can(wfPerm(35))) {
    rows.value = []
    listError.value = null
    return
  }
  if (resetPage) {
    nav.value = cursorNavReset()
    nextCursor.value = null
  }
  loading.value = true
  listError.value = null
  try {
    const f: Record<string, unknown> = {}
    if (filters.state) f.state = filters.state
    if (filters.instance_id.trim()) f.instance_id = filters.instance_id.trim()
    const res = await listWfExecutions(f, { limit: limit.value, cursor: nextCursor.value })
    rows.value = res.items as ExecRow[]
    hasMore.value = res.hasMore
    nextCursor.value = res.nextCursor
  } catch (e) {
    listError.value = e
  } finally {
    loading.value = false
  }
}

function onStateTabChange() {
  void loadList(true)
}

function resetFilters() {
  filters.state = ''
  filters.instance_id = ''
  void loadList(true)
}

function pageNext() {
  if (!hasMore.value || !nextCursor.value) return
  nav.value = cursorNavNext(nav.value, nextCursor.value)
  void loadList(false)
}

function pagePrev() {
  nav.value = cursorNavPrev(nav.value)
  void loadList(false)
}

// ---------- 详情（049，仅用户显式点击加载，严禁 N+1）----------
const detail = ref<ExecRow | null>(null)
const detailVisible = ref(false)
const detailLoading = ref(false)
const detailError = ref<unknown>(null)
const detailNotice = ref('')
/** 非宽权限行若未返回实例 resource，可在具 041 权限时读取用于 verifier 提示 */
const detailResource = ref('')
const instanceContextError = ref<unknown>(null)

async function loadDetailById(id: string, openDrawer = true) {
  if (!can(wfPerm(49))) {
    detailError.value = Object.assign(new Error('当前账号未授执行项详情读取权限 api.10.049'), { status: 403, code: 'FORBIDDEN' })
    if (openDrawer) detailVisible.value = true
    return
  }
  if (openDrawer) detailVisible.value = true
  detailLoading.value = true
  detailError.value = null
  detailNotice.value = ''
  instanceContextError.value = null
  try {
    const res = await getWfExecution(id)
    const row = res.data as ExecRow
    detail.value = row
    rows.value = rows.value.map((r) => (r.id === row.id ? { ...r, ...row } : r))
    detailResource.value = ''
    if (row.instance_id && can(wfPerm(41))) {
      try {
        const inst = await getWfInstance(String(row.instance_id))
        detailResource.value = String(inst.data.resource || '')
      } catch (ie) {
        instanceContextError.value = ie
      }
    }
  } catch (e) {
    detail.value = null
    detailError.value = e
    const el = toErrorLike(e)
    if (el.status === 404 || el.code.endsWith('_HIDDEN')) {
      rows.value = rows.value.filter((r) => r.id !== id)
    }
  } finally {
    detailLoading.value = false
  }
}

function openDetail(row: ExecRow) {
  detail.value = { ...row }
  detailResource.value = ''
  void loadDetailById(String(row.id), true)
}

const currentResourceSpec = computed(() => (detailResource.value ? approvalSpecOf(detailResource.value) : undefined))

// 012 保守冻结口径：本页仅对 unknown 开放核实；running 禁用并说明（后端虽接收 running，防并发写）
const canOpenVerify = computed(() => {
  if (!detail.value || !can(wfPerm(12))) return false
  return detail.value.state === 'unknown'
})

const canOpenRetry = computed(() => {
  if (!detail.value || !can(wfPerm(13))) return false
  return detail.value.state === 'failed'
})

function copyText(text: string, okMsg: string) {
  if (navigator.clipboard?.writeText) {
    void navigator.clipboard.writeText(text).then(() => ElMessage.success(okMsg), () => ElMessage.warning('浏览器剪贴板不可用，请手动选择文本复制'))
  } else {
    ElMessage.warning('当前环境不支持自动复制剪贴板，请手动选中复制')
  }
}

// ---------- 核实（012）----------
const verifyVisible = ref(false)
const verifySaving = ref(false)
const verifyError = ref<unknown>(null)
const verifyEvidenceId = ref('')
const verifyBusinessRef = ref('')
const verifyChecked = ref(false)
const verifyFreshRv = ref(1)
const verifyLocalRv = ref(1)
const verifyLocalState = ref('unknown')
const verifyNotice = ref('')
const evidenceOptions = ref<Array<{ fileId: string; label: string }>>([])
const evidenceLoading = ref(false)
const evidenceNote = ref('')

const verifyConflict = computed(() => toErrorLike(verifyError.value).code === '10_012_PROOF_CONFLICT')
const verifyConflictDescription = computed(() => {
  const msg = String((verifyError.value as { message?: string } | null)?.message || '')
  return `${msg}（执行状态仍保持 unknown，您手输的 business_ref 已保留。常见原因：凭据非 sys_file 中 status=ready 文件；原单已办但 business_ref 与规范编号 <resource>:<object_id> 不一致；原单未办却填了非空 business_ref；原单已被其他审批锁定。）`
})
const verifyCompareRows = computed<FieldDiff[]>(() => [
  { field: 'row_version（行版本）', before: `本地提交 If-Match="${verifyLocalRv.value}"`, after: `服务端最新 row_version=${verifyFreshRv.value}`, critical: true },
  { field: 'state（执行状态）', before: verifyLocalState.value, after: detail.value?.state ?? verifyLocalState.value, critical: false },
])

const evidenceIdError = computed(() => {
  if (!verifyEvidenceId.value.trim()) return ''
  return isUuid(verifyEvidenceId.value.trim()) ? '' : 'evidence_id 须为合法 UUID（关联已存在的 sys_file.id）'
})
const businessRefError = computed(() => {
  const s = verifyBusinessRef.value
  return Array.from(s).length > 120 ? 'business_ref 长度不能超过 120 字符' : ''
})
const verifySubmitDisabled = computed(() =>
  verifySaving.value ||
  !verifyChecked.value ||
  !isUuid(verifyEvidenceId.value.trim()) ||
  Boolean(businessRefError.value),
)

async function openVerify() {
  const row = detail.value
  if (!row || row.state !== 'unknown' || !can(wfPerm(12))) return
  verifyEvidenceId.value = row.evidence_id || ''
  verifyBusinessRef.value = row.business_ref || ''
  verifyChecked.value = false
  verifyError.value = null
  verifyNotice.value = ''
  verifyFreshRv.value = Number(row.row_version || 1)
  verifyLocalRv.value = verifyFreshRv.value
  verifyLocalState.value = row.state
  verifyVisible.value = true
  void loadEvidenceOptions(row.instance_id)
}

async function loadEvidenceOptions(instanceId: string) {
  evidenceOptions.value = []
  evidenceNote.value = ''
  if (!can(wfPerm(32))) {
    evidenceNote.value = '当前账号未授附件关联列表读取权限（api.10.032），无法列出原单已关联凭据下拉；请从原单已授权页面复制已存在的 sys_file.id 填入（受 B5-BLK-02 阻断，本页不提供文件上传）。'
    return
  }
  evidenceLoading.value = true
  try {
    const res = await listWfAttachments({ instance_id: instanceId }, { limit: 100 })
    evidenceOptions.value = res.items
      .map((r) => ({ fileId: String(r.file_id || ''), label: `file_id ${shortUuid(r.file_id)}（槽位 ${String(r.field_code || 'evidence')}）` }))
      .filter((x) => isUuid(x.fileId))
    if (!evidenceOptions.value.length) {
      evidenceNote.value = '该实例下暂无已关联附件记录（wf_attachment 为空）。evidence_id 受外键约束必须指向真实存在的 sys_file.id；受 B5-BLK-02 附件上传基座阻断，如无现成凭据文件请联系流程主管/管理员提供已就绪文件 ID。'
    } else {
      evidenceNote.value = `已从原单附件关联（032）加载 ${evidenceOptions.value.length} 个已有 file_id 供选择（只读元数据，未上传/下载文件）。`
    }
  } catch (e) {
    evidenceNote.value = `加载原单附件关联失败（${toErrorLike(e).code}）：请手动填入已存在的 sys_file.id（UUID）。`
  } finally {
    evidenceLoading.value = false
  }
}

async function refreshVerifyLatest(silent = false) {
  const id = String(detail.value?.id || '')
  if (!id) return
  try {
    const res = await getWfExecution(id)
    const fresh = res.data as ExecRow
    detail.value = fresh
    rows.value = rows.value.map((r) => (r.id === fresh.id ? { ...r, ...fresh } : r))
    verifyFreshRv.value = Number(fresh.row_version || verifyFreshRv.value)
    if (!silent) {
      verifyNotice.value = `已重新读取服务端最新详情（049）：row_version=${verifyFreshRv.value}，state=${fresh.state}。请核对后由您手动再次点击「确认核实」，系统未自动重提。`
      if (fresh.state !== 'unknown') {
        verifyVisible.value = false
        pageNotice.value = { type: 'info', text: `该执行项已被其他复核人核实完毕或状态已变化（当前 ${fresh.state}），核实面板已关闭。` }
      }
    }
  } catch (e) {
    verifyError.value = e
  }
}

async function submitVerify() {
  if (verifySaving.value || verifySubmitDisabled.value) return
  const row = detail.value
  if (!row) return
  verifySaving.value = true
  verifyError.value = null
  verifyNotice.value = ''
  verifyLocalRv.value = verifyFreshRv.value
  verifyLocalState.value = row.state
  try {
    const res = await verifyWfExecution(row.id, verifyEvidenceId.value.trim(), verifyBusinessRef.value.trim() || null, verifyFreshRv.value)
    const nextState = String(res.data.state || '')
    verifyVisible.value = false
    // 012 响应仅含 id/state/row_version/action_code；留空由服务端回填 business_ref 时须重读 049 详情取库内权威值展示
    await loadDetailById(row.id, false)
    const resolvedRef = String((res.data as Record<string, unknown>).business_ref || detail.value?.business_ref || verifyBusinessRef.value.trim() || '—')
    pageNotice.value = {
      type: nextState === 'success' ? 'success' : 'warning',
      text: nextState === 'success'
        ? `核实完成（SM1014-1-A04 unknown → success，核实器确认原单已由本审批办理）。服务端确认的业务凭据 business_ref：${resolvedRef}`
        : nextState === 'failed'
          ? '核实完成：核实器确认原单尚未办理且未提供已办 business_ref，服务端已将状态落为 failed（SM1014-1-A06，未伪造已办回执）。后续可由原模块经办人评估重试。'
          : `核实返回状态：${nextState}（动作码 ${String(res.data.action_code || '')}）`,
    }
  } catch (e) {
    verifyError.value = e
    const code = toErrorLike(e).code
    if (code === '10_012_STATE') {
      // 并发核实：重读 049 最新状态；若已非 unknown 则关闭面板提示
      await refreshVerifyLatest(true)
      if (detail.value && detail.value.state !== 'unknown') {
        verifyVisible.value = false
        pageNotice.value = { type: 'info', text: `该执行项已被其他复核人核实完毕（最新状态 ${detail.value.state}），核实面板已关闭。` }
      }
    }
  } finally {
    verifySaving.value = false
  }
}

// ---------- 重试（013）----------
const retryVisible = ref(false)
const retrySaving = ref(false)
const retryError = ref<unknown>(null)
const retryReason = ref('')
const retryFreshRv = ref(1)
const retryCompareRows = ref<FieldDiff[]>([])

const retryReasonError = computed(() => validateReasonText(retryReason.value, '重试原因', 300))
const retryResultUnknown = computed(() => toErrorLike(retryError.value).code === '10_013_RESULT_UNKNOWN')
const retrySourceStale = computed(() => toErrorLike(retryError.value).code === '10_013_SOURCE_STALE')

function openRetry() {
  const row = detail.value
  if (!row || row.state !== 'failed' || !can(wfPerm(13))) return
  retryReason.value = ''
  retryError.value = null
  retryFreshRv.value = Number(row.row_version || 1)
  retryCompareRows.value = []
  retryVisible.value = true
}

async function refreshRetryLatest() {
  const id = String(detail.value?.id || '')
  if (!id) return
  try {
    const res = await getWfExecution(id)
    const fresh = res.data as ExecRow
    retryCompareRows.value = [
      { field: 'row_version', before: `本地提交版本 ${retryFreshRv.value}`, after: `服务端最新 ${fresh.row_version}`, critical: true },
      { field: 'state', before: 'failed（提交时状态）', after: String(fresh.state), critical: false },
    ]
    detail.value = fresh
    retryFreshRv.value = Number(fresh.row_version || retryFreshRv.value)
    if (fresh.state !== 'failed') {
      retryVisible.value = false
      pageNotice.value = { type: 'warning', text: `重试前重读发现执行项状态已变为 ${fresh.state}，已关闭重试弹窗，不会自动重放。` }
    }
  } catch (e) {
    retryError.value = e
  }
}

async function submitRetry() {
  if (retrySaving.value) return
  const rErr = retryReasonError.value
  if (rErr) {
    retryError.value = Object.assign(new Error(rErr), { code: 'INVALID_FIELD', status: 422, issues: [{ field: 'reason', message: rErr }] })
    return
  }
  const row = detail.value
  if (!row) return
  retrySaving.value = true
  retryError.value = null
  try {
    const res = await retryWfExecution(row.id, retryReason.value.trim(), retryFreshRv.value)
    const returnedState = String(res.data.state || '')
    const returnedRv = Number(res.data.row_version || retryFreshRv.value)
    retryVisible.value = false
    retryReason.value = ''
    pageNotice.value = {
      type: returnedState === 'success' ? 'success' : 'warning',
      text: `重试请求已执行（服务端同步调用执行器后返回最新状态 state=${returnedState}、row_version=${returnedRv}，本页已自动重读 049 核对完整详情）。`,
    }
    await loadDetailById(row.id, false)
  } catch (e) {
    const code = toErrorLike(e).code
    retryError.value = e
    if (code === '10_013_SOURCE_STALE' || code === '10_013_RESULT_UNKNOWN') {
      // unknown：弹窗内切换为引导卡（不关闭，便于点「去核实」）；source_stale：关闭弹窗展示页内横幅
      if (code === '10_013_SOURCE_STALE') {
        retryVisible.value = false
        pageNotice.value = {
          type: 'error',
          text: '原业务单据自审批后已发生变更或状态失效（409 10_013_SOURCE_STALE），不能按原批准参数重试。请在原业务模块核对原单或重新发起审批（系统不提供「忽略版本强制重试」开关）。',
        }
        await loadDetailById(row.id, false)
      }
    }
  } finally {
    retrySaving.value = false
  }
}

function goVerifyFromRetry() {
  retryVisible.value = false
  if (can(wfPerm(12))) {
    void refreshDetailThenVerify()
  } else {
    pageNotice.value = { type: 'warning', text: '当前账号无核实权限（api.10.012），请使用「复制执行标识通知复核人」按钮将执行项编号与 operation_key 发给复核人处理。' }
  }
}

async function refreshDetailThenVerify() {
  const id = String(detail.value?.id || '')
  if (!id) return
  await loadDetailById(id, false)
  openVerify()
}

const notifyCopied = ref(false)
function notifyReviewer() {
  const r = detail.value
  const payload = `【审批执行结果待核实通知】执行项ID=${r?.id}；operation_key=${r?.operation_key}；当前状态=${r?.state}；请在「批准后执行核实（UI-10-08）」由复核人核实。`
  copyText(payload, '已复制执行项核实通知文本，可发送给复核人')
  notifyCopied.value = true
}

const pageNotice = ref<{ type: 'success' | 'warning' | 'error' | 'info'; text: string } | null>(null)

// 顶栏按 ID 直达详情（供深链与无列表权限角色使用）
const directExecId = ref('')
function openDirectId() {
  if (!isUuid(directExecId.value.trim())) {
    ElMessage.warning('请输入合法的执行项 UUID')
    return
  }
  void loadDetailById(directExecId.value.trim(), true)
}

onMounted(() => {
  void loadList(true)
  const qid = typeof route.query.execution_id === 'string' ? route.query.execution_id : typeof route.query.id === 'string' ? route.query.id : ''
  if (isUuid(qid)) {
    directExecId.value = qid
    void loadDetailById(qid, true)
  }
})
</script>

<template>
  <div class="page" data-ui-code="UI-10-08" data-test="ui-10-08">
    <div class="page-header">
      <div>
        <h2>批准后执行核实 <el-tag size="small" effect="plain" type="info">UI-10-08</el-tag></h2>
        <p class="muted">执行台账 035 · 详情 049 · 结果核实 012（api.10.012 复核人） · 失败重试 013（api.10.013 经办人） · 状态机 SM1014-1（5 态 7 边）</p>
      </div>
      <div class="btn-group">
        <el-button size="small" @click="loadList(false)" data-test="btn-refresh-exec-list">刷新当前页</el-button>
      </div>
    </div>

    <el-alert type="info" :closable="false" class="mb12" show-icon
      title="批准 ≠ 业务已生效：审批通过后生成 wf_execution（pending → running），执行结果以业务系统最终凭据为准"
      description="结果未知（unknown）时严禁盲目重试（防重复扣款/重复入账），须由具 api.10.012 的复核人核实；仅明确失败（failed）可由具 api.10.013 的原模块经办人重试。受 B5-BLK-02 附件基座阻断，本页不提供凭据文件上传与下载，仅引用已有 sys_file.id。" />

    <el-alert v-if="pageNotice" :type="pageNotice.type" :closable="true" class="mb12" data-test="exec-page-notice" @close="pageNotice = null">
      <template #title><span class="notice-text">{{ pageNotice.text }}</span></template>
    </el-alert>

    <!-- 筛选栏 -->
    <el-card shadow="never" class="mb12">
      <div class="state-tabs mb8" data-test="exec-state-tabs">
        <el-radio-group v-model="filters.state" size="small" @change="onStateTabChange">
          <el-radio-button value="">全部</el-radio-button>
          <el-radio-button value="pending">待执行 pending</el-radio-button>
          <el-radio-button value="running">执行中 running</el-radio-button>
          <el-radio-button value="success">成功 success</el-radio-button>
          <el-radio-button value="failed">失败 failed</el-radio-button>
          <el-radio-button value="unknown">结果待核实 unknown</el-radio-button>
        </el-radio-group>
      </div>
      <div class="filter-bar">
        <el-input v-model="filters.instance_id" size="small" placeholder="按实例 instance_id 筛选（UUID，服务端筛选）" clearable style="width: 300px" @keyup.enter="loadList(true)" data-test="exec-filter-instance" />
        <el-select v-model="limit" size="small" style="width: 110px" @change="loadList(true)">
          <el-option v-for="n in [10, 20, 50, 100]" :key="n" :label="`每页 ${n}`" :value="n" />
        </el-select>
        <el-button size="small" type="primary" @click="loadList(true)" data-test="btn-exec-search">查询</el-button>
        <el-button size="small" :disabled="!filterActive" @click="resetFilters">重置筛选</el-button>
      </div>
      <p class="muted small mb0">说明：后端 035 筛选白名单为 <code>instance_id / state / cursor / limit</code>（不含 <code>evidence_id</code>，传了会报 <code>10_035_FILTER</code>；状态闭集 5 态无 <code>cancelled</code>）。列表直接展示后端返回字段，<strong>不逐行调用 049（无 N+1）</strong>。</p>
    </el-card>

    <div class="exec-main">
      <el-card shadow="never" class="exec-list-card">
        <WfErrorAlert
          v-if="listError"
          :error="listError"
          @close="listError = null"
          @refresh="loadList(false)"
          @retry="loadList(false)"
          @reset-cursor="loadList(true)"
          @reset-filter="resetFilters"
        />

        <div v-loading="loading">
          <el-table v-if="can('api.10.035')" :data="rows" size="small" border row-key="id" :empty-text="listEmptyText" data-test="exec-table">
            <el-table-column label="执行项 / 状态" min-width="160">
              <template #default="{ row }">
                <div><WfTag :label="metaOf(WF_EXECUTION_STATE_META, row.state).label" :type="metaOf(WF_EXECUTION_STATE_META, row.state).type" :code="String(row.state)" /></div>
                <div class="small mono muted mt4">id <code>{{ shortUuid(row.id) }}</code></div>
              </template>
            </el-table-column>
            <el-table-column label="实例 / 幂等执行键" min-width="185">
              <template #default="{ row }">
                <div class="small">实例 <code>{{ shortUuid(row.instance_id) }}</code></div>
                <div class="small mono muted" :title="String(row.operation_key || '')">key …{{ String(row.operation_key || '').slice(-8) || '—' }}</div>
              </template>
            </el-table-column>
            <el-table-column prop="attempts" label="尝试次数" width="80" />
            <el-table-column label="业务编号 business_ref" min-width="130">
              <template #default="{ row }">{{ row.business_ref || '—' }}</template>
            </el-table-column>
            <el-table-column label="凭据" width="95">
              <template #default="{ row }">
                <el-tag size="small" :type="row.evidence_id ? 'primary' : 'info'" effect="plain">{{ row.evidence_id ? '已附凭据' : '未附凭据' }}</el-tag>
              </template>
            </el-table-column>
            <el-table-column label="更新时间" min-width="150">
              <template #default="{ row }"><span class="small">{{ formatDateTime(row.updated_at) }}</span></template>
            </el-table-column>
            <el-table-column label="操作" width="150" fixed="right">
              <template #default="{ row }">
                <div class="btn-group">
                  <el-button size="small" text type="primary" :disabled="!can('api.10.049')" @click="openDetail(row)" data-test="btn-exec-detail">详情 049</el-button>
                  <el-button v-if="can('api.10.012') && row.state === 'unknown'" size="small" text type="warning" @click="detail = row; openVerify()">核实</el-button>
                  <el-button v-if="can('api.10.013') && row.state === 'failed'" size="small" text type="danger" @click="detail = row; openRetry()">重试</el-button>
                </div>
              </template>
            </el-table-column>
          </el-table>
          <el-alert v-else type="warning" :closable="false" title="当前账号未授执行项列表权限 api.10.035" description="如已知执行项 ID 且有详情权限（api.10.049），可在右侧详情面板直接按 ID 读取；服务端逐对象鉴权。" />

          <div class="pager-bar mt8">
            <el-button size="small" :disabled="!cursorNavCanPrev(nav) || loading" @click="pagePrev">上一页</el-button>
            <el-button size="small" :disabled="!hasMore || !nextCursor || loading" @click="pageNext" data-test="exec-page-next">下一页</el-button>
            <span v-if="filterActive" class="small muted">筛选仅传白名单参数并重置游标</span>
          </div>
        </div>
      </el-card>

      <!-- 右侧详情面板（内联显示，同时支持抽屉） -->
      <el-card shadow="never" class="exec-side-card" data-test="exec-detail-panel">
        <template #header>
          <div class="card-head">
            <span>执行详情（{{ can('api.10.049') ? 'API-10-049' : '需 api.10.049' }}）</span>
            <el-button v-if="detail" size="small" text type="primary" :loading="detailLoading" @click="loadDetailById(String(detail.id), false)" data-test="btn-refresh-exec-detail">重读详情 049</el-button>
          </div>
        </template>

        <div class="direct-bar mb8">
          <el-input v-model="directExecId" size="small" placeholder="按执行项 ID 直接查询详情（UUID）" clearable @keyup.enter="openDirectId" />
          <el-button size="small" :disabled="!can('api.10.049')" @click="openDirectId">读取 049</el-button>
        </div>

        <WfErrorAlert v-if="detailError" :error="detailError" @close="detailError = null" @refresh="detail && loadDetailById(String(detail.id), false)" />
        <el-empty v-if="!detail && !detailError" description="点击左侧执行行查看详情（049），不会自动批量请求详情" :image-size="72" />

        <div v-if="detail" v-loading="detailLoading">
          <div class="mb8">
            <WfTag :label="metaOf(WF_EXECUTION_STATE_META, detail.state).label" :type="metaOf(WF_EXECUTION_STATE_META, detail.state).type" :code="String(detail.state)" />
            <span class="small muted ml8">row_version={{ detail.row_version }}（If-Match: "{{ detail.row_version }}"）</span>
          </div>

          <el-descriptions :column="1" border size="small">
            <el-descriptions-item label="执行项 ID"><code class="small">{{ detail.id }}</code></el-descriptions-item>
            <el-descriptions-item label="实例 ID"><code class="small">{{ detail.instance_id }}</code></el-descriptions-item>
            <el-descriptions-item label="幂等执行键 operation_key">
              <div class="btn-group">
                <code class="small wrap">{{ detail.operation_key || '—' }}</code>
                <el-button v-if="detail.operation_key" size="small" text type="primary" @click="copyText(String(detail.operation_key), '已复制 operation_key')">复制</el-button>
              </div>
            </el-descriptions-item>
            <el-descriptions-item label="尝试次数 attempts">{{ detail.attempts ?? 0 }}</el-descriptions-item>
            <el-descriptions-item label="实际业务编号 business_ref">{{ detail.business_ref || '—（未产生）' }}</el-descriptions-item>
            <el-descriptions-item label="凭据 evidence_id">
              <code class="small wrap">{{ detail.evidence_id || '—' }}</code>
              <div class="mt4">
                <el-tooltip content="受 B5-BLK-02 / TBD-100 文件受控下载阻断，凭据下载入口暂停开放" placement="top">
                  <span><el-button size="small" disabled>下载凭据（B5-BLK-02 未开放）</el-button></span>
                </el-tooltip>
              </div>
            </el-descriptions-item>
            <el-descriptions-item label="完成时间 completed_at">{{ detail.completed_at ? formatDateTime(detail.completed_at) : '—（未完成）' }}</el-descriptions-item>
            <el-descriptions-item label="失败原因 last_error（脱敏）">
              <span v-if="detail.last_error" class="wrap">{{ detail.last_error }}</span>
              <span v-else class="muted small">未返回错误信息或已按字段权限脱敏（非宽权限服务端强制 last_error=null）；请查看原单业务处理记录或联系管理员核实。</span>
            </el-descriptions-item>
            <el-descriptions-item v-if="detailResource" label="原单资源 resource">
              {{ detailResource }} <span v-if="currentResourceSpec">（{{ currentResourceSpec.hasVerifier ? '已声明 verifier_spec 核实器' : '未声明 verifier_spec，核实将被服务端 422 10_012_GUARD 拒绝' }}）</span>
            </el-descriptions-item>
          </el-descriptions>
          <div v-if="instanceContextError" class="small muted mt4">未能加载所属实例 resource（可能无 api.10.041 权限）；核实器白名单由服务端 012 独立判定。</div>

          <!-- 成功闭环卡片 -->
          <el-alert v-if="detail.state === 'success'" type="success" :closable="false" show-icon class="mt12" data-test="exec-success-closed-card"
            :title="`该执行项已凭业务结果确认成功，无需重试（业务编号：${detail.business_ref || '—'}）`"
            :description="`完成时间：${detail.completed_at ? formatDateTime(detail.completed_at) : '—'} · 尝试次数：${detail.attempts ?? 0} · 凭据：${detail.evidence_id ? '已附凭据' : '未附凭据'}`" />

          <!-- 操作按钮区 -->
          <div class="mt12 action-zone">
            <template v-if="detail.state === 'unknown'">
              <el-button v-if="can('api.10.012')" type="warning" :disabled="!canOpenVerify" data-test="btn-open-verify" @click="openVerify">核实执行结果（012）</el-button>
              <el-tooltip v-if="can('api.10.013')" content="结果未确认前禁止重试（防止重复扣款/重复入账），请由复核人点击『核实』确认业务结果" placement="top">
                <span>
                  <el-button type="danger" plain disabled data-test="btn-retry-disabled-unknown">重试（unknown 禁用）</el-button>
                </span>
              </el-tooltip>
              <p class="small muted">提示：{{ can('api.10.013') ? 'unknown 状态重试按钮已禁用；服务端亦会拦截 422 10_013_RESULT_UNKNOWN。' : '如重试结果未知，请联系具 api.10.013 经办资格同事（unknown 一律禁重试）。' }}</p>
            </template>
            <template v-else-if="detail.state === 'failed'">
              <el-button v-if="can('api.10.013')" type="danger" :disabled="!canOpenRetry" data-test="btn-open-retry" @click="openRetry">失败重试（013）</el-button>
              <el-button v-if="can('api.10.012')" size="small" disabled title="012 核实仅对 unknown 状态开放，failed 不可直接核实（如需重新执行请走 013 重试）">failed 不可直接核实</el-button>
            </template>
            <template v-else-if="detail.state === 'running'">
              <el-button v-if="can('api.10.012')" disabled title="按 TBD-93 保守冻结口径本页仅处理 unknown，running 等待执行器超时转 unknown 后再核实">执行中暂不可人工核实（012 保守口径）</el-button>
              <span class="small muted ml8">执行器运行中；若超时结果不明将由服务端转 unknown（SM1014-1-A07）。</span>
            </template>
            <template v-else-if="detail.state === 'pending'">
              <span class="small muted">待执行器领取（SM1014-1-A01 pending → running），无需人工操作。</span>
            </template>
          </div>
        </div>
      </el-card>
    </div>

    <WfSmPanel :sm-ids="['SM1014-1']" :current-state="detail ? detail.state : undefined" />

    <!-- 核实弹窗（012，无 reason 字段） -->
    <el-dialog v-model="verifyVisible" title="人工核实执行结果（API-10-012 · api.10.012 · 驱动 SM1014-1-A04 / A06）" width="680px" :close-on-click-modal="!verifySaving" data-test="verify-dialog">
      <div v-if="detail">
        <el-descriptions :column="2" border size="small" class="mb12">
          <el-descriptions-item label="执行项 ID" :span="2"><code class="small">{{ detail.id }}</code></el-descriptions-item>
          <el-descriptions-item label="If-Match 版本">{{ verifyFreshRv }}</el-descriptions-item>
          <el-descriptions-item label="当前状态">{{ detail.state }}</el-descriptions-item>
          <el-descriptions-item label="已有业务编号" :span="2">{{ detail.business_ref || '—' }}</el-descriptions-item>
        </el-descriptions>

        <!-- 10_012_PROOF_CONFLICT：弹窗内红条，保留手输 business_ref 不关闭弹窗 -->
        <el-alert v-if="verifyConflict" type="error" :closable="false" show-icon class="mb12" title="凭据或业务真实结果冲突，状态保持 unknown 未变更（409）" data-test="verify-conflict-banner"
          :description="verifyConflictDescription" />

        <WfErrorAlert
          v-else-if="verifyError"
          :error="verifyError"
          :compare-rows="verifyCompareRows"
          compare-source-note="服务端最新值来自 049 详情重读"
          @close="verifyError = null"
          @refresh="refreshVerifyLatest(false)"
          @retry="submitVerify"
        />

        <el-alert v-if="verifyNotice" type="info" :closable="false" class="mb12" :title="verifyNotice" data-test="verify-refresh-notice" />

        <el-alert v-if="currentResourceSpec && !currentResourceSpec.hasVerifier" type="warning" :closable="false" class="mb12"
          :title="`该资源 ${currentResourceSpec.resource} 未声明 verifier_spec`"
          description="服务端 012 将拒绝人工核实并返回 422 10_012_GUARD（防「只写凭据不办业务」假闭环）。" />

        <el-alert type="info" :closable="false" class="mb12"
          title="后端 012 核实器真实判定规则（fa77e36 起，不再凭非空 business_ref 放行）："
          description="① 仅限执行项 state=unknown 且所属审批实例 state=approved（其余一律 422 10_012_STATE）。② evidence_id 必须是 sys_file 中 status=ready 的真实文件（不存在/非 ready 返回 409，不再报 500）。③ 服务端调用 verifier_spec 核实器读取原单真实结果：原单已由本审批办理时，business_ref 若填写须与规范编号（格式 <resource>:<object_id>，如 ct_version:<原单UUID>）完全一致（否则 409），留空则由服务端自动回填规范编号并置 success（A04）；原单尚未办理时必须不填 business_ref（填写则 409），此时落 failed（A06）。未配置核实器的资源拒绝核实（422 10_012_GUARD）。012 正式 Body 仅有 evidence_id* 与 business_ref（≤120），不含 reason。" />

        <el-form label-position="top" @submit.prevent>
          <el-form-item label="业务结果凭据文件 evidence_id（必填 UUID，外键关联 sys_file.id；不支持随意编造 UUID）" required :error="evidenceIdError">
            <el-select v-if="evidenceOptions.length" v-model="verifyEvidenceId" filterable allow-create default-first-option placeholder="选择原单已有附件 file_id 或输入已存在 sys_file UUID" style="width: 100%" data-test="verify-evidence-select">
              <el-option v-for="opt in evidenceOptions" :key="opt.fileId" :label="opt.label" :value="opt.fileId" />
            </el-select>
            <el-input v-else v-model="verifyEvidenceId" placeholder="填写已存在的 sys_file.id（UUID）" :loading="evidenceLoading" data-test="verify-evidence-input" />
          </el-form-item>
          <p v-if="evidenceNote" class="muted small mb12">{{ evidenceNote }}</p>

          <el-form-item label="业务凭据编号 business_ref（选填 ≤120；须与核实器查到的真实结果匹配，不确定可留空由服务端回填）" :error="businessRefError">
            <el-input v-model="verifyBusinessRef" maxlength="120" show-word-limit placeholder="规范格式 <resource>:<object_id>（如 ct_version:<UUID>）；原单未办时必须留空" data-test="verify-business-ref" />
          </el-form-item>
          <el-checkbox v-model="verifyChecked" data-test="verify-confirm-check">本人已完成线下/业务系统核实，确认所附凭据对应本执行项与原单（伪造或张冠李戴将被拒绝并记入审计）</el-checkbox>
        </el-form>
      </div>
      <template #footer>
        <el-button :disabled="verifySaving" @click="verifyVisible = false">取消</el-button>
        <el-button type="warning" :loading="verifySaving" :disabled="verifySubmitDisabled" data-test="btn-submit-verify" @click="submitVerify">确认核实（012）</el-button>
      </template>
    </el-dialog>

    <!-- 重试弹窗（013） -->
    <el-dialog v-model="retryVisible" title="执行失败重试（API-10-013 · api.10.013 · SM1014-1-A02 failed → running → 执行器）" width="620px" :close-on-click-modal="!retrySaving" data-test="retry-dialog">
      <div v-if="detail">
        <!-- 10_013_RESULT_UNKNOWN：弹窗内容切换为引导卡 -->
        <template v-if="retryResultUnknown">
          <el-alert type="warning" :closable="false" show-icon class="mb12" title="执行结果尚未确认，盲目重试可能造成重复记账" data-test="retry-unknown-guide"
            description="服务端返回 422 10_013_RESULT_UNKNOWN。请切换由具 api.10.012 权限的复核人核实业务结果。" />
          <div class="btn-group mb12">
            <el-button type="warning" data-test="btn-go-verify-from-retry" @click="goVerifyFromRetry">{{ can('api.10.012') ? '去核实（打开 012 面板）' : '无 012 权限 · 查看通知方式' }}</el-button>
            <el-button @click="notifyReviewer" data-test="btn-notify-reviewer">{{ notifyCopied ? '已复制通知文本' : '复制执行标识通知复核人' }}</el-button>
          </div>
        </template>

        <WfErrorAlert
          v-if="retryError && !retryResultUnknown && !retrySourceStale"
          :error="retryError"
          :compare-rows="retryCompareRows.length ? retryCompareRows : null"
          @close="retryError = null"
          @refresh="refreshRetryLatest"
          @retry="submitRetry"
        />

        <el-form label-position="top" @submit.prevent>
          <el-form-item label="重试原因 reason（1～300 字符，必填非空，不预填默认理由）" required :error="retryReason && retryReasonError ? retryReasonError : ''">
            <el-input v-model="retryReason" type="textarea" :rows="3" maxlength="300" show-word-limit placeholder="如：对端网关临时维护已恢复，申请重发（绝不改变原 operation_key）" data-test="retry-reason-input" />
          </el-form-item>
        </el-form>
        <p class="muted small">前置校验由服务端完成：①实例仍 approved；②执行项为 failed（unknown 返回 422 10_013_RESULT_UNKNOWN）；③原单 row_version 未变（变化返回 409 10_013_SOURCE_STALE）。重试沿用原 operation_key 保证对端幂等；本后端在当前请求内同步执行并返回终态 state。</p>
      </div>
      <template #footer>
        <el-button :disabled="retrySaving" @click="retryVisible = false">取消</el-button>
        <el-button v-if="retryResultUnknown" type="primary" plain @click="goVerifyFromRetry">转核实处理</el-button>
        <el-button type="danger" :loading="retrySaving" :disabled="retrySaving || Boolean(retryReasonError)" data-test="btn-submit-retry" @click="submitRetry">确认重试（013）</el-button>
      </template>
    </el-dialog>

    <!-- 详情抽屉（供外部深链/展开查看完整 JSON） -->
    <el-drawer v-model="detailVisible" title="执行项完整详情抽屉（API-10-049）" size="46%">
      <WfErrorAlert v-if="detailError" :error="detailError" @close="detailError = null" />
      <div v-loading="detailLoading">
        <pre v-if="detail" class="json-pre">{{ JSON.stringify(detail, null, 2) }}</pre>
        <p v-if="detail" class="muted small">纯文本转义展示，不执行 HTML/脚本。字段原值：{{ objLabel(detail.state) }}</p>
      </div>
    </el-drawer>
  </div>
</template>

<style scoped>
.page { padding: 4px 2px 24px; }
.page-header { display: flex; justify-content: space-between; align-items: flex-start; gap: 12px; flex-wrap: wrap; margin-bottom: 14px; }
.page-header h2 { margin: 0 0 6px; display: flex; align-items: center; gap: 8px; }
.muted { color: var(--el-text-color-secondary); }
.small { font-size: 12px; }
.mono, code { font-family: ui-monospace, SFMono-Regular, monospace; font-size: 12px; }
.wrap { word-break: break-all; white-space: normal; }
.mb12 { margin-bottom: 12px; }
.mb8 { margin-bottom: 8px; }
.mb0 { margin-bottom: 0; }
.mt12 { margin-top: 12px; }
.mt8 { margin-top: 8px; }
.mt4 { margin-top: 4px; }
.ml8 { margin-left: 8px; }
.btn-group { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
.btn-group .el-button + .el-button { margin-left: 0; }
.pager-bar { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
.card-head { display: flex; justify-content: space-between; align-items: center; }
.filter-bar, .direct-bar { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
.direct-bar .el-input { flex: 1; min-width: 180px; }
.exec-main { display: grid; grid-template-columns: minmax(640px, 1.5fr) minmax(400px, 1fr); gap: 12px; align-items: start; }
@media (max-width: 1280px) { .exec-main { grid-template-columns: 1fr; } }
.json-pre { font-size: 12px; max-height: 480px; overflow: auto; background: var(--el-fill-color-light); padding: 10px; border-radius: 4px; }
.notice-text { white-space: pre-wrap; word-break: break-word; }
.action-zone { border-top: 1px dashed var(--el-border-color); padding-top: 12px; }
</style>
