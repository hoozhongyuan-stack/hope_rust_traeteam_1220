<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import {
  confirmAiOperation, getAiOperation, getMyOperationDetail, getMyOperations, listAiCalls,
  listAiOperationItems, listAiOperations, listAiTools, previewAiOperation, retryAiOperation,
  type AiRow,
} from '@/lib/apiAi'
import {
  AiLocalValidationError, aiStaleVersionCompare, buildPreviewInput, describeAiError, formatAiDateTime, isUuid,
  operationRetryAvailability, parseToolSpecFields, shortId, summarizeOperationItems,
  toolBindCheck, validateRetryItemIds,
} from '@/lib/aiRules'
import { PREVIEW_TARGET_SPECS, REGISTERED_TOOL_METHODS, stateLabel } from '@/lib/aiCatalog'
import AiErrorAlert from '@/components/ai/AiErrorAlert.vue'

const route = useRoute()
const router = useRouter()
const session = useSessionStore()
const can = (perm: string) => session.can(perm)
const myAccountId = computed(() => String(session.me?.account_id || ''))

// ---------------- 左侧列表（092 本人 / 062 台账） ----------------
const listTab = ref<'mine' | 'all'>(can('api.12.092') || !can('api.12.062') ? 'mine' : 'all')
const listStateFilter = ref('')
const listLoading = ref(false)
const listError = ref<unknown | null>(null)
const listItems = ref<AiRow[]>([])
const listHasMore = ref(false)
const listNextCursor = ref<string | null>(null)
const listCurrentCursor = ref<string | null>(null)
const cursorStack = ref<Array<string | null>>([])
const listLoadedOnce = ref(false)
const listNotSupported = ref(false)

const operationStateOptions = Object.entries({
  confirming: '待本人确认', reviewing: '审批中', running: '执行中', success: '全部成功',
  partial: '部分成功', failed: '全部失败', invalid: '预览已失效', unknown: '结果未知',
}).map(([value, label]) => ({ value, label }))

async function loadList(opts: { push?: boolean; cursor?: string | null } = {}) {
  const cursor = opts.cursor === undefined ? null : opts.cursor
  listLoading.value = true
  listError.value = null
  listNotSupported.value = false
  try {
    if (listTab.value === 'mine') {
      if (!can('api.12.092')) {
        listItems.value = []
        listHasMore.value = false
        listNextCursor.value = null
        listNotSupported.value = true
        return
      }
      const res = await getMyOperations(cursor, 20, listStateFilter.value || undefined)
      listItems.value = res.items
      listHasMore.value = res.hasMore
      listNextCursor.value = res.nextCursor
    } else {
      if (!can('api.12.062')) {
        listItems.value = []
        listHasMore.value = false
        listNextCursor.value = null
        listNotSupported.value = true
        return
      }
      const res = await listAiOperations({
        limit: 20,
        ...(cursor ? { cursor } : {}),
        ...(listStateFilter.value ? { state: listStateFilter.value } : {}),
      })
      listItems.value = res.items
      listHasMore.value = res.hasMore
      listNextCursor.value = res.nextCursor
    }
    listCurrentCursor.value = cursor
    if (opts.push) cursorStack.value.push(cursor)
    listLoadedOnce.value = true
  } catch (e) {
    listError.value = e
  } finally {
    listLoading.value = false
  }
}

function onListFilter() {
  cursorStack.value = []
  void loadList({ cursor: null })
}

function prevPage() {
  const prev = cursorStack.value.pop() ?? null
  void loadList({ cursor: prev })
}

function nextPage() {
  if (!listHasMore.value || !listNextCursor.value) return
  void loadList({ push: true, cursor: listNextCursor.value })
}

const selectedId = ref('')

// ---------------- 详情（093 优先；080+063 兜底） ----------------
const detailLoading = ref(false)
const detailError = ref<unknown | null>(null)
const detailRow = ref<AiRow | null>(null)
const detailSource = ref<'093' | '080'>('093')
const confirmChecked = ref(false)
const confirmSaving = ref(false)
const confirmError = ref<unknown | null>(null)
const confirmCompareRows = ref<Array<{ field: string; label: string; mine: string; theirs: string }>>([])
const confirmFeedbackKind = ref<'success' | 'partial' | ''>('')

const opRowVersion = computed<number | undefined>(() => {
  const d = detailRow.value
  if (!d) return undefined
  const v = Number(d.row_version)
  return Number.isSafeInteger(v) && v > 0 ? v : undefined
})

const previewObj = computed<Record<string, unknown>>(() => {
  const p = detailRow.value?.preview
  return p && typeof p === 'object' && !Array.isArray(p) ? (p as Record<string, unknown>) : {}
})

const previewItems = computed<AiRow[]>(() => {
  const arr = previewObj.value.items
  return Array.isArray(arr) ? (arr as AiRow[]) : []
})

const execItems = computed<AiRow[]>(() => {
  const d = detailRow.value
  if (!d) return []
  if (Array.isArray(d.items)) return d.items as AiRow[]
  return detailItems063.value
})
const detailItems063 = ref<AiRow[]>([])

const itemsSummary = computed(() => summarizeOperationItems(execItems.value))
const retryAvail = computed(() => operationRetryAvailability(detailRow.value, execItems.value, can))

const previewExpiresText = computed(() => formatAiDateTime(previewExpiresRaw.value))
const previewExpired = computed(() => {
  const raw = previewExpiresRaw.value
  if (typeof raw !== 'string' || !raw) return false
  const t = Date.parse(raw)
  return Number.isFinite(t) && t < Date.now()
})
const previewExpiresRaw = computed(() => previewObj.value.expires_at)

const previewMode = computed(() => String(previewObj.value.mode || ''))

const confirmGate = computed<{ allowed: boolean; reason: string }>(() => {
  const op = detailRow.value
  if (!op) return { allowed: false, reason: '未选择操作单' }
  if (!can('api.12.008')) return { allowed: false, reason: '当前账号缺少 api.12.008（本人确认执行）权限点' }
  if (String(op.initiated_by || '') && String(op.initiated_by) !== myAccountId.value) {
    return { allowed: false, reason: '仅操作单发起人本人可确认执行（非本人发起的记录仅供只读查看）' }
  }
  if (op.state !== 'confirming') {
    return { allowed: false, reason: `当前状态为「${stateLabel('operation', op.state)}」，仅「待本人确认（confirming）」可确认执行` }
  }
  if (previewMode.value !== 'confirm' && previewMode.value !== 'approve') {
    return { allowed: false, reason: `当前工具模式为 ${previewMode.value || '未知'}，服务端不支持直接确认执行（仅 confirm / approve 模式支持）` }
  }
  if (previewExpired.value) {
    return { allowed: false, reason: `预览快照已于 ${previewExpiresText.value} 过期（preview_expires_at 已过），请重新生成预览后再确认` }
  }
  if (!confirmChecked.value) {
    return { allowed: false, reason: '请先勾选「本人已核对并明确确认」复选框（未勾选时确认按钮禁用，服务端亦拒绝 confirmed=false）' }
  }
  return { allowed: true, reason: '' }
})

async function selectOperation(id: string, opts: { syncRoute?: boolean } = {}) {
  const rid = String(id || '').trim()
  if (!isUuid(rid)) return
  selectedId.value = rid
  detailLoading.value = true
  detailError.value = null
  detailRow.value = null
  confirmError.value = null
  confirmCompareRows.value = []
  confirmChecked.value = false
  confirmFeedbackKind.value = ''
  selectedItemIds.value = []
  try {
    let loaded: AiRow | null = null
    let source: '093' | '080' = '093'
    if (can('api.12.093')) {
      try {
        const res = await getMyOperationDetail(rid)
        loaded = res.row
        source = '093'
      } catch (e) {
        const info = describeAiError(e)
        if (!(info.status === 404 && can('api.12.080'))) throw e
      }
    }
    if (!loaded) {
      if (!can('api.12.080')) {
        throw { status: 403, code: 'FORBIDDEN', message: '当前账号无 api.12.093 / api.12.080 操作详情读取权限' }
      }
      const res = await getAiOperation(rid)
      loaded = { ...res.row, operation_id: res.row.id, tool_label: res.row.tool_id }
      source = '080'
      detailItems063.value = []
      if (can('api.12.063')) {
        try {
          const ir = await listAiOperationItems({ operation_id: rid, limit: 100 })
          detailItems063.value = ir.items
        } catch {
          detailItems063.value = []
        }
      }
    }
    detailRow.value = loaded
    detailSource.value = source
    if (opts.syncRoute !== false) {
      // AdminLayout <router-view :key="route.fullPath#..."> 在 query 变化时会整页卸载重挂载，清空 priorOperationId 等本地状态；
      // 深链地址镜像改用 history.replaceState（与 KnowledgeEntriesView 一致），刷新/复制链接仍可恢复 operation_id
      const params = new URLSearchParams(window.location.search)
      params.set('operation_id', rid)
      const qs = params.toString()
      window.history.replaceState(window.history.state ?? null, '', `${window.location.pathname}${qs ? `?${qs}` : ''}${window.location.hash}`)
    }
  } catch (e) {
    detailError.value = e
  } finally {
    detailLoading.value = false
  }
}

async function onConfirmExecute() {
  confirmError.value = null
  confirmCompareRows.value = []
  confirmFeedbackKind.value = ''
  if (!selectedId.value || !detailRow.value) return
  // 双重保护：未勾选显式确认时禁止前端发出 confirmed=true
  if (!confirmChecked.value) {
    confirmError.value = { status: 409, code: '12_008_CONFIRM_REQUIRED', message: '须由您显式勾选确认后才能提交执行（confirmed=false 不提交写入）' }
    return
  }
  const ver = opRowVersion.value
  if (!ver) {
    confirmError.value = { status: 0, code: 'LOCAL_VALIDATION', message: '未读取到当前操作单 row_version，请刷新详情后再试' }
    return
  }
  confirmSaving.value = true
  const prevState = String(detailRow.value.state || '')
  try {
    const res = await confirmAiOperation(selectedId.value, true, ver)
    const nextState = String(res.data.state || '')
    confirmChecked.value = false
    await selectOperation(selectedId.value, { syncRoute: false })
    confirmChecked.value = false
    if (nextState === 'partial' || nextState === 'failed' || nextState === 'invalid') {
      confirmFeedbackKind.value = 'partial'
      if (nextState !== 'partial') ElMessage.warning(`本次执行结果为「${nextState}」（原单未写入成功项或未执行），可仅勾选失败明细重试或重新预览`)
    } else if (nextState === 'reviewing' || nextState === 'success' || nextState === 'running' || nextState === 'confirming') {
      confirmFeedbackKind.value = 'success'
      ElMessage.success(nextState === 'reviewing' ? '已提交工作流审批（state=reviewing）' : '智能操作已确认并执行完成')
    } else {
      confirmFeedbackKind.value = 'partial'
      ElMessage.warning(`操作单执行后状态：${nextState || '—'}，请核对明细结果`)
    }
    void prevState
    void loadList({ cursor: listCurrentCursor.value })
  } catch (e) {
    const info = describeAiError(e)
    if (info.kind === 'preview_changed' || info.kind === 'confirm_required' || info.kind === 'stale_version') {
      // 008 预览失效/预检失败后端已将操作单置 invalid（终态）并清空待执行明细：必须重拉详情并禁用原单确认，禁止在原单重试
      const verOld = opRowVersion.value
      await selectOperation(selectedId.value, { syncRoute: false })
      confirmChecked.value = false
      confirmError.value = e
      if (info.kind === 'stale_version' && detailRow.value) {
        confirmCompareRows.value = aiStaleVersionCompare(e, { state: prevState, row_version: verOld }, { state: detailRow.value.state, row_version: detailRow.value.row_version })
      }
    } else {
      confirmError.value = e
    }
  } finally {
    confirmSaving.value = false
  }
}

async function refreshDetailKeepConfirmState() {
  confirmError.value = null
  confirmCompareRows.value = []
  if (!selectedId.value) return
  const saved = confirmChecked.value
  await selectOperation(selectedId.value, { syncRoute: false })
  confirmChecked.value = saved
}

// ---------------- 部分成功重试（009） ----------------
const selectedItemIds = ref<string[]>([])
const retrySaving = ref(false)
const retryError = ref<unknown | null>(null)
const priorOperationId = ref('')

function onSelectionChange(rows: AiRow[]) {
  selectedItemIds.value = rows.map((r) => String(r.id))
}

async function runRetry(allFailed = false) {
  retryError.value = null
  confirmError.value = null
  if (!selectedId.value || !detailRow.value) return
  if (!retryAvail.value.allowed) {
    retryError.value = new AiLocalValidationError(retryAvail.value.reason || '当前操作单不满足 009 重试前置条件', 'state')
    return
  }
  let ids: string[] = []
  try {
    // 86fdeae 契约：item_ids 必须显式非空（allFailed 也必须展开为全部 failed 明细 ID，绝不发空 body/省略字段）
    const rawIds = allFailed ? execItems.value.filter((it) => it.state === 'failed').map((it) => String(it.id)) : selectedItemIds.value
    ids = validateRetryItemIds(rawIds, execItems.value)
  } catch (e) {
    retryError.value = e
    return
  }
  const ver = opRowVersion.value
  if (!ver) {
    retryError.value = new AiLocalValidationError('缺少操作单 row_version，请刷新详情', 'row_version')
    return
  }
  const oldOpId = selectedId.value
  retrySaving.value = true
  try {
    const res = await retryAiOperation(oldOpId, ids, ver)
    const newOpId = String(res.data?.operation_id || '')
    if (!isUuid(newOpId)) throw new Error('服务端 009 响应未返回有效的新操作单 ID（operation_id）')
    confirmChecked.value = false
    selectedItemIds.value = []
    // 页面切到新操作单（009 返回新 operation_id、新 preview、row_version=1），原操作单保持不变
    await selectOperation(newOpId, { syncRoute: true })
    priorOperationId.value = oldOpId !== newOpId ? oldOpId : ''
    confirmChecked.value = false
    ElMessage.success('已生成新操作单并自动切换（009 返回新 operation_id 与新预览），请核对新预览后再次显式确认执行')
  } catch (e) {
    const curId = selectedId.value || oldOpId
    const prevSelected = [...selectedItemIds.value]
    if (curId) await selectOperation(curId, { syncRoute: false })
    selectedItemIds.value = prevSelected.filter((id) => execItems.value.some((it) => String(it.id) === id && it.state === 'failed'))
    retryError.value = e
  } finally {
    retrySaving.value = false
  }
}

// ---------------- 生成只读预览（007） ----------------
const previewFormOpen = ref(false)
const tools = ref<AiRow[]>([])
const calls = ref<AiRow[]>([])
const toolsLoading = ref(false)
const previewForm = reactive({
  call_id: '',
  tool_id: '',
  resource: 'crm_opportunity',
  objectIdsText: '',
  changeValue: '',
  expectedVersion: '',
  specValues: {} as Record<string, string>,
})

function fmtVal(v: unknown): string {
  if (v === null || v === undefined) return '（空）'
  if (typeof v === 'object') return JSON.stringify(v)
  return String(v)
}
const previewErrors = ref<Record<string, string>>({})
const previewSaving = ref(false)
const previewError = ref<unknown | null>(null)

const selectedTool = computed(() => tools.value.find((t) => String(t.id) === previewForm.tool_id) || null)
const selectedToolSpec = computed(() => parseToolSpecFields(selectedTool.value?.input_spec))
const toolGate = computed(() => {
  const t = selectedTool.value
  if (!t) return { allowed: true, reason: '请从下方选择已登记工具，或直接输入 tool_id（选择工具后可自动带出方法、输入规范与硬禁校验）' }
  const check = toolBindCheck(t)
  if (!check.allowed) return { allowed: false, reason: `硬禁工具禁用：${check.reason}` }
  if (t.enabled !== true) return { allowed: false, reason: '该工具当前为未启用状态（enabled=false），服务端拒绝预览（007_TOOL_FORBIDDEN）' }
  return { allowed: true, reason: '' }
})

function onToolSelect(val: string) {
  previewForm.tool_id = val
  const t = tools.value.find((x) => String(x.id) === val)
  if (t) {
    const m = String(t.method || '')
    if (m.startsWith('crm.opportunity')) previewForm.resource = 'crm_opportunity'
    else if (m.startsWith('crm.contact')) previewForm.resource = 'crm_contact'
    else if (m.startsWith('crm.intent')) previewForm.resource = 'crm_intent'
  }
}

function isToolOptionDisabled(t: AiRow): boolean {
  const c = toolBindCheck(t)
  return !c.allowed || t.enabled !== true
}

async function loadPreviewRefs() {
  toolsLoading.value = true
  const tasks: Promise<unknown>[] = []
  if (can('api.12.056')) {
    tasks.push(listAiTools({ limit: 100 }).then((r) => { tools.value = r.items }).catch(() => { tools.value = [] }))
  }
  if (can('api.12.060')) {
    tasks.push(listAiCalls({ limit: 50 }).then((r) => { calls.value = r.items }).catch(() => { calls.value = [] }))
  }
  await Promise.all(tasks)
  toolsLoading.value = false
}

async function submitPreview() {
  previewError.value = null
  previewErrors.value = {}
  if (!isUuid(previewForm.call_id.trim())) {
    previewErrors.value.call_id = '请填写有效的调用 ID（call_id，UUID）'
  }
  if (!isUuid(previewForm.tool_id.trim())) {
    previewErrors.value.tool_id = '请选择或填写有效的工具 ID（tool_id，UUID）'
  }
  if (selectedTool.value && !toolGate.value.allowed && (selectedTool.value.method || toolBindCheck(selectedTool.value).allowed === false)) {
    if (!toolBindCheck(selectedTool.value).allowed) {
      previewErrors.value.tool_id = toolGate.value.reason
    }
  }
  const built = buildPreviewInput({
    resource: previewForm.resource,
    objectIdsText: previewForm.objectIdsText,
    changeValue: previewForm.changeValue,
    expectedVersion: previewForm.expectedVersion,
    specValues: previewForm.specValues,
  }, selectedTool.value)
  Object.assign(previewErrors.value, built.errors)
  if (Object.keys(previewErrors.value).length) {
    previewError.value = { status: 0, code: 'LOCAL_VALIDATION', message: Object.values(previewErrors.value)[0] }
    return
  }
  previewSaving.value = true
  try {
    const res = await previewAiOperation({
      call_id: previewForm.call_id.trim(),
      tool_id: previewForm.tool_id.trim(),
      input: built.input,
    })
    const opId = String(res.data.operation_id || res.data.id || '')
    ElMessage.success(res.data.approval_required ? '只读预览已生成（该工具确认后将走工作流审批）' : '只读预览已生成，状态为待本人确认（confirming）')
    if (listTab.value === 'mine') await loadList({ cursor: null })
    if (isUuid(opId)) await selectOperation(opId)
  } catch (e) {
    // 保留全部预览表单输入（对象 ID、变更内容、入参）
    previewError.value = e
  } finally {
    previewSaving.value = false
  }
}

const localToolMismatchNote = computed(() => {
  if (!previewForm.tool_id.trim()) return ''
  if (selectedTool.value) return `已选工具：method=${String(selectedTool.value.method)} · mode=${String(selectedTool.value.mode)} · permission=${String(selectedTool.value.permission)}`
  if (tools.value.length) return '手动输入了未在列表中的 tool_id，预览时按手动 ID 提交（如非登记工具将返回 422）'
  return `未加载工具列表（无 api.12.056 权限时可手动输入 tool_id）。常用已登记方法参考：${REGISTERED_TOOL_METHODS.slice(0, 4).join('、')}`
})

watch(
  () => [route.params.id, route.query.operation_id] as const,
  ([paramId, qId]) => {
    const target = String(paramId || qId || '').trim()
    if (isUuid(target) && target !== selectedId.value) void selectOperation(target, { syncRoute: false })
  },
)

onMounted(() => {
  void loadPreviewRefs()
  void loadList({ cursor: null })
  const initId = String(route.params.id || route.query.operation_id || '').trim()
  if (isUuid(initId)) void selectOperation(initId, { syncRoute: false })
})
</script>

<template>
  <div class="page-container op-confirm-page" data-test="ui-12-08-page">
    <h1 style="margin: 0; font-size: 24px">智能操作确认与结果</h1>
    <p style="margin: 6px 0 0; color: var(--el-text-color-secondary); font-size: 13px">
      <el-tag size="small" effect="plain">UI-12-08</el-tag>
      API-12-007 / 008 / 009 / 062 / 063 / 080 / 092 / 093 · 显式确认后才写入；confirmed=false 服务端拒绝且不改原单
    </p>

    <el-alert type="info" :closable="false" show-icon style="margin-top: 12px" data-test="op-principle-banner">
      <template #title>显式确认原则 · 界面禁用硬禁工具 · 结果未知禁止盲目重发</template>
      <div>工具预览仅生成只读快照（有效期以 preview.expires_at 为准）；必须逐项核对前后值并勾选本人确认后才能执行。硬禁方法（审批决定、资金/退款、改金额、授权、成交确认等）在工具选择与预览生成中直接禁用，任何审批结果均不可豁免。</div>
    </el-alert>

    <div class="op-layout">
      <!-- 左栏：列表 + 生成预览 -->
      <aside class="op-side">
        <el-card shadow="never">
          <template #header>
            <div style="display: flex; justify-content: space-between; align-items: center">
              <b>操作单列表</b>
              <el-button link size="small" :loading="listLoading" data-test="op-list-refresh" @click="loadList({ cursor: listCurrentCursor })">刷新</el-button>
            </div>
          </template>
          <el-tabs v-model="listTab" @tab-change="onListFilter">
            <el-tab-pane label="我的操作（092）" name="mine" />
            <el-tab-pane label="操作台账（062）" name="all" />
          </el-tabs>
          <div style="display: flex; gap: 6px; margin-bottom: 8px">
            <el-select v-model="listStateFilter" clearable size="small" placeholder="状态筛选（英文枚举）" style="flex: 1" data-test="op-list-state-filter" @change="onListFilter">
              <el-option v-for="s in operationStateOptions" :key="s.value" :label="`${s.label}（${s.value}）`" :value="s.value" />
            </el-select>
          </div>
          <AiErrorAlert
            v-if="listError"
            :error="listError"
            :show-actions="false"
            @close="listError = null"
          />
          <div v-else-if="listNotSupported" class="op-empty-hint" data-test="op-list-perm-hint">
            本人历史操作单列表功能所需权限未授予，可切换「操作台账」或按 operation_id 打开详情。
          </div>
          <template v-else>
            <div v-loading="listLoading">
              <el-empty
                v-if="listLoadedOnce && !listItems.length"
                :image-size="60"
                :description="listStateFilter ? '当前状态筛选下暂无操作单，可重置筛选' : '您暂无智能操作申请'"
                data-test="op-list-empty"
              >
                <template #description>
                  <div>
                    {{ listStateFilter ? '当前筛选条件下暂无操作单' : (listTab === 'mine' ? '您暂无智能操作申请' : '当前台账暂无操作记录') }}
                    <p class="hint-sm">受控操作可在智能会话中由助手生成预览，也可点击下方「生成只读预览」发起。</p>
                  </div>
                </template>
                <el-button size="small" type="primary" plain data-test="op-go-workspace" @click="router.push('/ai/workspace')">前往智能工作区</el-button>
                <el-button v-if="listStateFilter" size="small" @click="listStateFilter = ''; onListFilter()">重置筛选</el-button>
              </el-empty>
              <ul class="op-list" data-test="op-list">
                <li
                  v-for="it in listItems"
                  :key="String(it.operation_id || it.id)"
                  class="op-list__item"
                  :class="{ active: String(it.operation_id || it.id) === selectedId }"
                  @click="selectOperation(String(it.operation_id || it.id))"
                >
                  <div style="display: flex; justify-content: space-between; align-items: center">
                    <el-tag size="small" :type="it.state === 'success' ? 'success' : it.state === 'partial' || it.state === 'unknown' ? 'warning' : 'primary'" effect="plain">
                      {{ stateLabel('operation', it.state) }}
                    </el-tag>
                    <small class="mono">{{ String(it.row_version ?? '—') }}</small>
                  </div>
                  <div class="mono op-list__id">{{ shortId(it.operation_id || it.id) }} · {{ String(it.tool_code || shortId(it.tool_id)) }}</div>
                  <small class="muted">{{ formatAiDateTime(it.updated_at || it.created_at) }}</small>
                </li>
              </ul>
            </div>
            <div style="display: flex; justify-content: space-between; margin-top: 10px">
              <el-button size="small" :disabled="!cursorStack.length || listLoading" @click="prevPage">上一页</el-button>
              <el-button size="small" :disabled="!listHasMore || listLoading" data-test="op-list-next" @click="nextPage">下一页</el-button>
            </div>
          </template>
        </el-card>

        <el-card shadow="never" style="margin-top: 12px">
          <template #header>
            <div style="display: flex; justify-content: space-between; align-items: center">
              <b>生成只读预览（007）</b>
              <el-button link size="small" data-test="op-preview-toggle" @click="previewFormOpen = !previewFormOpen">{{ previewFormOpen ? '收起' : '展开' }}</el-button>
            </div>
          </template>
          <div v-if="previewFormOpen" data-test="op-preview-form">
            <AiErrorAlert
              v-if="previewError"
              :error="previewError"
              :show-actions="false"
              style="margin-bottom: 8px"
              @close="previewError = null"
            />
            <el-form label-position="top" size="small" @submit.prevent>
              <el-form-item label="调用 ID（call_id，须为已存在的 ai_call）" :error="previewErrors.call_id">
                <el-select
                  v-if="calls.length"
                  v-model="previewForm.call_id"
                  filterable
                  allow-create
                  clearable
                  placeholder="选择已有模型调用记录或粘贴 call_id"
                  style="width: 100%"
                  data-test="op-call-select"
                >
                  <el-option v-for="c in calls" :key="String(c.id)" :label="`${shortId(c.id)} · ${stateLabel('call', c.state)}`" :value="String(c.id)" />
                </el-select>
                <el-input v-else v-model="previewForm.call_id" placeholder="粘贴 ai_call 调用 UUID" data-test="op-call-input" />
              </el-form-item>
              <el-form-item label="受控工具（硬禁与停用工具已禁用选择）" :error="previewErrors.tool_id">
                <el-select
                  :model-value="previewForm.tool_id"
                  filterable
                  allow-create
                  clearable
                  placeholder="选择工具（自动带出 method/input_spec）或输入 tool_id"
                  style="width: 100%"
                  data-test="op-tool-select"
                  @update:model-value="(v: string) => onToolSelect(v || '')"
                >
                  <el-option
                    v-for="t in tools"
                    :key="String(t.id)"
                    :label="`${String(t.code)} · ${String(t.method)}（${stateLabel('mode', t.mode)}）${isToolOptionDisabled(t) ? ' · 禁用' : ''}`"
                    :value="String(t.id)"
                    :disabled="isToolOptionDisabled(t)"
                  />
                </el-select>
                <small class="hint-sm" data-test="op-tool-meta">{{ localToolMismatchNote }}</small>
                <div v-if="selectedTool && !toolGate.allowed" class="forbid-inline" data-test="op-tool-hard-forbidden">{{ toolGate.reason }}</div>
              </el-form-item>
              <el-form-item label="目标业务资源（白名单）" :error="previewErrors.resource">
                <el-select v-model="previewForm.resource" style="width: 100%" data-test="op-resource-select">
                  <el-option v-for="(spec, key) in PREVIEW_TARGET_SPECS" :key="key" :label="spec.label" :value="key" />
                </el-select>
              </el-form-item>
              <el-form-item label="目标对象 UUID（多个以逗号或换行分隔，1–100 个）" :error="previewErrors.object_ids">
                <el-input v-model="previewForm.objectIdsText" type="textarea" :rows="2" placeholder="原单 UUID" data-test="op-object-ids-input" />
              </el-form-item>
              <el-form-item :label="`变更后的${PREVIEW_TARGET_SPECS[previewForm.resource]?.columnLabel || '备注'}内容（≤2000 字）`" :error="previewErrors.changeValue">
                <el-input v-model="previewForm.changeValue" type="textarea" :rows="2" maxlength="2000" data-test="op-change-value-input" />
              </el-form-item>
              <el-form-item label="期望原单版本 expected_version（选填，不匹配返回版本错误）" :error="previewErrors.expectedVersion">
                <el-input v-model="previewForm.expectedVersion" placeholder="留空则由服务端读取当前 row_version" data-test="op-expected-version" />
              </el-form-item>
              <template v-if="selectedToolSpec.fields.length">
                <el-divider content-position="left">工具入参规范（input_spec）</el-divider>
                <el-form-item
                  v-for="f in selectedToolSpec.fields"
                  :key="f.name"
                  :label="`${f.name}（${f.type}）${selectedToolSpec.required.includes(f.name) ? ' *' : ''}`"
                  :error="previewErrors[`spec_${f.name}`]"
                >
                  <el-input v-model="previewForm.specValues[f.name]" :placeholder="f.description || f.type" />
                </el-form-item>
              </template>
              <el-button
                type="primary"
                style="width: 100%"
                :loading="previewSaving"
                :disabled="!can('api.12.007') || Boolean(selectedTool && !toolBindCheck(selectedTool).allowed)"
                data-test="op-preview-submit"
                @click="submitPreview"
              >{{ can('api.12.007') ? '生成只读预览（007）' : '缺少 api.12.007 权限' }}</el-button>
            </el-form>
          </div>
        </el-card>
      </aside>

      <!-- 右侧：详情与确认区 -->
      <section class="op-main" data-test="op-detail-area">
        <div style="display: flex; gap: 8px; margin-bottom: 12px; align-items: center">
          <el-input v-model="selectedId" placeholder="按 operation_id 直接打开（支持 /ai/operations 深链）" clearable style="max-width: 460px" data-test="op-detail-id-input" @keyup.enter="selectOperation(selectedId)" />
          <el-button type="primary" plain data-test="op-detail-open-btn" @click="selectOperation(selectedId)">打开详情</el-button>
        </div>

        <el-empty v-if="!detailRow && !detailLoading && !detailError" :image-size="90" description="请从左侧选择一张操作单查看前后值对比，或输入 operation_id 打开详情" />
        <AiErrorAlert v-if="detailError" :error="detailError" style="margin-bottom: 12px" @retry="selectOperation(selectedId)" @close="detailError = null" />

        <el-card v-if="detailRow" v-loading="detailLoading" shadow="never" data-test="op-detail-card">
          <template #header>
            <div class="op-detail-head">
              <div>
                <b>操作单 {{ shortId(detailRow.operation_id || detailRow.id) }}</b>
                <el-tag style="margin-left: 8px" size="small" :type="detailRow.state === 'success' ? 'success' : detailRow.state === 'partial' || detailRow.state === 'unknown' ? 'warning' : 'primary'" data-test="op-detail-state-tag">
                  {{ stateLabel('operation', detailRow.state) }}（{{ detailRow.state }}）
                </el-tag>
                <el-tag size="small" type="info" effect="plain" style="margin-left: 6px">{{ detailSource === '093' ? '本人详情 093' : '详情 080' }}</el-tag>
              </div>
              <div class="mono">row_version = {{ detailRow.row_version }}（If-Match）</div>
            </div>
          </template>

          <el-descriptions :column="2" border size="small" style="margin-bottom: 12px">
            <el-descriptions-item label="工具 / method">{{ String(detailRow.tool_label || detailRow.tool_id) }} <span class="mono">{{ previewObj.method || '' }}</span></el-descriptions-item>
            <el-descriptions-item label="执行模式 mode">{{ stateLabel('mode', previewObj.mode) }}（{{ previewObj.mode }}）</el-descriptions-item>
            <el-descriptions-item label="对象数量 count">{{ String(previewObj.count ?? previewItems.length) }} 项</el-descriptions-item>
            <el-descriptions-item label="预览有效期">
              <span :style="{ color: previewExpired ? 'var(--el-color-danger)' : '' }">{{ previewExpiresText }}</span>
              <el-tag v-if="previewExpired" size="small" type="danger" style="margin-left: 6px">已过期</el-tag>
            </el-descriptions-item>
            <el-descriptions-item label="发起人 initiated_by">{{ String(detailRow.initiated_by || '—') }}</el-descriptions-item>
            <el-descriptions-item label="审批单 approval_id">{{ String(detailRow.approval_id || '—（confirm 模式无需审批单）') }}</el-descriptions-item>
          </el-descriptions>

          <el-alert
            v-if="confirmFeedbackKind === 'partial'"
            type="warning"
            :closable="false"
            show-icon
            style="margin-bottom: 10px"
            data-test="op-partial-banner"
            :title="`部分成功（partial）：${itemsSummary.text}。成功项不会重复写入，仅可对明确失败的明细项发起重试预览。`"
          />
          <el-alert
            v-else-if="confirmFeedbackKind === 'success'"
            type="success"
            :closable="false"
            show-icon
            style="margin-bottom: 10px"
            :title="`执行结果汇总：${itemsSummary.text}`"
          />

          <AiErrorAlert
            v-if="confirmError"
            :error="confirmError"
            style="margin-bottom: 12px"
            :compare-rows="confirmCompareRows.length ? confirmCompareRows : undefined"
            :can-open-quota="false"
            data-test="op-confirm-error"
            @refresh="refreshDetailKeepConfirmState"
            @close="confirmError = null"
          />

          <h3 class="sec-title">一、只读预览前后值对比（preview.items，服务端原值）</h3>
          <el-table :data="previewItems" border size="small" style="width: 100%; margin-bottom: 16px" data-test="op-preview-items-table">
            <el-table-column type="index" label="#" width="50" />
            <el-table-column prop="resource" label="资源" width="140" />
            <el-table-column prop="object_id" label="对象 UUID" min-width="230">
              <template #default="{ row }"><span class="mono">{{ row.object_id }}</span></template>
            </el-table-column>
            <el-table-column label="基线版本" width="90">
              <template #default="{ row }">{{ row.expected_version }}</template>
            </el-table-column>
            <el-table-column label="变更前 before" min-width="180">
              <template #default="{ row }"><pre class="val-pre">{{ fmtVal(row.before) }}</pre></template>
            </el-table-column>
            <el-table-column label="变更后 after" min-width="180">
              <template #default="{ row }"><pre class="val-pre after-pre">{{ fmtVal(row.after) }}</pre></template>
            </el-table-column>
          </el-table>

          <h3 class="sec-title">二、执行明细与逐项结果（items）</h3>
          <div class="sum-bar" data-test="op-items-summary">{{ itemsSummary.text }}</div>
          <el-table
            :data="execItems"
            border
            size="small"
            style="width: 100%; margin-bottom: 12px"
            row-key="id"
            data-test="op-exec-items-table"
            @selection-change="onSelectionChange"
          >
            <el-table-column
              type="selection"
              width="46"
              :selectable="(row: AiRow) => row.state === 'failed'"
            />
            <el-table-column prop="seq" label="seq" width="60" />
            <el-table-column prop="object_id" label="对象 UUID" min-width="210">
              <template #default="{ row }"><span class="mono">{{ row.object_id }}</span></template>
            </el-table-column>
            <el-table-column label="状态" width="120">
              <template #default="{ row }">
                <el-tag size="small" :type="row.state === 'done' || row.state === 'success' ? 'success' : row.state === 'failed' ? 'danger' : row.state === 'unknown' ? 'warning' : 'info'">
                  {{ stateLabel('operationItem', row.state) }}
                </el-tag>
              </template>
            </el-table-column>
            <el-table-column label="期望版本" width="90">
              <template #default="{ row }">{{ row.expected_version }}</template>
            </el-table-column>
            <el-table-column label="失败原因 / 结果标识" min-width="220">
              <template #default="{ row }">
                <span v-if="row.reason">{{ row.reason }}</span>
                <span v-else class="mono">{{ row.result_ref || '—' }}</span>
              </template>
            </el-table-column>
          </el-table>

          <!-- 确认执行卡 -->
          <div class="confirm-box" data-test="op-confirm-box">
            <div class="confirm-box__title"><b>三、本人明确确认（008）</b></div>
            <p class="hint-text">确认后服务端将按预览快照执行写入，<b>不可撤销、不可由他人代点</b>；confirmed=false 时服务端返回 <code>409 12_008_CONFIRM_REQUIRED</code> 且原单零改动。</p>
            <el-checkbox v-model="confirmChecked" size="large" data-test="op-confirm-checkbox">
              本人已逐项核对上述目标对象、变更前后值与版本号，明确确认执行本次智能操作
            </el-checkbox>
            <p v-if="confirmGate.reason && !confirmGate.allowed" class="gate-reason" data-test="op-confirm-gate-reason">{{ confirmGate.reason }}</p>
            <div style="margin-top: 10px; display: flex; gap: 8px; flex-wrap: wrap">
              <el-button
                type="primary"
                size="large"
                :loading="confirmSaving"
                :disabled="!confirmGate.allowed"
                data-test="op-confirm-btn"
                @click="onConfirmExecute"
              >确认并执行（008）</el-button>
              <el-button size="large" @click="selectOperation(selectedId, { syncRoute: false })">刷新详情与版本</el-button>
            </div>
          </div>

          <!-- 部分成功重试卡 -->
          <div class="retry-box" data-test="op-retry-box">
            <div><b>四、失败明细重试（009）</b></div>
            <p class="hint-text">仅「部分成功（partial）」或「失败（failed）」汇总状态可重试 state=failed 的明细项（item_ids 显式非空且只能含 failed 项，混入 success/unknown/pending 将整单 422 ITEM_UNCERTAIN）；「结果未知」项须先人工核实原单，绝不盲目重发。009 不修改原单，而是生成带新预览的新操作单（新 operation_id，state=confirming，需再次走上方 008 显式确认）。</p>
            <p v-if="priorOperationId" class="hint-text" style="color: var(--el-color-primary)" data-test="op-retry-switched-banner">
              已切换至新操作单 <code>{{ selectedId }}</code>（由失败明细重试生成；原操作单 <code>{{ priorOperationId }}</code> 保持不变，下方确认将作用于新操作单）。
            </p>
            <AiErrorAlert v-if="retryError" :error="retryError" :show-actions="false" style="margin: 8px 0" @close="retryError = null" />
            <p v-if="!retryAvail.allowed" class="gate-reason" data-test="op-retry-disabled-reason">{{ retryAvail.reason }}</p>
            <div style="display: flex; gap: 8px; margin-top: 8px; flex-wrap: wrap">
              <el-button
                type="warning"
                plain
                :loading="retrySaving"
                :disabled="!retryAvail.allowed || !selectedItemIds.length"
                data-test="op-retry-selected-btn"
                @click="runRetry(false)"
              >重试勾选失败项（已选 {{ selectedItemIds.length }}）</el-button>
              <el-button
                plain
                type="warning"
                :loading="retrySaving"
                :disabled="!retryAvail.allowed"
                data-test="op-retry-all-failed-btn"
                @click="runRetry(true)"
              >重试全部失败项</el-button>
            </div>
          </div>
        </el-card>
      </section>
    </div>
  </div>
</template>

<style scoped>
.op-layout { display: grid; grid-template-columns: 360px minmax(0, 1fr); gap: 14px; margin-top: 14px; align-items: start; }
.hint-sm { font-size: 12px; color: var(--el-text-color-secondary); line-height: 1.5; display: block; margin-top: 4px; }
.hint-text { font-size: 13px; color: var(--el-text-color-secondary); line-height: 1.6; margin: 6px 0; }
.muted { color: var(--el-text-color-secondary); font-size: 12px; }
.mono { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 12px; }
.op-list { list-style: none; margin: 0; padding: 0; }
.op-list__item { border: 1px solid var(--el-border-color-lighter); border-radius: 6px; padding: 8px 10px; margin-bottom: 6px; cursor: pointer; }
.op-list__item:hover, .op-list__item.active { border-color: var(--el-color-primary); background: var(--el-color-primary-light-9); }
.op-list__id { margin: 4px 0 2px; color: var(--el-text-color-primary); }
.op-empty-hint { font-size: 12px; color: var(--el-text-color-secondary); padding: 10px 0; }
.op-detail-head { display: flex; justify-content: space-between; flex-wrap: wrap; gap: 8px; align-items: center; }
.sec-title { font-size: 15px; margin: 14px 0 8px; }
.val-pre { margin: 0; white-space: pre-wrap; word-break: break-all; font-family: inherit; font-size: 12px; }
.after-pre { color: var(--el-color-primary); font-weight: 600; }
.sum-bar { padding: 8px 10px; background: var(--el-fill-color-light); border-radius: 6px; font-size: 13px; margin-bottom: 8px; }
.confirm-box { border: 1px solid var(--el-color-primary-light-5); background: var(--el-color-primary-light-9); border-radius: 8px; padding: 12px 14px; margin-bottom: 14px; }
.retry-box { border: 1px dashed var(--el-border-color); border-radius: 8px; padding: 12px 14px; }
.gate-reason { font-size: 12px; color: var(--el-color-warning); margin: 6px 0 0; }
.forbid-inline { font-size: 12px; color: var(--el-color-danger); margin-top: 4px; }
@media (max-width: 1100px) {
  .op-layout { grid-template-columns: 1fr; }
}
</style>
