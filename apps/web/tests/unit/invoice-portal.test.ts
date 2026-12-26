import { describe, expect, it } from 'vitest'
import {
  PORTAL_INVOICE_FIELDS,
  applyInvoiceErrorView,
  buildPortalApplyBody,
  extractContractFilterOptions,
  extractContractOptionsForEntity,
  extractEntityOptionsFromContracts,
  extractLineOptionsFromContractDetail,
  formatPortalMoneyText,
  invoiceErrorFromUnknown,
  invoicePortalErrorView,
  isPortalUuid,
  isRedInvoiceGross,
  normalizePortalInvoiceItems,
  parseInvoiceLimitIssues,
  pickBillApplyBodyFields,
  pickPortalInvoiceFields,
  portalApplyPreviewTotals,
  resolveContractLines,
  portalInvoicePageMeta,
  portalInvoiceStatusClass,
  portalInvoiceStatusLabel,
  shouldRetryWithoutCursor,
  sumPortalInvoiceGross,
  validateApplyLineSources,
} from '../../shared/utils/invoice-portal'

const ID1 = '11111111-1111-4111-8111-111111111111'
const ID2 = '22222222-2222-4222-8222-222222222222'
const ID3 = '33333333-3333-4333-8333-333333333333'
const LINE1 = '44444444-4444-4444-8444-444444444444'
const LINE2 = '55555555-5555-4555-8555-555555555555'

describe('UI-06-11 门户票据字段契约（仅 6 字段，绝不泄露内部/他方字段）', () => {
  it('契约字段列表精确为 id/invoice_no/gross/status/file_id/binding_id', () => {
    expect([...PORTAL_INVOICE_FIELDS]).toEqual(['id', 'invoice_no', 'gross', 'status', 'file_id', 'binding_id'])
  })

  it('pickPortalInvoiceFields 剥离 net/tax/entity_id/customer_id/approval_id 等非契约字段', () => {
    const item = pickPortalInvoiceFields({
      id: ID1,
      invoice_no: 'INV-2026-001',
      gross: '11300.00',
      status: 'valid',
      file_id: ID2,
      binding_id: 'should-not-leak-non-null',
      net: '10000.00',
      tax: '1300.00',
      entity_id: ID3,
      customer_id: ID3,
      request_no: 'BR-SECRET',
      approval_id: ID3,
      buyer_name: '内部购方',
      tax_no: '91110000SECRET',
    })
    expect(item).not.toBeNull()
    expect(Object.keys(item!)).toEqual([...PORTAL_INVOICE_FIELDS])
    expect(item).toEqual({
      id: ID1,
      invoice_no: 'INV-2026-001',
      gross: '11300.00',
      status: 'valid',
      file_id: ID2,
      binding_id: null,
    })
  })

  it('pickPortalInvoiceFields 非法输入与可选 file_id 处理', () => {
    expect(pickPortalInvoiceFields(null)).toBeNull()
    expect(pickPortalInvoiceFields([])).toBeNull()
    expect(pickPortalInvoiceFields({ id: '', invoice_no: 'A', gross: '1', status: 'valid' })).toBeNull()
    expect(pickPortalInvoiceFields({ id: ID1, invoice_no: '', gross: '1', status: 'valid' })).toBeNull()
    expect(pickPortalInvoiceFields({ id: ID1, invoice_no: 'A', gross: 'abc', status: 'valid' })).toBeNull()
    expect(pickPortalInvoiceFields({ id: ID1, invoice_no: 'A', gross: '1', status: '' })).toBeNull()
    const r = pickPortalInvoiceFields({ id: ` ${ID1} `, invoice_no: ' B ', gross: '-100.50', status: 'partial', file_id: '  ' })
    expect(r).toMatchObject({ id: ID1, invoice_no: 'B', gross: '-100.50', file_id: null, binding_id: null })
  })

  it('normalizePortalInvoiceItems 去重并过滤无效项；非数组返回空数组', () => {
    expect(normalizePortalInvoiceItems('bad')).toEqual([])
    const items = normalizePortalInvoiceItems([
      { id: ID1, invoice_no: 'A', gross: '10.00', status: 'valid' },
      { id: ID1, invoice_no: 'A2', gross: '20.00', status: 'valid' },
      { bad: true },
      { id: ID2, invoice_no: 'B', gross: '20.00', status: 'reversed', file_id: null },
    ])
    expect(items).toHaveLength(2)
    expect(items[0].invoice_no).toBe('A')
    expect(items[1].status).toBe('reversed')
  })

  it('分页元信息与游标自动去游标重试一次判定', () => {
    expect(portalInvoicePageMeta({ page: { has_more: true, next_cursor: 'o:10' } })).toEqual({ hasMore: true, nextCursor: 'o:10' })
    expect(portalInvoicePageMeta({ page: { has_more: true, next_cursor: ' ' } })).toEqual({ hasMore: false, nextCursor: null })
    expect(portalInvoicePageMeta(null)).toEqual({ hasMore: false, nextCursor: null })
    expect(portalInvoicePageMeta({ page: { has_more: false } })).toEqual({ hasMore: false, nextCursor: null })

    expect(shouldRetryWithoutCursor(400, '06_020_CURSOR', false)).toBe(true)
    expect(shouldRetryWithoutCursor(400, 'other_CURSOR', false)).toBe(true)
    expect(shouldRetryWithoutCursor(400, '06_020_CURSOR', true)).toBe(false)
    expect(shouldRetryWithoutCursor(400, 'BAD_FILTER', false)).toBe(false)
    expect(shouldRetryWithoutCursor(422, '06_020_FILTER', false)).toBe(false)
  })

  it('状态文案、CSS 类与千分位字符串格式化（纯字符串不经浮点）', () => {
    expect(portalInvoiceStatusLabel('valid')).toBe('有效')
    expect(portalInvoiceStatusLabel('partial')).toBe('部分红冲')
    expect(portalInvoiceStatusLabel('reversed')).toBe('已全额红冲')
    expect(portalInvoiceStatusLabel('custom')).toBe('custom')
    expect(portalInvoiceStatusLabel('')).toBe('—')

    expect(portalInvoiceStatusClass('valid')).toBe('status-success')
    expect(portalInvoiceStatusClass('partial')).toBe('status-warn')
    expect(portalInvoiceStatusClass('reversed')).toBe('status-danger')
    expect(portalInvoiceStatusClass('other')).toBe('status-neutral')

    expect(formatPortalMoneyText('1130000.5')).toBe('1,130,000.5')
    expect(formatPortalMoneyText('-1234567.89')).toBe('-1,234,567.89')
    expect(formatPortalMoneyText('1234')).toBe('1,234.00')
    expect(formatPortalMoneyText('0.05')).toBe('0.05')
    expect(formatPortalMoneyText('bad')).toBe('bad')
    expect(formatPortalMoneyText('')).toBe('—')
    expect(isPortalUuid('not-uuid')).toBe(false)
  })
})

describe('UI-06-11 门户错误视图（401/403/游标/409 额度/422 购方/服务端，不泄露他方信息）', () => {
  it('401 / 会话失效映射为登录提示', () => {
    const r1 = invoicePortalErrorView(401, 'UNAUTHORIZED', '未登录')
    expect(r1).toMatchObject({ kind: 'login', showLogin: true, retryable: false })
    const r2 = invoicePortalErrorView(200, 'PORTAL_LOGIN_REQUIRED', '')
    expect(r2.kind).toBe('login')
    expect(invoicePortalErrorView(401, '09_032_SESSION', '').kind).toBe('login')
  })

  it('403 / 越权合同 06_020_BUYER 不泄露其他购方对象是否存在', () => {
    const r1 = invoicePortalErrorView(403, 'FORBIDDEN', 'Permission denied: SELECT ...')
    expect(r1.kind).toBe('forbidden')
    expect(r1.message).not.toContain('SELECT')
    expect(r1.hint).toContain('不会展示')
    const r2 = invoicePortalErrorView(403, 'PORTAL_FORBIDDEN', '成员无发票查询权限')
    expect(r2.message).toBe('成员无发票查询权限')
    expect(invoicePortalErrorView(403, 'PORTAL_SITE_DENIED', '').kind).toBe('forbidden')
    const r3 = invoicePortalErrorView(422, '06_020_BUYER', '非当前购方')
    expect(r3.kind).toBe('forbidden')
    expect(r3.message).toContain('未返回其他购方')
  })

  it('游标 400、06_012_INVOICE_LIMIT 409（含行号/可用额度/申请额解析）与 buyer/field/服务端错误', () => {
    const cur = invoicePortalErrorView(400, '06_020_CURSOR', '游标失效')
    expect(cur).toMatchObject({ kind: 'cursor', retryable: true })

    const lim = invoicePortalErrorView(409, '06_012_INVOICE_LIMIT', '开票额度不足', [
      { field: 'items.line_id', row: 1, code: '06_012_INVOICE_LIMIT', message: `line_id=${LINE1} available=800.00 requested=1000.00` },
      { field: 'items.line_id', row: null, message: '其他说明' },
    ])
    expect(lim.kind).toBe('limit')
    expect(lim.limitIssues[0]).toMatchObject({ row: 1, lineId: LINE1, available: '800.00', requested: '1000.00' })
    expect(lim.limitIssues[1]).toMatchObject({ row: null, lineId: null, available: null, requested: null })

    expect(invoicePortalErrorView(409, '06_012_INVOICE_LIMIT', '').limitIssues).toEqual([])

    const buy = invoicePortalErrorView(422, '06_012_BUYER_MISMATCH', '购方抬头与客户档案不一致')
    expect(buy.kind).toBe('buyer')
    expect(buy.message).toContain('抬头')
    expect(invoicePortalErrorView(422, '06_012_BUYER_MISMATCH', '').message).toBeTruthy()

    const fld = invoicePortalErrorView(422, 'INVALID_FIELD', '字段非法', [{ field: 'items[0].amount', message: '金额不合法' }])
    expect(fld.kind).toBe('field')
    expect(fld.fieldErrors['items[0].amount']).toBe('金额不合法')
    expect(invoicePortalErrorView(422, '06_020_FILTER', 'limit 超范围').title).toContain('422')
    expect(invoicePortalErrorView(400, 'BAD_REQUEST', '').kind).toBe('generic')

    expect(invoicePortalErrorView(503, 'UPSTREAM_UNAVAILABLE', '').kind).toBe('server')
    expect(invoicePortalErrorView(0, 'NETWORK_ERROR', '').kind).toBe('server')
    expect(invoicePortalErrorView(418, 'TEAPOT', 'other').title).toBe('请求被拒绝')
    expect(invoicePortalErrorView(302, 'REDIRECT', 'other').title).toBe('请求未完成')
  })

  it('parseInvoiceLimitIssues 非数组与非对象元素容错', () => {
    expect(parseInvoiceLimitIssues(null)).toEqual([])
    expect(parseInvoiceLimitIssues([null, 1, 'x'])).toEqual([])
  })

  it('invoiceErrorFromUnknown 兼容 PortalTicketHttpError、标准错误对象与非对象异常', () => {
    const v1 = invoiceErrorFromUnknown(Object.assign(new Error('额度不足'), { status: 409, code: '06_012_INVOICE_LIMIT' }))
    expect(v1.kind).toBe('limit')
    const v2 = invoiceErrorFromUnknown({ status: 422, body: { code: '06_012_BUYER_MISMATCH', message: '购方不符', errors: [{ field: 'tax_no', message: 'm' }] } })
    expect(v2.fieldErrors.tax_no).toBe('m')
    const v3 = invoiceErrorFromUnknown('plain failure')
    expect(v3.kind).toBe('server')
  })
})

describe('UI-06-11 签约主体与合同标的提取（严格来源于客户可见数据，不伪造）', () => {
  it('extractEntityOptionsFromContracts：B3 合同列表不含 entity_id 时返回空数组', () => {
    // B3 门户合同列表真实结构仅含 id/title/contract_no
    expect(extractEntityOptionsFromContracts({ items: [{ id: ID1, title: '软件开发合同', contract_no: 'HT-001' }] })).toEqual([])
    expect(extractEntityOptionsFromContracts(null)).toEqual([])
    expect(extractEntityOptionsFromContracts({})).toEqual([])
    expect(extractEntityOptionsFromContracts([])).toEqual([])

    const withEntity = extractEntityOptionsFromContracts({
      items: [
        { id: ID1, title: '合同A', entity_id: ID3, entity_name: '希望软件（上海）有限公司' },
        { id: ID1, title: '合同A-同主体', entity_id: ID3, entity_name: '重复应去重' },
        { id: ID2, title: '合同B', entity_id: ID2 },
        { id: ID1, entity_id: 'invalid' },
        null,
      ],
    })
    expect(withEntity).toHaveLength(2)
    expect(withEntity[0]).toMatchObject({ entityId: ID3, contractId: ID1 })
    expect(withEntity[0].label).toContain('希望软件（上海）有限公司')
    expect(withEntity[1].label).toContain('签约主体')

    const noContractId = extractEntityOptionsFromContracts({ items: [{ entity_id: ID3, contract_no: 'HT-9' }] })
    expect(noContractId[0].contractId).toBeUndefined()
  })

  it('extractLineOptionsFromContractDetail：仅从可见明细字段读取，B3 详情无 lines 时返回空数组', () => {
    expect(extractLineOptionsFromContractDetail({ title: '合同', revision: 1 })).toEqual([])
    expect(extractLineOptionsFromContractDetail(null)).toEqual([])
    const lines = extractLineOptionsFromContractDetail({
      items: [
        { line_id: LINE1, name: '定制开发一期', tax_rate: '0.06' },
        { id: LINE2, title: '实施服务' },
        { line_id: LINE1, name: '重复' },
        { id: 'bad' },
        null,
      ],
    })
    expect(lines).toHaveLength(2)
    expect(lines[0]).toMatchObject({ lineId: LINE1, defaultTaxRate: '0.06' })
    expect(lines[1]).toMatchObject({ lineId: LINE2, defaultTaxRate: '0.13' })

    const byLines = extractLineOptionsFromContractDetail({
      lines: [{ line_id: LINE1, item_name: '运维', tax_rate: '0.13' }, { line_id: LINE2, description: '咨询', tax_rate: '5' }],
    })
    expect(byLines[0].label).toContain('运维')
    expect(byLines[1].label).toContain('咨询')
    expect(byLines[1].defaultTaxRate).toBe('0.13')
  })
})

describe('UI-06-11 申请开票请求 DTO（PRODUCT §11.3.3 / TBD-87 A / BillApplyReq 严格一致）', () => {
  const validInput = {
    entity_id: ID3,
    buyer_name: '杭州示例客户有限公司',
    tax_no: '91330100MA2TEST01',
    invoice_kind: 'vat_special',
    destination: 'finance@example.com',
    items: [
      { line_id: LINE1, amount: '1000.00', tax_rate: '0.13' },
      { line_id: LINE2, amount: '500.50', tax_rate: '0.06' },
    ],
  }

  it('合法输入产出精确 012 正式 Body（vat_special/vat_normal，无 basis_kind，金额与税率为十进制字符串）', () => {
    const r = buildPortalApplyBody(validInput)
    expect(r.ok).toBe(true)
    expect(r.errors).toEqual([])
    expect(r.body).toEqual({
      entity_id: ID3,
      buyer_name: '杭州示例客户有限公司',
      tax_no: '91330100MA2TEST01',
      invoice_kind: 'vat_special',
      destination: 'finance@example.com',
      items: [
        { line_id: LINE1, amount: '1000.00', tax_rate: '0.13' },
        { line_id: LINE2, amount: '500.50', tax_rate: '0.06' },
      ],
    })
    expect(Object.keys(r.body!).sort()).toEqual(['buyer_name', 'destination', 'entity_id', 'invoice_kind', 'items', 'tax_no'])

    const normal = buildPortalApplyBody({ ...validInput, invoice_kind: 'vat_normal' })
    expect(normal.ok).toBe(true)
    expect(normal.body!.invoice_kind).toBe('vat_normal')
  })

  it('票种受控码 vat_special/vat_normal：拒绝 special/general/other', () => {
    for (const bad of ['special', 'general', 'other', '']) {
      const r = buildPortalApplyBody({ ...validInput, invoice_kind: bad })
      expect(r.ok).toBe(false)
      expect(r.fieldErrors).toHaveProperty('invoice_kind')
    }
  })

  it('税号自动去空格转大写并限制字母/数字/-（PRODUCT §11.3.3）', () => {
    const ok = buildPortalApplyBody({ ...validInput, tax_no: ' 91330100ma2 test01 ' })
    expect(ok.ok).toBe(true)
    expect(ok.body!.tax_no).toBe('91330100MA2TEST01')

    const bad = buildPortalApplyBody({ ...validInput, tax_no: '9133!中文' })
    expect(bad.ok).toBe(false)
    expect(bad.fieldErrors).toHaveProperty('tax_no')
  })

  it('拒绝非法主体、购方抬头、税号、交付说明', () => {
    const r = buildPortalApplyBody({
      ...validInput,
      entity_id: '',
      buyer_name: ' ',
      tax_no: '',
      destination: '',
      items: [],
    })
    expect(r.ok).toBe(false)
    expect(r.body).toBeNull()
    expect(r.fieldErrors).toHaveProperty('entity_id')
    expect(r.fieldErrors).toHaveProperty('buyer_name')
    expect(r.fieldErrors).toHaveProperty('tax_no')
    expect(r.fieldErrors).toHaveProperty('destination')

    const longFields = buildPortalApplyBody({
      ...validInput,
      buyer_name: 'a'.repeat(201),
      tax_no: 'b'.repeat(65),
      destination: 'c'.repeat(201),
      items: Array.from({ length: 201 }, () => ({ line_id: LINE1, amount: '1', tax_rate: '0.1' })),
    })
    expect(longFields.fieldErrors.buyer_name).toBeTruthy()
    expect(longFields.fieldErrors.tax_no).toBeTruthy()
    expect(longFields.fieldErrors.destination).toBeTruthy()
    expect(longFields.fieldErrors.items).toBe('明细过多')
  })

  it('明细行 line_id/金额/税率逐项校验（重复 line_id 提示合并、税率 (12,8) 精度）', () => {
    const r = buildPortalApplyBody({
      ...validInput,
      items: [
        { line_id: 'bad', amount: '10', tax_rate: '0.1' },
        { line_id: LINE1, amount: '0.00', tax_rate: '1.2' },
        { line_id: LINE1, amount: '-1', tax_rate: 'abc' },
        { line_id: LINE2, amount: '100.', tax_rate: '0.123456789' },
      ],
    })
    expect(r.ok).toBe(false)
    expect(r.fieldErrors['items[0].line_id']).toBeTruthy()
    expect(r.fieldErrors['items[1].amount']).toBeTruthy()
    expect(r.fieldErrors['items[2].line_id']).toBeTruthy()
    expect(r.fieldErrors['items[3].amount']).toBeTruthy()
    expect(r.fieldErrors['items[3].tax_rate']).toBeTruthy() // 9 位小数超 (12,8) 精度
    expect(r.fieldErrors['items[1].tax_rate']).toBeTruthy()

    const dup = buildPortalApplyBody({
      ...validInput,
      items: [
        { line_id: LINE1, amount: '100', tax_rate: '0.13' },
        { line_id: LINE1, amount: '200', tax_rate: '0.13' },
      ],
    })
    expect(dup.errors.join(' ')).toContain('同一合同项请合并填写金额')
  })

  it('pickBillApplyBodyFields 仅保留 012 正式 6 字段（剥离 basis_kind 与越权附加参数）', () => {
    const picked = pickBillApplyBodyFields({
      ...validInput,
      staff_proxy: true,
      applicant_id: ID1,
      approval_id: ID2,
      basis_kind: 'receivable',
      extra: 'x',
      items: [{ line_id: LINE1, amount: 100, tax_rate: 0.13, secret: 'no' }],
    })
    expect(picked).not.toHaveProperty('staff_proxy')
    expect(picked).not.toHaveProperty('applicant_id')
    expect(picked).not.toHaveProperty('extra')
    expect(picked).not.toHaveProperty('basis_kind')
    expect(Object.keys(picked!).sort()).toEqual(['buyer_name', 'destination', 'entity_id', 'invoice_kind', 'items', 'tax_no'])
    expect(picked!.items[0]).toEqual({ line_id: LINE1, amount: '100', tax_rate: '0.13' })

    expect(pickBillApplyBodyFields(null)).toBeNull()
    expect(pickBillApplyBodyFields([])).toBeNull()
  })
})

describe('UI-06-11 门户展示辅助（合同筛选、负票标识、BigInt 分含税合计）', () => {
  it('extractContractFilterOptions 仅从可见合同列表提取 UUID 合同标识与可读编号', () => {
    expect(extractContractFilterOptions(null)).toEqual([])
    const opts = extractContractFilterOptions([
      { id: ID1, contract_no: 'HT-2026-001' },
      { id: ID1, contract_no: 'HT-DUP' },
      { id: 'not-uuid', contract_no: 'BAD' },
      { contract_no: 'NO-ID' },
      { id: ID2, name: '技术服务合同B' },
    ])
    expect(opts).toHaveLength(2)
    expect(opts[0].contractId).toBe(ID1)
    expect(opts[0].label).toContain('HT-2026-001')
    expect(opts[1].label).toContain('技术服务合同B')
  })

  it('isRedInvoiceGross 仅以十进制负号判定红票金额（不经浮点）', () => {
    expect(isRedInvoiceGross('-4424.78')).toBe(true)
    expect(isRedInvoiceGross(' -1.00 ')).toBe(true)
    expect(isRedInvoiceGross('-0.00')).toBe(false)
    expect(isRedInvoiceGross('12000.00')).toBe(false)
    expect(isRedInvoiceGross('0')).toBe(false)
  })

  it('sumPortalInvoiceGross 用 BigInt 分累加非 void 票据 gross，排除作废且精度不丢分', () => {
    const sum = sumPortalInvoiceGross([
      { gross: '100000000000000.01', status: 'valid' },
      { gross: '-5000.00', status: 'partial' },
      { gross: '999999.99', status: 'void' },
      { gross: '0.10', status: 'reversed' },
      { gross: '0.20', status: 'valid' },
      { gross: 'bad', status: 'valid' },
    ])
    expect(sum).toBe('99999999995000.31')
    expect(sumPortalInvoiceGross([])).toBe('0.00')
  })
})

describe('UI-06-11 申请开票对接 750819c 门户合同披露与 TBD-88 A（普通成员 403 明确提示，不伪装降级）', () => {
  const CONTRACT_C = '66666666-6666-4666-8666-666666666666'
  const ENTITY_OTHER = '77777777-7777-4777-8777-777777777777'
  const GIFT_LINE = '88888888-8888-4888-8888-888888888888'

  it('同一主体多份合同均保留 contractIds，extractContractOptionsForEntity 按主体返回全部关联合同', () => {
    const list = {
      items: [
        { id: ID1, contract_no: 'HT-A1', title: '合同一', entity_id: ID3, lines: [{ line_id: LINE1, title: '软件', tax_rate: '0.13000000', amount: '20000.00', gift: false }] },
        { id: ID2, contract_no: 'HT-A2', title: '合同二', entity_id: ID3, lines: [{ line_id: LINE2, title: '实施', tax_rate: '0.13000000', amount: '5000.00', gift: false }] },
        { id: CONTRACT_C, contract_no: 'HT-B', title: '他主体合同', entity_id: ENTITY_OTHER, lines: [] },
      ],
    }
    const entities = extractEntityOptionsFromContracts(list)
    expect(entities).toHaveLength(2)
    expect(entities.find((e) => e.entityId === ID3)?.contractIds).toEqual([ID1, ID2])

    const forEntity = extractContractOptionsForEntity(list, ID3)
    expect(forEntity).toHaveLength(2)
    expect(forEntity.map((c) => c.contractId)).toEqual([ID1, ID2])
    expect(forEntity[0].label).toContain('HT-A1')
    expect(forEntity[0].lines[0]).toMatchObject({ lineId: LINE1, gift: false, amount: '20000.00' })
    expect(extractContractOptionsForEntity(list, ENTITY_OTHER)).toHaveLength(1)
    expect(extractContractOptionsForEntity(list, '***')).toEqual([])
  })

  it('lines[].line_id 优先于 id；gift=true 行标记赠送并禁用（不可作为可选默认行）且税率/金额原样保留', () => {
    const opts = extractLineOptionsFromContractDetail({
      lines: [
        { line_id: LINE1, id: '99999999-9999-4999-8999-999999999999', line_no: 1, title: 'AI 平台软件', unit: '套', qty: '1.000000', tax_rate: '0.13000000', amount: '20000.00', gift: false },
        { line_id: GIFT_LINE, line_no: 2, title: '赠送实施培训', unit: '次', tax_rate: '0.13000000', amount: '0.00', gift: true },
      ],
    })
    expect(opts).toHaveLength(2)
    expect(opts[0]).toMatchObject({ lineId: LINE1, gift: false, defaultTaxRate: '0.13000000', amount: '20000.00', lineNo: 1 })
    expect(opts[1]).toMatchObject({ lineId: GIFT_LINE, gift: true, lineNo: 2 })
    expect(opts[1].label).toContain('赠送')
    // field_modes 将 entity_id/lines 隐藏或 masked 时不伪造 line_id
    expect(extractLineOptionsFromContractDetail({ lines: [{ line_id: '***', title: '掩码' }] })).toEqual([])
  })

  it('validateApplyLineSources 拦截赠送行、跨主体合同、未披露明细合同与不存在的 line_id', () => {
    const linesByContract = {
      [ID1]: [
        { lineId: LINE1, label: '软件', defaultTaxRate: '0.13000000', gift: false, amount: '20000.00', lineNo: 1, unit: '套' },
        { lineId: GIFT_LINE, label: '赠送', defaultTaxRate: '0.13000000', gift: true, amount: '0.00', lineNo: 2, unit: '次' },
      ],
      [ID2]: [] as ReturnType<typeof extractLineOptionsFromContractDetail>,
    }
    const contractEntityById = { [ID1]: ID3, [ID2]: ID3, [CONTRACT_C]: ENTITY_OTHER }

    expect(validateApplyLineSources([{ contract_id: ID1, line_id: LINE1 }], linesByContract, ID3, contractEntityById)).toEqual([])
    expect(validateApplyLineSources([{ contract_id: ID1, line_id: GIFT_LINE }], linesByContract, ID3, contractEntityById).join(' ')).toContain('赠送')
    expect(validateApplyLineSources([{ contract_id: ID2, line_id: LINE2 }], linesByContract, ID3, contractEntityById).join(' ')).toContain('未披露')
    expect(validateApplyLineSources([{ contract_id: CONTRACT_C, line_id: LINE1 }], linesByContract, ID3, contractEntityById).join(' ')).toContain('主体')
    expect(validateApplyLineSources([{ contract_id: ID1, line_id: LINE2 }], linesByContract, ID3, contractEntityById).join(' ')).toContain('标的')

    const twoContracts = {
      ...linesByContract,
      [ID2]: [
        { lineId: LINE2, label: '实施', defaultTaxRate: '0.13', gift: false, amount: '5000.00', lineNo: 1, unit: '次' },
      ],
    }
    expect(
      validateApplyLineSources(
        [
          { contract_id: ID1, line_id: LINE1 },
          { contract_id: ID2, line_id: LINE2 },
        ],
        twoContracts,
        ID3,
        contractEntityById,
      ).join(' '),
    ).toContain('同一合同')
  })

  it('buildPortalApplyBody 支持 disallowedLineIds 兜底拒绝赠送行且不携带合同辅助筛选字段', () => {
    const input = {
      entity_id: ID3,
      buyer_name: '华东云智科技有限公司',
      tax_no: '91310000TEST0001XX',
      invoice_kind: 'vat_special',
      destination: 'finance@example.com',
      items: [
        { line_id: GIFT_LINE, amount: '100.00', tax_rate: '0.13', contract_id: ID1 } as { line_id: string; amount: string; tax_rate: string },
      ],
    }
    const blocked = buildPortalApplyBody(input, { disallowedLineIds: new Set([GIFT_LINE]) })
    expect(blocked.ok).toBe(false)
    expect(blocked.body).toBeNull()
    expect(blocked.errors.join(' ')).toContain('赠送')

    const clean = buildPortalApplyBody(
      { ...input, items: [{ line_id: LINE1, amount: '100.00', tax_rate: '0.13', contract_id: ID1 } as { line_id: string; amount: string; tax_rate: string }] },
      { disallowedLineIds: new Set([GIFT_LINE]) },
    )
    expect(clean.ok).toBe(true)
    expect(clean.body?.items[0]).toEqual({ line_id: LINE1, amount: '100.00', tax_rate: '0.13' })
  })

  it('applyInvoiceErrorView：普通成员无 portal_create 规则 403 给「无开票申请权限」明确提示，不伪装无主体降级；查询 403 标题不变', () => {
    const v = applyInvoiceErrorView(403, 'FORBIDDEN', '未授予该客户财务权限')
    expect(v.kind).toBe('forbidden')
    expect(v.title).toContain('无开票申请权限')
    expect(v.title).not.toContain('查看权限')
    expect(v.message).toBe('未授予该客户财务权限')
    expect(v.hint).toContain('fin_bill_request:portal_create')
    expect(v.hint).toContain('普通成员')
    expect(v.showLogin).toBe(false)

    const csrfLike = applyInvoiceErrorView(403, 'PORTAL_FORBIDDEN', '仅客户成员会话可访问')
    expect(csrfLike.kind).toBe('forbidden')
    expect(csrfLike.title).toContain('无开票申请权限')

    const siteDenied = applyInvoiceErrorView(409, '03_008_PORTAL_CONTRACT', '未开通合同查询')
    expect(siteDenied.kind).toBe('forbidden')
    expect(siteDenied.title).toContain('权限')
    expect(siteDenied.message).not.toContain('未披露')

    // 查询上下文旧行为保持不变
    expect(invoicePortalErrorView(403, 'FORBIDDEN', 'x').title).toBe('当前账号无发票查看权限')
  })

  it('portalApplyPreviewTotals 使用 BigInt 精确计算含税合计、预估税额（四舍五入到分）与预估不含税，禁浮点', () => {
    const t1 = portalApplyPreviewTotals([
      { amount: '20000.00', tax_rate: '0.13000000' },
      { amount: '1000.00', tax_rate: '0.06' },
    ])
    expect(t1).toEqual({ gross: '21000.00', tax: '2357.48', untaxed: '18642.52', validRowCount: 2 })

    // 0.03 * 0.2 / 1.2 = 0.005 元（恰为 0.5 分），四舍五入为 0.01 元，不含税 0.02 元
    const half = portalApplyPreviewTotals([{ amount: '0.03', tax_rate: '0.2' }])
    expect(half).toEqual({ gross: '0.03', tax: '0.01', untaxed: '0.02', validRowCount: 1 })

    const partial = portalApplyPreviewTotals([{ amount: '', tax_rate: '0.13' }, { amount: '10.00', tax_rate: '' }])
    expect(partial).toEqual({ gross: '0.00', tax: '0.00', untaxed: '0.00', validRowCount: 0 })
  })

  it('resolveContractLines：详情 lines 优先，详情仅标题/版本时回退列表已披露 lines，皆无则空数组（降级禁用）', () => {
    const listLines = extractLineOptionsFromContractDetail({
      lines: [{ line_id: LINE1, title: '列表软件', tax_rate: '0.13', amount: '100.00', gift: false }],
    })
    const fromDetail = resolveContractLines(
      { entity_id: ID3, lines: [{ line_id: LINE2, title: '详情实施', tax_rate: '0.06', amount: '200.00', gift: false }] },
      listLines,
    )
    expect(fromDetail.map((l) => l.lineId)).toEqual([LINE2])

    const fallbackList = resolveContractLines({ title: '合同A', revision: 2 }, listLines)
    expect(fallbackList.map((l) => l.lineId)).toEqual([LINE1])

    expect(resolveContractLines({ title: '合同A', revision: 2 }, [])).toEqual([])
    expect(resolveContractLines(null, [])).toEqual([])
  })
})
