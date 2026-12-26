import { describe, expect, it } from 'vitest'
import {
  PORTAL_BILL_DETAIL_FIELDS,
  PORTAL_BILL_LINE_FIELDS,
  PORTAL_BILL_LIST_FIELDS,
  billEquation,
  billErrorFromUnknown,
  billLineKindLabel,
  billPortalErrorView,
  billStatusMeta,
  buildBillConfirmBody,
  buildBillDisputeBody,
  buildBillListQuery,
  buildBillRouteQuery,
  canConfirmBillStatus,
  canSubmitDisputeOnStatus,
  centsToMoneyString,
  findHigherPublishedBill,
  findNewestActiveBillForEntity,
  formatBillMoney,
  hiddenUniformMessage,
  isDraftBillStatus,
  isIsoDateString,
  normalizePortalBillItems,
  parseIfMatchHeader,
  pickBillConfirmBodyFields,
  pickBillDisputeBodyFields,
  pickPortalBillDetail,
  pickPortalBillLine,
  pickPortalBillSummary,
  readBillRouteQuery,
  type PortalBillDetail,
  type PortalBillSummary,
} from '#shared/utils/bill-portal'

const B1 = 'a0000000-0000-4000-8000-000000000001'
const B2 = 'a0000000-0000-4000-8000-000000000002'
const B3 = 'a0000000-0000-4000-8000-000000000003'
const E1 = 'e1000000-0000-4000-8000-000000000001'
const E2 = 'e2000000-0000-4000-8000-000000000002'
const L1 = 'f1000000-0000-4000-8000-000000000001'
const L2 = 'f2000000-0000-4000-8000-000000000002'

function summary(id = B1, rev = 1, status = 'published', extra: Record<string, unknown> = {}): PortalBillSummary {
  return {
    id,
    revision: rev,
    entity_id: E1,
    currency: 'CNY',
    closing: '900.00',
    status,
    ...extra,
  }
}

function detail(overrides: Record<string, unknown> = {}): PortalBillDetail {
  return {
    revision: 2,
    opening: '1000.00',
    accrued: '200.00',
    adjusted: '-50.00',
    allocated: '300.00',
    closing: '850.00',
    advance: '80.00',
    overdue: '120.00',
    lines: [
      { seq: 1, line_id: L1, kind: 'ar', source_no: 'AR-001', amount: '1000.00' },
      { seq: 2, line_id: L2, kind: 'fund', source_no: 'FK-001', amount: '-300.00' },
    ],
    row_version: 6,
    ...overrides,
  } as PortalBillDetail
}

describe('UI-06-10 / TECH §20.4 公开 DTO 严格白名单（客户端与 BFF 双端）', () => {
  it('常量声明严格 6 / 10 / 5 字段顺序', () => {
    expect([...PORTAL_BILL_LIST_FIELDS]).toEqual(['id', 'revision', 'entity_id', 'currency', 'closing', 'status'])
    expect([...PORTAL_BILL_DETAIL_FIELDS]).toEqual([
      'revision',
      'opening',
      'accrued',
      'adjusted',
      'allocated',
      'closing',
      'advance',
      'overdue',
      'lines',
      'row_version',
    ])
    expect([...PORTAL_BILL_LINE_FIELDS]).toEqual(['seq', 'line_id', 'kind', 'source_no', 'amount'])
  })

  it('pickPortalBillSummary 仅返回 6 字段并剥离 statement_no、customer_id 等敏感/非契约字段', () => {
    const picked = pickPortalBillSummary({
      ...summary(),
      statement_no: 'SECRET-NO',
      customer_id: 'cust-secret',
      reviewer_id: 'boss-id',
      contract_id: 'ct-secret',
      extra_note: '内部毛利',
    })
    expect(picked).not.toBeNull()
    expect(Object.keys(picked!).sort()).toEqual([...PORTAL_BILL_LIST_FIELDS].sort())
    expect(JSON.stringify(picked)).not.toContain('SECRET-NO')
    expect(JSON.stringify(picked)).not.toContain('cust-secret')
  })

  it('pickPortalBillSummary 对非法字段拒绝返回 null，normalizePortalBillItems 过滤无效项并处理非数组', () => {
    expect(pickPortalBillSummary(null)).toBeNull()
    expect(pickPortalBillSummary([])).toBeNull()
    expect(pickPortalBillSummary({ ...summary(), revision: 0 })).toBeNull()
    expect(pickPortalBillSummary({ ...summary(), revision: '1' })).toBeNull()
    expect(pickPortalBillSummary({ ...summary(), currency: 'rmb' })).toBeNull()
    expect(pickPortalBillSummary({ ...summary(), closing: 'abc' })).toBeNull()
    expect(pickPortalBillSummary({ ...summary(), id: 'has space' })).toBeNull()
    expect(pickPortalBillSummary({ ...summary(), status: '' })).toBeNull()
    expect(pickPortalBillSummary({ ...summary(), entity_id: '' })).toBeNull()

    const norm = normalizePortalBillItems([summary(B1, 1), { bad: true }, summary(B2, 2)])
    expect(norm.map((b) => b.id)).toEqual([B1, B2])
    expect(normalizePortalBillItems('not array')).toEqual([])
  })

  it('pickPortalBillDetail 严格 10 字段且每行严格 5 字段，绝不带出内部字段', () => {
    const d = pickPortalBillDetail({
      ...detail(),
      statement_no: 'INTERNAL-DZ',
      customer_id: E2,
      reviewer_id: 'staff-review',
      previous_id: B3,
      lines: [
        { seq: 1, line_id: L1, kind: 'ar', source_no: 'AR-001', amount: '1000.00', snapshot: { cost_margin: '99%' }, unit_cost: '888' },
        { seq: 'bad' },
      ],
    })
    expect(d).not.toBeNull()
    expect(Object.keys(d!).sort()).toEqual([...PORTAL_BILL_DETAIL_FIELDS].sort())
    expect(d!.lines).toHaveLength(1)
    expect(Object.keys(d!.lines[0]).sort()).toEqual([...PORTAL_BILL_LINE_FIELDS].sort())
    expect(JSON.stringify(d)).not.toContain('cost_margin')
    expect(JSON.stringify(d)).not.toContain('unit_cost')

    expect(pickPortalBillDetail(null)).toBeNull()
    expect(pickPortalBillDetail({ ...detail(), lines: undefined })).toBeNull()
    expect(pickPortalBillDetail({ ...detail(), row_version: 0 })).toBeNull()
    expect(pickPortalBillDetail({ ...detail(), adjusted: 'NaN' })).toBeNull()
    expect(pickPortalBillDetail([])).toBeNull()

    expect(pickPortalBillLine(null)).toBeNull()
    expect(pickPortalBillLine({ seq: 1, line_id: L1, kind: 'ar', source_no: 123, amount: '1' })).toBeNull()
    expect(pickPortalBillLine({ seq: 1, line_id: L1, kind: '', source_no: 'x', amount: '1' })).toBeNull()
  })
})

describe('BigInt 分精确金额与勾稽等式（禁 f64）', () => {
  it('centsToMoneyString 与 formatBillMoney 格式化正负数与千分位', () => {
    expect(centsToMoneyString(0n)).toBe('0.00')
    expect(centsToMoneyString(-12345n)).toBe('-123.45')
    expect(centsToMoneyString(5n)).toBe('0.05')
    expect(formatBillMoney('-1000.5')).toBe('-¥1,000.50')
    expect(formatBillMoney('1234567.8')).toBe('¥1,234,567.80')
    expect(formatBillMoney('+50.00')).toBe('¥50.00')
    expect(formatBillMoney('abc')).toBe('—')
    expect(formatBillMoney(undefined)).toBe('—')
  })

  it('billEquation 只使用 opening/accrued/adjusted/allocated/closing，预收与逾期绝不混入', () => {
    // 1000 + 200 + (-50) - 300 = 850；advance=80、overdue=120 不参与
    const eq = billEquation(detail())!
    expect(eq.balanced).toBe(true)
    expect(eq.expectedClosing).toBe('850.00')
    expect(eq.formulaText).toContain('期初未收 ¥1,000.00')
    expect(eq.formulaText).toContain('− 净核销 ¥300.00')

    const unbalanced = billEquation(detail({ closing: '851.00' }))!
    expect(unbalanced.balanced).toBe(false)
    expect(unbalanced.diffText).toBe('1.00')

    // 浮点经典陷阱 0.1 + 0.2 - 0 = 0.3 精确成立
    expect(billEquation(detail({ opening: '0.10', accrued: '0.20', adjusted: '0', allocated: '0', closing: '0.30' }))!.balanced).toBe(true)
    expect(billEquation(detail({ opening: 'x' }))).toBeNull()
    expect(billEquation(null)).toBeNull()
  })
})

describe('状态标签与筛选参数白名单', () => {
  it('状态徽章、可确认/可异议状态判断与明细类别标签', () => {
    expect(billStatusMeta('published').label).toContain('待确认')
    expect(billStatusMeta('disputed').label).toContain('异议')
    expect(billStatusMeta('confirmed').className).toBe('bill-badge-confirmed')
    expect(billStatusMeta('replaced').shortLabel).toBe('已替代')
    expect(billStatusMeta('mystery').label).toBe('mystery')
    expect(billStatusMeta('').className).toBe('bill-badge-neutral')

    expect(isDraftBillStatus('draft')).toBe(true)
    expect(canConfirmBillStatus('published')).toBe(true)
    expect(canConfirmBillStatus('disputed')).toBe(false)
    expect(canConfirmBillStatus('replaced')).toBe(false)
    expect(canSubmitDisputeOnStatus('published')).toBe(true)
    expect(canSubmitDisputeOnStatus('disputed')).toBe(true)
    expect(canSubmitDisputeOnStatus('confirmed')).toBe(false)

    expect(billLineKindLabel('ar')).toBe('应收明细')
    expect(billLineKindLabel('fund')).toBe('资金核销明细')
    expect(billLineKindLabel('invoice')).toBe('发票明细')
    expect(billLineKindLabel('other')).toBe('other')
    expect(billLineKindLabel(null)).toBe('明细')
  })

  it('buildBillListQuery 只输出 015 允许的查询参数并校验范围', () => {
    expect(buildBillListQuery({})).toEqual({ limit: '20' })
    expect(buildBillListQuery({ entityId: E1, startsOn: '2026-12-01', endsOn: '2026-12-31', cursor: ' abc ', limit: 50 })).toEqual({
      limit: '50',
      entity_id: E1,
      starts_on: '2026-12-01',
      ends_on: '2026-12-31',
      cursor: 'abc',
    })
    expect(() => buildBillListQuery({ limit: 0 })).toThrow('limit')
    expect(() => buildBillListQuery({ limit: 101 })).toThrow('limit')
    expect(() => buildBillListQuery({ limit: 1.5 })).toThrow('limit')
    expect(() => buildBillListQuery({ entityId: 'bad-id' })).toThrow('UUID')
    expect(() => buildBillListQuery({ startsOn: '2026-02-29' })).toThrow('YYYY-MM-DD')
    expect(() => buildBillListQuery({ endsOn: '2026/12/31' })).toThrow('YYYY-MM-DD')
    expect(() => buildBillListQuery({ startsOn: '2026-12-31', endsOn: '2026-12-01' })).toThrow('晚于')

    expect(isIsoDateString('2028-02-29')).toBe(true)
    expect(isIsoDateString('2028-13-01')).toBe(false)
  })

  it('URL 深链读写只认白名单键，忽略金额、原因、数组或非法值', () => {
    const read = readBillRouteQuery({
      entity_id: E1,
      starts_on: '2026-12-01',
      ends_on: 'bad-date',
      id: B2,
      amount: '999999',
      reason: '不该进URL',
    })
    expect(read).toEqual({ entityId: E1, startsOn: '2026-12-01', endsOn: '', selectedId: B2 })
    expect(readBillRouteQuery({ entity_id: ['bad', E1], id: 'not-uuid' })).toEqual({
      entityId: '',
      startsOn: '',
      endsOn: '',
      selectedId: '',
    })
    expect(readBillRouteQuery(undefined).entityId).toBe('')

    const q = buildBillRouteQuery({ entityId: E1, startsOn: '2026-12-01', selectedId: B1 })
    expect(Object.keys(q).sort()).toEqual(['entity_id', 'id', 'starts_on'])
  })

  it('同主体最新版本与更高版本查找（排除 replaced）', () => {
    const items = [
      summary(B1, 1, 'replaced'),
      summary(B2, 2, 'confirmed'),
      summary(B3, 3, 'published'),
      { ...summary('c3000000-0000-4000-8000-000000000009', 9, 'published'), entity_id: E2 },
    ]
    expect(findNewestActiveBillForEntity(items, E1)?.id).toBe(B3)
    expect(findNewestActiveBillForEntity(items, 'ffffffff-0000-4000-8000-000000000099')).toBeNull()
    expect(findHigherPublishedBill(items, items[0])?.id).toBe(B3)
    expect(findHigherPublishedBill(items, items[2])).toBeNull()
    expect(findHigherPublishedBill(items, null)).toBeNull()
  })
})

describe('017 / 018 请求体构造与幂等、If-Match 头解析', () => {
  const lines = detail().lines

  it('017 仅生成 { line_id, amount, reason }，line_id 必须在披露明细内，金额校验严格', () => {
    const ok = buildBillDisputeBody({ lineId: L1, amount: '50.25', reason: '金额与合同报价不一致' }, lines)
    expect(ok.ok).toBe(true)
    if (ok.ok) expect(Object.keys(ok.body).sort()).toEqual(['amount', 'line_id', 'reason'])

    const badLine = buildBillDisputeBody({ lineId: B3, amount: '10', reason: '不在披露行' }, lines)
    expect(badLine.ok).toBe(false)
    if (!badLine.ok) expect(badLine.errors.lineId).toBeTruthy()

    for (const badAmt of ['0', '0.00', '-5', 'abc', '10.999', '']) {
      const r = buildBillDisputeBody({ lineId: L1, amount: badAmt, reason: 'x' }, lines)
      expect(r.ok).toBe(false)
    }
    // 超额：单行上限 1000，填 1000.01 拦截
    const over = buildBillDisputeBody({ lineId: L1, amount: '1000.01', reason: '超额测试' }, lines)
    expect(over.ok).toBe(false)

    expect(buildBillDisputeBody({ lineId: L1, amount: '10', reason: '  ' }, lines).ok).toBe(false)
    expect(buildBillDisputeBody({ lineId: L1, amount: '10', reason: 'x'.repeat(1001) }, lines).ok).toBe(false)
  })

  it('BFF pickBillDisputeBodyFields 强制剥离 proof_id 等任何附件/多余字段', () => {
    const picked = pickBillDisputeBodyFields({ line_id: L1, amount: '20.00', reason: '文字异议', proof_id: 'file-secret-1', id: 'hack' })
    expect(picked).toEqual({ line_id: L1, amount: '20.00', reason: '文字异议' })
    expect('proof_id' in picked!).toBe(false)
    expect(pickBillDisputeBodyFields(null)).toBeNull()
    expect(pickBillDisputeBodyFields({ line_id: L1, amount: 20, reason: 'x' })).toBeNull()
  })

  it('018 严格只发送 { revision }（body 不含 row_version），If-Match 解析拒绝非法值', () => {
    const built = buildBillConfirmBody({ revision: 3 })
    expect(built.ok).toBe(true)
    if (built.ok) expect(built.body).toEqual({ revision: 3 })
    expect(buildBillConfirmBody({ revision: 0 }).ok).toBe(false)
    expect(buildBillConfirmBody({ revision: 2.5 }).ok).toBe(false)
    expect(buildBillConfirmBody({ revision: Number('abc') }).ok).toBe(false)

    expect(pickBillConfirmBodyFields({ revision: 4, row_version: 99 })).toEqual({ revision: 4 })
    expect(pickBillConfirmBodyFields({ revision: '4' })).toBeNull()
    expect(pickBillConfirmBodyFields(undefined)).toBeNull()

    expect(parseIfMatchHeader('"7"')).toBe('7')
    expect(parseIfMatchHeader('  "12"  ')).toBe('12')
    expect(parseIfMatchHeader('8')).toBe('8')
    expect(parseIfMatchHeader('0')).toBeNull()
    expect(parseIfMatchHeader('')).toBeNull()
    expect(parseIfMatchHeader('"7" "8"')).toBeNull()
    expect(parseIfMatchHeader(undefined)).toBeNull()
  })
})

describe('错误提示映射：旧版确认、未决异议、跨客户隐藏、无权限与幂等重试策略', () => {
  it('06_018_OLD_REVISION 在 409（后端实现 guard）与 422（部分映射）下都给出旧版明确提示并强制重置勾选', () => {
    for (const status of [409, 422]) {
      const v = billPortalErrorView(status, '06_018_OLD_REVISION', 'old revision', { context: 'confirm', requestId: 'req-old' })
      expect(v.kind).toBe('old_revision')
      expect(v.resetConfirmAck).toBe(true)
      expect(v.reloadLatest).toBe(true)
      expect(v.title).toContain('06_018_OLD_REVISION')
      expect(v.message).toContain('不会替您自动确认')
      expect(v.requestId).toBe('req-old')
    }
  })

  it('06_018_DISPUTE_OPEN 明确提示先处理异议、不伪造成功并重置确认勾选', () => {
    const v = billPortalErrorView(409, '06_018_DISPUTE_OPEN', '存在未决异议', { context: 'confirm' })
    expect(v.kind).toBe('dispute_open')
    expect(v.resetConfirmAck).toBe(true)
    expect(v.reloadLatest).toBe(true)
    expect(v.title).toContain('暂不能确认')
    expect(v.message).toContain('异议')
  })

  it('06_016_STATEMENT_HIDDEN（422）与跨客户 404 详情返回完全一致口径并清空金额', () => {
    const v422 = billPortalErrorView(422, '06_016_STATEMENT_HIDDEN', '隐藏', { context: 'detail' })
    const v404 = billPortalErrorView(404, '', 'not found', { context: 'detail' })
    expect(v422.kind).toBe('hidden')
    expect(v404.kind).toBe('hidden')
    expect(v422.message).toBe(hiddenUniformMessage())
    expect(v404.message).toBe(hiddenUniformMessage())
    expect(v422.clearDetail).toBe(true)
    expect(v422.title).not.toContain('存在')
  })

  it('无权限 403：查询时清空列表且绝不用空态冒充；确认 403 标记 confirmDeniedAction 隐藏确认按钮', () => {
    const q403 = billPortalErrorView(403, 'FORBIDDEN', 'forbidden', { context: 'query' })
    expect(q403.kind).toBe('forbidden')
    expect(q403.clearList).toBe(true)
    expect(q403.clearDetail).toBe(true)
    expect(q403.message).toContain('不会把权限不足伪装成')

    const c403 = billPortalErrorView(403, 'FORBIDDEN', 'forbidden', { context: 'confirm' })
    expect(c403.confirmDeniedAction).toBe(true)
    expect(c403.resetConfirmAck).toBe(true)
    expect(c403.clearDetail).toBe(false) // 保留客户本就有权阅读的账单详情
    expect(c403.message).toContain('portal_confirm')

    const d403 = billPortalErrorView(403, 'FORBIDDEN', 'forbidden', { context: 'dispute' })
    expect(d403.kind).toBe('forbidden')
    expect(d403.keepDisputeForm).toBe(true)
    expect(d403.confirmDeniedAction).toBe(false)

    // CSRF 不是权限不足，单独提示刷新令牌且沿用原幂等键
    for (const cc of ['CSRF_REQUIRED', 'CSRF_FAILED']) {
      const csrf = billPortalErrorView(403, cc, '', { context: 'confirm' })
      expect(csrf.kind).toBe('validation')
      expect(csrf.rotateIdempotencyKey).toBe(false)
    }
  })

  it('06_015_STATEMENT_SCOPE 清主体筛选并明示；06_017_DISPUTE_EXCESS 保留异议表单', () => {
    const scope = billPortalErrorView(422, '06_015_STATEMENT_SCOPE', 'scope', { context: 'query' })
    expect(scope.kind).toBe('scope')
    expect(scope.clearEntityFilter).toBe(true)
    expect(scope.clearList).toBe(true)

    const excess = billPortalErrorView(409, '06_017_DISPUTE_EXCESS', '超额', { context: 'dispute' })
    expect(excess.kind).toBe('dispute_excess')
    expect(excess.keepDisputeForm).toBe(true)
  })

  it('网络/5xx 保留原幂等键重试（rotateIdempotencyKey=false）；KEY_CONFLICT 换键', () => {
    for (const st of [0, 500, 502, 503]) {
      const n = billPortalErrorView(st, 'UPSTREAM_UNAVAILABLE', '网络错误', { context: 'dispute' })
      expect(n.kind).toBe('network')
      expect(n.rotateIdempotencyKey).toBe(false)
      expect(n.keepDisputeForm).toBe(true)
    }
    expect(billPortalErrorView(0, 'NETWORK_ERROR', '').rotateIdempotencyKey).toBe(false)

    const kc = billPortalErrorView(409, 'KEY_CONFLICT', 'conflict', { context: 'confirm' })
    expect(kc.kind).toBe('key_conflict')
    expect(kc.rotateIdempotencyKey).toBe(true)
    expect(kc.resetConfirmAck).toBe(true)
  })

  it('412 STALE_VERSION 区分确认与异议表单策略；428 VERSION_REQUIRED 提示重读', () => {
    const sConfirm = billPortalErrorView(412, 'STALE_VERSION', '', { context: 'confirm' })
    expect(sConfirm.kind).toBe('stale')
    expect(sConfirm.resetConfirmAck).toBe(true)
    expect(sConfirm.reloadLatest).toBe(true)

    const sDisp = billPortalErrorView(412, 'STALE_VERSION', '', { context: 'dispute' })
    expect(sDisp.resetConfirmAck).toBe(false)
    expect(sDisp.keepDisputeForm).toBe(true)

    expect(billPortalErrorView(428, 'VERSION_REQUIRED', '', { context: 'confirm' }).kind).toBe('version_required')
  })

  it('其余分支：登录 401、游标、筛选、INVALID_FIELD issues、状态机、通用 404/409 与 billErrorFromUnknown', () => {
    const login = billPortalErrorView(401, 'UNAUTHORIZED', '过期', { context: 'query' })
    expect(login.kind).toBe('login')
    expect(login.clearList).toBe(true)

    expect(billPortalErrorView(400, '06_015_CURSOR', '').kind).toBe('cursor')
    expect(billPortalErrorView(400, 'SOME_CURSOR', '').kind).toBe('cursor')
    expect(billPortalErrorView(422, '06_015_FILTER', '').kind).toBe('filter')
    expect(billPortalErrorView(422, 'X_FILTER', '').kind).toBe('filter')

    const inv = billPortalErrorView(422, 'INVALID_FIELD', '默认消息', {
      context: 'dispute',
      issues: [{ field: 'amount', message: '精度超限' }, '普通字符串', { msg: '备用msg' }],
    })
    expect(inv.kind).toBe('validation')
    expect(inv.message).toContain('amount：精度超限')

    expect(billPortalErrorView(422, 'INVALID_FIELD', '纯消息', { issues: 'not-array' }).message).toBe('纯消息')
    expect(billPortalErrorView(400, 'IDEMPOTENCY_REQUIRED', '').kind).toBe('validation')
    expect(billPortalErrorView(409, '06_017_STATE', '').kind).toBe('state')
    expect(billPortalErrorView(409, '06_018_STATE', '').kind).toBe('state')
    expect(billPortalErrorView(409, '06_018_CONFIRMED', '').kind).toBe('state')
    expect(billPortalErrorView(404, 'OTHER_404', '找不到页面', { context: 'query' }).kind).toBe('not_found')
    expect(billPortalErrorView(409, 'OTHER_GUARD', '业务冲突', { context: 'query' }).kind).toBe('business')
    expect(billPortalErrorView(500, 'UPSTREAM_UNAVAILABLE', '').rotateIdempotencyKey).toBe(false)

    expect(billErrorFromUnknown({ status: 409, code: '06_018_DISPUTE_OPEN', message: '有异议' }, 'confirm').kind).toBe('dispute_open')
    expect(billErrorFromUnknown({ status: 403, data: { code: 'FORBIDDEN' } }, 'query').code).toBe('FORBIDDEN')
    expect(billErrorFromUnknown(new Error('断网'), 'query').kind).toBe('network')
    expect(billErrorFromUnknown('字符串异常', 'query').kind).toBe('network')
  })
})
