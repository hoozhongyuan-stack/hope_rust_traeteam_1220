import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { configureHttpSession } from '@/lib/http'
import { buildFinListQuery, listFinPage } from '@/lib/apiFinance'
import {
  actionDispute,
  actionStatement,
  createStatement,
  findS3Records,
  getS3Record,
  listS3Lookup,
  listS3Page,
} from '@/lib/apiFinanceS3'
import {
  FIN_S3_RESOURCE_SPECS,
  S3_ACTION_SPECS,
  actionSpecWithTarget,
  buildConflictComparisonRows,
  buildStatementActionBody,
  computeStatementEquation,
  dispute087FieldView,
  disputeStatusMeta,
  filterLoadedStatements,
  findHigherActiveVersion,
  groupStatementVersions,
  isMaskedFieldText,
  isPendingDisputeStatus,
  isReplaceableStatementStatus,
  isStaleVersionError,
  isVersionRequiredError,
  positiveMoneyOrZero,
  replaceTailCodeForStatus,
  rowVersionOf,
  statementActionLabel,
  statementLineKindLabel,
  statementStatusMeta,
  sumPendingDisputeAmount,
  validateCreateStatement,
  type CreateStatementInput,
} from '@/lib/financeS3Rules'
import { MODULE6_S3_PAGES, financeS3PageByCode } from '@/lib/financeS3Catalog'
import { MODULE6_S2_PAGES } from '@/lib/financeS2Catalog'
import { MODULE6_PAGES } from '@/lib/financeCatalog'
import { financeS3ChildRoutes } from '@/router/financeS3Routes'

const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'
const U3 = '33333333-3333-4333-8333-333333333333'
const U4 = '44444444-4444-4444-8444-444444444444'

describe('UI-06-09 页面目录、路由元信息与 S2/S1 隔离（§11.3.1 / §11.10.2）', () => {
  it('MODULE6_S3_PAGES 仅含 UI-06-09 /finance/statements，permission 为 API-06-060 且不写 anyPermissions', () => {
    expect(MODULE6_S3_PAGES).toHaveLength(1)
    const p = MODULE6_S3_PAGES[0]
    expect(p.uiCode).toBe('UI-06-09')
    expect(p.path).toBe('/finance/statements')
    expect(p.routeName).toBe('finance-statements')
    expect(p.permission).toBe('API-06-060')
    expect(p.anyPermissions).toBeUndefined()
    expect(financeS3PageByCode('UI-06-09')).toBe(p)
    expect(financeS3PageByCode('UI-06-10')).toBeUndefined()
  })

  it('S3 子路由使用 permission=API-06-060（不与 anyPermissions 串联），且不污染 S1/S2 目录', () => {
    expect(financeS3ChildRoutes).toHaveLength(1)
    const r = financeS3ChildRoutes[0]
    expect(r.path).toBe('finance/statements')
    expect(r.name).toBe('finance-statements')
    expect(r.meta).toMatchObject({ title: '对账版本与异议办理', uiCode: 'UI-06-09', staffOnly: true, permission: 'API-06-060' })
    expect('anyPermissions' in (r.meta || {})).toBe(false)
    expect(MODULE6_S2_PAGES.map((p) => p.uiCode)).toEqual(['UI-06-07', 'UI-06-08'])
    expect(MODULE6_PAGES.some((p) => p.path === '/finance/statements')).toBe(false)
  })
})

describe('FIN_S3_RESOURCE_SPECS 与 query.rs 060～063 筛选白名单一致', () => {
  it('白名单字段精确匹配 query.rs', () => {
    expect(Object.keys(FIN_S3_RESOURCE_SPECS.fin_statement.filters)).toEqual(['previous_id', 'entity_id', 'status'])
    expect(Object.keys(FIN_S3_RESOURCE_SPECS.fin_statement_line.filters)).toEqual(['statement_id'])
    expect(Object.keys(FIN_S3_RESOURCE_SPECS.fin_dispute.filters)).toEqual(['line_id', 'applicant_id', 'status'])
    expect(Object.keys(FIN_S3_RESOURCE_SPECS.fin_statement_action.filters)).toEqual(['statement_id', 'actor_id'])
  })

  it('buildFinListQuery 支持 S3 资源，拒绝未开放过滤字段（060 不支持 customer_id/starts_on/statement_id）', () => {
    const q = buildFinListQuery('fin_statement', { filters: { status: 'published', entity_id: U1 }, limit: 20 })
    expect(q).toEqual({ limit: 20, status: 'published', entity_id: U1 })
    expect(() => buildFinListQuery('fin_statement', { filters: { customer_id: U2 } })).toThrow('06_060_FILTER')
    expect(() => buildFinListQuery('fin_statement', { filters: { starts_on: '2026-12-01' } })).toThrow('不支持筛选字段')
    expect(() => buildFinListQuery('fin_statement', { filters: { statement_id: U2 } })).toThrow('不支持筛选字段')
    expect(() => buildFinListQuery('fin_statement', { filters: { status: 'not_a_status' } })).toThrow('不在允许范围')
    expect(() => buildFinListQuery('fin_dispute', { filters: { status: 'deleted' } })).toThrow()
  })
})

describe('状态与标签映射', () => {
  it('对账单五种状态映射完整，未知状态兜底 info', () => {
    expect(statementStatusMeta('draft')).toMatchObject({ label: '草稿', type: 'info' })
    expect(statementStatusMeta('published')).toMatchObject({ label: '已发布', type: 'success' })
    expect(statementStatusMeta('disputed')).toMatchObject({ label: '异议中', type: 'warning' })
    expect(statementStatusMeta('confirmed')).toMatchObject({ label: '已确认', type: 'success' })
    expect(statementStatusMeta('replaced')).toMatchObject({ label: '已替代', type: 'info' })
    expect(statementStatusMeta('weird').label).toBe('weird')
    expect(statementStatusMeta(null).label).toBe('—')
  })

  it('异议状态、凭据动作、明细类别与动作码判断', () => {
    expect(disputeStatusMeta('open').label).toBe('待处理')
    expect(disputeStatusMeta('processing').label).toBe('处理中')
    expect(disputeStatusMeta('resolved').type).toBe('success')
    expect(disputeStatusMeta('other').type).toBe('info')
    expect(statementActionLabel('publish')).toBe('定版发布')
    expect(statementActionLabel('resolve')).toBe('解决异议恢复发布')
    expect(statementActionLabel('confirm')).toBe('客户在线确认')
    expect(statementActionLabel('replace')).toBe('替代旧版')
    expect(statementActionLabel('offline')).toBe('offline')
    expect(statementLineKindLabel('ar')).toBe('应收明细')
    expect(statementLineKindLabel('fund')).toBe('资金明细')
    expect(statementLineKindLabel('invoice')).toBe('发票明细')
    expect(statementLineKindLabel('')).toBe('—')
    expect(isPendingDisputeStatus('open')).toBe(true)
    expect(isPendingDisputeStatus('processing')).toBe(true)
    expect(isPendingDisputeStatus('resolved')).toBe(false)

    expect(replaceTailCodeForStatus('published')).toBe('sm0621-1-a05')
    expect(replaceTailCodeForStatus('disputed')).toBe('sm0621-1-a06')
    expect(replaceTailCodeForStatus('confirmed')).toBe('sm0621-1-a07')
    expect(replaceTailCodeForStatus('draft')).toBeNull()
    expect(replaceTailCodeForStatus('replaced')).toBeNull()
    expect(isReplaceableStatementStatus('confirmed')).toBe(true)
    expect(isReplaceableStatementStatus('draft')).toBe(false)
  })
})

describe('精确金额计算（BigInt，无 f64 浮点误差）', () => {
  it('closing = opening + accrued + adjusted - allocated，且 0.1+0.2 精确等于 0.30', () => {
    const eq = computeStatementEquation({ opening: '0.10', accrued: '0.20', adjusted: '-0.05', allocated: '0.05', closing: '0.20' })
    expect(eq).toMatchObject({ ready: true, balanced: true, expectedClosing: '0.20', diff: '0.00' })

    const bad = computeStatementEquation({ opening: '1000.00', accrued: '200.00', adjusted: '0', allocated: '100.00', closing: '1200.00' })
    expect(bad.balanced).toBe(false)
    expect(bad.expectedClosing).toBe('1100.00')
    expect(bad.diff).toBe('100.00')

    expect(computeStatementEquation({ opening: '1' }).ready).toBe(false)
    expect(computeStatementEquation(null).ready).toBe(false)
    expect(computeStatementEquation({ opening: 'abc', accrued: '0', adjusted: '0', allocated: '0', closing: '0' }).ready).toBe(false)
  })

  it('未结异议合计只累加 open/processing 且按分四舍五入', () => {
    const total = sumPendingDisputeAmount([
      { status: 'open', amount: '100.10' },
      { status: 'processing', amount: '50.20' },
      { status: 'resolved', amount: '999.99' },
      { status: 'open', amount: 'bad' },
    ])
    expect(total).toBe('150.30')
    expect(sumPendingDisputeAmount([])).toBe('0.00')
    expect(positiveMoneyOrZero('0.01')).toBe(true)
    expect(positiveMoneyOrZero('0')).toBe(false)
    expect(positiveMoneyOrZero('-1')).toBe(false)
  })
})

describe('版本链分组、客户端筛选与更高有效版本识别', () => {
  const rows = [
    { id: U1, statement_no: 'DZ-1', revision: 1, status: 'replaced', customer_id: U3, starts_on: '2026-11-01', ends_on: '2026-11-30', updated_at: '2026-11-30' },
    { id: U2, statement_no: 'DZ-1', revision: 2, status: 'published', customer_id: U3, starts_on: '2026-11-01', ends_on: '2026-11-30', updated_at: '2026-12-02' },
    { id: U3, statement_no: 'DZ-2', revision: 1, status: 'draft', customer_id: U4, starts_on: '2026-12-01', ends_on: '2026-12-31', updated_at: '2026-12-05' },
  ]

  it('按 statement_no 分组、组内 revision 降序、组间按最新更新时间排序', () => {
    const g = groupStatementVersions(rows)
    expect(g.map((x) => x.statementNo)).toEqual(['DZ-2', 'DZ-1'])
    expect(g[1].versions.map((r) => r.revision)).toEqual([2, 1])
    expect(findHigherActiveVersion(rows, rows[0])?.id).toBe(U2)
    expect(findHigherActiveVersion(rows, rows[1])).toBeNull()
    expect(findHigherActiveVersion(rows, null)).toBeNull()
  })

  it('客户端视图筛选（客户/期间重叠/单号/隐藏草稿）', () => {
    expect(filterLoadedStatements(rows, { customerId: U4 }).map((r) => r.id)).toEqual([U3])
    expect(filterLoadedStatements(rows, { statementNo: 'dz-2' }).map((r) => r.id)).toEqual([U3])
    expect(filterLoadedStatements(rows, { hideDraft: true }).map((r) => r.revision)).toEqual([1, 2])
    expect(filterLoadedStatements(rows, { startsOn: '2026-12-01', endsOn: '2026-12-10' }).map((r) => r.id)).toEqual([U3])
    expect(filterLoadedStatements(rows, { startsOn: '2027-01-01' })).toEqual([])
    expect(filterLoadedStatements(rows, {})).toHaveLength(3)
  })
})

describe('014 创建表单校验与动作表单规则（036/039 仅这两个支持 conclusion）', () => {
  const base: CreateStatementInput = { entity_id: U1, customer_id: U2, currency: 'cny', starts_on: '2026-12-01', ends_on: '2026-12-31' }

  it('生成标准 014 请求体，currency 转大写，空 contract_id 不发送', () => {
    const r = validateCreateStatement({ ...base, contract_id: '  ', previous_id: '' })
    expect(r.ok).toBe(true)
    expect(r.body).toEqual({ entity_id: U1, customer_id: U2, currency: 'CNY', starts_on: '2026-12-01', ends_on: '2026-12-31' })
    expect(r.body && 'previous_id' in r.body).toBe(false)
  })

  it('拒绝非法 UUID、非法日历日期、倒置区间、非法币种与非法 previous_id', () => {
    expect(validateCreateStatement({ ...base, entity_id: 'bad' }).errors.entity_id).toBeTruthy()
    expect(validateCreateStatement({ ...base, customer_id: 'bad' }).errors.customer_id).toBeTruthy()
    expect(validateCreateStatement({ ...base, currency: 'YUAN' }).errors.currency).toBeTruthy()
    expect(validateCreateStatement({ ...base, starts_on: '2027-02-29' }).errors.starts_on).toBeTruthy()
    expect(validateCreateStatement({ ...base, ends_on: '2026-11-30' }).errors.ends_on).toBeTruthy()
    expect(validateCreateStatement({ ...base, contract_id: 'bad' }).errors.contract_id).toBeTruthy()
    expect(validateCreateStatement({ ...base, previous_id: 'bad' }).errors.previous_id).toBeTruthy()
    const okPrev = validateCreateStatement({ ...base, previous_id: U4, contract_id: U3 })
    expect(okPrev.ok).toBe(true)
    expect(okPrev.body?.previous_id).toBe(U4)
    expect(okPrev.body?.contract_id).toBe(U3)
  })

  it('actionSpecWithTarget 精确限制起始状态与 037 尾码', () => {
    expect(actionSpecWithTarget('publish', 'draft')?.code).toBe('sm0621-1-a01')
    expect(actionSpecWithTarget('publish', 'published')).toBeNull()
    expect(actionSpecWithTarget('resolve', 'disputed')?.code).toBe('sm0621-1-a03')
    expect(actionSpecWithTarget('resolve', 'draft')).toBeNull()
    expect(actionSpecWithTarget('replace', 'published')?.code).toBe('sm0621-1-a05')
    expect(actionSpecWithTarget('replace', 'disputed')?.code).toBe('sm0621-1-a06')
    expect(actionSpecWithTarget('replace', 'confirmed')?.code).toBe('sm0621-1-a07')
    expect(actionSpecWithTarget('replace', 'draft')).toBeNull()
    expect(actionSpecWithTarget('disputeAccept', 'open')?.code).toBe('sm0623-1-a01')
    expect(actionSpecWithTarget('disputeAccept', 'processing')).toBeNull()
    expect(actionSpecWithTarget('disputeResolve', 'processing')?.code).toBe('sm0623-1-a02')
    expect(actionSpecWithTarget('disputeResolve', 'open')).toBeNull()
  })

  it('035/038/037 不带 conclusion 键；036/039 强制 conclusion 1～1000；037 approval_id 选填且校验 UUID', () => {
    const pub = buildStatementActionBody(S3_ACTION_SPECS.publish, { reason: ' 核对无误 ', conclusion: '不该发送' })
    expect(pub.ok).toBe(true)
    expect(pub.body).toEqual({ reason: '核对无误' })

    const accept = buildStatementActionBody(S3_ACTION_SPECS.disputeAccept, { reason: '接办核实' })
    expect(accept.body).toEqual({ reason: '接办核实' })

    const resOk = buildStatementActionBody(S3_ACTION_SPECS.resolve, { reason: '异议处理完毕', conclusion: '三条异议均已答复并 resolved' })
    expect(resOk.ok).toBe(true)
    expect(resOk.body).toEqual({ reason: '异议处理完毕', conclusion: '三条异议均已答复并 resolved' })

    const resMissing = buildStatementActionBody(S3_ACTION_SPECS.resolve, { reason: '原因' })
    expect(resMissing.ok).toBe(false)
    expect(resMissing.conclusionError).toContain('1～1000')

    const dispMissing = buildStatementActionBody(S3_ACTION_SPECS.disputeResolve, { reason: '答复' })
    expect(dispMissing.ok).toBe(false)
    expect(buildStatementActionBody(S3_ACTION_SPECS.disputeResolve, { reason: 'a'.repeat(501) }).ok).toBe(false)
    expect(buildStatementActionBody(S3_ACTION_SPECS.disputeResolve, { reason: 'r', conclusion: 'c'.repeat(1001) }).ok).toBe(false)
    expect(buildStatementActionBody(S3_ACTION_SPECS.disputeResolve, { reason: '', conclusion: 'ok' }).ok).toBe(false)

    const rep1 = buildStatementActionBody(S3_ACTION_SPECS.replace, { reason: '替代原因', approvalId: U4 })
    expect(rep1.body).toEqual({ reason: '替代原因', approval_id: U4 })
    const rep2 = buildStatementActionBody(S3_ACTION_SPECS.replace, { reason: '替代原因', approvalId: ' ' })
    expect(rep2.body).toEqual({ reason: '替代原因' })
    expect(buildStatementActionBody(S3_ACTION_SPECS.replace, { reason: '替代原因', approvalId: 'bad-uuid' }).ok).toBe(false)
  })
})

describe('412/428 判断、对照卡行与审计字段提取', () => {
  it('识别 412 STALE_VERSION 与 428 VERSION_REQUIRED', () => {
    expect(isStaleVersionError({ status: 412 })).toBe(true)
    expect(isStaleVersionError({ code: 'STALE_VERSION' })).toBe(true)
    expect(isStaleVersionError({ status: 409 })).toBe(false)
    expect(isVersionRequiredError({ status: 428 })).toBe(true)
    expect(isVersionRequiredError({ code: 'VERSION_REQUIRED' })).toBe(true)
    expect(isVersionRequiredError(null)).toBe(false)
    expect(rowVersionOf({ row_version: 5 })).toBe(5)
    expect(rowVersionOf({ row_version: 0 })).toBe(0)
    expect(rowVersionOf(null)).toBe(0)
  })

  it('对照卡包含 row_version、状态、金额与表单草稿，server 为空时给出明确提示', () => {
    const c1 = buildConflictComparisonRows(
      'statement',
      { row_version: 2, status: 'draft', closing: '100.00', revision: 1 },
      { row_version: 3, status: 'published', closing: '100.00', revision: 1, updated_at: '2026-12-26' },
      { reason: '提交发布', conclusion: 'x' },
    )
    expect(c1.localRows.some((r) => r.label.includes('row_version') && r.value === '2')).toBe(true)
    expect(c1.localRows.some((r) => r.label.includes('conclusion'))).toBe(true)
    expect(c1.serverRows.some((r) => r.label.includes('最新状态') && r.value.includes('published'))).toBe(true)

    const c2 = buildConflictComparisonRows('dispute', { row_version: 7, status: 'open', amount: '50' }, null, { reason: 'r' })
    expect(c2.localRows.some((r) => r.label.includes('conclusion'))).toBe(false)
    expect(c2.serverRows[0].value).toContain('尚未拉取成功')
  })

  it('D-025 / 087：dispute087FieldView 直接展示 087 reason/decision 全文，isOriginal=true 且文本与原文严格相等', () => {
    const reason = '客户对十一月服务里程碑验收口径有异议（087 原文）'
    const decision = '已核对合同附件与工单记录，维持原金额并附计算说明'
    const vR = dispute087FieldView({ field: 'reason', loading: false, row: { reason, decision } })
    const vD = dispute087FieldView({ field: 'decision', loading: false, row: { reason, decision } })
    expect(vR).toMatchObject({ mode: 'full', text: reason, tagText: '全文', isOriginal: true })
    expect(vD).toMatchObject({ mode: 'full', text: decision, isOriginal: true })
  })

  it('D-025 / 087：掩码（"***" 或 "客***"）判为 masked、isOriginal=false，绝不冒充完整原文', () => {
    expect(isMaskedFieldText('***')).toBe(true)
    expect(isMaskedFieldText('客***')).toBe(true)
    expect(isMaskedFieldText('正常原文')).toBe(false)
    expect(isMaskedFieldText(null)).toBe(false)

    for (const masked of ['***', '客***']) {
      const v = dispute087FieldView({ field: 'reason', loading: false, row: { reason: masked } })
      expect(v.mode).toBe('masked')
      expect(v.isOriginal).toBe(false)
      expect(v.tagText).toBe('已掩码')
      expect(v.text).toContain('非完整原文')
      expect(v.text).toContain(masked)
      // 仅当原文本身就是掩码形态时才不等于被冒充的原文：视图显式标记非原文
      expect(v.text).not.toBe(masked)
    }

    // 保守口径：任何以 *** 结尾的文本都不冒充完整原文
    const tailStars = dispute087FieldView({ field: 'decision', loading: false, row: { decision: '服务验收***' } })
    expect(tailStars.mode).toBe('masked')
    expect(tailStars.isOriginal).toBe(false)
  })

  it('D-025 / 087：field_modes=hidden 省略键时判为 hidden（权限省略），decision 为 null 判为 empty，均非原文', () => {
    // 服务端 hidden 直接从 JSON 删除该键
    const rowNoReason = { decision: null }
    const vHidden = dispute087FieldView({ field: 'reason', loading: false, row: rowNoReason })
    expect(vHidden.mode).toBe('hidden')
    expect(vHidden.isOriginal).toBe(false)
    expect(vHidden.tagText).toBe('权限省略')
    expect(vHidden.text).toContain('省略此键')
    expect(vHidden.text).not.toContain('***')

    const vEmptyDecision = dispute087FieldView({ field: 'decision', loading: false, row: rowNoReason })
    expect(vEmptyDecision.mode).toBe('empty')
    expect(vEmptyDecision.isOriginal).toBe(false)
    expect(vEmptyDecision.text).toContain('尚未形成处理结论')
  })

  it('D-025 / 087：087 加载中、未返回、请求失败与异常类型均不展示任何猜测原文', () => {
    expect(dispute087FieldView({ field: 'reason', loading: true, row: null })).toMatchObject({ mode: 'loading', isOriginal: false })
    expect(dispute087FieldView({ field: 'reason', loading: false, row: null }).text).toContain('087 未返回')
    const errView = dispute087FieldView({ field: 'reason', loading: false, row: undefined, error: 'HTTP 403' })
    expect(errView.mode).toBe('error')
    expect(errView.isOriginal).toBe(false)
    expect(errView.text).toContain('087 详情读取失败')
    const typeErr = dispute087FieldView({ field: 'reason', loading: false, row: { reason: 12345 } })
    expect(typeErr.mode).toBe('error')
    expect(typeErr.isOriginal).toBe(false)
  })
})

describe('apiFinanceS3 真实 HTTP 封装（URL / If-Match / Idempotency-Key / 动作白名单）', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    fetchMock.mockReset()
    vi.stubGlobal('fetch', fetchMock)
    configureHttpSession({
      getCsrfToken: () => 'csrf-s3-test',
      onUnauthorized: () => {},
      onCsrfFailed: () => {},
    })
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    configureHttpSession(null)
  })

  function respondOk(data: unknown) {
    return new Response(JSON.stringify({ request_id: 'req-s3-unit', code: 'OK', message: '成功', status: 'success', data, page: { has_more: false, next_cursor: null, limit: 20 } }), {
      status: 200,
      headers: { 'Content-Type': 'application/json', ETag: '"5"' },
    })
  }

  it('014 createStatement 发送精确字段与显式 Idempotency-Key', async () => {
    fetchMock.mockResolvedValueOnce(respondOk({ statement_id: U1, revision: 1, closing: '100.00' }))
    const body = { entity_id: U1, customer_id: U2, currency: 'CNY', starts_on: '2026-12-01', ends_on: '2026-12-31' }
    const key = '11112222-3333-4444-5555-666677778888'
    const res = await createStatement(body, key)
    expect(res.data.statement_id).toBe(U1)
    const [url, init] = fetchMock.mock.calls[0] as [string, RequestInit]
    expect(url).toBe('/api/v1/staff/statements')
    expect(init.method).toBe('POST')
    const headers = init.headers as Record<string, string>
    expect(headers['Idempotency-Key']).toBe(key)
    expect(headers['X-CSRF-Token']).toBe('csrf-s3-test')
    expect(headers['If-Match']).toBe('"1"')
    expect(JSON.parse(String(init.body))).toEqual(body)
  })

  it('035/037 actionStatement 校验尾码白名单并把 If-Match 设为对账单 row_version', async () => {
    expect(() => actionStatement(U1, 'sm0621-1-a02', { reason: '取消' }, 4)).toThrow('未开放的对账单人工动作尾码')
    expect(() => actionStatement(U1, 'bad-tail', { reason: 'x' }, 4)).toThrow()

    fetchMock.mockResolvedValueOnce(respondOk({ id: U1, status: 'replaced', row_version: 8, action_code: 'sm0621-1-a05', history_id: U4 }))
    const key = 'key-replace-01'
    const r = await actionStatement(U1, 'SM0621-1-A05', { reason: '先发布新版再替代旧版' }, 7, key)
    expect(r.data.status).toBe('replaced')
    const [url, init] = fetchMock.mock.calls[0] as [string, RequestInit]
    expect(url).toBe(`/api/v1/staff/actions/fin-statement/${U1}/sm0621-1-a05`)
    const headers = init.headers as Record<string, string>
    expect(headers['If-Match']).toBe('"7"')
    expect(headers['Idempotency-Key']).toBe(key)
  })

  it('038/039 actionDispute 校验尾码并使用异议 row_version 作为 If-Match', async () => {
    expect(() => actionDispute(U2, 'sm0621-1-a01', { reason: 'x' }, 1)).toThrow('未开放的异议人工动作尾码')
    fetchMock.mockResolvedValueOnce(respondOk({ id: U2, status: 'resolved', row_version: 11, action_code: 'sm0623-1-a02', history_id: U4 }))
    await actionDispute(U2, 'sm0623-1-a02', { reason: '处理完成', conclusion: '已核实核销' }, 10, 'key-disp-1')
    const [url, init] = fetchMock.mock.calls[0] as [string, RequestInit]
    expect(url).toBe(`/api/v1/staff/actions/fin-dispute/${U2}/sm0623-1-a02`)
    expect((init.headers as Record<string, string>)['If-Match']).toBe('"10"')
    expect(JSON.parse(String(init.body))).toEqual({ reason: '处理完成', conclusion: '已核实核销' })
  })

  it('S3 列表、详情、多页拉取与 lookup 调用 060/085 等通用记录端点', async () => {
    fetchMock.mockResolvedValueOnce(respondOk({ items: [{ id: U1, status: 'published' }] }))
    await listS3Page('fin_statement', { filters: { status: 'published' }, limit: 10 })
    expect(String(fetchMock.mock.calls[0][0])).toContain('/api/v1/staff/records/fin-statement?')
    expect(String(fetchMock.mock.calls[0][0])).toContain('status=published')

    fetchMock.mockResolvedValueOnce(respondOk({ id: U1, status: 'published', row_version: 2 }))
    const d = await getS3Record('fin_statement', U1)
    expect(d.status).toBe('published')
    expect(String(fetchMock.mock.calls[1][0])).toBe(`/api/v1/staff/records/fin-statement/${U1}`)

    expect(() => listS3Page('unknown_resource' as never)).toThrow('未登记的 S3 财务资源')

    fetchMock.mockResolvedValueOnce(respondOk({ items: [{ id: U2, statement_id: U1 }] }))
    const many = await findS3Records('fin_statement_line', { statement_id: U1 }, { hydrateDetails: false })
    expect(many.items).toHaveLength(1)
    expect(String(fetchMock.mock.calls[2][0])).toContain('statement_id=' + U1)

    fetchMock.mockResolvedValueOnce(respondOk({ items: [{ id: U3, name: '测试主体' }] }))
    const opts = await listS3Lookup('sys-entity', { limit: 50 })
    expect(opts).toHaveLength(1)
    expect(String(fetchMock.mock.calls[3][0])).toContain('/api/v1/staff/records/sys-entity')
  })

  it('apiFinance.listFinPage 对 S3 资源走通 060 列表 + 085 详情合并分支', async () => {
    fetchMock.mockResolvedValueOnce(respondOk({ items: [{ id: U1, revision: 1 }] }))
    fetchMock.mockResolvedValueOnce(respondOk({ id: U1, revision: 1, closing: '88.00', status: 'published' }))
    const res = await listFinPage('fin_statement', { filters: { status: 'published' }, hydrateDetails: true })
    expect(res.items[0].closing).toBe('88.00')
    expect(fetchMock).toHaveBeenCalledTimes(2)
  })
})
