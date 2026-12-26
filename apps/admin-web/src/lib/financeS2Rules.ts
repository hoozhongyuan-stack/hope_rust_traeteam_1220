/**
 * B4-S2 退款与开票纯业务规则（REQ-06，UI-06-07/UI-06-08，TECH §19，PRODUCT §11）。
 * 与 crates/finance/src/{refund,invoice,query,state}.rs 在 b4/backend-s2（d1c329f）的实现严格对齐。
 * 金额/税额/比例一律使用 BigInt 最小货币单位（分）或字符串十进制，禁止 f32/f64。
 */
import { parseScaled, percentToRatio } from './decimal'
import { isUuid, parseMinor, minorToMoney, type FinFilterSpec } from './financeRules'

export type FinS2ResourceKey =
  | 'fin_refund'
  | 'fin_refund_payment'
  | 'fin_bill_request'
  | 'fin_bill_item'
  | 'fin_invoice'
  | 'fin_invoice_line'

export type FinS2Spec = {
  kebab: string
  listNo: string
  detailNo: string
  filters: Record<string, FinFilterSpec>
}

/** 与 crates/finance/src/query.rs S2 六张表的 filters 与 list_no/detail_no 严格一致。 */
export const FIN_S2_RESOURCE_SPECS: Record<FinS2ResourceKey, FinS2Spec> = {
  fin_refund: {
    kebab: 'fin-refund',
    listNo: '054',
    detailNo: '079',
    filters: {
      claim_id: { type: 'uuid' },
      contract_id: { type: 'uuid' },
      status: { type: 'enum', values: ['pending', 'ready', 'checking', 'failed', 'success', 'cancelled'] },
    },
  },
  fin_refund_payment: {
    kebab: 'fin-refund-payment',
    listNo: '055',
    detailNo: '080',
    filters: {
      refund_id: { type: 'uuid' },
      account_id: { type: 'uuid' },
      status: { type: 'enum', values: ['pending', 'unknown', 'failed', 'success'] },
    },
  },
  fin_bill_request: {
    kebab: 'fin-bill-request',
    listNo: '056',
    detailNo: '081',
    filters: {
      entity_id: { type: 'uuid' },
      customer_id: { type: 'uuid' },
      status: { type: 'enum', values: ['pending', 'ready', 'issued', 'delivered', 'rejected', 'cancelled'] },
    },
  },
  fin_bill_item: {
    kebab: 'fin-bill-item',
    listNo: '057',
    detailNo: '082',
    filters: {
      request_id: { type: 'uuid' },
      line_id: { type: 'uuid' },
    },
  },
  fin_invoice: {
    kebab: 'fin-invoice',
    listNo: '058',
    detailNo: '083',
    filters: {
      request_id: { type: 'uuid' },
      entity_id: { type: 'uuid' },
      status: { type: 'enum', values: ['valid', 'partial', 'reversed', 'void'] },
    },
  },
  fin_invoice_line: {
    kebab: 'fin-invoice-line',
    listNo: '059',
    detailNo: '084',
    filters: {
      invoice_id: { type: 'uuid' },
      item_id: { type: 'uuid' },
    },
  },
}

export type TagType = 'success' | 'warning' | 'info' | 'primary' | 'danger'

export interface S2StatusMeta {
  label: string
  type: TagType
}

const S2_STATUS_MAP: Record<string, Record<string, S2StatusMeta>> = {
  refund: {
    pending: { label: '待批准', type: 'warning' },
    ready: { label: '待支付', type: 'primary' },
    checking: { label: '付款核查中（冻结）', type: 'warning' },
    failed: { label: '付款失败', type: 'danger' },
    success: { label: '已退款', type: 'success' },
    cancelled: { label: '已取消', type: 'info' },
  },
  refund_payment: {
    pending: { label: '待核实', type: 'warning' },
    unknown: { label: '结果未知（防重付锁定）', type: 'danger' },
    failed: { label: '确认未付/失败', type: 'info' },
    success: { label: '付款成功', type: 'success' },
  },
  payment_result: {
    success: { label: '已支付成功（success）', type: 'success' },
    unknown: { label: '结果未知（unknown）', type: 'warning' },
    failed: { label: '确认未付（failed）', type: 'danger' },
  },
  bill_request: {
    pending: { label: '待审核', type: 'warning' },
    ready: { label: '待开票', type: 'primary' },
    issued: { label: '已开票（未交付）', type: 'warning' },
    delivered: { label: '已交付', type: 'success' },
    rejected: { label: '已驳回', type: 'danger' },
    cancelled: { label: '已撤销', type: 'info' },
  },
  invoice: {
    valid: { label: '有效', type: 'success' },
    partial: { label: '部分红冲', type: 'warning' },
    reversed: { label: '全额红冲', type: 'danger' },
    void: { label: '已作废', type: 'info' },
  },
  invoice_kind: {
    vat_special: { label: '增值税专用发票', type: 'primary' },
    vat_normal: { label: '增值税普通发票', type: 'success' },
  },
  invoice_side: {
    positive: { label: '正票（蓝字）', type: 'primary' },
    red: { label: '红票（红字）', type: 'danger' },
  },
  basis_kind: {
    effective: { label: '先票后款/合同生效口径（effective）', type: 'primary' },
    receivable: { label: '应收口径（receivable）', type: 'success' },
    allocation: { label: '分摊口径（allocation）', type: 'info' },
  },
  audit_result: {
    success: { label: '成功', type: 'success' },
    denied: { label: '拒绝', type: 'warning' },
    failed: { label: '失败', type: 'danger' },
    error: { label: '异常', type: 'danger' },
    ok: { label: '成功', type: 'success' },
  },
}

export function finS2StatusMeta(kind: string, value: unknown): S2StatusMeta {
  const key = String(value ?? '').trim()
  if (!key) return { label: '—', type: 'info' }
  return S2_STATUS_MAP[kind]?.[key] ?? { label: key, type: 'info' }
}

export function finS2StatusLabel(kind: string, value: unknown): string {
  return finS2StatusMeta(kind, value).label
}

/** 票种中文短标签（正式受控码 vat_special/vat_normal，未知码原样回显不伪造）。 */
export function finInvoiceKindLabel(value: unknown): string {
  const key = String(value ?? '').trim()
  if (!key) return '—'
  if (key === 'vat_special') return '专用发票'
  if (key === 'vat_normal') return '普通发票'
  return key
}

export type CanResourceAction = (resource: string, action: string) => boolean

export interface SmActionSpec {
  code: string
  label: string
  shortLabel: string
  fromStates: string[]
  /** required = 须新审批单 approval_id（validate_approval_422）；prior = 沿用原批准依据（可留空由服务端自动沿用）。 */
  approvalMode: 'required' | 'prior'
  danger?: boolean
  summary: string
}

export const REFUND_ACTION_SPECS: SmActionSpec[] = [
  {
    code: 'sm0615-1-a01',
    label: '批准退款',
    shortLabel: '批准',
    fromStates: ['pending'],
    approvalMode: 'required',
    summary: 'SM0615-1-A01 pending → ready。批准后进入待支付；认领预收冻结保留至付款成功结算或取消解冻。',
  },
  {
    code: 'sm0615-1-a04',
    label: '重办（恢复待支付）',
    shortLabel: '重办',
    fromStates: ['failed'],
    approvalMode: 'prior',
    summary: 'SM0615-1-A04 failed → ready。须无未决付款尝试；沿用原申请已批准审批依据，重新开放付款登记。',
  },
  {
    code: 'sm0615-1-a06',
    label: '取消退款并解冻',
    shortLabel: '取消并解冻',
    fromStates: ['pending'],
    approvalMode: 'required',
    danger: true,
    summary: 'SM0615-1-A06 pending → cancelled（解冻）。须无未决付款尝试；同事务释放认领冻结额并留审计痕迹。',
  },
  {
    code: 'sm0615-1-a07',
    label: '取消退款并解冻',
    shortLabel: '取消并解冻',
    fromStates: ['ready'],
    approvalMode: 'required',
    danger: true,
    summary: 'SM0615-1-A07 ready → cancelled（解冻）。须无未决付款尝试；同事务释放认领冻结额并留审计痕迹。',
  },
  {
    code: 'sm0615-1-a08',
    label: '取消退款并解冻',
    shortLabel: '取消并解冻',
    fromStates: ['failed'],
    approvalMode: 'required',
    danger: true,
    summary: 'SM0615-1-A08 failed → cancelled（解冻）。须无未决付款尝试；同事务释放认领冻结额并留审计痕迹。',
  },
]

export const BILL_REQUEST_ACTION_SPECS: SmActionSpec[] = [
  {
    code: 'sm0617-1-a01',
    label: '批准开票申请',
    shortLabel: '批准',
    fromStates: ['pending'],
    approvalMode: 'required',
    summary: 'SM0617-1-A01 pending → ready。服务端复核占用额/额度与先票后款依据后消费审批，申请进入待开票池。',
  },
  {
    code: 'sm0617-1-a04',
    label: '驳回申请',
    shortLabel: '驳回',
    fromStates: ['pending'],
    approvalMode: 'required',
    danger: true,
    summary: 'SM0617-1-A04 pending → rejected。消费审批并释放本单明细占用（reserved 归零）；申请人不得自审。',
  },
  {
    code: 'sm0617-1-a02',
    label: '确认开齐',
    shortLabel: '确认开齐',
    fromStates: ['ready'],
    approvalMode: 'prior',
    summary: 'SM0617-1-A02 ready → issued。沿用原批准依据；每个明细已登记有效正票 gross 合计须等于申请额，随后预留占用清零。',
  },
  {
    code: 'sm0617-1-a03',
    label: '交付客户',
    shortLabel: '交付',
    fromStates: ['issued'],
    approvalMode: 'prior',
    summary: 'SM0617-1-A03 issued → delivered。沿用原批准依据；写入交付时间与交付记录，非作废票据对获授权客户可见。',
  },
  {
    code: 'sm0617-1-a05',
    label: '撤销申请（释放占用）',
    shortLabel: '撤销',
    fromStates: ['pending'],
    approvalMode: 'prior',
    danger: true,
    summary: 'SM0617-1-A05 pending → cancelled。沿用原批准依据或凭据核验；释放预留占用，已有非作废发票不可撤销。',
  },
  {
    code: 'sm0617-1-a06',
    label: '撤销申请（释放占用）',
    shortLabel: '撤销',
    fromStates: ['ready'],
    approvalMode: 'prior',
    danger: true,
    summary: 'SM0617-1-A06 ready → cancelled。沿用原批准依据；释放预留占用，已有非作废发票不可撤销。',
  },
]

export function actionsForStatus(specs: SmActionSpec[], status: string, resource: string, can: CanResourceAction): SmActionSpec[] {
  return specs.filter((s) => s.fromStates.includes(status) && can(resource, s.code))
}

export function refundActionsFor(status: string, can: CanResourceAction): SmActionSpec[] {
  return actionsForStatus(REFUND_ACTION_SPECS, status, 'fin_refund', can)
}

export function billRequestActionsFor(status: string, can: CanResourceAction): SmActionSpec[] {
  return actionsForStatus(BILL_REQUEST_ACTION_SPECS, status, 'fin_bill_request', can)
}

/** 正票：ready 且具备 fin_invoice:create；红票：ready/issued/delivered 且具备 fin_invoice:create 且存在原票。 */
export function canRegisterInvoice(reqStatus: string, mode: 'positive' | 'red', can: CanResourceAction): { ok: boolean; reason: string } {
  if (!can('fin_invoice', 'create')) {
    return { ok: false, reason: '当前账号无发票登记权限（fin_invoice:create，API-06-013）。' }
  }
  if (mode === 'red') {
    return ['ready', 'issued', 'delivered'].includes(reqStatus)
      ? { ok: true, reason: '' }
      : { ok: false, reason: `申请当前状态 ${finS2StatusLabel('bill_request', reqStatus)} 不可登记红票（须 ready/issued/delivered）。` }
  }
  return reqStatus === 'ready'
    ? { ok: true, reason: '' }
    : { ok: false, reason: `申请当前状态 ${finS2StatusLabel('bill_request', reqStatus)} 不可登记正票（须 ready 待开票）。` }
}

/** 作废票据（SM0619-1-A08）：仅当前状态为 valid 且具备 fin_invoice:sm0619-1-a08（默认财务主管）可操作。 */
export function canVoidInvoice(invoiceStatus: string, can: CanResourceAction): { ok: boolean; reason: string } {
  if (!can('fin_invoice', 'sm0619-1-a08')) {
    return { ok: false, reason: '当前账号无票据作废权限（sm0619-1-a08 默认仅财务主管/复核角色持有）。' }
  }
  if (invoiceStatus !== 'valid') {
    return { ok: false, reason: `票据当前状态为 ${finS2StatusLabel('invoice', invoiceStatus)}，SM0619-1-A08 仅允许作废当前 valid 状态票据（partial/reversed 原票不直接作废）。` }
  }
  return { ok: true, reason: '' }
}

// ---------------------------------------------------------------------------
// 退款冻结/解冻与付款防重付（BigInt 分定点）
// ---------------------------------------------------------------------------

export type MoneyRow = Record<string, unknown>

/** 认领可用余额 = amount - allocated - refunded - frozen（全部 BigInt 分运算）。 */
export function claimAvailableMinor(row: MoneyRow): bigint | null {
  const a = parseMinor(String(row.amount ?? ''))
  const al = parseMinor(String(row.allocated ?? '0'))
  const r = parseMinor(String(row.refunded ?? '0'))
  const f = parseMinor(String(row.frozen ?? '0'))
  if (a === null || al === null || r === null || f === null) return null
  return a - al - r - f
}

/** 退款单是否仍占用认领冻结额（未成功且未取消的未完成退款占用 frozen）。 */
export function refundHoldsClaimFrozen(status: string): boolean {
  return ['pending', 'ready', 'checking', 'failed'].includes(status)
}

/** 冻结/解冻语义说明（后端通过申请冻结、取消 a06/a07/a08 释放解冻、011 核查冻结实现，无独立 freeze 路由）。 */
export function refundFreezeSummary(status: string): string {
  if (status === 'checking') return '付款核查冻结中：退款单处于 checking（核查期间无取消边），未决尝试锁定禁止重付。'
  if (refundHoldsClaimFrozen(status)) return `预收冻结占用中：本单在 ${finS2StatusLabel('refund', status)} 状态下占用认领冻结额；取消并解冻（a06/a07/a08）释放。`
  if (status === 'success') return '冻结已结算：付款成功后冻结额已转入认领已退额（refunded）。'
  if (status === 'cancelled') return '冻结已解除：退款已取消并解冻，原冻结额已释放回认领可退余额。'
  return '冻结状态以服务端认领 frozen 字段为准。'
}

export interface PaymentDraftLike {
  attempt: number | string
  result: string
  amount: string
}

export interface PaymentDialogModel {
  mode: 'create' | 'verify' | 'blocked'
  attempt: number
  lockAttempt: boolean
  activePayment: MoneyRow | null
  resultOptions: string[]
  notice: string
  blockReason: string
}

/** 防重付模型：存在 pending/unknown 未决尝试时进入核实模式并锁定原 attempt。 */
export function buildPaymentDialogModel(refundStatus: string, payments: MoneyRow[]): PaymentDialogModel {
  const sorted = [...payments].sort((a, b) => Number(a.attempt ?? 0) - Number(b.attempt ?? 0))
  const maxAttempt = sorted.reduce((m, p) => Math.max(m, Number(p.attempt) || 0), 0)
  const active = sorted.find((p) => p.status === 'pending' || p.status === 'unknown') ?? null
  if (active) {
    const isUnknown = active.status === 'unknown'
    const att = Number(active.attempt) || 1
    return {
      mode: 'verify',
      attempt: att,
      lockAttempt: true,
      activePayment: active,
      resultOptions: isUnknown ? ['success', 'failed'] : ['success', 'failed', 'unknown'],
      notice:
        `原流水核实完成前不能再次付款（当前 attempt=${att}，流水标识 ${String(active.reference || '—')}，` +
        `尝试状态 ${finS2StatusLabel('refund_payment', active.status)}）。请使用同一 attempt 提交核实结果；` +
        `改用新 attempt 将被服务端拒绝（HTTP 409）。`,
      blockReason: '',
    }
  }
  if (refundStatus === 'ready') {
    return {
      mode: 'create',
      attempt: maxAttempt + 1,
      lockAttempt: false,
      activePayment: null,
      resultOptions: ['success', 'unknown', 'failed'],
      notice: '本次为新的付款尝试登记（result=success 立即确认付款成功；unknown 进入核查冻结；failed 需凭据或流水标识）。',
      blockReason: '',
    }
  }
  if (refundStatus === 'failed') {
    return {
      mode: 'blocked',
      attempt: maxAttempt + 1,
      lockAttempt: false,
      activePayment: null,
      resultOptions: [],
      notice: '',
      blockReason: '退款当前为「付款失败」（failed），须先执行「重办」（sm0615-1-a04，failed→ready）恢复待支付后再登记新尝试。',
    }
  }
  return {
    mode: 'blocked',
    attempt: maxAttempt + 1,
    lockAttempt: false,
    activePayment: null,
    resultOptions: [],
    notice: '',
    blockReason: `退款当前状态为「${finS2StatusLabel('refund', refundStatus)}」，仅 ready 待支付状态或已有未决尝试时可登记/核实付款。`,
  }
}

export interface PaymentValidation {
  fieldErrors: Record<string, string>
  /** 硬格式错误：阻止提交。 */
  hasBlockingError: boolean
  /** 要素缺失提示（可提交由服务端返回 06_011_PAYMENT_PROOF 422 并在字段上标红）。 */
  missingHints: string[]
}

export function validatePaymentDraft(draft: PaymentDraftLike, refundAmount: string): PaymentValidation {
  const fieldErrors: Record<string, string> = {}
  const missingHints: string[] = []
  let hasBlockingError = false

  const attemptStr = String(draft.attempt).trim()
  if (!/^\d+$/.test(attemptStr) || Number(attemptStr) < 1) {
    fieldErrors.attempt = 'attempt 须为大于 0 的整数'
    hasBlockingError = true
  }
  if (!['success', 'unknown', 'failed'].includes(draft.result)) {
    fieldErrors.result = 'result 仅支持 success / unknown / failed'
    hasBlockingError = true
  }
  const amountMinor = parseMinor(String(draft.amount))
  if (amountMinor === null) {
    fieldErrors.amount = '金额须为合法非负十进制数（最多 2 位小数）'
    hasBlockingError = true
  } else if (amountMinor < 0n) {
    fieldErrors.amount = '金额不得为负数'
    hasBlockingError = true
  }

  if (draft.result === 'success') {
    const target = parseMinor(refundAmount)
    if (amountMinor !== null && target !== null && amountMinor !== target) {
      fieldErrors.amount = '成功付款额须与退款申请等额'
      missingHints.push('成功付款额与退款申请不等额（提交后服务端将返回 422 06_011_PAYMENT_PROOF）')
    }
  }

  return { fieldErrors, hasBlockingError, missingHints }
}

export interface PaymentMissingCheck {
  field: 'paid_at' | 'proof_id' | 'period_id' | 'reference' | 'account_id'
  message: string
}

/** 计算提交后可能触发 422 06_011_PAYMENT_PROOF 的缺失要素（不阻止提交，供标红与提示）。 */
export function findMissingPaymentElements(input: {
  result: string
  account_id: string
  paid_at: string
  proof_id: string
  period_id: string
  reference: string
}): PaymentMissingCheck[] {
  const out: PaymentMissingCheck[] = []
  if (!isUuid(input.account_id.trim())) {
    out.push({ field: 'account_id', message: '付款账户须为合法账户 UUID' })
  }
  if (input.result === 'success') {
    if (!input.paid_at.trim()) out.push({ field: 'paid_at', message: '成功付款须提供实际支付时间' })
    if (!input.proof_id.trim()) out.push({ field: 'proof_id', message: '成功付款须提供付款凭据' })
    if (!input.period_id.trim()) out.push({ field: 'period_id', message: '成功付款须提供开放记账期间' })
  }
  if (input.result === 'failed' && !input.proof_id.trim() && !input.reference.trim()) {
    out.push({ field: 'reference', message: '确认未付须提供凭据或付款流水标识' })
  }
  return out
}

export function isConflictCode(code: string): boolean {
  return [
    '06_011_UNKNOWN_LOCKED',
    '06_011_PAYMENT_BUSY',
    '06_013_TAX_SUM',
    '06_012_INVOICE_LIMIT',
    '06_010_REFUND_LIMIT',
    'KEY_CONFLICT',
  ].includes(code)
}

export function isUnknownLockConflict(code: string, status: number): boolean {
  return status === 409 && (code === '06_011_UNKNOWN_LOCKED' || code === '06_011_PAYMENT_BUSY')
}

/** 异 attempt 409 防重付提示（保留服务端原始信息，并明确“核实完成前不能再次付款”口径）。 */
export function unknownLockConflictText(serverMessage: string, attempt: number | string): string {
  return `核实完成前不能再次付款（原流水核实中，异 attempt=${attempt} 被服务端拒绝，HTTP 409）：${serverMessage || '禁止重付'}。请核实原流水（同 attempt 提交 success 或 failed）后再处理。`
}

// ---------------------------------------------------------------------------
// 开票：价税分离/合并、BigInt 勾稽、红冲累计与原票对照、额度
// ---------------------------------------------------------------------------

/** 字符串百分数（如 '13' 或 '6.5'）转 0..1 比例字符串（'0.13'、'0.065'），非法返回 null。 */
export function percentInputToRatio(percentInput: string): string | null {
  const trimmed = percentInput.trim()
  if (!trimmed || !/^-?\d+(\.\d+)?$/.test(trimmed)) return null
  const fracLen = trimmed.includes('.') ? trimmed.split('.')[1].length : 0
  if (fracLen > 6) return null
  const ratioText = percentToRatio(trimmed)
  const p = parseScaled(ratioText)
  if (!p || p.units < 0n || p.units > 10n ** BigInt(p.scale)) return null
  return ratioText
}

export function ratioInputToPercent(ratioText: string): string {
  const p = parseScaled(ratioText.trim())
  if (!p) return ''
  const units = p.scale >= 2 ? p.units : p.units * 10n ** BigInt(2 - p.scale)
  const scale = p.scale > 2 ? p.scale - 2 : 0
  const neg = units < 0n
  const abs = (neg ? -units : units).toString()
  if (scale === 0) return `${neg ? '-' : ''}${abs}`
  const padded = abs.padStart(scale + 1, '0')
  const intPart = padded.slice(0, -scale)
  const fracPart = padded.slice(-scale).replace(/0+$/, '')
  return `${neg ? '-' : ''}${intPart}${fracPart ? `.${fracPart}` : ''}`
}

function roundHalfUpDivSigned(num: bigint, den: bigint): bigint {
  if (den <= 0n) throw new Error('除数须为正整数')
  const neg = num < 0n
  const abs = neg ? -num : num
  let q = abs / den
  const r = abs % den
  if (r * 2n >= den) q += 1n
  return neg ? -q : q
}

export interface TaxSplitInput {
  /** 以价税合计 gross 为基准（含税拆分），或以不含税 net 为基准（不含税加成）。 */
  base: 'gross' | 'net'
  amount: string
  taxRatePercent: string
}

/** 价税计算（BigInt 分）：保证每行 net + tax === gross 严格成立，舍入到分（HalfUp）。 */
export function splitTax(input: TaxSplitInput): { net: string; tax: string; gross: string } | null {
  const ratioText = percentInputToRatio(input.taxRatePercent)
  if (!ratioText) return null
  const p = parseScaled(ratioText)
  const cents = parseMinor(input.amount)
  if (!p || cents === null || cents < 0n) return null
  const pow = 10n ** BigInt(p.scale)
  if (input.base === 'gross') {
    const grossCents = cents
    const netCents = roundHalfUpDivSigned((grossCents * pow), pow + p.units)
    const taxCents = grossCents - netCents
    return { net: minorToMoney(netCents), tax: minorToMoney(taxCents), gross: minorToMoney(grossCents) }
  }
  const netCents = cents
  const taxCents = roundHalfUpDivSigned(netCents * p.units, pow)
  const grossCents = netCents + taxCents
  return { net: minorToMoney(netCents), tax: minorToMoney(taxCents), gross: minorToMoney(grossCents) }
}

export interface InvoiceLineForm {
  item_id: string
  description: string
  taxRatePercent: string
  net: string
  tax: string
  gross: string
}

export interface InvoiceTotals {
  net: string
  tax: string
  gross: string
  validMoney: boolean
}

export function sumLineTotals(lines: Array<{ net: string; tax: string; gross: string }>): InvoiceTotals {
  let net = 0n
  let tax = 0n
  let gross = 0n
  for (const l of lines) {
    const n = parseMinor(String(l.net))
    const t = parseMinor(String(l.tax))
    const g = parseMinor(String(l.gross))
    if (n === null || t === null || g === null) return { net: '', tax: '', gross: '', validMoney: false }
    net += n
    tax += t
    gross += g
  }
  return { net: minorToMoney(net), tax: minorToMoney(tax), gross: minorToMoney(gross), validMoney: true }
}

export interface InvoiceLineCheck {
  rowErrors: Record<number, string[]>
  topErrors: string[]
  totals: InvoiceTotals
  diff: { net: string; tax: string; gross: string }
  canSubmit: boolean
  warnings: string[]
}

/**
 * 价税与额度预检（对应服务端 06_013_TAX_SUM 409、06_013_RED_EXCESS 422、INVALID_FIELD 422）。
 * 缺项/勾稽不一致标红字段并列出差异；允许提交由服务端复核或仅作预检阻断均可（由页面决定）。
 */
export function checkInvoiceLines(
  lines: InvoiceLineForm[],
  top: { net: string; tax: string; gross: string },
  options: {
    isRed: boolean
    items?: Array<{ id: string; amount: string; reserved: string; line_id?: string }>
  },
): InvoiceLineCheck {
  const { isRed, items = [] } = options
  const rowErrors: Record<number, string[]> = {}
  const topErrors: string[] = []
  const warnings: string[] = []
  const seen = new Set<string>()
  const itemMap = new Map(items.map((it) => [it.id, it]))

  lines.forEach((l, idx) => {
    const errs: string[] = []
    const itemId = l.item_id.trim()
    if (!isUuid(itemId)) {
      errs.push('item_id 须为开票申请明细 ID（UUID）')
    } else if (seen.has(itemId)) {
      errs.push('同一发票内 item_id 不得重复')
    } else {
      seen.add(itemId)
    }
    const desc = l.description.trim()
    if (!desc || desc.length > 180) errs.push('明细描述必填且长度 1～180 字')
    const ratio = percentInputToRatio(l.taxRatePercent)
    if (!ratio) errs.push('税率须为 0～100 之间的百分数（如 13 表示 13%，对应比例 0.13）')
    const n = parseMinor(l.net)
    const t = parseMinor(l.tax)
    const g = parseMinor(l.gross)
    if (n === null || t === null || g === null) {
      errs.push('net / tax / gross 须为合法十进制金额（最多 2 位小数）')
    } else {
      if (n + t !== g) {
        errs.push(`06_013_TAX_SUM：本行 net+tax（${minorToMoney(n + t)}）不等于 gross（${minorToMoney(g)}）`)
      }
      if (isRed) {
        if (n >= 0n || t >= 0n || g >= 0n) errs.push('红票行 net / tax / gross 须均为负数（可用正数输入后点“转为负数”）')
      } else if (n < 0n || t < 0n || g <= 0n) {
        errs.push('正票行要求 net/tax 非负且 gross 大于 0')
      }
      if (itemId && itemMap.has(itemId)) {
        const item = itemMap.get(itemId)!
        const limit = parseMinor(isRed ? '0' : item.amount)
        if (!isRed && limit !== null && g > limit) {
          warnings.push(`第 ${idx + 1} 行价税合计 ${minorToMoney(g)} 超过该明细申请额 ${item.amount}（服务端将校验额度）`)
        }
      }
    }
    if (errs.length) rowErrors[idx] = errs
  })

  if (!lines.length) topErrors.push('发票明细不能为空（至少一行）')

  const totals = sumLineTotals(lines)
  let diffNet = '0.00'
  let diffTax = '0.00'
  let diffGross = '0.00'
  const topN = parseMinor(top.net)
  const topT = parseMinor(top.tax)
  const topG = parseMinor(top.gross)
  if (topN === null || topT === null || topG === null) {
    topErrors.push('票面 net / tax / gross 须为合法金额')
  } else {
    if (topN + topT !== topG) {
      topErrors.push(`票面勾稽不符：net（${top.net}）+ tax（${top.tax}）= ${minorToMoney(topN + topT)} ≠ gross（${top.gross}）`)
    }
    if (isRed && (topN >= 0n || topT >= 0n || topG >= 0n)) {
      topErrors.push('红票票面 net / tax / gross 须均为负数')
    }
    if (!isRed && (topN < 0n || topT < 0n || topG <= 0n)) {
      topErrors.push('正票票面须满足 net/tax ≥ 0 且 gross > 0')
    }
    if (totals.validMoney) {
      const dn = BigInt(parseMinor(totals.net)!) - topN
      const dt = BigInt(parseMinor(totals.tax)!) - topT
      const dg = BigInt(parseMinor(totals.gross)!) - topG
      diffNet = minorToMoney(dn)
      diffTax = minorToMoney(dt)
      diffGross = minorToMoney(dg)
      if (dn !== 0n || dt !== 0n || dg !== 0n) {
        topErrors.push(
          `06_013_TAX_SUM 明细合计与票面不一致：明细合计 net=${totals.net} / tax=${totals.tax} / gross=${totals.gross}，` +
            `与票面差值（明细-票面）net=${diffNet} / tax=${diffTax} / gross=${diffGross}（服务端将返回 409）`,
        )
      }
    }
  }

  return {
    rowErrors,
    topErrors,
    totals,
    diff: { net: diffNet, tax: diffTax, gross: diffGross },
    canSubmit: Object.keys(rowErrors).length === 0 && topErrors.length === 0 && lines.length > 0,
    warnings,
  }
}

/** 正数输入转红票负数、负数保持（BigInt 分）。 */
export function toNegativeMoney(input: string): string {
  const m = parseMinor(input)
  if (m === null) return ''
  return minorToMoney(m > 0n ? -m : m)
}

export function absMoneyText(input: string): string {
  const m = parseMinor(input)
  if (m === null) return '—'
  return minorToMoney(m < 0n ? -m : m)
}

export interface OriginalComparisonRow {
  item_id: string
  line_id?: string
  description: string
  origNet: string
  origTax: string
  origGross: string
  redUsedNet: string
  redUsedTax: string
  redUsedGross: string
  remainNet: string
  remainTax: string
  remainGross: string
}

/** 按原票明细 item_id 统计有效（非 void）红票已冲金额与剩余可红冲额度（绝对值，BigInt 分）。 */
export function buildOriginalComparison(
  origLines: Array<{ item_id: string; line_id?: string; description: string; net: string; tax: string; gross: string }>,
  effectiveRedLines: Array<{ item_id: string; net: string; tax: string; gross: string }>,
): OriginalComparisonRow[] {
  const used = new Map<string, [bigint, bigint, bigint]>()
  for (const r of effectiveRedLines) {
    const n = parseMinor(r.net)
    const t = parseMinor(r.tax)
    const g = parseMinor(r.gross)
    if (n === null || t === null || g === null) continue
    const prev = used.get(r.item_id) || [0n, 0n, 0n]
    used.set(r.item_id, [prev[0] + (n < 0n ? -n : n), prev[1] + (t < 0n ? -t : t), prev[2] + (g < 0n ? -g : g)])
  }
  return origLines.map((l) => {
    const on = parseMinor(l.net) ?? 0n
    const ot = parseMinor(l.tax) ?? 0n
    const og = parseMinor(l.gross) ?? 0n
    const u = used.get(l.item_id) || [0n, 0n, 0n]
    const abs = (v: bigint) => (v < 0n ? -v : v)
    return {
      item_id: l.item_id,
      line_id: l.line_id,
      description: l.description,
      origNet: minorToMoney(abs(on)),
      origTax: minorToMoney(abs(ot)),
      origGross: minorToMoney(abs(og)),
      redUsedNet: minorToMoney(u[0]),
      redUsedTax: minorToMoney(u[1]),
      redUsedGross: minorToMoney(u[2]),
      remainNet: minorToMoney(abs(on) > u[0] ? abs(on) - u[0] : 0n),
      remainTax: minorToMoney(abs(ot) > u[1] ? abs(ot) - u[1] : 0n),
      remainGross: minorToMoney(abs(og) > u[2] ? abs(og) - u[2] : 0n),
    }
  })
}

/** 红冲超出原票剩余可冲额度预检（06_013_RED_EXCESS 提示，保留服务端复核）。 */
export function findRedExcessWarnings(lines: InvoiceLineForm[], comparison: OriginalComparisonRow[]): string[] {
  const compMap = new Map(comparison.map((c) => [c.item_id, c]))
  const out: string[] = []
  lines.forEach((l, idx) => {
    const c = compMap.get(l.item_id.trim())
    if (!c) {
      out.push(`第 ${idx + 1} 行 item_id 不在所选原票明细中（服务端将拒绝）`)
      return
    }
    const n = parseMinor(l.net)
    const t = parseMinor(l.tax)
    const g = parseMinor(l.gross)
    const rn = parseMinor(c.remainNet)
    const rt = parseMinor(c.remainTax)
    const rg = parseMinor(c.remainGross)
    if (n === null || t === null || g === null || rn === null || rt === null || rg === null) return
    const an = n < 0n ? -n : n
    const at = t < 0n ? -t : t
    const ag = g < 0n ? -g : g
    if (an > rn || at > rt || ag > rg) {
      out.push(
        `第 ${idx + 1} 行红冲额超出原票该行剩余可冲额度（剩余 net=${c.remainNet} / tax=${c.remainTax} / gross=${c.remainGross}，` +
          `本次绝对值 net=${minorToMoney(an)} / tax=${minorToMoney(at)} / gross=${minorToMoney(ag)}；服务端可能返回 422 06_013_RED_EXCESS）`,
      )
    }
  })
  return out
}

export interface RefundApplyBody {
  claim_id: string
  amount: string
  payee: string
  account_ref: string
  reason: string
  proof_id?: string
}

export function buildRefundApplyBody(input: {
  claim_id: string
  amount: string
  payee: string
  account_ref: string
  reason: string
  proof_id?: string
}): { body?: RefundApplyBody; errors: Record<string, string> } {
  const errors: Record<string, string> = {}
  if (!isUuid(input.claim_id.trim())) errors.claim_id = '认领单 claim_id 须为合法 UUID'
  const amount = parseMinor(input.amount)
  if (amount === null || amount <= 0n) errors.amount = '退款金额须大于 0（最多 2 位小数）'
  const payee = input.payee.trim()
  if (!payee || payee.length > 200) errors.payee = '收款人名称必填（1～200 字）'
  const accountRef = input.account_ref.trim()
  if (!accountRef || accountRef.length > 120) errors.account_ref = '收款账户号必填（1～120 字）'
  const reason = input.reason.trim()
  if (!reason || reason.length > 500) errors.reason = '退款原因必填（1～500 字）'
  const proof = input.proof_id?.trim()
  if (proof && !isUuid(proof)) errors.proof_id = '凭证 proof_id 须为合法 UUID'
  if (Object.keys(errors).length) return { errors }
  return {
    body: {
      claim_id: input.claim_id.trim(),
      amount: minorToMoney(amount!),
      payee,
      account_ref: accountRef,
      reason,
      ...(proof ? { proof_id: proof } : {}),
    },
    errors,
  }
}

/** 将服务端 422/409 错误（含 issues 数组或无数组的 06_011_PAYMENT_PROOF 消息）映射到具体表单字段标红。 */
export function mapPayment422Fields(
  code: string,
  message: string,
  issues: Array<{ field?: string; message?: string }> = [],
): Record<string, string> {
  const out: Record<string, string> = {}
  for (const it of issues) {
    if (it.field) {
      const clean = it.field.replace(/\[\d+\]/g, '')
      out[clean] = it.message || message || '字段不符合要求'
    }
  }
  const msg = `${code} ${message}`
  const assign = (field: string, hint: string) => {
    if (!out[field]) out[field] = hint
  }
  if (msg.includes('凭据或付款流水标识')) {
    assign('reference', '确认未付须提供凭据或付款流水标识')
    assign('proof_id', '可补充付款凭据 UUID')
  }
  if (msg.includes('实际支付时间')) assign('paid_at', '成功付款须提供实际支付时间')
  if (msg.includes('付款凭据') || msg.includes('凭据文件')) assign('proof_id', '须提供本人已就绪的付款凭据 UUID')
  if (msg.includes('开放记账期间') || msg.includes('开放期间')) assign('period_id', '须选择覆盖支付日的同主体开放期间')
  if (msg.includes('付款账户')) assign('account_id', '付款账户不存在、已停用或与退款主体不一致')
  if (msg.includes('等额')) assign('amount', '成功付款额须与退款申请等额')
  if (msg.includes('尝试序号') || msg.includes('attempt')) assign('attempt', 'attempt 取值不合法或与未决流水不一致')
  return out
}

/** 开票 409/422 字段映射（06_013_TAX_SUM、06_013_RED_EXCESS、INVALID_FIELD）。 */
export function mapInvoiceErrorFields(
  code: string,
  message: string,
  issues: Array<{ field?: string; message?: string }> = [],
): { topErrors: string[]; fieldErrors: Record<string, string>; rowIndices: number[]; errorMessages: string[] } {
  const topErrors: string[] = []
  const fieldErrors: Record<string, string> = {}
  const rowIndices = new Set<number>()
  const errorMessages: string[] = []
  const msg = `${code} ${message}`
  for (const it of issues) {
    const text = `${it.field || ''} ${it.message || ''}`.trim()
    errorMessages.push(text)
    const mIdx = /\blines\[(\d+)\]/.exec(it.field || '')
    if (mIdx) {
      rowIndices.add(Number(mIdx[1]))
      continue
    }
    const mItem = /item_id=([0-9a-f-]{36})/i.exec(it.message || '')
    if (mItem) {
      fieldErrors[`item:${mItem[1].toLowerCase()}`] = it.message || message
    }
    if (it.field && (it.field.startsWith('lines') || it.field.startsWith('item'))) {
      topErrors.push(text)
    } else if (it.field) {
      fieldErrors[it.field] = it.message || message
    }
  }
  if (code === '06_013_TAX_SUM') {
    topErrors.push(`${message}（HTTP 409 06_013_TAX_SUM）`)
    if (issues.some((i) => i.message && i.message.includes('line_net='))) {
      for (const i of issues) {
        const m = /item_id=([0-9a-f-]{36})/i.exec(i.message || '')
        if (m) fieldErrors[`item:${m[1].toLowerCase()}`] = i.message || message
      }
    }
  } else if (code === '06_013_RED_EXCESS') {
    topErrors.push(`${message}（红冲超额 422 06_013_RED_EXCESS）`)
    for (const key of Object.keys(fieldErrors)) {
      if (key.startsWith('item:')) topErrors.push(fieldErrors[key])
    }
  } else if (!issues.length && msg) {
    const mIdx2 = /\blines\[(\d+)\]/.exec(msg)
    if (mIdx2) rowIndices.add(Number(mIdx2[1]))
    if (msg.includes('发票号') || msg.includes('invoice_no')) fieldErrors.invoice_no = message
    else if (msg.includes('票日') || msg.includes('issued_on')) fieldErrors.issued_on = message
    else if (msg.includes('凭据') || msg.includes('file_id')) fieldErrors.file_id = message
    else if (msg.includes('原票') || msg.includes('红票') || msg.includes('original_id')) fieldErrors.original_id = message
    else topErrors.push(message)
  }
  return { topErrors, fieldErrors, rowIndices: [...rowIndices], errorMessages }
}
