/**
 * B4-S1 应收与收款核销 API 客户端（REQ-06，UI-06-01～06，TECH §18）。
 * URL、Body 字段、路径参数与 If-Match 版本对象以 apps/api/src/routes.rs、handlers/finance.rs、models.rs、service.rs、ops.rs 实现为准。
 */
import { apiRequest, ApiClientError } from './http'
import { newUuid } from './ids'
import {
  FIN_RESOURCE_SPECS,
  isPositiveMoney,
  isUuid,
  strOrEmpty,
  type CreatePlanBody,
  type FinResourceKey,
} from './financeRules'
import { FIN_S2_RESOURCE_SPECS, type FinS2ResourceKey, type FinS2Spec } from './financeS2Rules'
import { FIN_S3_RESOURCE_SPECS, type FinS3ResourceKey } from './financeS3Rules'

export type AnyFinResourceKey = FinResourceKey | FinS2ResourceKey | FinS3ResourceKey

function finSpecOf(resource: AnyFinResourceKey): FinS2Spec | undefined {
  return (
    (FIN_RESOURCE_SPECS as Record<string, FinS2Spec>)[resource] ||
    (FIN_S2_RESOURCE_SPECS as Record<string, FinS2Spec>)[resource] ||
    (FIN_S3_RESOURCE_SPECS as Record<string, FinS2Spec>)[resource]
  )
}

export type FinRow = Record<string, unknown> & { id?: string }

export interface FinPageInfo {
  has_more: boolean
  next_cursor: string | null
  limit: number
}

export interface FinListResult {
  items: FinRow[]
  page: FinPageInfo
  /** 列表行详情（list_cols 之外的字段）读取失败的行：rowId -> 错误说明，页面据此标注而不伪造字段。 */
  detailErrors: Record<string, string>
  requestId?: string
}

export interface FinFilterInput {
  [key: string]: string | number | boolean | null | undefined
}

export interface FinListOptions {
  filters?: FinFilterInput
  limit?: number
  cursor?: string | null
  /** 是否并发补取详情列（列表接口只返回 list_cols 摘要列，金额/状态子字段多在 detail_cols）。 */
  hydrateDetails?: boolean
}

export function buildFinListQuery(resource: AnyFinResourceKey, options: FinListOptions = {}): Record<string, string | number> {
  const spec = finSpecOf(resource)
  if (!spec) throw new Error(`未登记的财务资源：${String(resource)}`)
  const query: Record<string, string | number> = {}
  const limit = options.limit ?? 20
  if (!Number.isInteger(limit) || limit < 1 || limit > 100) {
    throw new Error(`分页 limit 须为 1～100 的整数（当前 ${limit}）`)
  }
  query.limit = limit
  if (options.cursor && options.cursor.trim()) query.cursor = options.cursor.trim()

  for (const [key, raw] of Object.entries(options.filters || {})) {
    if (raw === undefined || raw === null || String(raw).trim() === '') continue
    const rule = spec.filters[key]
    if (!rule) {
      throw new Error(`${spec.kebab} 不支持筛选字段 ${key}（06_${spec.listNo}_FILTER 白名单约束）`)
    }
    const value = String(raw).trim()
    if (rule.type === 'uuid' && !isUuid(value)) {
      throw new Error(`筛选字段 ${key} 须为合法 UUID`)
    }
    if (rule.type === 'bool' && value !== 'true' && value !== 'false') {
      throw new Error(`筛选字段 ${key} 须为 true/false`)
    }
    if (rule.type === 'enum' && rule.values && !rule.values.includes(value)) {
      throw new Error(`筛选字段 ${key} 取值 ${value} 不在允许范围（${rule.values.join('|')}）`)
    }
    query[key] = value
  }
  return query
}

export async function getFinRecord(resource: AnyFinResourceKey, id: string): Promise<FinRow> {
  const spec = finSpecOf(resource)
  const kebab = spec?.kebab || resource
  const res = await apiRequest<FinRow>('GET', `/api/v1/staff/records/${encodeURIComponent(kebab)}/${encodeURIComponent(id)}`)
  return res.data || {}
}

async function mapWithConcurrency<T, R>(items: T[], concurrency: number, worker: (item: T) => Promise<R>): Promise<R[]> {
  const out = new Array<R>(items.length)
  let cursor = 0
  const lanes = Array.from({ length: Math.min(concurrency, items.length) }, async () => {
    while (cursor < items.length) {
      const idx = cursor
      cursor += 1
      out[idx] = await worker(items[idx])
    }
  })
  await Promise.all(lanes)
  return out
}

export async function listFinPage(resource: AnyFinResourceKey, options: FinListOptions = {}): Promise<FinListResult> {
  const spec = finSpecOf(resource)
  const query = buildFinListQuery(resource, options)
  const res = await apiRequest<{ items?: FinRow[] }>('GET', `/api/v1/staff/records/${encodeURIComponent(spec?.kebab || resource)}`, { query })
  const rawItems = Array.isArray(res.data?.items) ? res.data.items : []
  const hasMore = Boolean(res.page?.has_more)
  const nextCursor = res.page?.next_cursor ?? null

  if (!options.hydrateDetails || rawItems.length === 0) {
    return {
      items: rawItems,
      page: { has_more: hasMore, next_cursor: nextCursor, limit: Number(query.limit) },
      detailErrors: {},
      requestId: res.requestId,
    }
  }

  const detailErrors: Record<string, string> = {}
  const details = await mapWithConcurrency(rawItems, 6, async (row) => {
    const id = strOrEmpty(row.id)
    if (!id) return null
    try {
      return await getFinRecord(resource, id)
    } catch (err) {
      detailErrors[id] =
        err instanceof ApiClientError ? `${err.code}（HTTP ${err.status}）` : '详情读取失败'
      return null
    }
  })
  const items = rawItems.map((row, i) => ({ ...row, ...(details[i] || {}) }))
  return {
    items,
    page: { has_more: hasMore, next_cursor: nextCursor, limit: Number(query.limit) },
    detailErrors,
    requestId: res.requestId,
  }
}

/** 拉取同一过滤条件下的多页记录（带硬上限 maxItems，超出返回 truncated=true 供页面显式提示）。 */
export async function findManyFinRecords(
  resource: AnyFinResourceKey,
  filters: FinFilterInput = {},
  options: { maxItems?: number; pageSize?: number; hydrateDetails?: boolean } = {},
): Promise<{ items: FinRow[]; truncated: boolean; detailErrors: Record<string, string> }> {
  const maxItems = options.maxItems ?? 200
  const pageSize = options.pageSize ?? 50
  const items: FinRow[] = []
  const detailErrors: Record<string, string> = {}
  let cursor: string | null = null
  for (let guard = 0; guard < 20 && items.length < maxItems; guard += 1) {
    const page = await listFinPage(resource, { filters, limit: pageSize, cursor, hydrateDetails: options.hydrateDetails })
    items.push(...page.items)
    Object.assign(detailErrors, page.detailErrors)
    if (!page.page.has_more || !page.page.next_cursor) {
      return { items: items.slice(0, maxItems), truncated: items.length > maxItems, detailErrors }
    }
    cursor = page.page.next_cursor
  }
  return { items: items.slice(0, maxItems), truncated: true, detailErrors }
}

export interface FinWriteResult<T = Record<string, unknown>> {
  data: T
  requestId?: string
  etagVersion?: number
}

async function postFin<T = Record<string, unknown>>(
  path: string,
  body: unknown,
  idempotencyKey: string,
  rowVersion?: number,
): Promise<FinWriteResult<T>> {
  const res = await apiRequest<T>('POST', path, {
    body,
    idempotencyKey: idempotencyKey.trim() || newUuid(),
    ...(rowVersion !== undefined ? { version: rowVersion } : {}),
  })
  return { data: res.data, requestId: res.requestId, etagVersion: res.etagVersion }
}

// ---------------------------------------------------------------------------
// 路径与动作 URL 严格对齐 apps/api/src/routes.rs:776-826 与 finance.rs
// ---------------------------------------------------------------------------

export const finApi = {
  /** API-06-001 建立分期收款计划（路由 /receivable-plans，不校验 If-Match）。 */
  createPlan: (body: CreatePlanBody, idemKey: string) =>
    postFin('/api/v1/staff/receivable-plans', body, idemKey),

  /** API-06-023 / SM0602-1-A01 计划入账（If-Match = fin_plan.row_version，reason 必填）。 */
  bookPlan: (id: string, body: { reason: string; evidence_ids?: string[] }, rowVersion: number, idemKey: string) =>
    postFin(`/api/v1/staff/actions/fin-plan/${encodeURIComponent(id)}/sm0602-1-a01`, body, idemKey, rowVersion),

  /** API-06-024 / SM0602-1-A02 计划取消（If-Match = fin_plan.row_version，reason 必填）。 */
  cancelPlan: (id: string, body: { reason: string; evidence_ids?: string[] }, rowVersion: number, idemKey: string) =>
    postFin(`/api/v1/staff/actions/fin-plan/${encodeURIComponent(id)}/sm0602-1-a02`, body, idemKey, rowVersion),

  /** API-06-002 登记用量（路由 /usages，权限 fin_usage:create，不校验 If-Match）。 */
  createUsage: (
    body: { line_id: string; batch_no: string; quantity: string; unit_price: string; confirmed_at: string; proof_id: string },
    idemKey: string,
  ) => postFin('/api/v1/staff/usages', body, idemKey),

  /** API-06-003 应收调整（路由 receivable-lines/{fin_ar_line.id}/adjustments；If-Match = fin_ar_line.row_version）。 */
  adjustReceivable:
    (
      arLineId: string,
      body: {
        kind: string
        delta: string
        new_due?: string
        cause: string
        period_id: string
        approval_id: string
        evidence_ids?: string[]
      },
      arLineRowVersion: number,
      idemKey: string,
    ) =>
      postFin(`/api/v1/staff/receivable-lines/${encodeURIComponent(arLineId)}/adjustments`, body, idemKey, arLineRowVersion),

  /** API-06-004 登记催收承诺（路由 receivables/{id}/contacts；代码强制 If-Match = fin_receivable.row_version）。 */
  createDunning:
    (
      arId: string,
      body: {
        contacted_at: string
        note: string
        promised_amount?: string
        promised_on?: string
        next_at?: string
      },
      arRowVersion: number,
      idemKey: string,
    ) => postFin(`/api/v1/staff/receivables/${encodeURIComponent(arId)}/contacts`, body, idemKey, arRowVersion),

  /** 新建财务期间（权限 API-06-021 fin_period:create，路由 /definitions/fin-period）。 */
  createPeriod: (body: { entity_id: string; starts_on: string; ends_on: string }, idemKey: string) =>
    postFin('/api/v1/staff/definitions/fin-period', body, idemKey),

  /** 期间关账 SM0601-1-A01（权限 API-06-022 fin_period:sm0601-1-a01；If-Match = fin_period.row_version）。 */
  closePeriod: (
    id: string,
    body: { reason: string; approval_id?: string; evidence_ids?: string[] },
    rowVersion: number,
    idemKey: string,
  ) => postFin(`/api/v1/staff/actions/fin-period/${encodeURIComponent(id)}/sm0601-1-a01`, body, idemKey, rowVersion),

  /** 账户停用/启用（权限 API-06-025/026；If-Match = fin_bank_account.row_version）。 */
  bankAccountAction: (
    id: string,
    actionCode: 'sm0609-1-a01' | 'sm0609-1-a02',
    body: { reason: string },
    rowVersion: number,
    idemKey: string,
  ) => postFin(`/api/v1/staff/actions/fin-bank-account/${encodeURIComponent(id)}/${actionCode}`, body, idemKey, rowVersion),

  /** API-06-005 流水预检（路由 /receipt-imports，不校验 If-Match）。 */
  precheckImport: (body: { account_id: string; file_id: string }, idemKey: string) =>
    postFin<{ import_id: string; accepted: number; rejected: number; errors_id?: string | null }>(
      '/api/v1/staff/receipt-imports',
      body,
      idemKey,
    ),

  /** 批次导入/补导（sm0610-1-a01 / sm0610-1-a02，If-Match = fin_import.row_version，reason 必填）。 */
  importAction: (
    id: string,
    actionCode: 'sm0610-1-a01' | 'sm0610-1-a02',
    body: { reason: string; evidence_ids?: string[] },
    rowVersion: number,
    idemKey: string,
  ) => postFin(`/api/v1/staff/actions/fin-import/${encodeURIComponent(id)}/${actionCode}`, body, idemKey, rowVersion),

  /** API-06-006 手工登记到账（路由 /receipts，不校验 If-Match）。 */
  createReceipt:
    (
      body: {
        account_id: string
        trade_no?: string
        payer: string
        received_at: string
        amount: string
        currency: string
        period_id: string
        proof_id?: string
        purpose?: string
      },
      idemKey: string,
    ) => postFin('/api/v1/staff/receipts', body, idemKey),

  /** API-06-007 申请认领（路由 /receipts/{receipt_id}/claims，receipt_id 在路径；If-Match = fin_receipt.row_version）。 */
  createClaim:
    (
      receiptId: string,
      body: { customer_id: string; contract_id?: string; amount: string; proof_id?: string },
      receiptRowVersion: number,
      idemKey: string,
    ) => postFin(`/api/v1/staff/receipts/${encodeURIComponent(receiptId)}/claims`, body, idemKey, receiptRowVersion),

  /** 认领核实通过/驳回/撤销（sm0612-1-a01/a02/a03，If-Match = fin_claim.row_version）。 */
  claimAction: (
    id: string,
    actionCode: 'sm0612-1-a01' | 'sm0612-1-a02' | 'sm0612-1-a03',
    body: { reason: string; conclusion?: string; evidence_ids?: string[] },
    claimRowVersion: number,
    idemKey: string,
  ) => postFin(`/api/v1/staff/actions/fin-claim/${encodeURIComponent(id)}/${actionCode}`, body, idemKey, claimRowVersion),

  /** API-06-008 分配核销（路由 /claims/{claim_id}/allocations；If-Match = fin_claim.row_version）。 */
  allocateClaim:
    (
      claimId: string,
      body: {
        period_id: string
        amount: string
        items?: Array<{ ar_id: string; amount: string }>
        approval_id?: string
      },
      claimRowVersion: number,
      idemKey: string,
    ) => postFin(`/api/v1/staff/claims/${encodeURIComponent(claimId)}/allocations`, body, idemKey, claimRowVersion),

  /** API-06-009 反核销（路由 /allocations/{original_id}/reversals；If-Match = fin_allocation.row_version）。 */
  reverseAllocation:
    (
      originalId: string,
      body: { amount: string; period_id: string; approval_id: string; reason: string },
      allocRowVersion: number,
      idemKey: string,
    ) =>
      postFin(
        `/api/v1/staff/allocations/${encodeURIComponent(originalId)}/reversals`,
        body,
        idemKey,
        allocRowVersion,
      ),
}

// ---------------------------------------------------------------------------
// 基础资料查询（无权限时返回 error 供页面降级为手工 UUID 录入，不阻断财务主流程）
// ---------------------------------------------------------------------------

export interface LookupResult {
  items: FinRow[]
  error: unknown | null
  forbidden: boolean
}

const LOOKUP_WHITELIST: Record<string, string[]> = {
  'ct-contract': ['customer_id', 'entity_id', 'sign_state'],
  'ct-version': ['contract_id', 'prior_id'],
  'ct-line': ['version_id', 'quote_line_id'],
}

export async function fetchLookup(
  resource: string,
  filters: Record<string, string | undefined> = {},
): Promise<LookupResult> {
  try {
    const query: Record<string, string> = {}
    const allowed = LOOKUP_WHITELIST[resource]
    if (allowed) {
      query.limit = '100'
      for (const [k, v] of Object.entries(filters)) {
        if (v && allowed.includes(k)) query[k] = v
      }
    }
    const res = await apiRequest<{ items?: FinRow[] }>(
      'GET',
      `/api/v1/staff/records/${encodeURIComponent(resource)}`,
      Object.keys(query).length ? { query } : {},
    )
    return { items: Array.isArray(res.data?.items) ? res.data.items : [], error: null, forbidden: false }
  } catch (err) {
    const forbidden = err instanceof ApiClientError && (err.status === 403 || err.status === 404)
    return { items: [], error: err, forbidden }
  }
}

// ---------------------------------------------------------------------------
// 受控文件上传与下载（上传走 /staff/uploads + complete；下载仅服务端 Blob 流，不生成外部直链）
// ---------------------------------------------------------------------------

const UPLOAD_ALLOWED_MIMES = new Set([
  'text/plain',
  'text/csv',
  'application/pdf',
  'image/png',
  'image/jpeg',
  'application/json',
  'application/octet-stream',
])

export const MAX_UPLOAD_SIZE = 2 * 1024 * 1024

export function resolveUploadMime(file: { name: string; type?: string }): string {
  const raw = (file.type || '').trim().toLowerCase()
  if (raw && UPLOAD_ALLOWED_MIMES.has(raw)) return raw
  if (file.name.toLowerCase().endsWith('.csv')) return 'text/csv'
  if (file.name.toLowerCase().endsWith('.txt')) return 'text/plain'
  if (file.name.toLowerCase().endsWith('.pdf')) return 'application/pdf'
  return raw || 'application/octet-stream'
}

export function validateUploadFile(file: { name: string; size: number; type?: string }): string {
  if (!file.name || file.size <= 0) return '请选择非空文件'
  if (file.size > MAX_UPLOAD_SIZE) return '文件超过上传大小上限（2MB）'
  const mime = resolveUploadMime(file)
  if (!UPLOAD_ALLOWED_MIMES.has(mime)) {
    return `不支持的文件类型（${mime}），仅支持 CSV/TXT/PDF/PNG/JPG/JSON`
  }
  return ''
}

export async function sha256Hex(buffer: ArrayBuffer): Promise<string> {
  const subtle = globalThis.crypto?.subtle
  if (!subtle) throw new ApiClientError(0, 'CRYPTO_UNAVAILABLE', '当前浏览器环境不支持 WebCrypto 摘要计算')
  const digest = await subtle.digest('SHA-256', buffer)
  return Array.from(new Uint8Array(digest))
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('')
}

export function bufferToBase64(buffer: ArrayBuffer): string {
  const bytes = new Uint8Array(buffer)
  let binary = ''
  const chunk = 0x8000
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk))
  }
  return globalThis.btoa(binary)
}

export async function uploadFinanceFile(
  file: { name: string; type?: string; size: number; arrayBuffer: () => Promise<ArrayBuffer> },
  purpose = 'fin_s1_proof',
): Promise<{ fileId: string; uploadId: string; digest: string }> {
  const problem = validateUploadFile(file)
  if (problem) throw new ApiClientError(422, 'UPLOAD_INVALID_LOCAL', problem)
  const mime = resolveUploadMime(file)
  const init = await apiRequest<{ id?: string; upload_id?: string }>('POST', '/api/v1/staff/uploads', {
    body: { name: file.name, size: file.size, mime, purpose },
    idempotencyKey: newUuid(),
  })
  const uploadId = String(init.data.id || init.data.upload_id || '')
  if (!uploadId) throw new ApiClientError(200, 'UPLOAD_INIT_INVALID', '上传会话响应缺少 id')
  const buf = await file.arrayBuffer()
  const digest = await sha256Hex(buf)
  const content_base64 = bufferToBase64(buf)
  const done = await apiRequest<{ file_id?: string }>('POST', `/api/v1/staff/uploads/${encodeURIComponent(uploadId)}/complete`, {
    body: { digest, content_base64 },
    idempotencyKey: newUuid(),
  })
  const fileId = String(done.data.file_id || '')
  if (!fileId) throw new ApiClientError(200, 'UPLOAD_COMPLETE_INVALID', '上传完成响应缺少 file_id')
  return { fileId, uploadId, digest }
}

export async function downloadFinanceFile(fileId: string): Promise<{ blob: Blob; filename: string }> {
  if (!isUuid(fileId)) throw new ApiClientError(422, 'INVALID_FIELD', '文件 ID 不是合法 UUID')
  const res = await fetch(`/api/v1/staff/files/${encodeURIComponent(fileId)}/content`, {
    method: 'GET',
    credentials: 'same-origin',
    cache: 'no-store',
    headers: { Accept: '*/*' },
  })
  if (!res.ok) {
    let code = `HTTP_${res.status}`
    let message = `受控下载失败（HTTP ${res.status}）`
    try {
      const j = (await res.json()) as Record<string, unknown>
      if (typeof j.code === 'string') code = j.code
      if (typeof j.message === 'string') message = j.message
    } catch {
      // 非 JSON 响应体
    }
    throw new ApiClientError(res.status, code, message)
  }
  const cd = res.headers.get('content-disposition') || ''
  const m = /filename\*?=(?:UTF-8'')?"?([^";]+)"?/i.exec(cd)
  const filename = m ? decodeURIComponent(m[1]) : `download-${fileId}`
  return { blob: await res.blob(), filename }
}

export function saveBlobDownload(blob: Blob, filename: string): void {
  if (typeof document === 'undefined' || typeof URL === 'undefined' || !URL.createObjectURL) return
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = filename
  a.rel = 'noopener'
  document.body.appendChild(a)
  a.click()
  document.body.removeChild(a)
  URL.revokeObjectURL(url)
}

export function positiveMoneyOrDefault(value: unknown, fallback: string): string {
  const s = strOrEmpty(value)
  return isPositiveMoney(s) ? s : fallback
}
