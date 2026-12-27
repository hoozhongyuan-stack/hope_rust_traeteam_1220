<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import {
  getWfInstance,
  getWfStep,
  listMyWfApplications,
  listWfExecutions,
  listWfInstances,
  listWfSteps,
  resumeWfInstance,
  supplementWfApproval,
  terminateWfInstance,
  withdrawWfApproval,
} from '@/lib/apiWorkflow'
import {
  WF_EXECUTION_STATE_META,
  WF_INSTANCE_STATE_META,
  WF_STEP_STATE_META,
  metaOf,
  wfPerm,
} from '@/lib/workflowCatalog'
import {
  criticalFieldsForResource,
  cursorNavCanPrev,
  cursorNavInit,
  cursorNavNext,
  cursorNavPrev,
  cursorNavReset,
  describeWfError,
  diffSupplementAgainstSnapshot,
  formatDateTime,
  isStaleVersionError,
  isUuid,
  objLabel,
  parseJsonRecord,
  restoreCriticalFields,
  shortUuid,
  toErrorLike,
  topFieldPaths,
  transitionsFrom,
  validateReasonText,
  writeRelaunchDraft,
  WfLocalValidationError,
  type CursorNav,
} from '@/lib/workflowRules'
import WfErrorAlert from '@/components/workflow/WfErrorAlert.vue'
import WfTag from '@/components/workflow/WfTag.vue'
import WfSmPanel from '@/components/workflow/WfSmPanel.vue'

const router = useRouter()
const session = useSessionStore()
const can = (code: string) => session.can(code)

const viewTab = ref<'mine' | 'manage'>(can(wfPerm(52)) ? 'mine' : 'manage')

// ---------- 列表筛选：严格区分服务端白名单与客户端筛选 ----------
const stateFilter = ref('')
const limitFilter = ref(20)
const clientKw = reactive({ number: '', business: '', applicant: '', dateRange: [] as string[] })

const listLoading = ref(false)
const listError = ref<unknown>(null)
const items = ref<Array<Record<string, unknown>>>([])
const hasMore = ref(false)
const cursor = ref<string | null>(null)
const nav = ref<CursorNav>(cursorNavInit())

const manageFilters = reactive({ resource: '', object_id: '', applicant_id: '', action: '' })

async function loadList(reset = false) {
  if (reset) {
    nav.value = cursorNavReset()
    cursor.value = null
  }
  listLoading.value = true
  listError.value = null
  try {
    if (viewTab.value === 'mine') {
      if (!can(wfPerm(52))) {
        items.value = []
        return
      }
      const res = await listMyWfApplications({ state: stateFilter.value || undefined }, { limit: limitFilter.value, cursor: cursor.value })
      items.value = res.items
      hasMore.value = res.hasMore
      cursor.value = res.nextCursor
    } else {
      if (!can(wfPerm(27))) {
        items.value = []
        return
      }
      const f: Record<string, unknown> = {}
      if (stateFilter.value) f.state = stateFilter.value
      if (manageFilters.resource.trim()) f.resource = manageFilters.resource.trim()
      if (manageFilters.object_id.trim()) f.object_id = manageFilters.object_id.trim()
      if (manageFilters.applicant_id.trim()) f.applicant_id = manageFilters.applicant_id.trim()
      if (manageFilters.action.trim()) f.action = manageFilters.action.trim()
      const res = await listWfInstances(f, { limit: limitFilter.value, cursor: cursor.value })
      items.value = res.items
      hasMore.value = res.hasMore
      cursor.value = res.nextCursor
    }
  } catch (e) {
    listError.value = e
  } finally {
    listLoading.value = false
  }
}

const filteredItems = computed(() => {
  const kwN = clientKw.number.trim().toLowerCase()
  const kwB = clientKw.business.trim().toLowerCase()
  const kwA = clientKw.applicant.trim().toLowerCase()
  const [d1, d2] = clientKw.dateRange && clientKw.dateRange.length === 2 ? clientKw.dateRange : []
  return items.value.filter((r) => {
    if (kwN && !String(r.number || '').toLowerCase().includes(kwN)) return false
    if (kwB && !(`${r.resource || ''} ${r.action || ''} ${r.object_id || ''}`.toLowerCase().includes(kwB))) return false
    if (kwA && !String(r.applicant_id || session.me?.account_id || '').toLowerCase().includes(kwA)) return false
    if (d1 && r.submitted_at && String(r.submitted_at) < d1) return false
    if (d2 && r.submitted_at && String(r.submitted_at) > d2) return false
    return true
  })
})

function pageNext() {
  if (!hasMore.value || !cursor.value) return
  nav.value = cursorNavNext(nav.value, cursor.value)
  cursor.value = nav.value.current
  void loadList(false)
}
function pagePrev() {
  nav.value = cursorNavPrev(nav.value)
  cursor.value = nav.value.current
  void loadList(false)
}

function resetAllFilters() {
  stateFilter.value = ''
  manageFilters.resource = ''
  manageFilters.object_id = ''
  manageFilters.applicant_id = ''
  manageFilters.action = ''
  clientKw.number = ''
  clientKw.business = ''
  clientKw.applicant = ''
  clientKw.dateRange = []
  void loadList(true)
}

// ---------- 详情（041）、轮次（028/042）、执行项（035） ----------
const selectedId = ref('')
const openPanels = ref<string[]>(['snap'])
const detail = ref<Record<string, unknown> | null>(null)
const detailLoading = ref(false)
const detailError = ref<unknown>(null)
const steps = ref<Array<Record<string, unknown>>>([])
const execs = ref<Array<Record<string, unknown>>>([])
const subLoading = ref(false)
const subError = ref<unknown>(null)

async function selectInstance(row: Record<string, unknown>) {
  selectedId.value = String(row.id || '')
  await refreshDetail(true)
}

async function refreshDetail(fullReload = false) {
  if (!selectedId.value) return
  detailLoading.value = true
  detailError.value = null
  subError.value = null
  if (subLoading.value) { /* 允许并发读取最新结果 */ }
  try {
    if (can(wfPerm(41))) {
      const res = await getWfInstance(selectedId.value)
      detail.value = res.data
    } else {
      detail.value = items.value.find((x) => String(x.id) === selectedId.value) || detail.value
    }
  } catch (e) {
    detailError.value = e
    detailLoading.value = false
    return
  }
  detailLoading.value = false
  if (fullReload) {
    subLoading.value = true
    try {
      const tasks: Promise<void>[] = []
      if (can(wfPerm(28))) {
        tasks.push(listWfSteps({ instance_id: selectedId.value }, { limit: 100 }).then((r) => { steps.value = r.items }, (e) => { subError.value = e }))
      } else {
        steps.value = []
      }
      if (can(wfPerm(35))) {
        tasks.push(listWfExecutions({ instance_id: selectedId.value }, { limit: 50 }).then((r) => { execs.value = r.items }, (e) => { subError.value = e }))
      } else {
        execs.value = []
      }
      await Promise.all(tasks)
    } finally {
      subLoading.value = false
    }
  }
}

const currentInstanceState = computed(() => String(detail.value?.state || ''))
const currentRowVersion = computed(() => Number(detail.value?.row_version || 1))
const snapshot = computed(() => {
  const s = detail.value?.form_snapshot
  return s && typeof s === 'object' && !Array.isArray(s) ? (s as Record<string, unknown>) : {}
})
const canWithdrawState = computed(() => ['processing', 'return', 'paused'].includes(currentInstanceState.value))
const canSupplementState = computed(() => currentInstanceState.value === 'return')
const canResumeState = computed(() => currentInstanceState.value === 'paused')
const canTerminateState = computed(() => ['processing', 'return', 'paused'].includes(currentInstanceState.value))

async function afterMutationSuccess(msg: string) {
  ElMessage.success(msg)
  await Promise.all([refreshDetail(true), loadList(false)])
}

// ---------- 撤回（010） ----------
const withdrawVisible = ref(false)
const withdrawSaving = ref(false)
const withdrawError = ref<unknown>(null)
const withdrawReason = ref('')
const withdrawFreshRv = ref(1)
const withdrawCompareRows = ref<Array<{ field: string; before: unknown; after: unknown; critical: boolean }>>([])
const withdrawReasonErr = computed(() => (withdrawReason.value ? validateReasonText(withdrawReason.value, '撤回原因', 300) : null))

async function openWithdraw(row?: Record<string, unknown>) {
  if (row) await selectInstance(row)
  withdrawReason.value = ''
  withdrawError.value = null
  withdrawCompareRows.value = []
  // 打开弹窗即重读 041 以取得服务端最新 row_version
  if (can(wfPerm(41))) {
    try {
      const d = await getWfInstance(String(detail.value?.id || selectedId.value))
      detail.value = d.data
    } catch (e) {
      withdrawError.value = e
    }
  }
  withdrawFreshRv.value = Number(detail.value?.row_version || currentRowVersion)
  withdrawVisible.value = true
}

let lastWithdrawRetry: (() => Promise<void>) | null = null
async function submitWithdraw() {
  if (withdrawSaving.value) return
  const err = validateReasonText(withdrawReason.value, '撤回原因', 300)
  if (err) {
    withdrawError.value = Object.assign(new Error(err), { code: 'INVALID_FIELD', status: 422 })
    return
  }
  const id = String(detail.value?.id || selectedId.value)
  const rv = withdrawFreshRv.value
  const reason = withdrawReason.value.trim()
  lastWithdrawRetry = () => doWithdraw(id, reason, rv)
  await doWithdraw(id, reason, rv)
}
async function doWithdraw(id: string, reason: string, rv: number) {
  if (withdrawSaving.value) return
  withdrawSaving.value = true
  withdrawError.value = null
  try {
    await withdrawWfApproval(id, reason, rv)
    withdrawVisible.value = false
    await afterMutationSuccess('申请已撤回（已关闭剩余待办任务与补正时段）')
  } catch (e) {
    withdrawError.value = e
    if (isStaleVersionError(e)) {
      const srv = describeWfError(e).currentRowVersion
      withdrawCompareRows.value = [
        { field: 'If-Match 实例 row_version', before: `本地 row_version=${rv}`, after: srv !== undefined ? `服务端当前 row_version=${srv}` : '待刷新', critical: true },
        { field: '撤回原因 reason', before: reason, after: '本地原因已保留（不自动重提）', critical: false },
      ]
    } else {
      withdrawCompareRows.value = []
    }
  } finally {
    withdrawSaving.value = false
  }
}

async function refreshWithdrawLatest() {
  try {
    if (can(wfPerm(41))) {
      const d = await getWfInstance(String(detail.value?.id || selectedId.value))
      detail.value = d.data
    }
    withdrawFreshRv.value = Number(detail.value?.row_version || withdrawFreshRv.value)
    withdrawCompareRows.value = [
      { field: 'If-Match 实例 row_version', before: '原提交版本已过期', after: `已刷新为最新 row_version=${withdrawFreshRv.value}（当前状态 ${detail.value?.state || '—'}）`, critical: true },
      { field: '撤回原因 reason', before: withdrawReason.value || '—', after: '本地原因已保留', critical: false },
    ]
    withdrawError.value = null
    ElMessage.info(`已读取最新实例 row_version=${withdrawFreshRv.value}（撤回原因已保留，未自动重提），请核对后手动再次点击「确认撤回」。`)
  } catch (e) {
    withdrawError.value = e
  }
}

// ---------- 补正（011） ----------
const suppVisible = ref(false)
const suppSaving = ref(false)
const suppError = ref<unknown>(null)
const suppFormText = ref('')
const suppRestoredNotice = ref('')
let suppOriginalForm: Record<string, unknown> = {}
const suppFreshRv = ref(1)
const suppCompareRows = ref<Array<{ field: string; before: unknown; after: unknown; critical: boolean }>>([])
let suppInstanceId = ''
let suppSourceVersion = 1

async function openSupplement(row?: Record<string, unknown>) {
  if (row) await selectInstance(row)
  suppError.value = null
  suppCompareRows.value = []
  suppRestoredNotice.value = ''
  if (can(wfPerm(41))) {
    try {
      const d = await getWfInstance(String(detail.value?.id || selectedId.value))
      detail.value = d.data
    } catch (e) {
      suppError.value = e
    }
  }
  const snap = snapshot.value
  const priorForm = snap.form && typeof snap.form === 'object' && !Array.isArray(snap.form) ? { ...(snap.form as Record<string, unknown>) } : {}
  suppOriginalForm = { ...priorForm }
  suppFormText.value = JSON.stringify(Object.keys(priorForm).length > 0 ? priorForm : { supplement_note: '' }, null, 2)
  suppFreshRv.value = Number(detail.value?.row_version || currentRowVersion)
  suppInstanceId = String(detail.value?.id || selectedId.value)
  suppSourceVersion = Number(detail.value?.source_version || 1)
  suppVisible.value = true
}

const suppParsed = computed(() => {
  try {
    return { ok: true as const, obj: parseJsonRecord(suppFormText.value, '补正表单') }
  } catch (e) {
    return { ok: false as const, obj: {} as Record<string, unknown>, message: (e as Error).message }
  }
})

const suppDiffs = computed(() => {
  if (!suppParsed.value.ok) return []
  return diffSupplementAgainstSnapshot(snapshot.value, suppParsed.value.obj, String(detail.value?.resource || ''))
})
const suppCriticalDiffs = computed(() => suppDiffs.value.filter((d) => d.critical))

const readonlySnapshotFields = computed(() => {
  const res = String(detail.value?.resource || '')
  const crit = criticalFieldsForResource(res)
  const keys = crit.length > 0 ? crit : topFieldPaths(snapshot.value).filter((k) => !k.includes('.')).slice(0, 10)
  return keys.filter((k) => !['form', 'file_ids'].includes(k)).map((k) => ({ key: k, value: snapshot.value[k] }))
})

let lastSuppRetry: (() => Promise<void>) | null = null

async function submitSupplement() {
  if (suppSaving.value) return
  if (!suppParsed.value.ok) {
    suppError.value = Object.assign(new Error(suppParsed.value.message || '补正 form JSON 非法'), { code: 'INVALID_FIELD', status: 422 })
    return
  }
  const formObj = suppParsed.value.obj
  lastSuppRetry = () => doSupplement(formObj)
  await doSupplement(formObj)
}

async function doSupplement(formObj: Record<string, unknown>) {
  if (suppSaving.value) return
  suppSaving.value = true
  suppError.value = null
  try {
    await supplementWfApproval(suppInstanceId, formObj, suppFreshRv.value)
    suppVisible.value = false
    await afterMutationSuccess('补正已提交，实例已重新进入审批中（return → processing）')
  } catch (e) {
    suppError.value = e
    if (isStaleVersionError(e)) {
      const srv = describeWfError(e).currentRowVersion
      suppCompareRows.value = [
        { field: 'If-Match 实例 row_version', before: `本地 row_version=${suppFreshRv.value}`, after: srv !== undefined ? `服务端当前 row_version=${srv}` : '待刷新 041', critical: true },
        { field: '本地补正表单 form（关键差异）', before: suppDiffs.value.map((d) => `${d.field}: ${objLabel(d.before)} → ${objLabel(d.after)}`).join('；') || '（无字段差异）', after: '本地输入保留，绝不自动合并', critical: true },
      ]
    } else {
      suppCompareRows.value = []
    }
  } finally {
    suppSaving.value = false
  }
}

async function refreshSupplementLatest() {
  try {
    if (can(wfPerm(41))) {
      const d = await getWfInstance(String(suppInstanceId || detail.value?.id || selectedId.value))
      detail.value = d.data
    }
    suppFreshRv.value = Number(detail.value?.row_version || suppFreshRv.value)
    suppCompareRows.value = [
      { field: 'If-Match 实例 row_version', before: '已更新为最新版本号', after: `row_version=${suppFreshRv.value}（服务端最新快照见左侧「原单快照字段」表）`, critical: true },
      { field: '本地补正表单 form', before: suppFormText.value.slice(0, 160), after: '完整保留在右侧编辑框，未合并、未重提', critical: false },
    ]
    suppError.value = null
    ElMessage.info('已读取服务端最新实例 row_version 与快照（左侧只读表已更新），您的本地补正表单完整保留在右侧，请对照差异后手动再次提交。')
  } catch (e) {
    suppError.value = e
  }
}

function onRestoreCriticalFields() {
  if (!suppParsed.value.ok) return
  const { form: restored, restoredFields } = restoreCriticalFields(snapshot.value, suppParsed.value.obj, String(detail.value?.resource || ''))
  suppRestoredNotice.value = ''
  if (restoredFields.length > 0) {
    suppFormText.value = JSON.stringify(restored, null, 2)
    suppError.value = null
    ElMessage.success(`已将 ${restoredFields.join('、')} 还原为原快照值；请核对下方差异后由您手动点击「提交补正」（系统未自动重提）`)
  } else {
    suppRestoredNotice.value = '经比对，当前补正表单未改动服务端 required_snapshot_fields 中的关键字段。本次 10_011_RESTART_REQUIRED 应为「原单源数据 row_version 已变化」分支：即使不改表单也无法在原实例上补正。请先执行撤回，再点击「去发起新申请」并填最新 source_version。'
  }
}

function relaunchNewApplication() {
  const res = String(detail.value?.resource || '')
  const act = String(detail.value?.action || '')
  const oid = String(detail.value?.object_id || '')
  const draftForm = suppParsed.value.ok ? suppParsed.value.obj : suppOriginalForm
  if (session.me?.account_id) {
    writeRelaunchDraft(sessionStorage, session.me.account_id, {
      resource: res,
      action: act,
      object_id: oid,
      source_version: suppSourceVersion,
      prior_id: suppInstanceId,
      form: draftForm,
    })
  }
  suppVisible.value = false
  void router.push({
    path: '/approval/launch',
    query: { fromRelaunch: '1', resource: res, object_id: oid, action: act, source_version: String(suppSourceVersion), prior_id: suppInstanceId },
  })
}

// ---------- 恢复挂起（020）与终止（021） ----------
const termVisible = ref(false)
const termReason = ref('')
const termSaving = ref(false)
const termError = ref<unknown>(null)

function openTerminate() {
  termReason.value = ''
  termError.value = null
  termVisible.value = true
}

let lastTermRetry: (() => Promise<void>) | null = null
async function submitTerminate() {
  if (termSaving.value) return
  const err = validateReasonText(termReason.value, '终止原因', 500)
  if (err) {
    termError.value = Object.assign(new Error(err), { code: 'INVALID_FIELD', status: 422 })
    return
  }
  const id = String(detail.value?.id || selectedId.value)
  const rv = currentRowVersion.value
  const reason = termReason.value.trim()
  lastTermRetry = () => doTerminate(id, reason, rv)
  await doTerminate(id, reason, rv)
}
async function doTerminate(id: string, reason: string, rv: number) {
  if (termSaving.value) return
  termSaving.value = true
  termError.value = null
  try {
    await terminateWfInstance(id, reason, rv)
    termVisible.value = false
    await afterMutationSuccess('审批实例已终止（终态，待办任务已关闭）')
  } catch (e) {
    termError.value = e
  } finally {
    termSaving.value = false
  }
}

const resumeVisible = ref(false)
const resumeSaving = ref(false)
const resumeError = ref<unknown>(null)
const resumeConfirmed = ref(false)
const resumeReason = ref('')
const resumeFreshRv = ref(1)
const resumeCompareRows = ref<Array<{ field: string; before: unknown; after: unknown; critical: boolean }>>([])
const resumeRefreshNotice = ref('')

async function openResume() {
  resumeReason.value = ''
  resumeError.value = null
  resumeConfirmed.value = false
  resumeCompareRows.value = []
  resumeRefreshNotice.value = ''
  if (can(wfPerm(41))) {
    try {
      const d = await getWfInstance(String(detail.value?.id || selectedId.value))
      detail.value = d.data
    } catch (e) {
      resumeError.value = e
    }
  }
  resumeFreshRv.value = Number(detail.value?.row_version || currentRowVersion.value)
  resumeVisible.value = true
}
let lastResumeRetry: (() => Promise<void>) | null = null
async function submitResume() {
  if (resumeSaving.value || !resumeConfirmed.value) return
  resumeRefreshNotice.value = ''
  const reasonErr = validateReasonText(resumeReason.value, '恢复原因 reason', 500)
  if (reasonErr) {
    resumeError.value = new WfLocalValidationError(reasonErr, 'reason')
    return
  }
  const id = String(detail.value?.id || selectedId.value)
  const rv = resumeFreshRv.value
  const reason = resumeReason.value.trim()
  lastResumeRetry = () => doResume(id, reason, rv)
  await doResume(id, reason, rv)
}
async function doResume(id: string, reason: string, rv: number) {
  if (resumeSaving.value) return
  resumeSaving.value = true
  resumeError.value = null
  try {
    const res = await resumeWfInstance(id, reason, rv)
    resumeVisible.value = false
    await afterMutationSuccess(`挂起实例已恢复（200 · action_code=${String(res.data.action_code || 'sm1006-1-a05')} · paused → ${String(res.data.state || 'processing')} · 最新 row_version=${String(res.data.row_version ?? rv)}，恢复原因已写入办理意见 opinion 与审计 reason）`)
  } catch (e) {
    resumeError.value = e
    resumeRefreshNotice.value = ''
    const info = toErrorLike(e)
    if (isStaleVersionError(e)) {
      const srv = describeWfError(e).currentRowVersion
      resumeConfirmed.value = false
      resumeCompareRows.value = [
        { field: 'If-Match 实例 row_version', before: `本地提交 row_version=${rv}`, after: srv !== undefined ? `服务端当前 row_version=${srv}` : '待刷新', critical: true },
        { field: '恢复原因 reason', before: reason, after: '本地原因已保留（不自动重提，需重新勾选确认）', critical: false },
      ]
    } else {
      resumeCompareRows.value = []
      // 409 GUARD / 422 STATE 拒绝后实例保持原状态（如 paused），静默重读 041 核对当前状态与 rv（不自动重提、不清空原因）
      if ((info.status === 409 || info.status === 422) && can(wfPerm(41))) {
        try {
          const d = await getWfInstance(id)
          detail.value = d.data
          resumeFreshRv.value = Number(d.data.row_version || resumeFreshRv.value)
        } catch {
          // 详情重读失败不覆盖原错误提示
        }
      }
    }
  } finally {
    resumeSaving.value = false
  }
}

async function refreshResumeLatest() {
  const id = String(detail.value?.id || selectedId.value)
  const srv = describeWfError(resumeError.value).currentRowVersion
  try {
    if (can(wfPerm(41))) {
      const d = await getWfInstance(id)
      detail.value = d.data
    } else if (srv !== undefined) {
      detail.value = { ...(detail.value || {}), row_version: srv }
    }
    resumeFreshRv.value = Number(detail.value?.row_version || srv || resumeFreshRv.value)
    resumeCompareRows.value = [
      { field: 'If-Match 实例 row_version', before: '原提交版本已过期或需刷新', after: `已刷新为最新 row_version=${resumeFreshRv.value}（当前状态 ${currentInstanceState.value || '—'}）`, critical: true },
      { field: '恢复原因 reason', before: resumeReason.value || '（待填写）', after: '本地原因已保留（未自动重提）', critical: false },
    ]
    resumeError.value = null
    resumeConfirmed.value = false
    resumeRefreshNotice.value = `已读取最新实例状态（${currentInstanceState.value || '—'}）与 If-Match row_version=${resumeFreshRv.value}，本地恢复原因已保留、未自动提交。请核对当前状态与原单有效性后重新勾选确认并手动点击「确认恢复」。`
  } catch (e) {
    resumeError.value = e
  }
}

// ---------- 轮次详情（042） ----------
const stepDetailVisible = ref(false)
const stepDetail = ref<Record<string, unknown> | null>(null)
const stepDetailLoading = ref(false)
const stepDetailError = ref<unknown>(null)
let stepDetailTarget = ''

async function openStepDetail(row: Record<string, unknown>) {
  if (!can(wfPerm(42))) return
  stepDetailTarget = String(row.id)
  stepDetailVisible.value = true
  stepDetailLoading.value = true
  stepDetailError.value = null
  try {
    const res = await getWfStep(stepDetailTarget)
    stepDetail.value = res.data
  } catch (e) {
    stepDetailError.value = e
  } finally {
    stepDetailLoading.value = false
  }
}

onMounted(() => {
  void loadList(true)
})
</script>

<template>
  <div class="page" data-ui-code="UI-10-04" data-test="ui-10-04">
    <div class="page-header">
      <div>
        <h2>我的申请与补正 <el-tag size="small" effect="plain" type="info">UI-10-04</el-tag></h2>
        <p class="muted">API-10-052 我的申请 / API-10-027 管理视图（按权限点开放） · 详情 041 · 轮次 028/042 · 执行 035 · 撤回 010 · 补正 011 · 恢复 020 · 终止 021</p>
      </div>
      <div class="header-actions">
        <el-radio-group v-model="viewTab" size="small" @change="() => loadList(true)">
          <el-radio-button v-if="can('api.10.052')" value="mine" label="mine">我的申请（052）</el-radio-button>
          <el-radio-button v-if="can('api.10.027')" value="manage" label="manage">流程管理视图（027）</el-radio-button>
        </el-radio-group>
        <el-button size="small" :loading="listLoading" @click="loadList(true)">刷新</el-button>
      </div>
    </div>

    <div class="master-grid">
      <el-card shadow="never" v-loading="listLoading">
        <template #header>
          <div class="card-head">
            <span>{{ viewTab === 'mine' ? '我的申请列表（API-10-052）' : '实例管理列表（API-10-027）' }}</span>
            <span class="muted small">服务端游标分页 · 本页 {{ filteredItems.length }}/{{ items.length }} 条</span>
          </div>
        </template>

        <el-form label-position="top" size="small" @submit.prevent>
          <div class="srv-filter-box mb8">
            <div class="small strong mb4">服务端白名单筛选（直接传入 API 查询参数）</div>
            <div class="filter-grid">
              <el-form-item label="状态 state（SM1006-1）">
                <el-select v-model="stateFilter" clearable placeholder="全部状态" @change="loadList(true)">
                  <el-option v-for="(m, k) in WF_INSTANCE_STATE_META" :key="k" :label="`${m.label}（${k}）`" :value="k" />
                </el-select>
              </el-form-item>
              <el-form-item label="每页 limit">
                <el-select v-model="limitFilter" @change="loadList(true)">
                  <el-option v-for="n in [10, 20, 50]" :key="n" :label="n" :value="n" />
                </el-select>
              </el-form-item>
              <template v-if="viewTab === 'manage'">
                <el-form-item label="resource（服务端筛选）"><el-input v-model="manageFilters.resource" clearable @keyup.enter="loadList(true)" /></el-form-item>
                <el-form-item label="action（服务端筛选）"><el-input v-model="manageFilters.action" clearable @keyup.enter="loadList(true)" /></el-form-item>
                <el-form-item label="object_id UUID（服务端筛选）"><el-input v-model="manageFilters.object_id" clearable @keyup.enter="loadList(true)" /></el-form-item>
                <el-form-item label="申请人账号 applicant_id UUID（服务端筛选）"><el-input v-model="manageFilters.applicant_id" clearable @keyup.enter="loadList(true)" /></el-form-item>
              </template>
            </div>
            <div class="btn-group">
              <el-button type="primary" size="small" :disabled="listLoading" @click="loadList(true)">执行查询（回第一页）</el-button>
              <el-button size="small" @click="resetAllFilters">重置全部筛选</el-button>
            </div>
          </div>

          <div class="client-filter-box mb8">
            <div class="small strong mb4">客户端筛选（仅过滤当前已加载页；052 服务端不支持以下参数，故不强传给服务端）</div>
            <div class="filter-grid">
              <el-form-item label="单号 number 关键字"><el-input v-model="clientKw.number" clearable placeholder="仅筛本页" /></el-form-item>
              <el-form-item label="业务关键字（resource/action/object_id）"><el-input v-model="clientKw.business" clearable placeholder="仅筛本页" /></el-form-item>
              <el-form-item label="申请人标识关键字"><el-input v-model="clientKw.applicant" clearable placeholder="仅筛本页" /></el-form-item>
              <el-form-item label="提交时间范围（本地 ISO 比较）">
                <el-date-picker v-model="clientKw.dateRange" type="datetimerange" value-format="YYYY-MM-DDTHH:mm:ssZ" range-separator="至" style="width: 100%" size="small" />
              </el-form-item>
            </div>
          </div>
        </el-form>

        <WfErrorAlert
          v-if="listError"
          :error="listError"
          context="wf_instance"
          @close="listError = null"
          @refresh="loadList(true)"
          @reset-cursor="loadList(true)"
          @reset-filter="resetAllFilters"
        />

        <el-table :data="filteredItems" size="small" border highlight-current-row :current-row-key="selectedId" row-key="id" empty-text="暂无符合条件的申请记录" @row-click="selectInstance">
          <el-table-column label="单号 / 实例" min-width="150">
            <template #default="{ row }">
              <div class="strong">{{ row.number || '（无单号）' }}</div>
              <div class="mono muted small">{{ shortUuid(row.id) }}</div>
            </template>
          </el-table-column>
          <el-table-column label="业务资源 / 动作" min-width="130">
            <template #default="{ row }">
              <div>{{ row.resource || '—' }}</div>
              <div class="mono small muted">{{ row.action || '—' }}</div>
            </template>
          </el-table-column>
          <el-table-column label="状态" width="112">
            <template #default="{ row }">
              <WfTag :label="metaOf(WF_INSTANCE_STATE_META, row.state).label" :type="metaOf(WF_INSTANCE_STATE_META, row.state).type" :code="String(row.state)" />
            </template>
          </el-table-column>
          <el-table-column label="提交时间" min-width="145">
            <template #default="{ row }">{{ formatDateTime(row.submitted_at) }}</template>
          </el-table-column>
          <el-table-column label="操作" min-width="190" fixed="right">
            <template #default="{ row }">
              <div class="btn-group" @click.stop>
                <el-button size="small" text type="primary" @click="selectInstance(row)">详情</el-button>
                <el-button v-if="can('api.10.010') && ['processing', 'return', 'paused'].includes(String(row.state))" size="small" text type="warning" @click="openWithdraw(row)">撤回</el-button>
                <el-button v-if="can('api.10.011') && row.state === 'return'" size="small" text type="success" @click="openSupplement(row)">补正</el-button>
              </div>
            </template>
          </el-table-column>
        </el-table>

        <div class="pager-bar mt8">
          <el-button size="small" :disabled="!cursorNavCanPrev(nav) || listLoading" @click="pagePrev">上一页</el-button>
          <el-button size="small" :disabled="!hasMore || !cursor || listLoading" data-test="next-page-btn" @click="pageNext">下一页</el-button>
          <span class="muted small">游标：{{ cursor ? '已定位下一页游标' : '首页游标位置' }}</span>
        </div>
      </el-card>

      <div>
        <el-card shadow="never" v-loading="detailLoading" class="mb12" data-test="instance-detail-panel">
          <template #header>
            <div class="card-head">
              <span>审批实例详情（API-10-041 · api.10.041）</span>
              <div v-if="detail" class="btn-group">
                <WfTag :label="metaOf(WF_INSTANCE_STATE_META, detail.state).label" :type="metaOf(WF_INSTANCE_STATE_META, detail.state).type" :code="String(detail.state)" />
                <el-button size="small" :loading="detailLoading" @click="refreshDetail(true)">重读最新状态与版本</el-button>
              </div>
            </div>
          </template>
          <el-empty v-if="!detail && !detailLoading" description="点击左侧任一申请查看实例详情、轮次、执行项与可用操作" :image-size="80" />
          <WfErrorAlert v-if="detailError" :error="detailError" @close="detailError = null" @refresh="refreshDetail(true)" />

          <template v-if="detail">
            <el-descriptions :column="2" border size="small">
              <el-descriptions-item label="单号 number">{{ detail.number }}</el-descriptions-item>
              <el-descriptions-item label="row_version（最新读取）"><strong>{{ detail.row_version }}</strong></el-descriptions-item>
              <el-descriptions-item label="实例 ID" :span="2"><code class="small">{{ detail.id }}</code></el-descriptions-item>
              <el-descriptions-item label="业务资源 resource">{{ detail.resource }}</el-descriptions-item>
              <el-descriptions-item label="动作 action"><code>{{ detail.action }}</code></el-descriptions-item>
              <el-descriptions-item label="原单 object_id" :span="2"><code class="small">{{ detail.object_id }}</code>（source_version = {{ detail.source_version }}）</el-descriptions-item>
              <el-descriptions-item label="提交时间">{{ formatDateTime(detail.submitted_at) }}</el-descriptions-item>
              <el-descriptions-item label="结束时间">{{ formatDateTime(detail.ended_at) }}</el-descriptions-item>
              <el-descriptions-item label="前序实例 prior_id" :span="2"><code class="small">{{ detail.prior_id || '—' }}</code></el-descriptions-item>
            </el-descriptions>

            <!-- 动态状态迁移提示 -->
            <div class="trans-box mt8">
              <span class="small muted">当前状态在 SM1006-1 的可迁移出边：</span>
              <el-tag v-for="t in transitionsFrom('SM1006-1', detail.state)" :key="t.code" size="small" effect="plain" type="primary" class="mr4 mb4">
                {{ t.name }} → {{ t.toLabel }}（{{ t.code }}）
              </el-tag>
              <span v-if="!transitionsFrom('SM1006-1', detail.state).length" class="small muted">无（终态不可再流转）</span>
            </div>

            <!-- 操作按钮矩阵：权限点 + 当前状态双控制，禁用态说明原因 -->
            <div class="op-matrix mt12" data-test="mine-action-matrix">
              <el-tooltip :disabled="canWithdrawState" content="仅 processing / return / paused 状态可撤回；已通过、已驳回、已撤回、已终止为不可撤回的终结态" placement="top">
                <span>
                  <el-button v-if="can('api.10.010')" type="warning" size="small" :disabled="!canWithdrawState" data-test="btn-withdraw" @click="openWithdraw()">撤回（010）</el-button>
                </span>
              </el-tooltip>
              <el-tooltip :disabled="canSupplementState" content="仅待补正（return）状态可提交补正（011）" placement="top">
                <span>
                  <el-button v-if="can('api.10.011')" type="primary" size="small" :disabled="!canSupplementState" data-test="btn-supplement" @click="openSupplement()">补正提交（011）</el-button>
                </span>
              </el-tooltip>
              <el-tooltip :disabled="canResumeState" content="仅已挂起（paused）状态可由流程主管恢复（020）" placement="top">
                <span>
                  <el-button v-if="can('api.10.020')" type="success" size="small" plain :disabled="!canResumeState" data-test="btn-open-resume" @click="openResume">恢复挂起（020）</el-button>
                </span>
              </el-tooltip>
              <el-tooltip :disabled="canTerminateState" content="仅 processing / return / paused 状态可终止（021）" placement="top">
                <span>
                  <el-button v-if="can('api.10.021')" type="danger" size="small" plain :disabled="!canTerminateState" data-test="btn-terminate" @click="openTerminate">终止实例（021）</el-button>
                </span>
              </el-tooltip>
              <span v-if="!can('api.10.010') && !can('api.10.011') && !can('api.10.020') && !can('api.10.021')" class="muted small">当前账号为只读查看（无撤回/补正/恢复/终止权限点）</span>
            </div>

            <el-collapse class="mt12" v-model="openPanels">
              <el-collapse-item title="原单表单快照 form_snapshot（只读安全文本，不渲染 HTML）" name="snap">
                <div class="mb4">
                  <el-tag v-for="p in topFieldPaths(snapshot).slice(0, 24)" :key="p" size="small" effect="plain" class="mr4 mb4">{{ p }}</el-tag>
                </div>
                <pre class="json-pre">{{ JSON.stringify(snapshot, null, 2) }}</pre>
              </el-collapse-item>
            </el-collapse>
          </template>
        </el-card>

        <template v-if="detail">
          <el-card shadow="never" class="mb12" v-loading="subLoading">
            <template #header><span>审批轮次列表（API-10-028 · wf-step）与轮次详情（042）</span></template>
            <WfErrorAlert v-if="subError" :error="subError" @close="subError = null" @refresh="refreshDetail(true)" />
            <el-table :data="steps" size="small" border empty-text="暂无轮次记录">
              <el-table-column prop="round_no" label="轮次" width="66" />
              <el-table-column label="节点 node_id" min-width="110">
                <template #default="{ row }"><code>{{ shortUuid(row.node_id) }}</code></template>
              </el-table-column>
              <el-table-column label="状态" width="110">
                <template #default="{ row }">
                  <WfTag :label="metaOf(WF_STEP_STATE_META, row.state).label" :type="metaOf(WF_STEP_STATE_META, row.state).type" />
                </template>
              </el-table-column>
              <el-table-column label="开始时间" min-width="150">
                <template #default="{ row }">{{ formatDateTime(row.started_at) }}</template>
              </el-table-column>
              <el-table-column label="详情" width="130">
                <template #default="{ row }">
                  <el-button v-if="can('api.10.042')" size="small" text type="primary" @click="openStepDetail(row)">轮次详情 042</el-button>
                  <span v-else class="muted small">—</span>
                </template>
              </el-table-column>
            </el-table>
          </el-card>

          <el-card shadow="never" class="mb12">
            <template #header><span>批后执行项（API-10-035 · instance_id 过滤）</span></template>
            <el-table :data="execs" size="small" border :empty-text="currentInstanceState === 'approved' ? '暂无执行项' : '实例尚未通过，不产生批后执行项'">
              <el-table-column prop="state" label="执行状态" width="120">
                <template #default="{ row }">
                  <WfTag :label="metaOf(WF_EXECUTION_STATE_META, row.state).label" :type="metaOf(WF_EXECUTION_STATE_META, row.state).type" />
                </template>
              </el-table-column>
              <el-table-column prop="business_ref" label="业务回执 business_ref" min-width="130">
                <template #default="{ row }">{{ row.business_ref || '—' }}</template>
              </el-table-column>
              <el-table-column prop="attempts" label="尝试次数" width="86" />
              <el-table-column prop="operation_key" label="执行幂等键" min-width="180">
                <template #default="{ row }"><code class="small">{{ row.operation_key }}</code></template>
              </el-table-column>
            </el-table>
          </el-card>
        </template>
      </div>
    </div>

    <WfSmPanel :sm-ids="['SM1006-1', 'SM1007-1']" :current-state="detail?.state" />

    <!-- 撤回弹窗 -->
    <el-dialog v-model="withdrawVisible" title="撤回审批申请（API-10-010 · api.10.010）" width="560px" :close-on-click-modal="!withdrawSaving">
      <WfErrorAlert v-if="withdrawError" :error="withdrawError" :compare-rows="withdrawCompareRows.length ? withdrawCompareRows : null" @close="withdrawError = null" @retry="() => lastWithdrawRetry && lastWithdrawRetry()" @refresh="refreshWithdrawLatest" @discard="withdrawError = null" />
      <el-alert type="warning" :closable="false" class="mb12"
        title="撤回将原子关闭当前剩余待办任务并终结实例"
        description="撤回后实例进入终态（withdrawn），不能补正复活；如仍需审批，请撤回后重新发起新申请（prior_id 可关联原实例）。" />
      <el-form label-position="top">
        <el-form-item label="实例当前状态 / row_version">
          <span>{{ detail?.state }} / <strong>{{ withdrawFreshRv }}</strong></span>
        </el-form-item>
        <el-form-item label="撤回原因 reason（1～300 字符，必填）" required :error="withdrawReasonErr || ''">
          <el-input v-model="withdrawReason" type="textarea" :rows="3" maxlength="300" show-word-limit data-test="withdraw-reason-input" placeholder="请填写真实撤回原因，由服务端记录审计" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="withdrawSaving" @click="withdrawVisible = false">取消</el-button>
        <el-button type="warning" :loading="withdrawSaving" :disabled="withdrawSaving || !withdrawReason.trim() || withdrawReason.trim().length > 300" data-test="confirm-withdraw" @click="submitWithdraw">确认撤回</el-button>
      </template>
    </el-dialog>

    <!-- 补正弹窗 -->
    <el-dialog v-model="suppVisible" title="补正提交（API-10-011 · api.10.011）" width="820px" :close-on-click-modal="!suppSaving">
      <WfErrorAlert
        v-if="suppError"
        :error="suppError"
        :compare-rows="suppCompareRows.length ? suppCompareRows : null"
        @close="suppError = null"
        @retry="() => lastSuppRetry && lastSuppRetry()"
        @restore-fields="onRestoreCriticalFields"
        @refresh="refreshSupplementLatest"
        @discard="suppError = null"
      />
      <el-alert v-if="suppRestoredNotice" type="warning" :closable="false" class="mb12" :title="suppRestoredNotice" />

      <el-row :gutter="12">
        <el-col :span="11">
          <h4 class="sub-title">原单快照字段（服务端只读展示）</h4>
          <el-table :data="readonlySnapshotFields" size="small" border max-height="260">
            <el-table-column prop="key" label="快照字段" width="120" />
            <el-table-column label="服务端原值">
              <template #default="{ row }"><span class="small wrap">{{ objLabel(row.value) }}</span></template>
            </el-table-column>
          </el-table>
          <p class="muted small">实例 ID：<code>{{ suppInstanceId }}</code> · 补正提交 If-Match 版本：<strong>{{ suppFreshRv }}</strong></p>
          <p class="muted small">当前原单 source_version = {{ suppSourceVersion }}。若原业务单据在此期间已被修改（row_version 变化），后端补正也会拒绝。</p>
        </el-col>
        <el-col :span="13">
          <h4 class="sub-title">补正表单 form（可编辑 JSON 对象）</h4>
          <el-input v-model="suppFormText" type="textarea" :rows="10" data-test="supp-form-input" />
          <div class="btn-group mt6">
            <el-button size="small" @click="suppFormText = JSON.stringify({ supplement_note: '' }, null, 2)">填入补正说明模板</el-button>
            <el-button size="small" @click="suppFormText = JSON.stringify(suppOriginalForm, null, 2)">还原为进入时表单</el-button>
          </div>
        </el-col>
      </el-row>

      <h4 class="sub-title mt12">与服务端关键快照字段比对差异（{{ suppCriticalDiffs.length }} 处关键差异，服务端权威判定）</h4>
      <el-table :data="suppDiffs" size="small" border max-height="200" empty-text="当前无字段差异">
        <el-table-column prop="field" label="字段" width="140" />
        <el-table-column label="原快照值" min-width="120">
          <template #default="{ row }">{{ objLabel(row.before) }}</template>
        </el-table-column>
        <el-table-column label="本次提交值" min-width="120">
          <template #default="{ row }">{{ objLabel(row.after) }}</template>
        </el-table-column>
        <el-table-column label="关键字段" width="100">
          <template #default="{ row }"><el-tag size="small" :type="row.critical ? 'danger' : 'info'">{{ row.critical ? '关键' : '普通' }}</el-tag></template>
        </el-table-column>
      </el-table>

      <el-alert type="info" :closable="false" class="mt12"
        title="需要重开新申请？"
        description="若确需修改关键审批字段或原单源数据已变化，请先将当前实例撤回（10_006 四元组查重禁止同版本源单同时存在 return 实例与新实例），再前往发起页重新提交。点击「携带当前表单去发起」不会自动撤回原实例，也不会自动提交新申请。" />

      <template #footer>
        <el-button :disabled="suppSaving" @click="suppVisible = false">关闭</el-button>
        <el-button :disabled="suppSaving" @click="relaunchNewApplication" data-test="btn-relaunch-from-supp">携带当前表单去发起（不自动提交）</el-button>
        <el-button type="primary" :loading="suppSaving" :disabled="suppSaving || !suppParsed.ok" data-test="confirm-supplement" @click="submitSupplement">提交补正（011）</el-button>
      </template>
    </el-dialog>

    <!-- 恢复挂起弹窗（020） -->
    <el-dialog v-model="resumeVisible" title="恢复挂起实例（API-10-020 · api.10.020 · ReasonReq.reason 必填）" width="580px">
      <WfErrorAlert v-if="resumeError" :error="resumeError" :compare-rows="resumeCompareRows.length ? resumeCompareRows : null" @close="resumeError = null" @retry="() => lastResumeRetry && lastResumeRetry()" @refresh="refreshResumeLatest" @discard="resumeError = null" />
      <el-alert v-if="resumeRefreshNotice" type="info" :closable="false" show-icon class="mb12" :title="resumeRefreshNotice" data-test="resume-refresh-notice" />
      <el-table v-if="resumeRefreshNotice && resumeCompareRows.length && !resumeError" :data="resumeCompareRows" size="small" border class="mb12" data-test="resume-compare-table">
        <el-table-column prop="field" label="字段" width="160" />
        <el-table-column prop="before" label="原提交/原值" min-width="170" />
        <el-table-column prop="after" label="当前刷新后状态" min-width="200" />
      </el-table>
      <el-descriptions :column="1" border size="small" class="mb12">
        <el-descriptions-item label="目标实例 ID"><code class="small">{{ detail?.id || selectedId }}</code></el-descriptions-item>
        <el-descriptions-item label="当前实例状态"> <strong data-test="resume-current-state">{{ currentInstanceState || '—' }}</strong>（目标流转 SM1006-1-A05：paused → processing）</el-descriptions-item>
        <el-descriptions-item label="本次 If-Match row_version"><strong data-test="resume-fresh-rv">{{ resumeFreshRv }}</strong>（详情当前 row_version = {{ detail?.row_version ?? '—' }}）</el-descriptions-item>
      </el-descriptions>
      <el-alert type="info" :closable="false" title="3fcbfd2 起 020 强制要求 Body 携带必填字段 reason（trim 后 1～500 字符）" description="空/缺失/纯空白 reason 返回 422 INVALID_FIELD 并写拒绝审计（result=deny）；原单已作废 void / 已替换 replaced（或撤回、删除）及无可用审批人返回 409 10_020_GUARD，实例保持 paused 并写拒绝审计。合法恢复后 reason 写入 wf_action.opinion 与成功审计。" class="mb12" data-test="resume-rule-alert" />
      <el-form label-position="top" @submit.prevent>
        <el-form-item label="恢复原因 reason（必填，trim 后 1～500 字符；修改原因会重置下方确认勾选）" required :error="resumeReason ? (validateReasonText(resumeReason, '恢复原因 reason', 500) || '') : ''">
          <el-input v-model="resumeReason" type="textarea" :rows="3" maxlength="500" show-word-limit placeholder="如：异常时段已结束，原单仍有效，申请恢复办理" data-test="resume-reason" @input="resumeConfirmed = false" />
        </el-form-item>
      </el-form>
      <el-checkbox v-model="resumeConfirmed" data-test="resume-confirm-check">确认恢复该挂起实例（携带上方 reason 与最新 If-Match）</el-checkbox>
      <template #footer>
        <el-button @click="resumeVisible = false">取消</el-button>
        <el-button type="success" :disabled="!resumeConfirmed || resumeSaving" :loading="resumeSaving" data-test="confirm-resume" @click="submitResume">确认恢复</el-button>
      </template>
    </el-dialog>

    <!-- 终止实例弹窗（021） -->
    <el-dialog v-model="termVisible" title="终止审批实例（API-10-021 · api.10.021）" width="560px">
      <WfErrorAlert v-if="termError" :error="termError" @close="termError = null" @retry="submitTerminate" />
      <el-alert type="error" :closable="false" title="终止为不可逆终态操作（terminated）" description="将关闭全部未办任务，且不允许撤回或恢复。请确认具备主管授权并已核实业务处置。" class="mb12" />
      <el-form label-position="top">
        <el-form-item label="终止原因 reason（1～500 字符，后端 ReasonReq 接收并写审计）" required :error="termReason ? (validateReasonText(termReason, '终止原因', 500) || '') : ''">
          <el-input v-model="termReason" type="textarea" :rows="3" maxlength="500" show-word-limit placeholder="请填写终止依据" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="termVisible = false">取消</el-button>
        <el-button type="danger" :loading="termSaving" :disabled="!termReason.trim() || termSaving" @click="submitTerminate">确认终止</el-button>
      </template>
    </el-dialog>

    <!-- 轮次详情抽屉 -->
    <el-drawer v-model="stepDetailVisible" title="审批轮次详情（API-10-042 · api.10.042）" size="44%">
      <WfErrorAlert v-if="stepDetailError" :error="stepDetailError" @close="stepDetailError = null" @refresh="() => stepDetailTarget && openStepDetail({ id: stepDetailTarget })" />
      <div v-loading="stepDetailLoading">
        <el-descriptions v-if="stepDetail" :column="1" border size="small">
          <el-descriptions-item v-for="(val, key) in stepDetail" :key="String(key)" :label="String(key)">
            <span class="small wrap">{{ typeof val === 'object' ? JSON.stringify(val) : String(val ?? '—') }}</span>
          </el-descriptions-item>
        </el-descriptions>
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
.strong { font-weight: 600; }
.mono { font-family: ui-monospace, monospace; }
.wrap { word-break: break-all; white-space: normal; }
.mb12 { margin-bottom: 12px; }
.mb8 { margin-bottom: 8px; }
.mb4 { margin-bottom: 4px; }
.mt12 { margin-top: 12px; }
.mt8 { margin-top: 8px; }
.mr4 { margin-right: 4px; }
.btn-group, .header-actions { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
.btn-group .el-button + .el-button { margin-left: 0; }
.card-head { display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px; }
.master-grid { display: grid; grid-template-columns: minmax(480px, 1.05fr) minmax(480px, 1fr); gap: 12px; align-items: start; }
@media (max-width: 1360px) { .master-grid { grid-template-columns: 1fr; } }
.filter-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 0 10px; }
.srv-filter-box { background: var(--el-fill-color-lighter); padding: 10px; border-radius: 6px; }
.client-filter-box { background: var(--el-fill-color-light); padding: 10px; border-radius: 6px; }
.pager-bar { display: flex; align-items: center; gap: 8px; }
.trans-box { background: var(--el-fill-color-lighter); padding: 8px; border-radius: 4px; }
.op-matrix { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
.json-pre { margin: 4px 0 0; font-size: 12px; max-height: 260px; overflow: auto; background: var(--el-fill-color-light); padding: 8px; border-radius: 4px; white-space: pre-wrap; word-break: break-all; }
.sub-title { margin: 4px 0 6px; font-size: 13px; }
</style>
