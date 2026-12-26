import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ApiClientError, configureHttpSession, idempotencyKeys } from '@/lib/http'
import {
  MAX_UPLOAD_SIZE,
  bufferToBase64,
  buildFinListQuery,
  downloadFinanceFile,
  fetchLookup,
  findManyFinRecords,
  finApi,
  getFinRecord,
  listFinPage,
  positiveMoneyOrDefault,
  resolveUploadMime,
  saveBlobDownload,
  sha256Hex,
  uploadFinanceFile,
  validateUploadFile,
} from '../apiFinance'

const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'
const U3 = '33333333-3333-4333-8333-333333333333'

function jsonRes(body: unknown, status = 200, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json', ...headers } })
}

function ok(data: unknown, page?: Record<string, unknown>, headers?: Record<string, string>): Response {
  return jsonRes({ request_id: 'req-test-001', code: 'OK', message: 'ok', status: 'success', data, ...(page ? { page } : {}) }, 200, headers)
}

function fail(status: number, code: string, message = '失败'): Response {
  return jsonRes({ request_id: 'req-err-9', code, message, status: 'failed' }, status)
}

function callAt(mock: ReturnType<typeof vi.fn>, index = -1): { url: string; method: string; headers: Record<string, string>; body: Record<string, unknown> | null } {
  const [url, init] = mock.mock.calls.at(index) as [string, RequestInit]
  return {
    url,
    method: String(init.method),
    headers: init.headers as Record<string, string>,
    body: init.body ? (JSON.parse(String(init.body)) as Record<string, unknown>) : null,
  }
}

describe('API-06-040～053 财务列表 Query 白名单与分页游标参数', () => {
  it('buildFinListQuery 白名单、UUID/bool/enum 类型与 limit 范围校验', () => {
    expect(buildFinListQuery('fin_claim', { filters: { receipt_id: ` ${U1} `, status: 'pending', customer_id: '', extraNull: null as never, undef: undefined } })).toEqual({
      limit: 20,
      receipt_id: U1,
      status: 'pending',
    })
    expect(buildFinListQuery('fin_receipt', { limit: 100, cursor: '  cur123  ', filters: { status: 'partial', account_id: U2 } })).toEqual({
      limit: 100,
      cursor: 'cur123',
      status: 'partial',
      account_id: U2,
    })
    expect(buildFinListQuery('fin_bank_account', { filters: { active: true } }).active).toBe('true')
    expect(buildFinListQuery('fin_bank_account', { filters: { active: false } }).active).toBe('false')

    expect(() => buildFinListQuery('fin_receipt', { filters: { trade_no: 'T1' } })).toThrow(/不支持筛选字段 trade_no/)
    expect(() => buildFinListQuery('fin_claim', { filters: { receipt_id: 'not-uuid' } })).toThrow(/合法 UUID/)
    expect(() => buildFinListQuery('fin_bank_account', { filters: { active: 'yes' } })).toThrow(/true\/false/)
    expect(() => buildFinListQuery('fin_claim', { filters: { status: 'unknown' } })).toThrow(/不在允许范围/)
    expect(() => buildFinListQuery('fin_claim', { limit: 0 })).toThrow(/1～100/)
    expect(() => buildFinListQuery('fin_claim', { limit: 101 })).toThrow(/1～100/)
    expect(() => buildFinListQuery('fin_claim', { limit: 1.5 })).toThrow(/1～100/)
    expect(() => buildFinListQuery('unknown_res' as never)).toThrow(/未登记的财务资源/)
  })
})

describe('REQ-06 列表详情补取、游标多页拉取与 04 接口契约 HTTP 头', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    vi.stubGlobal('fetch', fetchMock)
    fetchMock.mockReset()
    idempotencyKeys.reset()
    configureHttpSession({
      getCsrfToken: () => 'csrf-memory-token',
      onUnauthorized: vi.fn(),
      onCsrfFailed: vi.fn(),
    })
  })

  afterEach(() => {
    configureHttpSession(null)
    vi.unstubAllGlobals()
  })

  it('getFinRecord 与 listFinPage 详情补取：详情失败不伪造字段并记录 detailErrors', async () => {
    fetchMock.mockResolvedValueOnce(ok({ id: U1, amount: '100.00', row_version: 3 }))
    const rec = await getFinRecord('fin_receipt', U1)
    expect(rec.amount).toBe('100.00')
    const g = callAt(fetchMock, -1)
    expect(g.method).toBe('GET')
    expect(g.url).toBe(`/api/v1/staff/records/fin-receipt/${U1}`)

    // 不补详情
    fetchMock.mockResolvedValueOnce(ok({ items: [{ id: U1, amount: '5.00' }] }, { has_more: true, next_cursor: 'c2' }))
    const plain = await listFinPage('fin_receipt', { hydrateDetails: false })
    expect(plain.items[0].amount).toBe('5.00')
    expect(plain.page).toEqual({ has_more: true, next_cursor: 'c2', limit: 20 })
    expect(plain.requestId).toBe('req-test-001')

    // 补详情：一行成功合并 detail_cols，一行 403 失败保留列表列并记 detailErrors
    fetchMock.mockResolvedValueOnce(
      ok({ items: [{ id: U1, amount: '1.00', list_only: 'x' }, { id: U2, amount: '2.00' }] }, { has_more: false, next_cursor: null }),
    )
    fetchMock.mockImplementation(async (url: string) => {
      if (String(url).endsWith(U1)) return ok({ id: U1, amount: '1.00', allocated: '0.50', row_version: 4 })
      return fail(403, 'FORBIDDEN', 'no detail perm')
    })
    const hydrated = await listFinPage('fin_claim', { hydrateDetails: true })
    expect(hydrated.items[0]).toMatchObject({ id: U1, amount: '1.00', allocated: '0.50', row_version: 4, list_only: 'x' })
    expect(hydrated.items[1]).toEqual({ id: U2, amount: '2.00' })
    expect(hydrated.items[1]).not.toHaveProperty('allocated')
    expect(hydrated.detailErrors[U2]).toContain('403')
    expect(hydrated.page.has_more).toBe(false)

    // 空列表与非数组 items 防御
    fetchMock.mockResolvedValueOnce(ok({ items: [] }, { has_more: false, next_cursor: null }))
    expect((await listFinPage('fin_claim', { hydrateDetails: true })).items).toEqual([])
    fetchMock.mockResolvedValueOnce(ok({}))
    expect((await listFinPage('fin_claim')).items).toEqual([])
  })

  it('findManyFinRecords 支持跨页合并与 maxItems 截断标记（不伪造 total）', async () => {
    fetchMock
      .mockResolvedValueOnce(ok({ items: [{ id: 'a' }, { id: 'b' }] }, { has_more: true, next_cursor: 'c1' }))
      .mockResolvedValueOnce(ok({ items: [{ id: 'c' }, { id: 'd' }] }, { has_more: false, next_cursor: null }))
    const multi = await findManyFinRecords('fin_period', { status: 'open' }, { maxItems: 10, pageSize: 2 })
    expect(multi.items.map((x) => x.id)).toEqual(['a', 'b', 'c', 'd'])
    expect(multi.truncated).toBe(false)

    fetchMock
      .mockResolvedValueOnce(ok({ items: [{ id: '1' }, { id: '2' }] }, { has_more: true, next_cursor: 'c1' }))
      .mockResolvedValueOnce(ok({ items: [{ id: '3' }, { id: '4' }] }, { has_more: true, next_cursor: 'c2' }))
    const truncated = await findManyFinRecords('fin_period', {}, { maxItems: 3, pageSize: 2 })
    expect(truncated.items.map((x) => x.id)).toEqual(['1', '2', '3'])
    expect(truncated.truncated).toBe(true)

    // 死循环保护：服务端持续返回 has_more 但游标不变，最多 20 轮退出且 truncated=true
    fetchMock.mockClear()
    fetchMock.mockImplementation(async () => ok({ items: [{ id: 'x' }] }, { has_more: true, next_cursor: 'same' }))
    const looped = await findManyFinRecords('fin_period', {}, { maxItems: 500, pageSize: 1 })
    expect(looped.truncated).toBe(true)
    expect(looped.items).toHaveLength(20)
  })

  it('API-06-001～009、021～030 finApi 全部端点路径、Body、If-Match 与 Idempotency-Key 头精确一致', async () => {
    fetchMock.mockImplementation(async () => ok({ id: 'x', allocation_ids: [U1], remaining: '0' }, undefined, { ETag: '"7"' }))

    await finApi.createPlan({ version_id: U1, owner_id: U2, installments: [{ installment: 1, amount: '10.00', trigger_type: 'fixed_date', term_days: 30, conditions: { fixed_on: '2027-01-01' } }] }, 'idem-plan')
    let c = callAt(fetchMock)
    expect(c.url).toBe('/api/v1/staff/receivable-plans')
    expect(c.method).toBe('POST')
    expect(c.headers['Idempotency-Key']).toBe('idem-plan')
    expect(c.headers['If-Match']).toBe('"1"')
    expect(c.headers['X-CSRF-Token']).toBe('csrf-memory-token')
    expect(c.headers['Content-Type']).toBe('application/json')
    expect(c.body?.version_id).toBe(U1)

    await finApi.bookPlan(U1, { reason: '合同生效入账' }, 5, 'idem-book')
    c = callAt(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/actions/fin-plan/${U1}/sm0602-1-a01`)
    expect(c.headers['If-Match']).toBe('"5"')
    expect(c.body).toEqual({ reason: '合同生效入账' })

    await finApi.cancelPlan(U1, { reason: '合同变更取消预测' }, 6, 'idem-cancel')
    c = callAt(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/actions/fin-plan/${U1}/sm0602-1-a02`)
    expect(c.headers['If-Match']).toBe('"6"')

    await finApi.createUsage({ line_id: U1, batch_no: 'B1', quantity: '2', unit_price: '10.00', confirmed_at: '2026-12-01T00:00:00Z', proof_id: U2 }, 'idem-use')
    c = callAt(fetchMock)
    expect(c.url).toBe('/api/v1/staff/usages')
    expect(c.headers['If-Match']).toBe('"1"')

    await finApi.adjustReceivable(U1, { kind: 'defer', delta: '0.00', new_due: '2027-02-01', cause: '客户申请延期', period_id: U2, approval_id: U3 }, 8, 'idem-adj')
    c = callAt(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/receivable-lines/${U1}/adjustments`)
    expect(c.headers['If-Match']).toBe('"8"')
    expect(c.body?.approval_id).toBe(U3)

    await finApi.createDunning(U1, { contacted_at: '2026-12-26T10:00:00Z', note: '跟进回款', promised_amount: '50.00' }, 4, 'idem-dun')
    c = callAt(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/receivables/${U1}/contacts`)
    expect(c.headers['If-Match']).toBe('"4"')

    await finApi.createPeriod({ entity_id: U1, starts_on: '2027-03-01', ends_on: '2027-03-31' }, 'idem-p')
    c = callAt(fetchMock)
    expect(c.url).toBe('/api/v1/staff/definitions/fin-period')

    await finApi.closePeriod(U1, { reason: '月末关账', approval_id: U2 }, 2, 'idem-close')
    c = callAt(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/actions/fin-period/${U1}/sm0601-1-a01`)
    expect(c.headers['If-Match']).toBe('"2"')

    await finApi.bankAccountAction(U1, 'sm0609-1-a01', { reason: '账户停用' }, 9, 'idem-b1')
    expect(callAt(fetchMock).url).toBe(`/api/v1/staff/actions/fin-bank-account/${U1}/sm0609-1-a01`)
    expect(callAt(fetchMock).headers['If-Match']).toBe('"9"')
    await finApi.bankAccountAction(U1, 'sm0609-1-a02', { reason: '恢复启用' }, 10, 'idem-b2')
    expect(callAt(fetchMock).url).toBe(`/api/v1/staff/actions/fin-bank-account/${U1}/sm0609-1-a02`)

    await finApi.precheckImport({ account_id: U1, file_id: U2 }, 'idem-pre')
    c = callAt(fetchMock)
    expect(c.url).toBe('/api/v1/staff/receipt-imports')
    expect(c.body).toEqual({ account_id: U1, file_id: U2 })

    await finApi.importAction(U1, 'sm0610-1-a01', { reason: '确认导入' }, 3, 'idem-imp')
    expect(callAt(fetchMock).url).toBe(`/api/v1/staff/actions/fin-import/${U1}/sm0610-1-a01`)
    await finApi.importAction(U1, 'sm0610-1-a02', { reason: '差异补导' }, 4, 'idem-imp2')
    expect(callAt(fetchMock).url).toBe(`/api/v1/staff/actions/fin-import/${U1}/sm0610-1-a02`)

    await finApi.createReceipt({ account_id: U1, payer: '上海星海', received_at: '2026-12-26T10:00:00Z', amount: '100.00', currency: 'CNY', period_id: U2 }, 'idem-r')
    expect(callAt(fetchMock).url).toBe('/api/v1/staff/receipts')

    await finApi.createClaim(U2, { customer_id: U1, amount: '50.00' }, 12, 'idem-claim')
    c = callAt(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/receipts/${U2}/claims`)
    expect(c.headers['If-Match']).toBe('"12"')
    expect(c.body).toEqual({ customer_id: U1, amount: '50.00' })

    await finApi.claimAction(U1, 'sm0612-1-a01', { reason: '核实通过', conclusion: '回单与合同一致' }, 7, 'idem-c1')
    c = callAt(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/actions/fin-claim/${U1}/sm0612-1-a01`)
    expect(c.headers['If-Match']).toBe('"7"')
    expect(c.body).toEqual({ reason: '核实通过', conclusion: '回单与合同一致' })

    await finApi.claimAction(U1, 'sm0612-1-a02', { reason: '驳回原因' }, 7, 'idem-c2')
    c = callAt(fetchMock)
    expect(c.body).toEqual({ reason: '驳回原因' })
    expect(c.body).not.toHaveProperty('conclusion')

    await finApi.claimAction(U1, 'sm0612-1-a03', { reason: '撤销原因' }, 8, 'idem-c3')
    expect(callAt(fetchMock).url).toBe(`/api/v1/staff/actions/fin-claim/${U1}/sm0612-1-a03`)

    const alloc = await finApi.allocateClaim(U1, { period_id: U3, amount: '100.00', items: [{ ar_id: U2, amount: '100.00' }] }, 15, 'idem-alloc')
    c = callAt(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/claims/${U1}/allocations`)
    expect(c.headers['If-Match']).toBe('"15"')
    expect(c.body?.items).toEqual([{ ar_id: U2, amount: '100.00' }])
    expect(alloc.etagVersion).toBe(7)
    expect(alloc.requestId).toBe('req-test-001')

    await finApi.reverseAllocation(U2, { amount: '40.00', period_id: U3, approval_id: U1, reason: '部分冲回' }, 2, 'idem-rev')
    c = callAt(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/allocations/${U2}/reversals`)
    expect(c.headers['If-Match']).toBe('"2"')
    expect(c.body).toEqual({ amount: '40.00', period_id: U3, approval_id: U1, reason: '部分冲回' })

    // 空 idemKey 自动补 UUID（1~96 字符）
    await finApi.createReceipt({ account_id: U1, payer: 'x', received_at: '2026-12-26T10:00:00Z', amount: '1.00', currency: 'CNY', period_id: U2 }, '  ')
    expect(callAt(fetchMock).headers['Idempotency-Key']).toMatch(/^[0-9a-f-]{36}$/i)
  })

  it('fetchLookup 白名单过滤、limit=100 与 403 权限降级标记', async () => {
    fetchMock.mockResolvedValueOnce(ok({ items: [{ id: U1 }] }))
    const r1 = await fetchLookup('ct-contract', { customer_id: U1, entity_id: U2, illegal_key: 'x', sign_state: '' })
    expect(r1.items).toHaveLength(1)
    expect(r1.forbidden).toBe(false)
    expect(r1.error).toBeNull()
    expect(callAt(fetchMock).url).toContain('limit=100')
    expect(callAt(fetchMock).url).toContain(`customer_id=${U1}`)
    expect(callAt(fetchMock).url).not.toContain('illegal_key')
    expect(callAt(fetchMock).url).not.toContain('sign_state')

    fetchMock.mockResolvedValueOnce(ok({ items: [{ id: U2 }] }))
    await fetchLookup('crm-customer', { customer_id: U1 })
    expect(callAt(fetchMock).url).toBe('/api/v1/staff/records/crm-customer')

    fetchMock.mockResolvedValueOnce(fail(403, 'FORBIDDEN'))
    const f403 = await fetchLookup('crm-customer')
    expect(f403.forbidden).toBe(true)
    expect(f403.items).toEqual([])
    expect(f403.error).toBeInstanceOf(ApiClientError)

    fetchMock.mockResolvedValueOnce(fail(500, 'INTERNAL'))
    const f500 = await fetchLookup('ct-line')
    expect(f500.forbidden).toBe(false)
    expect(f500.error).toBeTruthy()

    fetchMock.mockResolvedValueOnce(ok({}))
    expect((await fetchLookup('sys-entity')).items).toEqual([])
  })

  it('受控文件上传校验（2MB/MIME 白名单/空文件）与 SHA-256/Base64 完整性摘要', async () => {
    expect(MAX_UPLOAD_SIZE).toBe(2 * 1024 * 1024)
    expect(validateUploadFile({ name: '', size: 10 })).toContain('非空')
    expect(validateUploadFile({ name: 'a.csv', size: 0 })).toContain('非空')
    expect(validateUploadFile({ name: 'a.csv', size: MAX_UPLOAD_SIZE + 1 })).toContain('2MB')
    expect(validateUploadFile({ name: 'a.exe', type: 'application/x-msdownload', size: 10 })).toContain('不支持的文件类型')
    expect(validateUploadFile({ name: 'a.csv', size: 10 })).toBe('')
    expect(validateUploadFile({ name: 'a.png', type: 'image/png', size: 10 })).toBe('')

    expect(resolveUploadMime({ name: 'x.csv', type: '' })).toBe('text/csv')
    expect(resolveUploadMime({ name: 'x.txt' })).toBe('text/plain')
    expect(resolveUploadMime({ name: 'x.pdf' })).toBe('application/pdf')
    expect(resolveUploadMime({ name: 'x.bin', type: 'application/octet-stream' })).toBe('application/octet-stream')
    expect(resolveUploadMime({ name: 'x.unknown', type: 'application/weird' })).toBe('application/weird')

    const buf = new TextEncoder().encode('abc').buffer
    expect(bufferToBase64(buf)).toBe('YWJj')
    expect(await sha256Hex(buf)).toBe('ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad')

    // 完整上传两步流
    fetchMock.mockResolvedValueOnce(ok({ id: 'up-1' })).mockResolvedValueOnce(ok({ file_id: U1 }))
    const fakeFile = { name: 'proof.csv', type: 'text/csv', size: 3, arrayBuffer: async () => new TextEncoder().encode('abc').buffer }
    const up = await uploadFinanceFile(fakeFile)
    expect(up.fileId).toBe(U1)
    expect(up.uploadId).toBe('up-1')
    expect(up.digest).toHaveLength(64)
    const initCall = callAt(fetchMock, -2)
    expect(initCall.url).toBe('/api/v1/staff/uploads')
    expect(initCall.body).toMatchObject({ name: 'proof.csv', size: 3, mime: 'text/csv', purpose: 'fin_s1_proof' })
    const doneCall = callAt(fetchMock, -1)
    expect(doneCall.url).toBe('/api/v1/staff/uploads/up-1/complete')
    expect(doneCall.body).toEqual({ digest: up.digest, content_base64: 'YWJj' })

    // 上传会话缺 id / complete 缺 file_id / 本地非法文件
    fetchMock.mockResolvedValueOnce(ok({}))
    await expect(uploadFinanceFile(fakeFile)).rejects.toMatchObject({ code: 'UPLOAD_INIT_INVALID' })
    fetchMock.mockResolvedValueOnce(ok({ upload_id: 'u9' })).mockResolvedValueOnce(ok({}))
    await expect(uploadFinanceFile(fakeFile)).rejects.toMatchObject({ code: 'UPLOAD_COMPLETE_INVALID' })
    fetchMock.mockClear()
    await expect(uploadFinanceFile({ name: 'x.exe', type: 'application/x-msdownload', size: 10, arrayBuffer: async () => buf })).rejects.toMatchObject({ code: 'UPLOAD_INVALID_LOCAL' })
    expect(fetchMock).not.toHaveBeenCalled()
  })

  it('受控下载带凭据请求 Blob 并解析文件名，失败时区分 JSON 与非 JSON 错误', async () => {
    const makeRes = () => new Response('hello', { status: 200, headers: { 'content-disposition': "attachment; filename*=UTF-8''%E5%87%AD%E8%AF%81.txt" } })
    fetchMock.mockResolvedValueOnce(makeRes())
    const dl = await downloadFinanceFile(U1)
    expect(dl.filename).toBe('凭证.txt')
    expect(dl.blob.size).toBe(5)
    expect(callAt(fetchMock).url).toBe(`/api/v1/staff/files/${U1}/content`)

    fetchMock.mockResolvedValueOnce(new Response('hello', { status: 200 }))
    const dl2 = await downloadFinanceFile(U1)
    expect(dl2.filename).toBe(`download-${U1}`)

    fetchMock.mockResolvedValueOnce(jsonRes({ code: '06_FILE_DENIED', message: '无权下载' }, 403))
    await expect(downloadFinanceFile(U1)).rejects.toMatchObject({ status: 403, code: '06_FILE_DENIED', message: '无权下载' })

    fetchMock.mockResolvedValueOnce(new Response('not json', { status: 500 }))
    await expect(downloadFinanceFile(U1)).rejects.toMatchObject({ status: 500, code: 'HTTP_500' })

    await expect(downloadFinanceFile('bad-id')).rejects.toMatchObject({ code: 'INVALID_FIELD' })

    // saveBlobDownload 在 jsdom 可安全调用
    const createObj = vi.fn(() => 'blob:mock')
    const revokeObj = vi.fn()
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: createObj, revokeObjectURL: revokeObj }))
    expect(() => saveBlobDownload(new Blob(['x']), 'a.txt')).not.toThrow()
    expect(createObj).toHaveBeenCalled()

    expect(positiveMoneyOrDefault('10.5', '0')).toBe('10.5')
    expect(positiveMoneyOrDefault('-1', '3.00')).toBe('3.00')
    expect(positiveMoneyOrDefault(undefined, '1.00')).toBe('1.00')
  })
})
