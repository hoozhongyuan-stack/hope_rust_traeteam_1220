/**
 * 客户中心模块 05 工单门户（UI-05-01 我的工单 / UI-05-02 提交报障 / UI-05-03 工单进度与确认）纯函数层。
 * 披露白名单原则：仅投影契约允许的字段（列表 id/ticket_no/title/submitted_at/status；详情 ticket_no/status/feedback_at/
 * messages[sent_at/body/file_ids]/solution_id/solution/row_version），任何内部备注、作者、权限、成本字段绝不进入客户端模型。
 * 所有命名加 Ticket 前缀避免 Nuxt 自动导入同名冲突。
 */

export const PORTAL_TICKET_STATUS_LABELS: Record<string, string> = {
  new: '待受理',
  queued: '待接单',
  working: '处理中',
  input: '待补充信息',
  verify: '待确认方案',
  closed: '已关闭',
  cancelled: '已取消',
}

export const PORTAL_TICKET_STATUS_BADGE: Record<string, string> = {
  new: 'status-processing',
  queued: 'status-warn',
  working: 'status-processing',
  input: 'status-warn',
  verify: 'status-warn',
  closed: 'status-success',
  cancelled: 'status-neutral',
}

export const PORTAL_URGENCY_OPTIONS = ['紧急', '较高', '普通', '低'] as const

export const PORTAL_RATING_DIMENSIONS = [
  { key: 'attitude', label: '服务态度' },
  { key: 'speed', label: '响应速度' },
  { key: 'outcome', label: '解决效果' },
  { key: 'overall', label: '综合评价' },
] as const

export const PORTAL_SLA_FACTS = {
  workWindow: '09:00–18:00',
  workStartHour: 9,
  workEndHour: 18,
  warnPercent: 80,
  autoCloseWorkdays: 3,
  remindWorkdaysBefore: 1,
  reopenNaturalDays: 7,
  defaultTargets: [
    { priority: 'P1', label: 'P1 紧急', reply: '15 分钟', resolve: '4 服务小时' },
    { priority: 'P2', label: 'P2 高', reply: '30 分钟', resolve: '8 服务小时' },
    { priority: 'P3', label: 'P3 普通', reply: '2 服务小时', resolve: '18 服务小时' },
    { priority: 'P4', label: 'P4 低', reply: '4 服务小时', resolve: '45 服务小时' },
  ],
}

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i
const MONEY_RE = /^\d+(\.\d{1,2})?$/

const CREDENTIAL_PATTERNS = [
  'password=',
  'password:',
  'passwd=',
  'pwd=',
  'secret=',
  'secret:',
  'token=',
  'api_key=',
  'apikey=',
  'private_key',
  'begin private key',
  'begin rsa private key',
  '账号密码',
  '登录密码',
  '密码是',
  '密码：',
  '密码:',
  '密钥是',
  '密钥：',
  '密钥:',
  'accesskeyid',
  'access key secret',
]

export function isTicketUuid(value: unknown): value is string {
  return typeof value === 'string' && UUID_RE.test(value.trim())
}

export function containsPortalCredential(text: unknown): boolean {
  const lower = String(text ?? '').toLowerCase()
  return CREDENTIAL_PATTERNS.some((p) => lower.includes(p))
}

export function portalTicketStatusLabel(status: string): string {
  return PORTAL_TICKET_STATUS_LABELS[status] || status || '处理中'
}

export function portalTicketBadgeClass(status: string): string {
  return PORTAL_TICKET_STATUS_BADGE[status] || 'status-neutral'
}

export interface PortalProgressStep {
  key: string
  label: string
  state: 'done' | 'current' | 'todo' | 'cancelled'
}

export function portalTicketProgressSteps(status: string): PortalProgressStep[] {
  const nodes = [
    { key: 'new', label: '提交与受理' },
    { key: 'queued', label: '排队接单' },
    { key: 'working', label: '处理推进' },
    { key: 'verify', label: '方案确认' },
    { key: 'closed', label: '关闭结案' },
  ]
  if (status === 'cancelled') {
    return nodes.map((n, i) => ({ ...n, label: i === 4 ? '已取消' : n.label, state: i === 4 ? 'cancelled' : 'todo' }))
  }
  const idxMap: Record<string, number> = { new: 0, queued: 1, working: 2, input: 2, verify: 3, closed: 4 }
  const cur = idxMap[status] ?? 0
  return nodes.map((n, i) => ({
    ...n,
    label: status === 'input' && i === 2 ? '等待您补充资料' : n.label,
    state: status === 'closed' ? 'done' : i < cur ? 'done' : i === cur ? 'current' : 'todo',
  }))
}

/** 固定 UTC+8 北京时间展示。 */
export function formatPortalBeijing(value: unknown): string {
  if (value === null || value === undefined || value === '') return '—'
  const d = value instanceof Date ? value : new Date(String(value))
  if (Number.isNaN(d.getTime())) return String(value)
  const iso = new Date(d.getTime() + 8 * 3600_000).toISOString()
  return `${iso.slice(0, 10)} ${iso.slice(11, 16)}（北京时间）`
}

export function toPortalIsoFromBeijing(value: unknown): string {
  if (value === null || value === undefined) return ''
  if (value instanceof Date) return Number.isNaN(value.getTime()) ? '' : value.toISOString()
  const s = String(value).trim()
  if (!s) return ''
  if (/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(:\d{2})?$/.test(s)) {
    const withSec = s.length === 16 ? `${s}:00` : s
    const d = new Date(`${withSec}+08:00`)
    return Number.isNaN(d.getTime()) ? '' : d.toISOString()
  }
  const d = new Date(s)
  return Number.isNaN(d.getTime()) ? '' : d.toISOString()
}

export function nowPortalBeijingInput(now: Date = new Date()): string {
  return new Date(now.getTime() + 8 * 3600_000).toISOString().slice(0, 16)
}

export interface PortalTicketListItem {
  id: string
  ticket_no: string
  title: string
  submitted_at: string
  status: string
}

export interface PortalTicketMessage {
  sent_at: string
  body: string
  file_ids: string[]
}

export interface PortalTicketView {
  ticket_no: string
  status: string
  feedback_at: string | null
  messages: PortalTicketMessage[]
  solution_id: string | null
  solution: string | null
  row_version: number
}

/** 服务端/BFF/客户端三处统一白名单投影：严格只保留对客契约字段。 */
export function normalizePortalTicketList(raw: unknown): PortalTicketListItem[] {
  if (!Array.isArray(raw)) return []
  const out: PortalTicketListItem[] = []
  for (const item of raw) {
    if (!item || typeof item !== 'object') continue
    const r = item as Record<string, unknown>
    out.push({
      id: String(r.id ?? ''),
      ticket_no: String(r.ticket_no ?? ''),
      title: String(r.title ?? ''),
      submitted_at: typeof r.submitted_at === 'string' ? r.submitted_at : '',
      status: String(r.status ?? ''),
    })
  }
  return out
}

export function normalizePortalTicketView(raw: unknown): PortalTicketView {
  const r = raw && typeof raw === 'object' ? (raw as Record<string, unknown>) : {}
  const rawMessages = Array.isArray(r.messages) ? r.messages : []
  const messages: PortalTicketMessage[] = []
  for (const m of rawMessages) {
    if (!m || typeof m !== 'object') continue
    const mr = m as Record<string, unknown>
    // 纵深防御：即使上游误带内部备注或 visibility 非 public 的消息，也在投影层丢弃
    if (mr.visibility !== undefined && mr.visibility !== 'public') continue
    if (mr.internal === true || mr.kind === 'internal' || mr.kind === 'internal_note') continue
    const files = Array.isArray(mr.file_ids)
      ? mr.file_ids.filter((x): x is string => typeof x === 'string')
      : []
    messages.push({
      sent_at: typeof mr.sent_at === 'string' ? mr.sent_at : '',
      body: typeof mr.body === 'string' ? mr.body : '',
      file_ids: files,
    })
  }
  const rvRaw = Number(r.row_version)
  return {
    ticket_no: String(r.ticket_no ?? ''),
    status: String(r.status ?? ''),
    feedback_at: typeof r.feedback_at === 'string' ? r.feedback_at : null,
    messages,
    solution_id: r.solution_id && isTicketUuid(String(r.solution_id)) ? String(r.solution_id) : null,
    solution: typeof r.solution === 'string' && r.solution ? r.solution : null,
    row_version: Number.isInteger(rvRaw) && rvRaw > 0 ? rvRaw : 0,
  }
}

export function portalPageMeta(body: unknown): { hasMore: boolean; nextCursor: string | null } {
  const b = body && typeof body === 'object' ? (body as Record<string, unknown>) : {}
  const p = (b.page && typeof b.page === 'object' ? b.page : b.meta && typeof b.meta === 'object' ? b.meta : {}) as Record<string, unknown>
  const hasMore = p.has_more === true
  const nextCursor = hasMore && typeof p.next_cursor === 'string' && p.next_cursor ? p.next_cursor : null
  return { hasMore: Boolean(hasMore && nextCursor), nextCursor }
}

export function portalAutoCloseText(manualConfirm?: boolean | null): string {
  if (manualConfirm === true) {
    return '合同约定须客户人工确认（manual_confirm=true），本单不自动关闭，仅在您明确确认后关闭。'
  }
  return `提交解决方案后累计 ${PORTAL_SLA_FACTS.autoCloseWorkdays} 个工作日（09:00–18:00 计时，合同日历优先）未反馈可自动关闭，关闭前 ${PORTAL_SLA_FACTS.remindWorkdaysBefore} 个工作日提醒；P1 紧急、投诉、争议、未完成收费核对或约定人工确认的工单不自动关闭。`
}

export interface PortalTicketValidation<T = Record<string, unknown>> {
  ok: boolean
  errors: string[]
  body: T
}

function done<T>(errors: string[], body: T): PortalTicketValidation<T> {
  return { ok: errors.length === 0, errors, body }
}

export function parsePortalUuidText(text: unknown): { ok: boolean; ids: string[]; error: string } {
  const s = String(text ?? '').trim()
  if (!s) return { ok: true, ids: [], error: '' }
  const parts = s.split(/[\s,，;；]+/).map((x) => x.trim()).filter(Boolean)
  const ids: string[] = []
  for (const p of parts) {
    if (!isTicketUuid(p)) return { ok: false, ids: [], error: `文件/资产编号「${p}」不是有效 UUID` }
    if (!ids.includes(p)) ids.push(p)
  }
  return { ok: true, ids, error: '' }
}

export function validatePortalTicketCreate(raw: Record<string, unknown>): PortalTicketValidation {
  const errors: string[] = []
  const categoryId = String(raw.category_id ?? '').trim()
  const title = String(raw.title ?? '').trim()
  const details = String(raw.details ?? '').trim()
  const urgency = String(raw.urgency ?? '').trim()
  if (!isTicketUuid(categoryId)) errors.push('服务分类编号（category_id）必填且须为有效 UUID')
  if (!title || Array.from(title).length > 200) errors.push('问题标题必填且不超过 200 字')
  if (!details || Array.from(details).length > 8000) errors.push('问题详情必填且不超过 8000 字')
  if (containsPortalCredential(title) || containsPortalCredential(details)) {
    errors.push('请勿在工单中填写账号密码、密钥或令牌等凭据；远程协助将通过授权范围另行确认')
  }
  if (!urgency || Array.from(urgency).length > 16) errors.push('紧急程度必填且不超过 16 字')
  const body: Record<string, unknown> = { category_id: categoryId, title, details, urgency }
  const assetId = String(raw.asset_id ?? '').trim()
  if (assetId) {
    if (!isTicketUuid(assetId)) errors.push('资产编号（asset_id）须为有效 UUID，无资产可留空')
    else body.asset_id = assetId
  }
  const occurredRaw = raw.occurred_at
  if (occurredRaw !== undefined && occurredRaw !== null && String(occurredRaw).trim() !== '') {
    const iso = toPortalIsoFromBeijing(occurredRaw)
    if (!iso) errors.push('故障发生时间格式不正确')
    else body.occurred_at = iso
  }
  for (const k of ['impact', 'reproduce', 'error_text', 'expected'] as const) {
    const v = String(raw[k] ?? '').trim()
    if (v) {
      if (Array.from(v).length > 2000) errors.push('补充说明单项不超过 2000 字')
      if (containsPortalCredential(v)) errors.push('补充说明中不得包含密码、密钥或令牌等凭据')
      else body[k] = v
    }
  }
  const filesRaw = raw.file_ids_text !== undefined ? raw.file_ids_text : raw.file_ids
  if (Array.isArray(filesRaw)) {
    for (const f of filesRaw) {
      if (!isTicketUuid(String(f))) errors.push('附件编号 file_ids 须全部为有效 UUID')
    }
    if (filesRaw.length) body.file_ids = filesRaw.map(String)
  } else {
    const parsed = parsePortalUuidText(filesRaw)
    if (!parsed.ok) errors.push(parsed.error)
    if (parsed.ids.length) body.file_ids = parsed.ids
  }
  return done(errors, body)
}

export function validatePortalMessage(raw: Record<string, unknown>): PortalTicketValidation {
  const errors: string[] = []
  const kind = String(raw.kind ?? '').trim()
  const body = String(raw.body ?? '').trim()
  if (!['supplement', 'urge'].includes(kind)) errors.push('沟通类型仅支持补充材料（supplement）或催办（urge）')
  if (!body || Array.from(body).length > 8000) errors.push('留言内容必填且不超过 8000 字')
  if (containsPortalCredential(body)) errors.push('留言不得包含密码、密钥或令牌等凭据')
  const out: Record<string, unknown> = { kind, body }
  const parsed = parsePortalUuidText(raw.file_ids_text !== undefined ? raw.file_ids_text : raw.file_ids)
  if (!parsed.ok) errors.push(parsed.error)
  if (parsed.ids.length) out.file_ids = parsed.ids
  return done(errors, out)
}

export function validatePortalRemote(raw: Record<string, unknown>): PortalTicketValidation {
  const errors: string[] = []
  const employeeId = String(raw.employee_id ?? '').trim()
  const envId = String(raw.env_id ?? '').trim()
  if (!isTicketUuid(employeeId)) errors.push('被授权工程师编号 employee_id 须为有效 UUID（可在沟通中向客服核对）')
  if (!isTicketUuid(envId)) errors.push('目标环境编号 env_id 须为有效 UUID')
  const scopeList = Array.isArray(raw.scope)
    ? raw.scope.map((s) => String(s).trim()).filter(Boolean)
    : String(raw.scope ?? '').split(/[\n;；]+/).map((s) => s.trim()).filter(Boolean)
  if (!scopeList.length) errors.push('远程协助范围 scope 至少填写一项允许操作（每行一项）')
  if (scopeList.length > 30) errors.push('远程协助范围最多 30 项')
  for (const s of scopeList) {
    if (Array.from(s).length > 120) errors.push(`范围项「${s.slice(0, 20)}…」超过 120 字限制`)
  }
  const startsAt = toPortalIsoFromBeijing(raw.starts_at)
  const endsAt = toPortalIsoFromBeijing(raw.ends_at)
  if (!startsAt) errors.push('授权开始时间 starts_at 格式不正确（按北京时间填写）')
  if (!endsAt) errors.push('授权结束时间 ends_at 格式不正确（按北京时间填写）')
  if (startsAt && endsAt && new Date(endsAt).getTime() <= new Date(startsAt).getTime()) {
    errors.push('授权结束时间必须晚于开始时间')
  }
  if (endsAt && new Date(endsAt).getTime() <= Date.now()) {
    errors.push('授权结束时间须晚于当前时刻')
  }
  return done(errors, { employee_id: employeeId, env_id: envId, scope: scopeList, starts_at: startsAt, ends_at: endsAt })
}

export function validatePortalChargeConfirm(raw: Record<string, unknown>): PortalTicketValidation {
  const errors: string[] = []
  const chargeId = String(raw.charge_id ?? '').trim()
  const amount = String(raw.amount ?? '').trim()
  if (!isTicketUuid(chargeId)) errors.push('收费确认单编号 charge_id 须为有效 UUID（以客服报价通知为准）')
  if (!MONEY_RE.test(amount) || Number(amount) <= 0) errors.push('确认金额须与报价一致，为大于 0 的十进制数（最多两位小数）')
  return done(errors, { charge_id: chargeId, amount })
}

export function validatePortalFeedback(raw: Record<string, unknown>): PortalTicketValidation {
  const errors: string[] = []
  const solutionId = String(raw.solution_id ?? '').trim()
  const resolved = raw.resolved === true || raw.resolved === 'true'
  const reason = String(raw.reason ?? '').trim()
  if (!isTicketUuid(solutionId)) errors.push('当前尚无待确认的解决方案编号 solution_id，请刷新进度')
  if (!resolved) {
    if (!reason) errors.push('退回（尚未解决）时必须填写原因说明，便于工程师继续处理')
    else if (Array.from(reason).length > 500) errors.push('退回原因不超过 500 字')
  }
  if (reason && containsPortalCredential(reason)) errors.push('说明中不得包含凭据')
  const body: Record<string, unknown> = { solution_id: solutionId, resolved }
  if (reason) body.reason = reason
  return done(errors, body)
}

export function validatePortalReopen(raw: Record<string, unknown>): PortalTicketValidation {
  const errors: string[] = []
  const solutionId = String(raw.solution_id ?? '').trim()
  const reason = String(raw.reason ?? '').trim()
  if (!isTicketUuid(solutionId)) errors.push('缺少原解决方案编号 solution_id，请刷新进度后重试')
  if (!reason) errors.push('申请重开须填写问题重现说明 reason')
  else if (Array.from(reason).length > 500) errors.push('重开原因不超过 500 字')
  if (reason && containsPortalCredential(reason)) errors.push('重开原因不得包含凭据')
  return done(errors, { solution_id: solutionId, reason })
}

export function validatePortalRating(raw: Record<string, unknown>): PortalTicketValidation {
  const errors: string[] = []
  const solutionId = String(raw.solution_id ?? '').trim()
  if (!isTicketUuid(solutionId)) errors.push('缺少结案方案编号 solution_id，仅已关闭轮次可评价')
  const body: Record<string, unknown> = { solution_id: solutionId }
  for (const d of PORTAL_RATING_DIMENSIONS) {
    const n = Number(raw[d.key])
    if (!Number.isInteger(n) || n < 1 || n > 5) errors.push(`${d.label}评分须为 1～5 的整数星级`)
    else body[d.key] = n
  }
  const comment = String(raw.comment ?? '').trim()
  if (comment) {
    if (Array.from(comment).length > 1000) errors.push('评价留言不超过 1000 字')
    if (containsPortalCredential(comment)) errors.push('评价留言不得包含凭据')
    body.comment = comment
  }
  return done(errors, body)
}

export interface PortalTicketHeaders {
  csrfToken: string
  idempotencyKey: string
  ifMatch: string
}

/** 构造门户写请求头（内存 CSRF、If-Match 取对象 row_version、幂等键）；缺失时本地抛错不发请求。 */
export function buildPortalTicketWriteHeaders(csrfToken: string, rowVersion: number, idempotencyKey: string): PortalTicketHeaders {
  const csrf = String(csrfToken || '').trim()
  if (!csrf) throw new Error('缺少内存 CSRF 令牌，请先获取防伪令牌后再提交')
  if (!Number.isInteger(rowVersion) || rowVersion <= 0) throw new Error('缺少有效的 row_version（If-Match），请刷新进度后再提交')
  const key = String(idempotencyKey || '').trim()
  if (!key || key.length > 96) throw new Error('Idempotency-Key 缺失或超过 96 字符')
  return { csrfToken: csrf, idempotencyKey: key, ifMatch: `"${rowVersion}"` }
}

export function newPortalTicketKey(prefix = 'ptk'): string {
  const rand = typeof globalThis.crypto?.randomUUID === 'function'
    ? globalThis.crypto.randomUUID()
    : `${Date.now().toString(36)}${Math.random().toString(36).slice(2, 10)}`
  return `${prefix}-${rand}`.slice(0, 96)
}

/** 切换客户或站点时清空门户工单内存状态（防跨企业/跨站点残留）。 */
export function shouldClearPortalTicketState(previousKey: string | null, nextKey: string | null): boolean {
  if (!previousKey || !nextKey) return false
  return previousKey !== nextKey
}

export interface PortalTicketErrorView {
  title: string
  detail: string
  kind: 'forbidden' | 'hidden' | 'stale' | 'version-required' | 'rated' | 'network' | 'state' | 'generic'
  retryable: boolean
}

export function portalTicketErrorCopy(status: number, code: string, message?: string): PortalTicketErrorView {
  const msg = String(message || '').trim()
  const st = status
  const c = code || ''
  if (st === 412 || c === 'STALE_VERSION') {
    return { title: '数据已被更新（412 版本冲突）', detail: `${msg || '工单在您操作期间已有新进展'}。下方已列出当前页面内容与服务端最新内容对照，请核对后重新确认提交。`, kind: 'stale', retryable: true }
  }
  if (st === 428 || c === 'VERSION_REQUIRED') {
    return { title: '缺少有效版本号（428）', detail: `${msg || '未携带 If-Match 版本号'}。已为您刷新获取最新进度与版本号，请核对后再提交。`, kind: 'version-required', retryable: true }
  }
  if (st === 403 || c === 'CSRF_FAILED') {
    if (c === 'CSRF_FAILED') {
      return { title: '防伪令牌校验失败（403）', detail: '已重新获取内存防伪令牌，请重新点击提交；如仍失败请重新登录。', kind: 'network', retryable: true }
    }
    return { title: '无权访问或操作（403）', detail: msg || '您的成员状态、企业/站点或披露范围不允许此操作。', kind: 'forbidden', retryable: false }
  }
  if (st === 401) {
    return { title: '登录状态已失效（401）', detail: '请重新登录客户中心后再继续操作。', kind: 'forbidden', retryable: false }
  }
  if (c === '05_003_TICKET_SCOPE' || c === '05_004_TICKET_HIDDEN' || st === 404) {
    return { title: '工单不在当前披露范围内', detail: msg || '该工单未向您当前所在企业/站点开放，或不在您的授权披露范围内；不会展示任何工单细节。', kind: 'hidden', retryable: false }
  }
  if (c === '05_016_RATED') {
    return { title: '本轮已评价（每轮仅一次）', detail: `${msg || '当前结案轮次已完成评价'}。感谢您反馈，重复评价不会再次提交。`, kind: 'rated', retryable: false }
  }
  if (c === '05_015_NEW_TICKET_REQUIRED') {
    const detailText = msg || '当前结案轮次不可原单重开'
    const overWindow = /七自然日|7\s*个?自然日/.test(detailText)
    return { title: overWindow ? '已超过 7 个自然日重开期' : '当前结案轮次不可原单重开', detail: `${detailText}。请在下方「提交报障」另建关联工单并引用原单号。`, kind: 'state', retryable: false }
  }
  if (c === '05_012_CHARGE_CHANGED') {
    return { title: '报价版本或金额已变化（409）', detail: `${msg || '确认金额与报价版本不一致'}。请与客服核对最新报价单号、金额与工单最新状态后再确认。`, kind: 'state', retryable: true }
  }
  if (c === '05_011_REMOTE_SCOPE') {
    return { title: '远程协助授权条件不满足', detail: `${msg || '授权对象、时段或工单状态不符合远程协助规则'}。请核对工程师编号、授权时段（不可为过去时段且结束晚于开始）与当前工单状态。`, kind: 'state', retryable: true }
  }
  if (st === 409 || st === 422) {
    return { title: `当前状态无法完成该操作（${st}${c ? ` ${c}` : ''}）`, detail: msg || '服务端已按业务规则拒绝本次操作，未写入任何数据。', kind: 'state', retryable: false }
  }
  if (st === 0 || st >= 500) {
    return { title: '网络异常或服务暂不可用', detail: `${msg || '连接未成功确认'}。请勿重复换参数乱点；可使用原内容重试（幂等键不变，防止重复提交），或先返回「我的工单」核实状态。`, kind: 'network', retryable: true }
  }
  return { title: `操作未成功（${st}${c ? ` ${c}` : ''}）`, detail: msg || '请核对填写内容后重试。', kind: 'generic', retryable: true }
}

export class PortalTicketHttpError extends Error {
  readonly status: number
  readonly code: string
  readonly idempotencyKey?: string

  constructor(status: number, code: string, message: string, idempotencyKey?: string) {
    super(message)
    this.name = 'PortalTicketHttpError'
    this.status = status
    this.code = code
    this.idempotencyKey = idempotencyKey
  }
}

export type PortalRequestAdapter = (
  url: string,
  init: { method: 'GET' | 'POST'; headers: Record<string, string>; body?: unknown },
) => Promise<{ status: number; body: Record<string, unknown> }>

function parseCsrfToken(body: Record<string, unknown> | undefined): string {
  const d = body?.data && typeof body.data === 'object' ? (body.data as Record<string, unknown>) : {}
  const t = d.csrf ?? d.csrf_token ?? d.csrfToken ?? ''
  return typeof t === 'string' ? t.trim() : ''
}

/**
 * 内存态门户请求客户端：CSRF 只保存在闭包变量（绝不落 localStorage/sessionStorage/自定义 cookie），
 * 遇 CSRF_FAILED 自动重取一次并重试一次；显式 explicitKey 可复用原 Idempotency-Key 做同键幂等重试。
 */
export function createPortalTicketTransport(adapter: PortalRequestAdapter, csrfUrl = '/api/portal/tickets/csrf') {
  let memoryCsrf = ''

  async function ensureCsrf(force = false): Promise<string> {
    if (memoryCsrf && !force) return memoryCsrf
    const res = await adapter(csrfUrl, { method: 'GET', headers: { Accept: 'application/json' } })
    if (res.status !== 200) {
      const b = res.body || {}
      throw new PortalTicketHttpError(
        res.status || 503,
        typeof b.code === 'string' ? b.code : 'CSRF_FETCH_FAILED',
        typeof b.message === 'string' ? b.message : '获取防伪令牌失败',
      )
    }
    const token = parseCsrfToken(res.body)
    if (!token) throw new PortalTicketHttpError(503, 'CSRF_EMPTY', '服务端未返回有效防伪令牌，请重新登录后再试')
    memoryCsrf = token
    return memoryCsrf
  }

  function clearCsrf(): void {
    memoryCsrf = ''
  }

  async function read<T = Record<string, unknown>>(url: string): Promise<{ data: T; page: Record<string, unknown>; meta: Record<string, unknown> }> {
    const res = await adapter(url, { method: 'GET', headers: { Accept: 'application/json' } })
    if (res.status >= 200 && res.status < 300 && res.body?.code === 'OK') {
      const body = res.body
      const page = (body.page && typeof body.page === 'object' ? body.page : {}) as Record<string, unknown>
      const meta = (body.meta && typeof body.meta === 'object' ? body.meta : {}) as Record<string, unknown>
      return { data: res.body.data as T, page, meta }
    }
    const b = res.body || {}
    throw new PortalTicketHttpError(
      res.status || 503,
      typeof b.code === 'string' ? b.code : '',
      typeof b.message === 'string' ? b.message : '读取失败',
    )
  }

  async function write<T = Record<string, unknown>>(
    url: string,
    body: unknown,
    rowVersion: number,
    explicitKey?: string,
  ): Promise<{ data: T; idempotencyKey: string }> {
    const key = (explicitKey || newPortalTicketKey('ptk')).slice(0, 96)
    let token = await ensureCsrf(false)
    for (let attempt = 0; attempt < 2; attempt++) {
      let headers: PortalTicketHeaders
      try {
        headers = buildPortalTicketWriteHeaders(token, rowVersion, key)
      } catch (e) {
        throw new PortalTicketHttpError(428, 'LOCAL_HEADER_GUARD', e instanceof Error ? e.message : '本地请求头校验失败', key)
      }
      const res = await adapter(url, {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          Accept: 'application/json',
          'X-CSRF-Token': headers.csrfToken,
          'Idempotency-Key': headers.idempotencyKey,
          'If-Match': headers.ifMatch,
        },
        body,
      })
      const b = res.body || {}
      if (res.status === 403 && b.code === 'CSRF_FAILED' && attempt === 0) {
        token = await ensureCsrf(true)
        continue
      }
      if (res.status >= 200 && res.status < 300 && b.code === 'OK') {
        return { data: (b.data ?? {}) as T, idempotencyKey: key }
      }
      throw new PortalTicketHttpError(
        res.status || 503,
        typeof b.code === 'string' ? b.code : '',
        typeof b.message === 'string' ? b.message : '提交失败',
        key,
      )
    }
    throw new PortalTicketHttpError(403, 'CSRF_FAILED', '防伪令牌刷新后仍未通过，请重新登录', key)
  }

  return { ensureCsrf, clearCsrf, read, write, hasMemoryToken: () => Boolean(memoryCsrf) }
}

export function portalHttpErrorView(err: unknown): PortalTicketErrorView {
  if (err instanceof PortalTicketHttpError) {
    return portalTicketErrorCopy(err.status, err.code, err.message)
  }
  if (err instanceof Error) {
    return portalTicketErrorCopy(0, 'CLIENT_ERROR', err.message)
  }
  return portalTicketErrorCopy(0, 'UNKNOWN', '')
}
