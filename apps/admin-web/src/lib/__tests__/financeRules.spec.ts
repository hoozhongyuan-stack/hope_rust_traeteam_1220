import { describe, expect, it } from 'vitest'
import { cmpDecimal } from '../decimal'
import {
  ADJUSTMENT_KINDS,
  FIN_RESOURCE_SPECS,
  IdempotencySession,
  TRIGGER_TYPES,
  accountRefView,
  allocationKind,
  beijingToday,
  claimAvailableText,
  computeCrossContract,
  computeDueFirstAllocations,
  daysSinceDate,
  defaultRequiredKeysText,
  emptyInstallment,
  evidenceIdsError,
  finStatusMeta,
  formatBeijingTime,
  isDateText,
  isDecimalScale,
  isFloatingPricing,
  isNonNegativeMoney,
  isOriginalPositiveAllocation,
  isPositiveMoney,
  isUuid,
  minorToMoney,
  normalizeMoney,
  nowLocalPickerText,
  parseCsvLine,
  parseEvidenceIdsInput,
  parseMinor,
  parsePeriodDraft,
  parseRequiredKeys,
  payerDiffersFromCustomer,
  precheckBankCsvClient,
  previewAdjustment,
  receiptFundSummary,
  reversalDerivedState,
  strOrEmpty,
  textOrDash,
  toIsoDateTime,
  triggerTypeLabel,
  uiCrossContract,
  validateAdjustmentDraft,
  validateAllocationDraft,
  validateClaimDraft,
  validateCreatePlan,
  validateDunningDraft,
  validateReverseDraft,
  validateUsageDraft,
  checkBatchPlanAction,
  type InstallmentDraft,
} from '../financeRules'

const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'
const U3 = '33333333-3333-4333-8333-333333333333'
const U4 = '44444444-4444-4444-8444-444444444444'

function validInst(over: Partial<InstallmentDraft> = {}): InstallmentDraft {
  return { ...emptyInstallment(1, 'CNY'), amount: '100.00', fixed_on: '2027-01-15', ...over }
}

describe('REQ-06 / AGENTS §3 定点金额与基础格式化（禁浮点运算）', () => {
  it('parseMinor / minorToMoney / normalizeMoney 使用 BigInt 分运算且拒绝超精度与浮点输入', () => {
    expect(parseMinor('0')).toBe(0n)
    expect(parseMinor(' 12.3 ')).toBe(1230n)
    expect(parseMinor('-12.34')).toBe(-1234n)
    expect(parseMinor('0.01')).toBe(1n)
    expect(parseMinor('-0.01')).toBe(-1n)
    expect(parseMinor('123456789012345678.99')).toBe(12345678901234567899n)
    expect(parseMinor('1234567890123456789.00')).toBeNull()
    for (const bad of ['1.234', '.5', '1.', 'abc', '', '--1', '+1', 'NaN', '1e2']) expect(parseMinor(bad)).toBeNull()
    expect(parseMinor(12.34)).toBeNull()

    expect(minorToMoney(0n)).toBe('0.00')
    expect(minorToMoney(5n)).toBe('0.05')
    expect(minorToMoney(-5n)).toBe('-0.05')
    expect(minorToMoney(-12345n)).toBe('-123.45')
    expect(minorToMoney(100000000n)).toBe('1000000.00')
    expect(normalizeMoney('1.5')).toBe('1.50')
    expect(normalizeMoney('not-money')).toBe('not-money')
    expect(isPositiveMoney('0.01')).toBe(true)
    expect(isPositiveMoney('0.00')).toBe(false)
    expect(isPositiveMoney('-1')).toBe(false)
    expect(isPositiveMoney('1.999')).toBe(false)
    expect(isNonNegativeMoney('0')).toBe(true)
    expect(isNonNegativeMoney('0.00')).toBe(true)
    expect(isNonNegativeMoney('-0.01')).toBe(false)
    // 典型浮点陷阱：0.1 + 0.2 在十进制定点运算下精确等于 0.3
    const r = computeDueFirstAllocations([{ id: 'a', outstanding: '0.10' }, { id: 'b', outstanding: '0.20' }], '0.3')
    expect(r).toEqual({ a: '0.10', b: '0.20' })
  })

  it('日期时间、时区、天数与掩码展示规则正确', () => {
    expect(isUuid(U1)).toBe(true)
    expect(isUuid(`  ${U1}  `)).toBe(true)
    expect(isUuid('not-uuid')).toBe(false)
    expect(isUuid(123)).toBe(false)

    expect(isDateText('2026-02-28')).toBe(true)
    expect(isDateText('2024-02-29')).toBe(true)
    expect(isDateText('2026-02-29')).toBe(false)
    expect(isDateText('2026-02-30')).toBe(false)
    expect(isDateText('2026/01/01')).toBe(false)
    expect(isDateText(20260101)).toBe(false)

    expect(toIsoDateTime('')).toBeNull()
    expect(toIsoDateTime('bad')).toBeNull()
    expect(toIsoDateTime('2026-01-01 08:00:00')).toMatch(/^\d{4}-\d{2}-\d{2}T/)
    expect(toIsoDateTime('2026-01-01T08:00:00Z')).toBe('2026-01-01T08:00:00.000Z')

    expect(nowLocalPickerText(new Date(2026, 0, 2, 3, 4, 5))).toBe('2026-01-02 03:04:05')
    expect(formatBeijingTime(null)).toBe('—')
    expect(formatBeijingTime('')).toBe('—')
    expect(formatBeijingTime('bad-date')).toBe('bad-date')
    expect(formatBeijingTime('2026-12-25T16:00:00Z')).toMatch(/2026/)

    expect(beijingToday(new Date('2026-12-25T16:30:00Z'))).toBe('2026-12-26')
    expect(daysSinceDate('2026-12-20', '2026-12-26')).toBe(6)
    expect(daysSinceDate('2026-12-26', '2026-12-20')).toBe(-6)

    expect(accountRefView('')).toEqual({ text: '—', masked: false })
    expect(accountRefView('********1234')).toEqual({ text: '•••• 1234', masked: true })
    expect(accountRefView('••••5678')).toEqual({ text: '•••• 5678', masked: true })
    expect(accountRefView('1234*99')).toEqual({ text: '1234*99', masked: true })
    expect(accountRefView('62220001')).toEqual({ text: '62220001', masked: false })

    expect(strOrEmpty(null)).toBe('')
    expect(strOrEmpty(undefined)).toBe('')
    expect(strOrEmpty(0)).toBe('0')
    expect(textOrDash('')).toBe('—')
    expect(textOrDash(null)).toBe('—')
    expect(textOrDash('x')).toBe('x')
  })

  it('UI-06-01～06 状态标签、枚举白名单与触发类型映射完整', () => {
    expect(Object.keys(FIN_RESOURCE_SPECS)).toHaveLength(15)
    for (const spec of Object.values(FIN_RESOURCE_SPECS)) {
      expect(spec.kebab).toMatch(/^fin-/)
      expect(spec.listNo).toMatch(/^\d{3}$/)
      expect(spec.detailNo).toMatch(/^\d{3}$/)
    }
    expect(finStatusMeta('active', true)).toEqual({ label: '启用中', tone: 'success' })
    expect(finStatusMeta('active', 'true').label).toBe('启用中')
    expect(finStatusMeta('active', false).label).toBe('已停用')
    expect(finStatusMeta('plan', 'waiting').label).toBe('待触发')
    expect(finStatusMeta('plan', 'booked').label).toBe('已入账')
    expect(finStatusMeta('plan', 'cancelled').label).toBe('已取消')
    expect(finStatusMeta('receivable', 'unpaid').label).toBe('未核销')
    expect(finStatusMeta('receivable', 'partial').label).toBe('部分核销')
    expect(finStatusMeta('receivable', 'settled').label).toBe('已结清')
    expect(finStatusMeta('receivable', 'reversed').label).toBe('已冲销')
    expect(finStatusMeta('period', 'open').label).toBe('开放期')
    expect(finStatusMeta('period', 'closed').label).toBe('已关闭')
    expect(finStatusMeta('import', 'pending').label).toBe('待导入')
    expect(finStatusMeta('import', 'running').label).toBe('处理中')
    expect(finStatusMeta('import', 'failed').label).toBe('存在差异/失败')
    expect(finStatusMeta('import', 'done').label).toBe('已完成')
    expect(finStatusMeta('receipt', 'unclaimed').label).toBe('未认领')
    expect(finStatusMeta('receipt', 'partial').label).toBe('部分认领')
    expect(finStatusMeta('receipt', 'claimed').label).toBe('已认领')
    expect(finStatusMeta('claim', 'pending').label).toBe('待核实')
    expect(finStatusMeta('claim', 'approved').label).toBe('已核实')
    expect(finStatusMeta('claim', 'rejected').label).toBe('已驳回')
    expect(finStatusMeta('claim', 'revoked').label).toBe('已撤销')
    expect(finStatusMeta('adjustment', 'reduction').label).toBe('调减')
    expect(finStatusMeta('adjustment', 'price_change').label).toBe('价格变更')
    expect(finStatusMeta('adjustment', 'defer').label).toBe('延期')
    expect(finStatusMeta('adjustment', 'bad_debt').label).toBe('坏账')
    expect(finStatusMeta('claim', 'unknown-x')).toEqual({ label: 'unknown-x', tone: 'info' })
    expect(finStatusMeta('claim', null)).toEqual({ label: '—', tone: 'info' })

    expect(TRIGGER_TYPES).toHaveLength(5)
    expect(triggerTypeLabel('fixed_date')).toContain('固定日期')
    expect(triggerTypeLabel('effective')).toContain('合同生效')
    expect(triggerTypeLabel('project_node')).toContain('项目节点')
    expect(triggerTypeLabel('recurring_service')).toContain('周期服务')
    expect(triggerTypeLabel('usage')).toContain('按量')
    expect(triggerTypeLabel('other')).toBe('other')
    expect(triggerTypeLabel('')).toBe('—')
    expect(ADJUSTMENT_KINDS.map((k) => k.value)).toEqual(['reduction', 'price_change', 'defer', 'bad_debt'])
    expect(isDecimalScale('1.123456', 6)).toBe(true)
    expect(isDecimalScale('0', 6)).toBe(false)
    expect(isDecimalScale('1.1234567', 6)).toBe(false)
    expect(isDecimalScale(1, 2)).toBe(false)
    expect(isFloatingPricing('按次服务')).toBe(true)
    expect(isFloatingPricing('按人天')).toBe(true)
    expect(isFloatingPricing('METERED')).toBe(true)
    expect(isFloatingPricing('man_day')).toBe(true)
    expect(isFloatingPricing('time')).toBe(true)
    expect(isFloatingPricing('fixed')).toBe(false)
  })
})

describe('REQ-06 / PRODUCT §11.2.3.2 幂等会话 IdempotencySession 行为', () => {
  it('成功与 4xx 轮换幂等键；网络未知（status 0）与 5xx 保留原键重试', () => {
    let n = 0
    const s = new IdempotencySession(() => `idem-key-${++n}`)
    expect(s.key).toBe('idem-key-1')
    s.noteOutcome() // 成功
    expect(s.key).toBe('idem-key-2')
    s.noteOutcome({ status: 422, code: 'INVALID_FIELD' })
    expect(s.key).toBe('idem-key-3')
    s.noteOutcome({ status: 409, code: 'KEY_CONFLICT' })
    expect(s.key).toBe('idem-key-4')
    s.noteOutcome({ status: 500, code: 'INTERNAL' })
    expect(s.key).toBe('idem-key-4')
    s.noteOutcome({ status: 0, code: 'NETWORK_ERROR' })
    expect(s.key).toBe('idem-key-4')
    s.noteOutcome(new Error('socket hang up'))
    expect(s.key).toBe('idem-key-4')
    expect(s.rotate()).toBe('idem-key-5')
  })
})

describe('UI-06-01 / API-06-001 分期计划与批量操作边界', () => {
  it('defaultRequiredKeysText 与 parseRequiredKeys 过滤空值、去重并限制 80 字符', () => {
    expect(defaultRequiredKeysText('effective')).toBe('contract.effective')
    expect(defaultRequiredKeysText('fixed_date', '2027-01-01')).toBe('date:2027-01-01')
    expect(defaultRequiredKeysText('fixed_date')).toBe('')
    expect(defaultRequiredKeysText('recurring_service')).toBe('cycle.due')
    expect(defaultRequiredKeysText('usage')).toBe('usage')
    expect(defaultRequiredKeysText('project_node')).toBe('')
    const longKey = 'k'.repeat(81)
    expect(parseRequiredKeys(`a，b c\na ${longKey} d`)).toEqual(['a', 'b', 'c', 'd'])
  })

  it('validateCreatePlan 五类触发合法 body 与 06_001_PLAN_SUM / 期次冲突拦截', () => {
    const drafts: InstallmentDraft[] = [
      validInst({ installment: '1', amount: '40', trigger_type: 'fixed_date', fixed_on: '2027-01-10', required_keys: 'k1' }),
      validInst({ installment: '2', amount: '60.00', trigger_type: 'recurring_service', period_start: '2027-01-01', period_end: '2027-01-31', currency: 'cny' }),
    ]
    const v = validateCreatePlan({ version_id: U1, owner_id: U2, contract_id: U3, installments: drafts }, { fixedTotal: '100.00' })
    expect(v.ok).toBe(true)
    expect(v.body?.contract_id).toBe(U3)
    expect(v.body?.installments[0]).toEqual({
      installment: 1,
      amount: '40.00',
      trigger_type: 'fixed_date',
      term_days: 30,
      conditions: { required_keys: ['k1'], fixed_on: '2027-01-10' },
      currency: 'CNY',
    })
    expect(v.body?.installments[1].currency).toBe('CNY')
    expect(v.body?.installments[1].conditions).toMatchObject({ period_start: '2027-01-01', period_end: '2027-01-31' })

    // 期次 3 为 effective / usage / project_node 时不带多余字段
    const v2 = validateCreatePlan({
      version_id: U1,
      owner_id: U2,
      installments: [
        validInst({ installment: '3', amount: '100', trigger_type: 'usage', required_keys: '' }),
      ],
    }, { fixedTotal: null })
    expect(v2.ok).toBe(true)
    expect(v2.warnings.length).toBeGreaterThan(0)
    expect(v2.body?.contract_id).toBeUndefined()

    const sumErr = validateCreatePlan({ version_id: U1, owner_id: U2, installments: [validInst({ amount: '99.99' })] }, { fixedTotal: '100' })
    expect(sumErr.ok).toBe(false)
    expect(sumErr.errors.installments).toContain('不一致')

    const dup = validateCreatePlan({
      version_id: U1,
      owner_id: U2,
      installments: [validInst({ installment: '1' }), validInst({ installment: '1' })],
    })
    expect(dup.itemErrors[1].installment).toContain('重复')

    const badCases: Array<Partial<InstallmentDraft>> = [
      { installment: '0' },
      { installment: '1.5' },
      { amount: '-1' },
      { amount: '1.234' },
      { trigger_type: 'bogus' },
      { term_days: 'abc' },
      { term_days: '3651' },
      { trigger_type: 'project_node', required_keys: '' },
      { required_keys: 'x'.repeat(81) },
      { trigger_type: 'fixed_date', fixed_on: '2027-02-30' },
      { trigger_type: 'recurring_service', period_start: '', period_end: '' },
      { trigger_type: 'recurring_service', period_start: '2027-02-01', period_end: '2027-01-01' },
    ]
    for (const patch of badCases) {
      const r = validateCreatePlan({ version_id: U1, owner_id: U2, installments: [validInst(patch)] })
      expect(r.ok).toBe(false)
    }
    expect(validateCreatePlan({ version_id: 'bad', owner_id: 'bad', contract_id: 'bad', installments: [] }).ok).toBe(false)
  })

  it('checkBatchPlanAction 批量入账（同合同/币种/金额/waiting）与批量取消（同状态/waiting）边界', () => {
    const okRow = { id: U1, status: 'waiting', contract_id: U2, currency: 'CNY', amount: '100.00' }
    const okRow2 = { ...okRow, id: U3 }
    expect(checkBatchPlanAction('book', [okRow, okRow2]).ok).toBe(true)
    expect(checkBatchPlanAction('book', []).ok).toBe(false)
    expect(checkBatchPlanAction('book', [okRow, { ...okRow2, status: 'booked' }]).ok).toBe(false)
    expect(checkBatchPlanAction('book', [okRow, { ...okRow2, contract_id: U4 }]).ok).toBe(false)
    expect(checkBatchPlanAction('book', [{ ...okRow, contract_id: undefined }]).ok).toBe(false)
    expect(checkBatchPlanAction('book', [okRow, { ...okRow2, currency: 'USD' }]).ok).toBe(false)
    expect(checkBatchPlanAction('book', [{ ...okRow, currency: '' }]).ok).toBe(false)
    expect(checkBatchPlanAction('book', [okRow, { ...okRow2, amount: '99.99' }]).ok).toBe(false)
    expect(checkBatchPlanAction('book', [{ ...okRow, amount: '' }]).ok).toBe(false)

    expect(checkBatchPlanAction('cancel', [okRow, okRow2]).ok).toBe(true)
    expect(checkBatchPlanAction('cancel', [okRow, { ...okRow2, status: 'cancelled' }]).ok).toBe(false)
    expect(checkBatchPlanAction('cancel', [{ ...okRow, status: 'booked' }]).ok).toBe(false)
  })
})

describe('UI-06-01 / API-06-002 浮动用量登记校验', () => {
  const base = { line_id: U1, batch_no: 'B-2026-01', quantity: '10', unit_price: '25.50', confirmed_at: new Date(Date.now() - 60_000).toISOString(), proof_id: U2 }
  it('合法参数归一化 RFC3339 时间；超精度与超时间窗口拒绝', () => {
    const ok = validateUsageDraft(base)
    expect(ok.ok).toBe(true)
    expect(ok.body?.line_id).toBe(U1)
    expect(ok.body?.confirmed_at).toMatch(/Z$/)

    expect(validateUsageDraft({ ...base, line_id: 'x' }).errors.line_id).toBeTruthy()
    expect(validateUsageDraft({ ...base, batch_no: '' }).errors.batch_no).toBeTruthy()
    expect(validateUsageDraft({ ...base, batch_no: 'b'.repeat(49) }).errors.batch_no).toBeTruthy()
    expect(validateUsageDraft({ ...base, quantity: '0' }).errors.quantity).toBeTruthy()
    expect(validateUsageDraft({ ...base, quantity: '1.1234567' }).errors.quantity).toBeTruthy()
    expect(validateUsageDraft({ ...base, unit_price: '-1' }).errors.unit_price).toBeTruthy()
    const warn = validateUsageDraft({ ...base, unit_price: '10.1234' })
    expect(warn.ok).toBe(true)
    expect(warn.warnings.join('')).toContain('舍入到分')

    const future = new Date(Date.now() + 11 * 60_000).toISOString()
    expect(validateUsageDraft({ ...base, confirmed_at: future }).errors.confirmed_at).toBeTruthy()
    expect(validateUsageDraft({ ...base, confirmed_at: 'bad' }).errors.confirmed_at).toBeTruthy()
    expect(validateUsageDraft({ ...base, proof_id: '' }).errors.proof_id).toBeTruthy()
  })
})

describe('UI-06-02 / API-06-003 应收调整与 API-06-004 催收承诺校验', () => {
  const ctx = { outstanding: '100.00', dueOn: '2027-01-10' }
  const baseAdj = { kind: 'reduction' as const, delta: '-20', new_due: '', cause: '商务减免 20 元', period_id: U1, approval_id: U2, evidence_ids: [U3] }

  it('调减/调价/延期/坏账四类型校验、反核销优先提示与证据 ID 校验', () => {
    const red = validateAdjustmentDraft(baseAdj, ctx)
    expect(red.ok).toBe(true)
    expect(red.body?.delta).toBe('-20.00')
    expect(red.body?.new_due).toBeUndefined()
    expect(red.body?.evidence_ids).toEqual([U3])

    expect(validateAdjustmentDraft({ ...baseAdj, delta: '0' }, ctx).errors.delta).toBeTruthy()
    expect(validateAdjustmentDraft({ ...baseAdj, delta: '-100.01' }, ctx).errors.delta).toContain('调整后未收余额')
    expect(validateAdjustmentDraft({ ...baseAdj, kind: 'bogus' as never, delta: '' }, ctx).errors.kind).toBeTruthy()

    const deferOk = validateAdjustmentDraft({ ...baseAdj, kind: 'defer', delta: '', new_due: '2027-02-01' }, ctx)
    expect(deferOk.ok).toBe(true)
    expect(deferOk.body?.delta).toBe('0.00')
    expect(deferOk.body?.new_due).toBe('2027-02-01')
    expect(validateAdjustmentDraft({ ...baseAdj, kind: 'defer', new_due: '2027-01-10' }, ctx).errors.new_due).toBeTruthy()
    expect(validateAdjustmentDraft({ ...baseAdj, kind: 'defer', new_due: 'bad' }, ctx).errors.new_due).toBeTruthy()

    const bd = validateAdjustmentDraft({ ...baseAdj, kind: 'bad_debt', delta: '99', evidence_ids: [] }, ctx)
    expect(bd.ok).toBe(true)
    expect(bd.body?.delta).toBe('0.00')
    expect(bd.body?.evidence_ids).toBeUndefined()

    expect(validateAdjustmentDraft({ ...baseAdj, cause: '' }).errors.cause).toBeTruthy()
    expect(validateAdjustmentDraft({ ...baseAdj, cause: 'x'.repeat(501) }).errors.cause).toBeTruthy()
    expect(validateAdjustmentDraft({ ...baseAdj, period_id: 'x' }).errors.period_id).toBeTruthy()
    expect(validateAdjustmentDraft({ ...baseAdj, approval_id: 'x' }).errors.approval_id).toBeTruthy()
    expect(validateAdjustmentDraft({ ...baseAdj, evidence_ids: ['bad'] }).errors.evidence_ids).toBeTruthy()
  })

  it('previewAdjustment 实时计算调整后金额与低于已核销预警', () => {
    const line = { amount: '100', adjustment: '-10' }
    const ar = { original_amount: '100', adjustment: '0', allocated: '90' }
    const p = previewAdjustment(line, ar, '-5')
    expect(p.lineAfter).toBe('85')
    expect(p.arAfter).toBe('95')
    expect(p.outstandingAfter).toBe('5')
    expect(p.belowAllocated).toBe(false)
    const p2 = previewAdjustment(line, ar, '-10.01')
    expect(p2.belowAllocated).toBe(true)
    const p3 = previewAdjustment(line, ar, 'bad-input')
    expect(p3.lineAfter).toBe('90')
  })

  it('validateDunningDraft 严格 5 字段契约，可选字段留空不传', () => {
    const min = validateDunningDraft({ contacted_at: '2026-12-26 10:00', note: '电话沟通回款计划', promised_amount: '', promised_on: '', next_at: '' })
    expect(min.ok).toBe(true)
    expect(Object.keys(min.body || {}).sort()).toEqual(['contacted_at', 'note'])

    const full = validateDunningDraft({
      contacted_at: '2026-12-26T10:00:00Z',
      note: '承诺月底回款',
      promised_amount: '500.5',
      promised_on: '2026-12-31',
      next_at: '2026-12-29 09:30:00',
    })
    expect(full.ok).toBe(true)
    expect(full.body?.promised_amount).toBe('500.50')
    expect(full.body?.promised_on).toBe('2026-12-31')
    expect(full.body?.next_at).toMatch(/Z$/)

    expect(validateDunningDraft({ contacted_at: 'bad', note: 'x', promised_amount: '', promised_on: '', next_at: '' }).errors.contacted_at).toBeTruthy()
    expect(validateDunningDraft({ contacted_at: '2026-12-26T10:00:00Z', note: '', promised_amount: '', promised_on: '', next_at: '' }).errors.note).toBeTruthy()
    expect(validateDunningDraft({ contacted_at: '2026-12-26T10:00:00Z', note: 'x'.repeat(2001), promised_amount: '', promised_on: '', next_at: '' }).errors.note).toBeTruthy()
    expect(validateDunningDraft({ contacted_at: '2026-12-26T10:00:00Z', note: 'a', promised_amount: '0', promised_on: '', next_at: '' }).errors.promised_amount).toBeTruthy()
    expect(validateDunningDraft({ contacted_at: '2026-12-26T10:00:00Z', note: 'a', promised_amount: '', promised_on: '2026/12/31', next_at: '' }).errors.promised_on).toBeTruthy()
    expect(validateDunningDraft({ contacted_at: '2026-12-26T10:00:00Z', note: 'a', promised_amount: '', promised_on: '', next_at: 'bad' }).errors.next_at).toBeTruthy()
  })

  it('parsePeriodDraft 期间起止日期与主体校验（ends_on >= starts_on）', () => {
    expect(parsePeriodDraft({ entity_id: U1, starts_on: '2027-01-01', ends_on: '2027-01-31' }).ok).toBe(true)
    expect(parsePeriodDraft({ entity_id: U1, starts_on: '2027-01-01', ends_on: '2027-01-01' }).ok).toBe(true)
    expect(parsePeriodDraft({ entity_id: U1, starts_on: '2027-01-02', ends_on: '2027-01-01' }).errors.ends_on).toBeTruthy()
    expect(parsePeriodDraft({ entity_id: 'bad', starts_on: 'bad', ends_on: 'bad' }).ok).toBe(false)
  })
})

describe('UI-06-04 / API-06-005 银行流水 CSV 客户端预检解析', () => {
  it('parseCsvLine 支持引号包裹逗号、双引号转义与首尾空格', () => {
    expect(parseCsvLine('a, b ,c')).toEqual(['a', 'b', 'c'])
    expect(parseCsvLine('"北京,有限公司","他说""你好""",123')).toEqual(['北京,有限公司', '他说"你好"', '123'])
    expect(parseCsvLine('a,b,')).toEqual(['a', 'b', ''])
  })

  it('precheckBankCsvClient 识别标准中文/BOM/英文表头、金额与币种、重复交易号与日期错误', () => {
    expect(precheckBankCsvClient('').ok).toBe(false)
    const badHead = precheckBankCsvClient('foo,bar\n1,2')
    expect(badHead.ok).toBe(false)
    expect(badHead.message).toContain('列不匹配')

    const csv = '﻿交易日期,交易号,付款方,金额,币种,用途\r\n2026-12-01,"T-001",北京远舟,100.50,CNY,回款\r\n2026-02-30,T-001,上海星海,-1,USD,测试'
    const r = precheckBankCsvClient(csv, 'CNY')
    expect(r.ok).toBe(true)
    expect(r.totalRows).toBe(2)
    expect(r.acceptedGuess).toBe(1)
    expect(r.rejectedGuess).toBe(1)
    expect(r.rows[0].lineNo).toBe(2)
    expect(r.rows[0].errors).toEqual([])
    expect(r.rows[1].errors.join('|')).toContain('交易日期格式错误')
    expect(r.rows[1].errors.join('|')).toContain('金额非正')
    expect(r.rows[1].errors.join('|')).toContain('币种与账户不符')
    expect(r.rows[1].errors.join('|')).toContain('文件内交易号重复')

    const en = precheckBankCsvClient('trade_date,trade_no,payer,amount,currency\n2026-12-01,E1,张三,10.00,CNY')
    expect(en.ok).toBe(true)
    expect(en.rows[0].tradeNo).toBe('E1')
  })
})

describe('UI-06-05 / API-06-007 款项认领规则与幂等口径', () => {
  it('payerDiffersFromCustomer 忽略首尾空格与大小写；receiptFundSummary 仅累计 pending+approved', () => {
    expect(payerDiffersFromCustomer('  ACME Corp ', 'acme corp')).toBe(false)
    expect(payerDiffersFromCustomer('张三', '上海星海有限公司')).toBe(true)

    const s = receiptFundSummary('1000.00', [
      { status: 'approved', amount: '300.00' },
      { status: 'pending', amount: '200.50' },
      { status: 'rejected', amount: '999' },
      { status: 'revoked', amount: '888' },
    ])
    expect(s).toEqual({ approved: '300', pending: '200.5', remaining: '499.5', occupied: '500.5' })
    const over = receiptFundSummary('100', [{ status: 'approved', amount: '120' }])
    expect(over.remaining).toBe('0.00')
    expect(receiptFundSummary('bad', []).approved).toBe('0')
  })

  it('validateClaimDraft：异名/勾选代付必须有 proof_id，占用上限与 UUID 校验', () => {
    const base = { customer_id: U1, contract_id: '', amount: '500', proof_id: '', proxyChecked: false }
    const ok = validateClaimDraft(base, { payer: '上海星海软件有限公司', customerName: '上海星海软件有限公司', remainingClaimable: '1000.00' })
    expect(ok.ok).toBe(true)
    expect(ok.body).toEqual({ customer_id: U1, amount: '500.00' })

    const proxy = validateClaimDraft({ ...base, proxyChecked: true }, { payer: '上海星海软件有限公司', customerName: '上海星海软件有限公司' })
    expect(proxy.ok).toBe(false)
    expect(proxy.errors.proof_id).toContain('06_007_PAYER_PROOF')

    const diffName = validateClaimDraft(base, { payer: '张三', customerName: '上海星海软件有限公司' })
    expect(diffName.ok).toBe(false)
    const diffWithProof = validateClaimDraft({ ...base, proof_id: U2, contract_id: U3 }, { payer: '张三', customerName: '上海星海软件有限公司' })
    expect(diffWithProof.ok).toBe(true)
    expect(diffWithProof.body).toMatchObject({ contract_id: U3, proof_id: U2 })

    const unknownCust = validateClaimDraft(base, { payer: '张三' })
    expect(unknownCust.ok).toBe(true)
    expect(unknownCust.warnings.length).toBe(1)

    expect(validateClaimDraft({ ...base, amount: '100.01' }, { payer: 'x', customerName: 'x', remainingClaimable: '100' }).errors.amount).toContain('剩余可申请')
    expect(validateClaimDraft({ ...base, amount: '101' }, { payer: 'x', receiptAmount: '100' }).errors.amount).toContain('到账金额')
    expect(validateClaimDraft({ ...base, customer_id: 'bad' }, { payer: 'x' }).errors.customer_id).toBeTruthy()
    expect(validateClaimDraft({ ...base, contract_id: 'bad' }, { payer: 'x' }).errors.contract_id).toBeTruthy()
    expect(validateClaimDraft({ ...base, proof_id: 'bad' }, { payer: 'x' }).errors.proof_id).toBeTruthy()
    expect(validateClaimDraft({ ...base, amount: '0' }, { payer: 'x' }).errors.amount).toBeTruthy()

    expect(claimAvailableText({ amount: '100', allocated: '20', refunded: '5', frozen: '10' })).toBe('65')
    expect(claimAvailableText({ amount: '100' })).toBe('100')
  })
})

describe('UI-06-06 / API-06-008 分配核销与 API-06-009 反核销规则', () => {
  it('computeCrossContract 与 uiCrossContract 按 D-019 判定跨合同（客户预收抵任意合同均 cross=true）', () => {
    const c1 = computeCrossContract(U1, 3, U2, [U3])
    expect(c1.cross).toBe(true)
    expect(c1.customerAdvance).toBe(false)
    expect(c1.binding).toEqual({ resource: 'fin_allocation', action: 'cross_contract', object_id: U1, source_version: 3 })

    const adv = computeCrossContract(U1, 1, null, [U3])
    expect(adv.cross).toBe(true)
    expect(adv.customerAdvance).toBe(true)
    expect(adv.binding).toEqual({ resource: 'fin_allocation', action: 'cross_contract', object_id: U1, source_version: 1 })

    const advAuto = computeCrossContract(U1, 2, null, [])
    expect(advAuto.cross).toBe(true)
    expect(advAuto.binding).toEqual({ resource: 'fin_allocation', action: 'cross_contract', object_id: U1, source_version: 2 })

    const same = computeCrossContract(U1, 2, U2, [U2])
    expect(same.cross).toBe(false)
    expect(same.binding).toBeNull()

    expect(uiCrossContract(null, [U3])).toBe(true)
    expect(uiCrossContract(null, [null])).toBe(true)
    expect(uiCrossContract(null, [])).toBe(true)
    expect(uiCrossContract(U2, [U2])).toBe(false)
    expect(uiCrossContract(U2, [U3])).toBe(true)
  })

  it('validateAllocationDraft：auto/manual、明细唯一性与合计精确等于总额、跨合同审批与币种一致', () => {
    const autoOk = validateAllocationDraft({
      mode: 'auto',
      claimId: U1,
      claimRowVersion: 2,
      claimContractId: U2,
      claimCurrency: 'CNY',
      claimAvailable: '500.00',
      amount: '300',
      period_id: U3,
      items: [],
    })
    expect(autoOk.ok).toBe(true)
    expect(autoOk.body).toEqual({ period_id: U3, amount: '300.00' })

    expect(validateAllocationDraft({
      mode: 'auto', claimId: U1, claimRowVersion: 1, claimAvailable: '10', amount: '10.01', period_id: U3, items: [],
    }).errors.amount).toBeTruthy()
    expect(validateAllocationDraft({
      mode: 'auto', claimId: U1, claimRowVersion: 1, claimAvailable: '100', amount: 'abc', period_id: U3, items: [],
    }).errors.amount).toBeTruthy()
    expect(validateAllocationDraft({
      mode: 'auto', claimId: U1, claimRowVersion: 1, claimAvailable: '100', amount: '10', period_id: 'bad', items: [],
    }).errors.period_id).toBeTruthy()

    const manualBase = {
      mode: 'manual' as const,
      claimId: U1,
      claimRowVersion: 4,
      claimContractId: U2,
      claimCurrency: 'CNY',
      claimAvailable: '500',
      amount: '300',
      period_id: U3,
    }
    const okManual = validateAllocationDraft({
      ...manualBase,
      items: [
        { ar_id: U4, amount: '100', outstanding: '200', currency: 'CNY', contract_id: U2 },
        { ar_id: '55555555-5555-4555-8555-555555555555', amount: '200', outstanding: '200', currency: 'CNY', contract_id: U3 },
      ],
      approval_id: U1,
    })
    // claimContractId=U2 且第二项合同 U3 -> cross=true 要求合法审批（U1 是合法 UUID）
    expect(okManual.ok).toBe(true)
    expect(okManual.body?.approval_id).toBe(U1)
    expect(okManual.body?.items).toHaveLength(2)

    expect(validateAllocationDraft({ ...manualBase, items: [] }).errors.items).toBeTruthy()
    expect(validateAllocationDraft({ ...manualBase, amount: '300', items: [{ ar_id: U4, amount: '100' }] }).errors.items).toContain('严格等于')
    const dupAr = validateAllocationDraft({
      ...manualBase,
      amount: '200',
      items: [{ ar_id: U4, amount: '100' }, { ar_id: U4, amount: '100' }],
    })
    expect(dupAr.ok).toBe(false)
    expect(dupAr.itemErrors[1].ar_id).toContain('不可重复')

    expect(validateAllocationDraft({ ...manualBase, items: [{ ar_id: 'bad', amount: '0' }] }).itemErrors[0].ar_id).toBeTruthy()
    expect(validateAllocationDraft({ ...manualBase, items: [{ ar_id: U4, amount: '10', outstanding: '5' }] }).itemErrors[0].amount).toContain('超过该应收未收')
    expect(validateAllocationDraft({ ...manualBase, items: [{ ar_id: U4, amount: '300', currency: 'USD' }] }).itemErrors[0].currency).toContain('币种')

    // 同合同下 approval_id 非空但非 UUID -> 报错；跨合同缺审批 -> 报错
    expect(validateAllocationDraft({ ...manualBase, mode: 'auto', items: [], approval_id: 'bad' }).errors.approval_id).toBeTruthy()
    expect(validateAllocationDraft({
      mode: 'auto', claimId: U1, claimRowVersion: 4, claimContractId: U2, claimAvailable: '500', amount: '100', period_id: U3, items: [],
    }).ok).toBe(true)
    const crossMissing = validateAllocationDraft({
      ...manualBase,
      items: [{ ar_id: U4, amount: '300', contract_id: U3 }],
      approval_id: '',
    })
    expect(crossMissing.errors.approval_id).toContain('跨合同')
  })

  it('validateAllocationDraft（D-019）：客户预收 contract_id=NULL 在 auto/manual 下均强制 approval_id 并写入 body', () => {
    const advAutoBase = {
      mode: 'auto' as const,
      claimId: U1,
      claimRowVersion: 7,
      claimContractId: null,
      claimCurrency: 'CNY',
      claimAvailable: '9000.00',
      amount: '500',
      period_id: U3,
      items: [],
    }
    const missingAuto = validateAllocationDraft(advAutoBase)
    expect(missingAuto.ok).toBe(false)
    expect(missingAuto.errors.approval_id).toContain('客户预收')
    expect(missingAuto.body).toBeNull()

    const okAuto = validateAllocationDraft({ ...advAutoBase, approval_id: U2 })
    expect(okAuto.ok).toBe(true)
    expect(okAuto.body).toEqual({ period_id: U3, amount: '500.00', approval_id: U2 })

    const advManual = {
      ...advAutoBase,
      mode: 'manual' as const,
      items: [{ ar_id: U4, amount: '500', contract_id: U3, outstanding: '50000.00', currency: 'CNY' }],
    }
    expect(validateAllocationDraft({ ...advManual, approval_id: 'not-uuid' }).errors.approval_id).toBeTruthy()
    expect(validateAllocationDraft({ ...advManual, approval_id: '' }).errors.approval_id).toContain('跨合同')
    const okManualAdv = validateAllocationDraft({ ...advManual, approval_id: U2 })
    expect(okManualAdv.ok).toBe(true)
    expect(okManualAdv.body).toEqual({
      period_id: U3,
      amount: '500.00',
      items: [{ ar_id: U4, amount: '500.00' }],
      approval_id: U2,
    })
  })

  it('validateReverseDraft 最大可冲额 = 原正向 − 累计已冲；validateEvidenceIds 辅助', () => {
    const ctx = { origAmount: '500.00', alreadyReversed: '120.00' }
    const ok = validateReverseDraft({ amount: '380', period_id: U1, approval_id: U2, reason: '核销录入错误冲回' }, ctx)
    expect(ok.ok).toBe(true)
    expect(ok.body?.amount).toBe('380.00')
    expect(validateReverseDraft({ amount: '380.01', period_id: U1, approval_id: U2, reason: 'r' }, ctx).errors.amount).toContain('剩余 380')
    expect(validateReverseDraft({ amount: '0', period_id: U1, approval_id: U2, reason: 'r' }, ctx).errors.amount).toBeTruthy()
    expect(validateReverseDraft({ amount: '10', period_id: 'bad', approval_id: 'bad', reason: '' }, ctx).ok).toBe(false)

    expect(parseEvidenceIdsInput('a, b\nc，d')).toEqual(['a', 'b', 'c', 'd'])
    expect(evidenceIdsError(`${U1}, ${U2}`)).toBe('')
    expect(evidenceIdsError(`${U1}, bad`)).toContain('bad')
  })

  it('allocationKind / isOriginalPositiveAllocation / reversalDerivedState 派生态精确计算', () => {
    const pos = { id: U1, amount: '500.00', original_id: null }
    expect(allocationKind(pos)).toBe('positive')
    expect(isOriginalPositiveAllocation(pos)).toBe(true)
    expect(isOriginalPositiveAllocation({ amount: '10', original_id: U2 })).toBe(false)
    expect(isOriginalPositiveAllocation({ amount: '0' })).toBe(false)
    expect(allocationKind({ amount: '-50', original_id: U1 })).toBe('reversal')
    expect(allocationKind({ amount: '50', original_id: U1 })).toBe('other')
    expect(allocationKind({ amount: '-50' })).toBe('other')

    const ledger = [
      pos,
      { id: U2, amount: '-200.00', original_id: U1 },
      { id: U3, amount: '-100.00', original_id: 'other-id' },
      { id: U4, amount: '50', original_id: U1 },
    ]
    expect(reversalDerivedState(pos, ledger)).toEqual({ state: 'partial', reversedAmount: '200' })
    expect(reversalDerivedState(pos, [pos])).toEqual({ state: 'valid', reversedAmount: '0' })
    expect(reversalDerivedState(pos, [...ledger, { amount: '-300', original_id: U1 }])).toEqual({ state: 'reversed', reversedAmount: '500' })
  })

  it('computeDueFirstAllocations 按到期顺序填充且单项不超未收、尾差不丢分', () => {
    const rows = [
      { id: 'r1', outstanding: '100.00' },
      { id: 'r2', outstanding: '200.00' },
      { id: 'r3', outstanding: '50.00' },
    ]
    expect(computeDueFirstAllocations(rows, '250.50')).toEqual({ r1: '100.00', r2: '150.50', r3: '0.00' })
    expect(computeDueFirstAllocations(rows, '0')).toEqual({ r1: '0.00', r2: '0.00', r3: '0.00' })
    expect(computeDueFirstAllocations(rows, 'bad')).toEqual({ r1: '0.00', r2: '0.00', r3: '0.00' })
    const over = computeDueFirstAllocations(rows, '1000')
    const total = over.r1 && over.r2 && over.r3 ? [over.r1, over.r2, over.r3] : []
    expect(cmpDecimal(total.reduce((a, b) => (cmpDecimal(a, b) >= 0 ? a : b), '0'), '350')).toBeLessThanOrEqual(0)
    expect(over).toEqual({ r1: '100.00', r2: '200.00', r3: '50.00' })
  })
})
