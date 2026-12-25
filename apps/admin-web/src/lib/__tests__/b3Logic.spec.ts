import { describe, expect, it } from 'vitest'
import {
  A4_PAYMENT_NOTE,
  B4_NOT_CONNECTED,
  DEFERRED_FEATURES,
  DISCLOSURE_SCOPES,
  RENEWAL_NOT_CONNECTED,
  S2_NOT_CONNECTED,
  TBD_49_REVOKE_REASON,
  TBD_40_CONFIRM_NOTE,
  buildActionBody,
  buildChangeBody,
  buildCheckBody,
  buildContractBody,
  buildDisclosureBody,
  buildEvidenceBody,
  buildSignBody,
  buildTemplateBody,
  buildVersionBody,
  b3Tone,
  firstPaymentGate,
  isFirstPaymentKey,
  latestSignsBySide,
  lockedVersionCreateReason,
  lockedVersionOf,
  signReviewBlockReason,
  changeActions,
  changeCompareRows,
  changeLabel,
  computeFixedTotal,
  contractActions,
  contractStatusBand,
  deliveryLabel,
  derivedStatusText,
  describeB3Error,
  disclosureAccessLabel,
  errText,
  hasMaskedAmount,
  isFloatingPricing,
  jobActions,
  jobStateLabel,
  legalLabel,
  moneyOrMasked,
  parseUuidList,
  paymentTermFacts,
  signatureDecisionActions,
  signLabel,
  signStatusLabel,
  splitListText,
  templateActions,
  templateActiveLabel,
  textOrMasked,
  versionActions,
  versionLabel,
  type VersionFormInput,
} from '@/lib/b3Logic'

const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'

function validVersionInput(overrides: Partial<VersionFormInput> = {}): VersionFormInput {
  return {
    parties: { seller: '本方', buyer: '客户', signersText: '甲,乙' },
    lines: [
      {
        title: '标准版授权',
        pricing: '固定',
        unit: '套',
        qty: '1',
        unitPrice: '100000.00',
        taxRate: '0.06',
        workScopeText: '{"scope":"标准版"}',
      },
    ],
    effectiveRule: { mode: 'all', eventsText: 'signed', firstAmount: '', effectiveOn: '' },
    paymentTerms: [
      { installment: 1, amount: '50000.00', trigger: '生效', termDays: 0 },
      { installment: 2, amount: '30000.00', trigger: '上线', termDays: 15 },
      { installment: 3, amount: '15000.00', trigger: '验收', termDays: 15 },
      { installment: 4, amount: '5000.00', trigger: '质保结束', termDays: 30 },
    ],
    serviceTerms: { startEvent: 'acceptance', months: 12, exceptionsText: 'force_majeure' },
    ...overrides,
  }
}

describe('B3 常量与状态标签', () => {
  it('A4 / 顺延口径常量明确不宣称已实现', () => {
    expect(A4_PAYMENT_NOTE).toContain('不展示任何财务到账')
    expect(A4_PAYMENT_NOTE).not.toMatch(/已收款|已到账|已核销|已开票/)
    expect(B4_NOT_CONNECTED).toContain('B4')
    expect(S2_NOT_CONNECTED).toContain('S2')
    expect(RENEWAL_NOT_CONNECTED).toContain('续费')
    expect(TBD_49_REVOKE_REASON).toContain('TBD-49')
    expect(TBD_40_CONFIRM_NOTE).toContain('TBD-40')
    expect(DEFERRED_FEATURES.map((f) => f.key)).toEqual(
      expect.arrayContaining(['esign', 'pdf-export', 'renewal', 'schedule', 'archive', 'collaborator', 'template-new-version', 'copy-contract', 'ratio-plan']),
    )
    expect(DISCLOSURE_SCOPES.map((s) => s.value)).toEqual(
      expect.arrayContaining(['body', 'attachments', 'signature', 'amount', 'payment_nodes', 'delivery_nodes']),
    )
  })

  it('状态标签覆盖全部业务枚举并回退原值', () => {
    expect(signLabel('unsigned')).toBe('未签')
    expect(signLabel('partial')).toBe('部分')
    expect(signLabel('signed')).toBe('签齐')
    expect(signLabel('x')).toBe('x')
    expect(signLabel(undefined)).toBe('—')
    expect(legalLabel('pending')).toBe('待生效')
    expect(legalLabel('terminated')).toBe('终止')
    expect(deliveryLabel('paused')).toBe('暂停')
    expect(versionLabel('review')).toContain('评审')
    expect(versionLabel('replaced')).toBe('已替代')
    expect(changeLabel('withdrawn')).toBe('撤回')
    expect(signStatusLabel('returned')).toBe('退回')
    expect(jobStateLabel('unknown')).toBe('未知')
    expect(templateActiveLabel(true)).toBe('启用')
    expect(templateActiveLabel(false)).toBe('停用')
    expect(disclosureAccessLabel({ revoked_at: null })).toContain('granted')
    expect(disclosureAccessLabel({ revoked_at: '2026-01-01' })).toContain('revoked')
  })

  it('状态色彩映射区分危险/成功/警示/进行中', () => {
    expect(b3Tone('terminated')).toBe('danger')
    expect(b3Tone('void')).toBe('danger')
    expect(b3Tone('signed')).toBe('success')
    expect(b3Tone('active')).toBe('success')
    expect(b3Tone('review')).toBe('warning')
    expect(b3Tone('paused')).toBe('warning')
    expect(b3Tone('pending')).toBe('processing')
    expect(b3Tone('draft')).toBe('processing')
    expect(b3Tone('whatever')).toBe('info')
  })
})

describe('SM03 动作矩阵', () => {
  it('模板启停动作按 active 精确选择 SM0301-1 码', () => {
    expect(templateActions({ active: false })[0]).toMatchObject({ act: 'sm0301-1-a01', ruleId: 'ct.template.enable' })
    expect(templateActions({ active: true })[0]).toMatchObject({ act: 'sm0301-1-a02', ruleId: 'ct.template.disable', danger: true })
  })

  it('合同主档草稿态：齐签、换版、待生效（审批必需+前置禁用）、作废', () => {
    const opts = contractActions({ sign_state: 'unsigned', legal_state: 'draft', delivery_state: 'pending' }, { hasLockedVersion: true })
    const pending = opts.find((o) => o.act === 'sm0302-2-a01')
    expect(pending?.needsApproval).toBe('required')
    expect(pending?.disabledReason).toContain('未签齐')
    expect(opts.find((o) => o.act === 'sm0302-2-a05')?.needsEvidence).toBe(false)
    expect(opts.find((o) => o.act === 'sm0302-3-a01')?.needsApproval).toBe('required')
  })

  it('合同主档 partial：齐签 + 换版 a03，待生效缺锁版禁用，未签齐不展示齐签', () => {
    const opts = contractActions({ sign_state: 'partial', legal_state: 'draft', delivery_state: 'pending' }, { hasLockedVersion: false })
    expect(opts.find((o) => o.act === 'sm0302-1-a02')?.label).toBe('齐签')
    expect(opts.find((o) => o.act === 'sm0302-1-a03')?.needsEvidence).toBe(true)
    expect(opts.find((o) => o.act === 'sm0302-2-a01')?.disabledReason).toContain('未签齐')
    expect(opts.find((o) => o.act === 'sm0302-2-a05')?.needsEvidence).toBe(true)
  })

  it('合同主档 signed：换版 a04，待生效可用（有锁版）', () => {
    const opts = contractActions({ sign_state: 'signed', legal_state: 'draft', delivery_state: 'pending' }, { hasLockedVersion: true })
    expect(opts.find((o) => o.act === 'sm0302-1-a04')?.needsEvidence).toBe(true)
    expect(opts.find((o) => o.act === 'sm0302-2-a01')?.disabledReason).toBeUndefined()
  })

  it('合同主档 action opts：齐签缺复核与生效首款门槛禁用并显示原因', () => {
    const opts = contractActions(
      { sign_state: 'partial', legal_state: 'pending', delivery_state: 'pending' },
      { hasLockedVersion: true, signCompleteBlockReason: '缺复核 03_015_GUARD', effectBlockReason: '首款未满足 03_005_BASIS' },
    )
    expect(opts.find((o) => o.act === 'sm0302-1-a02')?.disabledReason).toContain('03_015_GUARD')
    expect(opts.find((o) => o.act === 'sm0302-2-a03')?.disabledReason).toContain('03_005_BASIS')
  })

  it('合同主档待生效态：复审、生效、作废 a06', () => {
    const opts = contractActions({ sign_state: 'signed', legal_state: 'pending', delivery_state: 'pending' }, { hasLockedVersion: true })
    expect(opts.map((o) => o.act)).toEqual(expect.arrayContaining(['sm0302-1-a04', 'sm0302-2-a02', 'sm0302-2-a03', 'sm0302-2-a06', 'sm0302-3-a01']))
    expect(opts.find((o) => o.act === 'sm0302-3-a01')?.needsApproval).toBe('required')
  })

  it('合同主档生效态：终止需审批与处置依据；交付履约全动作码', () => {
    const active = contractActions({ sign_state: 'signed', legal_state: 'active', delivery_state: 'pending' }, { hasLockedVersion: true })
    const terminate = active.find((o) => o.act === 'sm0302-2-a04')
    expect(terminate?.needsApproval).toBe('required')
    expect(terminate?.needsEvidence).toBe(true)
    expect(active.find((o) => o.act === 'sm0302-3-a01')?.needsApproval).toBe('none')
    expect(active.find((o) => o.act === 'sm0302-3-a05')?.needsEvidence).toBe(true)

    const running = contractActions({ sign_state: 'signed', legal_state: 'active', delivery_state: 'running' })
    expect(running.map((o) => o.act)).toEqual(expect.arrayContaining(['sm0302-3-a02', 'sm0302-3-a04', 'sm0302-3-a06']))
    expect(running.find((o) => o.act === 'sm0302-3-a02')?.needsUntil).toBe(true)

    const paused = contractActions({ sign_state: 'signed', legal_state: 'active', delivery_state: 'paused' })
    expect(paused.map((o) => o.act)).toEqual(expect.arrayContaining(['sm0302-3-a03', 'sm0302-3-a07']))

    const ended = contractActions({ sign_state: 'signed', legal_state: 'terminated', delivery_state: 'ended' })
    expect(ended).toEqual([])
  })

  it('合同主档作废/终止后无签署与换版动作', () => {
    const voided = contractActions({ sign_state: 'unsigned', legal_state: 'void', delivery_state: 'pending' })
    expect(voided.some((o) => o.act.startsWith('sm0302-1'))).toBe(false)
    expect(voided.some((o) => o.act === 'sm0302-3-a05')).toBe(true)
    expect(voided.find((o) => o.act === 'sm0302-3-a05')?.needsEvidence).toBe(false)
  })

  it('版本动作：draft 送审（审批可选+挂起提示）与废止（审批必需+凭据），locked 仅废止 a07', () => {
    const draft = versionActions({ state: 'draft' })
    expect(draft.find((o) => o.act === 'sm0303-1-a01')?.needsApproval).toBe('optional')
    expect(draft.find((o) => o.act === 'sm0303-1-a01')?.approvalHint).toContain('挂起')
    expect(draft.find((o) => o.act === 'sm0303-1-a06')?.needsApproval).toBe('required')
    expect(versionActions({ state: 'locked' }).map((o) => o.act)).toEqual(['sm0303-1-a07'])
    expect(versionActions({ state: 'review' })).toEqual([])
    expect(versionActions({ state: 'active' })).toEqual([])
  })

  it('变更单动作：draft/review/signing 精确尾码与审批要求', () => {
    const draft = changeActions({ status: 'draft' })
    expect(draft.find((o) => o.act === 'sm0308-1-a01')?.needsApproval).toBe('optional')
    expect(draft.find((o) => o.act === 'sm0308-1-a05')?.needsApproval ?? 'none').toBe('none')
    const review = changeActions({ status: 'review' })
    expect(review.map((o) => o.act)).toEqual(['sm0308-1-a06'])
    expect(review[0]?.needsApproval).toBe('required')
    const signing = changeActions({ status: 'signing' })
    expect(signing.map((o) => o.act)).toEqual(['sm0308-1-a04'])
    expect(signing[0]?.needsEvidence).toBe(true)
    expect(changeActions({ status: 'active' })).toEqual([])
  })

  it('履约待办动作：pending 办理、running/unknown 确认（结论必填+非豁免须凭据）、failed 重试', () => {
    expect(jobActions({ state: 'pending' })[0]).toMatchObject({ act: 'sm0311-1-a01', needsConclusion: true })
    const running = jobActions({ state: 'running', owner_id: 'e1', action: 'authorize' }, { meEmployeeId: 'e1' })[0]!
    expect(running).toMatchObject({ act: 'sm0311-1-a02', needsConclusion: true, needsEvidence: true })
    expect(running.disabledReason).toBeUndefined()
    expect(jobActions({ state: 'unknown', owner_id: 'e1', action: 'exempt' }, { meEmployeeId: 'e1' })[0]).toMatchObject({
      act: 'sm0311-1-a03',
      needsConclusion: true,
      needsEvidence: false,
    })
    expect(jobActions({ state: 'failed', owner_id: 'e1' }, { meEmployeeId: 'e1' })[0]).toMatchObject({ act: 'sm0311-1-a07' })
    expect(jobActions({ state: 'done' })).toEqual([])
  })

  it('履约待办执行人归属（B3-QA-03）：他人已领取/非执行人被禁用并显示真实 03_032/033/034_GUARD；缺 me 同样禁用', () => {
    const claimed = jobActions({ state: 'pending', owner_id: 'emp-a' }, { meEmployeeId: 'emp-b' })[0]!
    expect(claimed.disabledReason).toContain('03_032_GUARD')
    expect(jobActions({ state: 'pending', owner_id: 'emp-a' }, { meEmployeeId: 'emp-a' })[0]!.disabledReason).toBeUndefined()
    const confirmOther = jobActions({ state: 'running', owner_id: 'emp-a', action: 'authorize' }, { meEmployeeId: 'emp-b' })[0]!
    expect(confirmOther.disabledReason).toContain('03_033_GUARD')
    expect(jobActions({ state: 'running', action: 'authorize' }, { meEmployeeId: 'emp-a' })[0]!.disabledReason).toContain('03_033_GUARD')
    const retryOther = jobActions({ state: 'failed', owner_id: 'emp-a' }, { meEmployeeId: 'emp-b' })[0]!
    expect(retryOther.disabledReason).toContain('03_034_GUARD')
    expect(jobActions({ state: 'failed', owner_id: 'emp-a' }, { meEmployeeId: 'emp-a' })[0]!.disabledReason).toBeUndefined()
  })

  it('签署决定（B3-QA-01）：经办人/登记人/双重身份复核禁用并显示 03_011_SIGN_STATE，换人后可核准/退回', () => {
    expect(signatureDecisionActions({ status: 'pending' }, { isContractOwner: false }).map((d) => d.decision)).toEqual(['reject', 'review'])
    const signedOwner = signatureDecisionActions({ status: 'signed' }, { isContractOwner: true })
    expect(signedOwner.find((d) => d.decision === 'approve')?.disabledReason).toContain('合同经办人')
    expect(signedOwner.find((d) => d.decision === 'approve')?.disabledReason).toContain('03_011_SIGN_STATE')
    const registrant = signatureDecisionActions({ status: 'signed' }, { isContractOwner: false, isRegistrant: true })
    expect(registrant.find((d) => d.decision === 'approve')?.disabledReason).toContain('签署登记人')
    expect(registrant.find((d) => d.decision === 'approve')?.disabledReason).toContain('03_011_SIGN_STATE')
    const both = signatureDecisionActions({ status: 'review' }, { isContractOwner: true, isRegistrant: true })
    expect(both.find((d) => d.decision === 'approve')?.disabledReason).toContain('经办人且为签署登记人')
    expect(both.find((d) => d.decision === 'return')?.disabledReason).toContain('03_011_SIGN_STATE')
    const reviewOther = signatureDecisionActions({ status: 'review' }, { isContractOwner: false })
    expect(reviewOther.map((d) => d.decision)).toEqual(['approve', 'return'])
    expect(reviewOther[0]?.disabledReason).toBeUndefined()
    expect(signatureDecisionActions({ status: 'returned' }, { isContractOwner: false })).toEqual([])
  })

  it('齐签前双人复核校验（B3-QA-01）：缺记录/退回/缺复核/经办人复核/登记人自复核均阻止并提示 03_015_GUARD', () => {
    const s = (side: string, attempt: number, status: string, checkedBy: string | null = null, id = `${side}${attempt}`) => ({
      id,
      side,
      attempt,
      status,
      checked_by: checkedBy,
    })
    expect(signReviewBlockReason([], {})).toContain('03_015_GUARD')
    expect(signReviewBlockReason([s('seller', 1, 'signed', 'emp-m')], {})).toContain('双方签署记录不齐')
    expect(signReviewBlockReason([s('seller', 1, 'signed', 'emp-m'), s('buyer', 1, 'review', null)], {})).toContain('乙方签署记录状态')
    expect(signReviewBlockReason([s('seller', 1, 'signed', null), s('buyer', 1, 'signed', 'emp-m')], {})).toContain('缺少复核人')
    expect(signReviewBlockReason([s('seller', 1, 'signed', 'emp-owner'), s('buyer', 1, 'signed', 'emp-m')], { ownerEmployeeId: 'emp-owner' })).toContain('合同经办人复核')
    expect(
      signReviewBlockReason([s('seller', 1, 'signed', 'emp-me'), s('buyer', 1, 'signed', 'emp-m')], {
        ownerEmployeeId: 'emp-owner',
        meEmployeeId: 'emp-me',
        meAccountId: 'acc-me',
        registrantAccountBySign: { seller1: 'acc-me' },
      }),
    ).toContain('签署登记人本人复核')
    // 最新 attempt 优先：旧退回不阻塞新签齐记录
    expect(
      signReviewBlockReason([s('seller', 1, 'returned', null), s('seller', 2, 'signed', 'emp-m'), s('buyer', 1, 'signed', 'emp-m')], {
        ownerEmployeeId: 'emp-owner',
        meEmployeeId: 'emp-me',
        meAccountId: 'acc-me',
        registrantAccountBySign: { seller2: 'acc-other' },
      }),
    ).toBe('')
    const latest = latestSignsBySide([s('seller', 1, 'returned'), s('seller', 2, 'signed', 'emp-m'), s('buyer', 1, 'signed', 'emp-m')])
    expect(latest.seller?.attempt).toBe(2)
    expect(latest.buyer?.side).toBe('buyer')
    expect(latestSignsBySide([])).toEqual({ seller: null, buyer: null })
  })
})

describe('展示与掩码保护', () => {
  it('金额/文本掩码按后端策略渲染，不伪造 0.00', () => {
    expect(moneyOrMasked('***')).toBe('***')
    expect(moneyOrMasked(undefined)).toBe('无查看权限')
    expect(moneyOrMasked(null)).toBe('—')
    expect(moneyOrMasked('100000.00')).toContain('100,000.00')
    expect(textOrMasked(undefined)).toBe('无查看权限')
    expect(textOrMasked('**hidden**')).toBe('**hidden**')
    expect(textOrMasked(true)).toBe('是')
    expect(textOrMasked({ a: 1 })).toBe('{"a":1}')
    expect(textOrMasked('')).toBe('—')
    const circular: Record<string, unknown> = {}
    circular.self = circular
    expect(textOrMasked(circular)).toBe('—')
  })

  it('识别被掩码的金额字段', () => {
    expect(hasMaskedAmount({ fixed_amount: '***' })).toBe(true)
    expect(hasMaskedAmount({ fixed_amount: '100.00' })).toBe(false)
    expect(hasMaskedAmount({ tax: '**' })).toBe(true)
  })
})

describe('请求体构造与校验', () => {
  it('parseUuidList / splitListText 解析并去重', () => {
    expect(parseUuidList(`${U1}, ${U2}\n${U1}`)).toEqual({ ok: true, ids: [U1, U2] })
    expect(parseUuidList('bad-id').ok).toBe(false)
    expect(parseUuidList('').ids).toEqual([])
    expect(splitListText('a,b，c;d')).toEqual(['a', 'b', 'c', 'd'])
    expect(splitListText('')).toEqual([])
  })

  it('buildActionBody 组装 ActionReq 并校验 reason/evidence/approval/until/conclusion', () => {
    const ok = buildActionBody({ reason: ' 签齐确认 ', evidenceText: U1, approvalId: U2, until: '2026-02-01T00:00:00+08:00', conclusion: '完成' })
    expect(ok.ok).toBe(true)
    expect(ok.body).toMatchObject({ reason: '签齐确认', evidence_ids: [U1], approval_id: U2, conclusion: '完成' })
    expect(ok.body.until).toBe('2026-02-01T00:00:00+08:00')
    expect(buildActionBody({ reason: '' }).ok).toBe(false)
    expect(buildActionBody({ reason: 'x'.repeat(501) }).ok).toBe(false)
    expect(buildActionBody({ reason: 'ok', evidenceText: 'bad' }).ok).toBe(false)
    expect(buildActionBody({ reason: 'ok', approvalId: 'bad' }).ok).toBe(false)
    expect(buildActionBody({ reason: 'ok', conclusion: 'x'.repeat(1001) }).ok).toBe(false)
    const minimal = buildActionBody({ reason: '原因' })
    expect(minimal.body).toEqual({ reason: '原因' })
  })

  it('buildTemplateBody 校验必填、条款与变量白名单', () => {
    const base = {
      entityId: U1,
      code: 'TPL-001',
      kind: '软件销售',
      name: '模板',
      sourceId: U2,
      clauses: [{ no: 1, content: '卖方与买方', variablesText: 'seller,buyer' }],
    }
    const ok = buildTemplateBody(base)
    expect(ok.ok).toBe(true)
    expect(ok.body).toMatchObject({ code: 'TPL-001', clauses: [{ no: 1, content: '卖方与买方', variables: ['seller', 'buyer'] }] })
    expect(buildTemplateBody({ ...base, entityId: 'x' }).ok).toBe(false)
    expect(buildTemplateBody({ ...base, sourceId: 'x' }).ok).toBe(false)
    expect(buildTemplateBody({ ...base, code: '' }).ok).toBe(false)
    expect(buildTemplateBody({ ...base, kind: '' }).ok).toBe(false)
    expect(buildTemplateBody({ ...base, name: '' }).ok).toBe(false)
    expect(buildTemplateBody({ ...base, clauses: [] }).ok).toBe(false)
    expect(buildTemplateBody({ ...base, clauses: [{ no: 0, content: 'x' }] }).ok).toBe(false)
    expect(buildTemplateBody({ ...base, clauses: [{ no: 1, content: 'x' }, { no: 1, content: 'y' }] }).ok).toBe(false)
    expect(buildTemplateBody({ ...base, clauses: [{ no: 1, content: '' }] }).ok).toBe(false)
    const badVar = buildTemplateBody({ ...base, clauses: [{ no: 1, content: 'x', variablesText: 'unknown_var' }] })
    expect(badVar.ok).toBe(false)
    expect(badVar.error).toContain('变量无效')
  })

  it('buildContractBody 校验主体/客户/标题/来源与可选 UUID', () => {
    const base = { entityId: U1, customerId: U2, title: '合同一', kind: '软件销售', source: '直接创建' }
    const ok = buildContractBody({ ...base, opportunityId: U1, parentId: '', templateId: U2 })
    expect(ok.ok).toBe(true)
    expect(ok.body).toMatchObject({ entity_id: U1, customer_id: U2, opportunity_id: U1, template_id: U2 })
    expect(ok.body.parent_id).toBeUndefined()
    expect(buildContractBody({ ...base, entityId: 'bad' }).ok).toBe(false)
    expect(buildContractBody({ ...base, customerId: 'bad' }).ok).toBe(false)
    expect(buildContractBody({ ...base, title: '' }).ok).toBe(false)
    expect(buildContractBody({ ...base, kind: '' }).ok).toBe(false)
    expect(buildContractBody({ ...base, source: '' }).ok).toBe(false)
    expect(buildContractBody({ ...base, opportunityId: 'bad' }).ok).toBe(false)
  })

  it('isFloatingPricing 识别浮动计价', () => {
    expect(isFloatingPricing('按人天')).toBe(true)
    expect(isFloatingPricing('按次')).toBe(true)
    expect(isFloatingPricing('metered')).toBe(true)
    expect(isFloatingPricing('固定')).toBe(false)
  })

  it('computeFixedTotal 仅累计固定行，浮动行不计固定额', () => {
    const fixedOnly = computeFixedTotal([{ title: 'A', pricing: '固定', unit: '套', qty: '1', unitPrice: '100000.00', taxRate: '0.06', workScopeText: '{}' }])
    expect(fixedOnly.ok).toBe(true)
    expect(Number(fixedOnly.total)).toBe(100000)
    const withFloating = computeFixedTotal([
      { title: 'A', pricing: '固定', unit: '套', qty: '1', unitPrice: '100000.00', taxRate: '0.06', workScopeText: '{}' },
      { title: 'B', pricing: '按人天', unit: '人天', qty: '10', unitPrice: '1000.00', taxRate: '0.06', workScopeText: '{}' },
    ])
    expect(withFloating.ok).toBe(true)
    expect(Number(withFloating.total)).toBe(100000)
    expect(computeFixedTotal([{ title: 'A', pricing: '固定', unit: '套', qty: '0', unitPrice: '1', taxRate: '0.06', workScopeText: '{}' }]).ok).toBe(false)
    expect(computeFixedTotal([{ title: 'A', pricing: '固定', unit: '套', qty: '1', unitPrice: 'x', taxRate: '0.06', workScopeText: '{}' }]).ok).toBe(false)
  })

  it('buildVersionBody 构造完整合法版本（含浮动与可选字段）', () => {
    const input = validVersionInput({
      lines: [
        { title: '标准版授权', pricing: '固定', unit: '套', qty: '1', unitPrice: '100000.00', taxRate: '0.06', workScopeText: '{"scope":"标准版"}', quoteLineId: U1, stableKey: U2 },
        { title: '实施人天', pricing: '按人天', unit: '人天', qty: '10', unitPrice: '1000.00', taxRate: '0.06', workScopeText: '{"estimate_only":true}' },
      ],
      effectiveRule: { mode: 'all', eventsText: 'signed,date', firstAmount: '50000.00', effectiveOn: '2026-02-01' },
      serviceTerms: { startEvent: 'acceptance', months: 12, exceptionsText: '' },
    })
    const ok = buildVersionBody(input)
    expect(ok.ok).toBe(true)
    expect(ok.body).toMatchObject({ parties: { seller: '本方', buyer: '客户', signers: ['甲', '乙'] } })
    expect((ok.body.lines as unknown[]).length).toBe(2)
    expect(((ok.body.lines as Array<Record<string, unknown>>)[0] || {}).quote_line_id).toBe(U1)
    expect((ok.body.effective_rule as Record<string, unknown>).first_amount).toBe('50000.00')
    expect((ok.body.effective_rule as Record<string, unknown>).effective_on).toBe('2026-02-01')
    expect((ok.body.service_terms as Record<string, unknown>).exceptions).toBeUndefined()
    // 固定价 100000 = 50000+30000+15000+5000
    expect((ok.body.payment_terms as unknown[]).length).toBe(4)
  })

  it('buildVersionBody 拒绝各类非法输入并给出可定位错误', () => {
    expect(buildVersionBody(validVersionInput({ parties: { seller: '', buyer: 'b', signersText: '' } })).ok).toBe(false)
    expect(buildVersionBody(validVersionInput({ lines: [] })).ok).toBe(false)
    expect(buildVersionBody(validVersionInput({ lines: [{ ...validVersionInput().lines[0], title: '' }] })).ok).toBe(false)
    expect(buildVersionBody(validVersionInput({ lines: [{ ...validVersionInput().lines[0], pricing: '' }] })).ok).toBe(false)
    expect(buildVersionBody(validVersionInput({ lines: [{ ...validVersionInput().lines[0], unit: '' }] })).ok).toBe(false)
    expect(buildVersionBody(validVersionInput({ lines: [{ ...validVersionInput().lines[0], taxRate: '2' }] })).ok).toBe(false)
    expect(buildVersionBody(validVersionInput({ lines: [{ ...validVersionInput().lines[0], workScopeText: '[]' }] })).ok).toBe(false)
    expect(buildVersionBody(validVersionInput({ lines: [{ ...validVersionInput().lines[0], stableKey: 'bad' }] })).ok).toBe(false)
    expect(
      buildVersionBody(
        validVersionInput({
          lines: [
            { ...validVersionInput().lines[0], stableKey: U1 },
            { ...validVersionInput().lines[0], stableKey: U1 },
          ],
        }),
      ).ok,
    ).toBe(false)
    expect(buildVersionBody(validVersionInput({ lines: [{ ...validVersionInput().lines[0], quoteLineId: 'bad' }] })).ok).toBe(false)
    expect(buildVersionBody(validVersionInput({ effectiveRule: { mode: 'all', eventsText: 'signed', firstAmount: 'bad' } })).ok).toBe(false)
    expect(buildVersionBody(validVersionInput({ effectiveRule: { mode: 'all', eventsText: 'signed', effectiveOn: '2026/02/01' } })).ok).toBe(false)
    expect(buildVersionBody(validVersionInput({ paymentTerms: [] })).ok).toBe(false)
    expect(buildVersionBody(validVersionInput({ paymentTerms: [{ installment: 0, amount: '100000.00', trigger: '生效', termDays: 0 }] })).ok).toBe(false)
    expect(buildVersionBody(validVersionInput({ paymentTerms: [{ installment: 1, amount: 'bad', trigger: '生效', termDays: 0 }] })).ok).toBe(false)
    expect(buildVersionBody(validVersionInput({ paymentTerms: [{ installment: 1, amount: '100000.00', trigger: '', termDays: 0 }] })).ok).toBe(false)
    expect(buildVersionBody(validVersionInput({ paymentTerms: [{ installment: 1, amount: '100000.00', trigger: '生效', termDays: -1 }] })).ok).toBe(false)
    const mismatch = buildVersionBody(
      validVersionInput({ paymentTerms: [{ installment: 1, amount: '90000.00', trigger: '生效', termDays: 0 }] }),
    )
    expect(mismatch.ok).toBe(false)
    expect(mismatch.error).toContain('03_003_PLAN')
    expect(buildVersionBody(validVersionInput({ serviceTerms: { startEvent: '' } })).ok).toBe(false)
    expect(buildVersionBody(validVersionInput({ serviceTerms: { startEvent: 'x', months: -1 } })).ok).toBe(false)
  })

  it('buildSignBody 仅允许线下签署，校验签署方/签署人/凭据/时刻', () => {
    const ok = buildSignBody({ side: '甲方', signer: '张三', channel: 'offline', evidenceId: U1, signedAt: '2026-01-05T10:00:00+08:00' })
    expect(ok.ok).toBe(true)
    expect(ok.body).toMatchObject({ side: '甲方', channel: 'offline', evidence_id: U1 })
    expect(buildSignBody({ side: '丙方', signer: 'x', channel: 'offline', evidenceId: U1, signedAt: 't' }).ok).toBe(false)
    expect(buildSignBody({ side: '甲方', signer: '', channel: 'offline', evidenceId: U1, signedAt: 't' }).ok).toBe(false)
    const esign = buildSignBody({ side: '甲方', signer: 'x', channel: 'electronic', evidenceId: U1, signedAt: 't' })
    expect(esign.ok).toBe(false)
    expect(esign.error).toContain('电子签约未启用')
    expect(buildSignBody({ side: '甲方', signer: 'x', channel: 'offline', evidenceId: 'bad', signedAt: 't' }).ok).toBe(false)
    expect(buildSignBody({ side: '甲方', signer: 'x', channel: 'offline', evidenceId: U1, signedAt: '' }).ok).toBe(false)
  })

  it('buildCheckBody 校验 decision/evidence/reason', () => {
    const ok = buildCheckBody({ decision: 'Approve', evidenceId: U1, reason: '复核一致' })
    expect(ok.ok).toBe(true)
    expect(ok.body).toEqual({ decision: 'approve', evidence_id: U1, reason: '复核一致' })
    expect(buildCheckBody({ decision: 'x', evidenceId: U1, reason: 'r' }).ok).toBe(false)
    expect(buildCheckBody({ decision: 'approve', evidenceId: 'bad', reason: 'r' }).ok).toBe(false)
    expect(buildCheckBody({ decision: 'approve', evidenceId: U1, reason: '' }).ok).toBe(false)
  })

  it('buildEvidenceBody 校验条件编号/证明/预收', () => {
    const ok = buildEvidenceBody({ conditionKey: 'signed', proofId: U1, receiptId: U2 })
    expect(ok.ok).toBe(true)
    expect(ok.body).toEqual({ condition_key: 'signed', proof_id: U1, receipt_id: U2 })
    expect(buildEvidenceBody({ conditionKey: '', proofId: U1 }).ok).toBe(false)
    expect(buildEvidenceBody({ conditionKey: 'signed', proofId: 'bad' }).ok).toBe(false)
    expect(buildEvidenceBody({ conditionKey: 'signed', proofId: U1, receiptId: 'bad' }).ok).toBe(false)
  })

  it('buildChangeBody 校验差额（可负）/影响行/原因并拒绝终止语义', () => {
    const ok = buildChangeBody({ kind: '减免', delta: '-8000.00', lineIdsText: U1, receivableIdsText: U2, reason: '双方减价协议' })
    expect(ok.ok).toBe(true)
    expect(ok.body).toMatchObject({ kind: '减免', delta: '-8000.00', impact: { line_ids: [U1], receivable_ids: [U2] } })
    expect(buildChangeBody({ kind: '终止', delta: '0', reason: 'r' }).ok).toBe(false)
    expect(buildChangeBody({ kind: '减免', delta: 'abc', reason: 'r' }).ok).toBe(false)
    expect(buildChangeBody({ kind: '减免', delta: '-1', reason: '' }).ok).toBe(false)
    expect(buildChangeBody({ kind: '减免', delta: '-1', lineIdsText: 'bad', reason: 'r' }).ok).toBe(false)
    expect(buildChangeBody({ kind: '减免', delta: '-1', projectIdsText: 'bad', reason: 'r' }).ok).toBe(false)
  })

  it('buildDisclosureBody scope 白名单与禁止项拦截', () => {
    const ok = buildDisclosureBody({ memberId: U1, scopes: ['body', 'amount', 'body'] })
    expect(ok.ok).toBe(true)
    expect(ok.body).toEqual({ member_id: U1, scope: ['body', 'amount'] })
    expect(buildDisclosureBody({ memberId: 'bad', scopes: ['body'] }).ok).toBe(false)
    expect(buildDisclosureBody({ memberId: U1, scopes: [] }).ok).toBe(false)
    expect(buildDisclosureBody({ memberId: U1, scopes: ['body', 'cost'] }).ok).toBe(false)
    expect(buildDisclosureBody({ memberId: U1, scopes: ['approval_comment'] }).ok).toBe(false)
  })
})

describe('首款门槛与锁定版本守卫（B3-QA-02/05）', () => {
  it('isFirstPaymentKey 与后端一致：first/payment/首款', () => {
    expect(isFirstPaymentKey('first_payment')).toBe(true)
    expect(isFirstPaymentKey('payment')).toBe(true)
    expect(isFirstPaymentKey('首款到账')).toBe(true)
    expect(isFirstPaymentKey('signed')).toBe(false)
    expect(isFirstPaymentKey('date')).toBe(false)
  })

  it('firstPaymentGate：非首款不适用；首款无有效 claim 阻断；有 claim_id 依据放行；非待生效不阻断', () => {
    const vSigned = { effective_rule: { mode: 'all', events: ['signed'] } }
    expect(firstPaymentGate(vSigned, { legal_state: 'pending' }, [])).toEqual({ applies: false, blocked: false, reason: '' })
    const vFp = { effective_rule: { mode: 'all', events: ['signed', 'first_payment'] } }
    const blocked = firstPaymentGate(vFp, { legal_state: 'pending' }, [{ condition_key: 'signed', claim_id: null }])
    expect(blocked.applies).toBe(true)
    expect(blocked.blocked).toBe(true)
    expect(blocked.reason).toContain('03_005_BASIS')
    expect(blocked.reason).toContain('B4 未接入')
    expect(firstPaymentGate(vFp, { legal_state: 'pending' }, null).blocked).toBe(true)
    const ok = firstPaymentGate(vFp, { legal_state: 'pending' }, [
      { condition_key: 'first_payment', claim_id: 'claim-1' },
    ])
    expect(ok).toEqual({ applies: true, blocked: false, reason: '' })
    expect(firstPaymentGate(vFp, { legal_state: 'active' }, []).blocked).toBe(false)
    expect(firstPaymentGate(null, null, []).blocked).toBe(false)
  })

  it('lockedVersionOf / lockedVersionCreateReason：锁定版本提示走换版或废止审批（409 03_003_GUARD）', () => {
    expect(lockedVersionOf([])).toBeNull()
    expect(lockedVersionOf([{ id: 'v1', revision: 1, state: 'draft' }])).toBeNull()
    const locked = lockedVersionOf([
      { id: 'v1', revision: 1, state: 'locked' },
      { id: 'v2', revision: 2, state: 'locked' },
      { id: 'v3', revision: 3, state: 'void' },
    ])
    expect(locked?.id).toBe('v2')
    const reason = lockedVersionCreateReason(locked)
    expect(reason).toContain('03_003_GUARD')
    expect(reason).toContain('换版')
    expect(reason).toContain('废止')
    expect(reason).toContain('不提供自动作废')
    expect(lockedVersionCreateReason(null)).toBe('')
  })
})

describe('A4 收款节点事实与派生状态', () => {
  it('仅合同侧可证事实标记触发，不宣称已收款', () => {
    const version = {
      payment_terms: [
        { installment: 1, amount: '50000.00', trigger: '生效', term_days: 0 },
        { installment: 2, amount: '30000.00', trigger: '上线', term_days: 0 },
        { installment: 3, amount: '**', trigger: '验收', term_days: 15 },
      ],
    }
    const active = paymentTermFacts(version, { legal_state: 'active', sign_state: 'signed' })
    expect(active[0]?.triggered).toBe(true)
    expect(active[0]?.fact).toContain('生效节点已触发')
    expect(active[1]?.triggered).toBe(false)
    expect(active[1]?.fact).toContain('S2')
    expect(active[2]?.amount).toBe('**')
    const pending = paymentTermFacts(version, { legal_state: 'pending', sign_state: 'signed' })
    expect(pending[0]?.fact).toContain('待生效')
    expect(pending[0]?.triggered).toBe(false)
    expect(paymentTermFacts(null, null)).toEqual([])
    expect(derivedStatusText('payment')).toBe(B4_NOT_CONNECTED)
    expect(derivedStatusText('invoice')).toBe(B4_NOT_CONNECTED)
    expect(derivedStatusText('delivery')).toBe(S2_NOT_CONNECTED)
    expect(derivedStatusText('maintenance')).toBe(B4_NOT_CONNECTED)
    expect(derivedStatusText('renewal')).toBe(RENEWAL_NOT_CONNECTED)
  })
})

describe('错误文案与对照', () => {
  it('describeB3Error 按状态码/业务码给出可操作中文说明', () => {
    expect(describeB3Error(null)).toContain('请求失败')
    expect(describeB3Error({ status: 0 })).toContain('网络')
    expect(describeB3Error({ status: 428, code: 'VERSION_REQUIRED' })).toContain('428')
    expect(describeB3Error({ status: 412, code: 'STALE_VERSION' })).toContain('412')
    expect(describeB3Error({ code: 'KEY_CONFLICT' })).toContain('KEY_CONFLICT')
    expect(describeB3Error({ status: 403, message: '拒绝' })).toContain('逐对象鉴权')
    expect(describeB3Error({ status: 404 })).toContain('不存在')
    expect(describeB3Error({ code: '03_020_STATE', message: '当前状态不可终止' })).toContain('422 03_020_STATE')
    expect(describeB3Error({ code: '03_011_SIGN_STATE', message: '阶段不符' })).toContain('409')
    expect(describeB3Error({ code: '03_012_LOCKED' })).toContain('冻结')
    expect(describeB3Error({ code: '03_012_EMPTY' })).toContain('无变更字段')
    expect(describeB3Error({ code: '03_006_BASE' })).toContain('原版本已替代')
    expect(describeB3Error({ code: '03_004_SIGNATURE' })).toContain('03_004_SIGNATURE')
    expect(describeB3Error({ code: '03_003_GUARD' })).toContain('03_003_GUARD')
    expect(describeB3Error({ code: '03_003_GUARD' })).toContain('废止')
    expect(describeB3Error({ code: '03_015_GUARD', message: '未完成双人复核' })).toContain('03_015_GUARD')
    expect(describeB3Error({ code: '03_019_GUARD' })).toContain('03_019_GUARD')
    expect(describeB3Error({ code: '03_032_GUARD' })).toContain('03_032_GUARD')
    expect(describeB3Error({ code: '03_033_GUARD', message: '仅任务执行人可确认' })).toContain('03_033_GUARD')
    expect(describeB3Error({ code: '03_034_GUARD' })).toContain('03_034_GUARD')
    expect(describeB3Error({ code: '03_011_SIGN_STATE', message: '复核人不得为合同经办人或签署登记人' })).toContain('03_011_SIGN_STATE')
    expect(describeB3Error({ code: '03_005_BASIS' })).toContain('03_005_BASIS')
    expect(describeB3Error({ code: '03_003_QUOTE_BALANCE' })).toContain('报价剩余额度')
    expect(describeB3Error({ code: '03_003_PLAN' })).toContain('分期合计')
    expect(describeB3Error({ code: '03_002_PARTY' })).toContain('03_002_PARTY')
    expect(describeB3Error({ code: '03_001_TEMPLATE' })).toContain('模板')
    expect(describeB3Error({ code: '03_007_DISCLOSURE' })).toContain('开放范围')
    expect(describeB3Error({ code: '03_030_GUARD' })).toContain('重新核对差异')
    expect(describeB3Error({ code: '03_022_GUARD', message: '合同未生效' })).toContain('409 03_022_GUARD')
    expect(describeB3Error({ code: '03_017_EVIDENCE', message: '缺少复核审批单' })).toContain('422 03_017_EVIDENCE')
    expect(describeB3Error({ code: 'CSRF_FAILED' })).toContain('CSRF')
    expect(describeB3Error({ status: 503 })).toContain('重试')
    expect(describeB3Error({ status: 409, code: 'X', message: '冲突' })).toContain('409 X')
    expect(describeB3Error({ status: 422, code: 'Y', message: '非法' })).toContain('422 Y')
    expect(describeB3Error({ status: 400, message: '未知', code: 'Z' })).toContain('（Z）')
    expect(describeB3Error({ status: 400, message: '未知2' })).toContain('HTTP 400')
    expect(describeB3Error({ status: 400 })).toContain('请求失败（HTTP 400）')
    expect(errText(null)).toContain('请求失败')
    expect(errText({ status: 403, message: 'x' })).toContain('逐对象鉴权')
  })

  it('changeCompareRows 并排对照原版与新版并标注差异', () => {
    const rows = changeCompareRows(
      { revision: 1, state: 'replaced', fixed_amount: '100000.00', net_amount: '94339.62', tax: '5660.38', discount: '0.00', estimated_amount: '0.00' },
      { revision: 2, state: 'active', fixed_amount: '92000.00', net_amount: '86792.45', tax: '5207.55', discount: '0.00', estimated_amount: '0.00' },
    )
    expect(rows.find((r) => r.label === '版本号')?.differs).toBe(true)
    expect(rows.find((r) => r.label === '状态')?.newValue).toBe('生效')
    expect(rows.find((r) => r.label === '固定含税金额')?.oldValue).toContain('100,000.00')
    expect(rows.find((r) => r.label === '折扣')?.differs).toBe(false)
    expect(changeCompareRows(null, null).length).toBe(rows.length)
  })

  it('contractStatusBand 输出三段状态带', () => {
    const band = contractStatusBand({ sign_state: 'signed', legal_state: 'active', delivery_state: 'running' })
    expect(band.map((b) => b.key)).toEqual(['sign', 'legal', 'delivery'])
    expect(band[0]?.value).toBe('签齐')
    expect(band[1]?.value).toBe('生效')
    expect(band[2]?.value).toBe('履约中')
  })
})
