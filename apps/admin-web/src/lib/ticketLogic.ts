/**
 * 模块 05 工单管理纯函数：状态/优先级/SLA（北京时间工作日 09:00–18:00、80% 预警、超时升级、3 工作日自动关闭与 manual_confirm）、
 * 动作路由裁剪（只出 A01/A02/A03/A10/A11；取消按状态映射实际 A11～A15，A04～A09 绝不作为按钮直达）、
 * 字段校验（含 CT-13 凭据禁夹带）、412 双栏对照、428 刷新重取、真实错误码文案映射。
 */
import type { MeInfo } from '@/types/api'
import type { Row } from '@/lib/b2Types'
import { ApiClientError } from '@/lib/http'
import { buildConflictRows, type ConflictDiffRow } from './b2Logic'
import { isMaskedValue } from '@/lib/mask'
import {
  CHARGE_STATUS_LABELS,
  INCIDENT_STATUS_LABELS,
  SCOPE_RESULT_LABELS,
  SLA_DEFAULTS,
  TICKET_PRIORITY_LABELS,
  TICKET_STATUS_LABELS,
} from './ticketCatalog'
import { decideTicketAction, canApi } from './ticketPermissions'
import type { TicketActionRouteCode } from './apiTicket'

export function isMaskedText(value: unknown): boolean {
  return isMaskedValue(value)
}

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i
const AMOUNT_RE = /^\d+(\.\d{1,2})?$/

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

/** 与后端 crate::ticket::contains_credential 完全一致的子串口径（不误伤“密码框样式”等正常报障）。 */
export function containsCredential(text: string): boolean {
  const lower = String(text || '').toLowerCase()
  return CREDENTIAL_PATTERNS.some((p) => lower.includes(p))
}

export function isUuid(value: unknown): value is string {
  return typeof value === 'string' && UUID_RE.test(value.trim())
}

export function charCount(value: string): number {
  return Array.from(String(value || '')).length
}

export function ticketStatusLabel(status: string): string {
  return TICKET_STATUS_LABELS[status] || status || '—'
}

export function ticketPriorityLabel(priority: string): string {
  return TICKET_PRIORITY_LABELS[priority] || priority || '—'
}

export function scopeResultLabel(result: string): string {
  return SCOPE_RESULT_LABELS[result] || result || '—'
}

export function chargeStatusLabel(status: string): string {
  return CHARGE_STATUS_LABELS[status] || status || '—'
}

export function incidentStatusLabel(status: string): string {
  return INCIDENT_STATUS_LABELS[status] || status || '—'
}

/** 北京时间展示（固定 UTC+8，不随浏览器本地时区漂移）。 */
export function formatBeijing(value: unknown): string {
  if (value === null || value === undefined || value === '') return '—'
  const d = value instanceof Date ? value : new Date(String(value))
  if (Number.isNaN(d.getTime())) return String(value)
  const shifted = new Date(d.getTime() + 8 * 3600_000)
  const iso = shifted.toISOString()
  return `${iso.slice(0, 10)} ${iso.slice(11, 19)}（北京）`
}

/** Date / 本地输入值 → 北京时间墙钟转 ISO（+08:00）。 */
export function toBeijingIso(value: Date | string | number | null | undefined): string {
  if (value === null || value === undefined || value === '') return ''
  if (typeof value === 'string') {
    const s = value.trim()
    if (!s) return ''
    // datetime-local（无偏移）按北京时间解释
    if (/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(:\d{2})?$/.test(s)) {
      const withSec = s.length === 16 ? `${s}:00` : s
      const d = new Date(`${withSec}+08:00`)
      return Number.isNaN(d.getTime()) ? '' : d.toISOString()
    }
    const d = new Date(s)
    return Number.isNaN(d.getTime()) ? '' : d.toISOString()
  }
  const d = value instanceof Date ? value : new Date(value)
  if (Number.isNaN(d.getTime())) return ''
  const shifted = new Date(d.getTime() + 8 * 3600_000)
  return `${shifted.toISOString().slice(0, 19)}+08:00`
}

export function nowBeijingLocalInput(now: Date = new Date()): string {
  const shifted = new Date(now.getTime() + 8 * 3600_000)
  return shifted.toISOString().slice(0, 16)
}

export interface ValidationResult<T = Row> {
  ok: boolean
  errors: string[]
  body: T
}

function finish<T>(errors: string[], body: T): ValidationResult<T> {
  return { ok: errors.length === 0, errors, body }
}

export function validateReason(raw: unknown, label = '办理原因'): string | null {
  const text = String(raw ?? '').trim()
  if (!text) return `${label}必填`
  if (charCount(text) > 500) return `${label}不能超过 500 字`
  if (containsCredential(text)) return `${label}不得包含密码、密钥或令牌等凭据`
  return null
}

export function parseUuidList(text: unknown): { ok: boolean; ids: string[]; error: string } {
  const s = String(text ?? '').trim()
  if (!s) return { ok: true, ids: [], error: '' }
  const parts = s.split(/[\s,，;；]+/).map((x) => x.trim()).filter(Boolean)
  const ids: string[] = []
  for (const p of parts) {
    if (!isUuid(p)) return { ok: false, ids: [], error: `附件/文件 ID「${p}」不是有效 UUID` }
    if (!ids.includes(p)) ids.push(p)
  }
  return { ok: true, ids, error: '' }
}

export function validateStaffTicketInput(raw: Record<string, unknown>): ValidationResult {
  const errors: string[] = []
  const customerId = String(raw.customer_id ?? '').trim()
  const contactId = String(raw.contact_id ?? '').trim()
  const categoryId = String(raw.category_id ?? '').trim()
  const channel = String(raw.channel ?? '').trim()
  const sourceRef = String(raw.source_ref ?? '').trim()
  const title = String(raw.title ?? '').trim()
  const details = String(raw.details ?? '').trim()
  const urgency = String(raw.urgency ?? '').trim()
  const assetId = String(raw.asset_id ?? '').trim()
  if (!isUuid(customerId)) errors.push('客户 ID 须为有效 UUID')
  if (!isUuid(contactId)) errors.push('联系人 ID 须为有效 UUID')
  if (!isUuid(categoryId)) errors.push('分类 ID 须为有效 UUID')
  if (!channel || charCount(channel) > 24) errors.push('来源渠道必填且不超过 24 字')
  if (!sourceRef) errors.push('渠道来源标识（source_ref）必填；AI 咨询须填写已确认会员身份的会话 ID')
  if (!title || charCount(title) > 200) errors.push('标题必填且不超过 200 字')
  if (!details || charCount(details) > 8000) errors.push('问题说明必填且不超过 8000 字')
  if (containsCredential(details) || containsCredential(title)) errors.push('描述不得包含账号密码、密钥或令牌等凭据（CT-13）')
  if (!urgency || charCount(urgency) > 16) errors.push('紧急度必填且不超过 16 字')
  if (assetId && !isUuid(assetId)) errors.push('资产 ID（可选）须为有效 UUID')
  const body: Row = { customer_id: customerId, contact_id: contactId, channel, source_ref: sourceRef, category_id: categoryId, title, details, urgency }
  if (assetId) body.asset_id = assetId
  return finish(errors, body)
}

export function validateScopeInput(raw: Record<string, unknown>): ValidationResult {
  const errors: string[] = []
  const reasonErr = validateReason(raw.reason, '核权依据')
  if (reasonErr) errors.push(reasonErr)
  const body: Row = { reason: String(raw.reason ?? '').trim() }
  for (const k of ['contract_id', 'right_id', 'asset_id', 'env_id'] as const) {
    const v = String(raw[k] ?? '').trim()
    if (v) {
      if (!isUuid(v)) errors.push(`${k} 须为有效 UUID`)
      else body[k] = v
    }
  }
  return finish(errors, body)
}

export function isPriorityDowngrade(current: string, next: string): boolean {
  const a = Number(String(current || '').replace(/^P/i, ''))
  const b = Number(String(next || '').replace(/^P/i, ''))
  return Number.isFinite(a) && Number.isFinite(b) && b > a
}

export function validatePriorityInput(raw: Record<string, unknown>, currentPriority: string): ValidationResult {
  const errors: string[] = []
  const priority = String(raw.priority ?? '').trim()
  if (!['P1', 'P2', 'P3', 'P4'].includes(priority)) errors.push('核定优先级仅支持 P1～P4')
  const reasonErr = validateReason(raw.reason, '调整理由')
  if (reasonErr) errors.push(reasonErr)
  const approvalId = String(raw.approval_id ?? '').trim()
  if (isPriorityDowngrade(currentPriority, priority) && !approvalId) {
    errors.push(`优先级由 ${currentPriority} 降级为 ${priority} 须主管审批单号（approval_id）`)
  }
  if (approvalId && !isUuid(approvalId)) errors.push('审批单号 approval_id 须为有效 UUID')
  const body: Row = { priority, reason: String(raw.reason ?? '').trim() }
  if (approvalId) body.approval_id = approvalId
  return finish(errors, body)
}

export function validateAssignInput(raw: Record<string, unknown>): ValidationResult {
  const errors: string[] = []
  const groupId = String(raw.group_id ?? '').trim()
  const employeeId = String(raw.employee_id ?? '').trim()
  const role = String(raw.role ?? '').trim()
  const reasonErr = validateReason(raw.reason, '派单/转派理由')
  if (!isUuid(groupId)) errors.push('服务组须为有效 UUID')
  if (!isUuid(employeeId)) errors.push('候选员工须为有效 UUID')
  if (!['primary', 'assistant'].includes(role)) errors.push('分派角色仅支持主办（primary）或协办（assistant）')
  if (reasonErr) errors.push(reasonErr)
  return finish(errors, { group_id: groupId, employee_id: employeeId, role, reason: String(raw.reason ?? '').trim() })
}

export function validateStaffMessageInput(raw: Record<string, unknown>): ValidationResult {
  const errors: string[] = []
  const visibility = String(raw.visibility ?? '').trim()
  const body = String(raw.body ?? '').trim()
  if (!['public', 'internal'].includes(visibility)) errors.push('可见性仅允许对客公开（public）或内部备注（internal）')
  if (!body || charCount(body) > 8000) errors.push('回复内容必填且不超过 8000 字')
  if (containsCredential(body)) errors.push('回复内容不得包含密码、密钥或令牌等凭据')
  const files = parseUuidList(raw.file_ids_text ?? raw.file_ids ?? '')
  if (!files.ok) errors.push(files.error)
  const out: Row = { visibility, body }
  if (files.ids.length) out.file_ids = files.ids
  return finish(errors, out)
}

export function validateWorklogInput(raw: Record<string, unknown>): ValidationResult {
  const errors: string[] = []
  const startsAt = toBeijingIso(raw.starts_at as string | Date | null | undefined)
  const endsAt = toBeijingIso(raw.ends_at as string | Date | null | undefined)
  const content = String(raw.content ?? '').trim()
  if (!startsAt) errors.push('开始时间无效')
  if (!endsAt) errors.push('结束时间无效')
  if (startsAt && endsAt && new Date(endsAt).getTime() <= new Date(startsAt).getTime()) {
    errors.push('结束时间必须晚于开始时间（等待时间不计工时，请分段登记实际处理时间）')
  }
  if (!content || charCount(content) > 2000) errors.push('工时处理内容必填且不超过 2000 字')
  if (containsCredential(content)) errors.push('工时内容不得包含凭据')
  return finish(errors, { starts_at: startsAt, ends_at: endsAt, content })
}

export function validateSolutionInput(raw: Record<string, unknown>): ValidationResult {
  const errors: string[] = []
  const cause = String(raw.cause ?? '').trim()
  const solution = String(raw.solution ?? '').trim()
  const verification = String(raw.verification ?? '').trim()
  if (!cause || charCount(cause) > 2000) errors.push('根因必填且不超过 2000 字')
  if (!solution || charCount(solution) > 8000) errors.push('最终解决方案必填且不超过 8000 字（临时绕行不能替代最终方案）')
  if (!verification || charCount(verification) > 2000) errors.push('验证说明必填且不超过 2000 字')
  const body: Row = { cause, solution, verification }
  for (const k of ['proof_id', 'release_id'] as const) {
    const v = String(raw[k] ?? '').trim()
    if (v) {
      if (!isUuid(v)) errors.push(`${k === 'proof_id' ? '验证凭据文件' : '修复版本'} ID 须为有效 UUID`)
      else body[k] = v
    }
  }
  return finish(errors, body)
}

export function isValidMoney(raw: unknown): boolean {
  const s = String(raw ?? '').trim()
  return AMOUNT_RE.test(s) && Number(s) > 0
}

export function validateChargeCreateInput(raw: Record<string, unknown>): ValidationResult {
  const errors: string[] = []
  const scope = String(raw.scope ?? '').trim()
  if (!scope || charCount(scope) > 200) errors.push('收费范围说明必填且不超过 200 字')
  if (!isValidMoney(raw.amount)) errors.push('报价金额须为大于 0 的十进制数，且最多两位小数')
  const body: Row = { scope, amount: String(raw.amount ?? '').trim() }
  for (const k of ['line_id', 'opportunity_id'] as const) {
    const v = String(raw[k] ?? '').trim()
    if (v) {
      if (!isUuid(v)) errors.push(`${k} 须为有效 UUID`)
      else body[k] = v
    }
  }
  return finish(errors, body)
}

export function validateActionReasonInput(reason: unknown): ValidationResult {
  const err = validateReason(reason, '办理原因')
  return err ? finish([err], { reason: String(reason ?? '').trim() }) : finish([], { reason: String(reason ?? '').trim() })
}

export function validateGroupCreateInput(raw: Record<string, unknown>): ValidationResult {
  const errors: string[] = []
  const code = String(raw.code ?? '').trim()
  const name = String(raw.name ?? '').trim()
  if (!code || charCount(code) > 64) errors.push('服务组编码必填且不超过 64 字')
  if (!name || charCount(name) > 100) errors.push('服务组名称必填且不超过 100 字')
  for (const k of ['dept_id', 'lead_id', 'calendar_id'] as const) {
    if (!isUuid(String(raw[k] ?? '').trim())) errors.push(`${k} 须为有效 UUID`)
  }
  return finish(errors, {
    code,
    name,
    dept_id: String(raw.dept_id ?? '').trim(),
    lead_id: String(raw.lead_id ?? '').trim(),
    calendar_id: String(raw.calendar_id ?? '').trim(),
  })
}

export function validateGroupPatchInput(raw: Record<string, unknown>): ValidationResult {
  const errors: string[] = []
  const body: Row = {}
  if (raw.name !== undefined) {
    const name = String(raw.name).trim()
    if (!name || charCount(name) > 100) errors.push('服务组名称须为 1～100 字')
    else body.name = name
  }
  if (raw.lead_id !== undefined) {
    const lead = String(raw.lead_id).trim()
    if (!isUuid(lead)) errors.push('组长 lead_id 须为有效 UUID')
    else body.lead_id = lead
  }
  if (Object.keys(body).length === 0) errors.push('无变更字段（请填写名称或组长）')
  return finish(errors, body)
}

export function validateShiftCreateInput(raw: Record<string, unknown>): ValidationResult {
  const errors: string[] = []
  const groupId = String(raw.group_id ?? '').trim()
  const employeeId = String(raw.employee_id ?? '').trim()
  if (!isUuid(groupId)) errors.push('服务组 group_id 须为有效 UUID')
  if (!isUuid(employeeId)) errors.push('值班员工 employee_id 须为有效 UUID')
  const startsAt = toBeijingIso(raw.starts_at as string | Date | null | undefined)
  const endsAt = toBeijingIso(raw.ends_at as string | Date | null | undefined)
  if (!startsAt) errors.push('班次开始时间无效')
  if (!endsAt) errors.push('班次结束时间无效')
  if (startsAt && endsAt && new Date(endsAt).getTime() <= new Date(startsAt).getTime()) {
    errors.push('班次异常：结束时间必须晚于开始时间，禁止保存')
  }
  const capRaw = raw.capacity
  const cap = typeof capRaw === 'number' ? capRaw : Number(String(capRaw ?? '').trim())
  if (!Number.isInteger(cap) || cap <= 0) errors.push('班次容量须为正整数')
  const skillsRaw = Array.isArray(raw.skills)
    ? raw.skills.map((s) => String(s).trim()).filter(Boolean)
    : String(raw.skills ?? '').split(/[\s,，、]+/).map((s) => s.trim()).filter(Boolean)
  return finish(errors, {
    group_id: groupId,
    employee_id: employeeId,
    starts_at: startsAt,
    ends_at: endsAt,
    skills: { skills: skillsRaw, product_ids: [] },
    capacity: Number.isInteger(cap) ? cap : 0,
    backup: Boolean(raw.backup),
  })
}

export function validateCategoryCreateInput(raw: Record<string, unknown>): ValidationResult {
  const errors: string[] = []
  const code = String(raw.code ?? '').trim()
  const name = String(raw.name ?? '').trim()
  if (!code || charCount(code) > 64) errors.push('分类编码必填且不超过 64 字')
  if (!name || charCount(name) > 100) errors.push('分类名称必填且不超过 100 字')
  const groupId = String(raw.group_id ?? '').trim()
  if (groupId && !isUuid(groupId)) errors.push('默认服务组 group_id 须为有效 UUID')
  const splitNames = (v: unknown): string[] =>
    Array.isArray(v)
      ? v.map((x) => String(x).trim()).filter(Boolean)
      : String(v ?? '').split(/[\n,，]+/).map((x) => x.trim()).filter(Boolean)
  const fields = Array.from(new Set(splitNames(raw.fields)))
  const required = Array.from(new Set(splitNames(raw.required)))
  if (!fields.length) errors.push('模板字段 fields 至少配置一项（客户填写项预览不能为空）')
  for (const r of required) {
    if (!fields.includes(r)) errors.push(`必填项「${r}」不在模板字段列表中`)
  }
  const body: Row = {
    code,
    name,
    template: { fields, required },
    complaint: Boolean(raw.complaint),
  }
  if (groupId) body.group_id = groupId
  return finish(errors, body)
}

export function validateIncidentCreateInput(raw: Record<string, unknown>): ValidationResult {
  const errors: string[] = []
  const code = String(raw.code ?? '').trim()
  const title = String(raw.title ?? '').trim()
  const leadId = String(raw.lead_id ?? '').trim()
  const startedAt = toBeijingIso(raw.started_at as string | Date | null | undefined)
  if (!code || charCount(code) > 64) errors.push('事件编码必填且不超过 64 字')
  if (!title || charCount(title) > 200) errors.push('事件标题必填且不超过 200 字')
  if (!isUuid(leadId)) errors.push('事件负责人 lead_id 须为有效 UUID')
  if (!startedAt) errors.push('发生时间无效')
  return finish(errors, { code, title, lead_id: leadId, started_at: startedAt })
}

export function validateCallbackInput(raw: Record<string, unknown>): ValidationResult {
  const errors: string[] = []
  const callbackAt = toBeijingIso(raw.callback_at as string | Date | null | undefined)
  const result = String(raw.callback_result ?? '').trim()
  if (!callbackAt) errors.push('回访时间无效')
  if (!result || charCount(result) > 500) errors.push('回访结论必填且不超过 500 字')
  if (containsCredential(result)) errors.push('回访结论不得包含凭据')
  return finish(errors, { callback_at: callbackAt, callback_result: result })
}

export interface TicketActionButtonSpec {
  routeCode: TicketActionRouteCode
  actualCode: string
  label: string
  ruleId: string
  apiId: string
  disabled: boolean
  reason: string
}

export function cancelActionInfo(status: string): { actualCode: string; label: string } | null {
  switch (status) {
    case 'new':
      return { actualCode: 'sm0505-1-a11', label: '取消（A11：待受理取消）' }
    case 'queued':
      return { actualCode: 'sm0505-1-a12', label: '取消（A11 路由→A12：待接单取消）' }
    case 'working':
      return { actualCode: 'sm0505-1-a13', label: '取消（A11 路由→A13：处理中取消）' }
    case 'input':
      return { actualCode: 'sm0505-1-a14', label: '取消（A11 路由→A14：待补充取消）' }
    case 'verify':
      return { actualCode: 'sm0505-1-a15', label: '取消（A11 路由→A15：待确认取消）' }
    default:
      return null
  }
}

/**
 * 计算当前状态 + me.permissions 下可展示的工单动作路由按钮。
 * 硬性约束：只可能返回 sm0505-1-a01 / a02 / a03 / a10 / a11；
 * A04～A09 由客户补充、提交方案、客户反馈/重开等非动作路由业务接口推进，绝不生成按钮；
 * 缺少精确 API-05 权限点或被服务端 403 锁定的按钮直接裁剪不渲染。
 */
export function availableTicketActions(
  me: MeInfo | null,
  ticket: { status: string; owner_id?: unknown } | null | undefined,
  deniedRules?: ReadonlySet<string>,
): TicketActionButtonSpec[] {
  if (!ticket || !me || me.realm !== 'staff') return []
  const status = ticket.status
  const out: TicketActionButtonSpec[] = []
  const pushIfAllowed = (
    routeCode: TicketActionRouteCode,
    actualCode: string,
    label: string,
    ruleId: string,
    extraDisabled = false,
    extraReason = '',
  ): void => {
    const d = decideTicketAction(me, ruleId, deniedRules)
    if (!d.allowed) return
    out.push({ routeCode, actualCode, label, ruleId, apiId: d.apiId, disabled: extraDisabled, reason: extraDisabled ? extraReason : '' })
  }
  if (status === 'new') {
    pushIfAllowed('sm0505-1-a01', 'sm0505-1-a01', '受理（A01）', 'ticket.accept')
  } else if (status === 'queued') {
    const owner = typeof ticket.owner_id === 'string' ? ticket.owner_id : ''
    const notMine = Boolean(me.employee_id && owner && owner !== me.employee_id)
    pushIfAllowed(
      'sm0505-1-a02',
      'sm0505-1-a02',
      '接单（A02）',
      'ticket.take',
      notMine,
      '当前工单主办人不是本人，须由主办人接单',
    )
  } else if (status === 'working') {
    pushIfAllowed('sm0505-1-a03', 'sm0505-1-a03', '索取信息（A03）', 'ticket.askInfo')
  } else if (status === 'closed') {
    pushIfAllowed('sm0505-1-a10', 'sm0505-1-a10', '重派回队列（A10）', 'ticket.reassignClosed')
  }
  const cancel = cancelActionInfo(status)
  if (cancel) {
    pushIfAllowed('sm0505-1-a11', cancel.actualCode, cancel.label, 'ticket.cancel')
  }
  return out
}

/** 收费动作按状态与权限裁剪（UI 仅映射 038 送审 / 039 核清 / 040 拒绝）。 */
export interface ChargeActionSpec {
  code: 'sm0517-1-a01' | 'sm0517-1-a04' | 'sm0517-1-a05'
  ruleId: string
  label: string
}

export function availableChargeActions(me: MeInfo | null, status: string, deniedRules?: ReadonlySet<string>): ChargeActionSpec[] {
  const out: ChargeActionSpec[] = []
  const candidates: ChargeActionSpec[] = []
  if (status === 'draft') candidates.push({ code: 'sm0517-1-a01', ruleId: 'ticket.chargeSubmit', label: '送审（draft→pending/offered）' })
  if (status === 'pending' || status === 'offered') {
    candidates.push({ code: 'sm0517-1-a05', ruleId: 'ticket.chargeReject', label: '拒绝' })
  }
  if (status === 'accepted') candidates.push({ code: 'sm0517-1-a04', ruleId: 'ticket.chargeClear', label: '核清' })
  for (const c of candidates) {
    if (decideTicketAction(me, c.ruleId, deniedRules).allowed) out.push(c)
  }
  return out
}

export function availableAssignmentActions(me: MeInfo | null, status: string, deniedRules?: ReadonlySet<string>): Array<{ code: 'sm0508-1-a01' | 'sm0508-1-a02' | 'sm0508-1-a03'; ruleId: string; label: string }> {
  const candidates: Array<{ code: 'sm0508-1-a01' | 'sm0508-1-a02' | 'sm0508-1-a03'; ruleId: string; label: string }> = []
  if (status === 'pending') {
    candidates.push(
      { code: 'sm0508-1-a01', ruleId: 'ticket.assignAccept', label: '接收' },
      { code: 'sm0508-1-a02', ruleId: 'ticket.assignDecline', label: '退回' },
      { code: 'sm0508-1-a03', ruleId: 'ticket.assignEnd', label: '终止' },
    )
  } else if (status === 'accepted') {
    candidates.push({ code: 'sm0508-1-a03', ruleId: 'ticket.assignEnd', label: '终止' })
  }
  return candidates.filter((c) => decideTicketAction(me, c.ruleId, deniedRules).allowed)
}

/** 自动关闭资格判定（与后端 eligible_auto_close 一致，用于界面如实说明而非本地直接关闭）。 */
export interface AutoCloseFacts {
  priority?: string
  complaint?: boolean
  scopeResult?: string | null
  openCharge?: boolean
  manualConfirm?: boolean | null
  autoClose?: boolean | null
  hasOpenSolution?: boolean
}

export function autoCloseAssessment(f: AutoCloseFacts): { eligible: boolean; reasons: string[]; policyText: string } {
  const reasons: string[] = []
  if (f.hasOpenSolution === false) reasons.push('尚未提交解决方案')
  if (f.priority === 'P1') reasons.push('P1 紧急工单不自动关闭')
  if (f.complaint) reasons.push('投诉工单不自动关闭')
  if (f.scopeResult === 'disputed') reasons.push('权益/费用争议未核清，不自动关闭')
  if (f.openCharge) reasons.push('存在未完成收费核对（pending/offered/accepted），不自动关闭')
  if (f.manualConfirm === true) reasons.push('合同约定 manual_confirm=true（须客户人工确认），不自动关闭')
  if (f.autoClose === false) reasons.push('合同约定 auto_close=false，不自动关闭')
  const policyText = reasons.length
    ? `不自动关闭：${reasons.join('；')}`
    : `满足自动关闭条件：提交解决方案后累计 ${SLA_DEFAULTS.autoCloseWorkdays} 个工作日未反馈自动关闭，关闭前 ${SLA_DEFAULTS.remindBeforeWorkdays} 个工作日提醒（工作日 09:00–18:00 计时，合同日历优先）。`
  return { eligible: reasons.length === 0, reasons, policyText }
}

export interface SlaRuleLike {
  priority?: unknown
  reply_minutes?: unknown
  resolve_minutes?: unknown
}

export function targetMinutesFor(priority: string, kind: 'reply' | 'resolve', rules: SlaRuleLike[] = []): number {
  const match = rules.find((r) => String(r.priority || '') === priority)
  const raw = match ? Number(match[kind === 'reply' ? 'reply_minutes' : 'resolve_minutes']) : NaN
  if (Number.isFinite(raw) && raw > 0) return raw
  const def = SLA_DEFAULTS.byPriority[priority] || SLA_DEFAULTS.byPriority.P3
  return kind === 'reply' ? def.replyMinutes : def.resolveMinutes
}

/** 统一时间账户（与后端 sla.rs::is_accruing 一致）：仅 running 累计服务耗时，paused / verifying / stopped 一律停表。 */
export function isClockAccruing(status: string): boolean {
  return status === 'running'
}

export interface ClockViewModel {
  id: string
  ticketId: string
  kind: 'reply' | 'resolve' | string
  kindLabel: string
  status: string
  statusLabel: string
  priority: string
  targetMinutes: number
  spentMinutesText: string
  dueAtBeijing: string
  warnAtBeijing: string
  percent: number
  activeTiming: boolean
  dueFrozen: boolean
  remainingText: string
  stage: 'breach' | 'warn' | 'running' | 'paused' | 'verifying' | 'stopped'
  stageLabel: string
  breachText: string
  pauseRuleText: string
}

export function clockViewModel(clock: Row, priority: string, nowMs: number, rules: SlaRuleLike[] = []): ClockViewModel {
  const kind = clock.clock_type === 'reply' ? 'reply' : 'resolve'
  const status = String(clock.status || 'running')
  const targetMinutes = targetMinutesFor(priority, kind, rules)
  const targetSeconds = targetMinutes * 60
  // DB spent_seconds 在状态切换时结算落库；停表状态（paused/verifying/stopped）已冻结，绝不叠加墙钟差
  const spentSeconds = Math.max(0, Number(clock.spent_seconds || 0) || 0)
  const dueMs = clock.due_at ? new Date(String(clock.due_at)).getTime() : NaN
  const warnMs = clock.warn_at ? new Date(String(clock.warn_at)).getTime() : NaN
  const breachAt = clock.breach_at ? String(clock.breach_at) : ''
  const activeTiming = isClockAccruing(status)
  const dueFrozen = !activeTiming
  // 仅 running 做实时 due_at/warn_at 倒计时与超时/预警判定；停表钟不判新超时、不误报升级（历史 breach_at 如实保留）
  const isBreach = Boolean(breachAt) || (activeTiming && Number.isFinite(dueMs) && nowMs > dueMs)
  const isWarn = !isBreach && activeTiming && ((Number.isFinite(warnMs) && nowMs >= warnMs) || (spentSeconds >= targetSeconds * SLA_DEFAULTS.warnRate))
  const percent = Math.max(0, Math.min(100, Math.round((spentSeconds / Math.max(1, targetSeconds)) * 100)))
  let stage: ClockViewModel['stage'] = 'stopped'
  let stageLabel = '已停止'
  if (status === 'paused') {
    stage = 'paused'
    stageLabel = kind === 'reply' ? '暂停异常（首响不可暂停）' : '等资料暂停中'
  } else if (status === 'verifying') {
    stage = 'verifying'
    stageLabel = '解决钟暂止（待客户确认）'
  } else if (isBreach) {
    stage = 'breach'
    stageLabel = '已超时·升级主管'
  } else if (isWarn) {
    stage = 'warn'
    stageLabel = '80% 预警'
  } else if (status === 'running') {
    stage = 'running'
    stageLabel = '正常计时'
  }
  const fmtDuration = (sec: number): string => {
    const s = Math.max(0, Math.round(sec))
    const h = Math.floor(s / 3600)
    const m = Math.round((s % 3600) / 60)
    return h ? `${h} 小时 ${m} 分` : `${m} 分钟`
  }
  const remainingSeconds = Math.max(0, targetSeconds - spentSeconds)
  const remainingText =
    status === 'paused'
      ? `停表冻结：剩余 ${fmtDuration(remainingSeconds)}，恢复后按剩余时限顺延`
      : status === 'verifying'
        ? `停表冻结：剩余 ${fmtDuration(remainingSeconds)}，待客户确认不计时`
        : status === 'stopped'
          ? `已停止：剩余 ${fmtDuration(remainingSeconds)}，不再累计`
          : `计时中：按已结算已耗剩余约 ${fmtDuration(remainingSeconds)}`
  return {
    id: String(clock.id || ''),
    ticketId: String(clock.ticket_id || ''),
    kind,
    kindLabel: kind === 'reply' ? '首次响应' : '解决时限',
    status,
    statusLabel: status === 'paused' ? '已暂停' : status === 'running' ? '计时中' : status === 'verifying' ? '暂止待确认' : '已停止',
    priority,
    targetMinutes,
    spentMinutesText: fmtDuration(spentSeconds),
    dueAtBeijing: formatBeijing(clock.due_at),
    warnAtBeijing: formatBeijing(clock.warn_at),
    percent,
    activeTiming,
    dueFrozen,
    remainingText,
    stage,
    stageLabel,
    breachText: breachAt ? `已于 ${formatBeijing(breachAt)} 超时并升级主管，须登记处置计划` : isBreach && activeTiming ? '已超过服务时限，升级主管并要求登记处置计划' : '',
    pauseRuleText: kind === 'reply' ? '首响计时不可暂停（自动回执、机器人欢迎语、内部派单与仅点接单均不计有效首响）' : '仅合同约定允许暂停的等资料区段暂停解决钟；退回与重开续计、平台受限仍计时',
  }
}

export interface TicketConflictInfo {
  title: string
  kind: 'conflict-412' | 'refresh-428'
  localVersion: number | null
  latestVersion: number | null
  rows: ConflictDiffRow[]
  hasMasked: boolean
  note: string
}

/** 生成 412 双栏对照：只比较服务端详情里真实存在的字段，掩码字段绝不作为本地覆盖值。 */
export function buildTicketConflict(
  title: string,
  local: Row,
  latest: Row,
  labels: Record<string, string> = {},
  kind: 'conflict-412' | 'refresh-428' = 'conflict-412',
): TicketConflictInfo {
  const clean: Row = {}
  for (const [k, v] of Object.entries(local)) {
    if (v !== undefined && (k === 'row_version' || k in latest)) clean[k] = v
  }
  const localVersion = Number(local.row_version)
  clean.row_version = Number.isInteger(localVersion) && localVersion > 0 ? localVersion : Number(latest.row_version) || 0
  const rows = buildConflictRows(clean, latest, { row_version: '版本号 row_version', ...labels })
  const hasMasked = rows.some((r) => isMaskedText(r.mine) || isMaskedText(r.server))
  return {
    title,
    kind,
    localVersion: Number.isInteger(localVersion) && localVersion > 0 ? localVersion : null,
    latestVersion: typeof latest.row_version === 'number' ? latest.row_version : Number(latest.row_version) || null,
    rows,
    hasMasked,
    note:
      kind === 'conflict-412'
        ? '412 STALE_VERSION：对象已被他人修改。系统不自动覆盖；请核对双栏差异，确认后按最新版本重新提交（被掩码字段不回填掩码串）。'
        : '428 VERSION_REQUIRED：缺少有效版本号。已刷新重取服务端最新 row_version，请核对后重新提交。',
  }
}

export interface TicketErrorInfo {
  status: number
  code: string
  title: string
  detail: string
  kind?: 'insufficient-rights' | 'conflict-412' | 'refresh-428' | 'state-route' | 'forbidden'
}

/** 将真实 HTTP 状态与 05_xxx 错误码映射为用户可读说明（不伪造成功、不吞掉错误码）。 */
export function describeTicketError(err: unknown): TicketErrorInfo {
  if (err instanceof ApiClientError) {
    const st = err.status
    const code = err.code || ''
    const msg = err.message || ''
    if (st === 412 || code === 'STALE_VERSION') {
      return { status: st, code, title: '版本冲突（412）', detail: `${msg || '对象已被他人修改'}。请对照最新数据后重提。`, kind: 'conflict-412' }
    }
    if (st === 428 || code === 'VERSION_REQUIRED') {
      return { status: st, code: code || 'VERSION_REQUIRED', title: '版本号缺失或失效（428）', detail: `${msg || '缺少 If-Match 版本号'}。已触发刷新重取最新版本。`, kind: 'refresh-428' }
    }
    if (st === 409 && code === '05_006_RIGHT_SCOPE') {
      return {
        status: st,
        code,
        title: '服务权益余额不足（409 05_006_RIGHT_SCOPE）',
        detail: `${msg || '可用权益次数不足'}。本次未扣次、未生成 covered 覆盖记录，系统不伪造核权成功；可改用人工核实、处理争议或发起额外服务收费。`,
        kind: 'insufficient-rights',
      }
    }
    if (st === 422 && code === '05_030_STATE') {
      return {
        status: st,
        code,
        title: '非按钮直达动作被状态机拒绝（422 05_030_STATE）',
        detail: `${msg || '当前状态不允许该动作'}。A04～A09 须由客户补充、提交方案或客户确认/重开推进，不走动作路由直达。`,
        kind: 'state-route',
      }
    }
    if (st === 403) {
      return { status: st, code, title: '无权执行该操作（403）', detail: `${msg || '服务端逐对象鉴权拒绝'}。对应入口已按 fail-closed 锁定，不再重复请求。`, kind: 'forbidden' }
    }
    if (st === 409 && code === '05_079_CALLBACK_DONE') {
      return { status: st, code, title: '该评价已完成回访（409）', detail: `${msg || '不可重复回访'}。已刷新回访状态，重复提交未写入第二次回访。` }
    }
    if (st === 409 && code === '05_016_RATED') {
      return { status: st, code, title: '该结案轮次已评价（409）', detail: `${msg || '每轮次仅允许一次评价'}。` }
    }
    if (code === '05_015_NEW_TICKET_REQUIRED') {
      return { status: st, code, title: '已超过 7 个自然日重开期', detail: `${msg || '关闭超过 7 个自然日不可原单重开'}。请另建关联工单。` }
    }
    if (code === '05_002_IDENTITY_UNVERIFIED') {
      return { status: st, code, title: '咨询身份未确认，不能直接转工单（409）', detail: `${msg || '匿名咨询不得直接开单'}。须由客户明确确认身份后再转工单。` }
    }
    if (code === 'KEY_CONFLICT') {
      return { status: st, code, title: '幂等键与原请求参数不一致（KEY_CONFLICT）', detail: msg || '请核实原单状态后重试；修改内容后会自动使用新的幂等键。' }
    }
    if (st === 0 || st >= 500) {
      return { status: st, code, title: '请求未确认成功（网络异常或服务不可用）', detail: `${msg || '连接异常'}。请先查询列表核实是否已写入；重试时同内容复用原幂等键，防止重复建单或重复回访。` }
    }
    return { status: st, code, title: `操作未成功（${st}${code ? ` ${code}` : ''}）`, detail: msg || '服务端拒绝本次操作，数据未写入。' }
  }
  if (err instanceof Error) {
    return { status: 0, code: 'CLIENT_GUARD', title: '操作已在前端安全拦截（未发送请求）', detail: err.message }
  }
  return { status: 0, code: 'UNKNOWN', title: '操作失败', detail: '发生未知错误，请稍后重试。' }
}

export { canApi }
