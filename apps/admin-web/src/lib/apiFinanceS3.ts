/**
 * B4-S3 对账与账单中心 API 客户端（API-06-014、035～039、060～063、085～088；TECH §20）。
 * URL、Body 字段、If-Match 目标 row_version 均以 apps/api/src/handlers/finance_s3.rs 与 crates/finance 实现为准。
 * 不封装 API-06-019、导出、附件下载或线下回签入口。
 */
import { apiRequest } from './http'
import { newUuid } from './ids'
import { findManyFinRecords, getFinRecord, listFinPage, type FinFilterInput, type FinListOptions, type FinRow } from './apiFinance'
import { listS2Lookup, type S2WriteResult } from './apiFinanceS2'
import {
  FIN_S3_RESOURCE_SPECS,
  type CreateStatementBody,
  type FinS3ResourceKey,
  type S3ActionBody,
} from './financeS3Rules'

export type { FinRow }

async function postS3<T = Record<string, unknown>>(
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

/** API-06-014 生成对账单 / 替代草稿（创建接口，服务端不校验目标 If-Match，仍强制 Idempotency-Key）。 */
export function createStatement(body: CreateStatementBody, idempotencyKey?: string) {
  return postS3<{ statement_id: string; revision: number; closing: string }>(
    '/api/v1/staff/statements',
    body,
    idempotencyKey,
  )
}

const STATEMENT_ACTION_WHITELIST = new Set(['sm0621-1-a01', 'sm0621-1-a03', 'sm0621-1-a05', 'sm0621-1-a06', 'sm0621-1-a07'])
const DISPUTE_ACTION_WHITELIST = new Set(['sm0623-1-a01', 'sm0623-1-a02'])

/** API-06-035/036/037 对账单人工流转：If-Match = fin_statement.row_version。 */
export function actionStatement(
  statementId: string,
  actionCode: string,
  body: S3ActionBody,
  rowVersion: number,
  idempotencyKey?: string,
) {
  const act = actionCode.trim().toLowerCase()
  if (!STATEMENT_ACTION_WHITELIST.has(act)) {
    throw new Error(`未开放的对账单人工动作尾码：${actionCode}（037 白名单仅 a05/a06/a07）`)
  }
  return postS3<{ id: string; status: string; row_version: number; action_code: string; history_id: string }>(
    `/api/v1/staff/actions/fin-statement/${encodeURIComponent(statementId)}/${encodeURIComponent(act)}`,
    body,
    idempotencyKey,
    rowVersion,
  )
}

/** API-06-038/039 异议人工流转：If-Match = fin_dispute.row_version（非父账单版本）。 */
export function actionDispute(
  disputeId: string,
  actionCode: string,
  body: S3ActionBody,
  rowVersion: number,
  idempotencyKey?: string,
) {
  const act = actionCode.trim().toLowerCase()
  if (!DISPUTE_ACTION_WHITELIST.has(act)) {
    throw new Error(`未开放的异议人工动作尾码：${actionCode}`)
  }
  return postS3<{ id: string; status: string; row_version: number; action_code: string; history_id: string }>(
    `/api/v1/staff/actions/fin-dispute/${encodeURIComponent(disputeId)}/${encodeURIComponent(act)}`,
    body,
    idempotencyKey,
    rowVersion,
  )
}

export function listS3Page(resource: FinS3ResourceKey, options: FinListOptions = {}) {
  const spec = FIN_S3_RESOURCE_SPECS[resource]
  if (!spec) throw new Error(`未登记的 S3 财务资源：${String(resource)}`)
  return listFinPage(resource, options)
}

export function getS3Record(resource: FinS3ResourceKey, id: string) {
  return getFinRecord(resource, id)
}

export function findS3Records(
  resource: FinS3ResourceKey,
  filters: FinFilterInput = {},
  options: { maxItems?: number; pageSize?: number; hydrateDetails?: boolean } = {},
) {
  return findManyFinRecords(resource, filters, options)
}

export function listS3Lookup(kebab: string, query: Record<string, string | number> = {}) {
  return listS2Lookup(kebab, query)
}
