/**
 * UI-06-11 客户中心发票页纯函数（REQ-06，PRODUCT §11.2.5 / §11.3.3 / §11.5.3，TECH §19.4）。
 * 严格契约：API-06-020 每项仅允许 id、invoice_no、gross、status、file_id、binding_id 六个字段；
 * 不展示税额、合同明细、申请编号、审批记录、购买方税号等内部字段，不泄露无归属信息。
 * 金额仅做十进制字符串格式化，绝不使用 Number 浮点参与金额计算。
 */

export const PORTAL_INVOICE_FIELDS = ['id', 'invoice_no', 'gross', 'status', 'file_id', 'binding_id'] as const

export interface PortalInvoiceItem {
  id: string
  invoice_no: string
  gross: string
  status: string
  file_id: string | null
  binding_id: null
}

export function isPortalUuid(val: unknown): val is string {
  return typeof val === 'string' && /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(val)
}

function str(v: unknown): string {
  return typeof v === 'string' ? v.trim() : ''
}

/** 白名单拣选：仅保留契约 6 字段，任何额外键（如 tax/net/customer_id/entity_id/approval_id）一律丢弃。 */
export function pickPortalInvoiceFields(raw: unknown): PortalInvoiceItem | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null
  const r = raw as Record<string, unknown>
  const id = str(r.id)
  const invoiceNo = str(r.invoice_no)
  const gross = str(r.gross)
  const status = str(r.status)
  if (!id || !invoiceNo || !/^-?\d+(\.\d{1,2})?$/.test(gross) || !status) return null
  return {
    id,
    invoice_no: invoiceNo,
    gross,
    status,
    file_id: typeof r.file_id === 'string' && r.file_id.trim() ? r.file_id : null,
    binding_id: null,
  }
}

export function normalizePortalInvoiceItems(rawList: unknown): PortalInvoiceItem[] {
  if (!Array.isArray(rawList)) return []
  const out: PortalInvoiceItem[] = []
  const seen = new Set<string>()
  for (const raw of rawList) {
    const picked = pickPortalInvoiceFields(raw)
    if (picked && !seen.has(picked.id)) {
      seen.add(picked.id)
      out.push(picked)
    }
  }
  return out
}

export function portalInvoicePageMeta(body: unknown): { hasMore: boolean; nextCursor: string | null } {
  const b = body && typeof body === 'object' ? (body as Record<string, unknown>) : {}
  const p = (b.page && typeof b.page === 'object' ? b.page : {}) as Record<string, unknown>
  const hasMore = p.has_more === true
  const nextCursor = hasMore && typeof p.next_cursor === 'string' && p.next_cursor.trim() ? p.next_cursor.trim() : null
  return { hasMore: Boolean(hasMore && nextCursor), nextCursor }
}

/** 游标 400/06_020_CURSOR 时自动去游标重试一次判定（禁止无限重试）。 */
export function shouldRetryWithoutCursor(status: number, code: string, alreadyRetried: boolean): boolean {
  if (alreadyRetried) return false
  return status === 400 && (code === '06_020_CURSOR' || code.endsWith('_CURSOR'))
}

export function portalInvoiceStatusLabel(status: string): string {
  const map: Record<string, string> = {
    valid: '有效',
    partial: '部分红冲',
    reversed: '已全额红冲',
  }
  return map[status] || status || '—'
}

/** 负 gross 标识红票金额（仅按十进制字符串符号判定，不经 Number 浮点）。 */
export function isRedInvoiceGross(gross: string): boolean {
  const s = String(gross || '').trim()
  return /^-\d+(\.\d{1,2})?$/.test(s) && !/^-0+(\.0+)?$/.test(s)
}

/** 当前已加载非 void 票据 gross 合计（BigInt 分精确累加，严禁浮点）。 */
export function sumPortalInvoiceGross(items: Array<{ gross: string; status: string }>): string {
  if (!Array.isArray(items)) return '0.00'
  const zero = BigInt(0)
  const hundred = BigInt(100)
  let cents = zero
  for (const it of items) {
    if (!it || it.status === 'void') continue
    const s = String(it.gross ?? '').trim()
    const m = /^(-?)(\d+)(?:\.(\d{1,2}))?$/.exec(s)
    if (!m) continue
    const frac = (m[3] || '').padEnd(2, '0')
    let v = BigInt(m[2]) * hundred + BigInt(frac || '0')
    if (m[1] === '-') v = -v
    cents += v
  }
  const neg = cents < zero
  const abs = neg ? -cents : cents
  const intPart = abs / hundred
  const fracPart = String(abs % hundred).padStart(2, '0')
  return `${neg ? '-' : ''}${intPart}.${fracPart}`
}

export function portalInvoiceStatusClass(status: string): string {
  const map: Record<string, string> = {
    valid: 'status-success',
    partial: 'status-warn',
    reversed: 'status-danger',
  }
  return map[status] || 'status-neutral'
}

/** 纯字符串千分位格式化（保留原始小数位与正负号，不经过浮点数）。 */
export function formatPortalMoneyText(input: string): string {
  const s = input.trim()
  const m = /^(-?)(\d+)(?:\.(\d{1,2}))?$/.exec(s)
  if (!m) return s || '—'
  const intPart = m[2].replace(/\B(?=(\d{3})+(?!\d))/g, ',')
  const frac = m[3] ? `.${m[3]}` : '.00'
  return `${m[1]}${intPart}${frac}`
}

export interface InvoiceLimitIssue {
  row: number | null
  lineId: string | null
  available: string | null
  requested: string | null
  message: string
}

/** 解析 06_012_INVOICE_LIMIT 的 errors 数组（message 形如 "line_id=<uuid> available=<金额> requested=<金额>"）。 */
export function parseInvoiceLimitIssues(rawIssues: unknown): InvoiceLimitIssue[] {
  if (!Array.isArray(rawIssues)) return []
  const out: InvoiceLimitIssue[] = []
  for (const item of rawIssues) {
    if (!item || typeof item !== 'object') continue
    const it = item as Record<string, unknown>
    const message = typeof it.message === 'string' ? it.message : ''
    const row = typeof it.row === 'number' && Number.isFinite(it.row) ? it.row : null
    const lineId = isPortalUuid(it.line_id) ? String(it.line_id) : null
    let available: string | null = null
    let requested: string | null = null
    let parsedLineId = lineId
    const m = /line_id=([0-9a-f-]{36})\s+available=(-?\d+(?:\.\d+)?)\s+requested=(-?\d+(?:\.\d+)?)/i.exec(message)
    if (m) {
      parsedLineId = m[1]
      available = m[2]
      requested = m[3]
    }
    out.push({ row, lineId: parsedLineId, available, requested, message })
  }
  return out
}

export interface PortalInvoiceErrorView {
  kind: 'login' | 'forbidden' | 'cursor' | 'limit' | 'buyer' | 'field' | 'server' | 'generic'
  title: string
  message: string
  hint: string
  showLogin: boolean
  retryable: boolean
  limitIssues: InvoiceLimitIssue[]
  fieldErrors: Record<string, string>
}

export function invoicePortalErrorView(
  status: number,
  code: string,
  rawMessage: string,
  rawIssues?: unknown,
  context: 'query' | 'apply' = 'query',
): PortalInvoiceErrorView {
  const message = rawMessage.trim()
  const baseIssues = parseInvoiceLimitIssues(rawIssues)
  const fieldErrors: Record<string, string> = {}
  if (Array.isArray(rawIssues)) {
    for (const item of rawIssues) {
      if (!item || typeof item !== 'object') continue
      const it = item as Record<string, unknown>
      if (typeof it.field === 'string' && it.field.trim()) {
        fieldErrors[it.field] = typeof it.message === 'string' ? it.message : message
      }
    }
  }

  if (status === 401 || code === 'PORTAL_LOGIN_REQUIRED' || code === '09_032_SESSION') {
    return {
      kind: 'login',
      title: '请先登录客户账号',
      message: '登录会话不存在或已失效，请登录客户中心后再查看发票。',
      hint: code || 'HTTP 401',
      showLogin: true,
      retryable: false,
      limitIssues: [],
      fieldErrors,
    }
  }
  if (code === '06_020_BUYER') {
    return {
      kind: 'forbidden',
      title: '无权查看指定合同的票据',
      message: '服务端未返回其他购方的票据信息（非当前购方或超出披露范围）。',
      hint: `${code} · HTTP ${status}`,
      showLogin: false,
      retryable: false,
      limitIssues: [],
      fieldErrors,
    }
  }
  if (code === '03_008_PORTAL_CONTRACT' && context === 'apply') {
    return {
      kind: 'forbidden',
      title: '当前账号无门户合同查询权限',
      message: message && !/sql|stack|select /i.test(message) ? message : '服务端未开放该成员的门户合同查询权限',
      hint: `合同读取准入被服务端拒绝（HTTP ${status || 409}，${code}）。请联系企业管理员确认合同查询与成员站点授权，本页不以“未披露主体”伪装降级。`,
      showLogin: false,
      retryable: false,
      limitIssues: [],
      fieldErrors,
    }
  }
  if (status === 403 || code === 'PORTAL_FORBIDDEN' || code === 'PORTAL_SITE_DENIED') {
    if (context === 'apply') {
      return {
        kind: 'forbidden',
        title: '当前账号无开票申请权限',
        message: message && !/sql|stack|select /i.test(message) ? message : '未授予该客户财务权限',
        hint: '按客户财务四层准入（TBD-88 A），普通成员（member_role=member）须由企业管理员授予 fin_bill_request:portal_create 权限后方可申请开票；企业管理员（admin）默认具备申请资格。本次未占用任何额度，也不会伪装成合同主体或明细降级。',
        showLogin: false,
        retryable: false,
        limitIssues: [],
        fieldErrors,
      }
    }
    return {
      kind: 'forbidden',
      title: '当前账号无发票查看权限',
      message:
        message && !/sql|stack|select /i.test(message)
          ? message
          : '当前成员身份、站点准入或角色权限未开放发票查询（服务端 403）。',
      hint: '为保护数据隔离，本页不会展示或推测其他客户企业的票据信息。',
      showLogin: false,
      retryable: false,
      limitIssues: [],
      fieldErrors,
    }
  }
  if (status === 400 && (code === '06_020_CURSOR' || code.endsWith('_CURSOR'))) {
    return {
      kind: 'cursor',
      title: '分页游标已失效',
      message: message || '游标失效',
      hint: '页面将自动清除游标并重新加载第一页。',
      showLogin: false,
      retryable: true,
      limitIssues: [],
      fieldErrors,
    }
  }
  if (status === 409 && code === '06_012_INVOICE_LIMIT') {
    return {
      kind: 'limit',
      title: '开票额度不足（服务端 409 已拒绝）',
      message: '部分明细申请金额超过当前剩余可开票额度，本次申请未占用任何额度，请调整金额后重试。',
      hint: message || '开票额度不足',
      showLogin: false,
      retryable: true,
      limitIssues: baseIssues,
      fieldErrors,
    }
  }
  if (code === '06_012_BUYER_MISMATCH') {
    return {
      kind: 'buyer',
      title: '购方或合同标的校验未通过',
      message: message || '购方抬头/税号与客户档案不一致，或合同标的不属于当前主体。',
      hint: '请核对购方名称、税号，以及合同标的所属主体与金额披露授权。',
      showLogin: false,
      retryable: false,
      limitIssues: baseIssues,
      fieldErrors,
    }
  }
  if (code === 'INVALID_FIELD' || code === '06_020_FILTER' || (status >= 400 && status < 500)) {
    return {
      kind: code === 'INVALID_FIELD' ? 'field' : 'generic',
      title: status === 422 ? '请求参数校验未通过（422）' : '请求被拒绝',
      message: message || '请检查填写内容是否符合要求',
      hint: code ? `错误码：${code}` : '',
      showLogin: false,
      retryable: status === 409,
      limitIssues: baseIssues,
      fieldErrors,
    }
  }
  return {
    kind: status === 0 || status >= 500 ? 'server' : 'generic',
    title: status === 0 || status >= 500 ? '服务暂不可用或网络异常' : '请求未完成',
    message: message || '请稍后重试',
    hint: code ? `错误码：${code}` : '',
    showLogin: false,
    retryable: true,
    limitIssues: [],
    fieldErrors: {},
  }
}

/** 申请开票上下文错误视图：403 明确提示无开票申请权限，而非“无查看权限”或伪装降级。 */
export function applyInvoiceErrorView(
  status: number,
  code: string,
  rawMessage: string,
  rawIssues?: unknown,
): PortalInvoiceErrorView {
  return invoicePortalErrorView(status, code, rawMessage, rawIssues, 'apply')
}

export function invoiceErrorFromUnknown(err: unknown, context: 'query' | 'apply' = 'query'): PortalInvoiceErrorView {
  if (err && typeof err === 'object') {
    const e = err as { status?: unknown; code?: unknown; message?: unknown; issues?: unknown; body?: Record<string, unknown> }
    const body = e.body && typeof e.body === 'object' ? e.body : null
    const status = typeof e.status === 'number' ? e.status : 0
    const code = String(body?.code || e.code || '')
    const message = String(body?.message || e.message || '')
    return invoicePortalErrorView(status, code, message, body?.errors || e.issues, context)
  }
  return invoicePortalErrorView(0, 'UNKNOWN', '操作未完成，请稍后重试', undefined, context)
}

export interface EntityOption {
  entityId: string
  label: string
  contractId?: string
  contractIds?: string[]
}

/** 仅从客户门户合同列表中提取真实出现的 entity_id（绝不写死或手输主体 UUID；B3 不含该字段时返回空数组）。 */
export function extractEntityOptionsFromContracts(payload: unknown): EntityOption[] {
  const list = Array.isArray(payload)
    ? payload
    : payload && typeof payload === 'object' && Array.isArray((payload as Record<string, unknown>).items)
      ? ((payload as Record<string, unknown>).items as unknown[])
      : []
  const out: EntityOption[] = []
  const indexByEntity = new Map<string, number>()
  for (const raw of list) {
    if (!raw || typeof raw !== 'object') continue
    const r = raw as Record<string, unknown>
    const entityId = typeof r.entity_id === 'string' && isPortalUuid(r.entity_id) ? r.entity_id : null
    if (!entityId) continue
    const cid = typeof r.id === 'string' && isPortalUuid(r.id) ? r.id : ''
    const existingIdx = indexByEntity.get(entityId)
    if (existingIdx !== undefined) {
      const item = out[existingIdx]
      if (cid && item.contractIds && !item.contractIds.includes(cid)) item.contractIds.push(cid)
      continue
    }
    const entityName = typeof r.entity_name === 'string' && r.entity_name.trim() ? r.entity_name.trim() : ''
    const title = typeof r.title === 'string' ? r.title : typeof r.contract_no === 'string' ? r.contract_no : ''
    indexByEntity.set(entityId, out.length)
    out.push({
      entityId,
      label: entityName ? `${entityName}（关联合同：${title}）` : `签约主体 ${entityId.slice(0, 8)}…（关联合同：${title || '—'}）`,
      ...(cid ? { contractId: cid, contractIds: [cid] } : {}),
    })
  }
  return out
}

export interface PortalLineOption {
  lineId: string
  label: string
  defaultTaxRate: string
  gift: boolean
  amount: string | null
  lineNo: number | null
  unit: string
}

/** 仅从客户门户合同列表/详情可见 lines[] 提取 line_id（赠送行标记 gift=true 供表单禁用；无可见明细返回空数组）。 */
export function extractLineOptionsFromContractDetail(payload: unknown): PortalLineOption[] {
  if (!payload || typeof payload !== 'object') return []
  const p = payload as Record<string, unknown>
  const rawList = Array.isArray(p.lines) ? p.lines : Array.isArray(p.items) ? p.items : []
  const out: PortalLineOption[] = []
  const seen = new Set<string>()
  for (const raw of rawList) {
    if (!raw || typeof raw !== 'object') continue
    const r = raw as Record<string, unknown>
    const id = str(r.line_id) || str(r.id)
    if (!isPortalUuid(id) || seen.has(id)) continue
    seen.add(id)
    const name = str(r.title) || str(r.name) || str(r.item_name) || str(r.description)
    const taxRate = str(r.tax_rate)
    const gift = r.gift === true || r.gift === 'true'
    const amountRaw = str(r.amount)
    const amount = /^\d+(\.\d{1,2})?$/.test(amountRaw) ? amountRaw : null
    const lineNo = typeof r.line_no === 'number' && Number.isInteger(r.line_no) ? r.line_no : null
    const prefix = lineNo !== null ? `第 ${lineNo} 项 · ` : ''
    const base = name ? `${prefix}${name}（${id.slice(0, 8)}…）` : `合同标的 ${id.slice(0, 8)}…`
    const suffix = gift
      ? ' · 赠送标的（不可开票）'
      : amount && parseFloatSafePositive(amount)
        ? ` · 含税 ${formatPortalMoneyText(amount)} 元`
        : ''
    out.push({
      lineId: id,
      label: `${base}${suffix}`,
      defaultTaxRate: /^\d+(\.\d+)?$/.test(taxRate) && compareDecimalToOne(taxRate) <= 0 ? taxRate : '0.13',
      gift,
      amount,
      lineNo,
      unit: str(r.unit),
    })
  }
  return out
}

/** 不用浮点判断字符串金额是否 > 0（避免 f64 参与金额判定）。 */
function parseFloatSafePositive(amount: string): boolean {
  return !/^0+(?:\.0+)?$/.test(amount)
}

export interface PortalContractApplyOption {
  contractId: string
  entityId: string
  label: string
  lines: PortalLineOption[]
}

/** 合并合同详情与列表披露的标的：详情 lines 非空优先；详情仅 title/revision 时回退列表 lines；皆无则空数组（降级禁用）。 */
export function resolveContractLines(detailPayload: unknown, listLines: PortalLineOption[]): PortalLineOption[] {
  if (detailPayload && typeof detailPayload === 'object') {
    const linesRaw = (detailPayload as Record<string, unknown>).lines
    if (Array.isArray(linesRaw) && linesRaw.length > 0) {
      return extractLineOptionsFromContractDetail(detailPayload)
    }
  }
  return Array.isArray(listLines) ? listLines : []
}

/** 从客户门户合同列表提取某签约主体下的全部可见合同（含各自列表披露的 lines，供按行辅助选择所属合同）。 */
export function extractContractOptionsForEntity(payload: unknown, entityId: string): PortalContractApplyOption[] {
  if (!isPortalUuid(entityId)) return []
  const list = Array.isArray(payload)
    ? payload
    : payload && typeof payload === 'object' && Array.isArray((payload as Record<string, unknown>).items)
      ? ((payload as Record<string, unknown>).items as unknown[])
      : []
  const out: PortalContractApplyOption[] = []
  const seen = new Set<string>()
  for (const raw of list) {
    if (!raw || typeof raw !== 'object') continue
    const r = raw as Record<string, unknown>
    const contractId = str(r.id)
    if (!isPortalUuid(contractId) || str(r.entity_id) !== entityId || seen.has(contractId)) continue
    seen.add(contractId)
    const no = str(r.contract_no)
    const title = str(r.title)
    const base = [no, title].filter(Boolean).join(' · ') || `合同 ${contractId.slice(0, 8)}…`
    out.push({
      contractId,
      entityId,
      label: `${base}（${contractId.slice(0, 8)}…）`,
      lines: extractLineOptionsFromContractDetail(r),
    })
  }
  return out
}

export interface ContractFilterOption {
  contractId: string
  label: string
}

/** 从客户门户合同列表提取合同筛选下拉项（仅真实 UUID 合同 id 与编号/名称标签）。 */
export function extractContractFilterOptions(payload: unknown): ContractFilterOption[] {
  const list = Array.isArray(payload)
    ? payload
    : payload && typeof payload === 'object' && Array.isArray((payload as Record<string, unknown>).items)
      ? ((payload as Record<string, unknown>).items as unknown[])
      : []
  const out: ContractFilterOption[] = []
  const seen = new Set<string>()
  for (const raw of list) {
    if (!raw || typeof raw !== 'object') continue
    const r = raw as Record<string, unknown>
    const contractId = str(r.id)
    if (!isPortalUuid(contractId) || seen.has(contractId)) continue
    seen.add(contractId)
    const no = str(r.contract_no) || str(r.name) || str(r.title)
    out.push({
      contractId,
      label: no ? `${no}（${contractId.slice(0, 8)}…）` : `合同 ${contractId.slice(0, 8)}…`,
    })
  }
  return out
}

export interface PortalApplyItemInput {
  line_id: string
  amount: string
  tax_rate: string
}

export interface PortalApplyInput {
  entity_id: string
  buyer_name: string
  tax_no: string
  invoice_kind: string
  destination: string
  items: PortalApplyItemInput[]
}

export interface PortalApplyBody {
  entity_id: string
  buyer_name: string
  tax_no: string
  invoice_kind: string
  destination: string
  items: Array<{ line_id: string; amount: string; tax_rate: string }>
}

/**
 * 校验申请明细行来源：合同须属于所选签约主体、该合同已披露标的明细、line_id 来自其 lines[] 且非赠送行。
 * 纯函数，返回错误文案列表（空数组表示通过）。
 */
export function validateApplyLineSources(
  rows: Array<{ contract_id: string; line_id: string }>,
  linesByContract: Record<string, PortalLineOption[]>,
  expectedEntityId: string,
  contractEntityById: Record<string, string>,
): string[] {
  const errors: string[] = []
  const distinctContracts = new Set(rows.map((r) => String(r.contract_id || '').trim()).filter(Boolean))
  if (distinctContracts.size > 1) {
    errors.push('同一笔开票申请只能基于同一合同标的填写（不同合同请拆分为多笔申请提交，后端 012 亦校验同合同同币种）')
    return errors
  }
  rows.forEach((row, idx) => {
    const cid = String(row.contract_id || '').trim()
    const lineId = String(row.line_id || '').trim()
    if (!isPortalUuid(cid) || contractEntityById[cid] !== expectedEntityId) {
      errors.push(`第 ${idx + 1} 行所属合同与所选签约主体不一致，同一申请不能跨主体混开`)
      return
    }
    const lines = linesByContract[cid]
    if (!Array.isArray(lines) || lines.length === 0) {
      errors.push(`第 ${idx + 1} 行所属合同未披露标的明细，不能提交开票申请`)
      return
    }
    const opt = isPortalUuid(lineId) ? lines.find((o) => o.lineId === lineId) : undefined
    if (!opt) {
      errors.push(`第 ${idx + 1} 行标的 line_id 不在该合同已披露标的列表中`)
      return
    }
    if (opt.gift) {
      errors.push(`第 ${idx + 1} 行选择了赠送标的（${opt.label}），赠送行不可开票`)
    }
  })
  return errors
}

/** 与 crates/finance/src/models.rs BillApplyReq 严格对齐（不多发字段，金额/税率十进制字符串）。 */
export function buildPortalApplyBody(input: PortalApplyInput, guard?: { disallowedLineIds?: ReadonlySet<string> }): {
  ok: boolean
  errors: string[]
  fieldErrors: Record<string, string>
  body: PortalApplyBody | null
} {
  const errors: string[] = []
  const fieldErrors: Record<string, string> = {}
  const entityId = input.entity_id.trim()
  if (!isPortalUuid(entityId)) {
    errors.push('签约主体 entity_id 须来自客户可见合同的主体选择器')
    fieldErrors.entity_id = '请选择系统列出的签约主体'
  }
  const invoiceKind = input.invoice_kind.trim()
  if (invoiceKind !== 'vat_special' && invoiceKind !== 'vat_normal') {
    errors.push('发票类型仅支持增值税专用发票（vat_special）或增值税普通发票（vat_normal）')
    fieldErrors.invoice_kind = '发票类型不合法'
  }
  const buyerName = input.buyer_name.trim()
  if (!buyerName || buyerName.length > 200) {
    errors.push('购方抬头 buyer_name 必填且不超过 200 字（须与客户档案名称完全一致）')
    fieldErrors.buyer_name = '购方抬头不能为空或超长'
  }
  const taxNo = input.tax_no.replace(/\s+/g, '').toUpperCase()
  if (!taxNo || !/^[A-Z0-9-]{1,64}$/.test(taxNo)) {
    errors.push('纳税人识别号 tax_no 必填且仅含字母/数字/-，长度不超过 64 字')
    fieldErrors.tax_no = taxNo ? '税号仅允许字母、数字与连字符' : '请填写纳税人识别号'
  }
  const destination = input.destination.trim()
  if (!destination || destination.length > 200) {
    errors.push('交付说明 destination 必填（1～200 字，例如收票邮箱）')
    fieldErrors.destination = '交付说明不能为空或超长'
  }
  if (!Array.isArray(input.items) || input.items.length === 0) {
    errors.push('请至少添加一条合同标的明细行')
    fieldErrors.items = '明细不能为空'
  } else if (input.items.length > 200) {
    errors.push('明细行数不能超过 200 行')
    fieldErrors.items = '明细过多'
  }

  const seen = new Set<string>()
  const cleanItems: PortalApplyBody['items'] = []
  input.items.forEach((it, idx) => {
    const lineId = String(it.line_id || '').trim()
    if (!isPortalUuid(lineId)) {
      errors.push(`第 ${idx + 1} 行 line_id 须为可见合同标的 UUID`)
      fieldErrors[`items[${idx}].line_id`] = '标的 line_id 不合法'
      return
    }
    if (guard?.disallowedLineIds?.has(lineId)) {
      errors.push(`第 ${idx + 1} 行标的为赠送标的或已禁用标的，赠送行不可开票`)
      fieldErrors[`items[${idx}].line_id`] = '赠送标的不可开票，请改选非赠送标的'
      return
    }
    if (seen.has(lineId)) {
      errors.push(`第 ${idx + 1} 行：同一合同项请合并填写金额，不能分两行重复提交（line_id 重复）`)
      fieldErrors[`items[${idx}].line_id`] = '同一合同项请合并填写金额，不能分两行重复提交'
    }
    seen.add(lineId)
    const amount = String(it.amount || '').trim()
    if (!/^\d+(\.\d{1,2})?$/.test(amount) || /^0+(\.0{1,2})?$/.test(amount)) {
      errors.push(`第 ${idx + 1} 行申请开票金额须为大于 0 的十进制数（最多 2 位小数）`)
      fieldErrors[`items[${idx}].amount`] = '金额须大于 0 且最多两位小数'
    }
    const taxRate = String(it.tax_rate || '').trim()
    if (!/^(?:\d+|\d+\.\d{1,8})$/.test(taxRate) || compareDecimalToOne(taxRate) > 0) {
      errors.push(`第 ${idx + 1} 行税率须为 0～1 之间的比例字符串（最多 8 位小数，如 0.13000000）`)
      fieldErrors[`items[${idx}].tax_rate`] = '税率须为 0～1 的小数比例且最多 8 位小数'
    }
    cleanItems.push({ line_id: lineId, amount, tax_rate: taxRate })
  })

  if (errors.length) return { ok: false, errors, fieldErrors, body: null }
  const body: PortalApplyBody = {
    entity_id: entityId,
    buyer_name: buyerName,
    tax_no: taxNo,
    invoice_kind: invoiceKind,
    destination,
    items: cleanItems,
  }
  return { ok: true, errors: [], fieldErrors: {}, body }
}

/** 十进制字符串与 1 比较（-1、0、1 表示小于/等于/大于 1，纯字符串计算）。 */
function compareDecimalToOne(numStr: string): number {
  const parts = numStr.split('.')
  const intPart = parts[0].replace(/^0+/, '') || '0'
  if (intPart !== '0') return 1
  const frac = (parts[1] || '').replace(/0+$/, '')
  return frac.length > 0 ? -1 : 0
}

/** 从完整请求 DTO 中仅拣选 BillApplyReq 白名单字段（BFF 转发前净化输入）。 */
export function pickBillApplyBodyFields(raw: unknown): PortalApplyBody | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null
  const r = raw as Record<string, unknown>
  const itemsRaw = Array.isArray(r.items) ? r.items : []
  return {
    entity_id: str(r.entity_id),
    buyer_name: str(r.buyer_name),
    tax_no: str(r.tax_no),
    invoice_kind: str(r.invoice_kind),
    destination: str(r.destination),
    items: itemsRaw.map((it) => {
      const row = (it && typeof it === 'object' ? it : {}) as Record<string, unknown>
      return {
        line_id: str(row.line_id),
        amount: typeof row.amount === 'string' ? row.amount.trim() : row.amount !== undefined && row.amount !== null ? String(row.amount) : '',
        tax_rate:
          typeof row.tax_rate === 'string' ? row.tax_rate.trim() : row.tax_rate !== undefined && row.tax_rate !== null ? String(row.tax_rate) : '',
      }
    }),
  }
}

function moneyTextToCents(text: string): bigint | null {
  const s = text.trim()
  if (!/^\d+(?:\.\d{1,2})?$/.test(s)) return null
  const [intPart, fracPart = ''] = s.split('.')
  const cents = BigInt(intPart) * 100n + BigInt(fracPart.padEnd(2, '0'))
  return cents > 0n ? cents : null
}

function rateRatioToScaled(text: string): bigint | null {
  const s = text.trim()
  if (!/^(?:\d+|\d+\.\d{1,8})$/.test(s) || compareDecimalToOne(s) > 0) return null
  const [intPart, fracPart = ''] = s.split('.')
  return BigInt(intPart) * 100000000n + BigInt(fracPart.padEnd(8, '0'))
}

function centsToMoneyText(cents: bigint): string {
  const neg = cents < 0n
  const abs = neg ? -cents : cents
  const whole = abs / 100n
  const frac = String(abs % 100n).padStart(2, '0')
  return `${neg ? '-' : ''}${whole}.${frac}`
}

/**
 * 申请明细底部预估汇总（PRODUCT §11.3.3）：
 * - 含税合计 Σ amount（与 012 reserved 占用口径一致）；
 * - 每行预估税额 = round_half_up(amount × tax_rate / (1 + tax_rate), 2)，预估不含税 = 含税 − 预估税额。
 * 全程使用 BigInt 分/10^8 定点整数运算，禁止浮点参与金额与税率计算。
 */
export function portalApplyPreviewTotals(items: Array<{ amount: string; tax_rate: string }>): {
  gross: string
  tax: string
  untaxed: string
  validRowCount: number
} {
  const scale = 100000000n
  let grossCents = 0n
  let taxCents = 0n
  let validRowCount = 0
  for (const row of items || []) {
    const cents = moneyTextToCents(String(row?.amount ?? ''))
    const rate = rateRatioToScaled(String(row?.tax_rate ?? ''))
    if (cents === null || rate === null) continue
    validRowCount += 1
    grossCents += cents
    const denom = scale + rate
    // 正整数四舍五入：floor((2*a + b) / (2*b))
    taxCents += (2n * cents * rate + denom) / (2n * denom)
  }
  return {
    gross: centsToMoneyText(grossCents),
    tax: centsToMoneyText(taxCents),
    untaxed: centsToMoneyText(grossCents - taxCents),
    validRowCount,
  }
}
