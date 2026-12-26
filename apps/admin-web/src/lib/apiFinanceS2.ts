/**
 * B4-S2 退款与开票 API 客户端（API-06-010/011/012/013/020/031/032/033/034，TECH §19）。
 * URL、Body、If-Match 版本对象均以 apps/api/src/handlers/finance_s2.rs 与 crates/finance 实现为准。
 */
import { apiRequest } from './http'
import { newUuid } from './ids'
import { findManyFinRecords, getFinRecord, listFinPage, type AnyFinResourceKey, type FinFilterInput, type FinListOptions, type FinRow } from './apiFinance'
import type { RefundApplyBody } from './financeS2Rules'

export interface S2WriteResult<T = Record<string, unknown>> {
  data: T
  requestId?: string
  etagVersion?: number
}

async function postS2<T = Record<string, unknown>>(
  path: string,
  body: unknown,
  idempotencyKey?: string,
  rowVersion?: number,
): Promise<S2WriteResult<T>> {
  const res = await apiRequest<T>('POST', path, {
    body,
    idempotencyKey: idempotencyKey?.trim() || newUuid(),
    ...(rowVersion !== undefined ? { version: rowVersion } : {}),
  })
  return { data: res.data, requestId: res.requestId, etagVersion: res.etagVersion }
}

// ---- 退款 ----

export function createRefund(body: RefundApplyBody, idempotencyKey?: string) {
  return postS2<{ refund_id: string; frozen?: string }>('/api/v1/staff/refunds', body, idempotencyKey)
}

export interface RefundPaymentBody {
  attempt: number
  account_id: string
  result: string
  reference?: string
  amount: string
  paid_at?: string
  proof_id?: string
  period_id?: string
}

export function buildRefundPaymentBody(input: {
  attempt: number
  account_id: string
  result: string
  amount: string
  reference?: string
  paid_at?: string
  proof_id?: string
  period_id?: string
}): RefundPaymentBody {
  const body: RefundPaymentBody = {
    attempt: input.attempt,
    account_id: input.account_id.trim(),
    result: input.result,
    amount: input.amount.trim(),
  }
  if (input.reference?.trim()) body.reference = input.reference.trim()
  if (input.paid_at?.trim()) body.paid_at = input.paid_at.trim()
  if (input.proof_id?.trim()) body.proof_id = input.proof_id.trim()
  if (input.period_id?.trim()) body.period_id = input.period_id.trim()
  return body
}

/** If-Match 为退款主表 fin_refund.row_version。 */
export function registerRefundPayment(refundId: string, body: RefundPaymentBody, refundRowVersion: number, idempotencyKey?: string) {
  return postS2<{ payment_id: string; status: string }>(
    `/api/v1/staff/refunds/${encodeURIComponent(refundId)}/payments`,
    body,
    idempotencyKey,
    refundRowVersion,
  )
}

export interface SmActionBody {
  reason: string
  approval_id?: string
  evidence_ids?: string[]
}

export function actionRefund(refundId: string, action: string, body: SmActionBody, rowVersion: number, idempotencyKey?: string) {
  return postS2<{ id: string; status: string; row_version: number; action_code: string; history_id: string }>(
    `/api/v1/staff/actions/fin-refund/${encodeURIComponent(refundId)}/${encodeURIComponent(action)}`,
    body,
    idempotencyKey,
    rowVersion,
  )
}

// ---- 开票申请与票据 ----

export function actionBillRequest(
  requestId: string,
  action: string,
  body: SmActionBody,
  rowVersion: number,
  idempotencyKey?: string,
) {
  return postS2<{ id: string; status: string; row_version: number; action_code: string; history_id: string }>(
    `/api/v1/staff/actions/fin-bill-request/${encodeURIComponent(requestId)}/${encodeURIComponent(action)}`,
    body,
    idempotencyKey,
    rowVersion,
  )
}

export interface InvoiceLineBody {
  item_id: string
  description: string
  tax_rate: string
  net: string
  tax: string
  gross: string
}

export interface InvoiceRegisterBody {
  invoice_no: string
  original_id?: string | null
  issued_on: string
  net: string
  tax: string
  gross: string
  file_id: string
  lines: InvoiceLineBody[]
}

/** API-06-013 登记正票/红票：If-Match 为开票申请 fin_bill_request.row_version；红票 body 携带 original_id。 */
export function registerInvoice(
  requestId: string,
  body: InvoiceRegisterBody,
  requestRowVersion: number,
  idempotencyKey?: string,
) {
  return postS2<{ invoice_id: string; kind?: string }>(
    `/api/v1/staff/invoice-requests/${encodeURIComponent(requestId)}/invoices`,
    body,
    idempotencyKey,
    requestRowVersion,
  )
}

export function voidInvoice(invoiceId: string, body: Omit<SmActionBody, 'approval_id'>, rowVersion: number, idempotencyKey?: string) {
  return postS2<{ id: string; status: string; row_version: number }>(
    `/api/v1/staff/actions/fin-invoice/${encodeURIComponent(invoiceId)}/sm0619-1-a08`,
    { reason: body.reason, ...(body.evidence_ids?.length ? { evidence_ids: body.evidence_ids } : {}) },
    idempotencyKey,
    rowVersion,
  )
}

// ---- 列表、明细、审计与基础资料 ----

export function listS2Page(resource: AnyFinResourceKey, options: FinListOptions = {}) {
  return listFinPage(resource, options)
}

export function getS2Record(resource: AnyFinResourceKey, id: string) {
  return getFinRecord(resource, id)
}

export function findS2Records(
  resource: AnyFinResourceKey,
  filters: FinFilterInput = {},
  options: { maxItems?: number; pageSize?: number; hydrateDetails?: boolean } = {},
) {
  return findManyFinRecords(resource, filters, options)
}

export interface S2AuditItem {
  id?: string
  trace_key?: string
  account_id?: string
  actor_ref?: string
  action?: string
  object_type?: string
  object_id?: string
  result?: string
  changes?: unknown
  reason?: string
  origin?: string
  happened_at?: string
  created_at?: string
  [key: string]: unknown
}

/** sys-audit 留痕查询（org_admin/auditor 默认开放；财务角色无权限时返回 403 由调用方展示说明而不伪装空列表）。 */
export async function listS2AuditTrail(
  objectType: string,
  objectId: string,
  limit = 50,
): Promise<{ items: S2AuditItem[]; requestId?: string }> {
  const res = await apiRequest<{ items?: S2AuditItem[] }>('GET', '/api/v1/staff/records/sys-audit', {
    query: { object_type: objectType, object_id: objectId, limit },
  })
  return { items: Array.isArray(res.data?.items) ? res.data.items : [], requestId: res.requestId }
}

/** 基础资料轻量查询（失败由调用方降级为手工 UUID 录入，不阻断主流程）。 */
export async function listS2Lookup(
  kebab: string,
  query: Record<string, string | number> = {},
): Promise<FinRow[]> {
  const res = await apiRequest<{ items?: FinRow[] }>('GET', `/api/v1/staff/records/${encodeURIComponent(kebab)}`, {
    query: { limit: 100, ...query },
  })
  return Array.isArray(res.data?.items) ? res.data.items : []
}

export function parseEvidenceIds(raw: string): { ids?: string[]; error?: string } {
  const parts = raw
    .split(/[\s,，、]+/)
    .map((s) => s.trim())
    .filter(Boolean)
  const uuidRe = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i
  if (parts.some((p) => !uuidRe.test(p))) {
    return { error: '凭据 ID（evidence_ids）须为逗号或空格分隔的 UUID' }
  }
  return parts.length ? { ids: parts } : { ids: undefined }
}
