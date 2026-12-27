<script setup lang="ts">
import { computed, onMounted, onUnmounted, reactive, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import {
  decideWfTask,
  getWfAttachment,
  getWfInstance,
  getWfTask,
  listMyWfTasks,
  listWfAttachments,
  listWfTasks,
  remindWfInstance,
  routeWfTask,
} from '@/lib/apiWorkflow'
import {
  WF_EXECUTION_STATE_META,
  WF_TASK_KIND_LABELS,
  WF_TASK_STATE_META,
  WF_DECISION_LABELS,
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
  isDelegateStaleError,
  isHiddenErrorCode,
  isStaleVersionError,
  isUuid,
  shortUuid,
  toErrorLike,
  validateReasonText,
  WfLocalValidationError,
  type CursorNav,
} from '@/lib/workflowRules'
import WfErrorAlert from '@/components/workflow/WfErrorAlert.vue'
import WfTag from '@/components/workflow/WfTag.vue'
import WfSmPanel from '@/components/workflow/WfSmPanel.vue'
import EmployeeSelect from '@/components/workflow/EmployeeSelect.vue'

const session = useSessionStore()
const can = (code: string) => session.can(code)

// ---------- 待我审批列表（014） ----------
const dueBefore = ref<string | null>(null)
const limit = ref(20)
const clientKw = reactive({ number: '', node: '', applicant: '', kind: '' })
const listLoading = ref(false)
const listError = ref<unknown>(null)
const myTasks = ref<Array<Record<string, unknown>>>([])
const hasMore = ref(false)
const cursor = ref<string | null>(null)
const nav = ref<CursorNav>(cursorNavInit())

const delegateStaleVisible = computed(() => isDelegateStaleError(listError.value))
const delegateAutoRetried = ref(false)
const delegateAutoRetriedDone = ref(false)

async function loadMyTasks(reset = false, userInitiated = false) {
  if (!can(wfPerm(14))) {
    myTasks.value = []
    return
  }
  if (userInitiated) delegateAutoRetried.value = false
  if (reset) {
    nav.value = cursorNavReset()
    cursor.value = null
  }
  listLoading.value = true
  listError.value = null
  try {
    const res = await listMyWfTasks({ due_before: dueBefore.value || undefined }, { limit: limit.value, cursor: cursor.value })
    myTasks.value = res.items
    hasMore.value = res.hasMore
    cursor.value = res.nextCursor
  } catch (e) {
    // PRODUCT UI-10-05 ⑤：409 10_014_DELEGATE 自动清除前端筛选并重调 014 一次（不无限重试）；
    // 若清筛选后仍 409（后端失效委托 pending 行未关闭），保留黄条说明并停止自动重试。
    if (isDelegateStaleError(e) && !delegateAutoRetried.value) {
      delegateAutoRetried.value = true
      delegateAutoRetriedDone.value = true
      dueBefore.value = null
      clientKw.number = ''
      clientKw.node = ''
      clientKw.applicant = ''
      clientKw.kind = ''
      listLoading.value = false
      await loadMyTasks(true, false)
      return
    }
    listError.value = e
  } finally {
    listLoading.value = false
  }
}

function clearDelegateStaleFilter() {
  dueBefore.value = null
  void loadMyTasks(true, true)
}

function pageNext() {
  if (!hasMore.value || !cursor.value) return
  nav.value = cursorNavNext(nav.value, cursor.value)
  cursor.value = nav.value.current
  void loadMyTasks(false)
}
function pagePrev() {
  nav.value = cursorNavPrev(nav.value)
  cursor.value = nav.value.current
  void loadMyTasks(false)
}

const filteredTasks = computed(() => {
  const kwN = clientKw.number.trim().toLowerCase()
  const kwNode = clientKw.node.trim().toLowerCase()
  const kwA = clientKw.applicant.trim().toLowerCase()
  const kind = clientKw.kind
  return myTasks.value.filter((r) => {
    if (kwN && !String(r.instance_number || r.number || '').toLowerCase().includes(kwN)) return false
    if (kwNode && !String(r.node_name || '').toLowerCase().includes(kwNode)) return false
    if (kwA && !String(r.applicant_label || '').toLowerCase().includes(kwA)) return false
    if (kind && r.kind !== kind) return false
    return true
  })
})

// ---------- 任务辅助查询（030） ----------
const showAuxSearch = ref(false)
const auxFilters = reactive({ state: 'pending', instance_id: '', assignee_id: '', kind: '' })
const auxLoading = ref(false)
const auxError = ref<unknown>(null)
const auxTasks = ref<Array<Record<string, unknown>>>([])

async function loadAuxTasks() {
  if (!can(wfPerm(30))) return
  auxLoading.value = true
  auxError.value = null
  try {
    const f: Record<string, unknown> = {}
    if (auxFilters.state) f.state = auxFilters.state
    if (auxFilters.instance_id.trim()) f.instance_id = auxFilters.instance_id.trim()
    if (auxFilters.assignee_id.trim()) f.assignee_id = auxFilters.assignee_id.trim()
    if (auxFilters.kind) f.kind = auxFilters.kind
    const res = await listWfTasks(f, { limit: 20 })
    auxTasks.value = res.items
  } catch (e) {
    auxError.value = e
  } finally {
    auxLoading.value = false
  }
}

// ---------- 任务工作台：044 详情、可选 041 快照、032/046 附件 ----------
const selectedTaskId = ref('')
const selectedTask = ref<Record<string, unknown> | null>(null)
const taskDetailLoading = ref(false)
const taskDetailError = ref<unknown>(null)
const taskDetailNotice = ref('')
const instanceSnapshot = ref<Record<string, unknown> | null>(null)
const snapshotNote = ref('')
const snapshotLoading = ref(false)

const attachments = ref<Array<Record<string, unknown>>>([])
const attachLoading = ref(false)
const attachError = ref<unknown>(null)

const lockedTaskIds = ref<string[]>([])
const decideResult = ref<Record<string, unknown> | null>(null)
let preservedOpinion = ''

function isTaskLocked(taskId: string): boolean {
  return lockedTaskIds.value.includes(taskId)
}

function addLock(taskId: string) {
  if (!lockedTaskIds.value.includes(taskId)) lockedTaskIds.value = [...lockedTaskIds.value, taskId]
}

function removeLock(taskId: string) {
  lockedTaskIds.value = lockedTaskIds.value.filter((x) => x !== taskId)
}

async function selectTask(row: Record<string, unknown>) {
  selectedTaskId.value = String(row.id)
  selectedTask.value = { ...row }
  decideResult.value = null
  taskDetailError.value = null
  await loadTaskWorkbench(String(row.id))
}

async function loadTaskWorkbench(taskId: string) {
  if (!taskId) return
  taskDetailLoading.value = true
  taskDetailError.value = null
  taskDetailNotice.value = ''
  snapshotNote.value = ''
  instanceSnapshot.value = null
  try {
    if (can(wfPerm(44))) {
      const res = await getWfTask(taskId)
      selectedTask.value = { ...(selectedTask.value || {}), ...res.data }
    }
  } catch (e) {
    // 3fcbfd2 起 044 严格行级隔离：本人任务 200；同实例非本人任务/不存在任务返回 404 10_044_HIDDEN（正常隔离而非故障）；具 041 宽权限可读
    taskDetailError.value = e
    if (isHiddenErrorCode(toErrorLike(e).code, toErrorLike(e).status)) {
      selectedTask.value = null
      decideResult.value = null
    }
  } finally {
    taskDetailLoading.value = false
  }

  const instId = String(selectedTask.value?.instance_id || '')
  // 仅在有 api.10.041 权限时尝试读取实例快照；无权限时说明快照获取边界
  if (instId && can(wfPerm(41))) {
    snapshotLoading.value = true
    try {
      const inst = await getWfInstance(instId)
      const snap = inst.data.form_snapshot
      if (snap && typeof snap === 'object') instanceSnapshot.value = snap as Record<string, unknown>
      snapshotNote.value = `已通过 API-10-041 读取实例快照（instance.row_version = ${inst.data.row_version}）`
      // 用实例详情同步刷新列表中对应行显示
    } catch (e) {
      snapshotNote.value = `尝试调用 API-10-041 读取实例快照失败（${toErrorLike(e).code}），降级展示任务摘要字段`
    } finally {
      snapshotLoading.value = false
    }
  } else {
    snapshotNote.value = '当前账号未授实例详情权限（api.10.041），014/044 返回的字段不含表单快照 form_snapshot，此处展示任务上下文摘要；办理结果由服务端读取原单快照裁决。'
  }

  if (instId && can(wfPerm(32))) {
    attachLoading.value = true
    attachError.value = null
    try {
      const r = await listWfAttachments({ instance_id: instId }, { limit: 50 })
      attachments.value = r.items
    } catch (e) {
      attachError.value = e
    } finally {
      attachLoading.value = false
    }
  } else {
    attachments.value = []
  }
}

async function reloadCurrentTaskStatus() {
  const id = selectedTaskId.value
  if (!id) return
  await loadTaskWorkbench(id)
  if (selectedTask.value && selectedTask.value.state === 'pending' && isTaskLocked(id)) {
    removeLock(id)
    ElMessage.success('重读服务端状态确认任务仍为 pending（未被他人办理），已解除本地锁定')
  } else if (isTaskLocked(id)) {
    ElMessage.info('服务端确认该任务已非 pending 状态，保持锁定防重复办理')
  }
}

async function refreshDecideLatest() {
  const tid = selectedTaskId.value
  await reloadCurrentTaskStatus()
  if (selectedTask.value && String(selectedTask.value.id) === String(tid)) {
    decideFreshRv.value = Number(selectedTask.value.row_version || decideFreshRv.value)
    decideCompareRows.value = [
      { field: 'If-Match 任务 row_version', before: '已刷新为最新值', after: `当前将使用 row_version=${decideFreshRv.value}（任务状态 ${selectedTask.value.state}）`, critical: true },
      { field: '本地意见 opinion', before: opinion.value || '（空意见）', after: '已保留', critical: false },
    ]
    ElMessage.info(`已重读服务端最新任务 row_version=${decideFreshRv.value}，本地意见已保留，未自动重提；请核对后重新手动发起决定。`)
  }
}

// ---------- 审批决定（007） ----------
const opinion = ref('')
const opinionError = ref('')
const decideDialogVisible = ref(false)
const decideConfirmed = ref(false)
const deciding = ref(false)
const decideError = ref<unknown>(null)
const pendingDecision = ref<'approve' | 'reject' | 'return'>('approve')
const decideFreshRv = ref(1)
const decideCompareRows = ref<Array<{ field: string; before: unknown; after: unknown; critical: boolean }>>([])

function requestDecide(d: 'approve' | 'reject' | 'return') {
  decideError.value = null
  opinionError.value = ''
  const t = selectedTask.value
  if (!t || deciding.value) return
  const tid = String(t.id)
  if (isTaskLocked(tid) || t.state !== 'pending') {
    decideError.value = Object.assign(new Error('该任务当前非 pending 待办状态或已被本地锁定，请点击「重读任务状态」核实'), { code: '10_007_TASK_DECIDED', status: 409 })
    return
  }
  if (d !== 'approve' && !opinion.value.trim()) {
    opinionError.value = '驳回（reject）或退回补正（return）时审批意见必填（禁止只填空白）'
    return
  }
  if (opinion.value.trim().length > 1000) {
    opinionError.value = '审批意见长度不能超过 1000 字符'
    return
  }
  pendingDecision.value = d
  decideConfirmed.value = false
  decideFreshRv.value = Number(t.row_version || 1)
  decideDialogVisible.value = true
}

let lastDecideRetry: (() => Promise<void>) | null = null

async function confirmDecide() {
  const t = selectedTask.value
  if (!t || deciding.value || !decideConfirmed.value) return
  const tid = String(t.id)
  const d = pendingDecision.value
  const op = opinion.value.trim() ? opinion.value.trim() : null
  const rv = decideFreshRv.value
  preservedOpinion = opinion.value
  lastDecideRetry = () => doDecide(tid, d, op, rv)
  await doDecide(tid, d, op, rv)
}

async function doDecide(taskId: string, d: 'approve' | 'reject' | 'return', op: string | null, rv: number) {
  if (deciding.value) return
  deciding.value = true
  decideError.value = null
  try {
    const res = await decideWfTask(taskId, d, op, rv)
    decideResult.value = { ...res.data, decision: d }
    decideDialogVisible.value = false
    addLock(taskId)
    ElMessage.success(`已提交「${WF_DECISION_LABELS[d]}」决定，服务端已落库并审计`)
    await Promise.all([loadMyTasks(false), loadTaskWorkbench(taskId).catch(() => undefined)])
    // 保持锁定（即使后端响应异常导致 state 短暂未刷新，也防止重复点击）
    addLock(taskId)
  } catch (e) {
    decideError.value = e
    if (isStaleVersionError(e)) {
      const srv = describeWfError(e).currentRowVersion
      decideCompareRows.value = [
        { field: 'If-Match 任务 row_version', before: `本地提交 row_version=${rv}`, after: srv !== undefined ? `服务端当前 row_version=${srv}` : '待重新读取 044 获取', critical: true },
        { field: '本次拟决定', before: `${d}（${WF_DECISION_LABELS[d] || d}）`, after: '本地决定与意见（保留不覆盖）', critical: false },
        { field: '本地意见 opinion', before: opinion.value || '（空意见）', after: '保留在下方文本框，绝不丢失', critical: false },
      ]
    } else {
      decideCompareRows.value = []
    }
    decideDialogVisible.value = false
    const code = toErrorLike(e).code
    if (code === '10_007_TASK_DECIDED' || code === '10_007_SELF_REVIEW') {
      addLock(taskId)
      if (code === '10_007_SELF_REVIEW') preservedOpinion = opinion.value || preservedOpinion
    }
  } finally {
    deciding.value = false
  }
}

const isSelfReviewError = computed(() => toErrorLike(decideError.value).code === '10_007_SELF_REVIEW')
const isTaskDecidedError = computed(() => toErrorLike(decideError.value).code === '10_007_TASK_DECIDED')

async function copyPreservedOpinion() {
  const text = opinion.value || preservedOpinion
  if (!text) {
    ElMessage.info('当前没有可复制的未提交意见')
    return
  }
  try {
    await navigator.clipboard.writeText(text)
    ElMessage.success(`已复制未提交意见（${Array.from(text).length} 字）到剪贴板`)
  } catch {
    const ta = document.createElement('textarea')
    ta.value = text
    ta.style.position = 'fixed'
    ta.style.opacity = '0'
    document.body.appendChild(ta)
    ta.select()
    try {
      document.execCommand('copy')
      ElMessage.success(`已通过兼容方式复制未提交意见（${Array.from(text).length} 字）`)
    } finally {
      document.body.removeChild(ta)
    }
  }
}

// ---------- 转交 / 加签（008） ----------
const routeDialogVisible = ref(false)
const routeMode = ref<'transfer' | 'add_sign'>('transfer')
const routeEmployeeId = ref('')
const routeReason = ref('')
const routeSaving = ref(false)
const routeError = ref<unknown>(null)
const routeFreshRv = ref(1)
const routeCompareRows = ref<Array<{ field: string; before: unknown; after: unknown; critical: boolean }>>([])

function openRoute(mode: 'transfer' | 'add_sign') {
  const t = selectedTask.value
  if (!t) return
  routeMode.value = mode
  routeEmployeeId.value = ''
  routeReason.value = ''
  routeError.value = null
  routeCompareRows.value = []
  routeFreshRv.value = Number(t.row_version || 1)
  routeDialogVisible.value = true
}

let lastRouteRetry: (() => Promise<void>) | null = null
async function submitRoute() {
  if (routeSaving.value) return
  routeError.value = null
  const reasonErr = validateReasonText(routeReason.value, routeMode.value === 'transfer' ? '转交原因' : '加签原因', 300)
  if (!isUuid(routeEmployeeId.value.trim()) || reasonErr) {
    routeError.value = Object.assign(new Error(reasonErr || '目标员工 ID 须为合法 UUID'), { code: 'INVALID_FIELD', status: 422 })
    return
  }
  const tid = String(selectedTask.value?.id || '')
  const mode = routeMode.value
  const emp = routeEmployeeId.value.trim()
  const reason = routeReason.value.trim()
  const rv = routeFreshRv.value
  lastRouteRetry = () => doRoute(tid, mode, emp, reason, rv)
  await doRoute(tid, mode, emp, reason, rv)
}
async function doRoute(taskId: string, mode: 'transfer' | 'add_sign', emp: string, reason: string, rv: number) {
  if (routeSaving.value) return
  routeSaving.value = true
  routeError.value = null
  try {
    await routeWfTask(taskId, mode, emp, reason, rv)
    routeDialogVisible.value = false
    ElMessage.success(mode === 'transfer' ? '任务已转交（原任务转为 transferred，已生成新办理人任务）' : '加签成功（已为指定员工生成 add_sign 任务）')
    await Promise.all([loadMyTasks(false), loadTaskWorkbench(taskId)])
  } catch (e) {
    routeError.value = e
    if (isStaleVersionError(e)) {
      const srv = describeWfError(e).currentRowVersion
      routeCompareRows.value = [
        { field: 'If-Match 任务 row_version', before: `本地 row_version=${rv}`, after: srv !== undefined ? `服务端当前 row_version=${srv}` : '待刷新 044', critical: true },
        { field: '目标员工 employee_id', before: emp, after: '本地输入已保留（不自动重提）', critical: false },
        { field: '原因 reason', before: reason, after: '本地输入已保留', critical: false },
      ]
    } else {
      routeCompareRows.value = []
    }
  } finally {
    routeSaving.value = false
  }
}

async function handleRouteRefresh() {
  const tid = String(selectedTask.value?.id || '')
  if (!tid) return
  await loadTaskWorkbench(tid)
  if (selectedTask.value) {
    routeFreshRv.value = Number(selectedTask.value.row_version || routeFreshRv.value)
    routeCompareRows.value = [
      { field: 'If-Match 任务 row_version', before: '原缓存版本已过期', after: `已刷新为 row_version=${routeFreshRv.value}（状态 ${selectedTask.value.state}）`, critical: true },
      { field: '目标员工 / 原因', before: `${routeEmployeeId.value || '—'} / ${routeReason.value || '—'}`, after: '本地输入已保留', critical: false },
    ]
    ElMessage.info('已重读任务最新 row_version，转交/加签输入已保留，未自动重提；请核对后手动再次确认。')
  }
}

async function handleTaskDetailRefresh() {
  const e = taskDetailError.value
  const info = toErrorLike(e)
  if (isHiddenErrorCode(info.code, info.status)) {
    taskDetailError.value = null
    selectedTask.value = null
    selectedTaskId.value = ''
    await loadMyTasks(true, true)
    taskDetailNotice.value = '已刷新我的待办（014）：此前请求的任务不在您的可查看/可办理范围（044 返回 404 10_044_HIDDEN 属正常行级隔离，非系统故障），工作台已清理选中项并展示您当前最新的本人待办。'
    return
  }
  await reloadCurrentTaskStatus()
}

// ---------- 催办（050） ----------
const remindInstanceId = ref('')
const remindMessage = ref('')
const remindSending = ref(false)
const remindError = ref<unknown>(null)
const remindResult = ref<Record<string, unknown> | null>(null)
const nowTick = ref(Date.now())
const remindCooldownUntil = ref(0)
const remindCooldownTarget = ref('')
const remindServerRvCache = ref<Record<string, number>>({})
const remindManualRv = ref('')
const remindCompareRows = ref<Array<{ field: string; before: unknown; after: unknown; critical: boolean }>>([])
const remindNotice = ref('')
let remindTimer: ReturnType<typeof setInterval> | null = null

const remindRemainSec = computed(() => {
  if (!remindTargetId.value || remindCooldownTarget.value !== remindTargetId.value) return 0
  return Math.max(0, Math.ceil((remindCooldownUntil.value - nowTick.value) / 1000))
})

const remindCooldownText = computed(() => {
  const s = remindRemainSec.value
  if (s <= 0) return ''
  const m = Math.floor(s / 60)
  const rest = s % 60
  return m > 0 ? `${m} 分 ${rest} 秒` : `${rest} 秒`
})

function applyRemindCooldown(target: string, untilMs: number) {
  nowTick.value = Date.now()
  remindCooldownTarget.value = target
  remindCooldownUntil.value = untilMs
  startRemindTicker()
}

function startRemindTicker() {
  if (remindTimer) return
  remindTimer = setInterval(() => {
    nowTick.value = Date.now()
    if (remindRemainSec.value <= 0 && remindTimer) {
      clearInterval(remindTimer)
      remindTimer = null
    }
  }, 1000)
}

const remindTargetId = computed(() => (remindInstanceId.value.trim() || String(selectedTask.value?.instance_id || '')))

let lastRemindRetry: (() => Promise<void>) | null = null

async function resolveInstanceRowVersion(target: string): Promise<number | null> {
  if (can(wfPerm(41))) {
    const inst = await getWfInstance(target)
    return Number(inst.data.row_version || 0) || null
  }
  const manual = Number(remindManualRv.value.trim())
  if (Number.isSafeInteger(manual) && manual > 0) return manual
  return null
}

async function submitRemind() {
  if (remindSending.value || remindRemainSec.value > 0) return
  remindError.value = null
  remindNotice.value = ''
  const target = remindTargetId.value
  if (!isUuid(target)) {
    remindError.value = Object.assign(new Error('请提供合法的审批实例 UUID 以发送催办'), { code: 'INVALID_FIELD', status: 422 })
    return
  }
  if (Array.from(remindMessage.value.trim()).length > 300) {
    remindError.value = new WfLocalValidationError('催办理由 reason 长度不能超过 300 个字符（trim 后按字符计）', 'reason')
    return
  }
  const msg = remindMessage.value.trim() || null
  lastRemindRetry = () => submitRemind()
  await doRemind(target, msg)
}

async function doRemind(target: string, msg: string | null) {
  if (remindSending.value) return
  remindSending.value = true
  remindError.value = null
  remindNotice.value = ''
  let usedRv = 0
  try {
    const rv = await resolveInstanceRowVersion(target)
    if (!rv) {
      remindError.value = Object.assign(
        new Error('后端 050 现强制校验 If-Match = 实例 row_version。当前账号无 api.10.041 实例详情权限，无法自动读取实例版本号，请在下方「实例 row_version」输入已知版本（或先用 1 提交，服务端返回 412 时会给出 details.current_row_version，点击「以最新版为基础重新编辑」自动填入后再手动重试）。'),
        { code: '10_050_INSTANCE_RV_REQUIRED', status: 422 },
      )
      return
    }
    usedRv = rv
    const res = await remindWfInstance(target, msg, rv)
    remindResult.value = res.data
    const retryAtMs = res.data.retry_at ? Date.parse(String(res.data.retry_at)) : NaN
    const until = !Number.isNaN(retryAtMs) && retryAtMs > Date.now() ? retryAtMs : Date.now() + 30 * 60_000
    applyRemindCooldown(target, until)
    remindNotice.value = `服务端催办成功（200）：本次催办待办数 reminded=${String(res.data.reminded ?? '—')}，实际触达处理人账号数 notified=${String(res.data.notified ?? '—')}，实例 row_version=${String(res.data.row_version ?? rv)}（催办不改实例版本），下次可催办时间 retry_at=${res.data.retry_at ? formatDateTime(String(res.data.retry_at)) : '30 分钟后'}。已写入 wf_action（action=remind，opinion=reason）与站内通知 desk_todo。`
    ElMessage.success(`催办已发送（服务端冷却至 ${res.data.retry_at ? formatDateTime(String(res.data.retry_at)) : '30 分钟后'}）`)
  } catch (e) {
    remindError.value = e
    const info = toErrorLike(e)
    const vw = describeWfError(e)
    if (info.status === 429 && info.code === '10_050_REMIND_LIMIT') {
      const secs = vw.retryAfterSecs ?? 1800
      const retryAtMs = vw.retryAt ? Date.parse(vw.retryAt) : NaN
      const until = !Number.isNaN(retryAtMs) && retryAtMs > Date.now() ? retryAtMs : Date.now() + secs * 1000
      applyRemindCooldown(target, until)
    } else if (isStaleVersionError(e) && vw.currentRowVersion !== undefined) {
      remindCompareRows.value = [
        { field: 'If-Match 实例 row_version', before: `本次提交 row_version=${usedRv}`, after: `服务端当前 row_version=${vw.currentRowVersion}（来自 412 details.current_row_version）`, critical: true },
        { field: '催办理由 reason', before: msg || '（空 reason，默认提示）', after: '本地 reason 已保留（不自动重提）', critical: false },
      ]
    } else {
      remindCompareRows.value = []
    }
  } finally {
    remindSending.value = false
  }
}

async function handleRemindRefresh() {
  const target = remindTargetId.value
  const cachedOrServer = remindCompareRows.value.length ? describeWfError(remindError.value).currentRowVersion : undefined
  if (can(wfPerm(41)) && isUuid(target)) {
    try {
      const fresh = await getWfInstance(target)
      const rv = Number(fresh.data.row_version || 0)
      remindManualRv.value = String(rv)
      remindNotice.value = `已通过 041 重新读取服务端最新实例 row_version=${rv}（本地 reason 已保留，未自动发送催办），请手动再次点击「发送催办（050）」。`
      remindError.value = null
      return
    } catch {
      // fall through to current_row_version backfill
    }
  }
  if (cachedOrServer !== undefined) {
    remindManualRv.value = String(cachedOrServer)
    remindNotice.value = `已按 412 服务端返回的 details.current_row_version 填入实例 row_version=${cachedOrServer}（未自动提交）。请手动再次点击「发送催办（050）」，若处于 30 分钟冷却期内服务端将返回 429 与 Retry-After。`
    remindError.value = null
  } else {
    remindError.value = null
  }
}

// ---------- 附件详情（046，只读元数据，无下载） ----------
const attachDetailVisible = ref(false)
const attachDetail = ref<Record<string, unknown> | null>(null)
const attachDetailError = ref<unknown>(null)
const attachDetailLoading = ref(false)
let attachDetailTarget = ''

async function openAttachDetail(row: Record<string, unknown>) {
  if (!can(wfPerm(46))) return
  attachDetailTarget = String(row.id)
  attachDetailVisible.value = true
  attachDetailLoading.value = true
  attachDetailError.value = null
  try {
    const res = await getWfAttachment(attachDetailTarget)
    attachDetail.value = res.data
  } catch (e) {
    attachDetailError.value = e
  } finally {
    attachDetailLoading.value = false
  }
}

onMounted(() => {
  void loadMyTasks(true)
})

onUnmounted(() => {
  if (remindTimer) clearInterval(remindTimer)
})
</script>

<template>
  <div class="page" data-ui-code="UI-10-05" data-test="ui-10-05">
    <div class="page-header">
      <div>
        <h2>待办审批与决定 <el-tag size="small" effect="plain" type="info">UI-10-05</el-tag></h2>
        <p class="muted">待办 014 · 任务辅助查询 030 · 详情 044 · 决定 007（同意/驳回/退补） · 转交/加签 008 · 催办 050 · 附件 032/046</p>
      </div>
      <div class="header-actions">
        <el-button size="small" :loading="listLoading" @click="loadMyTasks(true)">刷新待办（014）</el-button>
      </div>
    </div>

    <el-alert v-if="!can('api.10.014')" type="info" :closable="false" show-icon class="mb12"
      title="当前账号未授待办列表权限（api.10.014）"
      :description="can('api.10.030') ? '您具备任务列表权限（api.10.030），可在下方「任务辅助查询」按任务 UUID / 状态检索并办理。' : '服务端逐对象鉴权保护任务数据，请使用具备审批办理权限的账号登录。'" />

    <!-- 014 失效委托 409 黄条与清除筛选重查 -->
    <el-alert
      v-if="delegateStaleVisible"
      type="warning"
      show-icon
      :closable="false"
      class="mb12"
      data-test="delegate-stale-banner"
      title="存在已失效委托关联的未办任务（服务端 409 10_014_DELEGATE）"
      :description="`系统已自动清除前端筛选参数并重新拉取纯本人待办一次${delegateAutoRetriedDone ? '（已执行）' : ''}，但服务端仍返回 409。说明失效委托（已撤销/到期）派生的部分任务在后端仍为 pending 未被关闭，属后端 10_014_DELEGATE 判定口径问题（已列入契约风险）。请点击「清除筛选重查」手动再试或联系流程管理员处理，系统不会循环重试。`"
    >
      <template #default>
        <div class="mt8"><el-button size="small" type="warning" plain data-test="delegate-stale-reload" @click="clearDelegateStaleFilter">清除筛选重查</el-button></div>
      </template>
    </el-alert>

    <WfErrorAlert
      v-if="listError && !delegateStaleVisible"
      :error="listError"
      @close="listError = null"
      @refresh="loadMyTasks(true)"
      @reset-cursor="loadMyTasks(true)"
      @reset-filter="dueBefore = null; loadMyTasks(true)"
    />

    <div class="master-grid">
      <div>
        <el-card shadow="never" v-loading="listLoading" class="mb12">
          <template #header>
            <div class="card-head">
              <span>我的待办（API-10-014 · list_pending）</span>
              <span class="muted small">{{ filteredTasks.length }}/{{ myTasks.length }} 条</span>
            </div>
          </template>
          <el-form label-position="top" size="small" @submit.prevent>
            <div class="srv-box mb8">
              <div class="small strong mb4">服务端白名单筛选（014 仅支持 due_before / limit / cursor）</div>
              <div class="filter-grid">
                <el-form-item label="截止时间早于 due_before（RFC3339）">
                  <el-date-picker v-model="dueBefore" type="datetime" value-format="YYYY-MM-DDTHH:mm:ssZ" clearable placeholder="全部截止时间" style="width: 100%" />
                </el-form-item>
                <el-form-item label="每页 limit">
                  <el-select v-model="limit"><el-option v-for="n in [10, 20, 50, 100]" :key="n" :label="n" :value="n" /></el-select>
                </el-form-item>
              </div>
              <el-button type="primary" size="small" @click="loadMyTasks(true)">查询待办</el-button>
            </div>
            <div class="filter-grid">
              <el-form-item label="单号关键字（本页客户端筛选）"><el-input v-model="clientKw.number" clearable placeholder="instance_number" /></el-form-item>
              <el-form-item label="节点名称（本页客户端筛选）"><el-input v-model="clientKw.node" clearable placeholder="node_name" /></el-form-item>
              <el-form-item label="申请人标签（本页客户端筛选）"><el-input v-model="clientKw.applicant" clearable placeholder="applicant_label" /></el-form-item>
              <el-form-item label="任务类型（本页客户端筛选）">
                <el-select v-model="clientKw.kind" clearable placeholder="全部">
                  <el-option v-for="(l, k) in WF_TASK_KIND_LABELS" :key="k" :label="l" :value="k" />
                </el-select>
              </el-form-item>
            </div>
          </el-form>

          <el-table :data="filteredTasks" size="small" border highlight-current-row row-key="id" :current-row-key="selectedTaskId" empty-text="当前无待您审批的任务" @row-click="selectTask">
            <el-table-column label="单号 / 节点" min-width="150">
              <template #default="{ row }">
                <div class="strong">{{ row.instance_number || '—' }}</div>
                <div class="small muted">{{ row.node_name || '节点' }}</div>
              </template>
            </el-table-column>
            <el-table-column label="业务 / 类型" min-width="130">
              <template #default="{ row }">
                <div class="small">{{ row.business_label || row.kind }}</div>
                <div class="small muted">{{ WF_TASK_KIND_LABELS[row.kind] || row.kind }}</div>
              </template>
            </el-table-column>
            <el-table-column label="申请时间 / 时限" min-width="150">
              <template #default="{ row }">
                <div class="small">{{ formatDateTime(row.submitted_at) }}</div>
                <div class="small muted">至 {{ formatDateTime(row.due_at) }}</div>
              </template>
            </el-table-column>
            <el-table-column label="状态" width="90">
              <template #default="{ row }">
                <WfTag :label="metaOf(WF_TASK_STATE_META, row.state).label" :type="metaOf(WF_TASK_STATE_META, row.state).type" />
              </template>
            </el-table-column>
            <el-table-column label="操作" width="90">
              <template #default="{ row }"><el-button size="small" text type="primary" @click.stop="selectTask(row)">办理</el-button></template>
            </el-table-column>
          </el-table>

          <div class="pager-bar mt8">
            <el-button size="small" :disabled="!cursorNavCanPrev(nav) || listLoading" @click="pagePrev">上一页</el-button>
            <el-button size="small" :disabled="!hasMore || !cursor || listLoading" @click="pageNext">下一页</el-button>
          </div>
        </el-card>

        <el-card shadow="never" v-if="can('api.10.030')">
          <template #header>
            <div class="card-head">
              <span>任务列表辅助检索（API-10-030 · api.10.030）</span>
              <el-button size="small" text type="primary" @click="showAuxSearch = !showAuxSearch">{{ showAuxSearch ? '收起' : '展开' }}</el-button>
            </div>
          </template>
          <template v-if="showAuxSearch">
            <p class="muted small">按白名单字段 state / instance_id / step_id / assignee_id（员工 ID）/ kind 查询（注：后端白名单不支持 principal_id 参数）。跨行可见性由服务端按权限范围收敛。</p>
            <div class="filter-grid">
              <el-select v-model="auxFilters.state" size="small" clearable placeholder="任务状态">
                <el-option v-for="(m, k) in WF_TASK_STATE_META" :key="k" :label="`${m.label} ${k}`" :value="k" />
              </el-select>
              <el-select v-model="auxFilters.kind" size="small" clearable placeholder="任务类型">
                <el-option v-for="(l, k) in WF_TASK_KIND_LABELS" :key="k" :label="l" :value="k" />
              </el-select>
              <el-input v-model="auxFilters.instance_id" size="small" placeholder="instance_id UUID（选填）" />
              <el-input v-model="auxFilters.assignee_id" size="small" placeholder="assignee_id 员工 UUID（选填）" />
            </div>
            <el-button size="small" type="primary" class="mt6" :loading="auxLoading" @click="loadAuxTasks">查询任务（030）</el-button>
            <WfErrorAlert v-if="auxError" :error="auxError" @close="auxError = null" @refresh="loadAuxTasks" />
            <el-table :data="auxTasks" size="small" border class="mt8" max-height="260" @row-click="selectTask">
              <el-table-column label="任务 ID" min-width="100"><template #default="{ row }"><code>{{ shortUuid(row.id) }}</code></template></el-table-column>
              <el-table-column label="单号" min-width="120"><template #default="{ row }">{{ row.instance_number || shortUuid(row.instance_id) }}</template></el-table-column>
              <el-table-column prop="state" label="状态" width="92" />
              <el-table-column label="办理人" min-width="100"><template #default="{ row }"><code>{{ shortUuid(row.assignee_id) }}</code></template></el-table-column>
            </el-table>
          </template>
        </el-card>
      </div>

      <div>
        <el-card shadow="never" v-loading="taskDetailLoading" data-test="task-workbench">
          <template #header>
            <div class="card-head">
              <span>审批办理工作台（任务详情 API-10-044）</span>
              <div v-if="selectedTask" class="btn-group">
                <WfTag :label="metaOf(WF_TASK_STATE_META, selectedTask.state).label" :type="metaOf(WF_TASK_STATE_META, selectedTask.state).type" :code="String(selectedTask.state)" />
                <el-button size="small" @click="reloadCurrentTaskStatus" data-test="btn-reload-task">重读任务状态</el-button>
              </div>
            </div>
          </template>
          <el-empty v-if="!selectedTask && !taskDetailLoading && !taskDetailError" description="点击左侧待办任务进入办理工作台（查看上下文、填写意见、转交/加签）" :image-size="80" />
          <el-alert v-if="taskDetailNotice" type="info" :closable="false" show-icon :title="taskDetailNotice" class="mb8" data-test="task-detail-notice" />
          <WfErrorAlert v-if="taskDetailError" :error="taskDetailError" @close="taskDetailError = null" @refresh="handleTaskDetailRefresh" />

          <template v-if="selectedTask">
            <el-descriptions :column="2" border size="small">
              <el-descriptions-item label="任务 ID" :span="2"><code class="small">{{ selectedTask.id }}</code></el-descriptions-item>
              <el-descriptions-item label="实例单号">{{ selectedTask.instance_number || '—' }}</el-descriptions-item>
              <el-descriptions-item label="业务标识 business_label">{{ selectedTask.business_label || '—' }}</el-descriptions-item>
              <el-descriptions-item label="审批节点">{{ selectedTask.node_name || '—' }}</el-descriptions-item>
              <el-descriptions-item label="任务类型">{{ WF_TASK_KIND_LABELS[String(selectedTask.kind)] || selectedTask.kind }}</el-descriptions-item>
              <el-descriptions-item label="当前办理人 assignee_id"><code class="small">{{ selectedTask.assignee_id }}</code></el-descriptions-item>
              <el-descriptions-item label="原委派 principal_id"><code class="small">{{ selectedTask.principal_id || '—' }}</code></el-descriptions-item>
              <el-descriptions-item label="row_version（If-Match）"><strong>{{ selectedTask.row_version }}</strong></el-descriptions-item>
              <el-descriptions-item label="分配时间">{{ formatDateTime(selectedTask.assigned_at) }}</el-descriptions-item>
              <el-descriptions-item v-if="selectedTask.delegation_id" label="关联委托 delegation_id" :span="2">
                <el-tag size="small" type="warning">受托任务：{{ selectedTask.delegation_id }}</el-tag>
                <span class="small muted ml6">服务端在决定时校验委托有效期与 resources 范围，失效或越界将返回 10_007_DELEGATE</span>
              </el-descriptions-item>
            </el-descriptions>

            <!-- 快照展示区 -->
            <div class="snap-box mt12" v-loading="snapshotLoading" data-test="task-snapshot-box">
              <div class="strong small mb4">原单快照信息</div>
              <p class="muted small">{{ snapshotNote }}</p>
              <pre v-if="instanceSnapshot" class="json-pre">{{ JSON.stringify(instanceSnapshot, null, 2) }}</pre>
              <el-alert
                v-else
                type="info"
                :closable="false"
                class="mt6"
                title="当前可见的任务上下文摘要（014 / 044 下发字段）"
                :description="`单号：${selectedTask.instance_number || '—'}；业务：${selectedTask.business_label || '—'}；节点：${selectedTask.node_name || '—'}；申请人标签：${selectedTask.applicant_label || '—'}；提交时间：${formatDateTime(selectedTask.submitted_at)}`"
              />
            </div>

            <!-- 自审前端轻提示（后端强制拦截） -->
            <el-alert type="warning" :closable="false" class="mt12" show-icon
              title="自审回避提示（后端强制裁决）"
              description="审批人与申请人不得为同一人（同账号或同员工）。前端仅作提醒，最终由服务端 10_007_SELF_REVIEW / 候选过滤强制拦截；若被拦截本页将锁定办理按钮并保留您的意见供复制。" />

            <WfErrorAlert v-if="decideError" :error="decideError" :compare-rows="decideCompareRows.length ? decideCompareRows : null" @close="decideError = null" @retry="() => lastDecideRetry && lastDecideRetry()" @refresh="refreshDecideLatest" @discard="decideError = null" />

            <!-- 自审/并发已办锁定提示 -->
            <el-card v-if="isSelfReviewError || isTaskDecidedError || (isTaskLocked(selectedTaskId) && !decideResult)" shadow="never" class="lock-card mt12">
              <div class="strong">{{ isSelfReviewError ? '触发服务端自审拦截（10_007_SELF_REVIEW）' : isTaskDecidedError ? '任务已被办理（10_007_TASK_DECIDED）' : '任务已被本地锁定' }}</div>
              <p class="small muted">为防止重复办理或绕过自审限制，该任务的决定按钮已锁定。您填写的意见仍完整保留在下方文本框中，可先复制留存或点击「重读任务状态」由服务端判断是否仍待办。</p>
              <div class="btn-group">
                <el-button size="small" type="primary" plain data-test="btn-copy-opinion" @click="copyPreservedOpinion">复制未提交意见</el-button>
                <el-button size="small" @click="reloadCurrentTaskStatus">重读任务状态</el-button>
              </div>
            </el-card>

            <!-- 意见输入 -->
            <el-form label-position="top" class="mt12">
              <el-form-item label="审批意见 opinion（同意选填，驳回/退补必填；最长 1000 字）" :error="opinionError">
                <el-input v-model="opinion" type="textarea" :rows="4" maxlength="1000" show-word-limit placeholder="请填写审批意见（驳回/退回补正时必须说明理由）" data-test="decide-opinion" />
              </el-form-item>
              <div class="muted small mb8">附件上传/绑定入口按 B5-BLK-02 暂停开放，决定时不传 file_ids。</div>
            </el-form>

            <div class="decide-bar" data-test="decide-buttons">
              <el-button type="success" size="large" :loading="deciding" :disabled="isTaskLocked(selectedTaskId) || selectedTask.state !== 'pending' || deciding || !can('api.10.007')" data-test="decide-approve" @click="requestDecide('approve')">
                同意（approve）
              </el-button>
              <el-button type="danger" size="large" :loading="deciding" :disabled="isTaskLocked(selectedTaskId) || selectedTask.state !== 'pending' || deciding || !can('api.10.007')" data-test="decide-reject" @click="requestDecide('reject')">
                驳回（reject）
              </el-button>
              <el-button type="warning" size="large" :loading="deciding" :disabled="isTaskLocked(selectedTaskId) || selectedTask.state !== 'pending' || deciding || !can('api.10.007')" data-test="decide-return" @click="requestDecide('return')">
                退回补正（return）
              </el-button>
            </div>
            <div v-if="!can('api.10.007')" class="muted small mt6">当前账号无决定权限点（api.10.007）</div>

            <el-alert v-if="decideResult" type="success" :closable="false" show-icon class="mt12" title="本次审批决定已受理（结果来自服务端 007 响应）" data-test="decide-result-alert">
              <div class="small">实例当前状态：<code>{{ decideResult.state }}</code> · 批后执行项：<code>{{ Array.isArray(decideResult.execution_ids) ? JSON.stringify(decideResult.execution_ids) : '[]' }}</code></div>
            </el-alert>

            <!-- 转交 / 加签 -->
            <el-divider content-position="left">转交 / 加签（API-10-008 · api.10.008）</el-divider>
            <div class="btn-group">
              <el-button type="primary" plain :disabled="isTaskLocked(selectedTaskId) || selectedTask.state !== 'pending' || !can('api.10.008')" data-test="btn-open-transfer" @click="openRoute('transfer')">转交任务（transfer）</el-button>
              <el-button type="primary" plain :disabled="isTaskLocked(selectedTaskId) || selectedTask.state !== 'pending' || !can('api.10.008')" data-test="btn-open-addsign" @click="openRoute('add_sign')">加签办理（add_sign）</el-button>
            </div>
            <p class="muted small">转交将关闭本人当前任务并派给目标员工；加签为指定员工新增一条 add_sign 任务。目标不能为本人、当前办理人或申请人（服务端 10_008_ROUTE_INVALID 拦截）。</p>
          </template>
        </el-card>

        <!-- 催办（050） -->
        <el-card shadow="never" class="mt12" data-test="remind-card">
          <template #header><span>催办审批（API-10-050 · api.10.050 · RemindReq.reason）</span></template>
          <WfErrorAlert v-if="remindError" :error="remindError" :compare-rows="remindCompareRows.length ? remindCompareRows : null" @close="remindError = null" @retry="() => lastRemindRetry && lastRemindRetry()" @refresh="handleRemindRefresh" @discard="remindError = null" />
          <el-alert v-if="remindNotice" class="mb8" :type="remindResult ? 'success' : 'info'" :closable="false" show-icon :title="remindNotice" data-test="remind-notice" />
          <el-form label-position="top" size="small">
            <el-form-item label="目标实例 instance_id（留空则催办当前选中任务的实例）">
              <el-input v-model="remindInstanceId" :placeholder="selectedTask?.instance_id ? `当前实例：${selectedTask.instance_id}` : '输入实例 UUID'" clearable data-test="remind-instance-id" />
            </el-form-item>
            <el-form-item v-if="!can(wfPerm(41))" label="实例 row_version（050 If-Match 必填；无 041 详情权限时需手工填写）">
              <el-input v-model="remindManualRv" placeholder="填入实例当前 row_version（正整数，默认 1）" clearable data-test="remind-manual-rv" />
            </el-form-item>
            <el-form-item label="催办理由 reason（选填，trim 后 1～300 字符；正式契约字段 reason，后端兼容别名 message 前端不再使用）">
              <el-input v-model="remindMessage" maxlength="300" show-word-limit placeholder="如：请优先处理本月回款相关审批（选填）" data-test="remind-reason" />
            </el-form-item>
            <div class="btn-group">
              <el-button type="warning" plain :loading="remindSending" :disabled="!can('api.10.050') || remindSending || remindRemainSec > 0" data-test="btn-remind" @click="submitRemind">
                {{ remindRemainSec > 0 ? `催办冷却中（${remindCooldownText}）` : '发送催办（050）' }}
              </el-button>
              <span v-if="remindRemainSec > 0" class="muted small" data-test="remind-cooldown-text">服务端 30 分钟冷却倒计时中（{{ remindCooldownText }}），冷却期内不可重复催办同一实例当前轮次。</span>
            </div>
          </el-form>
          <div v-if="remindResult" class="mt8 small muted" data-test="remind-result-summary">最近催办结果：本次催办待办 reminded <strong>{{ remindResult.reminded }}</strong> · 触达账号 notified <strong>{{ remindResult.notified }}</strong> · 动作 ID <code>{{ remindResult.action_id }}</code><span v-if="remindResult.retry_at"> · retry_at={{ formatDateTime(String(remindResult.retry_at)) }}</span></div>
        </el-card>

        <!-- 附件关联元数据（032/046） -->
        <el-card v-if="selectedTask" shadow="never" class="mt12">
          <template #header>
            <div class="card-head">
              <span>当前实例附件关联（API-10-032 / 046 · 只读元数据）</span>
              <el-button size="small" text @click="selectedTask && loadTaskWorkbench(String(selectedTask.id))">刷新</el-button>
            </div>
          </template>
          <WfErrorAlert v-if="attachError" :error="attachError" @close="attachError = null" @refresh="selectedTask && loadTaskWorkbench(String(selectedTask.id))" />
          <el-table :data="attachments" size="small" border v-loading="attachLoading" empty-text="该实例暂无附件关联记录（或附件入口按 B5-BLK-02 未批未产生关联）">
            <el-table-column prop="field_code" label="字段 field_code" width="110" />
            <el-table-column label="file_id" min-width="120"><template #default="{ row }"><code>{{ shortUuid(row.file_id) }}</code></template></el-table-column>
            <el-table-column label="action_id" min-width="120"><template #default="{ row }"><code>{{ shortUuid(row.action_id) }}</code></template></el-table-column>
            <el-table-column label="详情" width="110">
              <template #default="{ row }">
                <el-button v-if="can('api.10.046')" size="small" text type="primary" @click="openAttachDetail(row)">详情 046</el-button>
              </template>
            </el-table-column>
          </el-table>
          <p class="muted small">说明：附件下载/在线预览子功能未批暂停（B5-BLK-02），此处只展示服务端 032 返回的关联元数据，不提供下载直链。</p>
        </el-card>
      </div>
    </div>

    <WfSmPanel :sm-ids="['SM1009-1', 'SM1007-1']" :current-state="selectedTask?.state" />

    <!-- 决定确认弹窗 -->
    <el-dialog v-model="decideDialogVisible" :title="`确认审批决定：${WF_DECISION_LABELS[pendingDecision]}（API-10-007）`" width="620px" :close-on-click-modal="!deciding">
      <WfErrorAlert v-if="decideError" :error="decideError" :compare-rows="decideCompareRows.length ? decideCompareRows : null" @close="decideError = null" @retry="() => lastDecideRetry && lastDecideRetry()" @refresh="refreshDecideLatest" @discard="decideError = null" />
      <el-descriptions :column="1" border size="small">
        <el-descriptions-item label="任务 ID"><code>{{ selectedTask?.id }}</code></el-descriptions-item>
        <el-descriptions-item label="单号 / 节点">{{ selectedTask?.instance_number || '—' }} · {{ selectedTask?.node_name || '—' }}</el-descriptions-item>
        <el-descriptions-item label="决定动作">{{ pendingDecision }}（{{ WF_DECISION_LABELS[pendingDecision] }}）</el-descriptions-item>
        <el-descriptions-item label="If-Match 任务 row_version">{{ decideFreshRv }}</el-descriptions-item>
        <el-descriptions-item label="审批意见 opinion">{{ opinion.trim() || '（空意见）' }}</el-descriptions-item>
        <el-descriptions-item label="影响说明">
          {{ pendingDecision === 'approve' ? '计入当前轮次同意票，依节点表决模式推进（全部有效审批人通过后实例通过并触发批后执行）' : pendingDecision === 'reject' ? '驳回将终结审批实例为 rejected（SM1006-1-A07），原单回到未通过状态' : '退回补正将实例转入 return（待补正），通知申请人补正后重提' }}
        </el-descriptions-item>
      </el-descriptions>
      <el-checkbox v-model="decideConfirmed" class="mt12" data-test="decide-confirm-check">本人确认审批决定真实有效，提交后由服务端原子落库并防重复办理</el-checkbox>
      <template #footer>
        <el-button :disabled="deciding" @click="decideDialogVisible = false">取消</el-button>
        <el-button :type="pendingDecision === 'approve' ? 'success' : pendingDecision === 'reject' ? 'danger' : 'warning'" :loading="deciding" :disabled="!decideConfirmed || deciding" data-test="confirm-decide" @click="confirmDecide">确认提交决定</el-button>
      </template>
    </el-dialog>

    <!-- 转交/加签弹窗 -->
    <el-dialog v-model="routeDialogVisible" :title="routeMode === 'transfer' ? '转交审批任务（API-10-008）' : '加签审批办理（API-10-008）'" width="560px" :close-on-click-modal="!routeSaving">
      <WfErrorAlert v-if="routeError" :error="routeError" :compare-rows="routeCompareRows.length ? routeCompareRows : null" @close="routeError = null" @retry="submitRoute" @refresh="handleRouteRefresh" @discard="routeError = null" />
      <el-form label-position="top">
        <el-form-item label="目标任务 / 当前 If-Match 版本">
          <span><code>{{ selectedTask?.id }}</code> · row_version = <strong>{{ routeFreshRv }}</strong></span>
        </el-form-item>
        <el-form-item label="目标员工 employee_id（不能是本人或申请人）" required>
          <EmployeeSelect v-model="routeEmployeeId" :exclude-ids="[String(session.me?.employee_id || ''), String(selectedTask?.assignee_id || '')]" placeholder="选择或输入目标员工 UUID" />
        </el-form-item>
        <el-form-item :label="routeMode === 'transfer' ? '转交原因 reason（1～300 字）' : '加签原因 reason（1～300 字）'" required :error="routeReason ? (validateReasonText(routeReason, '原因', 300) || '') : ''">
          <el-input v-model="routeReason" type="textarea" :rows="3" maxlength="300" show-word-limit placeholder="请填写转交/加签原因（服务端写审计与轨迹）" data-test="route-reason-input" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="routeSaving" @click="routeDialogVisible = false">取消</el-button>
        <el-button type="primary" :loading="routeSaving" :disabled="routeSaving || !routeEmployeeId.trim() || !routeReason.trim()" data-test="confirm-route" @click="submitRoute">确认{{ routeMode === 'transfer' ? '转交' : '加签' }}</el-button>
      </template>
    </el-dialog>

    <el-drawer v-model="attachDetailVisible" title="附件关联详情（API-10-046 · 元数据只读）" size="44%">
      <WfErrorAlert v-if="attachDetailError" :error="attachDetailError" @close="attachDetailError = null" @refresh="() => attachDetailTarget && openAttachDetail({ id: attachDetailTarget })" />
      <div v-loading="attachDetailLoading">
        <el-descriptions v-if="attachDetail" :column="1" border size="small">
          <el-descriptions-item v-for="(val, key) in attachDetail" :key="String(key)" :label="String(key)">
            <span class="small wrap">{{ typeof val === 'object' ? JSON.stringify(val) : String(val ?? '—') }}</span>
          </el-descriptions-item>
        </el-descriptions>
        <p class="muted small mt12">按 B5-BLK-02，文件下载子功能未批开放，本页不提供附件直链或下载请求。</p>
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
.mt6 { margin-top: 6px; }
.ml6 { margin-left: 6px; }
.btn-group, .header-actions { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
.btn-group .el-button + .el-button { margin-left: 0; }
.card-head { display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px; }
.master-grid { display: grid; grid-template-columns: minmax(460px, 1fr) minmax(480px, 1.1fr); gap: 12px; align-items: start; }
@media (max-width: 1360px) { .master-grid { grid-template-columns: 1fr; } }
.srv-box { background: var(--el-fill-color-lighter); padding: 10px; border-radius: 6px; }
.filter-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px 10px; }
.pager-bar { display: flex; align-items: center; gap: 8px; }
.snap-box { background: var(--el-fill-color-lighter); padding: 10px; border-radius: 6px; }
.json-pre { margin: 6px 0 0; font-size: 12px; max-height: 280px; overflow: auto; background: #fff; padding: 8px; border-radius: 4px; white-space: pre-wrap; word-break: break-all; }
.lock-card { border-color: var(--el-color-warning); background: var(--el-color-warning-light-9); }
.decide-bar { display: flex; flex-wrap: wrap; gap: 10px; align-items: center; }
.decide-bar .el-button + .el-button { margin-left: 0; }
</style>
