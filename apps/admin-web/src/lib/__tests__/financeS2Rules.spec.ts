import { describe, expect, it } from 'vitest'
import {
  FIN_S2_RESOURCE_SPECS,
  REFUND_ACTION_SPECS,
  absMoneyText,
  actionsForStatus,
  billRequestActionsFor,
  buildOriginalComparison,
  buildPaymentDialogModel,
  buildRefundApplyBody,
  canRegisterInvoice,
  canVoidInvoice,
  checkInvoiceLines,
  claimAvailableMinor,
  finInvoiceKindLabel,
  finS2StatusLabel,
  finS2StatusMeta,
  findMissingPaymentElements,
  findRedExcessWarnings,
  isConflictCode,
  isUnknownLockConflict,
  mapInvoiceErrorFields,
  mapPayment422Fields,
  percentInputToRatio,
  ratioInputToPercent,
  refundActionsFor,
  refundFreezeSummary,
  refundHoldsClaimFrozen,
  splitTax,
  sumLineTotals,
  toNegativeMoney,
  unknownLockConflictText,
  validatePaymentDraft,
  type CanResourceAction,
  type InvoiceLineForm,
} from '../financeS2Rules'

const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'
const U3 = '33333333-3333-4333-8333-333333333333'

const allCan: CanResourceAction = () => true
const noCan: CanResourceAction = () => false

describe('UI-06-07/08 状态字典与动作权限过滤（D-013 尾码白名单）', () => {
  it('状态元信息与未知/空值回退', () => {
    expect(finS2StatusMeta('refund', 'checking')).toEqual({ label: '付款核查中（冻结）', type: 'warning' })
    expect(finS2StatusLabel('refund', 'success')).toBe('已退款')
    expect(finS2StatusMeta('invoice', 'void').label).toBe('已作废')
    expect(finS2StatusLabel('invoice_kind', 'vat_special')).toBe('增值税专用发票')
    expect(finS2StatusLabel('invoice_kind', 'vat_normal')).toBe('增值税普通发票')
    expect(finInvoiceKindLabel('vat_special')).toBe('专用发票')
    expect(finInvoiceKindLabel('vat_normal')).toBe('普通发票')
    expect(finInvoiceKindLabel('other_kind')).toBe('other_kind')
    expect(finS2StatusLabel('invoice_side', 'positive')).toContain('正票')
    expect(finS2StatusLabel('invoice_side', 'red')).toContain('红票')
    expect(finS2StatusLabel('bill_request', 'delivered')).toBe('已交付')
    expect(finS2StatusLabel('payment_result', 'unknown')).toContain('结果未知')
    expect(finS2StatusLabel('basis_kind', 'allocation')).toContain('分摊')
    expect(finS2StatusMeta('refund', '')).toEqual({ label: '—', type: 'info' })
    expect(finS2StatusMeta('refund', null)).toEqual({ label: '—', type: 'info' })
    expect(finS2StatusMeta('refund', 'weird')).toEqual({ label: 'weird', type: 'info' })
    expect(finS2StatusLabel('unknown_kind', 'x')).toBe('x')
  })

  it('退款动作：按状态边与 hasResourceAction 过滤', () => {
    expect(refundActionsFor('pending', allCan).map((a) => a.code)).toEqual([
      'sm0615-1-a01', 'sm0615-1-a06',
    ])
    expect(refundActionsFor('ready', allCan).map((a) => a.code)).toEqual(['sm0615-1-a07'])
    expect(refundActionsFor('checking', allCan)).toEqual([]) // checking 无取消边
    expect(refundActionsFor('failed', allCan).map((a) => a.code)).toEqual(['sm0615-1-a04', 'sm0615-1-a08'])
    expect(refundActionsFor('success', allCan)).toEqual([])
    expect(refundActionsFor('cancelled', allCan)).toEqual([])
    expect(refundActionsFor('pending', (r, a) => r === 'fin_refund' && a === 'sm0615-1-a01').map((a) => a.code)).toEqual(['sm0615-1-a01'])
    expect(refundActionsFor('pending', noCan)).toEqual([])
    expect(REFUND_ACTION_SPECS.length).toBe(5)
    expect(actionsForStatus(REFUND_ACTION_SPECS, 'pending', 'fin_refund', noCan)).toEqual([])
  })

  it('开票申请动作：a01/a04 需要新审批，a02/a03/a05/a06 沿用原批准', () => {
    expect(billRequestActionsFor('pending', allCan).map((a) => a.code)).toEqual([
      'sm0617-1-a01', 'sm0617-1-a04', 'sm0617-1-a05',
    ])
    expect(billRequestActionsFor('ready', allCan).map((a) => a.code)).toEqual([
      'sm0617-1-a02', 'sm0617-1-a06',
    ])
    expect(billRequestActionsFor('issued', allCan).map((a) => a.code)).toEqual(['sm0617-1-a03'])
    expect(billRequestActionsFor('delivered', allCan)).toEqual([])
    expect(billRequestActionsFor('rejected', allCan)).toEqual([])
    const partial: CanResourceAction = (_r, a) => a === 'sm0617-1-a01'
    expect(billRequestActionsFor('pending', partial).map((a) => a.code)).toEqual(['sm0617-1-a01'])
  })

  it('登记正票/红票与作废票据的前置条件与权限提示', () => {
    expect(canRegisterInvoice('ready', 'positive', allCan).ok).toBe(true)
    expect(canRegisterInvoice('issued', 'positive', allCan)).toMatchObject({ ok: false })
    expect(canRegisterInvoice('ready', 'red', allCan).ok).toBe(true)
    expect(canRegisterInvoice('issued', 'red', allCan).ok).toBe(true)
    expect(canRegisterInvoice('delivered', 'red', allCan).ok).toBe(true)
    expect(canRegisterInvoice('pending', 'red', allCan).ok).toBe(false)
    expect(canRegisterInvoice('ready', 'positive', noCan).reason).toContain('API-06-013')

    expect(canVoidInvoice('valid', allCan).ok).toBe(true)
    expect(canVoidInvoice('partial', allCan).ok).toBe(false)
    expect(canVoidInvoice('reversed', allCan).ok).toBe(false)
    expect(canVoidInvoice('void', allCan).reason).toContain('valid')
    expect(canVoidInvoice('valid', noCan).reason).toContain('财务主管')
  })
})

describe('退款冻结/解冻勾稽与防重付模型', () => {
  it('认领可用余额 BigInt 勾稽与非法输入保护', () => {
    expect(claimAvailableMinor({ amount: '1000.00', allocated: '100.00', refunded: '50.25', frozen: '200.00' })).toBe(64975n)
    expect(claimAvailableMinor({ amount: '10.00' })).toBe(1000n)
    expect(claimAvailableMinor({ amount: 'abc', frozen: '1' })).toBeNull()
    expect(claimAvailableMinor({ amount: '10.00', allocated: 'xyz' })).toBeNull()
  })

  it('冻结/解冻状态说明覆盖全部状态', () => {
    expect(refundHoldsClaimFrozen('pending')).toBe(true)
    expect(refundHoldsClaimFrozen('checking')).toBe(true)
    expect(refundHoldsClaimFrozen('success')).toBe(false)
    expect(refundFreezeSummary('checking')).toContain('核查冻结')
    expect(refundFreezeSummary('ready')).toContain('取消并解冻')
    expect(refundFreezeSummary('pending')).toContain('占用')
    expect(refundFreezeSummary('failed')).toContain('解冻')
    expect(refundFreezeSummary('success')).toContain('结算')
    expect(refundFreezeSummary('cancelled')).toContain('释放')
    expect(refundFreezeSummary('other')).toContain('服务端')
  })

  it('buildPaymentDialogModel：unknown 态锁定同 attempt 并给出原流水核实文案', () => {
    const payments = [
      { id: 'p1', attempt: 1, status: 'failed', reference: 'OLD', amount: '100.00' },
      { id: 'p2', attempt: 2, status: 'unknown', reference: 'FLOW-XYZ', account_id: U1, amount: '100.00' },
    ]
    const m = buildPaymentDialogModel('checking', payments)
    expect(m.mode).toBe('verify')
    expect(m.attempt).toBe(2)
    expect(m.lockAttempt).toBe(true)
    expect(m.resultOptions).toEqual(['success', 'failed'])
    expect(m.notice).toContain('原流水核实完成前不能再次付款')
    expect(m.notice).toContain('FLOW-XYZ')
    expect(m.activePayment?.id).toBe('p2')

    const pendingActive = buildPaymentDialogModel('checking', [{ attempt: 3, status: 'pending', reference: '' }])
    expect(pendingActive.mode).toBe('verify')
    expect(pendingActive.resultOptions).toEqual(['success', 'failed', 'unknown'])
    expect(pendingActive.notice).toContain('—')
  })

  it('buildPaymentDialogModel：新尝试（ready）、失败待重办（failed）与其他不可登记状态', () => {
    const ready = buildPaymentDialogModel('ready', [{ attempt: 2, status: 'failed' }, { attempt: 5, status: 'failed' }])
    expect(ready).toMatchObject({ mode: 'create', attempt: 6, lockAttempt: false })
    expect(ready.resultOptions).toEqual(['success', 'unknown', 'failed'])
    expect(ready.notice).toContain('success')

    const fresh = buildPaymentDialogModel('ready', [])
    expect(fresh.attempt).toBe(1)

    const failed = buildPaymentDialogModel('failed', [{ attempt: 1, status: 'failed' }])
    expect(failed.mode).toBe('blocked')
    expect(failed.blockReason).toContain('sm0615-1-a04')

    const cancelled = buildPaymentDialogModel('cancelled', [])
    expect(cancelled.mode).toBe('blocked')
    expect(cancelled.blockReason).toContain('已取消')
  })

  it('付款草稿硬校验与缺失要素 422 预判', () => {
    expect(validatePaymentDraft({ attempt: 1, result: 'success', amount: '100.00' }, '100.00').hasBlockingError).toBe(false)
    expect(validatePaymentDraft({ attempt: 1, result: 'success', amount: '99.99' }, '100.00').missingHints[0]).toContain('不等额')
    expect(validatePaymentDraft({ attempt: '0', result: 'bad', amount: '-1.00' }, '100.00')).toMatchObject({ hasBlockingError: true })
    expect(validatePaymentDraft({ attempt: 'abc', result: 'unknown', amount: '10.00' }, '100').fieldErrors.attempt).toBeTruthy()
    expect(validatePaymentDraft({ attempt: 1, result: 'unknown', amount: 'abc' }, '100').fieldErrors.amount).toBeTruthy()

    const sMissing = findMissingPaymentElements({ result: 'success', account_id: 'not-uuid', paid_at: '', proof_id: '', period_id: '', reference: '' })
    expect(sMissing.map((m) => m.field)).toEqual(['account_id', 'paid_at', 'proof_id', 'period_id'])
    const fMissing = findMissingPaymentElements({ result: 'failed', account_id: U1, paid_at: '', proof_id: '', period_id: '', reference: '' })
    expect(fMissing).toHaveLength(1)
    expect(fMissing[0].field).toBe('reference')
    expect(
      findMissingPaymentElements({ result: 'failed', account_id: U1, paid_at: '', proof_id: '', period_id: '', reference: 'BANK-REF' }),
    ).toEqual([])
  })

  it('409 防重付冲突码与“核实完成前不能再次付款”提示文案', () => {
    expect(isConflictCode('06_012_INVOICE_LIMIT')).toBe(true)
    expect(isConflictCode('KEY_CONFLICT')).toBe(true)
    expect(isConflictCode('OK')).toBe(false)
    expect(isUnknownLockConflict('06_011_PAYMENT_BUSY', 409)).toBe(true)
    expect(isUnknownLockConflict('06_011_UNKNOWN_LOCKED', 409)).toBe(true)
    expect(isUnknownLockConflict('06_011_PAYMENT_BUSY', 422)).toBe(false)
    const text = unknownLockConflictText('已有未决付款尝试，禁止重付', 9)
    expect(text).toContain('核实完成前不能再次付款')
    expect(text).toContain('09')
    expect(text).toContain('已有未决付款尝试')
    expect(unknownLockConflictText('', 3)).toContain('禁止重付')
  })
})

describe('开票 BigInt 价税与勾稽、红冲累计与额度（禁止浮点）', () => {
  it('percentInputToRatio 与 ratioInputToPercent 双向转换', () => {
    expect(percentInputToRatio('13')).toBe('0.13')
    expect(percentInputToRatio('6.5')).toBe('0.065')
    expect(percentInputToRatio('0')).toBe('0')
    expect(percentInputToRatio('100')).toBe('1')
    expect(percentInputToRatio('100.0001')).toBeNull()
    expect(percentInputToRatio('100.5')).toBeNull()
    expect(percentInputToRatio('-1')).toBeNull()
    expect(percentInputToRatio('')).toBeNull()
    expect(percentInputToRatio('abc')).toBeNull()
    expect(percentInputToRatio('1.1234567')).toBeNull()

    expect(ratioInputToPercent('0.13')).toBe('13')
    expect(ratioInputToPercent('0.065')).toBe('6.5')
    expect(ratioInputToPercent('1')).toBe('100')
    expect(ratioInputToPercent('0')).toBe('0')
    expect(ratioInputToPercent('0.125')).toBe('12.5')
    expect(ratioInputToPercent('0.005')).toBe('0.5')
    expect(ratioInputToPercent('abc')).toBe('')
  })

  it('splitTax 价税分离与含税反算：BigInt 分严格 net+tax=gross', () => {
    expect(splitTax({ base: 'gross', amount: '113.00', taxRatePercent: '13' })).toEqual({ net: '100.00', tax: '13.00', gross: '113.00' })
    const r100 = splitTax({ base: 'gross', amount: '100.00', taxRatePercent: '13' })
    expect(r100).not.toBeNull()
    expect(r100!.net).toBe('88.50')
    expect(r100!.tax).toBe('11.50')
    expect(splitTax({ base: 'net', amount: '100.00', taxRatePercent: '13' })).toEqual({ net: '100.00', tax: '13.00', gross: '113.00' })
    expect(splitTax({ base: 'net', amount: '0.01', taxRatePercent: '13' })).toEqual({ net: '0.01', tax: '0.00', gross: '0.01' })
    expect(splitTax({ base: 'net', amount: '0.04', taxRatePercent: '13' })).toEqual({ net: '0.04', tax: '0.01', gross: '0.05' })
    expect(splitTax({ base: 'gross', amount: '-1.00', taxRatePercent: '13' })).toBeNull()
    expect(splitTax({ base: 'gross', amount: 'bad', taxRatePercent: '13' })).toBeNull()
    expect(splitTax({ base: 'gross', amount: '100', taxRatePercent: '-1' })).toBeNull()
  })

  it('sumLineTotals 汇总与非法金额保护', () => {
    expect(sumLineTotals([{ net: '100.00', tax: '13.00', gross: '113.00' }, { net: '50.00', tax: '6.50', gross: '56.50' }])).toEqual({
      net: '150.00', tax: '19.50', gross: '169.50', validMoney: true,
    })
    expect(sumLineTotals([{ net: '-100.00', tax: '-13.00', gross: '-113.00' }])).toMatchObject({ net: '-100.00', validMoney: true })
    expect(sumLineTotals([{ net: 'x', tax: '0', gross: '0' }]).validMoney).toBe(false)
  })

  function line(p: Partial<InvoiceLineForm> = {}): InvoiceLineForm {
    return { item_id: U1, description: '软件开发服务', taxRatePercent: '13', net: '100.00', tax: '13.00', gross: '113.00', ...p }
  }

  it('checkInvoiceLines：正票合法、行勾稽错误、重复 item_id、描述与税率校验、超额警告', () => {
    const items = [{ id: U1, amount: '113.00', reserved: '113.00', line_id: U3 }]
    const okRes = checkInvoiceLines([line()], { net: '100.00', tax: '13.00', gross: '113.00' }, { isRed: false, items })
    expect(okRes.canSubmit).toBe(true)
    expect(okRes.topErrors).toEqual([])

    const badLine = checkInvoiceLines([line({ gross: '114.00' })], { net: '100', tax: '13', gross: '114' }, { isRed: false })
    expect(badLine.canSubmit).toBe(false)
    expect(badLine.rowErrors[0]?.join('')).toContain('06_013_TAX_SUM')

    const dup = checkInvoiceLines([line(), line()], { net: '200', tax: '26', gross: '226' }, { isRed: false })
    expect(dup.rowErrors[1]?.join('')).toContain('不得重复')

    const misc = checkInvoiceLines(
      [line({ item_id: 'bad', description: ' ', taxRatePercent: '999' })],
      { net: 'x', tax: '0', gross: '0' },
      { isRed: false },
    )
    expect(misc.rowErrors[0]).toHaveLength(3) // item_id UUID、空描述、999% 税率超范围
    expect(misc.topErrors.length).toBeGreaterThanOrEqual(1)

    const over = checkInvoiceLines([line({ gross: '200.00', net: '176.99', tax: '23.01' })], { net: '176.99', tax: '23.01', gross: '200' }, { isRed: false, items })
    expect(over.warnings.join('')).toContain('超过该明细申请额')

    expect(checkInvoiceLines([], { net: '', tax: '', gross: '' }, { isRed: false }).topErrors[0]).toContain('不能为空')
    const longDesc = checkInvoiceLines([line({ description: 'a'.repeat(181), net: 'abc', tax: '', gross: '' })], { net: '0', tax: '0', gross: '0' }, { isRed: false })
    expect(longDesc.rowErrors[0]?.join('')).toContain('1～180')
    expect(longDesc.rowErrors[0]?.join('')).toContain('合法十进制金额')
  })

  it('checkInvoiceLines：票面与明细合计差额（06_013_TAX_SUM 本地提示），红票正负号约束', () => {
    const diffRes = checkInvoiceLines(
      [line()],
      { net: '90.00', tax: '13.00', gross: '103.00' },
      { isRed: false },
    )
    expect(diffRes.canSubmit).toBe(false)
    expect(diffRes.diff).toEqual({ net: '10.00', tax: '0.00', gross: '10.00' })
    expect(diffRes.topErrors.join('')).toContain('06_013_TAX_SUM')
    const badTopSum = checkInvoiceLines([line()], { net: '90.00', tax: '13.00', gross: '102.00' }, { isRed: false })
    expect(badTopSum.topErrors.join('')).toContain('net（90.00）')

    const redOk = checkInvoiceLines(
      [line({ net: '-100.00', tax: '-13.00', gross: '-113.00' })],
      { net: '-100.00', tax: '-13.00', gross: '-113.00' },
      { isRed: true },
    )
    expect(redOk.canSubmit).toBe(true)

    const redPos = checkInvoiceLines(
      [line()],
      { net: '100.00', tax: '13.00', gross: '113.00' },
      { isRed: true },
    )
    expect(redPos.canSubmit).toBe(false)
    expect(redPos.rowErrors[0]?.join('')).toContain('均为负数')
    expect(redPos.topErrors.join('')).toContain('均为负数')

    const redTopOnly = checkInvoiceLines(
      [line({ net: '-1', tax: '-1', gross: '2' })],
      { net: '-1.00', tax: '-1.00', gross: '2.00' },
      { isRed: true },
    )
    expect(redTopOnly.topErrors.join('')).toContain('票面勾稽不符')
    expect(redTopOnly.rowErrors[0]?.join('')).toContain('net+tax')
  })

  it('正负转换与绝对值', () => {
    expect(toNegativeMoney('113.00')).toBe('-113.00')
    expect(toNegativeMoney('-113.00')).toBe('-113.00')
    expect(toNegativeMoney('0')).toBe('0.00')
    expect(toNegativeMoney('bad')).toBe('')
    expect(absMoneyText('-88.50')).toBe('88.50')
    expect(absMoneyText('88.5')).toBe('88.50')
    expect(absMoneyText('bad')).toBe('—')
  })

  it('buildOriginalComparison 与 findRedExcessWarnings：红冲累计与剩余可冲', () => {
    const orig = [
      { item_id: U1, line_id: U3, description: 'L1', net: '100.00', tax: '13.00', gross: '113.00' },
      { item_id: U2, line_id: U3, description: 'L2', net: '50.00', tax: '6.50', gross: '56.50' },
    ]
    const red = [
      { item_id: U1, net: '-40.00', tax: '-5.20', gross: '-45.20' },
      { item_id: U1, net: '-30.00', tax: '-3.90', gross: '-33.90' },
      { item_id: U2, net: '-999.00', tax: '-999.00', gross: '-999.00' },
      { item_id: 'bad-ignored', net: 'bad', tax: '0', gross: '0' },
    ]
    const comp = buildOriginalComparison(orig, red)
    expect(comp[0]).toMatchObject({
      origGross: '113.00', redUsedGross: '79.10', remainGross: '33.90', remainNet: '30.00', remainTax: '3.90',
    })
    expect(comp[1].remainGross).toBe('0.00')
    expect(comp[1].remainNet).toBe('0.00')

    const warns = findRedExcessWarnings(
      [
        line({ net: '-50.00', tax: '-3.00', gross: '-53.00' }),
        line({ item_id: U3, net: '-1.00', tax: '-1.00', gross: '-2.00' }),
        line({ item_id: U2, net: 'bad', tax: '0', gross: '0' }),
      ],
      comp,
    )
    expect(warns.length).toBe(2)
    expect(warns[0]).toContain('超出原票该行剩余可冲额度')
    expect(warns[1]).toContain('不在所选原票明细中')
    expect(findRedExcessWarnings([line({ net: '-10', tax: '-1', gross: '-11' })], comp)).toEqual([])
  })

  it('buildRefundApplyBody 字段规范化与错误提示', () => {
    const okRes = buildRefundApplyBody({ claim_id: U1, amount: '50.5', payee: ' 客户甲 ', account_ref: ' 6222 ', reason: ' 取消服务 ', proof_id: U2 })
    expect(okRes.errors).toEqual({})
    expect(okRes.body).toEqual({ claim_id: U1, amount: '50.50', payee: '客户甲', account_ref: '6222', reason: '取消服务', proof_id: U2 })

    const noProof = buildRefundApplyBody({ claim_id: U1, amount: '1', payee: 'A', account_ref: 'B', reason: 'C', proof_id: '  ' })
    expect(noProof.body).not.toHaveProperty('proof_id')

    const bad = buildRefundApplyBody({
      claim_id: 'x', amount: '0', payee: '', account_ref: 'y'.repeat(121), reason: '', proof_id: 'bad',
    })
    expect(Object.keys(bad.errors)).toEqual(['claim_id', 'amount', 'payee', 'account_ref', 'reason', 'proof_id'])
    expect(bad.body).toBeUndefined()
  })
})

describe('服务端 422/409 错误到表单字段的映射', () => {
  it('mapPayment422Fields 同时支持 errors 数组与无数组的 06_011_PAYMENT_PROOF 文案', () => {
    const m1 = mapPayment422Fields('06_011_PAYMENT_PROOF', '成功付款须提供实际支付时间')
    expect(m1.paid_at).toContain('实际支付时间')
    const m2 = mapPayment422Fields('06_011_PAYMENT_PROOF', '成功付款须提供付款凭据')
    expect(m2.proof_id).toBeTruthy()
    const m3 = mapPayment422Fields('06_011_PAYMENT_PROOF', '成功付款须提供开放记账期间')
    expect(m3.period_id).toBeTruthy()
    const m4 = mapPayment422Fields('06_011_PAYMENT_PROOF', '确认未付须提供凭据或付款流水标识')
    expect(m4.reference).toBeTruthy()
    expect(m4.proof_id).toBeTruthy()
    const m5 = mapPayment422Fields('06_011_PAYMENT_PROOF', '记账期间须为覆盖支付日的开放期间')
    expect(m5.period_id).toBeTruthy()
    const m6 = mapPayment422Fields('INVALID_FIELD', '字段错误', [{ field: 'account_id', message: '付款账户已停用' }, { field: 'lines[1].net', message: '金额错误' }])
    expect(m6.account_id).toBe('付款账户已停用')
    expect(m6['lines.net']).toBe('金额错误')
    const m7 = mapPayment422Fields('INVALID_FIELD', '付款账户不存在')
    expect(m7.account_id).toBeTruthy()
    const m8 = mapPayment422Fields('06_011_PAYMENT_PROOF', '成功付款额须与退款申请等额')
    expect(m8.amount).toBeTruthy()
    const m9 = mapPayment422Fields('INVALID_FIELD', '尝试序号应为 2')
    expect(m9.attempt).toBeTruthy()
  })

  it('mapInvoiceErrorFields 处理 06_013_TAX_SUM、06_013_RED_EXCESS 与通用 INVALID_FIELD', () => {
    const taxSum = mapInvoiceErrorFields('06_013_TAX_SUM', '明细合计与票面不一致', [
      { field: 'lines.gross', message: `item_id=${U1.toUpperCase()} line_net=1 line_tax=1 line_gross=2` },
    ])
    expect(taxSum.topErrors.join('')).toContain('06_013_TAX_SUM')
    expect(taxSum.fieldErrors[`item:${U1}`]).toContain('line_net=')

    const taxField = mapInvoiceErrorFields('06_013_TAX_SUM', '明细不一致', [{ field: 'lines[2].gross', message: '行错误' }])
    expect(taxField.rowIndices).toEqual([2])

    const redExcess = mapInvoiceErrorFields('06_013_RED_EXCESS', '红冲超额', [{ field: 'lines.item_id', message: `item_id=${U1}` }])
    expect(redExcess.topErrors.join('')).toContain('06_013_RED_EXCESS')

    const invNo = mapInvoiceErrorFields('INVALID_FIELD', '发票号码重复')
    expect(invNo.fieldErrors.invoice_no).toBeTruthy()
    const iss = mapInvoiceErrorFields('INVALID_FIELD', '票日须属于开放财务期间')
    expect(iss.fieldErrors.issued_on).toBeTruthy()
    const fid = mapInvoiceErrorFields('INVALID_FIELD', 'file_id 凭据不可用')
    expect(fid.fieldErrors.file_id).toBeTruthy()
    const oid = mapInvoiceErrorFields('INVALID_FIELD', '原票状态不允许红冲')
    expect(oid.fieldErrors.original_id).toBeTruthy()
    const lineIdx = mapInvoiceErrorFields('INVALID_FIELD', '第 lines[3].net 字段金额符号错误')
    expect(lineIdx.rowIndices).toEqual([3])
    const other = mapInvoiceErrorFields('06_013_STATE', '仅 ready 申请可登记正票')
    expect(other.topErrors.length).toBeGreaterThan(0)
  })

  it('FIN_S2_RESOURCE_SPECS 资源键完整', () => {
    expect(Object.keys(FIN_S2_RESOURCE_SPECS)).toHaveLength(6)
  })
})
