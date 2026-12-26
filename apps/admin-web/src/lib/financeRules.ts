/**
 * B4-S1 应收与收款核销纯业务规则（REQ-06，UI-06-01～06，TECH §18，PRODUCT §11.2/§11.4）。
 * 约束：金额一律字符串/BigInt 最小单位运算（AGENTS §3 禁止 f32/f64）；与 crates/finance 实现逐条对齐。
 */
import { addDecimal, cmpDecimal, subDecimal, sumDecimals } from './decimal'
import { newUuid } from './ids'

export type FinResourceKey =
  | 'fin_period'
  | 'fin_plan'
  | 'fin_trigger'
  | 'fin_usage'
  | 'fin_receivable'
  | 'fin_ar_line'
  | 'fin_adjustment'
  | 'fin_dunning'
  | 'fin_bank_account'
  | 'fin_import'
  | 'fin_receipt'
  | 'fin_claim'
  | 'fin_allocation'
  | 'fin_allocation_line'
  | 'fin_account_profile'

export interface FinFilterSpec {
  type: 'uuid' | 'bool' | 'enum'
  values?: string[]
}

/** 与 crates/finance/src/query.rs filters 严格一致：不在白名单内的 query 参数会被后端拒绝（06_0xx_FILTER）。 */
export const FIN_RESOURCE_SPECS: Record<
  FinResourceKey,
  { kebab: string; listNo: string; detailNo: string; filters: Record<string, FinFilterSpec> }
> = {
  fin_period: {
    kebab: 'fin-period',
    listNo: '040',
    detailNo: '065',
    filters: {
      entity_id: { type: 'uuid' },
      approval_id: { type: 'uuid' },
      status: { type: 'enum', values: ['open', 'closed'] },
    },
  },
  fin_plan: {
    kebab: 'fin-plan',
    listNo: '041',
    detailNo: '066',
    filters: {
      contract_id: { type: 'uuid' },
      version_id: { type: 'uuid' },
      status: { type: 'enum', values: ['waiting', 'booked', 'cancelled'] },
    },
  },
  fin_trigger: {
    kebab: 'fin-trigger',
    listNo: '042',
    detailNo: '067',
    filters: { plan_id: { type: 'uuid' }, project_id: { type: 'uuid' } },
  },
  fin_usage: {
    kebab: 'fin-usage',
    listNo: '043',
    detailNo: '068',
    filters: { line_id: { type: 'uuid' }, proof_id: { type: 'uuid' } },
  },
  fin_receivable: {
    kebab: 'fin-receivable',
    listNo: '044',
    detailNo: '069',
    filters: {
      plan_id: { type: 'uuid' },
      period_id: { type: 'uuid' },
      status: { type: 'enum', values: ['unpaid', 'partial', 'settled', 'reversed'] },
    },
  },
  fin_ar_line: {
    kebab: 'fin-ar-line',
    listNo: '045',
    detailNo: '070',
    filters: { ar_id: { type: 'uuid' }, line_id: { type: 'uuid' } },
  },
  fin_adjustment: {
    kebab: 'fin-adjustment',
    listNo: '046',
    detailNo: '071',
    filters: { ar_line_id: { type: 'uuid' }, period_id: { type: 'uuid' } },
  },
  fin_dunning: {
    kebab: 'fin-dunning',
    listNo: '047',
    detailNo: '072',
    filters: { ar_id: { type: 'uuid' }, operator_id: { type: 'uuid' } },
  },
  fin_bank_account: {
    kebab: 'fin-bank-account',
    listNo: '048',
    detailNo: '073',
    filters: { entity_id: { type: 'uuid' }, active: { type: 'bool' } },
  },
  fin_import: {
    kebab: 'fin-import',
    listNo: '049',
    detailNo: '074',
    filters: {
      account_id: { type: 'uuid' },
      file_id: { type: 'uuid' },
      status: { type: 'enum', values: ['pending', 'running', 'failed', 'done'] },
    },
  },
  fin_receipt: {
    kebab: 'fin-receipt',
    listNo: '050',
    detailNo: '075',
    filters: {
      account_id: { type: 'uuid' },
      import_id: { type: 'uuid' },
      status: { type: 'enum', values: ['unclaimed', 'partial', 'claimed'] },
    },
  },
  fin_claim: {
    kebab: 'fin-claim',
    listNo: '051',
    detailNo: '076',
    filters: {
      receipt_id: { type: 'uuid' },
      customer_id: { type: 'uuid' },
      status: { type: 'enum', values: ['pending', 'approved', 'rejected', 'revoked'] },
    },
  },
  fin_allocation: {
    kebab: 'fin-allocation',
    listNo: '052',
    detailNo: '077',
    filters: { claim_id: { type: 'uuid' }, ar_id: { type: 'uuid' } },
  },
  fin_allocation_line: {
    kebab: 'fin-allocation-line',
    listNo: '053',
    detailNo: '078',
    filters: { allocation_id: { type: 'uuid' }, ar_line_id: { type: 'uuid' } },
  },
  fin_account_profile: {
    kebab: 'fin-account-profile',
    listNo: '064',
    detailNo: '089',
    filters: { account_id: { type: 'uuid' }, profile_id: { type: 'uuid' } },
  },
}

export type TagToneName = 'success' | 'warning' | 'danger' | 'processing' | 'info'
export interface FinStatusInfo {
  label: string
  tone: TagToneName
}

const STATUS_MAP: Record<string, Record<string, FinStatusInfo>> = {
  plan: {
    waiting: { label: '待触发', tone: 'warning' },
    booked: { label: '已入账', tone: 'success' },
    cancelled: { label: '已取消', tone: 'info' },
  },
  receivable: {
    unpaid: { label: '未核销', tone: 'warning' },
    partial: { label: '部分核销', tone: 'processing' },
    settled: { label: '已结清', tone: 'success' },
    reversed: { label: '已冲销', tone: 'info' },
  },
  period: {
    open: { label: '开放期', tone: 'success' },
    closed: { label: '已关闭', tone: 'info' },
  },
  import: {
    pending: { label: '待导入', tone: 'warning' },
    running: { label: '处理中', tone: 'processing' },
    failed: { label: '存在差异/失败', tone: 'danger' },
    done: { label: '已完成', tone: 'success' },
  },
  receipt: {
    unclaimed: { label: '未认领', tone: 'warning' },
    partial: { label: '部分认领', tone: 'processing' },
    claimed: { label: '已认领', tone: 'success' },
  },
  claim: {
    pending: { label: '待核实', tone: 'warning' },
    approved: { label: '已核实', tone: 'success' },
    rejected: { label: '已驳回', tone: 'danger' },
    revoked: { label: '已撤销', tone: 'info' },
  },
  adjustment: {
    reduction: { label: '调减', tone: 'warning' },
    price_change: { label: '价格变更', tone: 'processing' },
    defer: { label: '延期', tone: 'info' },
    bad_debt: { label: '坏账', tone: 'danger' },
  },
}

export function finStatusMeta(kind: string, value: unknown): FinStatusInfo {
  if (kind === 'active') {
    return value === true || value === 'true' ? { label: '启用中', tone: 'success' } : { label: '已停用', tone: 'info' }
  }
  const key = String(value ?? '')
  return STATUS_MAP[kind]?.[key] ?? { label: key || '—', tone: 'info' }
}

export const TRIGGER_TYPES: Array<{ value: string; label: string }> = [
  { value: 'effective', label: '合同生效（effective）' },
  { value: 'fixed_date', label: '固定日期（fixed_date）' },
  { value: 'project_node', label: '项目节点（project_node）' },
  { value: 'recurring_service', label: '周期服务（recurring_service）' },
  { value: 'usage', label: '按量计费（usage）' },
]

export function triggerTypeLabel(value: unknown): string {
  const v = String(value ?? '')
  return TRIGGER_TYPES.find((t) => t.value === v)?.label ?? (v || '—')
}

export const ADJUSTMENT_KINDS: Array<{ value: string; label: string; hint: string }> = [
  { value: 'reduction', label: '调减', hint: 'delta 非 0（调减未收余额通常填负数），开放期间且需审批' },
  { value: 'price_change', label: '价格变更', hint: 'delta 非 0（正增负减），开放期间且需审批' },
  { value: 'defer', label: '延期', hint: 'delta 固定为 0，new_due 须晚于当前到期日' },
  { value: 'bad_debt', label: '坏账处理', hint: 'delta 固定为 0，仅作坏账标识与审批留痕' },
]

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

export function isUuid(value: unknown): value is string {
  return typeof value === 'string' && UUID_RE.test(value.trim())
}

export function isDateText(value: unknown): value is string {
  if (typeof value !== 'string' || !/^\d{4}-\d{2}-\d{2}$/.test(value.trim())) return false
  const s = value.trim()
  const [y, m, d] = s.split('-').map((x) => Number(x))
  const dt = new Date(Date.UTC(y, m - 1, d))
  return dt.getUTCFullYear() === y && dt.getUTCMonth() === m - 1 && dt.getUTCDate() === d
}

export function toIsoDateTime(value: string): string | null {
  const trimmed = value.trim()
  if (!trimmed) return null
  const normalized = /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}/.test(trimmed) ? trimmed.replace(' ', 'T') : trimmed
  const dt = new Date(normalized)
  return Number.isNaN(dt.getTime()) ? null : dt.toISOString()
}

export function nowLocalPickerText(date: Date = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`
}

export function formatBeijingTime(value: unknown): string {
  if (value === null || value === undefined || value === '') return '—'
  const dt = new Date(String(value))
  if (Number.isNaN(dt.getTime())) return String(value)
  return new Intl.DateTimeFormat('zh-CN', {
    timeZone: 'Asia/Shanghai',
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(dt)
}

/** 金额解析为最小单位（分）的 BigInt；仅接受最多 2 位小数的十进制字符串。 */
export function parseMinor(input: unknown): bigint | null {
  if (typeof input !== 'string') return null
  const raw = input.trim()
  if (!/^-?\d+(\.\d{1,2})?$/.test(raw)) return null
  const neg = raw.startsWith('-')
  const unsigned = neg ? raw.slice(1) : raw
  const [intPart, fracPart = ''] = unsigned.split('.')
  if (intPart.length > 18) return null
  const cents = BigInt(intPart) * 100n + BigInt(fracPart.padEnd(2, '0'))
  return neg ? -cents : cents
}

export function isDecimalScale(input: unknown, scale: number): boolean {
  if (typeof input !== 'string') return false
  const re = new RegExp(`^\\d{1,14}(\\.\\d{1,${scale}})?$`)
  return re.test(input.trim()) && !/^0+(\.0+)?$/.test(input.trim())
}

export function isFloatingPricing(pricing: unknown): boolean {
  const p = strOrEmpty(pricing).trim()
  const lower = p.toLowerCase()
  return p.includes('按次') || p.includes('按人天') || lower === 'metered' || lower === 'man_day' || lower === 'time'
}

export function beijingToday(now: Date = new Date()): string {
  const parts = new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Shanghai', year: 'numeric', month: '2-digit', day: '2-digit' }).formatToParts(now)
  const get = (t: string) => parts.find((p) => p.type === t)?.value || ''
  return `${get('year')}-${get('month')}-${get('day')}`
}

export function daysSinceDate(dateText: string, todayText: string): number {
  const [y1, m1, d1] = dateText.slice(0, 10).split('-').map(Number)
  const [y2, m2, d2] = todayText.slice(0, 10).split('-').map(Number)
  return Math.round((Date.UTC(y2, m2 - 1, d2) - Date.UTC(y1, m1 - 1, d1)) / 86_400_000)
}

/** 账户引用展示：服务端默认返回 ********1234（掩码），无完整字段权限时前端仅展示 •••• 1234。 */
export function accountRefView(raw: unknown): { text: string; masked: boolean } {
  const s = strOrEmpty(raw)
  if (!s) return { text: '—', masked: false }
  const m = /^[\*•]+(\d{4})$/.exec(s)
  if (m) return { text: `•••• ${m[1]}`, masked: true }
  if (s.includes('*') || s.includes('•')) return { text: s, masked: true }
  return { text: s, masked: false }
}

export function previewAdjustment(
  line: Record<string, unknown>,
  ar: Record<string, unknown>,
  deltaInput: string,
): { lineAfter: string; arAfter: string; outstandingAfter: string; belowAllocated: boolean } {
  const delta = parseMinor(deltaInput) === null ? '0.00' : normalizeMoney(deltaInput)
  const lineBase = addDecimal(strOrEmpty(line.amount) || '0', strOrEmpty(line.adjustment) || '0')
  const arBase = addDecimal(strOrEmpty(ar.original_amount) || '0', strOrEmpty(ar.adjustment) || '0')
  const lineAfter = addDecimal(lineBase, delta)
  const arAfter = addDecimal(arBase, delta)
  const allocated = strOrEmpty(ar.allocated) || '0'
  const outstandingAfter = subDecimal(arAfter, allocated)
  return {
    lineAfter,
    arAfter,
    outstandingAfter,
    belowAllocated: cmpDecimal(outstandingAfter, '0') < 0,
  }
}

/** D-019 / API-06-008 跨合同判据：客户预收（claim.contract_id 为空）核销到任意合同均属跨合同。 */
export function uiCrossContract(claimContractId: string | null | undefined, targetContractIds: Array<string | null | undefined>): boolean {
  if (!claimContractId) return true
  return targetContractIds.some((c) => c !== claimContractId)
}

export function minorToMoney(minor: bigint): string {
  const neg = minor < 0n
  const abs = (neg ? -minor : minor).toString().padStart(3, '0')
  const intPart = abs.slice(0, -2)
  const frac = abs.slice(-2)
  return `${neg && minor !== 0n ? '-' : ''}${intPart}.${frac}`
}

export function normalizeMoney(input: string): string {
  const m = parseMinor(input)
  return m === null ? input.trim() : minorToMoney(m)
}

export function isPositiveMoney(input: unknown): boolean {
  const m = parseMinor(input)
  return m !== null && m > 0n
}

export function isNonNegativeMoney(input: unknown): boolean {
  const m = parseMinor(input)
  return m !== null && m >= 0n
}

export function strOrEmpty(value: unknown): string {
  return value === null || value === undefined ? '' : String(value)
}

export function textOrDash(value: unknown): string {
  return value === null || value === undefined || value === '' ? '—' : String(value)
}

/**
 * 幂等会话（PRODUCT §11.2.3.2）：
 * - 弹窗打开/批次发起时生成一次；
 * - 网络超时/5xx 等结果未知错误保留原键重试；
 * - 明确收到 4xx 业务拒绝后，用户修改表单或显式重试视为新意图轮换键（避免 KEY_CONFLICT）。
 */
export class IdempotencySession {
  private currentKey: string
  private readonly factory: () => string

  constructor(factory: () => string = newUuid) {
    this.factory = factory
    this.currentKey = factory()
  }

  get key(): string {
    return this.currentKey
  }

  rotate(): string {
    this.currentKey = this.factory()
    return this.currentKey
  }

  noteOutcome(err?: unknown): void {
    if (!err) {
      this.rotate()
      return
    }
    const status = (err as { status?: unknown } | null | undefined)?.status
    if (typeof status === 'number' && status >= 400 && status < 500) this.rotate()
  }
}

export function defaultRequiredKeysText(triggerType: string, fixedOn = ''): string {
  switch (triggerType) {
    case 'effective':
      return 'contract.effective'
    case 'fixed_date':
      return fixedOn ? `date:${fixedOn}` : ''
    case 'recurring_service':
      return 'cycle.due'
    case 'usage':
      return 'usage'
    default:
      return ''
  }
}

export function parseRequiredKeys(text: string): string[] {
  const out: string[] = []
  const seen = new Set<string>()
  for (const part of text.split(/[,，\s\n]+/)) {
    const k = part.trim()
    if (k && !seen.has(k)) {
      if (k.length <= 80) {
        seen.add(k)
        out.push(k)
      }
    }
  }
  return out
}

export interface InstallmentDraft {
  installment: string
  amount: string
  trigger_type: string
  term_days: string
  required_keys: string
  fixed_on: string
  period_start: string
  period_end: string
  currency: string
}

export function emptyInstallment(installmentNo: number, currency = 'CNY'): InstallmentDraft {
  return {
    installment: String(installmentNo),
    amount: '',
    trigger_type: 'fixed_date',
    term_days: '30',
    required_keys: '',
    fixed_on: '',
    period_start: '',
    period_end: '',
    currency,
  }
}

export interface CreatePlanItemBody {
  installment: number
  amount: string
  trigger_type: string
  term_days: number
  conditions: Record<string, unknown>
  currency?: string
}

export interface CreatePlanBody {
  version_id: string
  owner_id: string
  installments: CreatePlanItemBody[]
  contract_id?: string
}

export interface ValidationResult<T> {
  ok: boolean
  errors: Record<string, string>
  itemErrors: Array<Record<string, string>>
  warnings: string[]
  body: T | null
}

export function validateCreatePlan(
  draft: { version_id: string; contract_id?: string; owner_id: string; installments: InstallmentDraft[] },
  options: { fixedTotal?: string | null } = {},
): ValidationResult<CreatePlanBody> {
  const errors: Record<string, string> = {}
  const itemErrors: Array<Record<string, string>> = draft.installments.map(() => ({}))
  const warnings: string[] = []

  if (!isUuid(draft.version_id)) errors.version_id = '合同版本 ID 须为合法 UUID'
  if (!isUuid(draft.owner_id)) errors.owner_id = '负责人员工 ID 须为合法 UUID'
  if (draft.contract_id && !isUuid(draft.contract_id)) errors.contract_id = '合同 ID 须为合法 UUID'
  if (draft.installments.length === 0) errors.installments = '分期计划不可为空'

  const seenNo = new Set<number>()
  const amounts: string[] = []
  draft.installments.forEach((row, idx) => {
    const ie = itemErrors[idx]
    if (!/^[1-9]\d*$/.test(row.installment.trim())) {
      ie.installment = '期次须为正整数（JSON 整数类型）'
    } else {
      const n = Number(row.installment.trim())
      if (seenNo.has(n)) ie.installment = '同一计划内期次不可重复（06_001_PLAN_CONFLICT）'
      seenNo.add(n)
    }
    if (!isNonNegativeMoney(row.amount)) {
      ie.amount = '金额须为最多 2 位小数的非负数'
    } else {
      amounts.push(normalizeMoney(row.amount))
    }
    if (!TRIGGER_TYPES.some((t) => t.value === row.trigger_type)) {
      ie.trigger_type = '触发方式不在正式五类范围'
    }
    const td = row.term_days.trim()
    if (!/^\d+$/.test(td) || Number(td) > 3650) {
      ie.term_days = '账期天数须为 0～3650 的整数'
    }
    const keys = parseRequiredKeys(row.required_keys)
    if (row.trigger_type === 'project_node' && keys.length === 0) {
      ie.required_keys = '项目节点触发须填写必要条件键（required_keys）'
    }
    if (row.required_keys.split(/[,，\s\n]+/).some((k) => k.trim().length > 80)) {
      ie.required_keys = '单个条件键长度不能超过 80 字符'
    }
    if (row.trigger_type === 'fixed_date' && !isDateText(row.fixed_on)) {
      ie.fixed_on = '固定日期触发须填写合法日期（YYYY-MM-DD）'
    }
    if (row.trigger_type === 'recurring_service') {
      if (!isDateText(row.period_start) || !isDateText(row.period_end)) {
        ie.period = '周期服务触发须填写合法的服务开始与结束日期'
      } else if (row.period_end < row.period_start) {
        ie.period = '周期结束日期不能早于开始日期'
      }
    }
  })

  const total = draft.installments.every((_, i) => !itemErrors[i].amount) ? sumDecimals(amounts) : '0'
  if (options.fixedTotal && !itemErrors.some((e) => e.amount)) {
    if (cmpDecimal(total, options.fixedTotal) !== 0) {
      errors.installments = `计划合计 ${total} 与非浮动合同项合计 ${options.fixedTotal} 不一致（06_001_PLAN_SUM）`
    }
  } else if (options.fixedTotal == null && !itemErrors.some((e) => e.amount)) {
    warnings.push('未获取到非浮动合同项精确合计：提交时由服务端校验计划合计（不符返回 06_001_PLAN_SUM）。')
  }

  const ok = Object.keys(errors).length === 0 && itemErrors.every((e) => Object.keys(e).length === 0)
  if (!ok) return { ok: false, errors, itemErrors, warnings, body: null }

  const body: CreatePlanBody = {
    version_id: draft.version_id.trim(),
    owner_id: draft.owner_id.trim(),
    installments: draft.installments.map((row) => {
      const keys = parseRequiredKeys(row.required_keys)
      let conditions: Record<string, unknown>
      if (row.trigger_type === 'fixed_date') {
        conditions = { ...(keys.length ? { required_keys: keys } : {}), fixed_on: row.fixed_on }
      } else if (row.trigger_type === 'recurring_service') {
        conditions = { ...(keys.length ? { required_keys: keys } : {}), period_start: row.period_start, period_end: row.period_end }
      } else {
        conditions = keys.length ? { required_keys: keys } : {}
      }
      const item: CreatePlanItemBody = {
        installment: Number(row.installment.trim()),
        amount: normalizeMoney(row.amount),
        trigger_type: row.trigger_type,
        term_days: Number(row.term_days.trim()),
        conditions,
      }
      if (row.currency && row.currency.trim()) item.currency = row.currency.trim().toUpperCase()
      return item
    }),
  }
  if (draft.contract_id && draft.contract_id.trim()) body.contract_id = draft.contract_id.trim()
  return { ok: true, errors, itemErrors, warnings, body }
}

/** UI-06-01 批量操作边界（PRODUCT §11.3：批量入账同合同同币种且金额一致，批量取消同状态；异构批次拒绝执行）。 */
export function checkBatchPlanAction(
  action: 'book' | 'cancel',
  rows: Array<{ id?: string; status?: unknown; contract_id?: unknown; currency?: unknown; amount?: unknown }>,
): { ok: boolean; reason: string } {
  if (rows.length === 0) return { ok: false, reason: '请先勾选至少一条计划' }
  if (action === 'book') {
    const notWaiting = rows.filter((r) => r.status !== 'waiting')
    if (notWaiting.length > 0) {
      return { ok: false, reason: `批量入账仅支持待触发（waiting）计划，越界项：${notWaiting.map((r) => strOrEmpty(r.id).slice(0, 8)).join('、')}` }
    }
    const contracts = new Set(rows.map((r) => strOrEmpty(r.contract_id)))
    if (contracts.size !== 1 || contracts.has('')) {
      return { ok: false, reason: '批量入账要求同一合同（contract_id 不一致或缺失），异构批次拒绝执行' }
    }
    const currencies = new Set(rows.map((r) => strOrEmpty(r.currency)))
    if (currencies.size !== 1 || currencies.has('')) {
      return { ok: false, reason: '批量入账要求同一币种（currency 不一致或缺失）' }
    }
    const amounts = new Set(rows.map((r) => strOrEmpty(r.amount)))
    if (amounts.size !== 1 || amounts.has('')) {
      return { ok: false, reason: '批量入账要求各期计划金额一致（amount 不一致），异构批次请逐条办理' }
    }
    return { ok: true, reason: '' }
  }
  const statuses = new Set(rows.map((r) => strOrEmpty(r.status)))
  if (statuses.size !== 1) {
    return { ok: false, reason: '批量取消要求同一来源状态（当前勾选包含多种状态），异构批次拒绝执行' }
  }
  if (!statuses.has('waiting')) {
    return { ok: false, reason: '取消边 SM0602-1-A02 仅允许从待触发（waiting）流转，当前批次状态不满足' }
  }
  return { ok: true, reason: '' }
}

export interface UsageDraft {
  line_id: string
  batch_no: string
  quantity: string
  unit_price: string
  confirmed_at: string
  proof_id: string
}

export function validateUsageDraft(draft: UsageDraft): ValidationResult<{
  line_id: string
  batch_no: string
  quantity: string
  unit_price: string
  confirmed_at: string
  proof_id: string
}> {
  const errors: Record<string, string> = {}
  if (!isUuid(draft.line_id)) errors.line_id = '合同项 ID（line_id）须为合法 UUID'
  const batch = draft.batch_no.trim()
  if (!batch || batch.length > 48) errors.batch_no = '批次号长度须为 1～48 字符'
  const qtyRaw = draft.quantity.trim()
  if (!isDecimalScale(qtyRaw, 6)) {
    errors.quantity = '数量须为大于 0、最多 6 位小数的十进制数（(20,6)）'
  }
  if (!isDecimalScale(draft.unit_price, 6)) {
    errors.unit_price = '单价须为大于 0、最多 6 位小数的十进制数（(20,6)）'
  }
  const warnings: string[] = []
  if (isDecimalScale(draft.unit_price, 6)) {
    const frac = draft.unit_price.trim().split('.')[1] || ''
    if (/[^0]/.test(frac.slice(2))) {
      warnings.push('单价小数超过 2 位：服务端落库单价 unit_price 会舍入到分（金额按四舍五入到分计算）。')
    }
  }
  const iso = toIsoDateTime(draft.confirmed_at)
  if (!iso) {
    errors.confirmed_at = '确认时间须为合法日期时间'
  } else {
    // 与后端一致：不得晚于当前时间 + 10 分钟容差
    if (new Date(iso).getTime() > Date.now() + 10 * 60 * 1000) {
      errors.confirmed_at = '确认时间不能超过服务端当前时间 10 分钟以上'
    }
  }
  if (!isUuid(draft.proof_id)) errors.proof_id = '请上传凭证文件或填写本人已上传的就绪文件 ID（proof_id）'
  const ok = Object.keys(errors).length === 0
  return {
    ok,
    errors,
    itemErrors: [],
    warnings,
    body: ok
      ? {
          line_id: draft.line_id.trim(),
          batch_no: batch,
          quantity: qtyRaw,
          unit_price: draft.unit_price.trim(),
          confirmed_at: iso as string,
          proof_id: draft.proof_id.trim(),
        }
      : null,
  }
}

export type AdjustmentKind = 'reduction' | 'price_change' | 'defer' | 'bad_debt'

export interface AdjustmentDraft {
  kind: AdjustmentKind
  delta: string
  new_due: string
  cause: string
  period_id: string
  approval_id: string
  evidence_ids?: string[]
}

export function validateAdjustmentDraft(
  draft: AdjustmentDraft,
  ctx: { outstanding?: string; dueOn?: string } = {},
): ValidationResult<{
  kind: string
  delta: string
  new_due?: string
  cause: string
  period_id: string
  approval_id: string
  evidence_ids?: string[]
}> {
  const errors: Record<string, string> = {}
  if (!ADJUSTMENT_KINDS.some((k) => k.value === draft.kind)) errors.kind = '调整类型非法'
  let deltaOut = '0.00'
  if (draft.kind === 'reduction' || draft.kind === 'price_change') {
    if (parseMinor(draft.delta) === null || parseMinor(draft.delta) === 0n) {
      errors.delta = '调减/价格变更的差额 delta 须为非零、最多 2 位小数的金额'
    } else {
      deltaOut = normalizeMoney(draft.delta)
      if (ctx.outstanding && cmpDecimal(addDecimal(ctx.outstanding, deltaOut), '0') < 0) {
        errors.delta = `调整后未收余额不能小于 0（当前未收 ${ctx.outstanding}）`
      }
    }
  } else {
    deltaOut = '0.00'
  }
  let newDue: string | undefined
  if (draft.kind === 'defer') {
    if (!isDateText(draft.new_due)) {
      errors.new_due = '延期必须填写新到期日（YYYY-MM-DD）'
    } else {
      newDue = draft.new_due
      if (ctx.dueOn && newDue <= ctx.dueOn) {
        errors.new_due = `新到期日须晚于当前到期日（${ctx.dueOn}）`
      }
    }
  }
  const cause = draft.cause.trim()
  if (!cause || cause.length > 500) errors.cause = '调整原因长度须为 1～500 字符'
  if (!isUuid(draft.period_id)) errors.period_id = '请选择有效的开放记账期间（period_id）'
  if (!isUuid(draft.approval_id)) errors.approval_id = '调整必须携带已通过审批单 ID（approval_id）'

  const evidence = (draft.evidence_ids || []).map((x) => x.trim()).filter(Boolean)
  for (const e of evidence) {
    if (!isUuid(e)) errors.evidence_ids = `凭证文件 ID 格式非法：${e}`
  }

  const ok = Object.keys(errors).length === 0
  const body = ok
    ? {
        kind: draft.kind,
        delta: deltaOut,
        ...(newDue ? { new_due: newDue } : {}),
        cause,
        period_id: draft.period_id.trim(),
        approval_id: draft.approval_id.trim(),
        ...(evidence.length > 0 ? { evidence_ids: evidence } : {}),
      }
    : null
  return { ok, errors, itemErrors: [], warnings: [], body }
}

export interface DunningDraft {
  contacted_at: string
  note: string
  promised_amount: string
  promised_on: string
  next_at: string
}

export function validateDunningDraft(draft: DunningDraft): ValidationResult<{
  contacted_at: string
  note: string
  promised_amount?: string
  promised_on?: string
  next_at?: string
}> {
  const errors: Record<string, string> = {}
  const contacted = toIsoDateTime(draft.contacted_at)
  if (!contacted) errors.contacted_at = '跟进时间须为合法日期时间'
  const note = draft.note.trim()
  if (!note || note.length > 2000) errors.note = '跟进纪要长度须为 1～2000 字符'
  const hasAmount = draft.promised_amount.trim().length > 0
  if (hasAmount && !isPositiveMoney(draft.promised_amount)) {
    errors.promised_amount = '承诺回款金额须为大于 0、最多 2 位小数的金额'
  }
  if (draft.promised_on.trim() && !isDateText(draft.promised_on)) {
    errors.promised_on = '承诺日期格式须为 YYYY-MM-DD'
  }
  let nextIso: string | null = null
  if (draft.next_at.trim()) {
    nextIso = toIsoDateTime(draft.next_at)
    if (!nextIso) errors.next_at = '下次跟进时间格式非法'
  }
  const ok = Object.keys(errors).length === 0
  return {
    ok,
    errors,
    itemErrors: [],
    warnings: [],
    body: ok
      ? {
          contacted_at: contacted as string,
          note,
          ...(hasAmount ? { promised_amount: normalizeMoney(draft.promised_amount) } : {}),
          ...(draft.promised_on.trim() ? { promised_on: draft.promised_on.trim() } : {}),
          ...(nextIso ? { next_at: nextIso } : {}),
        }
      : null,
  }
}

export function parsePeriodDraft(draft: { entity_id: string; starts_on: string; ends_on: string }): ValidationResult<{
  entity_id: string
  starts_on: string
  ends_on: string
}> {
  const errors: Record<string, string> = {}
  if (!isUuid(draft.entity_id)) errors.entity_id = '主体 ID 须为合法 UUID'
  if (!isDateText(draft.starts_on)) errors.starts_on = '开始日期须为合法 YYYY-MM-DD'
  if (!isDateText(draft.ends_on)) errors.ends_on = '结束日期须为合法 YYYY-MM-DD'
  if (isDateText(draft.starts_on) && isDateText(draft.ends_on) && draft.ends_on < draft.starts_on) {
    errors.ends_on = '结束日期不得早于开始日期'
  }
  const ok = Object.keys(errors).length === 0
  return {
    ok,
    errors,
    itemErrors: [],
    warnings: [],
    body: ok ? { entity_id: draft.entity_id.trim(), starts_on: draft.starts_on, ends_on: draft.ends_on } : null,
  }
}

/** CSV 单行解析（支持双引号包裹与 "" 转义），与服务端 parse_bank_csv 模板对齐。 */
export function parseCsvLine(line: string): string[] {
  const out: string[] = []
  let cur = ''
  let inQuotes = false
  for (let i = 0; i < line.length; i += 1) {
    const ch = line[i]
    if (inQuotes) {
      if (ch === '"') {
        if (line[i + 1] === '"') {
          cur += '"'
          i += 1
        } else {
          inQuotes = false
        }
      } else {
        cur += ch
      }
    } else if (ch === '"') {
      inQuotes = true
    } else if (ch === ',') {
      out.push(cur)
      cur = ''
    } else {
      cur += ch
    }
  }
  out.push(cur)
  return out.map((s) => s.trim())
}

export interface CsvPrecheckRow {
  lineNo: number
  tradeNo: string
  payer: string
  amount: string
  currency: string
  errors: string[]
}

export interface CsvClientPrecheck {
  ok: boolean
  message: string
  totalRows: number
  acceptedGuess: number
  rejectedGuess: number
  rows: CsvPrecheckRow[]
}

export function precheckBankCsvClient(text: string, accountCurrency = ''): CsvClientPrecheck {
  const clean = text.replace(/^﻿/, '')
  const lines = clean.split(/\r?\n/).filter((l) => l.trim().length > 0)
  if (lines.length === 0) {
    return { ok: false, message: '文件为空或缺少表头', totalRows: 0, acceptedGuess: 0, rejectedGuess: 0, rows: [] }
  }
  const headers = parseCsvLine(lines[0]).map((h) => h.toLowerCase().replace(/\s+/g, ''))
  const findIdx = (names: string[]) =>
    headers.findIndex((h) => names.some((n) => h === n.toLowerCase() || h.includes(n.toLowerCase())))
  const idxDate = findIdx(['交易日期', '交易时间', '到账时间', 'received_at', 'trade_date', 'date'])
  const idxTrade = findIdx(['交易号', '交易流水号', '流水号', 'trade_no', 'serial'])
  const idxPayer = findIdx(['付款方', '付款人', 'payer'])
  const idxAmount = findIdx(['金额', 'amount'])
  const idxCurrency = findIdx(['币种', 'currency'])
  if ([idxDate, idxTrade, idxPayer, idxAmount, idxCurrency].some((i) => i < 0)) {
    return {
      ok: false,
      message: '文件列不匹配标准模板（需包含交易日期、交易号、付款方、金额、币种）',
      totalRows: 0,
      acceptedGuess: 0,
      rejectedGuess: 0,
      rows: [],
    }
  }
  const seen = new Set<string>()
  const rows: CsvPrecheckRow[] = lines.slice(1).map((line, i) => {
    const cols = parseCsvLine(line)
    const cell = (idx: number) => (idx >= 0 && idx < cols.length ? cols[idx] : '')
    const tradeNo = cell(idxTrade)
    const payer = cell(idxPayer)
    const amountRaw = cell(idxAmount)
    const currency = cell(idxCurrency).toUpperCase()
    const dateRaw = cell(idxDate)
    const errors: string[] = []
    if (!/^\d{4}-\d{2}-\d{2}([ T]\d{2}:\d{2}(:\d{2})?)?$/.test(dateRaw) || !isDateText(dateRaw.slice(0, 10))) {
      errors.push('交易日期格式错误')
    }
    if (!payer) errors.push('付款方为空')
    if (!isPositiveMoney(amountRaw)) errors.push('金额非正或格式错误（须正数、最多 2 位小数）')
    if (accountCurrency && currency !== accountCurrency.toUpperCase()) errors.push('币种与账户不符')
    if (tradeNo) {
      if (seen.has(tradeNo)) errors.push('文件内交易号重复')
      seen.add(tradeNo)
    }
    return { lineNo: i + 2, tradeNo, payer, amount: amountRaw, currency, errors }
  })
  const rejectedGuess = rows.filter((r) => r.errors.length > 0).length
  const acceptedGuess = rows.length - rejectedGuess
  return {
    ok: true,
    message: '本地预检仅做格式预览；重复交易号（库内）与开放期间归属以服务端预检为准',
    totalRows: rows.length,
    acceptedGuess,
    rejectedGuess,
    rows,
  }
}

export interface ClaimDraft {
  customer_id: string
  contract_id: string
  amount: string
  proof_id: string
  proxyChecked?: boolean
}

export function payerDiffersFromCustomer(payer: string, customerName: string): boolean {
  return payer.trim().toLowerCase() !== customerName.trim().toLowerCase()
}

export function receiptFundSummary(
  receiptAmount: string,
  claims: Array<Record<string, unknown>>,
): { approved: string; pending: string; remaining: string; occupied: string } {
  const baseAmount = isNonNegativeMoney(receiptAmount) ? normalizeMoney(receiptAmount) : '0.00'
  const approved = sumDecimals(
    claims.filter((c) => c.status === 'approved').map((c) => strOrEmpty(c.amount) || '0'),
  )
  const pending = sumDecimals(
    claims.filter((c) => c.status === 'pending').map((c) => strOrEmpty(c.amount) || '0'),
  )
  const occupied = addDecimal(approved, pending)
  const rawRemaining = subDecimal(baseAmount, occupied)
  const remaining = cmpDecimal(rawRemaining, '0') < 0 ? '0.00' : rawRemaining
  return { approved, pending, remaining, occupied }
}

export function validateClaimDraft(
  draft: ClaimDraft,
  ctx: { payer: string; customerName?: string; receiptAmount?: string; remainingClaimable?: string },
): ValidationResult<{ customer_id: string; contract_id?: string; amount: string; proof_id?: string }> {
  const errors: Record<string, string> = {}
  if (!isUuid(draft.customer_id)) errors.customer_id = '请选择或输入合法的客户 ID（customer_id）'
  if (draft.contract_id.trim() && !isUuid(draft.contract_id)) errors.contract_id = '合同 ID 格式非法（留空表示客户预收）'
  if (!isPositiveMoney(draft.amount)) {
    errors.amount = '认领金额须为大于 0、最多 2 位小数的金额'
  } else if (ctx.remainingClaimable !== undefined && cmpDecimal(normalizeMoney(draft.amount), ctx.remainingClaimable) > 0) {
    errors.amount = `认领金额超过剩余可申请额（当前剩余可申请 ${ctx.remainingClaimable}，已扣除待核实与已核实占用）`
  } else if (ctx.receiptAmount && cmpDecimal(normalizeMoney(draft.amount), ctx.receiptAmount) > 0) {
    errors.amount = `认领金额不能超过到账金额（${ctx.receiptAmount}）`
  }
  const knownName = ctx.customerName !== undefined && ctx.customerName !== ''
  const isProxy = (knownName ? payerDiffersFromCustomer(ctx.payer, ctx.customerName || '') : false) || Boolean(draft.proxyChecked)
  if (isProxy && !draft.proof_id.trim()) {
    errors.proof_id = '付款方与客户名称不一致（代付），必须上传关系证明（06_007_PAYER_PROOF）'
  }
  if (draft.proof_id.trim() && !isUuid(draft.proof_id)) errors.proof_id = '关系证明文件 ID 须为合法 UUID'

  const ok = Object.keys(errors).length === 0
  return {
    ok,
    errors,
    itemErrors: [],
    warnings: knownName
      ? []
      : ['未获取客户名称（可能无客户台账读取权限）：如付款方与客户名称不一致，后端将要求关系证明（06_007_PAYER_PROOF）。'],
    body: ok
      ? {
          customer_id: draft.customer_id.trim(),
          ...(draft.contract_id.trim() ? { contract_id: draft.contract_id.trim() } : {}),
          amount: normalizeMoney(draft.amount),
          ...(draft.proof_id.trim() ? { proof_id: draft.proof_id.trim() } : {}),
        }
      : null,
  }
}

export function claimAvailableText(claim: Record<string, unknown>): string {
  const amount = strOrEmpty(claim.amount) || '0'
  const allocated = strOrEmpty(claim.allocated) || '0'
  const refunded = strOrEmpty(claim.refunded) || '0'
  const frozen = strOrEmpty(claim.frozen) || '0'
  return subDecimal(subDecimal(subDecimal(amount, allocated), refunded), frozen)
}

export interface AllocationItemInput {
  ar_id: string
  amount: string
  contract_id?: string | null
  currency?: string
  outstanding?: string
}

export function computeCrossContract(
  claimId: string,
  claimRowVersion: number,
  claimContractId: string | null | undefined,
  targetContractIds: Array<string | null | undefined>,
): {
  cross: boolean
  customerAdvance: boolean
  binding: { resource: string; action: string; object_id: string; source_version: number } | null
} {
  // D-019：客户预收（claim.contract_id 为空）核销到任意合同均属跨合同，强制 cross_contract 审批。
  const cross = !claimContractId || targetContractIds.some((c) => c !== claimContractId)
  return {
    cross,
    customerAdvance: !claimContractId,
    binding: cross
      ? { resource: 'fin_allocation', action: 'cross_contract', object_id: claimId, source_version: claimRowVersion }
      : null,
  }
}

export function validateAllocationDraft(input: {
  mode: 'auto' | 'manual'
  claimId: string
  claimRowVersion: number
  claimContractId?: string | null
  claimCurrency?: string
  claimAvailable: string
  amount: string
  period_id: string
  items: AllocationItemInput[]
  approval_id?: string
}): ValidationResult<{
  period_id: string
  amount: string
  items?: Array<{ ar_id: string; amount: string }>
  approval_id?: string
}> {
  const errors: Record<string, string> = {}
  if (!isPositiveMoney(input.amount)) {
    errors.amount = '核销金额须为大于 0、最多 2 位小数的金额'
  } else if (cmpDecimal(normalizeMoney(input.amount), input.claimAvailable) > 0) {
    errors.amount = `核销金额超过认领可用余额（可用 ${input.claimAvailable}）`
  }
  if (!isUuid(input.period_id)) errors.period_id = '请选择有效的开放记账期间（period_id）'

  const safeItems = Array.isArray(input.items) ? input.items : []
  const itemErrors: Array<Record<string, string>> = safeItems.map(() => ({}))
  let bodyItems: Array<{ ar_id: string; amount: string }> | undefined
  if (input.mode === 'manual') {
    if (safeItems.length === 0) {
      errors.items = '手工分摊须至少指定一条应收明细（如需自动分摊请切换模式）'
    }
    const seenArIds = new Set<string>()
    safeItems.forEach((item, idx) => {
      const ie = itemErrors[idx]
      if (!isUuid(item.ar_id)) ie.ar_id = '应收 ID 非法'
      else if (seenArIds.has(item.ar_id)) ie.ar_id = '同一应收单不可重复出现（一个 ar_id 在 items 中只能合并为一项）'
      seenArIds.add(item.ar_id)
      if (!isPositiveMoney(item.amount)) {
        ie.amount = '明细金额须大于 0（最多 2 位小数）'
      } else {
        if (item.outstanding !== undefined && cmpDecimal(normalizeMoney(item.amount), item.outstanding) > 0) {
          ie.amount = `超过该应收未收余额（${item.outstanding}）`
        }
      }
      if (item.currency && input.claimCurrency && item.currency.toUpperCase() !== input.claimCurrency.toUpperCase()) {
        ie.currency = `币种（${item.currency}）与认领币种（${input.claimCurrency}）不一致`
      }
    })
    if (isPositiveMoney(input.amount) && safeItems.length > 0 && safeItems.every((_, i) => !itemErrors[i].amount)) {
      const sum = sumDecimals(safeItems.map((i) => normalizeMoney(i.amount)))
      if (cmpDecimal(sum, normalizeMoney(input.amount)) !== 0) {
        errors.items = `手工分摊明细合计（${sum}）须严格等于本次核销总额（${normalizeMoney(input.amount)}）`
      }
    }
    bodyItems = safeItems.map((i) => ({ ar_id: i.ar_id, amount: normalizeMoney(i.amount) }))
  }

  const targetContractIds =
    input.mode === 'manual'
      ? safeItems.map((i) => i.contract_id)
      : input.claimContractId
        ? [input.claimContractId]
        : []
  const crossInfo = computeCrossContract(input.claimId, input.claimRowVersion, input.claimContractId, targetContractIds)
  const approval = (input.approval_id || '').trim()
  if (crossInfo.cross) {
    if (!isUuid(approval)) {
      errors.approval_id = '跨合同抵扣（含客户预收）须填写已通过审批单 ID（approval_id，绑定 action=cross_contract）'
    }
  } else if (approval && !isUuid(approval)) {
    errors.approval_id = '审批单 ID 格式非法'
  }

  const ok = Object.keys(errors).length === 0 && itemErrors.every((e) => Object.keys(e).length === 0)
  const body = ok
    ? {
        period_id: input.period_id.trim(),
        amount: normalizeMoney(input.amount),
        ...(input.mode === 'manual' && bodyItems ? { items: bodyItems } : {}),
        ...(crossInfo.cross && approval ? { approval_id: approval } : {}),
      }
    : null
  return { ok, errors, itemErrors, warnings: [], body }
}

export function validateReverseDraft(
  input: { amount: string; period_id: string; approval_id: string; reason: string },
  ctx: { origAmount: string; alreadyReversed: string },
): ValidationResult<{ amount: string; period_id: string; approval_id: string; reason: string }> {
  const errors: Record<string, string> = {}
  const remaining = subDecimal(ctx.origAmount, ctx.alreadyReversed)
  if (!isPositiveMoney(input.amount)) {
    errors.amount = '冲回金额须为大于 0、最多 2 位小数的金额'
  } else if (cmpDecimal(normalizeMoney(input.amount), remaining) > 0) {
    errors.amount = `累计冲回不能超过原核销剩余可冲金额（剩余 ${remaining}）`
  }
  if (!isUuid(input.period_id)) errors.period_id = '记账期间须为合法 UUID（须为同主体开放期间）'
  if (!isUuid(input.approval_id)) errors.approval_id = '反核销必须填写已通过审批单 ID（action=reverse）'
  const reason = input.reason.trim()
  if (!reason || reason.length > 500) errors.reason = '冲回原因长度须为 1～500 字符'
  const ok = Object.keys(errors).length === 0
  return {
    ok,
    errors,
    itemErrors: [],
    warnings: [],
    body: ok
      ? { amount: normalizeMoney(input.amount), period_id: input.period_id.trim(), approval_id: input.approval_id.trim(), reason }
      : null,
  }
}

export function isOriginalPositiveAllocation(row: Record<string, unknown>): boolean {
  return !row.original_id && cmpDecimal(strOrEmpty(row.amount) || '0', '0') > 0
}

export type AllocationKindCode = 'positive' | 'reversal' | 'other'

export function allocationKind(row: Record<string, unknown>): AllocationKindCode {
  const amount = strOrEmpty(row.amount) || '0'
  if (!row.original_id && cmpDecimal(amount, '0') > 0) return 'positive'
  if (row.original_id && cmpDecimal(amount, '0') < 0) return 'reversal'
  return 'other'
}

/** SM0613-1 反核销派生态：R==0 有效，0<R<P 部分冲回，R>=P 全冲回（按已加载台账精确计算并说明范围）。 */
export function reversalDerivedState(
  positiveRow: Record<string, unknown>,
  ledgerRows: Array<Record<string, unknown>>,
): { state: 'valid' | 'partial' | 'reversed'; reversedAmount: string } {
  const id = strOrEmpty(positiveRow.id)
  const origAmount = strOrEmpty(positiveRow.amount) || '0'
  const negatives = ledgerRows
    .filter((r) => strOrEmpty(r.original_id) === id && id !== '' && cmpDecimal(strOrEmpty(r.amount) || '0', '0') < 0)
    .map((r) => {
      const m = strOrEmpty(r.amount) || '0'
      return m.startsWith('-') ? m.slice(1) : m
    })
  const reversedAmount = negatives.length ? sumDecimals(negatives) : '0'
  const cmp = cmpDecimal(reversedAmount, origAmount)
  return {
    state: cmp >= 0 ? 'reversed' : cmpDecimal(reversedAmount, '0') > 0 ? 'partial' : 'valid',
    reversedAmount,
  }
}

/** 最早到期（已按 due_on 升序传入）依次填充，单项不超未收余额，合计不超总额；纯 BigInt 分运算。 */
export function computeDueFirstAllocations(
  rows: Array<{ id: string; outstanding: string }>,
  totalText: string,
): Record<string, string> {
  const out: Record<string, string> = {}
  const totalMinor = parseMinor(totalText)
  if (totalMinor === null || totalMinor <= 0n) {
    for (const r of rows) out[r.id] = '0.00'
    return out
  }
  let remaining = totalMinor
  for (const r of rows) {
    const cap = parseMinor(r.outstanding) ?? 0n
    const positiveCap = cap > 0n ? cap : 0n
    const take = remaining < positiveCap ? remaining : positiveCap
    out[r.id] = minorToMoney(take)
    remaining -= take
  }
  return out
}

export function parseEvidenceIdsInput(text: string): string[] {
  return text
    .split(/[,，\s\n]+/)
    .map((s) => s.trim())
    .filter(Boolean)
}

export function evidenceIdsError(text: string): string {
  for (const id of parseEvidenceIdsInput(text)) {
    if (!isUuid(id)) return `文件 ID 不是合法 UUID：${id}`
  }
  return ''
}
