// 模块 10 纯逻辑规则：图预检、筛选白名单、游标分页、补正差异、状态机与错误码文案映射
// 所有函数无副作用、不使用当前系统时间做随机判断，便于 Vitest 稳定复现。

import {
  APPROVAL_RESOURCE_SPECS,
  SM_CATALOG,
  WF_INSTANCE_STATE_META,
  WF_NODE_KINDS,
  WF_PAUSE_KIND_LABELS,
  WF_ACTION_LABELS,
  WF_TASK_KIND_LABELS,
  WF_VERSION_STATE_META,
  WF_VOTE_MODE_LABELS,
  approvalSpecOf,
  findSmEdge,
  metaOf,
} from './workflowCatalog'

export const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

export function isUuid(value: unknown): boolean {
  return typeof value === 'string' && UUID_RE.test(value.trim())
}

export class WfLocalValidationError extends Error {
  readonly code = 'LOCAL_VALIDATION'
  readonly status = 0
  readonly field?: string

  constructor(message: string, field?: string) {
    super(message)
    this.name = 'WfLocalValidationError'
    this.field = field
  }
}

export function requireRowVersion(version: unknown, field = 'row_version'): number {
  if (typeof version !== 'number' || !Number.isSafeInteger(version) || version < 1) {
    throw new WfLocalValidationError('缺少对象的最新有效版本号（row_version），请先刷新最新数据后再提交。', field)
  }
  return version
}

export function charLength(value: string): number {
  return Array.from(value).length
}

export function validateReasonText(value: string | null | undefined, label: string, maxLen: number): string | null {
  const text = (value ?? '').trim()
  if (!text) return `请填写${label}（不能为空或纯空白）`
  if (charLength(text) > maxLen) return `${label}长度不能超过 ${maxLen} 个字符（当前 ${charLength(text)} 字）`
  return null
}

export function toIsoOrNull(value: unknown, fieldLabel: string): string | null {
  if (value === null || value === undefined || value === '') return null
  const raw = value instanceof Date ? value.toISOString() : String(value).trim()
  const d = new Date(raw)
  if (Number.isNaN(d.getTime())) {
    throw new WfLocalValidationError(`${fieldLabel}不是合法的日期时间格式`, fieldLabel)
  }
  return d.toISOString()
}

export function requireIso(value: unknown, fieldLabel: string, fieldKey: string): string {
  const iso = toIsoOrNull(value, fieldLabel)
  if (!iso) throw new WfLocalValidationError(`请选择${fieldLabel}`, fieldKey)
  return iso
}

export function formatDateTime(value: unknown): string {
  if (value === null || value === undefined || value === '') return '—'
  const d = new Date(String(value))
  if (Number.isNaN(d.getTime())) return String(value)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`
}

export function shortUuid(value: unknown): string {
  const s = String(value ?? '')
  return s.length > 12 ? `${s.slice(0, 8)}…${s.slice(-4)}` : s || '—'
}

// ---------- 委托派生有效期（仅作服务端未下发 validity 时的明确降级显示；优先使用服务端字段） ----------

export function deriveDelegationValidity(row: Record<string, unknown>, nowIso: string): string {
  if (row.validity && typeof row.validity === 'string') return row.validity
  if (row.revoked_at) return 'revoked'
  const startsAt = Date.parse(String(row.starts_at ?? ''))
  const endsAt = Date.parse(String(row.ends_at ?? ''))
  const now = Date.parse(nowIso)
  if (!Number.isNaN(endsAt) && now >= endsAt) return 'expired'
  if (!Number.isNaN(startsAt) && now < startsAt) return 'planned'
  return 'active'
}

export function ccReadStateOf(row: Record<string, unknown>): string {
  if (typeof row.read_state === 'string' && row.read_state) return row.read_state
  if (row.read_at) return 'read'
  if (row.read === true || row.read === 'true') return 'read'
  return 'unread'
}

export function pauseKindLabel(kind: unknown): string {
  const key = String(kind ?? '')
  return WF_PAUSE_KIND_LABELS[key] || key || '未知'
}

export function voteModeLabel(mode: unknown): string {
  return WF_VOTE_MODE_LABELS[String(mode ?? '')] || String(mode || '—')
}

export function actionDisplayLabel(action: unknown): string {
  const raw = String(action ?? '').trim()
  if (!raw) return '—'
  const known = WF_ACTION_LABELS[raw]
  if (known) return known
  const sm = findSmEdge(raw)
  if (sm) return `${sm.name}（${sm.code}）`
  return raw
}

// ---------- 游标分页导航栈 ----------

export interface CursorNav {
  stack: Array<string | null>
  current: string | null
}

export function cursorNavInit(): CursorNav {
  return { stack: [], current: null }
}

export function cursorNavNext(nav: CursorNav, nextCursor: string | null | undefined): CursorNav {
  if (!nextCursor) return nav
  return { stack: [...nav.stack, nav.current], current: nextCursor }
}

export function cursorNavPrev(nav: CursorNav): CursorNav {
  if (nav.stack.length === 0) return nav
  const stack = nav.stack.slice(0, -1)
  return { stack, current: nav.stack[nav.stack.length - 1] ?? null }
}

export function cursorNavCanPrev(nav: CursorNav): boolean {
  return nav.stack.length > 0
}

export function cursorNavReset(): CursorNav {
  return { stack: [], current: null }
}

// ---------- 筛选参数白名单与构造（严格对齐后端 query.rs filter_whitelist） ----------

export interface WfRecordDef {
  resource: string
  kebab: string
  listApiNo: number
  readApiNo: number
  title: string
  filters: string[]
  uuidFilters: string[]
  boolFilters: string[]
  intFilters: string[]
  stateFilterValues?: string[]
}

export const WF_RECORD_DEFS: Record<string, WfRecordDef> = {
  wf_template: { resource: 'wf_template', kebab: 'wf-template', listApiNo: 22, readApiNo: 36, title: '流程模板', filters: ['active', 'resource', 'action', 'code', 'owner_id'], uuidFilters: ['owner_id'], boolFilters: ['active'], intFilters: [] },
  wf_version: { resource: 'wf_version', kebab: 'wf-version', listApiNo: 23, readApiNo: 37, title: '流程版本', filters: ['template_id', 'state', 'priority', 'owner_id'], uuidFilters: ['template_id', 'owner_id'], boolFilters: [], intFilters: ['priority'], stateFilterValues: Object.keys(WF_VERSION_STATE_META) },
  wf_node: { resource: 'wf_node', kebab: 'wf-node', listApiNo: 24, readApiNo: 38, title: '节点定义', filters: ['version_id', 'kind', 'code'], uuidFilters: ['version_id'], boolFilters: [], intFilters: [], stateFilterValues: undefined },
  wf_edge: { resource: 'wf_edge', kebab: 'wf-edge', listApiNo: 25, readApiNo: 39, title: '连线定义', filters: ['from_id', 'to_id'], uuidFilters: ['from_id', 'to_id'], boolFilters: [], intFilters: [] },
  wf_simulation: { resource: 'wf_simulation', kebab: 'wf-simulation', listApiNo: 26, readApiNo: 40, title: '模拟记录', filters: ['version_id', 'passed'], uuidFilters: ['version_id'], boolFilters: ['passed'], intFilters: [] },
  wf_instance: { resource: 'wf_instance', kebab: 'wf-instance', listApiNo: 27, readApiNo: 41, title: '审批实例', filters: ['state', 'resource', 'object_id', 'applicant_id', 'version_id', 'action'], uuidFilters: ['object_id', 'applicant_id', 'version_id'], boolFilters: [], intFilters: [], stateFilterValues: Object.keys(WF_INSTANCE_STATE_META) },
  wf_step: { resource: 'wf_step', kebab: 'wf-step', listApiNo: 28, readApiNo: 42, title: '审批轮次', filters: ['instance_id', 'state', 'node_id', 'round_no'], uuidFilters: ['instance_id', 'node_id'], boolFilters: [], intFilters: ['round_no'], stateFilterValues: ['pending', 'processing', 'approved', 'rejected', 'invalid'] },
  wf_delegation: { resource: 'wf_delegation', kebab: 'wf-delegation', listApiNo: 29, readApiNo: 43, title: '限时委托', filters: ['from_id', 'to_id'], uuidFilters: ['from_id', 'to_id'], boolFilters: [], intFilters: [] },
  wf_task: { resource: 'wf_task', kebab: 'wf-task', listApiNo: 30, readApiNo: 44, title: '审批任务', filters: ['instance_id', 'step_id', 'state', 'assignee_id', 'kind'], uuidFilters: ['instance_id', 'step_id', 'assignee_id'], boolFilters: [], intFilters: [], stateFilterValues: ['pending', 'done', 'transferred', 'invalid'] },
  wf_action: { resource: 'wf_action', kebab: 'wf-action', listApiNo: 31, readApiNo: 45, title: '动作记录', filters: ['instance_id', 'task_id', 'action'], uuidFilters: ['instance_id', 'task_id'], boolFilters: [], intFilters: [] },
  wf_attachment: { resource: 'wf_attachment', kebab: 'wf-attachment', listApiNo: 32, readApiNo: 46, title: '附件关联', filters: ['instance_id', 'file_id', 'field_code'], uuidFilters: ['instance_id', 'file_id'], boolFilters: [], intFilters: [] },
  wf_cc: { resource: 'wf_cc', kebab: 'wf-cc', listApiNo: 33, readApiNo: 47, title: '抄送记录', filters: ['instance_id', 'recipient_id', 'read'], uuidFilters: ['instance_id', 'recipient_id'], boolFilters: ['read'], intFilters: [] },
  wf_pause: { resource: 'wf_pause', kebab: 'wf-pause', listApiNo: 34, readApiNo: 48, title: '异常时段', filters: ['instance_id', 'kind'], uuidFilters: ['instance_id'], boolFilters: [], intFilters: [] },
  wf_execution: { resource: 'wf_execution', kebab: 'wf-execution', listApiNo: 35, readApiNo: 49, title: '执行项', filters: ['instance_id', 'state'], uuidFilters: ['instance_id'], boolFilters: [], intFilters: [], stateFilterValues: ['pending', 'running', 'success', 'failed', 'unknown'] },
}

export function recordDefOf(key: string): WfRecordDef {
  const snake = key.includes('-') && !key.startsWith('wf_') ? key.replace(/-/g, '_') : key
  const norm = snake in WF_RECORD_DEFS ? snake : key.replace(/-/g, '_')
  const def = WF_RECORD_DEFS[norm]
  if (!def) throw new WfLocalValidationError(`未登记的记录资源类型：${key}`, 'resource')
  return def
}

export function kebabOfResource(resource: string): string {
  return recordDefOf(resource).kebab
}

function normBool(v: unknown, fieldKey: string): string {
  if (typeof v === 'boolean') return v ? 'true' : 'false'
  if (v === 'true' || v === 'false') return v
  throw new WfLocalValidationError(`布尔筛选 ${fieldKey} 仅支持 true / false`, fieldKey)
}

export function buildWfListQuery(
  recordKey: string,
  filters: Record<string, unknown>,
  page?: { limit?: number; cursor?: string | null },
): Record<string, string> {
  const def = recordDefOf(recordKey)
  const out: Record<string, string> = {}
  for (const [k, v] of Object.entries(filters || {})) {
    if (v === undefined || v === null || v === '') continue
    if (!def.filters.includes(k)) {
      throw new WfLocalValidationError(`筛选参数 ${k} 不在后端 ${def.resource} 白名单内（允许：${def.filters.join(', ')}）`, k)
    }
    if (def.uuidFilters.includes(k)) {
      if (!isUuid(String(v))) throw new WfLocalValidationError(`筛选参数 ${k} 须为合法 UUID`, k)
      out[k] = String(v).trim()
    } else if (def.boolFilters.includes(k)) {
      out[k] = normBool(v, k)
    } else if (def.intFilters.includes(k)) {
      const n = Number(v)
      if (!Number.isInteger(n)) throw new WfLocalValidationError(`筛选参数 ${k} 须为整数`, k)
      out[k] = String(n)
    } else {
      const s = String(v).trim()
      if (!s) continue
      if (s.length > 128) throw new WfLocalValidationError(`筛选参数 ${k} 长度不能超过 128`, k)
      if (k === 'state' && def.stateFilterValues && !def.stateFilterValues.includes(s)) {
        throw new WfLocalValidationError(`状态筛选值 ${s} 不在允许闭集内（可选：${def.stateFilterValues.join('/')}）`, k)
      }
      out[k] = s
    }
  }
  const limit = page?.limit ?? 20
  if (!Number.isInteger(limit) || limit < 1 || limit > 100) {
    throw new WfLocalValidationError('分页大小 limit 须为 1～100 的整数', 'limit')
  }
  out.limit = String(limit)
  if (page?.cursor) {
    if (page.cursor.length > 512) throw new WfLocalValidationError('游标长度超过 512 字符', 'cursor')
    out.cursor = page.cursor
  }
  return out
}

export function buildMyTasksQuery(
  filters: { due_before?: unknown },
  page?: { limit?: number; cursor?: string | null },
): Record<string, string> {
  for (const k of Object.keys(filters)) {
    if (k !== 'due_before' && filters[k as keyof typeof filters]) {
      throw new WfLocalValidationError(`待办列表仅支持服务端筛选 due_before（不支持 ${k}）`, k)
    }
  }
  const out: Record<string, string> = {}
  if (filters.due_before !== undefined && filters.due_before !== null && filters.due_before !== '') {
    out.due_before = requireIso(filters.due_before, '截止筛选时间', 'due_before')
  }
  const limit = page?.limit ?? 20
  if (!Number.isInteger(limit) || limit < 1 || limit > 100) {
    throw new WfLocalValidationError('分页大小 limit 须为 1～100 的整数', 'limit')
  }
  out.limit = String(limit)
  if (page?.cursor) out.cursor = page.cursor
  return out
}

export function buildMyApplicationsQuery(
  filters: { state?: unknown },
  page?: { limit?: number; cursor?: string | null },
): Record<string, string> {
  const out: Record<string, string> = {}
  if (filters.state !== undefined && filters.state !== null && filters.state !== '') {
    const s = String(filters.state).trim()
    if (!WF_INSTANCE_STATE_META[s]) {
      throw new WfLocalValidationError(`申请状态 ${s} 不在 SM1006-1 八态闭集内`, 'state')
    }
    out.state = s
  }
  const limit = page?.limit ?? 20
  if (!Number.isInteger(limit) || limit < 1 || limit > 100) {
    throw new WfLocalValidationError('分页大小 limit 须为 1～100 的整数', 'limit')
  }
  out.limit = String(limit)
  if (page?.cursor) out.cursor = page.cursor
  return out
}

export function buildMyCcQuery(
  filters: { read?: unknown },
  page?: { limit?: number; cursor?: string | null },
): Record<string, string> {
  const out: Record<string, string> = {}
  if (filters.read !== undefined && filters.read !== null && filters.read !== '') {
    out.read = normBool(filters.read, 'read')
  }
  const limit = page?.limit ?? 20
  if (!Number.isInteger(limit) || limit < 1 || limit > 100) {
    throw new WfLocalValidationError('分页大小 limit 须为 1～100 的整数', 'limit')
  }
  out.limit = String(limit)
  if (page?.cursor) out.cursor = page.cursor
  return out
}

// ---------- 流程图编排模型、预检与 002 载荷转换 ----------

export type WfFieldMode = 'full' | 'masked' | 'hidden'

export const WF_FIELD_MODE_VALUES: readonly WfFieldMode[] = ['full', 'masked', 'hidden']

export const WF_FIELD_MODE_LABELS: Record<WfFieldMode, string> = {
  full: '完整显示（full）',
  masked: '脱敏显示（masked）',
  hidden: '隐藏（hidden）',
}

export interface WfNodeDraft {
  code: string
  name: string
  fieldModes: Record<string, string>
  kind: string
  mode: string
  employeeIds: string[]
  roleIds: string[]
  timeoutMinutes: number | null
}

/**
 * 与后端 form_field_codes 对齐：递归收集 form_spec 中 controls/fields/items/editable/required
 * 下数组元素的字符串或 code/key/field/name 字段码，供 002 field_modes 键白名单本地预检。
 */
export function declaredFormFieldCodes(formSpec: unknown): string[] {
  const out = new Set<string>()
  const collect = (v: unknown): void => {
    if (Array.isArray(v)) {
      for (const item of v) {
        if (typeof item === 'string') {
          const s = item.trim()
          if (s) out.add(s)
        } else if (item && typeof item === 'object') {
          const map = item as Record<string, unknown>
          for (const key of ['code', 'key', 'field', 'name']) {
            const s = map[key]
            if (typeof s === 'string' && s.trim()) {
              out.add(s.trim())
              break
            }
          }
        }
      }
    } else if (v && typeof v === 'object') {
      const map = v as Record<string, unknown>
      for (const key of ['controls', 'fields', 'items', 'editable', 'required']) {
        if (map[key] !== undefined) collect(map[key])
      }
    }
  }
  collect(formSpec)
  return Array.from(out).sort()
}

export function cleanNodeFieldModes(raw: Record<string, string> | undefined): Record<string, string> {
  const out: Record<string, string> = {}
  for (const [k, v] of Object.entries(raw || {})) {
    const key = k.trim()
    const val = String(v ?? '').trim()
    if (key && val) out[key] = val
  }
  return out
}

export interface WfEdgeDraft {
  from: string
  to: string
  field: string
  operator: string
  value: string
  hasCondition: boolean
  conditionJson?: string
  priority: number
  isDefault: boolean
}

export interface WfGraphDraft {
  priority: number
  startsAt: string
  endsAt: string
  criteriaJson: string
  formSpecJson: string
  nodes: WfNodeDraft[]
  edges: WfEdgeDraft[]
}

export interface GraphIssue {
  level: 'error' | 'warning'
  kind: string
  message: string
  nodeCodes: string[]
  edgeIndexes: number[]
  field?: string
}

export interface GraphValidationResult {
  ok: boolean
  errors: GraphIssue[]
  warnings: GraphIssue[]
  topoOrder: string[]
  cycleNodes: string[]
}

export function defaultNodeDraft(code: string, kind: string, name?: string): WfNodeDraft {
  return {
    code,
    name: name || code,
    fieldModes: {},
    kind,
    mode: kind === 'approve' ? 'all' : '',
    employeeIds: [],
    roleIds: [],
    timeoutMinutes: kind === 'approve' ? 1440 : null,
  }
}

export function defaultEdgeDraft(from = '', to = ''): WfEdgeDraft {
  return { from, to, field: 'amount', operator: 'gte', value: '', hasCondition: false, conditionJson: '', priority: 1, isDefault: false }
}

export function defaultGraphDraft(): WfGraphDraft {
  return {
    priority: 10,
    startsAt: '2026-12-01T00:00:00Z',
    endsAt: '',
    criteriaJson: '{}',
    formSpecJson: '{}',
    nodes: [defaultNodeDraft('start', 'start', '发起'), defaultNodeDraft('end', 'end', '结束')],
    edges: [defaultEdgeDraft('start', 'end')],
  }
}

function parseJsonObject(text: string, label: string, fieldKey: string): Record<string, unknown> {
  const raw = (text || '').trim() || '{}'
  let parsed: unknown
  try {
    parsed = JSON.parse(raw)
  } catch {
    throw new WfLocalValidationError(`${label}不是合法 JSON`, fieldKey)
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    throw new WfLocalValidationError(`${label}必须为 JSON 对象`, fieldKey)
  }
  return parsed as Record<string, unknown>
}

export function buildConditionObject(edge: WfEdgeDraft): Record<string, unknown> | null {
  if (edge.isDefault || !edge.hasCondition) return null
  const jsonText = (edge.conditionJson || '').trim()
  if (jsonText) {
    return parseJsonObject(jsonText, `连线 ${edge.from}→${edge.to} 条件 JSON`, 'condition')
  }
  const field = edge.field.trim()
  if (!field) return null
  return { field, operator: edge.operator || 'eq', value: edge.value }
}

export function validateWfGraph(draft: WfGraphDraft): GraphValidationResult {
  const errors: GraphIssue[] = []
  const warnings: GraphIssue[] = []
  const cycleNodes: string[] = []
  const topoOrder: string[] = []

  let declaredFieldSet = new Set<string>()
  try {
    declaredFieldSet = new Set(declaredFormFieldCodes(JSON.parse((draft.formSpecJson || '').trim() || '{}')))
  } catch {
    declaredFieldSet = new Set<string>()
  }

  const codeToNode = new Map<string, WfNodeDraft>()
  draft.nodes.forEach((n, idx) => {
    const code = (n.code || '').trim()
    if (!code) {
      errors.push({ level: 'error', kind: 'empty_code', message: `第 ${idx + 1} 个节点编码不能为空`, nodeCodes: [], edgeIndexes: [] })
      return
    }
    if (charLength(code) > 48) {
      errors.push({ level: 'error', kind: 'code_too_long', message: `节点编码 ${code} 超过 48 字符`, nodeCodes: [code], edgeIndexes: [] })
    }
    if (codeToNode.has(code)) {
      errors.push({ level: 'error', kind: 'duplicate_code', message: `节点编码 ${code} 重复`, nodeCodes: [code], edgeIndexes: [] })
    } else {
      codeToNode.set(code, n)
    }
    if (!WF_NODE_KINDS.includes(n.kind as (typeof WF_NODE_KINDS)[number])) {
      errors.push({ level: 'error', kind: 'invalid_kind', message: `节点 ${code} 类型 ${n.kind} 不在允许闭集内`, nodeCodes: [code], edgeIndexes: [] })
    }
    const rawName = n.name === undefined || n.name === null ? '' : String(n.name)
    const nm = rawName.trim()
    if (rawName.length > 0 && !nm) {
      errors.push({ level: 'error', kind: 'node_name_blank', message: `节点 ${code} 的名称 name 不能全为空白字符（后端要求 1～100 字）`, nodeCodes: [code], edgeIndexes: [], field: 'name' })
    } else if (Array.from(nm).length > 100) {
      errors.push({ level: 'error', kind: 'node_name_too_long', message: `节点 ${code} 名称 name 超过 100 字上限（当前 ${Array.from(nm).length} 字）`, nodeCodes: [code], edgeIndexes: [], field: 'name' })
    }
    const fm = cleanNodeFieldModes(n.fieldModes)
    for (const [field, mode] of Object.entries(fm)) {
      if (!WF_FIELD_MODE_VALUES.includes(mode as WfFieldMode)) {
        errors.push({ level: 'error', kind: 'field_mode_value', message: `节点 ${code} 字段 ${field} 的 field_modes 取值 "${mode}" 非法，仅允许 full / masked / hidden`, nodeCodes: [code], edgeIndexes: [], field: 'field_modes' })
      }
      if (declaredFieldSet.size === 0 || !declaredFieldSet.has(field)) {
        errors.push({ level: 'error', kind: 'field_mode_undeclared', message: `节点 ${code} 的 field_modes 字段 "${field}" 未在 form_spec 声明（请先在 form_spec 的 fields/controls/items 等键声明该字段码）`, nodeCodes: [code], edgeIndexes: [], field: 'field_modes' })
      }
    }
    if (n.kind === 'approve') {
      const emp = n.employeeIds.filter(Boolean)
      const roles = n.roleIds.filter(Boolean)
      if (emp.length === 0 && roles.length === 0) {
        errors.push({ level: 'error', kind: 'missing_assignee', message: `审批节点 ${code} 必须配置审批员工或角色（防止无人可审）`, nodeCodes: [code], edgeIndexes: [], field: 'assignees' })
      }
      for (const id of emp) {
        if (!isUuid(id)) {
          errors.push({ level: 'error', kind: 'assignee_uuid', message: `审批节点 ${code} 的员工 ID ${id} 不是合法 UUID`, nodeCodes: [code], edgeIndexes: [], field: 'assignees' })
        }
      }
      for (const id of roles) {
        if (!isUuid(id)) {
          errors.push({ level: 'error', kind: 'assignee_uuid', message: `审批节点 ${code} 的角色 ID ${id} 不是合法 UUID`, nodeCodes: [code], edgeIndexes: [], field: 'assignees' })
        }
      }
      if (!n.mode || !['sequential', 'all', 'any'].includes(n.mode)) {
        errors.push({ level: 'error', kind: 'invalid_vote_mode', message: `审批节点 ${code} 须选择表决模式（会签/或签/串签）`, nodeCodes: [code], edgeIndexes: [], field: 'mode' })
      }
    }
    if (n.timeoutMinutes !== null && n.timeoutMinutes !== undefined) {
      if (!Number.isInteger(n.timeoutMinutes) || n.timeoutMinutes <= 0 || n.timeoutMinutes > 525600) {
        errors.push({ level: 'error', kind: 'invalid_timeout', message: `节点 ${code} 的超时分钟数须为 1～525600 的整数`, nodeCodes: [code], edgeIndexes: [], field: 'timeout_minutes' })
      }
    }
  })

  const starts = draft.nodes.filter((n) => n.kind === 'start').map((n) => n.code.trim()).filter(Boolean)
  const ends = draft.nodes.filter((n) => n.kind === 'end').map((n) => n.code.trim()).filter(Boolean)
  if (starts.length !== 1) {
    errors.push({ level: 'error', kind: 'start_count', message: `开始节点必须恰好 1 个（当前 ${starts.length} 个）`, nodeCodes: starts, edgeIndexes: [] })
  }
  if (ends.length < 1) {
    errors.push({ level: 'error', kind: 'end_count', message: '流程至少包含 1 个结束节点', nodeCodes: [], edgeIndexes: [] })
  }

  const adj = new Map<string, string[]>()
  const indegree = new Map<string, number>()
  for (const code of codeToNode.keys()) {
    adj.set(code, [])
    indegree.set(code, 0)
  }

  const outByFrom = new Map<string, number[]>()
  draft.edges.forEach((e, idx) => {
    const from = (e.from || '').trim()
    const to = (e.to || '').trim()
    if (!codeToNode.has(from) || !codeToNode.has(to)) {
      errors.push({ level: 'error', kind: 'dangling_edge', message: `连线 ${from || '?'}→${to || '?'} 引用了不存在的节点`, nodeCodes: [from, to].filter(Boolean), edgeIndexes: [idx] })
      return
    }
    if (from === to) {
      cycleNodes.push(from)
      errors.push({ level: 'error', kind: 'self_loop', message: `节点 ${from} 存在指向自身的自环连线`, nodeCodes: [from], edgeIndexes: [idx] })
    }
    adj.get(from)!.push(to)
    indegree.set(to, (indegree.get(to) || 0) + 1)
    const list = outByFrom.get(from) || []
    list.push(idx)
    outByFrom.set(from, list)
  })

  for (const end of ends) {
    const outs = outByFrom.get(end) || []
    if (outs.length > 0) {
      errors.push({ level: 'error', kind: 'end_outgoing', message: `结束节点 ${end} 不应存在出口连线`, nodeCodes: [end], edgeIndexes: outs })
    }
  }

  for (const [from, indexes] of outByFrom.entries()) {
    const defaults = indexes.filter((i) => draft.edges[i].isDefault)
    if (defaults.length > 1) {
      errors.push({ level: 'error', kind: 'multiple_default', message: `节点 ${from} 存在 ${defaults.length} 条默认出口（服务端唯一索引 uq_wf_edge_03 将拒绝写入）`, nodeCodes: [from], edgeIndexes: defaults })
    }
    const priorities = new Map<number, number[]>()
    for (const i of indexes) {
      const p = draft.edges[i].priority
      if (!Number.isInteger(p)) {
        errors.push({ level: 'error', kind: 'invalid_priority', message: `连线 ${draft.edges[i].from}→${draft.edges[i].to} 优先级须为整数`, nodeCodes: [from], edgeIndexes: [i] })
      }
      const arr = priorities.get(p) || []
      arr.push(i)
      priorities.set(p, arr)
    }
    for (const [p, group] of priorities.entries()) {
      if (group.length > 1) {
        errors.push({ level: 'error', kind: 'duplicate_priority', message: `节点 ${from} 的多条出口优先级 priority=${p} 重复（触发服务端 (from_id, priority) 唯一约束）`, nodeCodes: [from], edgeIndexes: group })
      }
    }
    const uncond = indexes.filter((i) => {
      const e = draft.edges[i]
      if (e.isDefault) return false
      if ((e.conditionJson || '').trim()) {
        try {
          const obj = JSON.parse(e.conditionJson!)
          return !obj || typeof obj !== 'object' || Array.isArray(obj) || Object.keys(obj).length === 0
        } catch {
          errors.push({ level: 'error', kind: 'condition_json', message: `连线 ${from}→${e.to} 条件 JSON 格式非法`, nodeCodes: [from], edgeIndexes: [i], field: 'condition' })
          return false
        }
      }
      return !e.hasCondition || !e.field.trim()
    })
    if (uncond.length > 1) {
      errors.push({ level: 'error', kind: 'ambiguous_path', message: `节点 ${from} 存在 ${uncond.length} 条非默认无条件出口，路由不唯一（服务端将返回 10_002_PATH_AMBIGUOUS）`, nodeCodes: [from], edgeIndexes: uncond })
    }
  }

  // 环检测（DFS 找环路径节点）
  const color = new Map<string, number>()
  const findCycles = (u: string, stack: string[]): void => {
    color.set(u, 1)
    stack.push(u)
    for (const v of adj.get(u) || []) {
      const c = color.get(v) || 0
      if (c === 0) findCycles(v, stack)
      else if (c === 1) {
        const pos = stack.indexOf(v)
        for (const code of stack.slice(pos)) {
          if (!cycleNodes.includes(code)) cycleNodes.push(code)
        }
      }
    }
    stack.pop()
    color.set(u, 2)
  }
  for (const code of codeToNode.keys()) {
    if ((color.get(code) || 0) === 0) findCycles(code, [])
  }
  if (cycleNodes.length > 0 && !errors.some((e) => e.kind === 'self_loop')) {
    errors.push({ level: 'error', kind: 'cycle', message: `流程图存在环路，涉及节点：${cycleNodes.join('、')}`, nodeCodes: [...cycleNodes], edgeIndexes: [] })
  }

  // Kahn 拓扑排序
  const queue = Array.from(indegree.entries()).filter(([, d]) => d === 0).map(([k]) => k).sort()
  const rem = new Map(indegree)
  while (queue.length > 0) {
    const u = queue.shift()!
    topoOrder.push(u)
    for (const v of adj.get(u) || []) {
      const nd = (rem.get(v) || 0) - 1
      rem.set(v, nd)
      if (nd === 0) queue.push(v)
    }
  }

  // 从 start 可达 & 可到达 end 的检查（即使存在其它错误也尽力给出定位提示）
  if (starts.length === 1 && ends.length >= 1) {
    const start = starts[0]
    const reachable = new Set<string>([start])
    const bfs = [start]
    while (bfs.length > 0) {
      const u = bfs.shift()!
      for (const v of adj.get(u) || []) {
        if (!reachable.has(v)) {
          reachable.add(v)
          bfs.push(v)
        }
      }
    }
    const unreachable = Array.from(codeToNode.keys()).filter((c) => !reachable.has(c))
    if (unreachable.length > 0) {
      errors.push({ level: 'error', kind: 'unreachable_from_start', message: `以下节点从 start 不可达（孤点/断路）：${unreachable.join('、')}`, nodeCodes: unreachable, edgeIndexes: [] })
    }
    const rev = new Map<string, string[]>()
    for (const [u, vs] of adj.entries()) {
      for (const v of vs) {
        const arr = rev.get(v) || []
        arr.push(u)
        rev.set(v, arr)
      }
    }
    const canReachEnd = new Set<string>(ends)
    const rbfs = [...ends]
    while (rbfs.length > 0) {
      const u = rbfs.shift()!
      for (const v of rev.get(u) || []) {
        if (!canReachEnd.has(v)) {
          canReachEnd.add(v)
          rbfs.push(v)
        }
      }
    }
    const noEndPath = Array.from(codeToNode.keys()).filter((c) => !canReachEnd.has(c))
    if (noEndPath.length > 0) {
      errors.push({ level: 'error', kind: 'no_path_to_end', message: `以下节点无法到达结束节点：${noEndPath.join('、')}`, nodeCodes: noEndPath, edgeIndexes: [] })
    }
  }

  if (!Number.isInteger(draft.priority) || draft.priority < -100000 || draft.priority > 1000000) {
    errors.push({ level: 'error', kind: 'version_priority', message: '版本优先级 priority 须为合法整数', nodeCodes: [], edgeIndexes: [], field: 'priority' })
  }
  const st = Date.parse(draft.startsAt)
  if (Number.isNaN(st)) {
    errors.push({ level: 'error', kind: 'starts_at', message: '版本生效时间 starts_at 非法', nodeCodes: [], edgeIndexes: [], field: 'starts_at' })
  }
  if (draft.endsAt) {
    const et = Date.parse(draft.endsAt)
    if (Number.isNaN(et) || (!Number.isNaN(st) && et <= st)) {
      errors.push({ level: 'error', kind: 'ends_at', message: '版本失效时间 ends_at 须晚于生效时间', nodeCodes: [], edgeIndexes: [], field: 'ends_at' })
    }
  }

  const approveCount = draft.nodes.filter((n) => n.kind === 'approve').length
  if (approveCount === 0) {
    warnings.push({
      level: 'warning',
      kind: 'no_approve_node',
      message: '当前流程未包含「审批（approve）」节点：002 允许保存草稿，但 003 模拟不会给出通过结果且 004 发布将被后端强制拒绝（422 10_004_GRAPH_INVALID）。请至少添加 1 个审批节点后再走模拟与发布。',
      nodeCodes: [],
      edgeIndexes: [],
      field: 'nodes',
    })
  }

  return { ok: errors.length === 0, errors, warnings, topoOrder, cycleNodes }
}

export function buildCreateVersionBody(draft: WfGraphDraft): Record<string, unknown> {
  const validation = validateWfGraph(draft)
  if (!validation.ok) {
    throw new WfLocalValidationError(validation.errors[0].message, validation.errors[0].field || 'graph')
  }
  const criteria = parseJsonObject(draft.criteriaJson, '匹配条件 criteria', 'criteria')
  const formSpec = parseJsonObject(draft.formSpecJson, '表单规范 form_spec', 'form_spec')
  return {
    priority: draft.priority,
    criteria,
    form_spec: formSpec,
    nodes: draft.nodes.map((n) => {
      const node: Record<string, unknown> = {
        code: n.code.trim(),
        kind: n.kind,
        name: (n.name || '').trim() || n.code.trim(),
      }
      const fm = cleanNodeFieldModes(n.fieldModes)
      if (Object.keys(fm).length > 0) node.field_modes = fm
      if (n.kind === 'approve' && n.mode) node.mode = n.mode
      const employeeIds = n.employeeIds.map((s) => s.trim()).filter(Boolean)
      const roleIds = n.roleIds.map((s) => s.trim()).filter(Boolean)
      const assignees: Record<string, unknown> = {}
      if (employeeIds.length > 0) assignees.employee_ids = employeeIds
      if (roleIds.length > 0) assignees.role_ids = roleIds
      if (Object.keys(assignees).length > 0) node.assignees = assignees
      if (n.timeoutMinutes !== null && n.timeoutMinutes !== undefined) node.timeout_minutes = n.timeoutMinutes
      return node
    }),
    edges: draft.edges.map((e) => {
      const cond = buildConditionObject(e)
      const edge: Record<string, unknown> = {
        from: e.from.trim(),
        to: e.to.trim(),
        priority: e.priority,
        is_default: Boolean(e.isDefault),
      }
      if (cond) edge.condition = cond
      return edge
    }),
    starts_at: requireIso(draft.startsAt, '版本生效时间', 'starts_at'),
    ends_at: draft.endsAt ? requireIso(draft.endsAt, '版本失效时间', 'ends_at') : null,
  }
}

function parseTimeoutMinutes(raw: unknown): number | null {
  if (raw === null || raw === undefined || raw === '') return null
  const n = Number(raw)
  if (Number.isNaN(n)) return null
  // DB deadline_days = timeout_minutes / 1440（后端 numeric），还原为整数分钟
  return Math.max(1, Math.round(n * 1440))
}

export function graphDraftFromEditorPayload(payload: Record<string, unknown>): WfGraphDraft {
  const version = (payload.version || {}) as Record<string, unknown>
  const rawNodes = Array.isArray(payload.nodes) ? (payload.nodes as Array<Record<string, unknown>>) : []
  const rawEdges = Array.isArray(payload.edges) ? (payload.edges as Array<Record<string, unknown>>) : []
  const idToCode = new Map<string, string>()
  const nodes: WfNodeDraft[] = rawNodes.map((n) => {
    const id = String(n.id || '')
    const code = String(n.code || '')
    if (id) idToCode.set(id, code)
    const spec = (n.assignee_spec || {}) as Record<string, unknown>
    const emp = Array.isArray(spec.employee_ids) ? (spec.employee_ids as unknown[]).map(String) : []
    const roles = Array.isArray(spec.role_ids) ? (spec.role_ids as unknown[]).map(String) : []
    const rawFm = n.field_modes && typeof n.field_modes === 'object' && !Array.isArray(n.field_modes) ? (n.field_modes as Record<string, unknown>) : {}
    const fieldModes: Record<string, string> = {}
    for (const [k, v] of Object.entries(rawFm)) fieldModes[k] = String(v ?? '')
    return {
      code,
      name: String(n.name || code),
      fieldModes,
      kind: String(n.kind || 'approve'),
      mode: String(n.vote_mode || (n.kind === 'approve' ? 'all' : '')),
      employeeIds: emp,
      roleIds: roles,
      timeoutMinutes: parseTimeoutMinutes(n.deadline_days),
    }
  })
  const edges: WfEdgeDraft[] = rawEdges.map((e) => {
    const expr = (e.expression && typeof e.expression === 'object' ? e.expression : null) as Record<string, unknown> | null
    const hasCond = Boolean(expr && Object.keys(expr).length > 0)
    return {
      from: idToCode.get(String(e.from_id || '')) || String(e.from_id || ''),
      to: idToCode.get(String(e.to_id || '')) || String(e.to_id || ''),
      field: hasCond ? String(expr!.field || '') : 'amount',
      operator: hasCond ? String(expr!.operator || 'eq') : 'gte',
      value: hasCond ? (expr!.value === undefined ? '' : String(expr!.value)) : '',
      hasCondition: hasCond,
      conditionJson: hasCond && !(expr && expr.operator && expr.field) ? JSON.stringify(expr) : '',
      priority: Number(e.priority ?? 1),
      isDefault: Boolean(e.is_default),
    }
  })
  return {
    priority: Number(version.priority ?? 10),
    startsAt: version.starts_at ? new Date(String(version.starts_at)).toISOString() : '2026-12-01T00:00:00Z',
    endsAt: version.ends_at ? new Date(String(version.ends_at)).toISOString() : '',
    criteriaJson: JSON.stringify(version.criteria ?? {}, null, 2),
    formSpecJson: JSON.stringify(version.form_spec ?? {}, null, 2),
    nodes,
    edges,
  }
}

// ---------- 表单差异与关键字段处理（补正 / 412 双栏对比） ----------

export interface FieldDiff {
  field: string
  before: unknown
  after: unknown
  critical: boolean
}

export function criticalFieldsForResource(resource?: string): string[] {
  return approvalSpecOf(resource || '')?.snapshotFields ?? []
}

function canonicalValue(v: unknown): string {
  if (v === undefined || v === null) return ''
  if (typeof v === 'object') return JSON.stringify(v)
  return String(v)
}

const DECIMAL_STR_RE = /^-?\d+(\.\d+)?$/

export function normalizeDecimalString(text: string): string {
  const s = text.trim()
  if (!DECIMAL_STR_RE.test(s)) return s
  const neg = s.startsWith('-')
  const body = neg ? s.slice(1) : s
  const [intPartRaw, fracPartRaw = ''] = body.split('.')
  const intPart = intPartRaw.replace(/^0+(?=\d)/, '') || '0'
  const fracPart = fracPartRaw.replace(/0+$/, '')
  const out = fracPart ? `${intPart}.${fracPart}` : intPart
  return out === '0' ? '0' : (neg ? `-${out}` : out)
}

export function jsonValuesEqualDecimal(a: unknown, b: unknown): boolean {
  const isNumLike = (v: unknown): v is string | number => (typeof v === 'number' && Number.isFinite(v)) || (typeof v === 'string' && DECIMAL_STR_RE.test(v.trim()))
  if (isNumLike(a) && isNumLike(b)) {
    return normalizeDecimalString(String(a)) === normalizeDecimalString(String(b))
  }
  if (Array.isArray(a) && Array.isArray(b)) {
    return a.length === b.length && a.every((x, i) => jsonValuesEqualDecimal(x, b[i]))
  }
  if (a && b && typeof a === 'object' && typeof b === 'object' && !Array.isArray(a) && !Array.isArray(b)) {
    const ka = Object.keys(a as Record<string, unknown>)
    const kb = Object.keys(b as Record<string, unknown>)
    if (ka.length !== kb.length) return false
    return ka.every((k) => k in (b as Record<string, unknown>) && jsonValuesEqualDecimal((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k]))
  }
  return a === b || (a === undefined && b === null) || (a === null && b === undefined)
}

/**
 * 精确对齐后端 service.rs supplement：`for field in spec.required_snapshot_fields { if let Some(new_val) = form.get(field) { 比对 snapshot[field] } }`。
 * 即：仅当关键字段在提交的 form 中显式出现且值与原快照顶层值不等（按十进制数值语义比较）时列为关键差异；
 * 未在 form 中携带的关键字段后端不检查，非关键字段后端不做关键变更拦截。
 */
export function diffSupplementAgainstSnapshot(
  snapshot: Record<string, unknown>,
  form: Record<string, unknown>,
  resource?: string,
): FieldDiff[] {
  const critical = criticalFieldsForResource(resource)
  const out: FieldDiff[] = []
  for (const k of critical) {
    if (!Object.prototype.hasOwnProperty.call(form, k)) continue
    const before = snapshot[k]
    const after = form[k]
    if (!jsonValuesEqualDecimal(before, after)) {
      out.push({ field: k, before, after, critical: true })
    }
  }
  return out
}

export function diffFormFields(before: unknown, after: unknown, resource?: string): FieldDiff[] {
  const a = (before && typeof before === 'object' ? before : {}) as Record<string, unknown>
  const b = (after && typeof after === 'object' ? after : {}) as Record<string, unknown>
  const criticalSet = new Set(criticalFieldsForResource(resource))
  const keys = Array.from(new Set([...Object.keys(a), ...Object.keys(b)])).sort()
  const out: FieldDiff[] = []
  for (const k of keys) {
    if (!jsonValuesEqualDecimal(a[k], b[k])) {
      out.push({ field: k, before: a[k], after: b[k], critical: criticalSet.has(k) })
    }
  }
  return out
}

export function restoreCriticalFields(
  originalSnapshot: Record<string, unknown>,
  editedForm: Record<string, unknown>,
  resource?: string,
): { form: Record<string, unknown>; restoredFields: string[] } {
  const critical = criticalFieldsForResource(resource)
  const next: Record<string, unknown> = { ...editedForm }
  const restored: string[] = []
  for (const key of critical) {
    if (key in originalSnapshot && !jsonValuesEqualDecimal(originalSnapshot[key], next[key])) {
      next[key] = originalSnapshot[key]
      restored.push(key)
    } else if (!(key in originalSnapshot) && Object.prototype.hasOwnProperty.call(next, key)) {
      delete next[key]
      restored.push(key)
    }
  }
  restored.sort()
  return { form: next, restoredFields: restored }
}

export function parseJsonRecord(text: string, label: string): Record<string, unknown> {
  return parseJsonObject(text, label, 'form')
}

export function topFieldPaths(obj: unknown, prefix = ''): string[] {
  if (!obj || typeof obj !== 'object' || Array.isArray(obj)) return []
  const out: string[] = []
  for (const [k, v] of Object.entries(obj as Record<string, unknown>)) {
    const p = prefix ? `${prefix}.${k}` : k
    out.push(p)
    if (v && typeof v === 'object' && !Array.isArray(v)) {
      out.push(...topFieldPaths(v, p))
    }
  }
  return out
}

// ---------- 状态机辅助 ----------

export function smGroup(smId: string) {
  return SM_CATALOG.find((g) => g.id === smId)
}

function targetStateLabel(smId: string, value: string): string {
  if (value === 'true') return '启用'
  if (value === 'false') return '停用'
  if (smId === 'SM1006-1') return metaOf(WF_INSTANCE_STATE_META, value).label
  if (smId === 'SM1002-1') return metaOf(WF_VERSION_STATE_META, value).label
  const generic: Record<string, string> = {
    processing: '审批中', approved: '已通过', rejected: '已驳回', invalid: '已失效',
    withdrawn: '已撤回', terminated: '已终止', paused: '已挂起', return: '待补正',
    done: '已办理', transferred: '已转交', planned: '待生效', active: '生效中',
    expired: '已到期', revoked: '已撤销', unread: '未读', read: '已读',
    running: '执行中', success: '执行成功', failed: '执行失败', unknown: '结果待核实',
  }
  return generic[value] || value
}

export function transitionsFrom(smId: string, currentState: unknown): Array<{ name: string; from: string; to: string; code: string; toLabel: string }> {
  const g = smGroup(smId)
  if (!g) return []
  const from = currentState === true ? 'true' : currentState === false ? 'false' : String(currentState ?? '')
  return g.edges
    .filter((e) => e.from === from)
    .map((e) => ({
      name: e.name,
      from: e.from,
      to: e.to,
      code: e.code,
      toLabel: targetStateLabel(smId, e.to),
    }))
}

export function instanceStateLabel(state: unknown): string {
  return metaOf(WF_INSTANCE_STATE_META, state).label
}

export function taskKindLabel(kind: unknown): string {
  return WF_TASK_KIND_LABELS[String(kind ?? '')] || String(kind || '—')
}

// ---------- 白名单资源与样本预检 ----------

export function isAllowedBinding(resource: string, action: string): { ok: boolean; reason?: string } {
  const spec = APPROVAL_RESOURCE_SPECS.find((s) => s.resource === resource)
  if (!spec) return { ok: false, reason: `资源 ${resource} 不在 ApprovalBindingSpec 白名单（26 类）内` }
  if (!spec.allowedActions.includes(action) && spec.canonicalAction !== action) {
    return { ok: false, reason: `动作 ${action} 不属于 ${resource} 允许动作（可选：${spec.allowedActions.join(', ')}）` }
  }
  if (!spec.snapshotSupported) {
    return { ok: false, reason: `资源 ${resource} 后端快照接口 snapshot_for 尚未实现，提交将被服务端拒绝（422 10_006_SOURCE_CHANGED）` }
  }
  return { ok: true }
}

export function validateSampleObject(sample: Record<string, unknown>): string | null {
  for (const key of ['dept_id', 'amount', 'entity_id', 'applicant_id']) {
    if (!(key in sample) || sample[key] === null || sample[key] === undefined || sample[key] === '') {
      return `样本缺少关键字段 ${key}（后端要求 dept_id、amount、entity_id、applicant_id 四键非空；注意 amount 不可为 null）`
    }
  }
  if (!isUuid(sample.applicant_id)) {
    return '样本 applicant_id 须为申请人的账号 UUID（iam_account.id，后端据其解析员工身份以排除自审）'
  }
  return null
}

export function validateDelegationForm(input: {
  toId: string
  selfEmployeeId: string | null
  resources: string[]
  maxAmount: string
  startsAt: string
  endsAt: string
}): string | null {
  if (!isUuid(input.toId)) return '请选择或填写受托人员工 UUID（to_id）'
  if (input.selfEmployeeId && input.toId.trim() === input.selfEmployeeId) {
    return '不能将审批权限委托给本人（服务端亦强制拦截 10_009_DELEGATION_CHAIN）'
  }
  if (input.resources.length === 0) return '请至少选择一个委托业务范围 resources（禁止通配 *）'
  for (const r of input.resources) {
    if (r === '*') return '不允许使用 "*" 通配全部业务资源'
    if (!approvalSpecOf(r)) return `委托范围包含非白名单资源：${r}`
  }
  if (input.maxAmount.trim()) {
    if (!/^\d{1,16}(\.\d{1,2})?$/.test(input.maxAmount.trim())) {
      return '金额上限 max_amount 须为非负十进制金额字符串，最多两位小数（如 "50000.00"）'
    }
  }
  const st = Date.parse(input.startsAt)
  const et = Date.parse(input.endsAt)
  if (Number.isNaN(st) || Number.isNaN(et) || et <= st) return '截止时间 ends_at 必须晚于开始时间 starts_at'
  return null
}

// ---------- 错误码可读文案与恢复策略映射 ----------

export interface WfIssueItem {
  field: string
  message: string
  row?: number | null
  code?: string
}

export interface WfErrorView {
  status: number
  code: string
  title: string
  hint: string
  actionKind: 'none' | 'refresh-version' | 'retry-network' | 'reset-cursor' | 'reset-filter' | 'clear-hidden' | 'relaunch' | 'restore-fields' | 'route-mine' | 'go-verify' | 'reauth'
  issues: WfIssueItem[]
  requestId?: string
  fieldKey?: string
  isLocal: boolean
  /** 412 STALE_VERSION 时后端 details.current_row_version 返回的服务端当前行版本 */
  currentRowVersion?: number
  /** 429 10_050_REMIND_LIMIT 时解析自 details.retry_after_secs 或 Retry-After 头的秒数 */
  retryAfterSecs?: number
  retryAt?: string
}

const CODE_RULES: Record<string, { title: string; hint: string; action?: WfErrorView['actionKind']; fieldKey?: string }> = {
  '10_001_ACTION_NOT_REGISTERED': { title: '审批绑定未在白名单登记', hint: '模板绑定的 resource / action 未通过 ApprovalBindingSpec 白名单校验，请改用下拉中的正式资源与动作。', fieldKey: 'action' },
  '10_002_GRAPH_INVALID': { title: '流程图结构或节点扩展字段校验未通过（422）', hint: '后端要求：节点 code 唯一非空、含开始与结束节点、连线端点存在且全图无环；节点 name 提供时须为 1～100 字；field_modes 须为对象，键必须在 form_spec 中声明、取值仅允许 full / masked / hidden。请按服务端具体原因定位修改后重试。', fieldKey: 'graph' },
  '10_002_PATH_AMBIGUOUS': { title: '流程路径不唯一（多出口歧义）', hint: '同一节点存在多条非默认的无条件出口，无法确定下一步路由。请为分支补充条件或为其中之一标记「默认出口」。', action: 'none', fieldKey: 'edges' },
  '10_003_SAMPLE_INCOMPLETE': { title: '模拟样本关键字段不完整', hint: '模拟样本必须同时包含非空的 dept_id、amount（金额不可为 null）、entity_id、applicant_id（申请人账号 UUID）。', fieldKey: 'sample' },
  '10_004_STATE': { title: '当前版本状态不允许发布', hint: '仅「草稿（draft）」状态的版本可发布。若版本已发布或已停用，请基于新版本复制后重走模拟与复核。', fieldKey: 'state' },
  '10_004_GRAPH_INVALID': { title: '发布被拦截：流程须至少包含 1 个审批节点', hint: '后端 004 发布强制校验版本至少包含 1 个「审批（approve）」节点（002 草稿允许暂存无审批节点的编排，003 模拟该项不通过，但发布一律拒绝）。请回到「流程模板与编排」为该模板新增审批节点并另存新版本，重新模拟通过后再发布。', action: 'refresh-version', fieldKey: 'nodes' },
  '10_004_MATCH_CONFLICT': { title: '发布冲突（编制复核同人/优先级冲突）', hint: '复核发布人不能与该模板的编制人（owner_id）为同一员工，或版本匹配优先级 priority 不高于同资源已发布版本。请由独立复核人操作或调大版本优先级。' },
  '10_004_STALE_SIMULATION': { title: '模拟结果失效或未通过', hint: '发布必须基于当前版本在 30 天内生成且 passed=true 的模拟记录。请重新执行模拟后再提交发布。', fieldKey: 'simulation_id' },
  '10_005_NO_TEMPLATE': { title: '无匹配的已发布流程', hint: '该业务资源与动作当前没有处于有效期内、已发布且模板启用的流程版本。请联系流程管理员/设计人完成配置与发布。' },
  '10_006_ACTION_NOT_REGISTERED': { title: '发起动作未在白名单登记', hint: '所选业务资源与动作组合不在 ApprovalBindingSpec 白名单内，请核对下拉建议。', fieldKey: 'action' },
  '10_006_APPROVAL_DUP': { title: '同一原单同动作已存在在途审批', hint: '系统已拦截四元组重复送审（U4 唯一约束），不会重复开单。可前往「我的申请」查看原在途实例进度。', action: 'route-mine' },
  '10_006_SOURCE_CHANGED': { title: '原单不存在、快照未实现或版本已变化', hint: '服务端返回 10_006_SOURCE_CHANGED：①原单源数据行 row_version 与所填 source_version 不一致（HTTP 409，请改为原单最新 row_version）；②object_id 不存在或该资源 snapshot_for 未实现快照（HTTP 422）。请核对原单真实 row_version 与对象 ID 后重试。', fieldKey: 'source_version' },
  '10_007_DELEGATE': { title: '委托办理凭证无效或已失效', hint: '委托已到期、被撤销或超出授权资源范围，当前账号无权继续办理该受托任务。请联系原审批人或流程主管。', action: 'refresh-version' },
  '10_007_SELF_REVIEW': { title: '禁止审批自己提交的申请（自审拦截）', hint: '服务端检测到申请人与当前审批人为同一人（同账号或同员工）并已拒绝。前端提示不替代服务端判定；系统将按回避规则重新派单或挂起为「无人可审」。', action: 'refresh-version' },
  '10_007_SOURCE_STALE': { title: '原单内容自审批后已变更（快照不一致）', hint: '审批关键字段与原单当前业务值不一致（防「批 A 执 B」），本次决定未生效。请要求申请人撤回或退回补正并重新发起审批。', action: 'refresh-version' },
  '10_007_STATE': { title: '实例当前状态不可作出该审批决定', hint: '实例可能已被撤回、挂起、终止或进入补正。请刷新任务与实例最新状态后再处理。', action: 'refresh-version' },
  '10_007_TASK_DECIDED': { title: '任务已被办理或已失效', hint: '该任务已被本人/他人办理、被或签其他同意关闭、或随转交/撤回失效。不会重复记录决定，请刷新待办列表。', action: 'refresh-version' },
  '10_008_ROUTE_INVALID': { title: '转交/加签目标不合规', hint: '目标人员不能为当前办理人、本人（禁止循环自转）或申请人本人（防止自审），且须为在职有效员工。请更换目标员工。', fieldKey: 'employee_id' },
  '10_008_STATE': { title: '当前任务状态不可转交/加签', hint: '仅「待办理（pending）」状态的任务可执行转交或加签，请刷新任务状态。', action: 'refresh-version' },
  '10_009_DELEGATION_CHAIN': { title: '委托链/循环委托冲突', hint: '禁止自委托、委托给非在职员工、转委托（A→B→C 链），且同一委托人/受托人同一时刻只允许一条未撤销的有效委托。如已有重叠委托请先由委托人本人撤销。', fieldKey: 'to_id' },
  '10_010_DECISION_FINAL': { title: '审批已终结，不可撤回', hint: '已通过、已驳回、已撤回或已终止的实例不可撤回。若需变更原单，请回到原业务模块重新发起。' },
  '10_011_RESTART_REQUIRED': { title: '关键字段或源单版本已变更，不可走补正', hint: '补正触发 10_011_RESTART_REQUIRED 有两种原因：①补正 form 改动了该资源 required_snapshot_fields 中的关键字段（可用「还原关键字段」改回原快照值后仅补正非关键说明）；②原业务单据 source_version 已在审批期间被外部修改（此类情况还原表单也无法补正，须撤回后重新发起申请）。下方已展示快照比对差异供您判断。', action: 'restore-fields' },
  '10_005_NO_TEMPLATE_LAUNCH': { title: '无匹配的已发布流程', hint: '该业务资源与动作当前无可用已发布流程版本。请联系流程管理员/设计人完成模板创建、模拟与复核发布后再发起。' },
  '10_011_STATE': { title: '当前实例不在可补正状态', hint: '仅「待补正（return）」状态的实例可执行补正提交。若已被并发撤回/补正，请刷新实例状态。', action: 'refresh-version' },
  '10_012_GUARD': { title: '执行项未配置有效业务核实器（422 禁止假闭环）', hint: '后端仅对声明了 verifier_spec 核实器的白名单资源开放核实（contract_version_verifier 对应 ct_version、contract_change_verifier 对应 ct_change、ticket_charge_verifier 对应 svc_charge）；未声明核实器或核实器与资源类型不匹配时拒绝人工置成功。', action: 'none', fieldKey: 'evidence_id' },
  '10_012_PROOF_CONFLICT': { title: '凭据或业务真实结果冲突，状态未变更（409）', hint: '后端核实器已读取原单真实结果，本次核实被拒绝的常见原因：① 凭据文件 evidence_id 在 sys_file 不存在或 status 非 ready（隔离/失效/编造 UUID）；② 原单已由本审批办理时，填写的 business_ref 与规范编号（格式 <resource>:<object_id>，如 ct_version:<原单UUID>）不一致；③ 原单尚未办理时却填写了非空 business_ref（声称已办但未办）；④ 原单已被其他审批锁定/办理（归属冲突）。执行状态保持 unknown 不变，已保留您填写的内容供比对修改。', action: 'none', fieldKey: 'business_ref' },
  '10_012_STATE': { title: '当前状态不允许 012 核实（422 仅限 unknown）', hint: '后端 012 仅接受执行项 state="unknown" 且所属审批实例 state="approved" 的记录：running / pending / failed / success 一律返回 422 10_012_STATE；若执行项仍为 unknown 但仍报此码，说明所属审批实例尚未通过或已非 approved，请先核对实例状态。', action: 'refresh-version' },
  '10_013_RESULT_UNKNOWN': { title: '执行结果尚未确认，禁止盲目重试', hint: '结果未知（unknown）时盲目重试可能造成重复扣款/重复入账，服务端已强制拒绝（422 10_013_RESULT_UNKNOWN）。请改由复核人点击「核实」确认业务实际结果。', action: 'go-verify' },
  '10_013_SOURCE_STALE': { title: '原业务单据版本已变化或状态失效，禁止重试', hint: '原单自审批通过后 row_version 已变更，原批准参数不再有效。系统不提供「忽略版本强制重试」开关，请在原业务模块核对原单或重新发起审批。', action: 'route-mine' },
  '10_013_STATE': { title: '当前执行状态不允许重试', hint: '仅「执行失败（failed）」且所属审批实例仍为「已通过（approved）」的执行项可重试。请刷新执行项状态。', action: 'refresh-version' },
  '10_015_STATE': { title: '模板启停状态不适用', hint: '目标模板可能已处于目标启停状态或版本冲突，请刷新模板列表后再操作。', action: 'refresh-version' },
  '10_018_STATE': { title: '当前版本状态不允许执行 018 停用（422）', hint: '018（固定尾码 sm1002-1-a03）按版本锁定行状态解析状态机边：published → disabled 执行 sm1002-1-a03，paused → disabled 自动执行 sm1002-1-a04（同源权限 api.10.018，响应 action_code 为实际执行边码）。当前版本不在 published 或 paused 状态（如已为 disabled 或仍为 draft），请刷新版本列表确认最新状态。', action: 'refresh-version' },
  '10_020_STATE': { title: '仅挂起状态实例可恢复（422）', hint: '020 仅允许「已挂起（paused）」状态实例恢复。当前实例已被并发恢复或状态已变化，本次请求被拒绝并已写拒绝审计（result=deny）；请点击刷新读取最新实例状态，不自动重提。', action: 'refresh-version' },
  '10_044_HIDDEN': { title: '该任务不在您的当前办理范围内（或已不可查看）', hint: '审批任务按行级归属隔离：同一实例中其他审批人名下的任务，非当前办理人读取时服务端统一返回 404 10_044_HIDDEN（与任务不存在同样返回 404，属正常数据隔离保护而非系统故障，不展示他人任务字段）。若您刚完成办理/转交或从旧链接进入，请点击下方「刷新我的待办（014）」查看最新可办任务；具 041 实例宽权限的流程主管/管理员可正常读取。', action: 'clear-hidden' },
  '10_021_STATE': { title: '当前实例状态不可终止', hint: '仅「审批中（processing）」「待补正（return）」「已挂起（paused）」状态可终止，终态实例不可再终止。', action: 'refresh-version' },
  '10_014_DELEGATE': { title: '检测到失效委托关联的未办任务', hint: '您的待办中存在由已撤销或已到期委托派生的任务，服务端拒绝返回混合列表。可清除筛选刷新重试；若仍 409，说明失效任务尚未被关闭，请通知流程管理员处理（已记录为后端口径风险）。', action: 'reset-filter' },
  '10_050_STATE': { title: '实例已终结，无需催办', hint: '当前实例已不在审批中/待补正/挂起状态（如已通过、已撤回或已终止），无需催办。', action: 'refresh-version' },
  '10_050_NO_PENDING': { title: '当前没有待办任务可催办（409）', hint: '服务端检查该实例当前已无 state="pending" 的待办任务（可能已被并发办理或流转），本次未发送催办。请刷新实例进度查看最新审批状态。', action: 'refresh-version' },
  '10_050_INSTANCE_RV_REQUIRED': { title: '缺少实例 row_version，未发送 050 催办', hint: '后端 050 强制 If-Match = 实例 wf_instance.row_version。当前账号无 api.10.041 实例详情权限，无法自动读取实例版本号。请在输入框填写已知实例 row_version（正整数）；若填 1 后返回 412，页面会给出服务端 details.current_row_version，点击「以最新版为基础重新编辑」即可自动填入，再由您手动重试。', action: 'none', fieldKey: 'instance_row_version' },
  '10_050_REMIND_LIMIT': { title: '催办冷却中（30 分钟冷却限制，429）', hint: '同一实例当前节点轮次在 30 分钟内只允许催办 1 次。请在冷却结束后手动重试，冷却期间请勿连续点击（服务端响应含 Retry-After 与 retry_after_secs）。', action: 'none' },
  '10_053_STATE': { title: '该委托当前状态不可撤销', hint: '仅「待生效（planned）」或「生效中（active）」的委托可提前撤销；已到期或已撤销的委托无需再操作。', action: 'refresh-version' },
  '10_053_HIDDEN': { title: '该委托记录不可见或不属于您可撤销范围', hint: '服务端对非本人或非授权撤销请求统一按 404 隐藏，不泄露他人委托存在性。请刷新列表。', action: 'clear-hidden' },
  '10_055_HIDDEN': { title: '该抄送不存在或不属于您的账号', hint: '抄送已读仅限接收人本人操作（按 account_id 比对），非本人或不存在返回 404。', action: 'clear-hidden' },
  '10_056_RESOURCE': { title: '原单资源不在白名单', hint: 'resource 须为 26 类 ApprovalBindingSpec 白名单资源之一，请从下拉中选择。', fieldKey: 'resource' },
  INVALID_FIELD: { title: '字段校验未通过（422）', hint: '请检查下方定位字段的取值格式与长度要求后重试，已填写内容已保留。' },
  CSRF_REQUIRED_LOCAL: { title: '缺少会话防伪令牌（CSRF）', hint: '系统正在或需要重新从 Cookie 会话恢复 CSRF 令牌；若自动恢复失败，请在右上角点击「恢复 CSRF」或重新登录后再提交。', action: 'reauth' },
  VERSION_REQUIRED: { title: '缺少原版本头 If-Match（428）', hint: '客户端缓存版本过旧或未携带有效原版本头 If-Match。请点下方按钮重新读取对象最新详情与 row_version（系统不会自动重放写请求），核对最新值后由您手动再次点击提交。', action: 'refresh-version' },
  '10_051_INCOMPLETE': { title: '版本编排数据不完整（409）', hint: '版本节点或连线存在缺失（如连线端点不存在）。已保留当前画布本地未提交内容，绝不以空数组覆盖；您可基于已有安全字段在本地修复后另存新版本。', action: 'none' },
  '10_051_VERSION_HIDDEN': { title: '目标版本不存在或不可见（404）', hint: '重开流程设计失败（版本不存在或不在当前账号范围内）。本地未提交草稿已保留，请核对版本 ID 或返回模板列表。', action: 'none' },
  '10_016_GUARD': { title: '模板恢复前置条件未满足（409）', hint: '恢复模板要求存在合规的已发布版本或其他业务前置未满足。请检查该模板是否已有 published 版本。', action: 'refresh-version' },
  '10_019_GUARD': { title: '版本恢复前置条件或冲突检查未通过（409）', hint: '恢复紧急暂停版本须风险已消除且与同模板其它已发布版本无匹配冲突。请核对在途清单与优先级冲突后再试。', action: 'refresh-version' },
  '10_019_STATE': { title: '已停用或非暂停版本不可直接恢复', hint: '仅「紧急暂停（paused）」状态版本可执行 019 恢复；已停用（disabled）版本不可直接恢复，请复制新版本重新模拟发布。', action: 'refresh-version' },
  '10_020_GUARD': { title: '原单已失效或无法派单，禁止恢复（409 10_020_GUARD）', hint: '020 恢复前原单重验/派单守卫未通过：可能原单已作废 void、已替换 replaced（ct_change 已撤回 withdrawn、svc_charge 已 declined 或原单已删除），或当前节点仍无可用审批人。实例保持「已挂起（paused）」且 row_version 不变、未结束原挂起时段、未写入成功办理动作，服务端已写入拒绝审计（result=deny）。若原单已作废/替换请重新发起审批，勿重复盲目恢复。', action: 'refresh-version' },
  '10_015_EVIDENCE': { title: '模板停用缺少必要凭据或复核（422）', hint: '服务端要求该边提供有效凭据依据。受 B5-BLK-02 附件基座阻断影响，当前前端暂停附件绑定入口，请联系流程主管处理。' },
  '10_016_EVIDENCE': { title: '模板恢复缺少必要凭据（422）', hint: '服务端要求提供有效凭据。受 B5-BLK-02 阻断影响前端暂停附件绑定，请联系流程主管处理。' },
  '10_017_EVIDENCE': { title: '版本紧急暂停缺少必要风险凭据（422）', hint: '紧停需有效风险凭据；受 B5-BLK-02 附件基座阻断影响，如服务端强制要求凭据请联系流程主管。' },
  '10_018_EVIDENCE': { title: '版本停用缺少必要凭据（422）', hint: '服务端要求提供有效凭据。受 B5-BLK-02 阻断影响前端暂停附件绑定，请联系流程主管处理。' },
  '10_019_EVIDENCE': { title: '版本恢复缺少必要凭据（422）', hint: '服务端要求提供有效凭据。受 B5-BLK-02 阻断影响前端暂停附件绑定，请联系流程主管处理。' },
  '10_020_EVIDENCE': { title: '实例恢复缺少必要凭据（422）', hint: '服务端要求提供有效凭据。受 B5-BLK-02 阻断影响前端暂停附件绑定，请联系流程主管处理。' },
  '10_021_EVIDENCE': { title: '实例终止缺少必要凭据（422）', hint: '服务端要求提供有效凭据。受 B5-BLK-02 阻断影响前端暂停附件绑定，请联系流程主管处理。' },
  STALE_VERSION: { title: '原版本已失效（412 STALE_VERSION 乐观并发冲突）', hint: '您编辑期间对象已被他人修改（If-Match 原版本与服务端当前 row_version 不一致）。请查看下方「本地待提交值 vs 服务端最新值」双栏对照，选择「以最新版为基础重新编辑」重读最新版本号后由您手动重新提交，或放弃本次修改；系统绝不自动合并重提。', action: 'refresh-version' },
  KEY_CONFLICT: { title: '幂等键冲突（KEY_CONFLICT）', hint: '同一 Idempotency-Key 被用于不同请求内容（模板编号重复亦由后端复用 KEY_CONFLICT 返回「模板编号已存在」）。若修改了参数，请点击重新发起以生成新幂等键；若原内容未变，请勿担心重复入账（同键同参服务端返回首次结果）。' },
}

export function isDelegateStaleError(err: unknown): boolean {
  return toErrorLike(err).code === '10_014_DELEGATE'
}

export function isCursorErrorCode(code: string): boolean {
  return /(?:_CURSOR)$/.test(code || '')
}

export function isFilterErrorCode(code: string): boolean {
  return /(?:_FILTER)$/.test(code || '')
}

export function isHiddenErrorCode(code: string, status: number): boolean {
  return status === 404 || /(?:_HIDDEN)$/.test(code || '')
}

function normalizeIssues(raw: unknown): WfIssueItem[] {
  if (!Array.isArray(raw)) return []
  return raw
    .map((x): WfIssueItem | null => {
      if (!x || typeof x !== 'object') return null
      const o = x as Record<string, unknown>
      return {
        field: String(o.field ?? o.name ?? ''),
        message: String(o.message ?? o.reason ?? ''),
        row: typeof o.row === 'number' ? o.row : null,
        code: o.code ? String(o.code) : undefined,
      }
    })
    .filter((x): x is WfIssueItem => x !== null && Boolean(x.message || x.field))
}

export function toErrorLike(err: unknown): {
  status: number
  code: string
  message: string
  issues: WfIssueItem[]
  requestId?: string
  field?: string
  isLocal: boolean
  details?: Record<string, unknown>
  retryAfter?: string
} {
  if (err instanceof WfLocalValidationError) {
    return { status: 0, code: err.code, message: err.message, issues: err.field ? [{ field: err.field, message: err.message }] : [], field: err.field, isLocal: true }
  }
  if (err && typeof err === 'object') {
    const o = err as Record<string, unknown>
    const status = typeof o.status === 'number' ? o.status : 0
    const code = typeof o.code === 'string' && o.code ? o.code : (status === 0 ? 'NETWORK_ERROR' : `HTTP_${status}`)
    const issues = normalizeIssues(o.issues || o.errors)
    const msg = String(o.message ?? o.error ?? (status === 0 ? '网络异常或请求未完成' : '请求失败'))
    const details = o.details && typeof o.details === 'object' && !Array.isArray(o.details) ? (o.details as Record<string, unknown>) : undefined
    const retryRaw = o.retryAfter ?? o.retry_after
    const retryAfter = typeof retryRaw === 'string' && retryRaw.trim() ? retryRaw.trim() : typeof retryRaw === 'number' ? String(retryRaw) : undefined
    return {
      status,
      code,
      message: msg,
      issues,
      requestId: o.requestId ? String(o.requestId) : o.request_id ? String(o.request_id) : undefined,
      field: issues.find((i) => i.field)?.field,
      isLocal: code === 'CSRF_REQUIRED_LOCAL' || code === 'LOCAL_VALIDATION',
      details,
      retryAfter,
    }
  }
  return { status: 0, code: 'NETWORK_ERROR', message: err instanceof Error ? err.message : '网络异常或请求未完成', issues: [], isLocal: false }
}

export function parseWfRetryAfterSecs(e: { details?: Record<string, unknown>; retryAfter?: string }): number | undefined {
  const fromDetails = e.details?.retry_after_secs
  if (fromDetails !== undefined && fromDetails !== null && fromDetails !== '') {
    const n = Number(fromDetails)
    if (Number.isFinite(n) && n >= 0) return Math.max(1, Math.ceil(n))
  }
  if (e.retryAfter) {
    const trimmed = e.retryAfter.trim()
    if (/^\d+$/.test(trimmed)) {
      const n = Number(trimmed)
      if (Number.isFinite(n) && n >= 0) return Math.max(1, n)
    }
    const asDate = Date.parse(trimmed)
    if (!Number.isNaN(asDate)) return Math.max(1, Math.ceil((asDate - Date.now()) / 1000))
  }
  return undefined
}

export function isStaleVersionError(err: unknown): boolean {
  const e = toErrorLike(err)
  return e.status === 412 || e.code === 'STALE_VERSION'
}

export function describeWfError(err: unknown, context?: { resource?: string }): WfErrorView {
  const e = toErrorLike(err)
  const issues = [...e.issues]
  let rule: { title: string; hint: string; action?: WfErrorView['actionKind']; fieldKey?: string } | undefined = CODE_RULES[e.code]

  if (e.code === 'KEY_CONFLICT' && /模板编号已存在|已存在/.test(e.message)) {
    rule = { title: '模板编码（code）已存在', hint: '编码重复（后端复用 409 KEY_CONFLICT 返回模板编号冲突，并非幂等键内容冲突）。请更换唯一的模板编码后重新提交，系统会为新内容自动分配新幂等键。', fieldKey: 'code' }
  }
  if (!rule && e.code === 'INVALID_FIELD' && issues.length > 0) {
    rule = { ...CODE_RULES.INVALID_FIELD, fieldKey: issues[0].field || undefined }
  }
  if (!rule && e.code === 'LOCAL_VALIDATION') {
    rule = { title: '本地输入预检未通过（尚未发送请求）', hint: e.message, fieldKey: e.field }
  }
  if (!rule && isCursorErrorCode(e.code)) {
    rule = { title: '分页游标已失效', hint: `游标格式不被接受（${e.code}）。请点击「清除游标回到第一页」重新拉取数据${context?.resource ? `（${context.resource}）` : ''}，不影响其他页签已加载内容。`, action: 'reset-cursor' }
  } else if (!rule && isFilterErrorCode(e.code)) {
    rule = { title: '筛选参数超出白名单或格式非法', hint: e.message ? `${e.message}。请恢复默认筛选后重新查询。` : '请检查筛选条件（仅白名单字段与枚举值可用），恢复默认后重查。', action: 'reset-filter' }
  }
  if (!rule && (e.status === 412 || e.code === 'STALE_VERSION')) rule = CODE_RULES.STALE_VERSION
  if (!rule && (e.status === 428 || e.code === 'VERSION_REQUIRED')) rule = CODE_RULES.VERSION_REQUIRED
  if (!rule && /^10_0\d{2}_STATE$/.test(e.code)) {
    rule = { title: `当前状态不支持该操作（${e.code}）`, hint: e.message ? `服务端提示：${e.message}。目标对象状态已变化或不满足状态机源状态前置，请刷新最新状态后再核对。` : '目标对象当前状态不满足状态机源状态前置，请刷新最新状态。', action: 'refresh-version' }
  }
  if (!rule && /^10_0\d{2}_GUARD$/.test(e.code)) {
    rule = { title: `业务前置守卫未通过（${e.code}）`, hint: e.message ? `服务端提示：${e.message}。请核对前置条件（原单状态/版本、人员冲突、配额或凭据有效性）后重试。` : '操作未通过服务端业务前置守卫，请核对原单状态与前置条件。', action: e.status === 409 ? 'refresh-version' : 'none' }
  }

  if (e.code === 'INVALID_FIELD' && (e.field === 'reason' || issues.some((i) => i.field === 'reason'))) {
    const msg = issues.find((i) => i.field === 'reason')?.message || e.message
    rule = {
      title: '字段 reason 校验未通过（422 INVALID_FIELD）',
      hint: `${msg || 'reason 不符合必填或长度要求'}。020 恢复要求 Body 携带必填字段 reason（trim 后 1～500 字符），缺失/纯空白/超长服务端均返回 422 并写拒绝审计（sys_audit result=deny），实例保持原状态；050 催办理由选填上限 300 字符。已保留本地已填写内容，未写入业务数据。`,
      action: 'none',
      fieldKey: 'reason',
    }
  }
  if (!rule) {
    if (e.isLocal || e.code === 'LOCAL_VALIDATION') {
      rule = { title: '本地校验提示', hint: e.message, fieldKey: e.field }
    } else if (e.status === 0 || e.code === 'NETWORK_ERROR' || e.code === 'ECONNRESET' || e.code === 'UND_ERR_CONNECT_TIMEOUT') {
      rule = { title: '网络异常或响应超时（结果未确认）', hint: '请求可能已到达服务端但响应丢失，无法直接认定写入失败。请点击「沿用原幂等键重试」：内容未改时沿用同一 Idempotency-Key，服务端若已成功会原样返回首次结果而不重复记账/派单；若需先确认现状，也可点击「刷新最新数据」核对列表。', action: 'retry-network' }
    } else if (e.status === 401) {
      rule = { title: '登录会话已过期或失效', hint: '当前登录状态已失效（401），请重新登录后再办理。', action: 'reauth' }
    } else if (e.status === 403) {
      rule = { title: '无操作权限（服务端逐对象鉴权拒绝）', hint: `服务端返回 403（${e.code}）：当前账号缺少对应 api.10.* 权限点，或不在该对象/数据范围内。页面未展示越权数据，也不会通过前端隐藏按钮绕过鉴权。请使用具备相应权限的账号或联系权限管理员。` }
    } else if (isHiddenErrorCode(e.code, e.status)) {
      rule = { title: '目标不存在或当前账号不可见（404 反枚举）', hint: `服务端返回 ${e.code}。目标记录可能不存在、已被删除/并发关闭，或您不在其可见范围（申请人/参与办理人/本人接收人）。系统不区分「不存在」与「无权限」以避免探测他人单据。建议关闭详情并刷新列表。`, action: 'clear-hidden' }
    } else if (e.status === 429) {
      rule = { title: '请求过于频繁（429 限流）', hint: '请按 Retry-After 提示稍后手动重试，不要连续点击按钮。' }
    } else if (e.status === 500 || e.code === 'INTERNAL') {
      rule = { title: '服务端返回内部错误（500 INTERNAL）', hint: '服务端未返回业务成功（/records/* 鉴权拒绝按契约应返回 403、行范围不可见返回对应 10_0xx_HIDDEN，若遇到 500 请记录下方 request_id 联系管理员排查）。请先点击刷新核对目标是否已落库或状态是否已变化，切勿盲目重复新建或重复提交。', action: 'refresh-version' }
    } else if (e.status >= 503) {
      rule = { title: `服务暂不可用（${e.status}）`, hint: '服务或依赖暂时不可用。请先刷新查询确认业务对象当前状态，未确认前请勿重复提交新建。', action: 'refresh-version' }
    } else if (e.status === 409) {
      rule = { title: `业务状态冲突（409 ${e.code}）`, hint: e.message || '对象状态已发生变化或存在并发冲突。请刷新最新状态后重试。', action: 'refresh-version' }
    } else if (e.status === 422 || e.status === 400) {
      rule = { title: `参数或业务规则校验未通过（${e.status}）`, hint: e.message || '请求内容未通过服务端校验。已保留您填写的内容供修改后重试。', fieldKey: e.field }
    } else {
      rule = { title: `操作未完成（${e.status || ''} ${e.code}）`, hint: e.message || '操作未成功，请刷新列表核实最新状态。', action: 'refresh-version' }
    }
  }

  let hint =
    e.code === 'INVALID_FIELD' && issues.length === 0 && e.message && e.message !== '请求失败'
      ? `${e.message}（已保留已填写内容，未写入数据）`
      : rule.hint || e.message

  const serverReasonCodes = new Set(['10_002_GRAPH_INVALID', '10_004_GRAPH_INVALID', '10_012_PROOF_CONFLICT', '10_012_STATE', '10_020_GUARD'])
  if (serverReasonCodes.has(e.code) && e.message && e.message !== '请求失败' && !hint.includes(e.message)) {
    hint = `${hint}\n服务端具体原因：${e.message}`
  }
  if (e.status === 412 || e.code === 'STALE_VERSION') {
    const rv = Number(e.details?.current_row_version)
    if (Number.isSafeInteger(rv) && rv > 0) {
      hint += `\n服务端当前 row_version = ${rv}（取自响应 details.current_row_version）。`
    }
  }
  const retryAfterSecs = e.code === '10_050_REMIND_LIMIT' || e.status === 429 ? parseWfRetryAfterSecs(e) : undefined
  if (e.code === '10_050_REMIND_LIMIT') {
    const retryAt = typeof e.details?.retry_at === 'string' ? e.details.retry_at : undefined
    if (retryAfterSecs !== undefined) {
      hint += `\n服务端 Retry-After / retry_after_secs：${retryAfterSecs} 秒（约 ${Math.ceil(retryAfterSecs / 60)} 分钟）${retryAt ? `，预计可重试时间 ${formatDateTime(retryAt)}` : ''}。冷却结束后按钮将自动恢复可点，请手动再次提交。`
    } else if (retryAt) {
      hint += `\n服务端预计可重试时间：${formatDateTime(retryAt)}。`
    }
  }

  const currentRvRaw = Number(e.details?.current_row_version)
  return {
    status: e.status,
    code: e.code,
    title: rule.title,
    hint,
    actionKind: rule.action || 'none',
    issues,
    requestId: e.requestId,
    fieldKey: rule.fieldKey || e.field,
    isLocal: e.isLocal,
    currentRowVersion: Number.isSafeInteger(currentRvRaw) && currentRvRaw > 0 ? currentRvRaw : undefined,
    retryAfterSecs,
    retryAt: typeof e.details?.retry_at === 'string' ? (e.details.retry_at as string) : undefined,
  }
}

export function fieldIssueText(issue: WfIssueItem): string {
  return `${issue.field || '表单'}${issue.row !== null && issue.row !== undefined ? `（第 ${issue.row} 行/节点）` : ''}：${issue.message}`
}

export interface RelaunchDraft {
  resource: string
  action: string
  object_id: string
  source_version: number
  prior_id?: string | null
  form: Record<string, unknown>
}

interface SimpleStorage {
  getItem(key: string): string | null
  setItem(key: string, value: string): void
  removeItem(key: string): void
}

export function relaunchStorageKey(accountId: string): string {
  return `wf:relaunch:${accountId}`
}

export function writeRelaunchDraft(storage: SimpleStorage, accountId: string, draft: RelaunchDraft): void {
  storage.setItem(relaunchStorageKey(accountId), JSON.stringify(draft))
}

export function consumeRelaunchDraft(storage: SimpleStorage, accountId: string): RelaunchDraft | null {
  const key = relaunchStorageKey(accountId)
  try {
    const raw = storage.getItem(key)
    storage.removeItem(key)
    if (!raw) return null
    const p = JSON.parse(raw) as unknown
    if (!p || typeof p !== 'object' || Array.isArray(p)) return null
    const o = p as Record<string, unknown>
    if (typeof o.resource !== 'string' || typeof o.action !== 'string') return null
    return {
      resource: o.resource,
      action: o.action,
      object_id: String(o.object_id || ''),
      source_version: Number(o.source_version || 1),
      prior_id: o.prior_id ? String(o.prior_id) : null,
      form: (o.form && typeof o.form === 'object' && !Array.isArray(o.form) ? o.form : {}) as Record<string, unknown>,
    }
  } catch {
    return null
  }
}

export function isSafeLocalReturnPath(value: unknown): value is string {
  if (typeof value !== 'string') return false
  const p = value.trim()
  return p.startsWith('/') && !p.startsWith('//') && !p.startsWith('/auth/') && !p.includes('\\')
}

// 安全解析发起页深链参数（白名单键，绝不从 URL 注入 applicant_id 或覆盖 form）
export function parseLaunchQuery(query: Record<string, unknown>): Partial<{ resource: string; object_id: string; action: string; source_version: number; prior_id: string; return_url: string }> {
  const str = (k: string) => (typeof query[k] === 'string' ? String(query[k]).trim() : '')
  const out: ReturnType<typeof parseLaunchQuery> = {}
  const r = str('resource')
  if (r && approvalSpecOf(r)) out.resource = r
  const oid = str('object_id')
  if (oid && isUuid(oid)) out.object_id = oid
  const act = str('action')
  if (act && act.length <= 48) out.action = act
  const sv = Number(str('source_version'))
  if (Number.isSafeInteger(sv) && sv >= 1) out.source_version = sv
  const pid = str('prior_id')
  if (pid && isUuid(pid)) out.prior_id = pid
  if (isSafeLocalReturnPath(query.return_url)) out.return_url = String(query.return_url)
  return out
}

export function objLabel(value: unknown): string {
  if (value === undefined || value === null || value === '') return '（空）'
  if (typeof value === 'object') return JSON.stringify(value)
  return String(value)
}
