// 模块 11 纯逻辑规则：校验、筛选白名单、敏感预检与脱敏、LCS 对比、富文本清洗、审核双轨与错误文案映射
// 无副作用、不依赖系统当前时间做随机判断（时间比较通过参数注入 nowIso）。

import { KB_ACCESS_ACTIONS, KB_KINDS, KB_ENTRY_KINDS, KB_SUBJECT_KINDS, KB_RECORD_DEFS, isKbVisibility, kbVisibilityOptions } from './knowledgeCatalog'

export const KB_UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

export function isUuid(value: unknown): value is string {
  return typeof value === 'string' && KB_UUID_RE.test(value.trim())
}

export class KbLocalValidationError extends Error {
  readonly code = 'LOCAL_VALIDATION'
  readonly status = 0
  readonly field?: string

  constructor(message: string, field?: string) {
    super(message)
    this.name = 'KbLocalValidationError'
    this.field = field
  }
}

export function charLength(value: string): number {
  return Array.from(value).length
}

export function requireRowVersion(version: unknown, field = 'row_version'): number {
  if (typeof version !== 'number' || !Number.isSafeInteger(version) || version < 1) {
    throw new KbLocalValidationError('缺少对象的最新有效版本号（row_version），请先刷新最新数据后再提交。', field)
  }
  return version
}

export function shortId(value: unknown): string {
  const s = String(value ?? '')
  if (!s) return '—'
  return s.length > 12 ? `${s.slice(0, 8)}…${s.slice(-4)}` : s
}

export function formatKbDateTime(value: unknown): string {
  if (value === null || value === undefined || value === '') return '—'
  const d = value instanceof Date ? value : new Date(String(value))
  if (Number.isNaN(d.getTime())) return String(value)
  const shifted = new Date(d.getTime() + 8 * 3600 * 1000)
  return `${shifted.toISOString().slice(0, 19).replace('T', ' ')}+08:00`
}

export function beijingToday(nowIso: string): string {
  const d = new Date(nowIso)
  if (Number.isNaN(d.getTime())) return ''
  return new Date(d.getTime() + 8 * 3600 * 1000).toISOString().slice(0, 10)
}

export function isCursorErrorCode(code: string): boolean {
  return /_CURSOR$/.test(code || '')
}

export function isFilterErrorCode(code: string): boolean {
  return /_FILTER$/.test(code || '')
}

export function kbLabel(map: Record<string, string>, value: unknown): string {
  const s = String(value ?? '')
  if (!s) return '—'
  return map[s] || s
}

const STATE_LABELS: Record<string, string> = {
  draft: '草稿', active: '已启用', archived: '已归档', deleted: '已回收',
  reviewing: '审核中', returned: '已退回', approved: '已核准',
  pending: '待处理', passed: '已通过', revise: '待修订', removed: '已下架',
  verified: '已核实', parsed: '已解析待核实', failed: '失败',
  duplicate: '疑似重复', verify: '待确认', done: '已完成',
  revoked: '已撤回', expired: '已过期',
  open: '待认领', processing: '处理中', closed: '已办结',
  ready: '已就绪', invalid: '已失效',
}

export function kbStateLabel(value: unknown): string {
  const s = String(value ?? '')
  if (!s) return '—'
  return STATE_LABELS[s] || s
}

export function requireIso(value: string | Date | unknown, label: string): string {
  const raw = value instanceof Date ? value.toISOString() : String(value ?? '').trim()
  if (!raw) throw new KbLocalValidationError(`请选择${label}`)
  const d = new Date(raw)
  if (Number.isNaN(d.getTime())) throw new KbLocalValidationError(`${label}不是合法的日期时间格式`)
  return d.toISOString()
}

// ---------- 游标栈 ----------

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
  if (!nav.stack.length) return nav
  return { stack: nav.stack.slice(0, -1), current: nav.stack[nav.stack.length - 1] ?? null }
}

export function cursorNavCanPrev(nav: CursorNav): boolean {
  return nav.stack.length > 0
}

export function cursorNavReset(): CursorNav {
  return { stack: [], current: null }
}

// ---------- 记录列表查询白名单 ----------

const RECORD_ENUM_FILTERS: Record<string, Record<string, string[]>> = {
  'kb-space': { active: ['true', 'false'] },
  'kb-entry': { state: ['draft', 'active', 'archived', 'deleted'] },
  'kb-revision': { state: ['draft', 'reviewing', 'returned', 'approved'] },
  'kb-attachment': { parse_state: ['pending', 'parsed', 'verified', 'failed'] },
  'kb-publication': { state: ['pending', 'active', 'failed', 'revoked', 'expired'] },
  'kb-review': { state: ['pending', 'passed', 'revise', 'removed'] },
  'kb-import-item': { state: ['pending', 'duplicate', 'verify', 'failed', 'done'] },
  'kb-feedback': { state: ['open', 'processing', 'closed'] },
}

export function buildKbListQuery(
  recordKey: string,
  filters: Record<string, unknown> = {},
  page: { limit?: number; cursor?: string | null } = {},
): Record<string, string> {
  const def = KB_RECORD_DEFS[recordKey]
  if (!def) throw new KbLocalValidationError(`未知记录类型 ${recordKey}`)
  const out: Record<string, string> = {}
  const enums = RECORD_ENUM_FILTERS[recordKey] || {}
  for (const key of def.filters) {
    const raw = filters[key]
    if (raw === undefined || raw === null || raw === '') continue
    const val = typeof raw === 'boolean' ? (raw ? 'true' : 'false') : String(raw).trim()
    if (!val) continue
    if (enums[key] && !enums[key].includes(val)) {
      throw new KbLocalValidationError(`筛选字段 ${key} 的值 ${val} 不在允许枚举内`, key)
    }
    if ((key.endsWith('_id') || key === 'owner_id' || key === 'author_id') && !isUuid(val)) {
      throw new KbLocalValidationError(`筛选字段 ${key} 须为合法 UUID`, key)
    }
    out[key] = val
  }
  const limit = page.limit ?? 20
  if (!Number.isInteger(limit) || limit < 1 || limit > 100) {
    throw new KbLocalValidationError('分页大小 limit 须为 1～100 的整数', 'limit')
  }
  out.limit = String(limit)
  if (page.cursor && String(page.cursor).trim()) out.cursor = String(page.cursor).trim()
  return out
}

export function buildStaffSearchQuery(input: {
  query: string
  product_id?: string | null
  release_id?: string | null
  environment?: string | null
  module?: string | null
  limit?: number | null
  cursor?: string | null
}): Record<string, string> {
  const q = (input.query || '').trim()
  if (!q) throw new KbLocalValidationError('请输入关键词后再检索（空白关键词不按零命中处理）', 'query')
  if (charLength(q) > 120) throw new KbLocalValidationError('关键词长度不能超过 120 个字符', 'query')
  const out: Record<string, string> = { query: q }
  if (input.product_id && String(input.product_id).trim()) {
    if (!isUuid(input.product_id)) throw new KbLocalValidationError('产品筛选 product_id 须为合法 UUID', 'product_id')
    out.product_id = input.product_id.trim()
  }
  if (input.release_id && String(input.release_id).trim()) {
    if (!isUuid(input.release_id)) throw new KbLocalValidationError('版本筛选 release_id 须为合法 UUID', 'release_id')
    out.release_id = input.release_id.trim()
  }
  for (const key of ['environment', 'module'] as const) {
    const v = input[key]?.trim()
    if (v) {
      if (charLength(v) > 60) throw new KbLocalValidationError(`${key} 长度不能超过 60 字符`, key)
      out[key] = v
    }
  }
  const limit = input.limit ?? 20
  if (!Number.isInteger(limit) || limit < 1 || limit > 100) {
    throw new KbLocalValidationError('limit 须为 1～100 整数', 'limit')
  }
  out.limit = String(limit)
  if (input.cursor && input.cursor.trim()) out.cursor = input.cursor.trim()
  // 注意：018 服务端白名单不含 space_id，绝不放入 out
  return out
}

// ---------- 表单校验与请求体构造（绝不带 file_ids / entity_id 等禁用字段） ----------

function requireUuid(value: unknown, label: string): string {
  if (!isUuid(value)) throw new KbLocalValidationError(`${label}须为合法 UUID`, label)
  return String(value).trim()
}

function requireText(value: unknown, label: string, min: number, max: number): string {
  const s = String(value ?? '').trim()
  const len = charLength(s)
  if (len < min) throw new KbLocalValidationError(`请填写${label}（不能为空或纯空白）`, label)
  if (len > max) throw new KbLocalValidationError(`${label}长度不能超过 ${max} 个字符（当前 ${len} 字）`, label)
  return s
}

export interface SpaceCreateBody {
  code: string
  name: string
  kind: string
  owner_id: string
  visibility: string
  review_template_id?: string
}

export function validateSpaceCreate(input: {
  code: string
  name: string
  kind: string
  owner_id: string
  visibility: string
  review_template_id?: string | null
}): SpaceCreateBody {
  const code = (input.code || '').trim()
  if (!code || charLength(code) > 48 || !/^[A-Za-z0-9_-]+$/.test(code)) {
    throw new KbLocalValidationError('空间编码 code 须为 1～48 位字母、数字、下划线或连字符', 'code')
  }
  const name = requireText(input.name, '空间名称', 1, 120)
  if (!(KB_KINDS as readonly string[]).includes(input.kind)) {
    throw new KbLocalValidationError('请选择合法的空间类型（internal / customer / public）', 'kind')
  }
  if (!isKbVisibility(input.kind, input.visibility)) {
    throw new KbLocalValidationError(`空间类型 ${input.kind} 不支持可见范围 ${input.visibility}（可选：${kbVisibilityOptions(input.kind).join(' / ')}）`, 'visibility')
  }
  const owner_id = requireUuid(input.owner_id, '负责人（owner_id）')
  const out: SpaceCreateBody = { code, name, kind: input.kind, owner_id, visibility: input.visibility }
  if (input.review_template_id && input.review_template_id.trim()) {
    out.review_template_id = requireUuid(input.review_template_id, '审批模板 ID')
  }
  return out
}

export function buildSpaceRenameBody(name: string, currentName?: string): { name: string } {
  const next = requireText(name, '空间名称', 1, 120)
  if (currentName !== undefined && next === currentName.trim()) {
    throw new KbLocalValidationError('新名称与原名称相同，无需重复提交（服务端将返回 11_021_EMPTY）', 'name')
  }
  return { name: next }
}

export function validateFolderCreate(input: { title: string; parent_id?: string | null; sort?: number }): { title: string; sort: number; parent_id?: string } {
  const title = requireText(input.title, '目录名称', 1, 120)
  const sort = input.sort ?? 0
  if (!Number.isInteger(sort) || sort < -2147483648 || sort > 2147483647) {
    throw new KbLocalValidationError('排序值 sort 须为整数', 'sort')
  }
  const out: { title: string; sort: number; parent_id?: string } = { title, sort }
  if (input.parent_id && input.parent_id.trim()) out.parent_id = requireUuid(input.parent_id, '父目录')
  return out
}

export function validatePolicyCreate(input: {
  folder_id?: string | null
  entry_id?: string | null
  subject_kind: string
  subject_id: string
  actions: string[]
  effect: string
  starts_at: string | Date
  ends_at?: string | Date | null
}, nowIso?: string): {
  subject_kind: string
  subject_id: string
  actions: string[]
  effect: string
  starts_at: string
  ends_at?: string
  folder_id?: string
  entry_id?: string
} {
  if (!(KB_SUBJECT_KINDS as readonly string[]).includes(input.subject_kind)) {
    throw new KbLocalValidationError('请选择合法的策略主体类型', 'subject_kind')
  }
  const subject_id = requireUuid(input.subject_id, '策略主体对象')
  const rawActions = Array.isArray(input.actions) ? input.actions : []
  const dedup: string[] = []
  for (const a of rawActions) {
    if (!(KB_ACCESS_ACTIONS as readonly string[]).includes(a)) {
      throw new KbLocalValidationError(`动作 ${a} 不在闭集内（可选：${KB_ACCESS_ACTIONS.join(', ')}）`, 'actions')
    }
    if (!dedup.includes(a)) dedup.push(a)
  }
  if (!dedup.length) throw new KbLocalValidationError('至少一项动作必选（请勾选要授权的动作）', 'actions')
  if (input.effect !== 'allow' && input.effect !== 'deny') {
    throw new KbLocalValidationError('策略效果 effect 只能是 allow 或 deny', 'effect')
  }
  let starts_at: string
  try {
    starts_at = requireIso(input.starts_at, '策略开始时间')
  } catch {
    throw new KbLocalValidationError('策略开始时间 starts_at 必填且须为合法日期时间', 'starts_at')
  }
  const out: ReturnType<typeof validatePolicyCreate> = {
    subject_kind: input.subject_kind,
    subject_id,
    actions: dedup,
    effect: input.effect,
    starts_at,
  }
  if (input.ends_at && String(input.ends_at).trim()) {
    const end = requireIso(input.ends_at, '策略结束时间')
    if (Date.parse(end) <= Date.parse(starts_at)) {
      throw new KbLocalValidationError('策略结束时间 ends_at 必须晚于开始时间', 'ends_at')
    }
    if (nowIso && Date.parse(end) <= Date.parse(nowIso)) {
      throw new KbLocalValidationError('策略结束时间 ends_at 必须晚于当前时间', 'ends_at')
    }
    out.ends_at = end
  }
  if (input.folder_id && input.folder_id.trim()) out.folder_id = requireUuid(input.folder_id, '绑定目录')
  if (input.entry_id && input.entry_id.trim()) out.entry_id = requireUuid(input.entry_id, '绑定条目')
  return out
}

export function validateEntryCreate(input: {
  space_id: string
  folder_id?: string | null
  kind: string
  owner_id: string
  title: string
  body: string
}): { space_id: string; kind: string; owner_id: string; title: string; body: string; folder_id?: string } {
  const space_id = requireUuid(input.space_id, '所属空间')
  if (!(KB_ENTRY_KINDS as readonly string[]).includes(input.kind)) {
    throw new KbLocalValidationError('条目类型只能是 doc / faq / tutorial', 'kind')
  }
  const owner_id = requireUuid(input.owner_id, '条目负责人')
  const title = requireText(input.title, '条目标题', 1, 200)
  const body = requireText(input.body, '条目正文', 1, 60000)
  const out: ReturnType<typeof validateEntryCreate> = { space_id, kind: input.kind, owner_id, title, body }
  if (input.folder_id && input.folder_id.trim()) out.folder_id = requireUuid(input.folder_id, '所属目录')
  return out
}

export function parseAliasesText(text: string): string[] {
  const out: string[] = []
  for (const part of String(text || '').split(/[,，、\n\r]+/)) {
    const v = part.trim()
    if (v && !out.includes(v)) out.push(v)
  }
  return out
}

export function buildGenericScope(): Record<string, unknown> {
  return { generic: true }
}

const SCOPE_DIM_KEYS = ['product_id', 'edition_id', 'version_label', 'environment', 'module', 'min_release_id', 'max_release_id']

/**
 * 判断 072/058 返回的 scope 是否实际未限定任何维度（等价通用范围）。
 * 后端 004 默认写出 generic:false 且单条全 null 维度行；空对象或全空行不含任何限制条件，表单应按「通用范围」勾选展示，避免误报非通用空表单。
 */
export function isUnrestrictedScope(scope: Record<string, unknown> | null | undefined): boolean {
  if (!scope || typeof scope !== 'object') return true
  if (scope.generic !== false) return true
  for (const key of ['product_ids', 'versions', 'environments', 'modules']) {
    const arr = scope[key]
    if (Array.isArray(arr) && arr.some((v) => String(v ?? '').trim() !== '')) return false
  }
  const rows = Array.isArray(scope.rows) ? scope.rows : []
  for (const r of rows) {
    if (!r || typeof r !== 'object') continue
    const row = r as Record<string, unknown>
    if (SCOPE_DIM_KEYS.some((k) => row[k] !== null && row[k] !== undefined && String(row[k]).trim() !== '')) return false
  }
  return true
}

export function buildScopeFromForm(input: {
  generic: boolean
  productIds?: string[]
  versionLabels?: string[]
  environments?: string[]
  modules?: string[]
}): Record<string, unknown> {
  if (input.generic) return { generic: true }
  const productIds = (input.productIds || []).filter(Boolean)
  for (const id of productIds) requireUuid(id, '产品 ID')
  const versions = (input.versionLabels || []).map((s) => s.trim()).filter(Boolean)
  const environments = (input.environments || []).map((s) => s.trim()).filter(Boolean)
  const modules = (input.modules || []).map((s) => s.trim()).filter(Boolean)
  const p = Math.max(productIds.length, 1)
  const v = Math.max(versions.length, 1)
  const e = Math.max(environments.length, 1)
  const m = Math.max(modules.length, 1)
  if (p * v * e * m > 64) {
    throw new KbLocalValidationError('适用范围笛卡尔组合不能超过 64 组，请缩小产品/版本/环境/模块选择', 'scope')
  }
  const out: Record<string, unknown> = { generic: false }
  if (productIds.length) out.product_ids = productIds
  if (versions.length) out.versions = versions
  if (environments.length) out.environments = environments
  if (modules.length) out.modules = modules
  if (!productIds.length && !versions.length && !environments.length && !modules.length) {
    throw new KbLocalValidationError('非通用适用范围时至少填写一项产品、版本标签、环境或模块', 'scope')
  }
  return out
}

export function validateRevisionCreate(input: {
  source_id: string
  title: string
  body: string
  aliases?: string[]
  aliasesText?: string
  scope: Record<string, unknown>
  change_note: string
}): { source_id: string; title: string; body: string; scope: Record<string, unknown>; change_note: string; aliases?: string[] } {
  const source_id = requireUuid(input.source_id, '来源修订')
  const title = requireText(input.title, '修订标题', 1, 200)
  const body = requireText(input.body, '修订正文', 1, 60000)
  const change_note = requireText(input.change_note, '修订说明', 1, 500)
  if (!input.scope || typeof input.scope !== 'object' || Array.isArray(input.scope)) {
    throw new KbLocalValidationError('适用范围 scope 必填且须为对象（通用范围请选择「通用」）', 'scope')
  }
  const aliases = input.aliases ? input.aliases.map((s) => String(s).trim()).filter(Boolean) : input.aliasesText !== undefined ? parseAliasesText(input.aliasesText) : []
  if (aliases.length > 20) throw new KbLocalValidationError('别名 aliases 最多 20 个', 'aliases')
  for (const a of aliases) {
    if (charLength(a) < 1 || charLength(a) > 100) throw new KbLocalValidationError('每个别名长度须为 1～100 字符', 'aliases')
  }
  const out: ReturnType<typeof validateRevisionCreate> = { source_id, title, body, scope: input.scope, change_note }
  if (aliases.length) out.aliases = aliases
  return out
}

export function validateSubmitInput(input: { external: boolean; humanChecked: boolean }): { external: boolean; human_checked: true } {
  if (!input.humanChecked) {
    throw new KbLocalValidationError('请先勾选「已完成人工核对确认」（human_checked 必勾）后再送审', 'human_checked')
  }
  return { external: Boolean(input.external), human_checked: true }
}

export function reviewModeOf(input: { spaceReviewTemplateId?: string | null; approvalId?: string | null }): 'template' | 'builtin' {
  return (input.spaceReviewTemplateId && input.spaceReviewTemplateId.trim()) || (input.approvalId && input.approvalId.trim()) ? 'template' : 'builtin'
}

export function canExemptRevision(input: {
  spaceKind: string
  external: boolean
  aiGenerated?: boolean
  humanChecked?: boolean
  spaceReviewTemplateId?: string | null
  approvalId?: string | null
  hasPermission: boolean
}): { allowed: boolean; reason: string } {
  if (!input.hasPermission) return { allowed: false, reason: '当前账号无免审入库权限（api.11.030）' }
  if (input.spaceKind !== 'internal' || input.external) {
    return { allowed: false, reason: '公开/客户空间或对外稿不可免审，须送审并经审核后发布' }
  }
  if (reviewModeOf(input) === 'template') {
    return { allowed: false, reason: '本空间/修订已绑定模块 10 审批流程，须走流程审批，不可直接免审' }
  }
  if (input.aiGenerated && !input.humanChecked) {
    return { allowed: false, reason: 'AI 生成稿须先人工核对确认，不可直接免审' }
  }
  return { allowed: true, reason: '' }
}

export function canDirectReview(input: {
  mode: 'template' | 'builtin'
  state: string
  reviewerAccountId?: string | null
  authorId?: string | null
  editorId?: string | null
}): { allowed: boolean; reason: string } {
  if (input.mode === 'template') {
    return { allowed: false, reason: '本修订由模块 10 审批流程驱动，不能在知识页直接核准或退回，请前往审批中心办理' }
  }
  if (input.state !== 'reviewing') {
    return { allowed: false, reason: '仅「审核中（reviewing）」状态的修订可执行核准或退回' }
  }
  if (input.reviewerAccountId && (input.reviewerAccountId === input.authorId || input.reviewerAccountId === input.editorId)) {
    return { allowed: false, reason: '您是本修订的作者或人工编辑确认人，按防自审规则不能自审，请交由其他审核同事处理' }
  }
  return { allowed: true, reason: '' }
}

export function validateActionInput(
  input: { reason: string; conclusion?: string | null },
  opts: { needConclusion?: boolean } = {},
): { reason: string; conclusion?: string } {
  const reason = (input.reason || '').trim()
  if (!reason) throw new KbLocalValidationError('请填写操作原因 reason（不能为空）', 'reason')
  if (charLength(reason) > 500) throw new KbLocalValidationError(`操作原因 reason 不能超过 500 字（当前 ${charLength(reason)} 字）`, 'reason')
  const conclusion = (input.conclusion || '').trim()
  if (opts.needConclusion && !conclusion) {
    throw new KbLocalValidationError('该操作必须填写核实/复核结论 conclusion', 'conclusion')
  }
  if (conclusion && charLength(conclusion) > 1000) {
    throw new KbLocalValidationError('结论 conclusion 不能超过 1000 字', 'conclusion')
  }
  return conclusion ? { reason, conclusion } : { reason }
}

export function targetKeyOf(t: { site_id?: string | null; customer_id?: string | null; project_id?: string | null }): string {
  const parts: string[] = []
  if (t.site_id) parts.push(`site=${t.site_id}`)
  if (t.customer_id) parts.push(`customer=${t.customer_id}`)
  if (t.project_id) parts.push(`project=${t.project_id}`)
  return parts.join('|')
}

export function validatePublishInput(input: {
  targets: Array<Record<string, unknown>>
  startsAt: string | Date
  endsAt?: string | Date | null
  spaceKind?: string
}): { targets: Array<Record<string, string>>; starts_at: string; ends_at?: string } {
  if (!Array.isArray(input.targets) || !input.targets.length) {
    throw new KbLocalValidationError('投放目标不能为空：至少一个投放目标必选（站点、客户或项目）', 'targets')
  }
  const cleaned: Array<Record<string, string>> = []
  const seen = new Set<string>()
  for (const t of input.targets) {
    if (!t || typeof t !== 'object' || Array.isArray(t)) {
      throw new KbLocalValidationError('投放目标格式不合法', 'targets')
    }
    for (const k of Object.keys(t)) {
      if (k === 'asset_id' || k === 'right_id') {
        throw new KbLocalValidationError('资产/权益目标（asset_id/right_id）属模块 07 未开放范围，禁止投放绑定', 'targets')
      }
      if (!['site_id', 'customer_id', 'project_id'].includes(k)) {
        throw new KbLocalValidationError(`投放目标包含非法字段 ${k}（仅允许 site_id/customer_id/project_id）`, 'targets')
      }
    }
    const clean: Record<string, string> = {}
    for (const k of ['site_id', 'customer_id', 'project_id']) {
      const v = t[k]
      if (v !== undefined && v !== null && String(v).trim() !== '') clean[k] = requireUuid(v, `目标 ${k}`)
    }
    if (!clean.site_id && !clean.customer_id && !clean.project_id) {
      throw new KbLocalValidationError('每个投放目标至少包含站点、客户或项目之一', 'targets')
    }
    if (clean.project_id && !clean.customer_id) {
      throw new KbLocalValidationError('项目目标须同时包含客户（customer_id）', 'targets')
    }
    if (input.spaceKind === 'internal' && (clean.customer_id || clean.site_id)) {
      throw new KbLocalValidationError('内部空间不可客户投放也不可公开投放（仅可在内部授权策略下检索阅读）', 'targets')
    }
    const key = targetKeyOf(clean)
    if (seen.has(key)) throw new KbLocalValidationError(`投放目标重复：${key}`, 'targets')
    seen.add(key)
    cleaned.push(clean)
  }
  const starts_at = requireIso(input.startsAt, '发布开始时间')
  const out: ReturnType<typeof validatePublishInput> = { targets: cleaned, starts_at }
  if (input.endsAt && String(input.endsAt).trim()) {
    const end = requireIso(input.endsAt, '发布结束时间')
    if (Date.parse(end) <= Date.parse(starts_at)) throw new KbLocalValidationError('结束时间必须晚于开始时间', 'ends_at')
    out.ends_at = end
  }
  return out
}

export function validateRevokeReason(reason: string): string {
  const r = (reason || '').trim()
  if (!r) throw new KbLocalValidationError('请填写撤回原因（1～300 字）', 'reason')
  if (charLength(r) > 300) throw new KbLocalValidationError('撤回原因不能超过 300 字', 'reason')
  return r
}

export function validateResolveInput(
  input: { reply: string; mode: 'revision' | 'merge'; revisionId?: string | null; mergedId?: string | null },
  currentFeedbackId?: string,
): { reply: string; revision_id?: string; merged_id?: string } {
  const reply = requireText(input.reply, '处理回复 reply', 1, 1000)
  if (input.mode === 'merge') {
    const merged_id = requireUuid(input.mergedId, '合并目标反馈 ID')
    if (currentFeedbackId && merged_id === currentFeedbackId) {
      throw new KbLocalValidationError('合并目标不能指向反馈自身（会形成合并环）', 'merged_id')
    }
    return { reply, merged_id }
  }
  return { reply, revision_id: requireUuid(input.revisionId, '已核准修订 ID') }
}

export function validateFeedbackCreate(input: { usage_id: string; helpful: boolean; detail?: string | null }): { usage_id: string; helpful: boolean; detail?: string } {
  if (!isUuid(input.usage_id)) throw new KbLocalValidationError('缺少有效的阅读凭证 usage_id，请刷新正文后重试', 'usage_id')
  const detail = (input.detail || '').trim()
  if (charLength(detail) > 1000) throw new KbLocalValidationError('反馈说明 detail 不能超过 1000 字', 'detail')
  return detail ? { usage_id: input.usage_id, helpful: Boolean(input.helpful), detail } : { usage_id: input.usage_id, helpful: Boolean(input.helpful) }
}

export function reviewUrgency(dueOn: unknown, todayIsoDate: string): { status: 'overdue' | 'overdue_or_today' | 'due_soon' | 'normal' | 'unknown'; label: string; overdueDays: number } {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(String(dueOn || ''))
  const t = /^(\d{4})-(\d{2})-(\d{2})$/.exec(String(todayIsoDate || ''))
  if (!m || !t) return { status: 'unknown', label: '日期未知', overdueDays: 0 }
  const dueMs = Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3]))
  const todayMs = Date.UTC(Number(t[1]), Number(t[2]) - 1, Number(t[3]))
  const diffDays = Math.round((dueMs - todayMs) / 86400000)
  if (diffDays < 0) return { status: 'overdue', label: `已逾期 ${-diffDays} 天`, overdueDays: -diffDays }
  if (diffDays === 0) return { status: 'overdue_or_today', label: '今日到期', overdueDays: 0 }
  if (diffDays <= 3) return { status: 'due_soon', label: `临期（${diffDays} 天后到期）`, overdueDays: 0 }
  return { status: 'normal', label: `${diffDays} 天后到期`, overdueDays: 0 }
}

// ---------- 敏感预检与一键脱敏（不回显完整敏感串） ----------

interface SensitiveSpan {
  start: number
  end: number
  type: string
  label: string
  replacement: string
  masked: string
}

const SENSITIVE_PATTERNS: Array<{ type: string; label: string; replacement: string; re: RegExp }> = [
  { type: 'password_assign', label: '密码字段赋值', replacement: '[已脱敏凭据]', re: /(?:password|密码)\s*[=:：]\s*[^\s，。；;]+/gi },
  { type: 'access_key', label: 'AKIA / 访问密钥', replacement: '[已脱敏凭据]', re: /akia[A-Za-z0-9]*/gi },
  { type: 'secret_assign', label: '令牌或密钥赋值', replacement: '[已脱敏凭据]', re: /(?:token|secret|api[_-]?key)\s*[=:：]\s*[^\s，。；;]+/gi },
  { type: 'password', label: '口令关键词（后端拦截子串）', replacement: '[已脱敏口令]', re: /password|密码[=:：]?/gi },
  { type: 'id_card', label: '身份证号（18 位）', replacement: '[已脱敏证件号]', re: /(?<!\d)[1-9]\d{5}(?:19|20)\d{2}(?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01])\d{3}[\dXx](?!\d)/g },
  { type: 'phone', label: '手机号码（11 位）', replacement: '[已脱敏手机号]', re: /(?<!\d)1[3-9]\d{9}(?!\d)/g },
  { type: 'email', label: '电子邮箱地址', replacement: '[已脱敏邮箱]', re: /[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}/g },
  { type: 'bank_card', label: '银行卡号（16～19 位数字）', replacement: '[已脱敏卡号]', re: /(?<!\d)\d{16,19}(?!\d)/g },
  { type: 'company_name', label: '企业全称（公司后缀）', replacement: '[已脱敏企业]', re: /[\u4e00-\u9fa5A-Za-z0-9（）()]{2,40}?(?:有限责任公司|股份有限公司|有限公司)/g },
  { type: 'url_domain', label: '网址或域名（后端强制拦截）', replacement: '[已脱敏网址]', re: /(?:https?:\/\/|www\.)[^\s<>"'，。；;）】]+|(?<![A-Za-z0-9@._-])[A-Za-z0-9][A-Za-z0-9-]*\.(?:com|cn|net|org)(?:\.[A-Za-z]{2})?(?![A-Za-z0-9])/gi },
]

function findSensitiveSpans(text: string): SensitiveSpan[] {
  const spans: SensitiveSpan[] = []
  for (const p of SENSITIVE_PATTERNS) {
    p.re.lastIndex = 0
    let m: RegExpExecArray | null
    while ((m = p.re.exec(text)) !== null) {
      if (!m[0]) continue
      spans.push({ start: m.index, end: m.index + m[0].length, type: p.type, label: p.label, replacement: p.replacement, masked: p.replacement })
    }
  }
  spans.sort((a, b) => (a.start !== b.start ? a.start - b.start : b.end - a.end))
  const kept: SensitiveSpan[] = []
  for (const s of spans) {
    const prev = kept[kept.length - 1]
    if (prev && s.start < prev.end) continue
    kept.push(s)
  }
  return kept
}

export function scanSensitiveText(text: string): { hasSensitive: boolean; findings: Array<{ type: string; label: string; line: number; masked: string }> } {
  const src = String(text || '')
  if (!src) return { hasSensitive: false, findings: [] }
  const spans = findSensitiveSpans(src)
  const findings = spans.map((s) => ({
    type: s.type,
    label: s.label,
    line: src.slice(0, s.start).split('\n').length,
    masked: s.masked,
  }))
  return { hasSensitive: findings.length > 0, findings }
}

export function redactSensitiveText(text: string): { text: string; replacedCount: number } {
  const src = String(text || '')
  const spans = findSensitiveSpans(src)
  if (!spans.length) return { text: src, replacedCount: 0 }
  let out = ''
  let cursor = 0
  for (const s of spans) {
    out += src.slice(cursor, s.start) + s.replacement
    cursor = s.end
  }
  out += src.slice(cursor)
  return { text: out, replacedCount: spans.length }
}

// ---------- LCS 行级 diff 与并排对照 ----------

export interface KbDiffRow {
  type: 'same' | 'add' | 'del'
  text: string
  baseNo?: number
  compareNo?: number
}

export function diffKbLines(baseText: string, compareText: string): { rows: KbDiffRow[]; added: number; removed: number; unchanged: number } {
  const a = String(baseText ?? '') === '' ? [] : String(baseText ?? '').split('\n')
  const b = String(compareText ?? '') === '' ? [] : String(compareText ?? '').split('\n')
  const n = a.length
  const m = b.length
  const dp: number[][] = Array.from({ length: n + 1 }, () => new Array<number>(m + 1).fill(0))
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      dp[i]![j] = a[i] === b[j] ? dp[i + 1]![j + 1]! + 1 : Math.max(dp[i + 1]![j]!, dp[i]![j + 1]!)
    }
  }
  const rows: KbDiffRow[] = []
  let i = 0
  let j = 0
  let added = 0
  let removed = 0
  let unchanged = 0
  while (i < n || j < m) {
    if (i < n && j < m && a[i] === b[j]) {
      rows.push({ type: 'same', text: a[i]!, baseNo: i + 1, compareNo: j + 1 })
      unchanged++
      i++
      j++
    } else if (j < m && (i === n || dp[i]![j + 1]! >= dp[i + 1]![j]!)) {
      // 同处替换时先输出删除再输出新增，保持阅读顺序
      if (i < n && dp[i + 1]![j]! >= dp[i]![j + 1]!) {
        rows.push({ type: 'del', text: a[i]!, baseNo: i + 1 })
        removed++
        i++
      } else {
        rows.push({ type: 'add', text: b[j]!, compareNo: j + 1 })
        added++
        j++
      }
    } else if (i < n) {
      rows.push({ type: 'del', text: a[i]!, baseNo: i + 1 })
      removed++
      i++
    } else {
      rows.push({ type: 'add', text: b[j]!, compareNo: j + 1 })
      added++
      j++
    }
  }
  return { rows, added, removed, unchanged }
}

export function buildSideBySideDiff(rows: KbDiffRow[]): Array<{
  left: { text: string; no?: number; kind: 'same' | 'del' } | null
  right: { text: string; no?: number; kind: 'same' | 'add' } | null
}> {
  const out: ReturnType<typeof buildSideBySideDiff> = []
  for (let i = 0; i < rows.length; i++) {
    const r = rows[i]!
    if (r.type === 'same') {
      out.push({
        left: { text: r.text, no: r.baseNo, kind: 'same' },
        right: { text: r.text, no: r.compareNo, kind: 'same' },
      })
    } else if (r.type === 'del') {
      const next = rows[i + 1]
      if (next && next.type === 'add') {
        out.push({
          left: { text: r.text, no: r.baseNo, kind: 'del' },
          right: { text: next.text, no: next.compareNo, kind: 'add' },
        })
        i++
      } else {
        out.push({ left: { text: r.text, no: r.baseNo, kind: 'del' }, right: null })
      }
    } else {
      out.push({ left: null, right: { text: r.text, no: r.compareNo, kind: 'add' } })
    }
  }
  return out
}

// ---------- 富文本 DOM 白名单清洗（编辑器阅读与对比正文使用） ----------

const KB_ALLOWED_TAGS = new Set([
  'P', 'BR', 'HR', 'H2', 'H3', 'H4', 'UL', 'OL', 'LI', 'STRONG', 'B', 'EM', 'I', 'U', 'S',
  'BLOCKQUOTE', 'CODE', 'PRE', 'A', 'TABLE', 'THEAD', 'TBODY', 'TR', 'TH', 'TD', 'SPAN', 'DIV', 'SECTION',
])
const KB_DROP_CONTENT_TAGS = new Set([
  'SCRIPT', 'STYLE', 'IFRAME', 'OBJECT', 'EMBED', 'SVG', 'MATH', 'FORM', 'TEMPLATE', 'NOSCRIPT', 'LINK', 'META',
])

function safeKbHref(raw: string | null): string {
  if (!raw) return ''
  const compact = raw.trim().replace(/[\u0000-\u0020\u007f]+/g, '')
  const lower = compact.toLowerCase()
  if (lower.startsWith('javascript:') || lower.startsWith('vbscript:') || lower.startsWith('data:') || lower.startsWith('blob:') || lower.startsWith('file:')) return ''
  if (lower.startsWith('/api/v1/staff/') || lower.startsWith('/api/v1/internal/')) return ''
  if (compact.startsWith('#') && !compact.includes('"') && !compact.includes('<')) return compact
  if (/^(https?:\/\/|mailto:|tel:)/i.test(compact)) return compact
  if (compact.startsWith('/') && !compact.startsWith('//') && !compact.includes('\\')) return compact
  return ''
}

export function sanitizeKbHtml(input: unknown): string {
  if (typeof input !== 'string' || !input) return ''
  if (typeof DOMParser === 'undefined') {
    return input.replace(/<(script|style|iframe|object|embed|svg|math|form|template)\b[^>]*>[\s\S]*?<\/\1\s*>/gi, '').replace(/<[^>]*>/g, '')
  }
  const doc = new DOMParser().parseFromString(`<div>${input}</div>`, 'text/html')
  const root = doc.body.firstElementChild || doc.body

  function cleanNode(node: Node, target: Node): void {
    if (node.nodeType === 3) {
      target.appendChild(doc.createTextNode(node.textContent || ''))
      return
    }
    if (node.nodeType !== 1) return
    const el = node as Element
    if (KB_DROP_CONTENT_TAGS.has(el.tagName)) return
    const targetEl = target as Element
    if (!KB_ALLOWED_TAGS.has(el.tagName)) {
      for (const child of Array.from(el.childNodes)) cleanNode(child, targetEl)
      return
    }
    const cleanEl = doc.createElement(el.tagName.toLowerCase())
    for (const attrName of ['title', 'colspan', 'rowspan']) {
      const v = el.getAttribute(attrName)
      if (v !== null && ((attrName !== 'colspan' && attrName !== 'rowspan') || /^\d{1,2}$/.test(v))) {
        cleanEl.setAttribute(attrName, v)
      }
    }
    if (el.tagName === 'A') {
      const href = safeKbHref(el.getAttribute('href'))
      if (href) {
        cleanEl.setAttribute('href', href)
        if (/^https?:\/\//i.test(href)) {
          cleanEl.setAttribute('target', '_blank')
          cleanEl.setAttribute('rel', 'noopener noreferrer nofollow')
        }
      }
    }
    for (const child of Array.from(el.childNodes)) cleanNode(child, cleanEl)
    targetEl.appendChild(cleanEl)
  }

  const out = doc.createElement('div')
  for (const child of Array.from(root.childNodes)) cleanNode(child, out)
  return out.innerHTML
}

// ---------- 错误码映射与恢复策略 ----------

export type KbErrorActionKind =
  | 'none' | 'refresh-version' | 'retry-network' | 'reset-cursor' | 'reset-filter'
  | 'clear-hidden' | 'clear-content' | 'refresh-usage' | 'go-approval' | 'reauth' | 'close-info'

export interface KbErrorView {
  status: number
  code: string
  title: string
  hint: string
  actionKind: KbErrorActionKind
  severity: 'info' | 'warning' | 'error'
  issues: Array<{ field: string; message: string; row?: number | null }>
  requestId?: string
  fieldKey?: string
  isLocal: boolean
  isHiddenInfo: boolean
  showApprovalLink: boolean
  clearsReaderCache: boolean
  currentRowVersion?: number
  retryAfterSecs?: number
}

interface ErrorLike {
  status: number
  code: string
  message: string
  requestId?: string
  issues: Array<{ field: string; message: string; row?: number | null }>
  details?: Record<string, unknown>
  retryAfter?: string
  isLocal: boolean
  field?: string
}

function toErrorLike(err: unknown): ErrorLike {
  if (err && typeof err === 'object') {
    const e = err as Record<string, unknown>
    const isLocal = e.code === 'LOCAL_VALIDATION' || e.name === 'KbLocalValidationError'
    return {
      status: typeof e.status === 'number' ? e.status : 0,
      code: typeof e.code === 'string' && e.code ? e.code : isLocal ? 'LOCAL_VALIDATION' : 'UNKNOWN_ERROR',
      message: typeof e.message === 'string' ? e.message : String(err ?? ''),
      requestId: typeof e.requestId === 'string' ? e.requestId : undefined,
      issues: Array.isArray(e.issues) ? (e.issues as ErrorLike['issues']) : [],
      details: e.details && typeof e.details === 'object' ? (e.details as Record<string, unknown>) : undefined,
      retryAfter: typeof e.retryAfter === 'string' ? e.retryAfter : undefined,
      isLocal,
      field: typeof e.field === 'string' ? e.field : undefined,
    }
  }
  return { status: 0, code: 'UNKNOWN_ERROR', message: String(err ?? '未知错误'), issues: [], isLocal: false }
}

export function parseKbRetryAfter(e: { retryAfter?: string; details?: Record<string, unknown> }): number | undefined {
  const rawHeader = e.retryAfter ? Number(e.retryAfter.trim()) : NaN
  if (Number.isFinite(rawHeader) && rawHeader >= 0) return Math.ceil(rawHeader)
  const rawDetail = Number(e.details?.retry_after_secs ?? e.details?.retry_after)
  if (Number.isFinite(rawDetail) && rawDetail >= 0) return Math.ceil(rawDetail)
  return undefined
}

export function fieldIssueText(issue: { field: string; message: string; row?: number | null }): string {
  return `${issue.row !== undefined && issue.row !== null ? `第 ${issue.row + 1} 行 ` : ''}${issue.field ? `${issue.field}：` : ''}${issue.message}`
}

export function compareValueLabel(v: unknown): string {
  if (v === null || v === undefined || v === '') return '—'
  if (typeof v === 'string') return v
  try {
    return JSON.stringify(v)
  } catch {
    return String(v)
  }
}

export function describeKbError(err: unknown, context?: { templateDriven?: boolean; spaceKind?: string }): KbErrorView {
  const e = toErrorLike(err)
  const base = {
    status: e.status,
    code: e.code,
    issues: e.issues,
    requestId: e.requestId,
    isLocal: e.isLocal,
    isHiddenInfo: false,
    showApprovalLink: false,
    clearsReaderCache: false,
  }
  const make = (
    title: string,
    hint: string,
    actionKind: KbErrorActionKind = 'none',
    severity: KbErrorView['severity'] = 'warning',
    extra: Partial<KbErrorView> = {},
  ): KbErrorView => ({ ...base, title, hint, actionKind, severity, ...extra })

  const isTemplateGuard = (e.code === '11_028_GUARD' || e.code === '11_029_GUARD')
  if (isTemplateGuard) {
    const msg = e.message || ''
    const isSelfReview = !context?.templateDriven && !msg.includes('流程') && !msg.includes('模板') && /提交人|编辑人|自审|本人/.test(msg)
    if (isSelfReview) {
      return make(
        '防自审拦截：不能审核本人提交或编辑的版本（409）',
        `您是本修订的提交人（作者）或人工编辑确认人，按防自审规则不能审核本人提交/编辑的版本。请交由其他具备审核权限（api.11.028/029）的同事处理。服务端原话：${msg}`,
        'none',
        'warning',
      )
    }
    if (msg.includes('流程') || msg.includes('模板') || context?.templateDriven) {
      return make(
        '该修订已绑定审批流程，须由模块 10 流程终态驱动（409）',
        `模板驱动的修订不能在知识页直接核准或退回（${e.code}）。请前往「审批中心 → 待办审批」办理；流程核准后修订自动转为 approved，被退回后自动转为 returned 供修改重提。${msg ? `（服务端提示：${msg}）` : ''}`,
        'go-approval',
        'warning',
        { showApprovalLink: true },
      )
    }
    return make(
      '审核守卫拦截（11_028/029_GUARD）',
      `服务端拒绝了本次直接审核（${msg || '未返回具体原因'}）。若为自审请换其他审核人；若已绑定审批模板/流程，请前往「审批中心 → 待办审批」由流程终态驱动。`,
      'go-approval',
      'warning',
      { showApprovalLink: true },
    )
  }

  if (e.isLocal || e.code === 'LOCAL_VALIDATION') {
    return make('本地输入预检未通过（尚未发送请求）', e.message, 'close-info', 'info', { fieldKey: e.field })
  }

  if (e.code === '11_068_HIDDEN') {
    return make(
      '该反馈不可见或已不存在（404 11_068_HIDDEN）',
      '反馈仅提交人、处理人（当前认领人）或空间负责人可查看。服务端对无关人员统一返回 404 11_068_HIDDEN，这属于正常数据隔离保护而非系统故障，按不可见处理、不作故障告警。已关闭详情抽屉并清空正文/回复缓存，可刷新列表第一页；您未提交的回复草稿仍保留供复制。',
      'clear-hidden',
      'info',
      { isHiddenInfo: true },
    )
  }

  if (e.code === '11_019_KB_UNAVAILABLE' || e.code === '11_013_KB_UNAVAILABLE' || e.code === '11_016_KB_UNAVAILABLE') {
    return make(
      '资料已停用、归档、下架或不可访问',
      `服务端返回 ${e.code}（${e.message || '资料不可访问'}）。前端已立即清空当前正文、标题、附件列表与阅读凭证（usage_id）内存视图，不保留任何撤权前的可读缓存；检索与收藏列表将按服务端最新结果刷新（0 召回即显示 0 条）。`,
      'clear-content',
      'info',
      { isHiddenInfo: true, clearsReaderCache: true },
    )
  }

  if (e.code === '11_072_VERSION_HIDDEN' || e.code === '11_069_ENTRY_HIDDEN') {
    const fav = e.code === '11_069_ENTRY_HIDDEN'
    return make(
      fav ? '该条目暂不可收藏或已失效' : '该版本不存在或不在当前账号可读范围内',
      fav
        ? '收藏仅对已有已核准且当前账号可读的启用条目开放（服务端 11_069_ENTRY_HIDDEN）。若来自「我的收藏」，该条目已被撤权、归档或停用，将按不可见处理并刷新收藏列表。'
        : `服务端返回 404 ${e.code}。正文未展示，若处于版本对比状态该侧标记为「不可读」，绝不以空字符串参与差异计算。`,
      'clear-hidden',
      'info',
      { isHiddenInfo: true, clearsReaderCache: fav },
    )
  }

  if (e.code === '11_055_HIDDEN') {
    return make(
      '该空间不存在或当前账号不可见（404 11_055_HIDDEN）',
      '服务端 API-11-055 返回 11_055_HIDDEN（非系统故障）：目标空间可能不存在，或不在您当前的可见/授权范围内（反枚举保护）。已按不可见处理，不展示旧空间详情或缓存字段；可关闭提示并刷新空间列表第一页。',
      'clear-hidden',
      'info',
      { isHiddenInfo: true },
    )
  }

  if (e.code === '11_065_HIDDEN') {
    return make(
      '互链源修订不可读或互链不存在（404 11_065_HIDDEN）',
      '服务端 API-11-065 返回 11_065_HIDDEN（非系统故障）：该互链的源修订不存在、已撤回，或不在您当前的对象级可读范围内。按不可见处理，不展示互链详情、不当作系统故障；可刷新互链列表或当前正文阅读视图。',
      'clear-hidden',
      'info',
      { isHiddenInfo: true },
    )
  }

  if ((e.status === 404 && /_HIDDEN$/.test(e.code)) || /^11_0\d{2}_HIDDEN$/.test(e.code)) {
    return make(
      '记录不存在或当前账号不可见（404 反枚举保护）',
      `服务端返回 ${e.code}。目标可能不存在、已被删除/回收，或您不在其可见范围内。按不可见处理而非系统故障，建议关闭当前详情并刷新列表第一页。`,
      'clear-hidden',
      'info',
      { isHiddenInfo: true },
    )
  }

  if (e.code === '11_020_USAGE_SCOPE' || e.code === '11_014_USAGE_SCOPE' || e.code === '11_017_USAGE_SCOPE') {
    return make(
      '阅读凭证（usage_id）已失效或不属于当前身份',
      `服务端返回 ${e.code}：反馈凭证不属于当前账号/访客、客户或站点。请点击「刷新阅读凭证」重新拉取当前正文获取新的 usage_id 后再提交；您已填写的反馈内容与选择已保留，不会丢失。`,
      'refresh-usage',
      'warning',
    )
  }

  if (e.code === '11_006_TICKET_OPEN') {
    return make(
      '工单未结案或目标空间不满足提炼条件（409）',
      `服务端返回 11_006_TICKET_OPEN（${e.message || '问题未解决'}）。未结案工单不可提炼：只有状态为已结案（closed）的工单才可提炼，且目标空间必须为「启用中（active=true）的内部（internal）空间」。您填写的摘要已保留。`,
      'none',
      'warning',
      { fieldKey: 'ticket_id' },
    )
  }

  if (e.code === '11_006_REDACT_REQUIRED') {
    return make(
      '摘要含疑似未脱敏敏感信息（422 11_006_REDACT_REQUIRED）',
      `服务端检测到口令、密钥、手机号、网址域名或企业全称等敏感子串。请点击「一键掩码疑似敏感串」处理或手动修改，切勿原样外发。您填写的摘要已保留供本地修改。${e.message ? `（服务端提示：${e.message}）` : ''}`,
      'none',
      'warning',
      { fieldKey: 'summary' },
    )
  }

  if (e.code === '11_008_KNOWLEDGE_CHECK') {
    return make(
      '送审前检查未通过（11_008_KNOWLEDGE_CHECK）',
      `请核对以下检查项：① 已勾选「人工核对确认」（对外稿或 AI 生成稿必须勾选）；② 关联附件 parse_state 全部为「已核实 verified」；③ 若空间绑定了审批模板，该模板在模块 10 中已有已发布（published）版本。${e.message ? `服务端提示：${e.message}。` : ''}表单与勾选已保留。`,
      'none',
      'warning',
    )
  }

  if (e.code === '11_030_GUARD' || e.code === '11_030_STATE') {
    return make(
      '不满足免审入库条件（公开/客户/对外稿不可免审）',
      `仅启用中的「内部空间（kind=internal）」且「非对外稿（external=false）」的草稿可免审入库。公开空间、客户空间或对外稿须走 008 送审与审核发布；绑定了模块 10 审批模板的版本亦须走流程。${e.message ? `服务端提示：${e.message}。` : ''}可改用下方「送审」入口。`,
      'none',
      'warning',
    )
  }

  if (e.code === '11_005_REVISION_SOURCE') {
    return make(
      '来源修订或条目版本已变化（11_005_REVISION_SOURCE）',
      '来源修订不存在、不属于当前条目，或条目已被并发更新。您的本地标题、正文与修订说明已保留，绝不自动覆盖；可点击「刷新最新详情与版本」拉取最新 row_version 后，由您确认「以最新基准另存新草稿」。',
      'refresh-version',
      'warning',
    )
  }

  if (e.code === '11_072_INCOMPLETE') {
    return make(
      '版本内容不完整（409 11_072_INCOMPLETE）',
      '服务端 072 因标题或正文为空拒绝返回编辑视图。本地未保存草稿已保留，绝不以空值覆盖服务端草稿；请先修复本地标题/正文或另存新草稿。',
      'none',
      'warning',
    )
  }

  if (e.code === '11_021_LOCKED' || e.code === '11_021_EMPTY') {
    return e.code === '11_021_LOCKED'
      ? make('空间锁定字段不可通过改名接口修改（409 11_021_LOCKED）', '021 仅允许修改名称 name。复核周期 review_days/remind_days、启停 active、审批模板 review_template_id 等均为锁定字段，请勿夹带；启停请走 022/023。', 'none', 'warning')
      : make('空间名称未发生变化（11_021_EMPTY）', '新名称与原名称相同或为空。请输入非空且不同的新名称后再保存。', 'none', 'info', { fieldKey: 'name' })
  }

  if (e.code === '11_001_SPACE_SCOPE') {
    return make('空间参数不符合约束（422 11_001_SPACE_SCOPE）', `请检查：编码 1～48 位字母数字_- 且全局唯一；名称 1～120 字；可见范围与空间类型匹配；负责人为在职员工；绑定审批模板须为 kb_revision 资源且启用；禁止传 entity_id。${e.message ? `服务端提示：${e.message}` : ''}`, 'none', 'warning')
  }

  if (e.code === '11_003_POLICY_BOUNDARY') {
    return make('访问策略主体、时间窗或范围越界（422）', `account 主体必须是 realm=staff 的在职员工账号 ID（不能填客户账号）；department/role/customer/project 须为对应表存在的对象；目录/条目须属于当前空间；结束时间须晚于开始时间及当前时间。${e.message ? `服务端提示：${e.message}` : ''}`, 'none', 'warning')
  }

  if (e.code === '11_009_KB_UNAPPROVED' || e.code === '11_009_TARGET_UNAVAILABLE' || e.code === '11_009_GUARD') {
    const hints: Record<string, string> = {
      '11_009_KB_UNAPPROVED': '仅状态为「已核准（approved）」的修订可发布，请确认修订已通过审核。',
      '11_009_TARGET_UNAVAILABLE': '目标不存在或不可投放：内部空间不可客户/公开投放；项目目标须同时含客户；资产/权益目标属模块 07 未开放。目标列表与输入已保留。',
      '11_009_GUARD': '空间已停用或条目未启用（active），请先启用空间与条目后重试。输入的目标与参数已保留。',
    }
    return make('发布前置校验未通过', `${hints[e.code]}${e.message ? `（服务端提示：${e.message}）` : ''}`, e.code === '11_009_KB_UNAPPROVED' ? 'refresh-version' : 'none', 'warning', { fieldKey: e.code === '11_009_TARGET_UNAVAILABLE' ? 'targets' : undefined })
  }

  if (e.code === '11_010_KB_INACTIVE') {
    return make('该发布记录已撤回或不在可撤回状态', `当前发布可能已被并发撤回、过期或尚未生效（服务端 ${e.code}）。请刷新发布列表查看最新状态，未重复撤回。`, 'refresh-version', 'info')
  }

  if (e.code === '11_011_REVISION_NOT_APPROVED') {
    return make(
      '关联修订尚未核准，不能办结（422 11_011_REVISION_NOT_APPROVED）',
      `服务端仅允许关联「已核准（approved）」状态的修订办结；草稿（draft）、审核中（reviewing）或退回（returned）修订须先完成审核核准。本次请求已被拒绝，服务端未写入回复，反馈仍保持「处理中（processing）」未办结，已填写的回复草稿与修订 ID 均已保留，请更换已核准修订后重新提交。${e.message ? `（服务端说明：${e.message}）` : ''}`,
      'none',
      'warning',
      { fieldKey: 'revision_id' },
    )
  }

  if (e.code === '11_011_REVISION_INVALID') {
    return make(
      '解决修订不存在（422 11_011_REVISION_INVALID）',
      `您填写的 revision_id 在服务端不存在，未通过办结校验。请核对修订 UUID 是否输入完整、准确，或改填已核准（approved）修订的 UUID。本次请求已被拒绝，服务端未写入回复，反馈仍保持「处理中（processing）」未办结，回复草稿与输入的修订 ID 均已保留。${e.message ? `（服务端说明：${e.message}）` : ''}`,
      'none',
      'warning',
      { fieldKey: 'revision_id' },
    )
  }

  if (e.code === '11_011_MERGE_LOOP') {
    return make('合并目标形成循环或指向自身（422 11_011_MERGE_LOOP）', '合并目标不能是反馈自身，也不能形成间接循环引用。请改用其他有效反馈 ID 合并，或切换为「关联已核准修订（revision_id）」方式办结。您填写的回复草稿与合并目标已保留。', 'none', 'warning', { fieldKey: 'merged_id' })
  }

  if (e.code === '11_011_GUARD' || e.code === '11_011_STATE') {
    return make('反馈尚未认领或当前状态不可办结', '办结 011 要求反馈处于「处理中（processing）」且由认领人本人办理：请先执行「认领（040）」，或刷新列表确认是否已被他人认领/办结。回复草稿已保留。', 'refresh-version', 'warning')
  }

  if (e.code === '11_031_EVIDENCE' || e.code === '11_034_EVIDENCE' || e.code === '11_038_EVIDENCE') {
    return make('缺少必填核实/复核结论（conclusion）', `该动作服务端强制要求 conclusion（1～1000 字）：${e.message || '缺少核实结论'}。请补充具体核实依据后重新提交。`, 'none', 'warning', { fieldKey: 'conclusion' })
  }

  if (e.code === '11_018_SEARCH_EMPTY' || e.code === '11_012_SEARCH_EMPTY' || e.code === '11_015_SEARCH_EMPTY') {
    return make('请输入有效检索关键词', '关键词去除首尾空白后须为 1～120 个字符；空关键词不会当作「零命中」展示。', 'none', 'info', { fieldKey: 'query' })
  }

  if (e.code === '11_070_FILE_HIDDEN') {
    return make('附件不可用或已下架（404 11_070_FILE_HIDDEN）', '文件未核实、存储状态非 ready 或所属修订已撤下。将重新拉取正文与附件列表核对最新状态。', 'refresh-version', 'warning')
  }

  if (e.status === 429 || e.code === '11_070_DOWNLOAD_LIMIT') {
    const secs = parseKbRetryAfter(e)
    return make('请求过于频繁（429 限流保护）', `请按 Retry-After 提示冷却后再手动重试，不要连续点击。${secs !== undefined ? `需等待约 ${secs} 秒。` : ''}`, 'none', 'warning', { retryAfterSecs: secs })
  }

  if (e.code === 'KEY_CONFLICT') {
    if (/已存在|编码|code/i.test(e.message) && e.status === 409) {
      return make('空间编码已存在（code 唯一冲突）', `空间编码 ${e.message} 已被占用（服务端复用 409 KEY_CONFLICT 返回唯一冲突）。请更换新的空间编码后重新提交。`, 'none', 'warning', { fieldKey: 'code' })
    }
    return make('幂等键内容冲突（KEY_CONFLICT）', '同一 Idempotency-Key 被用于不同请求参数。修改参数后重新提交会自动分配新键；若未改参数，请勿担心重复写入，服务端保证同键幂等。', 'refresh-version', 'warning')
  }

  if (e.code === '11_023_GUARD' || e.code === '11_024_GUARD') {
    return make('状态启用前置守卫未通过（409）', `${e.message || '前置条件未满足'}。启用空间要求负责人有效且审批模板（若有）已发布；启用条目要求空间已启用且已有「已核准（approved）」修订。`, 'refresh-version', 'warning')
  }

  if (e.status === 412 || e.code === 'STALE_VERSION') {
    const rv = Number(e.details?.current_row_version)
    return make(
      '数据已被他人修改（412 STALE_VERSION 乐观锁冲突）',
      `您编辑期间对象已被他人更新，本次未写入。请对照下方「本地待提交值 vs 服务端最新值」，选择以最新版为基础重新编辑（仅重读详情与版本号，绝不自动合并或自动重提）。${Number.isSafeInteger(rv) && rv > 0 ? `服务端当前 row_version = ${rv}。` : ''}`,
      'refresh-version',
      'warning',
      { currentRowVersion: Number.isSafeInteger(rv) && rv > 0 ? rv : undefined },
    )
  }

  if (e.status === 428 || e.code === 'VERSION_REQUIRED') {
    return make('缺少原版本头 If-Match（428 VERSION_REQUIRED）', '请求未携带有效的原版本 If-Match，服务端拒绝写入。请点击「重新读取最新详情与版本号」刷新本地 row_version（不自动重放写请求），核对后由您手动再次提交。', 'refresh-version', 'warning')
  }

  if (isCursorErrorCode(e.code) || (e.code === '11_073_CURSOR' && e.status === 422)) {
    return make('分页游标已失效或分页参数不受支持', `服务端返回 ${e.code}（${e.message || '游标无效'}）。可点击「清除游标回到第一页」重新加载第一页，已加载的其他数据不受影响。`, 'reset-cursor', 'warning')
  }

  if (isFilterErrorCode(e.code)) {
    return make('筛选参数超出白名单或格式不合法', `服务端返回 ${e.code}：${e.message || '筛选字段或枚举值不被接受'}。请恢复默认筛选后重查。`, 'reset-filter', 'warning')
  }

  if (e.code === 'INVALID_FIELD' && e.issues.length) {
    return make('字段校验未通过（422）', '请根据下方定位字段修正后重试，已填写内容已保留。', 'none', 'warning', { fieldKey: e.issues[0]?.field })
  }

  if (/^11_0\d{2}_STATE$/.test(e.code)) {
    return make(`当前状态不支持该操作（${e.code}）`, `${e.message || '目标状态不满足状态机源状态要求'}。状态可能已被其他同事并发变更，请刷新最新状态后再操作。`, 'refresh-version', 'warning')
  }

  if (/^11_0\d{2}_GUARD$/.test(e.code)) {
    return make('业务前置守卫未通过', `${e.message || '操作未通过服务端前置守卫校验'}（${e.code}）。请核对对象当前状态、归属与前置条件后重试。`, 'refresh-version', 'warning')
  }

  if (e.status === 401) {
    return make('登录会话已过期或失效（401）', '当前登录状态已失效，受保护缓存已清理，即将跳转登录页。', 'reauth', 'warning')
  }
  if (e.status === 403 || e.code === 'CSRF_FAILED') {
    if (e.code === 'CSRF_FAILED' || e.code === 'CSRF_REQUIRED_LOCAL') {
      return make('CSRF 防伪令牌校验失败或缺失', '系统会自动尝试从当前 Cookie 会话恢复 CSRF 一次；若仍失败，请点击右上角「恢复 CSRF」或重新登录后再提交，未写入任何业务数据。', 'reauth', 'warning')
    }
    return make('无权限执行该操作（403 服务端逐对象鉴权拒绝）', `当前账号缺少对应 api.11.* 权限点或不在对象数据范围内（${e.code}）。页面不会展示越权数据，也不会自动重试；请更换有权限账号或联系权限管理员。`, 'none', 'error')
  }
  if (e.status === 0 || e.code === 'NETWORK_ERROR' || e.code === 'ECONNRESET') {
    return make('网络异常或响应超时（结果未确认）', '请求可能已到达服务端但响应丢失，无法直接认定写入失败。点击「沿用原幂等键重试」：参数不变时沿用同一 Idempotency-Key，服务端若已成功会原样返回首次结果，不会重复建单。', 'retry-network', 'warning')
  }
  if (e.status >= 500 || e.code === 'INTERNAL') {
    return make(`服务端异常（HTTP ${e.status || 500}）`, `${e.message || '服务端内部错误'}。请先刷新查询确认业务是否已落库或状态是否已变化，未确认前不要重复新建。可凭下方 request_id 联系管理员排查。`, 'refresh-version', 'error')
  }
  if (e.status === 409) {
    return make(`业务状态冲突（409 ${e.code}）`, `${e.message || '对象状态已变化或存在并发冲突'}。已保留本地输入，请刷新最新状态后重试。`, 'refresh-version', 'warning')
  }
  return make(`请求未完成（${e.status || ''} ${e.code}）`, `${e.message || '操作未成功'}。已保留本地输入，请核对后重试。`, 'refresh-version', 'warning')
}

export interface KbDictOption {
  id: string
  label: string
  raw: Record<string, unknown>
}

export function normalizeKbDictRows(kind: string, rows: unknown[]): KbDictOption[] {
  const out: KbDictOption[] = []
  const seen = new Set<string>()
  for (const item of Array.isArray(rows) ? rows : []) {
    if (!item || typeof item !== 'object') continue
    const r = item as Record<string, unknown>
    if (!isUuid(r.id)) continue
    if (kind === 'account') {
      if (r.realm !== undefined && r.realm !== 'staff') continue
      if (r.state !== undefined && r.state !== 'active') continue
    }
    if ((kind === 'department' || kind === 'employee') && r.state !== undefined && r.state !== 'active') continue
    if (kind === 'ticket_closed' && r.status !== 'closed') continue
    if (seen.has(String(r.id))) continue
    seen.add(String(r.id))
    let label = ''
    if (kind === 'ticket_closed') {
      label = [r.ticket_no, r.title].map((x) => String(x ?? '').trim()).filter(Boolean).join(' · ')
    } else if (kind === 'employee' && r.name) {
      label = r.staff_no ? `${String(r.name)}（工号 ${String(r.staff_no)}）` : String(r.name)
    } else {
      for (const k of ['name', 'company', 'login', 'display_name', 'project_no', 'code']) {
        const v = String(r[k] ?? '').trim()
        if (v) { label = v; break }
      }
      if (label && r.name && kind === 'wf_template' && r.code) label = `${label}（${String(r.code)}）`
      if (!label && kind === 'account') label = String(r.login ?? '') || '员工账号'
    }
    out.push({ id: String(r.id), label: label || `记录 ${String(r.id).slice(0, 8)}`, raw: r })
  }
  return out
}
