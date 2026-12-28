// 模块 12 纯逻辑规则库（UI-12-01～09, API-12-001..093, REQ-12）
// 约定：金额、额度、比例一律使用十进制字符串 + BigInt 最小单位运算，禁止 f32/f64 参与计算；
// 所有校验函数无副作用，nowIso 由调用方注入以便固定时钟测试。

import {
  AI_RECORD_DEFS,
  G14_RESOURCES,
  HARD_FORBIDDEN_TOKENS,
  MODEL_CAPABILITIES,
  PREVIEW_TARGET_SPECS,
  QUOTA_UNITS,
  REGISTERED_TOOL_METHODS,
  TOOL_MODES,
  AI_STATE_EDGES,
  type AiStateEdge,
} from './aiCatalog'

export const AI_UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

export function isUuid(value: unknown): value is string {
  return typeof value === 'string' && AI_UUID_RE.test(value.trim())
}

export function charLength(value: unknown): number {
  return Array.from(String(value ?? '')).length
}

export function isBlank(value: unknown): boolean {
  return String(value ?? '').trim().length === 0
}

export class AiLocalValidationError extends Error {
  readonly code = 'LOCAL_VALIDATION'
  readonly status = 0
  readonly field?: string
  readonly fieldErrors: Record<string, string>

  constructor(message: string, field?: string, fieldErrors?: Record<string, string>) {
    super(message)
    this.name = 'AiLocalValidationError'
    this.field = field
    this.fieldErrors = fieldErrors || (field ? { [field]: message } : {})
  }
}

export function requireVersion(value: unknown, field = 'row_version'): number {
  const n = typeof value === 'string' && value.trim() !== '' ? Number(value.trim()) : value
  if (typeof n !== 'number' || !Number.isSafeInteger(n) || n < 1) {
    throw new AiLocalValidationError('缺少有效的最新版本号（row_version），请先刷新最新数据后再操作。', field)
  }
  return n
}

export function requireUuid(value: unknown, label: string, field: string): string {
  if (!isUuid(value)) throw new AiLocalValidationError(`${label}须为有效 UUID`, field)
  return String(value).trim()
}

export function formatAiDateTime(value: unknown): string {
  if (value === null || value === undefined || value === '') return '—'
  if (!(value instanceof Date) && (typeof value !== 'string' || !/^\d{4}-\d{2}-\d{2}/.test(value.trim()))) return String(value)
  const raw = value instanceof Date ? value.toISOString() : String(value)
  const d = new Date(raw)
  if (Number.isNaN(d.getTime())) return raw
  const shifted = new Date(d.getTime() + 8 * 3600 * 1000)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${shifted.getUTCFullYear()}-${pad(shifted.getUTCMonth() + 1)}-${pad(shifted.getUTCDate())} ${pad(shifted.getUTCHours())}:${pad(shifted.getUTCMinutes())}:${pad(shifted.getUTCSeconds())} (UTC+8)`
}

export function shortId(value: unknown): string {
  const s = String(value ?? '').trim()
  if (!s) return '—'
  return s.length > 14 ? `${s.slice(0, 8)}…${s.slice(-4)}` : s
}

export function toRfc3339(value: string | null | undefined): string | null {
  if (!value || !String(value).trim()) return null
  const d = new Date(value)
  if (Number.isNaN(d.getTime())) return null
  return d.toISOString()
}

// ---------------------------------------------------------------------------
// 精确十进制与比例计算（BigInt 最小单位，无 f64 参与金额/配额/比例）
// ---------------------------------------------------------------------------

export interface DecimalValue {
  units: bigint
  scale: number
}

export function parseDecimal(value: unknown): DecimalValue | null {
  const s = String(value ?? '').trim()
  const m = /^(\+|-)?(\d+)(?:\.(\d+))?$/.exec(s)
  if (!m) return null
  const sign = m[1] === '-' ? -1n : 1n
  const whole = m[2] || '0'
  const frac = m[3] || ''
  if (whole.length + frac.length > 60) return null
  return { units: sign * BigInt(whole + frac), scale: frac.length }
}

function rescale(d: DecimalValue, scale: number): bigint {
  if (scale <= d.scale) return d.units / 10n ** BigInt(d.scale - scale)
  return d.units * 10n ** BigInt(scale - d.scale)
}

export function compareDecimal(a: unknown, b: unknown): number {
  const da = parseDecimal(a)
  const db = parseDecimal(b)
  if (!da || !db) throw new AiLocalValidationError('十进制数值格式非法')
  const scale = Math.max(da.scale, db.scale)
  const ua = rescale(da, scale)
  const ub = rescale(db, scale)
  return ua < ub ? -1 : ua > ub ? 1 : 0
}

export function isDecimalZero(value: unknown): boolean {
  const d = parseDecimal(value)
  return d ? d.units === 0n : false
}

export function subtractDecimal(a: unknown, b: unknown): string {
  const da = parseDecimal(a)
  const db = parseDecimal(b)
  if (!da || !db) return '—'
  const scale = Math.max(da.scale, db.scale)
  return formatScaledUnits(rescale(da, scale) - rescale(db, scale), scale)
}

export function formatScaledUnits(units: bigint, scale: number): string {
  const neg = units < 0n
  const abs = neg ? -units : units
  const raw = abs.toString().padStart(scale + 1, '0')
  const whole = scale > 0 ? raw.slice(0, -scale) : raw
  const frac = scale > 0 ? raw.slice(-scale).replace(/0+$/, '') : ''
  return `${neg ? '-' : ''}${whole}${frac ? `.${frac}` : ''}`
}

// 整数比例转百分比字符串（四舍五入保留最多 2 位小数，全程 BigInt）。
export function decimalToPercentString(ratio: unknown): string {
  const d = parseDecimal(ratio)
  if (!d) return '—'
  const scaledNum = d.units * 10000n
  const denom = 10n ** BigInt(d.scale)
  const half = denom / 2n
  const rounded = scaledNum >= 0n ? (scaledNum + half) / denom : -((-scaledNum + half) / denom)
  return `${formatScaledUnits(rounded, 2)}%`
}

export interface BudgetMetrics {
  capText: string
  usedText: string
  reservedText: string
  remainingText: string
  usedPct: string
  reservedPct: string
  warnPct: string
  level: 'normal' | 'warn' | 'exhausted'
  levelLabel: string
  progressPercent: number // 仅用于 Element Plus 进度条宽度样式，业务判断由 level 决定
}

export function computeBudgetMetrics(input: {
  cap?: unknown
  used?: unknown
  reserved?: unknown
  warnRatio?: unknown
  unit?: unknown
}): BudgetMetrics | null {
  const cap = parseDecimal(input.cap)
  const used = parseDecimal(input.used ?? '0') || { units: 0n, scale: 0 }
  const reserved = parseDecimal(input.reserved ?? '0') || { units: 0n, scale: 0 }
  if (!cap || cap.units <= 0n) return null
  const warn = parseDecimal(input.warnRatio ?? '0.8') || { units: 8n, scale: 1 }
  const scale = Math.max(cap.scale, used.scale, reserved.scale, 6)
  const capU = rescale(cap, scale)
  const usedU = rescale(used, scale)
  const resU = rescale(reserved, scale)
  const totalU = usedU + resU
  const remainingU = capU - totalU
  // 比较比例用整数除法避免浮点：used/cap >= warn
  // 使用精确交叉相乘比较 (used + reserved) / cap >= warn.units / 10^warn.scale，避免浮点边界误判
  const crossLeft = totalU * 10n ** BigInt(warn.scale)
  const crossRight = capU * warn.units
  const crossed = crossLeft >= crossRight
  const level: BudgetMetrics['level'] = remainingU <= 0n ? 'exhausted' : crossed ? 'warn' : 'normal'
  // 进度条宽度：整数基点（万分位）截断到 0..100 整数，仅作 CSS 视觉宽度，业务判定由 level 决定
  let widthPct = 0
  if (capU > 0n && totalU > 0n) {
    const rawBasisPoints = (totalU * 10000n) / capU
    const wholePercent = rawBasisPoints / 100n
    widthPct = wholePercent > 100n ? 100 : Number(wholePercent)
  }
  return {
    capText: formatScaledUnits(cap.units, cap.scale),
    usedText: formatScaledUnits(used.units, used.scale),
    reservedText: formatScaledUnits(reserved.units, reserved.scale),
    remainingText: formatScaledUnits(remainingU, scale),
    usedPct: percentOf(usedU, capU),
    reservedPct: percentOf(resU, capU),
    warnPct: decimalToPercentString(input.warnRatio ?? '0.8'),
    level,
    levelLabel: level === 'exhausted' ? '额度已用尽' : level === 'warn' ? '已达预警线' : '额度充足',
    progressPercent: widthPct,
  }
}
function percentOf(part: bigint, whole: bigint): string {
  if (whole <= 0n) return '0%'
  const basisPoints = (part * 10000n + whole / 2n) / whole
  return `${formatScaledUnits(basisPoints, 2)}%`
}

export function validateDecimalString(value: unknown, label: string, field: string, opts?: { positive?: boolean; maxDecimals?: number }): string {
  const raw = String(value ?? '').trim()
  const d = parseDecimal(raw)
  const maxDec = opts?.maxDecimals ?? 6
  if (!d || raw.startsWith('+')) {
    throw new AiLocalValidationError(`${label}须为非负十进制数字（最多 ${maxDec} 位小数）`, field)
  }
  if (d.scale > maxDec) throw new AiLocalValidationError(`${label}最多允许 ${maxDec} 位小数`, field)
  if (d.units < 0n) throw new AiLocalValidationError(`${label}不得为负数`, field)
  if (opts?.positive && d.units <= 0n) throw new AiLocalValidationError(`${label}须大于 0`, field)
  return raw
}

export function modelFeeView(actualFee: unknown, currency?: unknown, opts?: { stubMode?: boolean }): { text: string; note: string; isZero: boolean; isUnknown: boolean } {
  if (actualFee === null || actualFee === undefined || String(actualFee).trim() === '') {
    return { text: '—（费用待核实/未计量）', note: '调用未返回实计费用，不默认当作 0.00 元。', isZero: false, isUnknown: true }
  }
  const zero = isDecimalZero(actualFee)
  const cur = typeof currency === 'string' && currency.trim() ? ` ${currency.trim()}` : ''
  if (zero) {
    return {
      text: `0.00${cur}`,
      note: opts?.stubMode === false ? '本次调用实计费用为 0。' : '桩模式（本地/桩模型未产生真实模型计费，非商业承诺）。',
      isZero: true,
      isUnknown: false,
    }
  }
  return { text: `${String(actualFee).trim()}${cur}`, note: '', isZero: false, isUnknown: false }
}

// ---------------------------------------------------------------------------
// 硬禁与权限门禁
// ---------------------------------------------------------------------------

export function isHardForbiddenTool(input: { method?: unknown; permission?: unknown; code?: unknown }): boolean {
  const text = [input.method, input.permission, input.code].filter(Boolean).map((v) => String(v).toLowerCase()).join(' ')
  return HARD_FORBIDDEN_TOKENS.some((token) => text.includes(token.toLowerCase()))
}

export function toolBindCheck(tool: Record<string, unknown> | null | undefined): { allowed: boolean; reason: string } {
  if (!tool || !tool.id) return { allowed: false, reason: '未选择工具' }
  if (isHardForbiddenTool(tool)) return { allowed: false, reason: '硬禁动作（审批/权限/金额/退款/关单等）系统禁止绑定与执行' }
  if (tool.enabled !== true) return { allowed: false, reason: '工具未启用，需先在工具页启用（api.12.045）' }
  return { allowed: true, reason: '' }
}

export function modelLocalOnly(tool: Record<string, unknown> | null | undefined): boolean {
  return Boolean(tool && tool.local_only === true)
}

export function availableStateTransitions(resource: string, currentValue: unknown, can: (perm: string) => boolean): AiStateEdge[] {
  const edges = AI_STATE_EDGES[resource] || []
  const key = typeof currentValue === 'boolean' ? String(currentValue) : String(currentValue ?? '')
  return edges.filter((e) => e.from === key && can(e.perm))
}

export function buildRecordQuery(resource: string, raw: Record<string, unknown>): Record<string, string | number> {
  const def = AI_RECORD_DEFS[resource]
  const out: Record<string, string | number> = {}
  if (!def) return out
  for (const k of def.safeServerParams) {
    const v = raw[k]
    if (v !== undefined && v !== null && String(v).trim() !== '') {
      out[k] = String(v).trim()
    }
  }
  if (raw.cursor !== undefined && raw.cursor !== null && String(raw.cursor) !== '') out.cursor = String(raw.cursor)
  const limit = raw.limit === undefined ? 50 : Number(raw.limit)
  if (Number.isSafeInteger(limit) && limit >= 1 && limit <= 100) out.limit = limit
  else out.limit = 50
  return out
}

// ---------------------------------------------------------------------------
// 各表单字段校验（返回 {ok, errors, value} 或抛 AiLocalValidationError）
// ---------------------------------------------------------------------------

export type FieldErrors = Record<string, string>

export function firstError(errors: FieldErrors): string {
  const keys = Object.keys(errors)
  return keys.length ? errors[keys[0]!] : ''
}

export function validateModelCreate(form: Record<string, unknown>): { body: Record<string, unknown>; errors: FieldErrors } {
  const errors: FieldErrors = {}
  const connectionId = String(form.connection_id ?? '').trim()
  const code = String(form.code ?? '').trim()
  if (!isUuid(connectionId)) errors.connection_id = '请选择有效的模型连接（connection_id）'
  if (!code || charLength(code) > 96 || !/^[A-Za-z0-9._:-]+$/.test(code)) {
    errors.code = '模型编码必填，不超过 96 字符，仅允许字母、数字、点、下划线、冒号与短横线'
  }
  const rawCaps = Array.isArray(form.capabilities) ? form.capabilities.map(String) : []
  const validCaps = MODEL_CAPABILITIES.map((c) => c.value as string)
  if (!rawCaps.length || rawCaps.some((c) => !validCaps.includes(c))) {
    errors.capabilities = '请至少选择一种合法模型能力（chat / embedding / rerank）'
  }
  const timeoutRaw = form.timeout_ms
  const timeout = typeof timeoutRaw === 'number' ? timeoutRaw : Number(String(timeoutRaw ?? '').trim())
  if (!Number.isSafeInteger(timeout) || timeout <= 0 || timeout > 300000) {
    errors.timeout_ms = '超时时间须为 1–300000 毫秒整数'
  }
  const localOnly = form.local_only === true || form.local_only === 'true'
  let pricing: Record<string, unknown> | undefined
  const pin = String(form.price_input ?? '').trim()
  const pout = String(form.price_output ?? '').trim()
  const currency = String(form.price_currency ?? 'CNY').trim()
  if (pin || pout) {
    if (pin) {
      try { validateDecimalString(pin, '输入单价', 'price_input') } catch (e) { errors.price_input = (e as Error).message }
    }
    if (pout) {
      try { validateDecimalString(pout, '输出单价', 'price_output') } catch (e) { errors.price_output = (e as Error).message }
    }
    if (!/^[A-Z]{3}$/.test(currency)) errors.price_currency = '计费币种须为 3 位大写代码（如 CNY）'
    if (!errors.price_input && !errors.price_output && !errors.price_currency) {
      pricing = { currency, input: pin || '0', output: pout || '0' }
    }
  }
  const body: Record<string, unknown> = {
    connection_id: connectionId,
    code,
    capabilities: rawCaps,
    local_only: localOnly,
    timeout_ms: timeout,
  }
  if (pricing) body.pricing = pricing
  return { body, errors }
}

export function validateAgentCreate(form: Record<string, unknown>, defaultOwnerId?: string): { body: Record<string, unknown>; errors: FieldErrors } {
  const errors: FieldErrors = {}
  const code = String(form.code ?? '').trim()
  const name = String(form.name ?? '').trim()
  const summary = String(form.summary ?? '')
  const ownerId = String(form.owner_id ?? defaultOwnerId ?? '').trim()
  if (!code || charLength(code) > 48 || !/^[A-Za-z0-9_-]+$/.test(code)) {
    errors.code = '智能体编码必填，不超过 48 字符，仅允许字母、数字、下划线与连字符'
  }
  if (!name || charLength(name) > 120) errors.name = '智能体名称必填且不超过 120 字符'
  if (charLength(summary) > 500) errors.summary = '简介不超过 500 字符'
  if (!isUuid(ownerId)) errors.owner_id = '负责人须为有效员工 UUID'
  return { body: { code, name, owner_id: ownerId, summary }, errors }
}

export function validateAgentRename(name: unknown): string {
  const n = String(name ?? '').trim()
  if (!n) throw new AiLocalValidationError('智能体名称不能为空', 'name')
  if (charLength(n) > 100) throw new AiLocalValidationError('智能体名称不超过 100 字符', 'name')
  return n
}

export function validateVersionCreate(form: Record<string, unknown>, modelsById?: Record<string, Record<string, unknown>>): { body: Record<string, unknown>; errors: FieldErrors } {
  const errors: FieldErrors = {}
  const primaryId = String(form.primary_id ?? '').trim()
  const fallbackRaw = String(form.fallback_id ?? '').trim()
  if (!isUuid(primaryId)) errors.primary_id = '请选择主模型（primary_id）'
  if (fallbackRaw) {
    if (!isUuid(fallbackRaw)) errors.fallback_id = '备用模型标识无效'
    else if (fallbackRaw === primaryId) errors.fallback_id = '备用模型不得与主模型相同'
    else if (modelsById && modelsById[primaryId]?.local_only === true && modelsById[fallbackRaw]?.local_only === false) {
      errors.fallback_id = '主模型为本地模型时，备用模型不得为外部模型（本地数据不得外发）'
    }
  }
  const instructions = String(form.instructions ?? '').trim()
  if (!instructions || charLength(instructions) > 20000) errors.instructions = '系统指令必填且不超过 20000 字符（指令全文仅保存在服务端，不向会话方回显）'

  const knowledgeInput = Array.isArray(form.knowledge) ? form.knowledge : []
  const spaceIds: string[] = []
  for (const item of knowledgeInput) {
    const sid = typeof item === 'string' ? item.trim() : String((item as Record<string, unknown>)?.space_id ?? '').trim()
    if (!isUuid(sid)) errors.knowledge = '知识空间标识须为有效 UUID'
    else if (spaceIds.includes(sid)) errors.knowledge = '同一知识空间不可重复绑定'
    else spaceIds.push(sid)
  }

  const toolsInput = Array.isArray(form.tools) ? form.tools : []
  const toolIds: string[] = []
  for (const item of toolsInput) {
    const row = (typeof item === 'string' ? { tool_id: item } : item) as Record<string, unknown>
    const tid = String(row.tool_id ?? '').trim()
    if (!isUuid(tid)) errors.tools = '工具标识须为有效 UUID'
    else if (toolIds.includes(tid)) errors.tools = '同一工具不可重复绑定'
    else if (isHardForbiddenTool(row)) errors.tools = '硬禁工具禁止绑定到版本'
    else toolIds.push(tid)
  }

  const policyRaw = (form.policy && typeof form.policy === 'object' ? form.policy : {}) as Record<string, unknown>
  const requireCitation = policyRaw.require_citation !== false
  const fallback = String(policyRaw.fallback ?? 'refuse').trim()
  if (!fallback || charLength(fallback) > 24) errors.policy = '降级策略不能为空且不超过 24 字符'

  let toolLimit = 10
  if (form.tool_limit !== undefined && form.tool_limit !== null && String(form.tool_limit) !== '') {
    const n = typeof form.tool_limit === 'number' ? form.tool_limit : Number(String(form.tool_limit).trim())
    if (!Number.isSafeInteger(n) || n < 1 || n > 100) errors.tool_limit = '工具单次条数上限须为 1–100 整数'
    else toolLimit = n
  }
  const body: Record<string, unknown> = {
    primary_id: primaryId,
    fallback_id: fallbackRaw || null,
    instructions,
    knowledge: spaceIds.map((space_id) => ({ space_id })),
    tools: toolIds.map((tool_id) => ({ tool_id, scope: {}, limit: toolLimit })),
    policy: { require_citation: requireCitation, fallback },
  }
  return { body, errors }
}

export function validateEgressCreate(form: Record<string, unknown>, nowIso: string): { body: Record<string, unknown>; errors: FieldErrors } {
  const errors: FieldErrors = {}
  const connectionId = String(form.connection_id ?? '').trim()
  const purpose = String(form.purpose ?? '').trim()
  const dataClass = String(form.data_class ?? '').trim()
  const approvalId = String(form.approval_id ?? '').trim()
  const fields = Array.isArray(form.fields)
    ? form.fields.map((v) => String(v).trim()).filter(Boolean)
    : String(form.fields ?? '').split(',').map((v) => v.trim()).filter(Boolean)
  if (!isUuid(connectionId)) errors.connection_id = '请选择外发目标连接'
  if (!purpose || charLength(purpose) > 48) errors.purpose = '用途必填且不超过 48 字符'
  if (!dataClass || charLength(dataClass) > 32) errors.data_class = '数据类别必填且不超过 32 字符'
  if (!fields.length || fields.some((f) => charLength(f) > 64)) errors.fields = '字段清单至少 1 个字段，单个字段不超过 64 字符'
  if (!isUuid(approvalId)) errors.approval_id = '审批实例 ID（approval_id）须为已批准且未消费的外传审批实例 UUID'

  const startsAt = toRfc3339(String(form.starts_at ?? ''))
  const endsAt = toRfc3339(String(form.ends_at ?? ''))
  const nowMs = Date.parse(nowIso)
  if (!startsAt) errors.starts_at = '开始时间须为有效时间'
  if (!endsAt) errors.ends_at = '结束时间必填且须为有效时间'
  if (startsAt && endsAt) {
    if (Date.parse(endsAt) <= Date.parse(startsAt)) errors.ends_at = '结束时间须晚于开始时间'
    else if (Date.parse(endsAt) <= nowMs) errors.ends_at = '结束时间须晚于当前时间（过期时段不可授权）'
  }
  if (form.confirmScope !== true && form.confirmScope !== undefined) errors.confirmScope = '请勾选二次确认外发范围'
  if (form.confirmScope === false) errors.confirmScope = '请勾选二次确认外发范围'
  const body: Record<string, unknown> = {
    connection_id: connectionId,
    purpose,
    data_class: dataClass,
    fields,
    approval_id: approvalId,
    starts_at: startsAt,
    ends_at: endsAt,
  }
  return { body, errors }
}

export function validateChannelCreate(form: Record<string, unknown>, nowIso: string): { body: Record<string, unknown>; errors: FieldErrors } {
  const errors: FieldErrors = {}
  const channel = String(form.channel ?? '').trim()
  const siteId = String(form.site_id ?? '').trim()
  if (!['visitor', 'portal', 'staff'].includes(channel)) errors.channel = '渠道类型仅支持 visitor（官网访客）/ portal（客户中心）/ staff（员工）'
  if (channel !== 'staff') {
    if (!isUuid(siteId)) errors.site_id = '官网/客户入口必须指定有效站点 UUID'
  } else if (siteId && !isUuid(siteId)) {
    errors.site_id = '站点标识须为有效 UUID（员工渠道可留空）'
  }
  const retain = typeof form.retain_days === 'number' ? form.retain_days : Number(String(form.retain_days ?? '').trim())
  if (!Number.isSafeInteger(retain) || retain < 1 || retain > 3650) errors.retain_days = '会话保留天数须为 1–3650 整数'

  const startsAt = toRfc3339(String(form.starts_at ?? ''))
  const endsAt = toRfc3339(String(form.ends_at ?? ''))
  if (!startsAt) errors.starts_at = '投放开始时间必填且须为有效时间'
  if (!endsAt) errors.ends_at = '投放结束时间必填（入口必须有结束时间）'
  if (startsAt && endsAt) {
    if (Date.parse(endsAt) <= Date.parse(startsAt)) errors.ends_at = '结束时间须晚于开始时间'
    else if (Date.parse(endsAt) <= Date.parse(nowIso)) errors.ends_at = '结束时间须晚于当前时间'
  }
  let audience: Record<string, unknown> = {}
  const aud = form.audience
  if (aud !== undefined && aud !== null && aud !== '') {
    if (typeof aud === 'object' && !Array.isArray(aud)) audience = aud as Record<string, unknown>
    else if (typeof aud === 'string') {
      try {
        const parsed = JSON.parse(aud)
        if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) errors.audience = '受众配置须为 JSON 对象'
        else audience = parsed
      } catch {
        errors.audience = '受众配置 JSON 格式非法'
      }
    } else {
      errors.audience = '受众配置须为 JSON 对象'
    }
  }
  const body: Record<string, unknown> = {
    channel,
    site_id: siteId || null,
    audience,
    retain_days: retain,
    starts_at: startsAt,
    ends_at: endsAt,
  }
  return { body, errors }
}

export function validateToolCreate(form: Record<string, unknown>): { body: Record<string, unknown>; errors: FieldErrors } {
  const errors: FieldErrors = {}
  const code = String(form.code ?? '').trim()
  const method = String(form.method ?? '').trim()
  const mode = String(form.mode ?? '').trim()
  const permission = String(form.permission ?? '').trim()

  if (!code || charLength(code) > 80 || !/^[a-z][a-z0-9_]{0,79}$/.test(code)) {
    errors.code = '工具编码必填，以小写字母开头，仅含小写字母/数字/下划线且不超过 80 字符'
  }
  if (!method || charLength(method) > 128) errors.method = '调用方法必填且不超过 128 字符'
  if (!(TOOL_MODES as readonly { value: string }[]).some((m) => m.value === mode)) {
    errors.mode = '工具模式须为 query / draft / confirm / approve'
  }
  if (!permission || charLength(permission) > 100 || !/^[a-z0-9]+(?:\.[a-z0-9_]+){2,}$/.test(permission)) {
    errors.permission = '权限动作须为 api.<模块>.<序号> 形式（如 api.12.003）且不超过 100 字符'
  }
  // 硬禁警告由 UI 实时提示；若 method 本身在硬禁名单则本地拦截绑定，但 permission 提交由服务端做权威 12_033_CONSTRAINT 判定。
  if (isHardForbiddenTool({ method })) {
    errors.method = '该调用方法命中硬禁名单（审批/权限/资金/关单等），界面禁止登记与绑定'
  }

  const rawSpec = form.input_spec && typeof form.input_spec === 'object' ? (form.input_spec as Record<string, unknown>) : {}
  const rawFields = Array.isArray(rawSpec.fields) ? rawSpec.fields : []
  const rawRequired = Array.isArray(rawSpec.required) ? rawSpec.required.map(String) : []
  const fields: Array<{ name: string; type: string; description?: string }> = []
  const fieldNames = new Set<string>()
  const allowedTypes = new Set(['string', 'integer', 'number', 'boolean', 'array', 'object'])
  if (!rawFields.length) errors.input_spec = '输入规范 input_spec.fields 至少声明 1 个字段'
  for (const f of rawFields) {
    const r = (f || {}) as Record<string, unknown>
    const name = String(r.name ?? '').trim()
    const type = String(r.type ?? 'string').trim()
    if (!/^[A-Za-z_][A-Za-z0-9_]{0,63}$/.test(name)) errors.input_spec = `字段名「${name || '空'}」非法：须字母/下划线开头且不超过 64 字符`
    else if (fieldNames.has(name)) errors.input_spec = `字段名「${name}」重复`
    if (!allowedTypes.has(type)) errors.input_spec = `字段「${name}」类型 ${type} 不在支持白名单内`
    fieldNames.add(name)
    const item: { name: string; type: string; description?: string } = { name, type }
    if (r.description !== undefined && String(r.description).trim()) item.description = String(r.description).trim().slice(0, 200)
    fields.push(item)
  }
  for (const r of rawRequired) {
    if (!fieldNames.has(r)) errors.input_spec = `必填项「${r}」未在 fields 中定义`
  }
  const body: Record<string, unknown> = { code, method, mode, permission, input_spec: { fields, required: rawRequired } }
  return { body, errors }
}

export function validateQuotaCreate(form: Record<string, unknown>, nowIso: string): { body: Record<string, unknown>; errors: FieldErrors } {
  const errors: FieldErrors = {}
  const scopeKey = String(form.scope_key ?? '').trim()
  const unit = String(form.unit ?? '').trim()
  const warnRatio = String(form.warn_ratio ?? '').trim()
  if (!scopeKey || charLength(scopeKey) > 160) errors.scope_key = '额度范围键（scope_key）必填且不超过 160 字符'
  if (!(QUOTA_UNITS as readonly { value: string }[]).some((u) => u.value === unit)) errors.unit = '额度单位仅支持 count / token / currency'
  let cap = ''
  try {
    cap = validateDecimalString(form.cap, '额度上限 cap', 'cap', { positive: true })
  } catch (e) {
    errors.cap = (e as Error).message
  }
  if (warnRatio) {
    try {
      validateDecimalString(warnRatio, '预警比例', 'warn_ratio')
      if (compareDecimal(warnRatio, '1') > 0 || isDecimalZero(warnRatio)) errors.warn_ratio = '预警比例 warn_ratio 须在 (0, 1] 区间内'
    } catch (e) {
      errors.warn_ratio = (e as Error).message
    }
  }
  const startsAt = toRfc3339(String(form.starts_at ?? ''))
  const endsAt = toRfc3339(String(form.ends_at ?? ''))
  if (!startsAt) errors.starts_at = '开始时间必填且须有效'
  if (!endsAt) errors.ends_at = '结束时间必填且须有效'
  if (startsAt && endsAt && Date.parse(endsAt) <= Date.parse(startsAt)) errors.ends_at = '结束时间须晚于开始时间'
  if (startsAt && Date.parse(startsAt) <= Date.parse(nowIso) - 86400000 * 30) {
    // 允许回溯当前窗口，但明显异常远古日期提示检查
    errors.starts_at = '开始时间距当前过久，请核对是否误填'
  }
  const body: Record<string, unknown> = { scope_key: scopeKey, unit, cap: cap || '0', starts_at: startsAt, ends_at: endsAt }
  if (warnRatio) body.warn_ratio = warnRatio
  return { body, errors }
}

export function validateReason(reason: unknown, opts?: { max?: number; field?: string; label?: string }): string {
  const max = opts?.max ?? 500
  const field = opts?.field ?? 'reason'
  const label = opts?.label ?? '原因'
  const r = String(reason ?? '').trim()
  if (!r) throw new AiLocalValidationError(`请填写${label}`, field)
  if (charLength(r) > max) throw new AiLocalValidationError(`${label}不超过 ${max} 字符（当前 ${charLength(r)}）`, field)
  return r
}

export function validateMessageInput(body: unknown, files?: unknown): { body: string; file_ids?: string[] } {
  const b = String(body ?? '').trim()
  if (!b) throw new AiLocalValidationError('请输入内容（不能为纯空白字符）', 'body')
  if (charLength(b) > 8000) throw new AiLocalValidationError(`内容不超过 8000 字符（当前 ${charLength(b)}）`, 'body')
  const rawFiles = Array.isArray(files) ? files : []
  const fileIds: string[] = []
  for (const f of rawFiles) {
    if (!isUuid(f)) throw new AiLocalValidationError('附件文件标识须为已核验上传文件 UUID', 'file_ids')
    const id = String(f).trim()
    if (!fileIds.includes(id)) fileIds.push(id)
  }
  if (fileIds.length > 5) throw new AiLocalValidationError('单次附件数量不超过 5 个', 'file_ids')
  return fileIds.length ? { body: b, file_ids: fileIds } : { body: b }
}

export function validateStaffReplyInput(handoffId: unknown, body: unknown): { handoff_id: string; body: string } {
  if (!isUuid(handoffId)) throw new AiLocalValidationError('接管记录标识无效，请从队列重新进入会话', 'handoff_id')
  const b = String(body ?? '').trim()
  if (!b) throw new AiLocalValidationError('回复内容不能为空（或仅包含空白字符）', 'body')
  if (charLength(b) > 4000) throw new AiLocalValidationError(`坐席回复不超过 4000 字符（当前 ${charLength(b)}）`, 'body')
  return { handoff_id: String(handoffId).trim(), body: b }
}

export function maskContact(contact: unknown): string {
  const s = String(contact ?? '').trim()
  if (!s) return '—'
  if (s.includes('@')) {
    const [user, domain] = s.split('@')
    const u = user || ''
    return `${u.slice(0, 1)}${'*'.repeat(Math.min(4, Math.max(1, u.length - 1)))}@${domain || ''}`
  }
  if (s.length >= 7 && /^\+?\d+$/.test(s)) {
    return `${s.slice(0, 3)}****${s.slice(-4)}`
  }
  return `${s.slice(0, 1)}****`
}

export function isValidContact(contact: unknown): boolean {
  const s = String(contact ?? '').trim()
  if (!s || charLength(s) > 150) return false
  return /^1[3-9]\d{9}$/.test(s) || /^\+[1-9]\d{6,14}$/.test(s) || /^[^\s@]{1,64}@[^\s@]+\.[^\s@]{2,}$/.test(s)
}

export function validateInquiryForm(form: Record<string, unknown>): { contact: string; consent: true } {
  const contact = String(form.contact ?? '').trim()
  const errors: FieldErrors = {}
  if (!isValidContact(contact)) errors.contact = '请填写有效的手机号（11 位大陆手机号或带国际区号）或电子邮箱，以便工作人员联系您'
  if (form.consent !== true) errors.consent = '请勾选同意将本次咨询问题与联系方式转交工作人员处理'
  if (Object.keys(errors).length) {
    throw new AiLocalValidationError(firstError(errors), 'contact', errors)
  }
  return { contact, consent: true }
}

export function validateTicketForm(form: Record<string, unknown>): { title: string; summary: string; confirmed: true } {
  const title = String(form.title ?? '').trim()
  const summary = String(form.summary ?? '').trim()
  const errors: FieldErrors = {}
  if (!title || charLength(title) > 160) errors.title = '工单标题必填且不超过 160 字符'
  if (!summary || charLength(summary) > 2000) errors.summary = '工单问题摘要必填且不超过 2000 字符'
  if (form.confirmed !== true) errors.confirmed = '请阅读并勾选确认提交内容（服务端未确认将拒绝转工单）'
  if (Object.keys(errors).length) {
    throw new AiLocalValidationError(firstError(errors), 'confirmed', errors)
  }
  return { title, summary, confirmed: true }
}

export const AI_FEEDBACK_RATING_OPTIONS = [
  { value: 'up', label: '有帮助', detailHint: '可补充有帮助的原因（选填）' },
  { value: 'down', label: '无帮助 / 有误', detailHint: '请描述哪里有问题（选填，不超过 1000 字）' },
] as const

export function validateFeedbackForm(form: Record<string, unknown>): { message_id: string; rating: string; detail?: string } {
  if (!isUuid(form.message_id)) throw new AiLocalValidationError('评价目标消息标识无效', 'message_id')
  const rating = String(form.rating ?? '').trim().toLowerCase()
  const allowed = new Set(['up', 'down', 'good', 'bad', 'helpful', 'unhelpful', 'neutral', 'like', 'dislike'])
  if (!allowed.has(rating)) throw new AiLocalValidationError('请选择评价：有帮助或无帮助', 'rating')
  const detail = String(form.detail ?? '').trim()
  if (charLength(detail) > 1000) throw new AiLocalValidationError(`评价补充说明不超过 1000 字符（当前 ${charLength(detail)}）`, 'detail')
  const out: { message_id: string; rating: string; detail?: string } = { message_id: String(form.message_id).trim(), rating }
  if (detail) out.detail = detail
  return out
}

export function validateConversationCreateForm(channelId: unknown, subject?: unknown): { channel_id: string; subject?: string } {
  if (!isUuid(channelId)) throw new AiLocalValidationError('缺少有效的渠道标识（channel_id），请确认渠道已投放或通过带 channel 参数链接进入', 'channel_id')
  const sub = String(subject ?? '').trim()
  if (charLength(sub) > 120) throw new AiLocalValidationError('会话主题不超过 120 字符', 'subject')
  return sub ? { channel_id: String(channelId).trim(), subject: sub } : { channel_id: String(channelId).trim() }
}

export function g14ResourceFields(resource: unknown): string[] {
  const found = G14_RESOURCES.find((r) => r.value === String(resource ?? ''))
  return found ? found.fields.map((f) => f.key) : []
}

export function validateG14Input(form: Record<string, unknown>): { channel_id: string; resource: string; object_id: string; source_version: number; field_keys: string[] } {
  const channelId = String(form.channel_id ?? '').trim()
  const resource = String(form.resource ?? '').trim()
  const objectId = String(form.object_id ?? '').trim()
  const verRaw = form.source_version
  const ver = typeof verRaw === 'number' ? verRaw : Number(String(verRaw ?? '').trim())
  const allowed = g14ResourceFields(resource)
  const keys = Array.isArray(form.field_keys) ? form.field_keys.map(String) : []
  const errors: FieldErrors = {}
  if (!allowed.length) errors.resource = '未登记在白名单内的业务资源不支持 AI 上下文带入（不降级为整行默认字段）'
  if (!isUuid(channelId)) errors.channel_id = '请选择有效的员工渠道'
  if (!isUuid(objectId)) errors.object_id = '业务对象 ID 须为有效 UUID'
  if (!Number.isSafeInteger(ver) || ver < 1) errors.source_version = '原单版本号须为正整数（请先重读原单最新 row_version）'
  const uniq = Array.from(new Set(keys))
  if (!uniq.length) errors.field_keys = '请至少选择一个允许带入的字段（禁止默认勾选全部字段）'
  else if (uniq.some((k) => !allowed.includes(k))) errors.field_keys = '包含不在该业务资源白名单内的字段'
  if (Object.keys(errors).length) {
    throw new AiLocalValidationError(firstError(errors), Object.keys(errors)[0], errors)
  }
  return { channel_id: channelId, resource, object_id: objectId, source_version: ver, field_keys: uniq }
}

export interface InputSpecField {
  name: string
  type: string
  description?: string
}

export function parseToolSpecFields(inputSpec: unknown): { fields: InputSpecField[]; required: string[] } {
  const obj = (inputSpec && typeof inputSpec === 'object' ? inputSpec : {}) as Record<string, unknown>
  const rawFields = Array.isArray(obj.fields) ? obj.fields : []
  const fields: InputSpecField[] = []
  for (const f of rawFields) {
    if (!f || typeof f !== 'object') continue
    const r = f as Record<string, unknown>
    const name = String(r.name ?? '').trim()
    if (!name) continue
    const item: InputSpecField = { name, type: String(r.type ?? 'string') }
    if (r.description !== undefined) item.description = String(r.description)
    fields.push(item)
  }
  const required = Array.isArray(obj.required) ? obj.required.map(String).filter((s) => fields.some((f) => f.name === s)) : []
  return { fields, required }
}

export function buildPreviewInput(form: {
  resource?: unknown
  objectIdsText?: unknown
  objectIds?: unknown
  changeValue?: unknown
  expectedVersion?: unknown
  specValues?: Record<string, unknown>
}, tool: Record<string, unknown> | null | undefined): { input: Record<string, unknown>; errors: FieldErrors } {
  const errors: FieldErrors = {}
  const method = String(tool?.method ?? '')
  const targetResource = String(form.resource ?? '').trim()
    || (method.startsWith('crm.opportunity') ? 'crm_opportunity' : method.startsWith('crm.contact') ? 'crm_contact' : method.startsWith('crm.intent') ? 'crm_intent' : '')
  const spec = PREVIEW_TARGET_SPECS[targetResource]
  if (!spec) errors.resource = '受控执行仅支持 crm_opportunity（remark）、crm_contact（note）、crm_intent（note）备注类受控写入'

  const rawIds = Array.isArray(form.objectIds)
    ? form.objectIds.map(String)
    : String(form.objectIdsText ?? '').split(/[\s,，;；\n]+/).map((s) => s.trim()).filter(Boolean)
  const ids: string[] = []
  for (const raw of rawIds) {
    if (!isUuid(raw)) errors.object_ids = `对象标识「${raw}」不是有效 UUID`
    else if (!ids.includes(raw)) ids.push(raw)
  }
  if (!ids.length || ids.length > 100) errors.object_ids = '目标对象数量须在 1–100 之间（按 UUID 去重）'

  const changeText = String(form.changeValue ?? '').trim()
  if (!changeText || charLength(changeText) > 2000) errors.changeValue = `变更内容必填且不超过 2000 字符（当前 ${charLength(changeText)}）`

  let expectedVersion: number | undefined
  if (form.expectedVersion !== undefined && form.expectedVersion !== null && String(form.expectedVersion).trim() !== '') {
    const n = Number(form.expectedVersion)
    if (!Number.isSafeInteger(n) || n < 1) errors.expectedVersion = '期望版本号须为正整数（或留空由服务端读取当前版本）'
    else expectedVersion = n
  }

  const input: Record<string, unknown> = {
    resource: targetResource,
    object_ids: ids,
    changes: spec ? { [spec.column]: changeText } : {},
  }
  if (expectedVersion !== undefined) input.expected_version = expectedVersion

  const { fields, required } = parseToolSpecFields(tool?.input_spec)
  const specValues = form.specValues || {}
  for (const f of fields) {
    const raw = specValues[f.name]
    const provided = raw !== undefined && raw !== null && String(raw).trim() !== ''
    if (required.includes(f.name) && !provided) {
      errors[`spec_${f.name}`] = `工具必填入参「${f.name}」不能为空`
      continue
    }
    if (!provided) continue
    if (f.type === 'integer' || f.type === 'number') {
      if (f.type === 'integer') {
        const n = Number(String(raw).trim())
        if (!Number.isSafeInteger(n)) { errors[`spec_${f.name}`] = `入参「${f.name}」须为整数`; continue }
        input[f.name] = n
      } else {
        try { validateDecimalString(String(raw).trim(), `入参 ${f.name}`, `spec_${f.name}`) } catch { errors[`spec_${f.name}`] = `入参「${f.name}」须为十进制数字`; continue }
        input[f.name] = String(raw).trim()
      }
    } else if (f.type === 'boolean') {
      input[f.name] = raw === true || raw === 'true'
    } else if (f.type === 'array' || f.type === 'object') {
      try {
        const parsed = typeof raw === 'string' ? JSON.parse(raw) : raw
        if (f.type === 'array' && !Array.isArray(parsed)) throw new Error('array')
        if (f.type === 'object' && (!parsed || typeof parsed !== 'object' || Array.isArray(parsed))) throw new Error('object')
        input[f.name] = parsed
      } catch {
        errors[`spec_${f.name}`] = `入参「${f.name}」须为合法 ${f.type === 'array' ? 'JSON 数组' : 'JSON 对象'}`
      }
    } else {
      input[f.name] = String(raw)
    }
  }
  return { input, errors }
}

export function isRetryableItem(item: Record<string, unknown> | null | undefined): boolean {
  return Boolean(item && item.state === 'failed' && isUuid(item.id))
}

export function validateRetryItemIds(itemIds: unknown, items: Array<Record<string, unknown>>): string[] {
  const ids = Array.isArray(itemIds) ? itemIds.map(String) : []
  if (!ids.length) throw new AiLocalValidationError('请至少勾选一项失败明细（仅可重试 state=failed 的明细项）', 'item_ids')
  for (const id of ids) {
    const found = items.find((it) => String(it.id) === id)
    if (!found) throw new AiLocalValidationError('所选明细不属于当前操作单，请刷新后重新选择', 'item_ids')
    if (found.state === 'unknown') throw new AiLocalValidationError('所选明细包含「结果未知」项：须先人工核实原单结果，禁止盲目重发。', 'item_ids')
    if (found.state !== 'failed') throw new AiLocalValidationError('仅可重试明确失败的明细项（成功、待处理或未知项不可勾选重发）', 'item_ids')
  }
  return Array.from(new Set(ids))
}

// 部分成功汇总卡：统计 done/success、failed、unknown、pending 数量，供逐项对账。
export function summarizeOperationItems(items: Array<Record<string, unknown>>): { total: number; succeeded: number; failed: number; unknown: number; pending: number; text: string } {
  let succeeded = 0
  let failed = 0
  let unknown = 0
  let pending = 0
  for (const it of items) {
    const s = String(it?.state ?? '')
    if (s === 'done' || s === 'success') succeeded += 1
    else if (s === 'failed') failed += 1
    else if (s === 'unknown') unknown += 1
    else pending += 1
  }
  const total = items.length
  const parts = [`共 ${total} 项：成功 ${succeeded}、失败 ${failed}、结果未知 ${unknown}、待处理 ${pending}`]
  if (unknown > 0) parts.push('存在结果未知项，请先在原业务系统核实，系统不会自动重发')
  else if (failed > 0) parts.push('仅可对明确失败的明细项发起重新预览，原成功项不会重复写入')
  return { total, succeeded, failed, unknown, pending, text: parts.join('；') }
}

// 已发布版本 070 字段兼容读取：服务端直接返回 instructions/policy/knowledge/tools。
export function versionConfig070(row: Record<string, unknown>): {
  instructions: string
  policy: Record<string, unknown>
  knowledge: Array<Record<string, unknown>>
  tools: Array<Record<string, unknown>>
} {
  const policy = row.policy && typeof row.policy === 'object' && !Array.isArray(row.policy) ? (row.policy as Record<string, unknown>) : {}
  const knowledge = Array.isArray(row.knowledge) ? (row.knowledge as Array<Record<string, unknown>>) : []
  const tools = Array.isArray(row.tools) ? (row.tools as Array<Record<string, unknown>>) : []
  return {
    instructions: typeof row.instructions === 'string' ? row.instructions : '',
    policy,
    knowledge,
    tools,
  }
}

// ---------------------------------------------------------------------------
// 引用项规范化（API-12-061 message_id / locator / source_available，CT-13）
// ---------------------------------------------------------------------------

export interface NormalizedCitation {
  id: string | null
  label: string
  locator: string | null
  revisionId: string | null
  sourceAvailable: boolean
}

export function normalizeCitation(raw: unknown): NormalizedCitation {
  const r = (raw && typeof raw === 'object' ? raw : {}) as Record<string, unknown>
  // 幂等：兼容原始服务端字段（source_available / revision_id）与已规范化字段（sourceAvailable / revisionId）
  const availFlag = r.source_available !== undefined ? r.source_available : r.sourceAvailable
  const available = availFlag === true && r.label !== '引用已失效'
  const id = typeof r.id === 'string' && r.id ? r.id : null
  const revRaw = typeof r.revision_id === 'string' ? r.revision_id : typeof r.revisionId === 'string' ? r.revisionId : null
  const rev = revRaw || null
  if (!available) {
    // 失效占位：绝不保留标题或 revision_id/locator，物理杜绝渲染链接或旧标题
    return { id, label: '引用已失效', locator: null, revisionId: null, sourceAvailable: false }
  }
  const label = typeof r.label === 'string' && r.label.trim() ? r.label.trim() : '未命名引用'
  const locator = typeof r.locator === 'string' && r.locator.trim() ? r.locator.trim() : null
  return { id, label, locator, revisionId: rev, sourceAvailable: true }
}

export function normalizeCitations(raw: unknown): NormalizedCitation[] {
  return Array.isArray(raw) ? raw.map(normalizeCitation) : []
}

// 消息行规范化（059/077/015/020/025 直接读取 message_id/id、seq、role、body、state、citations，不自造字段）。
export function normalizeMessageRow(raw: Record<string, unknown>, index = 0): {
  messageId: string
  seq: number
  role: string
  body: string | null
  state: string
  citations: NormalizedCitation[]
} {
  const midRaw = raw.message_id ?? raw.id
  const seqRaw = typeof raw.seq === 'number' ? raw.seq : Number(raw.seq)
  return {
    messageId: typeof midRaw === 'string' ? midRaw : `row-${index}`,
    seq: Number.isFinite(seqRaw) && seqRaw >= 0 ? seqRaw : index + 1,
    role: typeof raw.role === 'string' && raw.role ? raw.role : 'assistant',
    body: raw.state === 'purged' || raw.body === null || raw.body === undefined ? null : String(raw.body),
    state: typeof raw.state === 'string' && raw.state ? raw.state : 'done',
    citations: normalizeCitations(raw.citations),
  }
}

// ---------------------------------------------------------------------------
// 统一错误映射（12_* / 0xx_* 前缀差异统一按后缀匹配）
// ---------------------------------------------------------------------------

export interface AiErrorView {
  status: number
  code: string
  kind:
    | 'input' | 'provider_blocked' | 'budget' | 'unauthorized' | 'forbidden' | 'not_found'
    | 'stale_version' | 'tool_forbidden' | 'confirm_required' | 'preview_changed'
    | 'handoff_taken' | 'handoff_exists' | 'context_changed' | 'chat_ended' | 'offline'
    | 'conflict' | 'network' | 'cursor' | 'permission_entry' | 'error'
  tone: 'error' | 'warning' | 'info' | 'success'
  title: string
  message: string
  requestId: string
  fieldErrors: FieldErrors
  keepInput: boolean
  canReloadVersion: boolean
  showRetry: boolean
  autoRetry: boolean
  showManualActions: boolean
  showExternalBadge: boolean
  disableComposer: boolean
  clearSessionView: boolean
  budget?: { used?: string; cap?: string; reserved?: string; unit?: string } | null
  etag?: string | null
}

interface ErrorLike {
  status: number
  code: string
  message: string
  requestId: string
  etag: string | null
  details: Record<string, unknown> | null
  issues: Array<Record<string, unknown>>
  isLocal: boolean
  field?: string
}

function toErrorLike(err: unknown): ErrorLike {
  if (err instanceof AiLocalValidationError) {
    return { status: 0, code: err.code, message: err.message, requestId: '', etag: null, details: null, issues: [], isLocal: true, field: err.field }
  }
  const e = (err && typeof err === 'object' ? err : {}) as Record<string, unknown>
  const dataObj = e.error && typeof e.error === 'object' ? (e.error as Record<string, unknown>) : null
  const src = dataObj || e
  const statusRaw = e.status ?? src.status
  const status = typeof statusRaw === 'number' ? statusRaw : Number(statusRaw) || (e.isAxiosError ? 0 : 500)
  const code = String(e.code ?? src.code ?? (status ? `HTTP_${status}` : 'NETWORK_ERROR'))
  const message = String(e.message ?? src.message ?? '请求失败，请稍后重试')
  const requestId = String(e.requestId ?? e.request_id ?? src.request_id ?? '')
  const etag = typeof e.etag === 'string' ? e.etag : typeof src.etag === 'string' ? src.etag : null
  const details = e.details && typeof e.details === 'object' ? (e.details as Record<string, unknown>) : (src.details && typeof src.details === 'object' ? (src.details as Record<string, unknown>) : null)
  const issuesRaw = e.issues ?? src.issues
  const issues = Array.isArray(issuesRaw) ? issuesRaw.filter((x): x is Record<string, unknown> => Boolean(x && typeof x === 'object')) : []
  const isLocal = code === 'LOCAL_VALIDATION'
  return { status, code, message, requestId, etag, details, issues, isLocal }
}

function extractBudget(e: ErrorLike): { used?: string; cap?: string; reserved?: string; unit?: string } | null {
  const d = e.details
  if (!d) return null
  const q = (d.quota && typeof d.quota === 'object' ? d.quota : d) as Record<string, unknown>
  const used = q.used !== undefined && q.used !== null ? String(q.used) : undefined
  const cap = (q.cap ?? q.limit) !== undefined && (q.cap ?? q.limit) !== null ? String(q.cap ?? q.limit) : undefined
  const reserved = q.reserved !== undefined && q.reserved !== null ? String(q.reserved) : undefined
  const unit = typeof q.unit === 'string' ? q.unit : undefined
  if (!used && !cap && !reserved) return null
  return { used, cap, reserved, unit }
}

function issuesToFieldErrors(e: ErrorLike, hintMap?: Array<[string, string]>): FieldErrors {
  const out: FieldErrors = {}
  for (const issue of e.issues) {
    const field = String(issue.field ?? issue.name ?? '')
    if (field) out[field] = String(issue.message ?? e.message)
  }
  if (!Object.keys(out).length && hintMap) {
    const text = `${e.code} ${e.message}`
    for (const [keyword, field] of hintMap) {
      if (text.includes(keyword)) out[field] = e.message
    }
  }
  return out
}

function etagVersion(etag: string | null | undefined): number | undefined {
  if (!etag) return undefined
  const m = /(\d+)/.exec(etag)
  if (!m) return undefined
  const n = Number(m[1])
  return Number.isSafeInteger(n) && n > 0 ? n : undefined
}

export function aiStaleVersionCompare(eLike: unknown, submitted: Record<string, unknown>, current?: Record<string, unknown>): Array<{ field: string; label: string; mine: string; theirs: string }> {
  const keys = Object.keys(submitted)
  const e = toErrorLike(eLike)
  const expected = e.etag ? Number((/(\d+)/.exec(e.etag) || [])[1] || 0) : undefined
  void expected
  return keys.map((k) => ({
    field: k,
    label: k,
    mine: formatPlain(submitted[k]),
    theirs: current && current[k] !== undefined ? formatPlain(current[k]) : '（请点击刷新最新数据核对）',
  }))
}

function formatPlain(v: unknown): string {
  if (v === null || v === undefined || v === '') return '—'
  if (typeof v === 'object') return JSON.stringify(v)
  return String(v)
}

export function describeAiError(err: unknown): AiErrorView {
  const e = toErrorLike(err)
  const code = e.code || ''
  const up = code.toUpperCase()
  const msg = e.message || '请求失败，请稍后重试'
  const status = e.status

  if (e.isLocal || code === 'LOCAL_VALIDATION') {
    const fieldErrs = err instanceof AiLocalValidationError ? err.fieldErrors : (e.field ? { [e.field]: msg } : {})
    return {
      status: 0, code: 'LOCAL_VALIDATION', kind: 'input', tone: 'warning',
      title: '输入校验未通过（未发送请求）', message: msg, requestId: '',
      fieldErrors: fieldErrs, keepInput: true, canReloadVersion: false, showRetry: false,
      autoRetry: false, showManualActions: false, showExternalBadge: false, disableComposer: false,
      clearSessionView: false,
    }
  }

  const base: AiErrorView = {
    status, code, kind: 'error', tone: 'error', title: '操作未完成', message: msg, requestId: e.requestId,
    fieldErrors: issuesToFieldErrors(e), keepInput: true, canReloadVersion: false, showRetry: false,
    autoRetry: false, showManualActions: false, showExternalBadge: false, disableComposer: false,
    clearSessionView: false, etag: e.etag,
  }

  // 模型外发未获准（桩模式外真实模型门禁 503 与无许可外发拒绝 403 均不归为系统故障）
  if (up.includes('PROVIDER_BLOCKED')) {
    return {
      ...base, kind: 'provider_blocked', tone: 'info', title: '未获准外发',
      message: `真实供应方模式（real|external）或供应方清单尚未获准，系统已按全局 fail-closed 阻断模型调用（503 PROVIDER_BLOCKED，含本地主模型直连外部配置场景）。本次未向外部模型发送任何数据、不调用模型也不产生外发费用。您的输入已保留，可转人工办理或提交留言（人工与留言回退不受模型阻断影响），页面不提供外发开关。`,
      showExternalBadge: true, showManualActions: true, keepInput: true,
    }
  }
  if (up.includes('EGRESS_DENIED')) {
    return {
      ...base, kind: 'provider_blocked', tone: 'info', title: '未获准外发（外传许可未覆盖）',
      message: `当前版本未持有覆盖目标连接、用途、数据类别与字段的有效外传许可，系统已拒绝外发且不发送任何请求（${code}）。页面不提供强制外发开关；请联系数据授权管理员办理外传审批，或切换本地模型/转人工。`,
      showExternalBadge: true, showManualActions: true, keepInput: true,
    }
  }
  if (up === 'BUDGET_EXHAUSTED' || up.endsWith('_BUDGET_EXHAUSTED') || up.includes('BUDGET_EXHAUSTED')) {
    const budget = extractBudget(e)
    let detailText = msg
    if (budget && (budget.used || budget.cap)) {
      detailText = `已用 ${budget.used ?? '—'}${budget.unit ? ` ${budget.unit}` : ''}，上限 ${budget.cap ?? '—'}${budget.unit ? ` ${budget.unit}` : ''}${budget.reserved !== undefined ? `，预占 ${budget.reserved}` : ''}。${msg}`
    }
    return {
      ...base, kind: 'budget', tone: 'warning', title: 'AI 额度已用尽（未发起计费调用）',
      message: detailText, budget, keepInput: true, showRetry: false, autoRetry: false,
      showManualActions: true,
    }
  }
  if (code === '12_033_CONSTRAINT') {
    return {
      ...base, kind: 'input', title: '工具约束校验未通过（12_033_CONSTRAINT）',
      message: `${msg}。请检查是否命中硬禁动作、模式是否为 query/draft/confirm/approve、input_spec 是否含合法 fields/required 数组、编码与方法长度是否合规。已填输入已为您保留。`,
      fieldErrors: issuesToFieldErrors(e, [['硬禁', 'method'], ['权限', 'permission'], ['模式', 'mode'], ['规范', 'input_spec'], ['输入', 'input_spec'], ['编码', 'code'], ['方法', 'method']]),
      keepInput: true,
    }
  }
  if (code === '12_033_REFERENCE') {
    return {
      ...base, kind: 'input', title: '工具引用未登记（12_033_REFERENCE）',
      message: `${msg}。权限动作必须是权限目录已登记的 api.xxx.xxx 编码；调用方法必须来自受控业务入口白名单（或系统内置导入）。已填输入已保留。`,
      fieldErrors: issuesToFieldErrors(e, [['权限', 'permission'], ['方法', 'method'], ['工具', 'method']]),
      keepInput: true,
    }
  }
  if (code === '12_007_CALL_SCOPE' || up.includes('12_007_CALL_SCOPE')) {
    return {
      ...base, kind: 'forbidden', tone: 'warning', title: '调用单不属于当前操作范围（12_007_CALL_SCOPE）',
      message: `${msg}。API-12-007 仅允许对本人账号发起、且来自员工渠道的 AI 调用（ai_call）生成预览；本次未生成预览，也未读取业务原单修改前内容。请在本人发起过工具调用的员工会话中操作。`,
      status, keepInput: true, showRetry: false, autoRetry: false, canReloadVersion: false, showManualActions: false,
    }
  }
  if (up.includes('TOOL_FORBIDDEN')) {
    if (code === '12_007_TOOL_FORBIDDEN') {
      return {
        ...base, kind: 'tool_forbidden', tone: 'warning', title: '工具或目标原单权限不足（TOOL_FORBIDDEN）',
        message: `${msg}。可能原因：工具未启用、缺少工具权限点、目标原单无修改/读取权限、超出数据范围、跨站点/主体或字段为 hidden/deny。系统未展示未授权原单修改前内容（掩码字段仅显示 ***），未生成可用预览。请调整对象与字段，或前往业务模块由有权限人员人工办理。`,
        status, keepInput: true, showRetry: false, showManualActions: true,
      }
    }
    return {
      ...base, kind: 'tool_forbidden', tone: 'warning', title: '工具属于硬禁或未启用动作',
      message: `${msg}。系统硬禁动作不可通过 AI 执行；请前往对应业务模块按正式流程人工办理。`,
      keepInput: true, showManualActions: true,
    }
  }
  if (up.includes('ITEM_UNCERTAIN')) {
    return {
      ...base, kind: 'input', tone: 'warning', title: '重试明细选择不合规（12_009_ITEM_UNCERTAIN）',
      message: `${msg}。009 重试不会自动部分执行或剔除不合规项：item_ids 必须非空，且只能包含本单状态为「失败（failed）」的明细，不可混入 success/unknown/pending 项，不可含重复或他单 ID。请仅勾选 failed 明细后重新提交（当前勾选已保留，本次未创建新操作单）。`,
      status, keepInput: true, showRetry: false, autoRetry: false, fieldErrors: { item_ids: msg },
    }
  }
  if (up === '12_008_CONFIRM_REQUIRED') {
    if (/confirming|发起人|不在待确认/.test(msg)) {
      return {
        ...base, kind: 'confirm_required', tone: 'warning', title: '操作单已非待确认状态或非本人发起（409）',
        message: `${msg}。操作单可能已被置为失效（invalid）或已进入审批/执行流程，系统不会在原单上重复确认。请刷新操作单查看最新状态；若已失效（invalid），请重新生成预览（007）创建新操作单。`,
        keepInput: true, canReloadVersion: true, showRetry: false, autoRetry: false,
      }
    }
    return {
      ...base, kind: 'confirm_required', tone: 'warning', title: '本人确认缺失（confirmed=false 未执行）',
      message: `服务端严格确认规则（TBD-105 分支 A2）要求本人明确确认 confirmed=true 才可办理。本次未修改任何业务原单，预览单仍为待确认状态，页面上的输入与选择均已保留。`,
      keepInput: true, canReloadVersion: false,
    }
  }
  if (up.includes('PREVIEW_CHANGED')) {
    if (code.startsWith('12_009')) {
      return {
        ...base, kind: 'preview_changed', tone: 'warning', title: '原单版本已变化，无法重试预览（12_009_PREVIEW_CHANGED）',
        message: `${msg}。原操作单保持不变；因目标原单版本已变化，请基于最新数据重新生成预览（007）后再确认。`,
        status, keepInput: true, showRetry: false, canReloadVersion: true, showManualActions: false,
      }
    }
    return {
      ...base, kind: 'preview_changed', tone: 'warning', title: '预览已失效，操作单已置 invalid 终态',
      message: `${msg}。该操作单已被服务端置为「失效（invalid）」终态，未执行明细已清为失败（failed），业务原单未修改。不可在原单继续确认；请基于当前最新数据重新生成预览（007，生成新操作单）后再确认，不会自动重发原请求。`,
      status, keepInput: true, showRetry: false, autoRetry: false, canReloadVersion: true, showManualActions: false,
    }
  }
  if (up.includes('SOURCE_CHANGED')) {
    return {
      ...base, kind: 'context_changed', tone: 'warning', title: '原单上下文已更新（SOURCE_CHANGED）',
      message: `${msg}。原业务记录 row_version 已变化，原 087 上下文会话已失效且本次未调用模型。草稿已保留供复制，请读取最新原单版本后重新创建上下文会话（不会自动替换版本号重发）。`,
      status, keepInput: true, disableComposer: true, showRetry: false,
    }
  }
  if (code === '12_024_FIELD_DENIED' && /权限已收回/.test(msg)) {
    return {
      ...base, kind: 'context_changed', tone: 'warning', title: '原单上下文读取权限已收回（403）',
      message: `${msg}。原单已转交、调岗或字段权限被收回，本次消息未发送且不会调用模型；旧上下文会话不可继续发送。草稿已保留供复制，请重新获得授权后新建上下文会话。`,
      status, keepInput: true, disableComposer: true, showRetry: false, showManualActions: false,
    }
  }
  if (up.includes('FIELD_DENIED')) {
    const denied = e.details?.field_keys ?? e.details?.fields
    const hasList = Array.isArray(denied) && denied.length > 0
    const noFieldHint = !hasList && msg.includes('缺少原单读取权限')
    return {
      ...base, kind: 'forbidden', tone: 'warning', title: noFieldHint ? '缺少原单读取权限' : '部分上下文字段未获授权',
      message: `${msg}${hasList ? `（未授权字段：${denied.join('、')}）` : ''}。未授权字段内容不会展示或带入。`,
      fieldErrors: noFieldHint ? {} : { field_keys: hasList ? `不可读取字段：${denied.join('、')}` : '请取消勾选未授权字段后重新提交' },
      keepInput: true, showRetry: false,
    }
  }
  if (up.includes('TICKET_CONFIRM')) {
    const isLen = msg.includes('160') || msg.includes('2000') || msg.includes('字符')
    if (isLen) {
      return {
        ...base, kind: 'input', tone: 'warning', title: '工单标题或摘要超长（422）',
        message: `${msg}。标题须非空且不超过 160 字符、摘要须非空且不超过 2000 字符；本次未创建工单，标题与摘要已保留，请精简后重新勾选确认提交。`,
        fieldErrors: {
          ...(msg.includes('160') || msg.includes('标题') ? { title: msg } : {}),
          ...(msg.includes('2000') || msg.includes('摘要') ? { summary: msg } : {}),
        },
        keepInput: true, showRetry: false,
      }
    }
    return {
      ...base, kind: 'input', tone: 'warning', title: '请确认转工单内容',
      message: msg || '未勾选确认提交工单（confirmed=false），服务端已拒绝且不创建重复工单。表单内容已保留。',
      fieldErrors: { confirmed: '请勾选确认提交工单' }, keepInput: true,
    }
  }
  if (up.includes('ANSWER_INVALID')) {
    return {
      ...base, kind: 'input', tone: 'warning', title: '目标回答不可评价或已失效（ANSWER_INVALID）',
      message: `${msg}。目标消息可能不存在、已被清理、非智能体/坐席回答或不属于当前会话；系统不会透露他人或其他会话记录是否存在。请刷新会话消息后重新选择可评价回答（评价文字已保留）。`,
      status, keepInput: true, showRetry: false, autoRetry: false, showManualActions: false,
    }
  }
  if (up.endsWith('_RATING_INVALID')) {
    return { ...base, kind: 'input', tone: 'warning', title: '评分参数不合法（RATING_INVALID）', message: `${msg}。请检查评分值或补充说明（不超过 1000 字符）后重试，输入已保留。`, status, keepInput: true, showRetry: false }
  }
  if (up.includes('CONSENT_REQUIRED') || up.includes('CONSENT_INVALID')) {
    return {
      ...base, kind: 'input', tone: 'warning', title: '请确认转交授权',
      message: msg, fieldErrors: { consent: '请勾选同意将问题与联系方式转交工作人员处理' }, keepInput: true,
    }
  }
  if (up.includes('HANDOFF_EXISTS')) {
    return {
      ...base, kind: 'handoff_exists', tone: 'info', title: '人工请求已在排队或处理中',
      message: `${msg}。无需重复提交人工申请，坐席接入后会在当前会话回复。`,
      keepInput: true, showRetry: false,
    }
  }
  if (up.includes('HANDOFF_TAKEN')) {
    return {
      ...base, kind: 'handoff_taken', tone: 'warning', title: '接入未生效（可能已被他人接单或接管结束）',
      message: `${msg}。页面已保留您的草稿，将刷新队列核对归属；若是本人重复提交且归属已为本人，可直接继续服务。`,
      keepInput: true, canReloadVersion: true, showRetry: false,
    }
  }
  if (up.includes('HANDOFF_ENDED')) {
    return {
      ...base, kind: 'handoff_taken', tone: 'warning', title: '发言未发送：接管已结束或非本人接管',
      message: `${msg}。您输入的文字已保留在草稿框中，可复制后通过其他已授权渠道联系对方，请勿重复提交。`,
      keepInput: true, disableComposer: true, showRetry: false,
    }
  }
  if (code === '12_086_EMPTY_REPLY') {
    return {
      ...base, kind: 'input', tone: 'warning', title: '回复内容无效', message: msg,
      fieldErrors: { body: '正文不能为空或超过 4000 字符' }, keepInput: true,
    }
  }
  if (up.includes('QUOTA_OVERLAP')) {
    return {
      ...base, kind: 'conflict', tone: 'warning', title: '额度时段与既有配置重叠', message: `${msg}。同一范围键、单位与时段不可重叠配置。`,
      fieldErrors: { starts_at: msg, ends_at: msg }, keepInput: true,
    }
  }
  if (up.includes('AGENT_CODE')) {
    return {
      ...base, kind: 'input', title: '智能体编码重复', message: msg, fieldErrors: { code: msg }, keepInput: true,
    }
  }
  if (code === '12_002_CODE') {
    return { ...base, kind: 'input', title: '编码格式不合规', message: msg, fieldErrors: { code: msg }, keepInput: true }
  }
  if (up.includes('CHANNEL_CONFLICT')) {
    return {
      ...base, kind: 'conflict', tone: 'warning', title: '投放时段与已有生效入口冲突',
      message: `${msg}。同站点同渠道存在重叠的生效渠道配置，请调整渠道或时段（渠道未开启状态除外）。`,
      fieldErrors: { channel: msg, starts_at: msg, ends_at: msg }, keepInput: true,
    }
  }
  if (code === '12_004_APPROVAL' || code === '12_004_EGRESS_SCOPE') {
    return {
      ...base, kind: 'input', title: code === '12_004_APPROVAL' ? '外传事前审批校验未通过' : '外传范围超出审批授权',
      message: `${msg}。${code === '12_004_APPROVAL' ? '审批单须已批准、未消费且类型为 ai_egress；' : '连接、用途、数据类别与字段须在审批范围内；'}本次未创建任何外发许可，已填内容保留。`,
      fieldErrors: issuesToFieldErrors(e, [['连接', 'connection_id'], ['用途', 'purpose'], ['数据', 'data_class'], ['字段', 'fields'], ['审批', 'approval_id']]),
      keepInput: true,
    }
  }
  if (up.includes('MODEL_BOUNDARY')) {
    return {
      ...base, kind: 'input', title: '模型边界校验未通过', message: msg,
      fieldErrors: { primary_id: msg, fallback_id: msg }, keepInput: true,
    }
  }
  if (up.includes('MODEL_CONNECTION')) {
    return {
      ...base, kind: 'input', title: '模型与连接校验未通过', message: msg,
      fieldErrors: issuesToFieldErrors(e, [['编码', 'code'], ['能力', 'capabilities'], ['超时', 'timeout_ms'], ['币种', 'price_currency'], ['连接', 'connection_id']]),
      keepInput: true,
    }
  }
  if (code === '12_017_CHAT_SCOPE' || code === '12_022_CHAT_SCOPE') {
    if (msg.includes('接管原因') || msg.includes('原因')) {
      return {
        ...base, kind: 'input', tone: 'warning', title: '接管原因校验未通过（422）',
        message: `${msg}。请填写 1～300 字符的转人工原因后重新提交，本次未创建接管申请，输入已保留。`,
        status, keepInput: true, showRetry: false, fieldErrors: { reason: msg },
      }
    }
  }
  if (up.endsWith('_CHAT_SCOPE') && status === 422 && /不可访问|权限已失效/.test(msg)) {
    return {
      ...base, kind: 'context_changed', tone: 'warning', title: '会话访问权限已失效（422）',
      message: `${msg}。会话可能因调岗、转交、撤权或原单版本变化而不可继续读取或订阅；已停止自动同步并隐藏当前会话内容，请刷新会话列表或重新获取授权上下文。`,
      status, keepInput: true, disableComposer: true, showRetry: false, autoRetry: false, clearSessionView: true,
    }
  }
  if (code === '12_048_GUARD' || up.endsWith('048_GUARD')) {
    return {
      ...base, kind: 'conflict', tone: 'warning', title: '交回机器人被门禁拦截（409 12_048_GUARD）',
      message: `${msg}。交回机器人需同时满足：渠道已开启且在投放时段内、对应版本已发布、智能体已启用，且由本人持有有效人工接管。本次会话与接管状态均未翻转；可保持人工处理，或联系管理员检查渠道/智能体配置后重试。`,
      status, canReloadVersion: true, keepInput: true, showRetry: false, autoRetry: false,
    }
  }
  if (up.includes('TOOL_SCOPE') || code === '12_003_TOOL_SCOPE') {
    return {
      ...base, kind: 'input', title: '知识或工具绑定校验未通过', message: `${msg}（工具须已启用且非硬禁，scope 须为对象，limit 为 1–100）。`,
      fieldErrors: issuesToFieldErrors(e, [['知识', 'knowledge'], ['空间', 'knowledge'], ['工具', 'tools'], ['范围', 'tools'], ['上限', 'tools']]),
      keepInput: true,
    }
  }
  if (code === '12_003_POLICY') {
    return { ...base, kind: 'input', title: '策略配置不合法', message: msg, fieldErrors: { policy: msg }, keepInput: true }
  }
  if (status === 400 && (up.endsWith('_CURSOR') || /^12_0(27|28|29)_STREAM$/.test(code) || up.includes('CURSOR_INVALID') || msg.includes('after'))) {
    return {
      ...base, kind: 'cursor', tone: 'warning', title: '读取游标 after 参数无效（400）',
      message: `${msg}。增量/流式参数 after 必须为非负整数，本次拉取已停止且未发送任何业务写请求。请点击「回到第一页重新加载」或「重置游标重新同步」后继续。`,
      showRetry: false, autoRetry: false, keepInput: true,
    }
  }
  if (up.endsWith('_CURSOR') || up.includes('CURSOR_INVALID')) {
    return {
      ...base, kind: 'cursor', tone: 'warning', title: '分页游标已失效', message: `${msg}。请回到第一页重新加载列表。`,
      showRetry: false, keepInput: true,
    }
  }
  if (up.endsWith('_FILTER')) {
    return { ...base, kind: 'input', title: '筛选条件不合法', message: msg, keepInput: true }
  }
  if (up.endsWith('_CHAT_ENDED')) {
    return {
      ...base, kind: 'chat_ended', tone: 'info', title: '会话已结束',
      message: `${msg}。当前会话不再接收新消息，您的草稿已保留；可开启新会话继续咨询或转人工。`,
      disableComposer: true, keepInput: true, showManualActions: true,
    }
  }
  if (up.endsWith('_AGENT_OFFLINE')) {
    return {
      ...base, kind: 'offline', tone: 'info', title: '智能咨询暂未开放（不在服务时段或已下线）',
      message: `${msg}。非服务时段不伪造即时回复；帮助中心检索与人工咨询/留言入口仍可正常使用。`,
      keepInput: true, showManualActions: true,
    }
  }
  if (/^12_0(27|28|29)_STREAM$/.test(code) && status === 409) {
    return {
      ...base, kind: 'chat_ended', tone: 'info', title: '会话已结束，实时推送已停止（409）',
      message: `${msg}。会话已关闭，流式订阅已终止且不会自动重连。您的草稿已保留，可新建会话继续咨询。`,
      keepInput: true, disableComposer: true, showRetry: false, autoRetry: false, showManualActions: true,
    }
  }
  if (up.includes('STREAM') && status === 409) {
    return {
      ...base, kind: 'network', tone: 'warning', title: '实时流已中断（将按游标补拉，不重发消息）',
      message: `${msg}。已保留事件游标 lastEventCursor，可通过增量接口补拉已完成消息，不会重复发送原提问。`,
      keepInput: true, showRetry: true,
    }
  }
  if (up.endsWith('_STALE_VERSION') || status === 412 || status === 428 || code === 'STALE_VERSION' || code === 'VERSION_REQUIRED') {
    const ev = etagVersion(e.etag)
    void ev
    return {
      ...base, kind: 'stale_version', tone: 'warning', title: status === 428 ? '缺少版本校验头（If-Match）' : '数据版本已更新（412）',
      message: `${msg}。为避免覆盖他人最新修改，本次写入已拒绝，您的表单输入已保留。请先刷新最新数据并核对差异后再提交。`,
      canReloadVersion: true, keepInput: true, showRetry: false,
    }
  }
  if (up.endsWith('_STATE') || up.endsWith('_GUARD')) {
    return {
      ...base, kind: 'conflict', tone: 'warning',
      title: up.endsWith('_GUARD') ? '前置门禁未通过（禁止绕过）' : '当前状态不允许该操作',
      message: `${msg}。请刷新对象最新状态（row_version 与状态）后按允许的状态机边操作，页面不会提供绕过门禁的入口。`,
      canReloadVersion: true, keepInput: true, showRetry: false,
    }
  }
  if (up.includes('LOCKED')) {
    return {
      ...base, kind: 'conflict', tone: 'warning', title: '已发布版本锁定不可改名',
      message: `${msg}。智能体已有发布版本，名称已锁定；如需调整请以新版本说明或新智能体承接。`,
      canReloadVersion: true, keepInput: true,
    }
  }
  if (code === '12_030_SESSION' || code === '12_031_SESSION' || code === '12_032_SESSION') {
    const specific = code === '12_030_SESSION'
      ? { title: '公开会话凭证已失效（401 12_030_SESSION）', text: '公开会话不存在、访客 Cookie/Key 与当前浏览器身份不匹配或站点已变更。' }
      : code === '12_031_SESSION'
        ? { title: '客户会话身份已失效（401 12_031_SESSION）', text: '客户登录态、成员资格或所选企业上下文已变更，或会话不属于当前客户。' }
        : { title: '会话或上下文访问已失效（401 12_032_SESSION）', text: '会话归属校验未通过，或上下文原单因调岗、转交、撤权、版本更新已不再授权。' }
    return {
      ...base, kind: 'unauthorized', tone: 'warning', title: specific.title,
      message: `${specific.text}为保护数据安全，前端已隐藏当前会话内容并清空游标，不会自动重拉；请重新核验身份/权限后开启新会话。`,
      clearSessionView: true, keepInput: false, showRetry: false, autoRetry: false,
    }
  }
  if (status === 401 || up.includes('_SESSION')) {
    return {
      ...base, kind: 'unauthorized', tone: 'warning', title: '登录会话已失效或身份上下文已变更',
      message: `${msg}。为保护隐私已停止展示旧身份/旧企业会话内容，请重新登录或确认当前企业上下文。`,
      clearSessionView: true, keepInput: false, showRetry: false,
    }
  }
  if (status === 403) {
    return {
      ...base, kind: 'forbidden', tone: 'warning', title: '无权执行该操作（403）',
      message: `${msg}。请确认当前账号已被授予对应的 api.12.* 权限点；服务端逐对象鉴权为最终判定。`,
      keepInput: true, showRetry: false,
    }
  }
  if (status === 404 || up.includes('_HIDDEN')) {
    return {
      ...base, kind: 'not_found', tone: 'info', title: '记录不存在或不在您的可见范围内',
      message: `${msg}。请刷新列表查看当前有权限的对象（不泄露无权对象是否存在）。`,
      canReloadVersion: true, keepInput: true,
    }
  }
  if (status === 0 || up === 'NETWORK_ERROR' || up === 'ECONNABORTED' || up === 'UPSTREAM_UNAVAILABLE') {
    return {
      ...base, kind: 'network', tone: 'warning', title: '网络连接异常，请求结果未知',
      message: `${msg}。请勿更换幂等键重复提交；可使用同一幂等键重试（服务端去重），或先刷新列表核实是否已生效。`,
      showRetry: true, keepInput: true,
    }
  }
  return { ...base, message: msg, keepInput: true }
}

export function operationRetryAvailability(op: Record<string, unknown> | null | undefined, items: Array<Record<string, unknown>>, can: (perm: string) => boolean): { allowed: boolean; reason: string } {
  if (!op) return { allowed: false, reason: '未加载操作单' }
  if (op.state !== 'partial' && op.state !== 'failed') return { allowed: false, reason: '仅「部分成功（partial）」或「失败（failed）」状态的操作单可重试失败明细' }
  if (!can('api.12.009')) return { allowed: false, reason: '当前账号缺少 api.12.009（重试失败项）权限点' }
  if (!items.some((it) => it.state === 'failed')) return { allowed: false, reason: '当前没有可重试的失败明细项（failed）' }
  return { allowed: true, reason: '' }
}

export function isRegisteredSafeMethod(method: string): boolean {
  return REGISTERED_TOOL_METHODS.includes(method)
}
