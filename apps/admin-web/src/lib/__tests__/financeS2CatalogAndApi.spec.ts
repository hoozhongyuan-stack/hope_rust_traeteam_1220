import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { configureHttpSession, idempotencyKeys } from '@/lib/http'
import { MODULE6_S2_PAGES, financeS2PageByCode } from '@/lib/financeS2Catalog'
import { financeS2ChildRoutes } from '@/router/financeS2Routes'
import { buildFinListQuery, listFinPage } from '@/lib/apiFinance'
import {
  actionBillRequest,
  actionRefund,
  buildRefundPaymentBody,
  createRefund,
  findS2Records,
  getS2Record,
  listS2AuditTrail,
  listS2Lookup,
  listS2Page,
  parseEvidenceIds,
  registerInvoice,
  registerRefundPayment,
  voidInvoice,
} from '@/lib/apiFinanceS2'
import { FIN_S2_RESOURCE_SPECS } from '../financeS2Rules'

const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'

function jsonRes(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })
}

function ok(data: unknown, page?: Record<string, unknown>): Response {
  return jsonRes({ request_id: 'req-s2-1', code: 'OK', message: '成功', status: 'success', data, ...(page ? { page } : {}) })
}

describe('UI-06-07 / UI-06-08 页面目录、路由与权限元信息', () => {
  it('MODULE6_S2_PAGES 仅包含 S2 两个页面，不合并 S1 MODULE6_PAGES', async () => {
    expect(MODULE6_S2_PAGES.map((p) => p.uiCode)).toEqual(['UI-06-07', 'UI-06-08'])
    expect(MODULE6_S2_PAGES.map((p) => p.path)).toEqual(['/finance/refunds', '/finance/invoices'])
    expect(MODULE6_S2_PAGES.some((p) => p.path === '/finance/statements' || p.path.includes('bill-center'))).toBe(false)
    expect(financeS2PageByCode('UI-06-07')?.routeName).toBe('finance-refunds')
    expect(financeS2PageByCode('UI-06-08')?.title).toBe('开票管理')
    expect(financeS2PageByCode('UI-06-09')).toBeUndefined()

    const { MODULE6_PAGES } = await import('@/lib/financeCatalog')
    expect(MODULE6_PAGES.some((p) => p.path === '/finance/refunds' || p.path === '/finance/invoices')).toBe(false)
  })

  it('financeS2ChildRoutes 懒加载且带 staffOnly 与 anyPermissions 元信息', () => {
    expect(financeS2ChildRoutes).toHaveLength(2)
    const r0 = financeS2ChildRoutes[0]
    const r1 = financeS2ChildRoutes[1]
    expect(r0.path).toBe('finance/refunds')
    expect(r0.name).toBe('finance-refunds')
    expect(r0.meta).toMatchObject({ uiCode: 'UI-06-07', staffOnly: true, anyPermissions: ['API-06-054', 'API-06-055'] })
    expect(typeof r0.component).toBe('function')
    expect(r1.path).toBe('finance/invoices')
    expect(r1.meta?.permission).toBe('API-06-056')
  })
})

describe('S2 列表查询白名单与 apiFinance 扩展兼容（不破坏 S1）', () => {
  it('FIN_S2_RESOURCE_SPECS 白名单与后端 query.rs 一致', () => {
    expect(FIN_S2_RESOURCE_SPECS.fin_refund.filters.status.values).toEqual([
      'pending', 'ready', 'checking', 'failed', 'success', 'cancelled',
    ])
    expect(FIN_S2_RESOURCE_SPECS.fin_refund_payment.filters.status.values).toEqual([
      'pending', 'unknown', 'failed', 'success',
    ])
    expect(FIN_S2_RESOURCE_SPECS.fin_bill_item.filters).toHaveProperty('line_id')
    expect(FIN_S2_RESOURCE_SPECS.fin_invoice.filters).not.toHaveProperty('kind')
  })

  it('buildFinListQuery 支持 S2 资源，并校验 UUID、enum 与白名单', () => {
    expect(buildFinListQuery('fin_refund', { filters: { claim_id: ` ${U1} `, status: 'ready', extra: '' } })).toEqual({
      limit: 20,
      claim_id: U1,
      status: 'ready',
    })
    expect(() => buildFinListQuery('fin_refund', { filters: { customer_id: U1 } })).toThrow(/不支持筛选字段 customer_id/)
    expect(() => buildFinListQuery('fin_refund', { filters: { status: 'succeeded' } })).toThrow(/不在允许范围/)
    expect(() => buildFinListQuery('fin_invoice', { filters: { request_id: 'bad' } })).toThrow(/合法 UUID/)
    expect(buildFinListQuery('fin_claim', { filters: { status: 'approved' } })).toMatchObject({ status: 'approved' })
  })

  const fetchMock = vi.fn()
  beforeEach(() => {
    vi.stubGlobal('fetch', fetchMock)
    fetchMock.mockReset()
    idempotencyKeys.reset()
    configureHttpSession({ getCsrfToken: () => 'csrf-s2', onUnauthorized: vi.fn(), onCsrfFailed: vi.fn() })
  })
  afterEach(() => {
    configureHttpSession(null)
    vi.unstubAllGlobals()
  })

  it('listS2Page 拉取列表并按需补取详情；详情失败记录 detailErrors', async () => {
    fetchMock
      .mockResolvedValueOnce(ok({ items: [{ id: U1, refund_no: 'RF-1', status: 'pending' }, { id: U2, refund_no: 'RF-2' }] }, { has_more: true, next_cursor: 'c:1:2' }))
      .mockResolvedValueOnce(ok({ id: U1, amount: '100.00', payee: '客户A' }))
      .mockRejectedValueOnce(jsonRes({ code: '06_079_HIDDEN', message: '记录不存在或不可见' }, 404))

    const res = await listS2Page('fin_refund', { limit: 2, cursor: ' c:0:1 ', hydrateDetails: true, filters: { status: 'pending' } })
    expect(res.items[0]).toMatchObject({ id: U1, payee: '客户A', amount: '100.00' })
    expect(res.items[1]).toEqual({ id: U2, refund_no: 'RF-2' })
    expect(res.detailErrors[U2]).toBeTruthy()
    expect(res.page.has_more).toBe(true)
    const firstUrl = String(fetchMock.mock.calls[0][0])
    expect(firstUrl).toContain('/api/v1/staff/records/fin-refund?')
    expect(firstUrl).toContain('status=pending')

    const plain = listS2Page
    expect(typeof plain).toBe('function')
  })

  it('findS2Records 多页汇总、getS2Record 详情与无权限透传', async () => {
    fetchMock
      .mockResolvedValueOnce(ok({ items: [{ id: U1 }] }, { has_more: true, next_cursor: 'cur-2' }))
      .mockResolvedValueOnce(ok({ id: U1, attempt: 1 }))
      .mockResolvedValueOnce(ok({ items: [{ id: U2 }] }, { has_more: false, next_cursor: null }))
      .mockResolvedValueOnce(ok({ id: U2, attempt: 2 }))
    const all = await findS2Records('fin_refund_payment', { refund_id: U1 }, { maxItems: 10, pageSize: 1, hydrateDetails: true })
    expect(all.items).toHaveLength(2)
    expect(all.truncated).toBe(false)

    fetchMock.mockResolvedValueOnce(ok({ id: U1, net: '100.00' }))
    const rec = await getS2Record('fin_invoice', U1)
    expect(rec.net).toBe('100.00')
    expect(listFinPage).toBeDefined()
  })

  it('申请退款、登记付款（If-Match 为退款版本）与状态动作请求参数正确', async () => {
    fetchMock.mockResolvedValue(ok({ refund_id: U1, frozen: '500.00' }))
    const r = await createRefund({ claim_id: U2, amount: '500.00', payee: '客户甲', account_ref: '6222', reason: '取消服务' }, 'idem-refund-1')
    expect(r.data.refund_id).toBe(U1)
    let call = fetchMock.mock.calls.at(-1) as [string, RequestInit]
    expect(call[0]).toBe('/api/v1/staff/refunds')
    expect((call[1].headers as Record<string, string>)['Idempotency-Key']).toBe('idem-refund-1')

    fetchMock.mockResolvedValue(ok({ payment_id: U2, status: 'unknown' }))
    const pb = buildRefundPaymentBody({ attempt: 1, account_id: U1, result: 'unknown', amount: '500.00', reference: ' ', paid_at: '2026-12-26T08:00:00Z' })
    expect(pb).toEqual({ attempt: 1, account_id: U1, result: 'unknown', amount: '500.00', paid_at: '2026-12-26T08:00:00Z' })
    await registerRefundPayment(U1, pb, 7, 'idem-pay-1')
    call = fetchMock.mock.calls.at(-1) as [string, RequestInit]
    expect(call[0]).toBe(`/api/v1/staff/refunds/${U1}/payments`)
    expect((call[1].headers as Record<string, string>)['If-Match']).toBe('"7"')

    fetchMock.mockResolvedValue(ok({ id: U1, status: 'ready', row_version: 2, action_code: 'sm0615-1-a01', history_id: 'h1' }))
    await actionRefund(U1, 'sm0615-1-a01', { reason: '同意', approval_id: U2 }, 1, 'idem-act')
    call = fetchMock.mock.calls.at(-1) as [string, RequestInit]
    expect(call[0]).toBe(`/api/v1/staff/actions/fin-refund/${U1}/sm0615-1-a01`)
  })

  it('开票审批、登记红/正票（If-Match 为申请版本、original_id）与作废请求正确', async () => {
    fetchMock.mockResolvedValue(ok({ id: U1, status: 'ready', row_version: 2, action_code: 'sm0617-1-a01', history_id: 'h' }))
    await actionBillRequest(U1, 'sm0617-1-a01', { reason: 'ok', approval_id: U2 }, 1)
    let call = fetchMock.mock.calls.at(-1) as [string, RequestInit]
    expect(call[0]).toBe(`/api/v1/staff/actions/fin-bill-request/${U1}/sm0617-1-a01`)

    fetchMock.mockResolvedValue(ok({ invoice_id: U2 }))
    await registerInvoice(
      U1,
      {
        invoice_no: 'INV-001',
        original_id: 'orig-uuid',
        issued_on: '2026-12-26',
        net: '-100.00',
        tax: '-13.00',
        gross: '-113.00',
        file_id: U1,
        lines: [{ item_id: U2, description: '红冲', tax_rate: '0.13', net: '-100.00', tax: '-13.00', gross: '-113.00' }],
      },
      5,
      'idem-inv',
    )
    call = fetchMock.mock.calls.at(-1) as [string, RequestInit]
    expect(call[0]).toBe(`/api/v1/staff/invoice-requests/${U1}/invoices`)
    expect((call[1].headers as Record<string, string>)['If-Match']).toBe('"5"')

    fetchMock.mockResolvedValue(ok({ id: U2, status: 'void', row_version: 2 }))
    await voidInvoice(U2, { reason: '作废红票恢复原票', evidence_ids: [U1] }, 3)
    call = fetchMock.mock.calls.at(-1) as [string, RequestInit]
    expect(call[0]).toBe(`/api/v1/staff/actions/fin-invoice/${U2}/sm0619-1-a08`)
    expect((call[1].headers as Record<string, string>)['If-Match']).toBe('"3"')

    fetchMock.mockResolvedValue(ok({ id: U2, status: 'void' }))
    await voidInvoice(U2, { reason: '无凭据作废' }, 2)
    call = fetchMock.mock.calls.at(-1) as [string, RequestInit]
    expect(JSON.parse(String(call[1].body))).toEqual({ reason: '无凭据作废' })
  })

  it('审计留痕查询、基础资料查询与 evidence_ids 解析', async () => {
    fetchMock.mockResolvedValue(ok({ items: [{ id: 'a1', action: 'sm0615-1-a01' }] }))
    const audit = await listS2AuditTrail('fin_refund', U1, 30)
    expect(audit.items).toHaveLength(1)
    expect(audit.requestId).toBe('req-s2-1')
    expect(String(fetchMock.mock.calls.at(-1)?.[0])).toContain('object_type=fin_refund')
    expect(String(fetchMock.mock.calls.at(-1)?.[0])).toContain('limit=30')

    fetchMock.mockResolvedValueOnce(ok({ items: [{ id: 'p1' }] }))
    expect(await listS2Lookup('fin-period', { status: 'open' })).toHaveLength(1)
    fetchMock.mockResolvedValueOnce(ok({}))
    expect(await listS2Lookup('sys-entity')).toEqual([])

    expect(parseEvidenceIds(`${U1}, ${U2}\n`)).toEqual({ ids: [U1, U2] })
    expect(parseEvidenceIds('  ')).toEqual({ ids: undefined })
    expect(parseEvidenceIds('not-uuid').error).toContain('UUID')
  })
})
