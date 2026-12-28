<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import {
  createWfTemplate,
  createWfVersion,
  disableWfTemplate,
  disableWfVersion,
  enableWfTemplate,
  getWfEdge,
  getWfNode,
  getWfTemplate,
  getWfVersion,
  getWfVersionEditor,
  listWfEdges,
  listWfNodes,
  listWfTemplates,
  listWfVersions,
  pauseWfVersion,
  resumeWfVersion,
} from '@/lib/apiWorkflow'
import {
  APPROVAL_RESOURCE_SPECS,
  CONDITION_OPERATORS,
  WF_NODE_KIND_LABELS,
  WF_NODE_KINDS,
  WF_VERSION_STATE_META,
  WF_VOTE_MODES,
  WF_VOTE_MODE_LABELS,
  WF_PERMISSIONS,
  metaOf,
  wfPerm,
} from '@/lib/workflowCatalog'
import {
  WF_FIELD_MODE_LABELS,
  WF_FIELD_MODE_VALUES,
  buildCreateVersionBody,
  cleanNodeFieldModes,
  cursorNavCanPrev,
  cursorNavInit,
  cursorNavNext,
  cursorNavPrev,
  cursorNavReset,
  declaredFormFieldCodes,
  defaultEdgeDraft,
  defaultGraphDraft,
  defaultNodeDraft,
  describeWfError,
  formatDateTime,
  graphDraftFromEditorPayload,
  isStaleVersionError,
  isUuid,
  shortUuid,
  validateWfGraph,
  type GraphValidationResult,
  type WfGraphDraft,
} from '@/lib/workflowRules'
import WfErrorAlert from '@/components/workflow/WfErrorAlert.vue'
import WfTag from '@/components/workflow/WfTag.vue'
import WfSmPanel from '@/components/workflow/WfSmPanel.vue'
import EmployeeSelect from '@/components/workflow/EmployeeSelect.vue'

interface TplRow {
  id: string
  code: string
  name: string
  resource: string
  action: string
  active: boolean
  owner_id: string
  row_version: number
  created_at?: string
  [key: string]: unknown
}

interface VerRow {
  id: string
  template_id: string
  revision: number
  state: string
  priority: number
  owner_id: string
  starts_at?: string
  ends_at?: string
  row_version: number
  [key: string]: unknown
}

const session = useSessionStore()
const router = useRouter()
const route = useRoute()
const can = (code: string) => session.can(code)

// ---------- 模板列表（022） ----------
const listFilters = reactive({ code: '', resource: '', action: '', active: '' as '' | 'true' | 'false', owner_id: '' })
const limit = ref(20)
const listLoading = ref(false)
const listError = ref<unknown>(null)
const templates = ref<TplRow[]>([])
const listHasMore = ref(false)
const listCursor = ref<string | null>(null)
let nav = cursorNavInit()
const navVersion = ref(0)
const canPrev = computed(() => (navVersion.value >= 0 && cursorNavCanPrev(nav)))

async function loadTemplates(resetPage = false) {
  if (!can(wfPerm(22))) {
    listError.value = null
    return
  }
  if (resetPage) {
    nav = cursorNavReset()
    listCursor.value = null
    navVersion.value++
  }
  listLoading.value = true
  listError.value = null
  try {
    const filters: Record<string, unknown> = {}
    if (listFilters.code.trim()) filters.code = listFilters.code.trim()
    if (listFilters.resource) filters.resource = listFilters.resource
    if (listFilters.action.trim()) filters.action = listFilters.action.trim()
    if (listFilters.active) filters.active = listFilters.active === 'true'
    if (listFilters.owner_id.trim()) filters.owner_id = listFilters.owner_id.trim()
    const res = await listWfTemplates(filters, { limit: limit.value, cursor: listCursor.value })
    templates.value = res.items as TplRow[]
    listHasMore.value = res.hasMore
    listCursor.value = res.nextCursor
  } catch (e) {
    listError.value = e
  } finally {
    listLoading.value = false
  }
}

function pageNext() {
  if (!listHasMore.value || !listCursor.value) return
  nav = cursorNavNext(nav, listCursor.value)
  navVersion.value++
  void loadTemplates(false)
}
function pagePrev() {
  nav = cursorNavPrev(nav)
  navVersion.value++
  void loadTemplates(false)
}

// ---------- 选中模板详情（036）与版本列表（023） ----------
const selectedTemplate = ref<TplRow | null>(null)
const tplDetailLoading = ref(false)
const tplDetailError = ref<unknown>(null)

const versionFilters = reactive({ state: '' })
const versions = ref<VerRow[]>([])
const verLoading = ref(false)
const verError = ref<unknown>(null)
const verHasMore = ref(false)
const verCursor = ref<string | null>(null)
let verNav = cursorNavInit()
const verNavTick = ref(0)
const verCanPrev = computed(() => (verNavTick.value >= 0 && cursorNavCanPrev(verNav)))

async function selectTemplate(row: TplRow) {
  selectedTemplate.value = row
  tplDetailError.value = null
  selectedVersion.value = null
  nodes.value = []
  edges.value = []
  verNav = cursorNavReset()
  verCursor.value = null
  verNavTick.value++
  await Promise.all([refreshSelectedTemplateDetail(), loadVersions(true)])
}

async function refreshSelectedTemplateDetail() {
  const t = selectedTemplate.value
  if (!t) return
  tplDetailLoading.value = true
  try {
    if (can(wfPerm(36))) {
      const res = await getWfTemplate(t.id)
      selectedTemplate.value = res.data as TplRow
    }
  } catch (e) {
    tplDetailError.value = e
  } finally {
    tplDetailLoading.value = false
  }
}

async function loadVersions(resetPage = false) {
  const t = selectedTemplate.value
  if (!t) return
  if (!can(wfPerm(23))) return
  if (resetPage) {
    verNav = cursorNavReset()
    verCursor.value = null
    verNavTick.value++
  }
  verLoading.value = true
  verError.value = null
  try {
    const res = await listWfVersions({ template_id: t.id, ...(versionFilters.state ? { state: versionFilters.state } : {}) }, { limit: 20, cursor: verCursor.value })
    versions.value = res.items as VerRow[]
    verHasMore.value = res.hasMore
    verCursor.value = res.nextCursor
  } catch (e) {
    verError.value = e
  } finally {
    verLoading.value = false
  }
}

function verPageNext() {
  if (!verHasMore.value || !verCursor.value) return
  verNav = cursorNavNext(verNav, verCursor.value)
  verNavTick.value++
  void loadVersions(false)
}
function verPagePrev() {
  verNav = cursorNavPrev(verNav)
  verNavTick.value++
  void loadVersions(false)
}

// ---------- 版本详情（037）、节点（024/038）、连线（025/039）、编辑器（051） ----------
const selectedVersion = ref<VerRow | null>(null)
const verDetail = ref<Record<string, unknown> | null>(null)
const nodes = ref<Array<Record<string, unknown>>>([])
const edges = ref<Array<Record<string, unknown>>>([])
const verDetailLoading = ref(false)
const verDetailError = ref<unknown>(null)
const nodeRecordError = ref<unknown>(null)
const recordDrawerVisible = ref(false)
const recordDrawerTitle = ref('')
const recordDrawerData = ref<Record<string, unknown> | null>(null)

async function selectVersion(v: VerRow) {
  selectedVersion.value = v
  verDetail.value = null
  verDetailError.value = null
  verDetailLoading.value = true
  try {
    if (can(wfPerm(37))) {
      const d = await getWfVersion(v.id)
      verDetail.value = d.data
      const rv = (d.data as Record<string, unknown>).row_version
      if (typeof rv === 'number') {
        selectedVersion.value = { ...v, row_version: rv }
        versions.value = versions.value.map((x) => (x.id === v.id ? { ...x, row_version: rv } : x))
      }
    } else {
      verDetail.value = { ...v }
    }
    await Promise.all([loadNodesAndEdges(v.id)])
  } catch (e) {
    verDetailError.value = e
  } finally {
    verDetailLoading.value = false
  }
}

async function loadNodesAndEdges(versionId: string) {
  if (!can(wfPerm(24))) {
    nodes.value = []
  } else {
    try {
      const res = await listWfNodes({ version_id: versionId }, { limit: 100 })
      nodes.value = res.items
    } catch (e) {
      verDetailError.value = e
    }
  }
  edges.value = []
  if (can(wfPerm(25))) {
    try {
      const res = await listWfEdges({}, { limit: 100 })
      const nodeIds = new Set(nodes.value.map((n) => String(n.id)))
      edges.value = nodeIds.size > 0 ? res.items.filter((e) => nodeIds.has(String(e.from_id))) : res.items
    } catch (e) {
      verDetailError.value = e
    }
  }
}

async function openNodeDetail(row: Record<string, unknown>) {
  if (!can(wfPerm(38))) return
  nodeRecordError.value = null
  try {
    const res = await getWfNode(String(row.id))
    recordDrawerTitle.value = `节点详情（API-10-038 · ${String(row.code || '')}）`
    recordDrawerData.value = res.data
    recordDrawerVisible.value = true
  } catch (e) {
    nodeRecordError.value = e
  }
}

async function openEdgeDetail(row: Record<string, unknown>) {
  if (!can(wfPerm(39))) return
  nodeRecordError.value = null
  try {
    const res = await getWfEdge(String(row.id))
    recordDrawerTitle.value = `连线详情（API-10-039 · ${shortUuid(row.from_id)} → ${shortUuid(row.to_id)}）`
    recordDrawerData.value = res.data
    recordDrawerVisible.value = true
  } catch (e) {
    nodeRecordError.value = e
  }
}

// ---------- 无列表权限时的按 ID 操作降级（如 wf_supervisor 仅有 015–019 权限） ----------
const directIds = reactive({ templateId: '', versionId: '', templateRv: undefined as number | undefined, versionRv: undefined as number | undefined })

function askDirectStateAction(kind: '015' | '016' | '017' | '018' | '019') {
  const isTpl = kind === '015' || kind === '016'
  const id = (isTpl ? directIds.templateId : directIds.versionId).trim()
  const rv = isTpl ? directIds.templateRv : directIds.versionRv
  if (!isUuid(id)) {
    ElMessage.warning(`请输入有效的${isTpl ? '模板' : '版本'} UUID`)
    return
  }
  if (typeof rv !== 'number' || !Number.isSafeInteger(rv) || rv < 1) {
    ElMessage.warning('请输入已知的当前对象正整数 row_version（后端 015–019 强制校验 If-Match；无 036/037 权限时可在触发 412 后自动采用服务端返回版本号）')
    return
  }
  const label = isTpl ? '按服务端模板当前 active 校验' : '按服务端版本当前 state 校验'
  askStateAction(kind, id, rv, label)
}

// ---------- 新建模板（001） ----------
const tplDialogVisible = ref(false)
const tplSaving = ref(false)
const tplSaveError = ref<unknown>(null)
const tplFormRef = ref()
const tplForm = reactive({ code: '', name: '', resource: '', action: '', owner_id: '' })
const tplCodeError = ref('')

const tplAllowedActions = computed(() => {
  const spec = APPROVAL_RESOURCE_SPECS.find((s) => s.resource === tplForm.resource)
  return spec ? spec.allowedActions : []
})
const tplCanonicalHint = computed(() => {
  const spec = APPROVAL_RESOURCE_SPECS.find((s) => s.resource === tplForm.resource)
  return spec ? `后端 canonical 归一动作：${spec.canonicalAction}（落库与流程匹配使用该动作）` : '请选择白名单资源'
})

function openCreateTemplate() {
  tplForm.code = ''
  tplForm.name = ''
  tplForm.resource = 'ct_version'
  tplForm.action = APPROVAL_RESOURCE_SPECS[0].canonicalAction
  tplForm.owner_id = session.me?.employee_id || ''
  tplSaveError.value = null
  tplCodeError.value = ''
  tplDialogVisible.value = true
}

function onTplResourceChange(r: string) {
  const spec = APPROVAL_RESOURCE_SPECS.find((s) => s.resource === r)
  tplForm.action = spec ? spec.canonicalAction : ''
}

async function submitCreateTemplate() {
  if (tplSaving.value) return
  tplCodeError.value = ''
  tplSaveError.value = null
  if (!tplForm.code.trim() || tplForm.code.trim().length > 48) {
    tplCodeError.value = '模板编码必填且长度须为 1～48 字符'
    return
  }
  if (!tplForm.name.trim() || tplForm.name.trim().length > 120) {
    tplSaveError.value = Object.assign(new Error('模板名称必填且长度须为 1～120 字符'), { code: 'INVALID_FIELD', status: 422 })
    return
  }
  tplSaving.value = true
  try {
    const res = await createWfTemplate({
      code: tplForm.code.trim(),
      name: tplForm.name.trim(),
      resource: tplForm.resource,
      action: tplForm.action,
      owner_id: tplForm.owner_id,
    })
    ElMessage.success('流程模板已创建')
    tplDialogVisible.value = false
    await loadTemplates(true)
    const newId = String(res.data.id || res.data.template_id || '')
    const found = templates.value.find((t) => t.id === newId)
    if (found) await selectTemplate(found)
  } catch (e) {
    tplSaveError.value = e
    // 409 KEY_CONFLICT「模板编号已存在」定位到 code 输入框
    const err = e as { code?: string; message?: string }
    if (err.code === 'KEY_CONFLICT' && /模板编号已存在|已存在/.test(err.message || '')) {
      tplCodeError.value = '模板编号已存在，请更换唯一编码后重新提交（不覆盖已有模板）'
    }
  } finally {
    tplSaving.value = false
  }
}

// ---------- 模板/版本状态迁移（015–019） ----------
const stateDialogVisible = ref(false)
const stateDialogSaving = ref(false)
const stateDialogError = ref<unknown>(null)
const stateDialogCompareRows = ref<Array<{ field: string; before: unknown; after: unknown; critical: boolean }>>([])
const stateDialogRefreshNotice = ref('')
const stateDialogServerRv = ref<number | null>(null)
const stateDialogAction = ref<{ kind: '015' | '016' | '017' | '018' | '019'; id: string; title: string; version: number; fromLabel: string; toLabel: string; note: string } | null>(null)
const stateDialogConfirmed = ref(false)
const stateDialogReason = ref('')

function tplActiveLabel(active: unknown): string {
  if (active === true || active === 'true') return '启用中（active=true）'
  if (active === false || active === 'false') return '已停用（active=false）'
  return String(active || '未知')
}

function askStateAction(kind: '015' | '016' | '017' | '018' | '019', id: string, version: number, currentLabel: string) {
  const fromLabel = kind === '015' || kind === '016' ? tplActiveLabel(currentLabel) : currentLabel
  const map = {
    '015': { title: '停用流程模板（SM1001-1-A01）', fromLabel: currentLabel, toLabel: '停用（阻止新申请）', note: '停用后新申请不再匹配该模板；存量在途实例不自动改变状态。' },
    '016': { title: '恢复流程模板（SM1001-1-A02）', fromLabel: currentLabel, toLabel: '启用', note: '恢复后模板重新参与有效已发布版本的匹配。' },
    '017': { title: '紧急暂停版本（SM1002-1-A02，级联 A04）', fromLabel: currentLabel, toLabel: '紧急暂停（paused）', note: '会将该版本 processing 状态的实例级联挂起并写入 wf_pause 异常时段。请确认风险依据。' },
    '018': { title: '停用流程版本（018 同源路由 A03/A04）', fromLabel: currentLabel, toLabel: '已停用（disabled）', note: '前端统一调用 API-10-018（固定尾码 sm1002-1-a03），后端按锁定行状态解析：published → disabled 执行 sm1002-1-a03，paused → disabled 派生执行 sm1002-1-a04，响应 action_code 返回实际执行边码。' },
    '019': { title: '恢复暂停版本（SM1002-1-A05）', fromLabel: currentLabel, toLabel: '已发布（published）', note: '恢复后重新开放匹配（后端恢复时重算同级优先级冲突，若冲突将返回 409 并回滚状态，请确认无冲突）。' },
  }[kind]
  stateDialogAction.value = { kind, id, version, title: map.title, fromLabel: fromLabel || map.fromLabel, toLabel: map.toLabel, note: map.note }
  stateDialogConfirmed.value = false
  stateDialogReason.value = ''
  stateDialogError.value = null
  stateDialogCompareRows.value = []
  stateDialogRefreshNotice.value = ''
  stateDialogServerRv.value = null
  stateDialogVisible.value = true
}

async function executeStateAction() {
  const a = stateDialogAction.value
  if (!a || stateDialogSaving.value || !stateDialogConfirmed.value) return
  stateDialogSaving.value = true
  stateDialogError.value = null
  try {
    let actionCode = ''
    if (a.kind === '015') await disableWfTemplate(a.id, a.version)
    else if (a.kind === '016') await enableWfTemplate(a.id, a.version)
    else {
      const res = a.kind === '017' ? await pauseWfVersion(a.id, a.version) : a.kind === '018' ? await disableWfVersion(a.id, a.version) : await resumeWfVersion(a.id, a.version)
      const ac = (res.data as Record<string, unknown>)?.action_code
      if (ac) actionCode = String(ac)
    }
    ElMessage.success(`${a.title.split('（')[0]}操作成功${actionCode ? `（服务端实际执行边码 action_code=${actionCode}）` : ''}`)
    stateDialogVisible.value = false
    await Promise.all([refreshSelectedTemplateDetail(), loadVersions(true)])
    if (selectedVersion.value) {
      const refreshed = versions.value.find((v) => v.id === selectedVersion.value!.id)
      if (refreshed) await selectVersion(refreshed)
    }
  } catch (e) {
    stateRefreshReset(e)
  } finally {
    stateDialogSaving.value = false
  }
}

function stateRefreshReset(e: unknown) {
  stateDialogError.value = e
  stateDialogRefreshNotice.value = ''
  if (isStaleVersionError(e)) {
    const rv = describeWfError(e).currentRowVersion
    if (typeof rv === 'number') stateDialogServerRv.value = rv
    const localRv = stateDialogAction.value?.version
    stateDialogCompareRows.value = [
      { field: 'If-Match 原版本 row_version', before: `本地提交 row_version=${localRv ?? '—'}`, after: rv !== undefined ? `服务端当前 row_version=${rv}` : '服务端版本已变更', critical: true },
      { field: '本次拟执行动作', before: `${stateDialogAction.value?.kind || ''}（目标：${stateDialogAction.value?.toLabel || ''}）`, after: '请点击「以最新版为基础重新编辑」刷新当前状态', critical: false },
    ]
  } else {
    stateDialogCompareRows.value = []
  }
}

async function handleStateDialogRefresh() {
  const a = stateDialogAction.value
  if (!a) return
  stateDialogSaving.value = true
  try {
    let nextRv: number | null = null
    let nextFrom = a.fromLabel
    let fromRead = false
    const isTpl = a.kind === '015' || a.kind === '016'
    if ((isTpl && can(wfPerm(36))) || (!isTpl && can(wfPerm(37)))) {
      try {
        const res = isTpl ? await getWfTemplate(a.id) : await getWfVersion(a.id)
        const d = res.data as Record<string, unknown>
        nextRv = Number(d.row_version) || null
        nextFrom = isTpl ? tplActiveLabel(d.active) : (metaOf(WF_VERSION_STATE_META, String(d.state || '')).label || String(d.state || a.fromLabel))
        fromRead = true
        versions.value = versions.value.map((x) => (x.id === a.id ? { ...x, row_version: Number(d.row_version || x.row_version) } : x))
        if (selectedTemplate.value && selectedTemplate.value.id === a.id) {
          selectedTemplate.value = { ...selectedTemplate.value, ...d }
        }
      } catch {
        // 详情读取失败时回退使用 412 响应 details.current_row_version
      }
    }
    if (nextRv === null && stateDialogServerRv.value !== null) {
      nextRv = stateDialogServerRv.value
      nextFrom = `未读取详情（无读取权限或读取失败），版本号取自 412 响应；请自行核对当前状态（412 说明原状态边仍可用）`
    }
    if (nextRv === null) {
      stateDialogRefreshNotice.value = ''
      ElMessage.warning('未能获取服务端最新 row_version，请在下方手动核对填写最新 row_version 后重新勾选确认。')
      return
    }
    stateDialogAction.value = { ...a, version: nextRv, fromLabel: nextFrom }
    stateDialogConfirmed.value = false
    stateDialogCompareRows.value = [
      { field: '已刷新 If-Match row_version', before: `原提交 row_version=${a.version}`, after: `当前弹窗将使用 row_version=${stateDialogAction.value?.version}`, critical: true },
      { field: '当前服务端状态', before: a.fromLabel, after: stateDialogAction.value?.fromLabel, critical: true },
    ]
    stateDialogRefreshNotice.value = fromRead
      ? '已拉取服务端最新 row_version 与状态（未自动重提）。请重新核对「当前状态 → 目标状态」，重新勾选确认框后手动点击「确认执行」。'
      : `已采用 412 响应 details.current_row_version=${nextRv} 更新 If-Match（未自动重提，未调用无权限的 036/037 接口）。请核对当前状态后重新勾选确认并手动执行。`
  } finally {
    stateDialogSaving.value = false
  }
}

function onStateDialogManualRv(v: number | undefined) {
  if (!stateDialogAction.value || typeof v !== 'number' || !Number.isSafeInteger(v) || v < 1) return
  if (stateDialogAction.value.version !== v) {
    stateDialogAction.value = { ...stateDialogAction.value, version: v }
    stateDialogConfirmed.value = false
    stateDialogRefreshNotice.value = `已手动设置 If-Match row_version=${v}，确认勾选已重置，请重新核对后勾选并手动提交。`
  }
}

// ---------- 编辑器编排抽屉（002） ----------
const editorDrawerVisible = ref(false)
const editorLoading = ref(false)
const editorSaving = ref(false)
const editorError = ref<unknown>(null)
const editorGraph = ref<WfGraphDraft>(defaultGraphDraft())
const editorValidation = ref<GraphValidationResult>(validateWfGraph(editorGraph.value))
const editorTemplateRowVersion = ref(1)
const highlightCodes = ref<string[]>([])
const editorSourceNote = ref('')
const canEditGraph = computed(() => can(wfPerm(2)))
const editorViewMode = ref<'three' | 'linear'>('three')
const selectedEditorNodeIdx = ref(0)
let lastEditorReload: (() => Promise<void>) | null = null
const editorCompareRows = ref<Array<{ field: string; before: unknown; after: unknown; critical: boolean }>>([])
const editorRefreshNotice = ref('')

const editorDeclaredFields = computed(() => {
  try {
    return declaredFormFieldCodes(JSON.parse((editorGraph.value.formSpecJson || '').trim() || '{}'))
  } catch {
    return [] as string[]
  }
})

const editorFieldModeRows = computed(() => {
  const n = selectedEditorNode.value
  if (!n) return [] as Array<{ field: string; mode: string }>
  const keys = new Set<string>([...editorDeclaredFields.value, ...Object.keys(n.fieldModes || {})])
  return Array.from(keys)
    .sort()
    .map((field) => ({ field, mode: n.fieldModes?.[field] ?? '' }))
})

function setNodeFieldMode(field: string, mode: string) {
  const n = selectedEditorNode.value
  if (!n) return
  const next = cleanNodeFieldModes(n.fieldModes)
  if (!mode) delete next[field]
  else next[field] = mode
  n.fieldModes = next
  rerunPrecheck()
}

function buildEditorCompareRows(serverTplRv?: number): Array<{ field: string; before: unknown; after: unknown; critical: boolean }> {
  const nodes = editorGraph.value.nodes
  return [
    {
      field: 'If-Match 模板版本（wf_template.row_version）',
      before: `本地缓存 row_version=${editorTemplateRowVersion.value}`,
      after: serverTplRv !== undefined ? `服务端当前 row_version=${serverTplRv}` : '待重新读取服务端模板版本',
      critical: true,
    },
    {
      field: '本地节点草稿数 / 审批节点数',
      before: `${nodes.length} / ${nodes.filter((n) => n.kind === 'approve').length}（含 name 与 field_modes）`,
      after: '本地画布修改（保留不覆盖、不自动提交）',
      critical: false,
    },
  ]
}

function nodeRoleText(node: { roleIds: string[] }) {
  return node.roleIds.join(', ')
}
function setNodeRoleText(node: { roleIds: string[] }, val: string) {
  node.roleIds = val.split(/[,，\s]+/).map((s) => s.trim()).filter(Boolean)
}

function openEditorFresh() {
  const t = selectedTemplate.value
  if (!t || !canEditGraph.value) return
  selectedEditorNodeIdx.value = 0
  editorTemplateRowVersion.value = t.row_version
  const g = defaultGraphDraft()
  const nowIso = new Date(Date.now() + 3600_000).toISOString()
  g.startsAt = nowIso
  g.priority = versions.value.length > 0 ? Math.max(...versions.value.map((v) => Number(v.priority || 0))) + 1 : 10
  // 默认模板：start → 审批节点(approver) → end
  const mid = defaultNodeDraft('approve_1', 'approve', '业务审批')
  g.nodes = [defaultNodeDraft('start', 'start', '发起'), mid, defaultNodeDraft('end', 'end', '结束')]
  g.edges = [
    { ...defaultEdgeDraft('start', 'approve_1'), priority: 1 },
    { ...defaultEdgeDraft('approve_1', 'end'), priority: 1 },
  ]
  editorGraph.value = g
  editorValidation.value = validateWfGraph(g)
  editorError.value = null
  editorCompareRows.value = []
  editorRefreshNotice.value = ''
  lastEditorReload = null
  editorSourceNote.value = '新建版本草稿（002，节点 name 与 field_modes 真实落库）'
  highlightCodes.value = []
  editorDrawerVisible.value = true
}

async function openEditorFromVersion(row: VerRow) {
  if (!can(wfPerm(51))) return
  lastEditorReload = () => openEditorFromVersion(row)
  editorLoading.value = true
  editorError.value = null
  editorCompareRows.value = []
  editorRefreshNotice.value = ''
  const frozenNote = row.state !== 'draft' ? '；已发布/冻结定义只读载入，修改后将通过 002 另存为新版本草稿，原版本与在途实例保持原版' : ''
  editorSourceNote.value = `重开流程设计 G27：来源版本 ${row.id}（revision ${row.revision}，当前状态 ${row.state}）${frozenNote}`
  try {
    const [editorRes, tplDetail] = await Promise.all([
      getWfVersionEditor(row.id),
      can(wfPerm(36)) && selectedTemplate.value ? getWfTemplate(selectedTemplate.value.id) : Promise.resolve(null),
    ])
    const payload = editorRes.data
    const g = graphDraftFromEditorPayload(payload)
    editorGraph.value = g
    editorValidation.value = validateWfGraph(g)
    selectedEditorNodeIdx.value = 0
    const tplObj = (tplDetail?.data || editorRes.data.template || selectedTemplate.value) as Record<string, unknown> | null | undefined
    editorTemplateRowVersion.value = Number(tplObj?.row_version || selectedTemplate.value?.row_version || 1)
    highlightCodes.value = []
    editorDrawerVisible.value = true
  } catch (e) {
    // 404 10_051_VERSION_HIDDEN / 409 10_051_INCOMPLETE / 网络失败：保留本地画布草稿，绝不清空画布
    editorError.value = e
  } finally {
    editorLoading.value = false
  }
}

function retryEditorLoad() {
  if (lastEditorReload) void lastEditorReload()
  else editorError.value = null
}

async function handleEditorRefresh() {
  if (isStaleVersionError(editorError.value)) {
    const t = selectedTemplate.value
    if (!t) return
    editorLoading.value = true
    try {
      const freshRv = can(wfPerm(36))
        ? Number((await getWfTemplate(String(t.id))).data.row_version || editorTemplateRowVersion.value)
        : await (async () => {
            await loadTemplates(true)
            const found = templates.value.find((x) => x.id === t.id)
            return found ? Number(found.row_version || editorTemplateRowVersion.value) : null
          })()
      if (freshRv !== null) {
        editorTemplateRowVersion.value = freshRv
        editorCompareRows.value = buildEditorCompareRows(freshRv)
        editorRefreshNotice.value = `已重新读取模板最新 row_version=${freshRv}（非硬编码）。本地画布节点、连线、name 与 field_modes 修改全部保留，未自动提交；请核对上方双栏后手动点击「保存为新版本（002）」。`
      } else {
        ElMessage.warning('未能自动定位模板最新 row_version，请重新选择模板后再手动提交。')
      }
    } catch (err) {
      ElMessage.error(`重新读取模板最新版本号失败：${(err as Error)?.message || err}`)
    } finally {
      editorLoading.value = false
    }
    return
  }
  retryEditorLoad()
}

function copyLocalDraftJson() {
  const text = JSON.stringify(editorGraph.value, null, 2)
  if (navigator.clipboard?.writeText) {
    void navigator.clipboard.writeText(text).then(
      () => ElMessage.success('已复制当前画布本地草稿 JSON（仅本地暂存，非业务导出）'),
      () => ElMessage.warning('浏览器剪贴板不可用，请使用浏览器手动复制'),
    )
  } else {
    ElMessage.warning('当前环境不支持自动复制剪贴板')
  }
}

function edgeConditionSummary(e: WfGraphDraft['edges'][number]): string {
  if (e.isDefault) return '默认出口（兜底）'
  const jsonText = (e.conditionJson || '').trim()
  if (jsonText) return `条件 JSON：${jsonText}`
  if (e.hasCondition && e.field.trim()) return `${e.field.trim()} ${e.operator || 'eq'} ${e.value}`
  return '无条件出口'
}

const canvasFlowItems = computed(() => {
  const g = editorGraph.value
  const byCode = new Map(g.nodes.map((n, i) => [n.code.trim(), { n, idx: i }]))
  const ordered: Array<{ n: WfGraphDraft['nodes'][number]; idx: number }> = []
  const seen = new Set<number>()
  for (const code of editorValidation.value.topoOrder) {
    const hit = byCode.get(code)
    if (hit && !seen.has(hit.idx)) {
      ordered.push(hit)
      seen.add(hit.idx)
    }
  }
  g.nodes.forEach((n, i) => {
    if (!seen.has(i)) ordered.push({ n, idx: i })
  })
  return ordered.map(({ n, idx }) => {
    const code = n.code.trim()
    const incoming = g.edges.map((e, i) => ({ e, i })).filter(({ e }) => e.to.trim() === code)
    const outgoing = g.edges.map((e, i) => ({ e, i })).filter(({ e }) => e.from.trim() === code)
    const errMsgs = editorValidation.value.errors.filter((er) => er.nodeCodes.includes(code)).map((er) => er.message)
    return { n, idx, code, incoming, outgoing, errMsgs }
  })
})

const selectedEditorNode = computed(() => editorGraph.value.nodes[selectedEditorNodeIdx.value] || null)

function selectCanvasNode(idx: number) {
  selectedEditorNodeIdx.value = idx
  const n = editorGraph.value.nodes[idx]
  if (n) highlightCodes.value = [n.code]
}

function locateLinearNode(idx: number, code: string) {
  editorViewMode.value = 'three'
  selectedEditorNodeIdx.value = idx
  highlightCodes.value = [code]
}

function linearRowClass({ row }: { row: { errMsgs: string[]; code: string } }): string {
  return row.errMsgs.length > 0 || highlightCodes.value.includes(row.code) ? 'linear-row-error' : ''
}

function addNode(kind: string) {
  const prefix = kind === 'approve' ? 'approve' : kind
  let idx = editorGraph.value.nodes.filter((n) => n.kind === kind).length + 1
  while (editorGraph.value.nodes.some((n) => n.code === `${prefix}_${idx}`)) idx++
  editorGraph.value.nodes.push(defaultNodeDraft(`${prefix}_${idx}`, kind, `${WF_NODE_KIND_LABELS[kind] || kind}${idx}`))
  rerunPrecheck()
}

function removeNode(idx: number) {
  editorGraph.value.nodes.splice(idx, 1)
  rerunPrecheck()
}

function onNodeKindChange(n: WfGraphDraft['nodes'][number]) {
  if (n.kind === 'approve') {
    if (!n.mode) n.mode = 'all'
    if (n.timeoutMinutes === null) n.timeoutMinutes = 1440
  } else {
    n.mode = ''
  }
  rerunPrecheck()
}

function addEdge() {
  const codes = editorGraph.value.nodes.map((n) => n.code).filter(Boolean)
  const from = codes[0] || ''
  const to = codes[1] || codes[0] || ''
  editorGraph.value.edges.push({ ...defaultEdgeDraft(from, to), priority: nextEdgePriority(from) })
  rerunPrecheck()
}

function nextEdgePriority(from: string): number {
  const used = new Set(editorGraph.value.edges.filter((e) => e.from === from).map((e) => e.priority))
  let p = 1
  while (used.has(p)) p++
  return p
}

function setDefaultEdge(idx: number) {
  const from = editorGraph.value.edges[idx]?.from
  editorGraph.value.edges.forEach((e, i) => {
    if (e.from === from) {
      e.isDefault = i === idx
      if (i === idx) {
        e.hasCondition = false
        e.conditionJson = ''
      }
    }
  })
  rerunPrecheck()
}

function markDefaultForSelected(from: string) {
  const candidates = editorGraph.value.edges.map((e, i) => ({ e, i })).filter(({ e }) => e.from === from)
  if (candidates.length > 0) setDefaultEdge(candidates[0].i)
}

function rerunPrecheck() {
  editorValidation.value = validateWfGraph(editorGraph.value)
}

function locateGraphIssue(codes: string[]) {
  highlightCodes.value = codes
  const idx = editorGraph.value.nodes.findIndex((n) => codes.includes(n.code.trim()))
  if (idx >= 0) selectedEditorNodeIdx.value = idx
  editorViewMode.value = 'three'
}

async function submitCreateVersion() {
  rerunPrecheck()
  editorError.value = null
  if (!canEditGraph.value || !editorValidation.value.ok || editorSaving.value) return
  const t = selectedTemplate.value
  if (!t) return
  editorSaving.value = true
  try {
    const body = buildCreateVersionBody(editorGraph.value)
    const tplRv = editorTemplateRowVersion.value
    await createWfVersion(t.id, body, tplRv)
    ElMessage.success('流程版本已保存为草稿（节点 name 与 field_modes 已真实落库；可前往「模拟路径与发布」执行模拟与独立复核）')
    editorDrawerVisible.value = false
    await loadVersions(true)
  } catch (e) {
    editorRefreshNotice.value = ''
    editorError.value = e
    editorCompareRows.value = isStaleVersionError(e) ? buildEditorCompareRows(describeWfError(e).currentRowVersion) : []
  } finally {
    editorSaving.value = false
  }
}

function goSimulation(row?: VerRow) {
  void router.push({
    path: '/approval/simulation',
    query: {
      ...(selectedTemplate.value ? { template_id: selectedTemplate.value.id } : {}),
      ...(row ? { version_id: row.id } : {}),
    },
  })
}

const tplPermissionsShown = WF_PERMISSIONS.filter((p) => [1, 2, 15, 16, 17, 18, 19].includes(p.apiNo))

onMounted(async () => {
  // 深链入口支持 ?resource=&action= 过滤模板，及 ?template_id= 自动选中（深链仍走 022/036 服务端鉴权）
  const qResource = typeof route.query.resource === 'string' ? route.query.resource.trim() : ''
  const qAction = typeof route.query.action === 'string' ? route.query.action.trim() : ''
  if (qResource && APPROVAL_RESOURCE_SPECS.some((s) => s.resource === qResource)) listFilters.resource = qResource
  if (qAction && qAction.length <= 48) listFilters.action = qAction
  if (can(wfPerm(22))) {
    await loadTemplates(true)
    const qTpl = typeof route.query.template_id === 'string' ? route.query.template_id.trim() : ''
    const found = qTpl ? templates.value.find((t) => t.id === qTpl) : templates.value[0]
    if (found) {
      await selectTemplate(found)
      const qVer = typeof route.query.version_id === 'string' ? route.query.version_id.trim() : ''
      const ver = qVer ? versions.value.find((v) => v.id === qVer) : null
      if (ver) await selectVersion(ver)
    }
  }
})
</script>

<template>
  <div class="page wf-page" data-ui-code="UI-10-01" data-test="ui-10-01">
    <div class="page-header">
      <div>
        <h2>流程模板与编排 <el-tag size="small" effect="plain" type="info">UI-10-01</el-tag></h2>
        <p class="muted">模板登记、版本编排、节点/连线预检、启停与版本紧停/停用/恢复 · 权限点按 <code>api.10.*</code> 判定（不写死角色）</p>
      </div>
      <div class="header-actions">
        <el-button v-if="can('api.10.001')" type="primary" data-test="open-create-template" @click="openCreateTemplate">新建流程模板</el-button>
        <el-button v-if="can('api.10.022')" :loading="listLoading" @click="loadTemplates(true)">刷新列表</el-button>
      </div>
    </div>

    <el-alert v-if="!can('api.10.022')" type="info" :closable="false" show-icon class="mb12"
      title="当前账号未授模板列表读取权限（api.10.022）"
      description="仍可在下方按已授权的状态迁移权限（api.10.015～019）对指定对象执行操作，或从有权限的同事处获取对象 ID 后使用深链。" />

    <WfErrorAlert v-if="editorError && !editorDrawerVisible" :error="editorError" @close="editorError = null" @retry="retryEditorLoad" @refresh="retryEditorLoad" />
    <WfErrorAlert v-if="listError" :error="listError" context="wf_template" @close="listError = null" @refresh="loadTemplates(true)" @reset-cursor="loadTemplates(true)" @reset-filter="listFilters.code = ''; listFilters.resource = ''; listFilters.action = ''; listFilters.active = ''; listFilters.owner_id = ''; loadTemplates(true)" />

    <!-- 无 022 权限时的降级按 ID 入口 -->
    <el-card v-if="!can('api.10.022') && (can('api.10.015') || can('api.10.016') || can('api.10.017') || can('api.10.018') || can('api.10.019'))" shadow="never" class="mb12">
      <template #header>按对象 ID 执行已授权状态操作（服务端强制校验当前状态与权限）</template>
      <el-form inline label-position="top">
        <el-form-item label="模板 UUID（015 停用 / 016 恢复）">
          <el-input v-model="directIds.templateId" style="width: 300px" placeholder="输入模板 id UUID" data-test="direct-template-id" />
        </el-form-item>
        <el-form-item label="模板当前 row_version">
          <el-input-number v-model="directIds.templateRv" :min="1" style="width: 150px" placeholder="row_version" data-test="direct-template-rv" />
        </el-form-item>
        <el-form-item label=" ">
          <div>
            <el-button v-if="can('api.10.015')" size="small" type="warning" plain data-test="direct-015" @click="askDirectStateAction('015')">停用 015</el-button>
            <el-button v-if="can('api.10.016')" size="small" type="success" plain data-test="direct-016" @click="askDirectStateAction('016')">恢复 016</el-button>
          </div>
        </el-form-item>
        <el-form-item label="版本 UUID（017 紧停 / 018 停用 / 019 恢复）">
          <el-input v-model="directIds.versionId" style="width: 300px" placeholder="输入版本 id UUID" data-test="direct-version-id" />
        </el-form-item>
        <el-form-item label="版本当前 row_version">
          <el-input-number v-model="directIds.versionRv" :min="1" style="width: 150px" placeholder="row_version" data-test="direct-version-rv" />
        </el-form-item>
        <el-form-item label=" ">
          <div>
            <el-button v-if="can('api.10.017')" size="small" type="danger" plain data-test="direct-017" @click="askDirectStateAction('017')">紧停 017</el-button>
            <el-button v-if="can('api.10.018')" size="small" type="danger" plain data-test="direct-018" @click="askDirectStateAction('018')">停用 018</el-button>
            <el-button v-if="can('api.10.019')" size="small" type="success" plain data-test="direct-019" @click="askDirectStateAction('019')">恢复 019</el-button>
          </div>
        </el-form-item>
      </el-form>
      <p class="muted small">注：后端 015–019 强制校验 If-Match 等于对象当前 row_version（不一致返回 412 STALE_VERSION 及 details.current_row_version；无适用状态边先返回 422）。请填写已知的 row_version；若因并发变更触发 412，点击「以最新版为基础重新编辑」可自动采用服务端返回的最新版本号（无 036/037 权限时不调用详情接口、不自动重提，需重新勾选确认）。</p>
    </el-card>

    <div class="master-grid" v-loading="listLoading && templates.length > 0">
      <el-card shadow="never" class="left-card" v-loading="listLoading">
        <template #header><div class="card-head"><span>流程模板（API-10-022）</span><span class="muted small">共加载 {{ templates.length }} 条</span></div></template>
        <el-form label-position="top" size="small" @submit.prevent>
          <div class="filter-grid">
            <el-form-item label="模板编码 code（精确匹配）"><el-input v-model="listFilters.code" clearable placeholder="如 T-CT" @keyup.enter="loadTemplates(true)" /></el-form-item>
            <el-form-item label="业务资源 resource">
              <el-select v-model="listFilters.resource" filterable clearable placeholder="全部">
                <el-option v-for="s in APPROVAL_RESOURCE_SPECS" :key="s.resource" :label="s.label" :value="s.resource" />
              </el-select>
            </el-form-item>
            <el-form-item label="动作 action（落库 canonical）"><el-input v-model="listFilters.action" clearable placeholder="精确匹配" @keyup.enter="loadTemplates(true)" /></el-form-item>
            <el-form-item label="启用状态 active">
              <el-select v-model="listFilters.active" clearable placeholder="全部">
                <el-option label="启用（true）" value="true" />
                <el-option label="停用（false）" value="false" />
              </el-select>
            </el-form-item>
            <el-form-item label="编制人 owner_id（UUID 选填）"><el-input v-model="listFilters.owner_id" clearable placeholder="员工 UUID" /></el-form-item>
            <el-form-item label="每页条数 limit">
              <el-select v-model="limit"><el-option v-for="n in [10, 20, 50, 100]" :key="n" :label="n" :value="n" /></el-select>
            </el-form-item>
          </div>
          <div class="filter-actions">
            <el-button type="primary" size="small" :disabled="listLoading || !can('api.10.022')" @click="loadTemplates(true)">查询（重置游标）</el-button>
            <el-button size="small" @click="listFilters.code = ''; listFilters.resource = ''; listFilters.action = ''; listFilters.active = ''; listFilters.owner_id = ''; loadTemplates(true)">重置</el-button>
            <el-button size="small" :disabled="!canPrev || listLoading" @click="pagePrev">上一页</el-button>
            <el-button size="small" :disabled="!listHasMore || !listCursor || listLoading" @click="pageNext">下一页</el-button>
          </div>
        </el-form>

        <el-table :data="templates" size="small" border highlight-current-row style="margin-top: 10px" empty-text="暂无符合条件的流程模板（可点击右上角『新建流程模板』）" @row-click="selectTemplate">
          <el-table-column label="编码 / 名称" min-width="150">
            <template #default="{ row }">
              <div><strong>{{ row.code }}</strong></div>
              <div class="muted small">{{ row.name }}</div>
            </template>
          </el-table-column>
          <el-table-column label="绑定资源 / 动作" min-width="130">
            <template #default="{ row }">
              <div>{{ row.resource }}</div>
              <div class="muted small mono">{{ row.action }}</div>
            </template>
          </el-table-column>
          <el-table-column label="状态" width="86">
            <template #default="{ row }">
              <WfTag :label="row.active ? '启用' : '停用'" :type="row.active ? 'success' : 'info'" :code="String(row.active)" />
            </template>
          </el-table-column>
        </el-table>
      </el-card>

      <div class="right-col">
        <el-empty v-if="!selectedTemplate" description="请选择左侧流程模板以查看版本、节点与连线编排；若无列表权限可使用上方按 ID 操作" />
        <template v-else>
          <el-card shadow="never" class="mb12" v-loading="tplDetailLoading">
            <template #header>
              <div class="card-head">
                <span>{{ selectedTemplate.name }}（{{ selectedTemplate.code }}） <WfTag :label="selectedTemplate.active ? '启用' : '停用'" :type="selectedTemplate.active ? 'success' : 'info'" /></span>
                <div class="btn-group">
                  <el-button v-if="selectedTemplate.active && can('api.10.015')" size="small" type="warning" plain @click="askStateAction('015', selectedTemplate.id, selectedTemplate.row_version, 'true')">停用模板（015）</el-button>
                  <el-button v-if="!selectedTemplate.active && can('api.10.016')" size="small" type="success" plain @click="askStateAction('016', selectedTemplate.id, selectedTemplate.row_version, 'false')">恢复模板（016）</el-button>
                  <el-button v-if="can('api.10.002')" size="small" type="primary" data-test="open-editor-fresh" @click="openEditorFresh">新建版本并编排（002）</el-button>
                </div>
              </div>
            </template>
            <el-descriptions :column="3" size="small" border>
              <el-descriptions-item label="模板 ID">{{ selectedTemplate.id }}</el-descriptions-item>
              <el-descriptions-item label="绑定资源">{{ selectedTemplate.resource }}</el-descriptions-item>
              <el-descriptions-item label="匹配动作（canonical）"><code>{{ selectedTemplate.action }}</code></el-descriptions-item>
              <el-descriptions-item label="编制人 owner_id">{{ selectedTemplate.owner_id }}</el-descriptions-item>
              <el-descriptions-item label="row_version">{{ selectedTemplate.row_version }}</el-descriptions-item>
              <el-descriptions-item label="创建时间">{{ formatDateTime(selectedTemplate.created_at) }}</el-descriptions-item>
            </el-descriptions>
            <WfErrorAlert v-if="tplDetailError" :error="tplDetailError" @close="tplDetailError = null" @refresh="refreshSelectedTemplateDetail" />
          </el-card>

          <el-card shadow="never" class="mb12" v-loading="verLoading">
            <template #header>
              <div class="card-head">
                <span>版本列表（API-10-023 · SM1002-1 四态）</span>
                <div class="btn-group">
                  <el-select v-model="versionFilters.state" size="small" clearable placeholder="状态筛选（全部）" style="width: 180px" @change="loadVersions(true)">
                    <el-option v-for="(m, k) in WF_VERSION_STATE_META" :key="k" :label="`${m.label}（${k}）`" :value="k" />
                  </el-select>
                  <el-button size="small" @click="loadVersions(true)">刷新版本</el-button>
                  <el-button size="small" :disabled="!verCanPrev || verLoading" @click="verPagePrev">上一页</el-button>
                  <el-button size="small" :disabled="!verHasMore || !verCursor || verLoading" @click="verPageNext">下一页</el-button>
                </div>
              </div>
            </template>
            <WfErrorAlert v-if="verError" :error="verError" @close="verError = null" @refresh="loadVersions(true)" @reset-cursor="loadVersions(true)" />
            <el-table :data="versions" size="small" border highlight-current-row empty-text="当前状态下暂无版本记录" @row-click="selectVersion">
              <el-table-column label="版本 ID / 修订号" min-width="130">
                <template #default="{ row }">
                  <div class="mono">{{ shortUuid(row.id) }}</div>
                  <small class="muted">revision {{ row.revision }}</small>
                </template>
              </el-table-column>
              <el-table-column label="状态" width="130">
                <template #default="{ row }">
                  <WfTag :label="metaOf(WF_VERSION_STATE_META, row.state).label" :type="metaOf(WF_VERSION_STATE_META, row.state).type" :code="row.state" />
                </template>
              </el-table-column>
              <el-table-column prop="priority" label="优先级" width="74" />
              <el-table-column label="生效时间" min-width="140">
                <template #default="{ row }">{{ formatDateTime(row.starts_at) }}</template>
              </el-table-column>
              <el-table-column label="操作" min-width="300">
                <template #default="{ row }">
                  <div class="btn-group" @click.stop>
                    <el-button size="small" text type="primary" @click="selectVersion(row)">详情/编排</el-button>
                    <el-button v-if="row.state === 'draft'" size="small" text type="primary" @click="goSimulation(row)">去模拟/发布</el-button>
                    <el-button v-if="can('api.10.051')" size="small" text @click="openEditorFromVersion(row)">重开设计（051）</el-button>
                    <el-button v-if="row.state === 'published' && can('api.10.017')" size="small" text type="warning" @click="askStateAction('017', row.id, row.row_version, row.state)">紧急暂停 017</el-button>
                    <el-button v-if="(row.state === 'published' || row.state === 'paused') && can('api.10.018')" size="small" text type="danger" @click="askStateAction('018', row.id, row.row_version, row.state)">停用 018</el-button>
                    <el-button v-if="row.state === 'paused' && can('api.10.019')" size="small" text type="success" @click="askStateAction('019', row.id, row.row_version, row.state)">恢复 019</el-button>
                  </div>
                </template>
              </el-table-column>
            </el-table>
          </el-card>

          <el-card v-if="selectedVersion" shadow="never" class="mb12" v-loading="verDetailLoading">
            <template #header>
              <div class="card-head">
                <span>版本详情与节点/连线（037 / 024 / 025） · 版本 {{ shortUuid(selectedVersion.id) }}</span>
                <div class="btn-group">
                  <el-button size="small" :loading="editorLoading" v-if="can('api.10.051')" @click="openEditorFromVersion(selectedVersion)">以 051 重开设计</el-button>
                  <el-button size="small" text @click="loadNodesAndEdges(selectedVersion.id)">重载节点/连线</el-button>
                </div>
              </div>
            </template>
            <WfErrorAlert v-if="verDetailError" :error="verDetailError" @close="verDetailError = null" @refresh="selectVersion(selectedVersion)" />
            <el-collapse class="mb8">
              <el-collapse-item title="展开查看版本详情原始字段（API-10-037）" name="ver-detail">
                <pre class="json-pre">{{ JSON.stringify(verDetail || selectedVersion, null, 2) }}</pre>
              </el-collapse-item>
            </el-collapse>
            <h4 class="sub-title">节点定义（API-10-024） · 点击「038」读取单节点详情</h4>
            <el-table :data="nodes" size="small" border max-height="260" empty-text="该版本未查询到节点（或无 api.10.024 权限）">
              <el-table-column prop="code" label="编码" width="120" />
              <el-table-column prop="kind" label="类型" width="90" />
              <el-table-column label="表决" width="130">
                <template #default="{ row }">{{ row.vote_mode ? WF_VOTE_MODE_LABELS[row.vote_mode] : '—' }}</template>
              </el-table-column>
              <el-table-column label="候选人配置 assignee_spec" min-width="200">
                <template #default="{ row }"><code class="small">{{ JSON.stringify(row.assignee_spec) }}</code></template>
              </el-table-column>
              <el-table-column label="deadline_days" width="110" prop="deadline_days" />
              <el-table-column label="详情" width="100" fixed="right">
                <template #default="{ row }">
                  <el-button v-if="can('api.10.038')" size="small" text type="primary" @click="openNodeDetail(row)">详情 038</el-button>
                  <span v-else class="muted small">—</span>
                </template>
              </el-table-column>
            </el-table>

            <h4 class="sub-title" style="margin-top: 12px">连线定义（API-10-025） <span class="muted small">注：后端 025 白名单仅 from_id/to_id，已按当前版本节点过滤本批加载结果</span></h4>
            <el-table :data="edges" size="small" border max-height="260" empty-text="未加载到该版本连线（或连线未被加载节点覆盖）">
              <el-table-column label="起点 → 终点" min-width="160">
                <template #default="{ row }">
                  <code class="small">{{ shortUuid(row.from_id) }} → {{ shortUuid(row.to_id) }}</code>
                </template>
              </el-table-column>
              <el-table-column prop="priority" label="priority" width="80" />
              <el-table-column label="默认出口" width="86">
                <template #default="{ row }">{{ row.is_default ? '是' : '否' }}</template>
              </el-table-column>
              <el-table-column label="条件 expression" min-width="180">
                <template #default="{ row }"><code class="small">{{ JSON.stringify(row.expression) }}</code></template>
              </el-table-column>
              <el-table-column label="详情" width="100">
                <template #default="{ row }">
                  <el-button v-if="can('api.10.039')" size="small" text type="primary" @click="openEdgeDetail(row)">详情 039</el-button>
                  <span v-else class="muted small">—</span>
                </template>
              </el-table-column>
            </el-table>
            <WfErrorAlert v-if="nodeRecordError" :error="nodeRecordError" @close="nodeRecordError = null" />
          </el-card>
        </template>
      </div>
    </div>

    <WfSmPanel :sm-ids="['SM1001-1', 'SM1002-1']" :current-state="selectedVersion ? selectedVersion.state : (selectedTemplate ? selectedTemplate.active : undefined)" />

    <el-collapse class="mt12">
      <el-collapse-item title="本页涉及权限点说明（仅按权限点判定，不写死角色）" name="perms">
        <el-tag v-for="p in tplPermissionsShown" :key="p.code" size="small" class="mr6 mb4" effect="plain">{{ p.code }}（{{ p.label }}）</el-tag>
      </el-collapse-item>
    </el-collapse>

    <!-- 新建模板弹窗 -->
    <el-dialog v-model="tplDialogVisible" title="新建流程模板（API-10-001 · api.10.001）" width="640px" :close-on-click-modal="!tplSaving">
      <WfErrorAlert v-if="tplSaveError" :error="tplSaveError" @close="tplSaveError = null" @retry="submitCreateTemplate" @refresh="submitCreateTemplate" />
      <el-form ref="tplFormRef" label-position="top" @submit.prevent>
        <el-form-item label="模板编码 code（1～48 字符，唯一）" required :error="tplCodeError">
          <el-input v-model="tplForm.code" data-test="tpl-code-input" maxlength="48" show-word-limit placeholder="如 TPL-CT-VERSION-DEMO" />
        </el-form-item>
        <el-form-item label="模板名称 name（1～120 字符）" required>
          <el-input v-model="tplForm.name" maxlength="120" placeholder="如 合同版本审批-合成流程" />
        </el-form-item>
        <el-form-item label="业务资源 resource（ApprovalBindingSpec 白名单）" required>
          <el-select v-model="tplForm.resource" filterable style="width: 100%" @change="onTplResourceChange">
            <el-option v-for="s in APPROVAL_RESOURCE_SPECS" :key="s.resource" :label="s.label" :value="s.resource" />
          </el-select>
        </el-form-item>
        <el-form-item :label="`绑定动作 action（服务端 canonical 归一：${tplForm.action}）`" required>
          <el-select v-model="tplForm.action" style="width: 100%">
            <el-option v-for="a in tplAllowedActions" :key="a" :label="a" :value="a" />
          </el-select>
          <div class="muted small">{{ tplCanonicalHint }}。选择非 canonical 动作提交时后端会统一存储 canonical 动作。</div>
        </el-form-item>
        <el-form-item label="编制人 owner_id（发布时将校验与复核人不同人）" required>
          <EmployeeSelect v-model="tplForm.owner_id" placeholder="选择编制人员工（默认当前用户）" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="tplSaving" @click="tplDialogVisible = false">取消</el-button>
        <el-button type="primary" :loading="tplSaving" data-test="submit-create-template" @click="submitCreateTemplate">创建模板</el-button>
      </template>
    </el-dialog>

    <!-- 状态迁移确认弹窗 -->
    <el-dialog v-model="stateDialogVisible" :title="stateDialogAction?.title || '状态确认'" width="620px" :close-on-click-modal="!stateDialogSaving">
      <template v-if="stateDialogAction">
        <WfErrorAlert v-if="stateDialogError" :error="stateDialogError" :compare-rows="stateDialogCompareRows.length ? stateDialogCompareRows : null" @close="stateDialogError = null" @retry="executeStateAction" @refresh="handleStateDialogRefresh" @discard="stateDialogError = null" />
        <el-alert v-if="stateDialogRefreshNotice" class="mt8" type="success" :closable="false" show-icon :title="stateDialogRefreshNotice" data-test="state-refresh-notice" />
        <el-descriptions :column="1" border size="small">
          <el-descriptions-item label="目标对象 ID"><code>{{ stateDialogAction.id }}</code></el-descriptions-item>
          <el-descriptions-item label="当前状态 → 目标状态">{{ stateDialogAction.fromLabel }} → {{ stateDialogAction.toLabel }}</el-descriptions-item>
          <el-descriptions-item label="影响说明">{{ stateDialogAction.note }}</el-descriptions-item>
          <el-descriptions-item label="If-Match / 幂等">将携带 If-Match（row_version）与 Idempotency-Key；版本不一致返回 412，状态不适用返回 422</el-descriptions-item>
        </el-descriptions>
        <el-form label-position="top" class="mt8" @submit.prevent>
          <el-form-item label="本次提交 If-Match 版本号 row_version（可手动核对调整；修改后需重新勾选确认）">
            <el-input-number :model-value="stateDialogAction.version" :min="1" data-test="state-dialog-manual-rv" @update:model-value="onStateDialogManualRv" />
          </el-form-item>
        </el-form>
        <el-alert type="info" :closable="false" class="mt12"
          title="后端接口入参说明：015–020 后端 handler 不解析 Body（不接收 reason），本次确认仅作前端防误触留痕与操作人自我确认；服务端将记录操作者、动作码与前后状态审计。" />
        <el-form label-position="top" class="mt12">
          <el-form-item label="确认说明（选填，仅本地确认备注，不上传不存在的 body 字段）">
            <el-input v-model="stateDialogReason" type="textarea" :rows="2" maxlength="300" placeholder="例如：已核对在途实例清单，确认紧停" />
          </el-form-item>
          <el-checkbox v-model="stateDialogConfirmed" data-test="state-confirm-checkbox">本人已核对上述对象与状态迁移影响，确认执行（服务端仍做最终权限与状态机校验）</el-checkbox>
        </el-form>
      </template>
      <template #footer>
        <el-button :disabled="stateDialogSaving" @click="stateDialogVisible = false">取消</el-button>
        <el-button type="danger" :loading="stateDialogSaving" :disabled="!stateDialogConfirmed" data-test="confirm-state-action" @click="executeStateAction">确认执行</el-button>
      </template>
    </el-dialog>

    <!-- 流程编排抽屉 -->
    <el-drawer v-model="editorDrawerVisible" size="88%" :with-header="false" class="editor-drawer">
      <div class="editor-wrap" v-loading="editorLoading">
        <div class="page-header">
          <div>
            <h3>流程编排与预检（API-10-002 · api.10.002） <el-tag size="small" effect="plain">UI-10-01</el-tag></h3>
            <p class="muted small">{{ editorSourceNote }}</p>
          </div>
          <div class="btn-group">
            <el-button @click="rerunPrecheck">运行预检</el-button>
            <el-button size="small" plain @click="copyLocalDraftJson">复制本地草稿 JSON（非业务导出）</el-button>
            <el-button v-if="canEditGraph" type="primary" :loading="editorSaving" :disabled="!editorValidation.ok || editorSaving" data-test="submit-create-version" @click="submitCreateVersion">保存为新版本（002）</el-button>
            <el-button :disabled="editorSaving" @click="editorDrawerVisible = false">关闭</el-button>
          </div>
        </div>

        <WfErrorAlert v-if="editorError" :error="editorError" :compare-rows="editorCompareRows.length ? editorCompareRows : null" :compare-source-note="editorSourceNote" @close="editorError = null" @retry="editorError && editorSourceNote.startsWith('重开') ? retryEditorLoad() : submitCreateVersion()" @refresh="handleEditorRefresh" @discard="editorError = null" />
        <el-alert v-if="editorRefreshNotice" class="mb12" type="success" :closable="false" show-icon :title="editorRefreshNotice" data-test="editor-refresh-notice" />
        <el-alert v-if="!canEditGraph" type="info" :closable="false" show-icon class="mb12" title="只读浏览模式（当前账号无 api.10.002 版本编制权限）" description="按权限规则已隐藏属性编辑与保存按钮，可浏览节点/连线、运行本地预检并复制本地草稿 JSON。" />

        <el-card v-if="canEditGraph" shadow="never" class="mb12">
          <el-form label-position="top" size="small">
            <div class="filter-grid">
              <el-form-item label="版本优先级 priority（整数，数值越大越优先匹配已发布版）">
                <el-input-number v-model="editorGraph.priority" :min="-10000" :max="1000000" style="width: 100%" />
              </el-form-item>
              <el-form-item label="生效时间 starts_at">
                <el-date-picker v-model="editorGraph.startsAt" type="datetime" value-format="YYYY-MM-DDTHH:mm:ssZ" style="width: 100%" />
              </el-form-item>
              <el-form-item label="失效时间 ends_at（选填，留空长期有效）">
                <el-date-picker v-model="editorGraph.endsAt" type="datetime" value-format="YYYY-MM-DDTHH:mm:ssZ" clearable style="width: 100%" />
              </el-form-item>
            </div>
            <div class="two-col">
              <el-form-item label="匹配条件 criteria（JSON 对象，原样落库）">
                <el-input v-model="editorGraph.criteriaJson" type="textarea" :rows="2" />
              </el-form-item>
              <el-form-item label="表单规范 form_spec（JSON 对象，原样落库；字段码供 field_modes 声明校验）">
                <el-input v-model="editorGraph.formSpecJson" type="textarea" :rows="2" data-test="editor-form-spec" @input="rerunPrecheck" />
              </el-form-item>
            </div>
          </el-form>
        </el-card>

        <div class="btn-group mb12">
          <el-radio-group v-model="editorViewMode" size="small" data-test="editor-view-mode">
            <el-radio-button value="three">三栏编排画布（工具面板 / 画布 / 节点设置）</el-radio-button>
            <el-radio-button value="linear">线性节点清单</el-radio-button>
          </el-radio-group>
          <span class="muted small">连线标注条件摘要与优先级次序；校验失败高亮异常节点并提供「定位」按钮</span>
        </div>

        <!-- 三栏：左工具面板 / 中央编排画布 / 右节点设置 -->
        <el-row v-if="editorViewMode === 'three'" :gutter="12" data-test="editor-three-col">
          <el-col :xs="24" :md="5">
            <el-card shadow="never" class="mb12">
              <template #header><span>节点工具面板</span></template>
              <template v-if="canEditGraph">
                <p class="muted small">点击添加节点类型：</p>
                <div class="tool-btns">
                  <el-button v-for="k in WF_NODE_KINDS.filter((x) => x !== 'start')" :key="k" size="small" plain @click="addNode(k)">+ {{ WF_NODE_KIND_LABELS[k] }}</el-button>
                </div>
              </template>
              <p class="muted small mt8">选择节点查看详情或编辑：</p>
              <div class="tool-node-list">
                <el-button
                  v-for="(n, idx) in editorGraph.nodes"
                  :key="idx"
                  size="small"
                  text
                  :type="selectedEditorNodeIdx === idx ? 'primary' : 'default'"
                  @click="selectCanvasNode(idx)"
                >#{{ idx + 1 }} {{ n.code || '(空编码)' }}</el-button>
              </div>
            </el-card>
          </el-col>

          <el-col :xs="24" :md="11">
            <el-card shadow="never" class="mb12">
              <template #header><span>中央编排画布（拓扑展示 · 共 {{ editorGraph.nodes.length }} 节点 / {{ editorGraph.edges.length }} 连线）</span></template>
              <div class="canvas-chain" data-test="editor-canvas-chain">
                <template v-for="(item, orderIdx) in canvasFlowItems" :key="item.idx">
                  <div v-if="orderIdx > 0" class="canvas-connector">
                    <template v-if="item.incoming.length">
                      <div v-for="inc in item.incoming.slice(0, 2)" :key="inc.i" class="edge-caption">
                        ← {{ inc.e.from.trim() }} · <span class="cond-text">{{ edgeConditionSummary(inc.e) }}</span> · <el-tag size="small" effect="plain">priority {{ inc.e.priority }}</el-tag>
                      </div>
                    </template>
                    <div v-else class="edge-caption">↓（无直接连线入边）</div>
                  </div>
                  <div
                    class="node-card canvas-node"
                    :class="{ 'node-highlight': highlightCodes.includes(item.code) || item.errMsgs.length > 0 || item.n.code === '' }"
                    :data-node-code="item.code"
                    @click="selectCanvasNode(item.idx)"
                  >
                    <div class="node-head">
                      <strong>#{{ item.idx + 1 }} {{ WF_NODE_KIND_LABELS[item.n.kind] || item.n.kind }} · <code>{{ item.n.code || '(空)' }}</code></strong>
                      <div>
                        <el-tag v-if="item.errMsgs.length" size="small" type="danger">断路/异常</el-tag>
                        <el-button size="small" text type="primary" @click.stop="selectCanvasNode(item.idx)">定位</el-button>
                      </div>
                    </div>
                    <div class="small muted">名称：{{ item.n.name || item.n.code }} <span v-if="item.n.kind === 'approve'"> · 模式 {{ item.n.mode || '—' }} · 员工 {{ item.n.employeeIds.length }} / 角色 {{ item.n.roleIds.length }}</span></div>
                    <div v-if="item.errMsgs.length" class="small error-text mt4">{{ item.errMsgs[0] }}</div>
                    <div v-if="item.outgoing.length" class="mt4">
                      <div v-for="out in item.outgoing" :key="out.i" class="small edge-caption">
                        ↳ 至 <code>{{ out.e.to }}</code> ｜ {{ edgeConditionSummary(out.e) }} ｜ priority={{ out.e.priority }}{{ out.e.isDefault ? ' ｜ 默认' : '' }}
                      </div>
                    </div>
                  </div>
                </template>
              </div>
            </el-card>
          </el-col>

          <el-col :xs="24" :md="8">
            <el-card shadow="never" class="mb12" data-test="editor-node-settings">
              <template #header><span>右侧节点设置 {{ selectedEditorNode ? `（${selectedEditorNode.code}）` : '' }}</span></template>
              <el-empty v-if="!selectedEditorNode" description="请在画布或左侧选择节点" :image-size="56" />
              <template v-else-if="canEditGraph">
                <el-form label-position="top" size="small">
                  <div class="two-col">
                    <el-form-item label="节点编码 code（≤48，唯一）">
                      <el-input v-model="selectedEditorNode.code" placeholder="如 approve_1" @input="rerunPrecheck" />
                    </el-form-item>
                    <el-form-item label="节点名称 name（1～100 字，002 真实落库）">
                      <el-input v-model="selectedEditorNode.name" maxlength="100" show-word-limit data-test="node-name-input" @input="rerunPrecheck" />
                    </el-form-item>
                    <el-form-item label="节点类型 kind">
                      <el-select v-model="selectedEditorNode.kind" @change="onNodeKindChange(selectedEditorNode)">
                        <el-option v-for="k in WF_NODE_KINDS" :key="k" :label="`${WF_NODE_KIND_LABELS[k]} ${k}`" :value="k" />
                      </el-select>
                    </el-form-item>
                    <el-form-item label="表决模式 mode（approve 节点）">
                      <el-select v-if="selectedEditorNode.kind === 'approve'" v-model="selectedEditorNode.mode" placeholder="选择表决模式" @change="rerunPrecheck">
                        <el-option v-for="m in WF_VOTE_MODES" :key="m" :label="WF_VOTE_MODE_LABELS[m]" :value="m" />
                      </el-select>
                      <el-input v-else size="small" disabled value="非审批节点不适用" />
                    </el-form-item>
                  </div>
                  <el-form-item label="审批员工 employee_ids（指定员工规则）">
                    <el-select v-model="selectedEditorNode.employeeIds" multiple filterable allow-create default-first-option placeholder="输入员工 UUID 回车添加" @change="rerunPrecheck" />
                  </el-form-item>
                  <el-form-item label="审批角色 role_ids（逗号分隔 UUID）">
                    <el-input :model-value="nodeRoleText(selectedEditorNode)" placeholder="角色 UUID，逗号分隔" @input="(v: string) => { setNodeRoleText(selectedEditorNode!, v); rerunPrecheck() }" />
                  </el-form-item>
                  <div class="two-col">
                    <el-form-item label="超时提醒分钟 timeout_minutes">
                      <el-input-number v-model="selectedEditorNode.timeoutMinutes" :min="1" :max="525600" style="width: 100%" @change="rerunPrecheck" />
                    </el-form-item>
                    <el-form-item label="操作">
                      <el-button size="small" type="danger" plain :disabled="selectedEditorNode.kind === 'start'" @click="removeNode(selectedEditorNodeIdx); selectedEditorNodeIdx = 0">删除此节点</el-button>
                    </el-form-item>
                  </div>
                  <el-form-item label="字段权限 field_modes（键须在 form_spec 声明；取值 full / masked / hidden）">
                    <div style="width: 100%" data-test="node-field-modes">
                      <div v-if="editorFieldModeRows.length" style="display: flex; flex-direction: column; gap: 6px">
                        <div v-for="r in editorFieldModeRows" :key="r.field" style="display: flex; align-items: center; gap: 8px">
                          <code class="small" style="min-width: 90px; flex: 1; overflow: hidden; text-overflow: ellipsis" :title="r.field">{{ r.field }}</code>
                          <el-select
                            :model-value="r.mode"
                            size="small"
                            style="width: 200px"
                            data-test="node-field-mode-select"
                            :data-field="r.field"
                            @update:model-value="(v: string | undefined) => setNodeFieldMode(r.field, v || '')"
                          >
                            <el-option label="默认（不设置）" value="" />
                            <el-option v-for="fm in WF_FIELD_MODE_VALUES" :key="fm" :label="WF_FIELD_MODE_LABELS[fm]" :value="fm" />
                          </el-select>
                        </div>
                      </div>
                      <div v-else class="small muted" data-test="node-field-modes-empty">
                        当前 form_spec 未声明字段码。在上方 form_spec 的 fields / controls / items / editable / required 数组中声明字段码（如 {"fields":["amount","tax"]}）后，即可在此为该字段配置 full / masked / hidden。
                      </div>
                      <div class="small muted mt4">非空配置随 002 以 field_modes 对象提交并由后端强校验（未声明字段码返回 422 10_002_GRAPH_INVALID）。</div>
                    </div>
                  </el-form-item>
                </el-form>
              </template>
              <template v-else>
                <el-descriptions :column="1" border size="small">
                  <el-descriptions-item label="编码 / 名称">{{ selectedEditorNode.code }} / {{ selectedEditorNode.name }}</el-descriptions-item>
                  <el-descriptions-item label="字段权限 field_modes">{{ Object.keys(selectedEditorNode.fieldModes || {}).length ? JSON.stringify(selectedEditorNode.fieldModes) : '未单独设置' }}</el-descriptions-item>
                  <el-descriptions-item label="类型">{{ selectedEditorNode.kind }}</el-descriptions-item>
                  <el-descriptions-item label="表决模式">{{ selectedEditorNode.mode || '—' }}</el-descriptions-item>
                  <el-descriptions-item label="指定员工规则数">{{ selectedEditorNode.employeeIds.length }}</el-descriptions-item>
                  <el-descriptions-item label="角色规则数">{{ selectedEditorNode.roleIds.length }}</el-descriptions-item>
                  <el-descriptions-item label="超时分钟">{{ selectedEditorNode.timeoutMinutes ?? '—' }}</el-descriptions-item>
                </el-descriptions>
              </template>
            </el-card>
          </el-col>
        </el-row>

        <!-- 线性节点清单视图 -->
        <el-card v-else shadow="never" class="mb12" data-test="editor-linear-list">
          <template #header><span>线性节点清单（共 {{ editorGraph.nodes.length }} 行；断路/异常行标红显示原因）</span></template>
          <el-table :data="canvasFlowItems" size="small" border :row-class-name="linearRowClass">
            <el-table-column label="#" width="60"><template #default="{ row }">{{ row.idx + 1 }}</template></el-table-column>
            <el-table-column label="节点编码" min-width="110"><template #default="{ row }"><code>{{ row.code || '(空)' }}</code></template></el-table-column>
            <el-table-column label="名称 / 类型" min-width="150">
              <template #default="{ row }">
                <div>{{ row.n.name }}（{{ WF_NODE_KIND_LABELS[row.n.kind] || row.n.kind }}）</div>
                <div v-if="Object.keys(row.n.fieldModes || {}).length" class="small muted mono">field_modes: {{ JSON.stringify(row.n.fieldModes) }}</div>
              </template>
            </el-table-column>
            <el-table-column label="模式 / 处理人规则" min-width="150">
              <template #default="{ row }">{{ row.n.mode || '—' }} · 员工 {{ row.n.employeeIds.length }} / 角色 {{ row.n.roleIds.length }}</template>
            </el-table-column>
            <el-table-column label="出口条件与优先级" min-width="200">
              <template #default="{ row }">
                <div v-for="out in row.outgoing" :key="out.i" class="small">{{ out.e.to }} ｜ {{ edgeConditionSummary(out.e) }} ｜ p={{ out.e.priority }}</div>
              </template>
            </el-table-column>
            <el-table-column label="预检状态" min-width="200">
              <template #default="{ row }">
                <template v-if="row.errMsgs.length">
                  <el-tag size="small" type="danger">错误</el-tag>
                  <div v-for="m in row.errMsgs" :key="m" class="small error-text">{{ m }}</div>
                </template>
                <el-tag v-else size="small" type="success" effect="plain">通过</el-tag>
              </template>
            </el-table-column>
            <el-table-column label="操作" width="90" fixed="right">
              <template #default="{ row }"><el-button size="small" text type="primary" @click="locateLinearNode(row.idx, row.code)">定位</el-button></template>
            </el-table-column>
          </el-table>
        </el-card>

        <!-- 连线编辑面板（仅具 002 权限可编辑） -->
        <el-row v-if="canEditGraph" :gutter="12">
          <el-col :span="24">
            <el-card shadow="never" class="mb12">
              <template #header>
                <div class="card-head">
                  <span>连线与分支条件编辑（共 {{ editorGraph.edges.length }} 条；分支与匹配冲突在此调整）</span>
                  <el-button size="small" type="primary" plain @click="addEdge">+ 添加连线</el-button>
                </div>
              </template>
              <p class="muted small mb8">条件结构 <code>{field, operator, value}</code>；非默认条件边按 priority <strong>升序</strong>（越小越先）匹配，未命中时走默认出口。同一来源 priority 唯一、默认出口最多一条。</p>
              <div v-for="(e, idx) in editorGraph.edges" :key="idx" class="node-card" :class="{ 'node-highlight': editorValidation.errors.some((er) => er.edgeIndexes.includes(idx)) }">
                <div class="node-head">
                  <strong>连线 #{{ idx + 1 }}</strong>
                  <div>
                    <el-button v-if="!e.isDefault" size="small" text type="primary" @click="setDefaultEdge(idx)">设为默认</el-button>
                    <el-button size="small" text type="danger" @click="editorGraph.edges.splice(idx, 1); rerunPrecheck()">删除</el-button>
                  </div>
                </div>
                <div class="edge-row">
                  <el-select v-model="e.from" size="small" filterable placeholder="起点 from" @change="rerunPrecheck">
                    <el-option v-for="n in editorGraph.nodes" :key="n.code" :label="n.code" :value="n.code" />
                  </el-select>
                  <span>→</span>
                  <el-select v-model="e.to" size="small" filterable placeholder="终点 to" @change="rerunPrecheck">
                    <el-option v-for="n in editorGraph.nodes" :key="n.code" :label="n.code" :value="n.code" />
                  </el-select>
                </div>
                <div class="edge-row mt6">
                  <el-checkbox v-model="e.isDefault" size="small" @change="(v: boolean) => { if (v) setDefaultEdge(idx); else rerunPrecheck() }">默认出口</el-checkbox>
                  <template v-if="!e.isDefault">
                    <el-checkbox v-model="e.hasCondition" size="small" @change="rerunPrecheck">条件</el-checkbox>
                    <el-input-number v-model="e.priority" size="small" :min="-100000" :max="100000" controls-position="right" style="width: 90px" @change="rerunPrecheck" />
                  </template>
                </div>
                <template v-if="!e.isDefault && e.hasCondition">
                  <div class="edge-row mt6">
                    <el-input v-model="e.field" size="small" placeholder="字段如 amount" @input="rerunPrecheck" />
                    <el-select v-model="e.operator" size="small" @change="rerunPrecheck">
                      <el-option v-for="op in CONDITION_OPERATORS" :key="op.value" :label="op.value" :value="op.value" />
                    </el-select>
                    <el-input v-model="e.value" size="small" placeholder="值如 5000" @input="rerunPrecheck" />
                  </div>
                  <el-input v-model="e.conditionJson" size="small" class="mt6" placeholder="可选：完整 condition JSON（填写后优先生效）" @input="rerunPrecheck" />
                </template>
              </div>
            </el-card>
          </el-col>
        </el-row>

        <el-card shadow="never" class="mb12" data-test="graph-precheck-panel">
          <template #header>
            <div class="card-head">
              <span>预检结果（拓扑排序、环路、可达性、U1 默认出口/优先级唯一、10_002_PATH_AMBIGUOUS）</span>
              <WfTag :label="editorValidation.ok ? '预检通过（允许保存）' : `预检未通过（${editorValidation.errors.length} 项错误）`" :type="editorValidation.ok ? 'success' : 'danger'" />
            </div>
          </template>
          <div class="mb8">
            <span class="small muted">拓扑顺序：</span>
            <el-tag v-for="(c, i) in editorValidation.topoOrder" :key="c" size="small" effect="plain" class="mr6">{{ i + 1 }}. {{ c }}</el-tag>
          </div>
          <div v-for="(er, i) in editorValidation.errors" :key="i" class="graph-issue error-issue">
            <el-tag type="danger" size="small">错误</el-tag>
            <span>{{ er.message }}</span>
            <el-button v-if="er.nodeCodes.length" size="small" text type="primary" @click="locateGraphIssue(er.nodeCodes)">定位节点</el-button>
          </div>
          <div v-for="(w, i) in editorValidation.warnings" :key="'w' + i" class="graph-issue warn-issue">
            <el-tag type="warning" size="small">提示</el-tag>
            <span>{{ w.message }}</span>
          </div>
          <el-button v-if="!editorValidation.ok && editorValidation.errors.some((e) => e.kind === 'multiple_default' || e.kind === 'ambiguous_path') && editorGraph.nodes.length > 0" size="small" class="mt8" plain @click="markDefaultForSelected(editorGraph.edges[0]?.from || '')">
            尝试将首个来源节点的首条出口设为默认（消除多默认/部分歧义）
          </el-button>
        </el-card>
      </div>
    </el-drawer>

    <el-drawer v-model="recordDrawerVisible" :title="recordDrawerTitle" size="46%">
      <el-descriptions :column="1" border size="small">
        <el-descriptions-item v-for="(val, key) in recordDrawerData || {}" :key="String(key)" :label="String(key)">
          <span class="mono wrap">{{ typeof val === 'object' ? JSON.stringify(val) : String(val ?? '—') }}</span>
        </el-descriptions-item>
      </el-descriptions>
    </el-drawer>
  </div>
</template>

<style scoped>
.wf-page { padding: 4px 2px 24px; }
.page-header { display: flex; justify-content: space-between; align-items: flex-start; gap: 12px; flex-wrap: wrap; margin-bottom: 14px; }
.page-header h2, .page-header h3 { margin: 0 0 6px; display: flex; align-items: center; gap: 8px; }
.muted { color: var(--el-text-color-secondary); }
.small { font-size: 12px; }
.mono { font-family: ui-monospace, monospace; font-size: 12px; }
.wrap { word-break: break-all; white-space: normal; }
.mb12 { margin-bottom: 12px; }
.mb8 { margin-bottom: 8px; }
.mt12 { margin-top: 12px; }
.mt8 { margin-top: 8px; }
.mt6 { margin-top: 6px; }
.mr6 { margin-right: 6px; }
.mb4 { margin-bottom: 4px; }
.master-grid { display: grid; grid-template-columns: minmax(340px, 460px) 1fr; gap: 12px; align-items: start; }
@media (max-width: 1280px) { .master-grid { grid-template-columns: 1fr; } }
.card-head { display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px; }
.filter-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 0 10px; }
.filter-actions, .btn-group, .header-actions { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
.btn-group .el-button + .el-button { margin-left: 0; }
.two-col { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
.json-pre { margin: 0; font-size: 12px; max-height: 280px; overflow: auto; background: var(--el-fill-color-light); padding: 8px; border-radius: 4px; }
.sub-title { margin: 6px 0; font-size: 13px; }
.node-card { border: 1px solid var(--el-border-color); border-radius: 6px; padding: 8px; margin-bottom: 8px; transition: background 0.2s, border-color 0.2s; }
.node-highlight { border-color: var(--el-color-danger); background: var(--el-color-danger-light-9); }
.node-head { display: flex; justify-content: space-between; align-items: center; margin-bottom: 6px; }
.node-grid { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 6px; }
.edge-row { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
.edge-row .el-select, .edge-row .el-input { flex: 1; min-width: 90px; }
.graph-issue { display: flex; gap: 8px; align-items: center; padding: 6px 8px; border-radius: 4px; margin-bottom: 4px; font-size: 12px; }
.error-issue { background: var(--el-color-danger-light-9); }
.warn-issue { background: var(--el-color-warning-light-9); }
.editor-wrap { padding: 0 4px 20px; }
.tool-btns { display: flex; flex-wrap: wrap; gap: 6px; }
.tool-btns .el-button { margin-left: 0; }
.tool-node-list { display: flex; flex-direction: column; align-items: stretch; max-height: 260px; overflow-y: auto; }
.tool-node-list .el-button { justify-content: flex-start; margin-left: 0; }
.canvas-chain { background: var(--el-fill-color-lighter); border-radius: 6px; padding: 8px; }
.canvas-node { cursor: pointer; background: #fff; margin-bottom: 4px; }
.canvas-connector { padding: 4px 8px; color: var(--el-color-primary); font-size: 12px; }
.edge-caption { line-height: 1.5; word-break: break-all; }
.cond-text { color: var(--el-text-color-regular); }
.error-text { color: var(--el-color-danger); }
:deep(.linear-row-error td) { background: var(--el-color-danger-light-9) !important; }
</style>
