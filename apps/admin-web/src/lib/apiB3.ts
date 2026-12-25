import { apiRequest, ApiClientError } from '@/lib/http'
import { asRow, asRows, type Row } from '@/lib/b2Types'

const BASE = '/api/v1'

export interface CtPageResult {
  items: Row[]
  hasMore: boolean
  nextCursor: string | null
}

export type CtQuery = Record<string, string | number | boolean | undefined>

/** 从对象取 row_version 组成 If-Match；缺失时按 428 语义提示刷新重取，不用默认 1 盲覆盖。 */
export function versionOf(row: Row | null | undefined): number {
  const v = row?.row_version
  if (typeof v === 'number' && Number.isInteger(v) && v > 0) return v
  throw new ApiClientError(428, 'VERSION_REQUIRED', '缺少对象 row_version，请刷新重取最新对象后再提交')
}

function cleanBody(body: Row): Row {
  const out: Row = {}
  for (const [k, v] of Object.entries(body)) {
    if (v !== undefined) out[k] = v
  }
  return out
}

/** 模块 03 通用记录列表（白名单筛选 + keyset 游标；额度由服务端逐对象裁剪）。 */
export async function listCt(resource: string, query: CtQuery = {}): Promise<CtPageResult> {
  const res = await apiRequest<{ items?: unknown[] }>('GET', `${BASE}/staff/records/${encodeURIComponent(resource)}`, {
    query,
  })
  return {
    items: asRows(res.data?.items),
    hasMore: Boolean(res.page?.has_more),
    nextCursor: typeof res.page?.next_cursor === 'string' ? res.page.next_cursor : null,
  }
}

export async function getCt(resource: string, id: string): Promise<Row> {
  const res = await apiRequest<Row>('GET', `${BASE}/staff/records/${encodeURIComponent(resource)}/${encodeURIComponent(id)}`)
  return asRow(res.data)
}

async function postWrite(path: string, body: Row, version: number | undefined, scope: string): Promise<Row> {
  const res = await apiRequest<Row>('POST', path, {
    body: cleanBody(body),
    version: version ?? 1,
    idempotencyScope: scope,
  })
  return asRow(res.data)
}

export const ctApi = {
  // ---------------- 列表（API-03-035 ~ 046） ----------------
  listTemplates: (q: CtQuery = {}) => listCt('ct-template', q),
  getTemplate: (id: string) => getCt('ct-template', id),
  listContracts: (q: CtQuery = {}) => listCt('ct-contract', q),
  getContract: (id: string) => getCt('ct-contract', id),
  listVersions: (q: CtQuery = {}) => listCt('ct-version', q),
  getVersion: (id: string) => getCt('ct-version', id),
  listLines: (q: CtQuery = {}) => listCt('ct-line', q),
  getLine: (id: string) => getCt('ct-line', id),
  listQuoteUses: (q: CtQuery = {}) => listCt('ct-quote-use', q),
  getQuoteUse: (id: string) => getCt('ct-quote-use', id),
  listSigns: (q: CtQuery = {}) => listCt('ct-party-sign', q),
  getSign: (id: string) => getCt('ct-party-sign', id),
  listEvents: (q: CtQuery = {}) => listCt('ct-event', q),
  getEvent: (id: string) => getCt('ct-event', id),
  listChanges: (q: CtQuery = {}) => listCt('ct-change', q),
  getChange: (id: string) => getCt('ct-change', id),
  listMembers: (q: CtQuery = {}) => listCt('ct-member', q),
  getMember: (id: string) => getCt('ct-member', id),
  listDisclosures: (q: CtQuery = {}) => listCt('ct-disclosure', q),
  getDisclosure: (id: string) => getCt('ct-disclosure', id),
  listJobs: (q: CtQuery = {}) => listCt('ct-delivery-job', q),
  getJob: (id: string) => getCt('ct-delivery-job', id),
  listBasis: (q: CtQuery = {}) => listCt('ct-effect-basis', q),
  getBasis: (id: string) => getCt('ct-effect-basis', id),

  // ---------------- 业务写接口（API-03-001 ~ 007、011、012） ----------------
  /** API-03-001 登记合同模板 */
  createTemplate: (body: Row) => postWrite(`${BASE}/staff/contract-templates`, body, 1, 'ct.template.create'),
  /** API-03-002 起草合同 */
  createContract: (body: Row) => postWrite(`${BASE}/staff/contracts`, body, 1, 'ct.contract.create'),
  /** API-03-003 编制合同版本（If-Match 取合同 row_version） */
  createVersion: (contractId: string, body: Row, contractVersion: number) =>
    postWrite(`${BASE}/staff/contracts/${encodeURIComponent(contractId)}/versions`, body, contractVersion, `ct.version.create:${contractId}`),
  /** API-03-004 登记签署凭证（If-Match 取版本 row_version） */
  registerSignature: (versionId: string, body: Row, versionVersion: number) =>
    postWrite(`${BASE}/staff/contract-versions/${encodeURIComponent(versionId)}/signatures`, body, versionVersion, `ct.sign.register:${versionId}`),
  /** API-03-005 核验生效依据（If-Match 取版本 row_version） */
  verifyEvidence: (versionId: string, body: Row, versionVersion: number) =>
    postWrite(`${BASE}/staff/contract-versions/${encodeURIComponent(versionId)}/evidence`, body, versionVersion, `ct.evidence.verify:${versionId}`),
  /** API-03-006 提交补充协议（If-Match 取版本 row_version） */
  createChange: (versionId: string, body: Row, versionVersion: number) =>
    postWrite(`${BASE}/staff/contract-versions/${encodeURIComponent(versionId)}/changes`, body, versionVersion, `ct.change.create:${versionId}`),
  /** API-03-007 开放合同资料（If-Match 取版本 row_version） */
  createDisclosure: (versionId: string, body: Row, versionVersion: number) =>
    postWrite(`${BASE}/staff/contract-versions/${encodeURIComponent(versionId)}/disclosures`, body, versionVersion, `ct.disclosure.create:${versionId}`),
  /** API-03-011 签署拒签与复核（If-Match 取签署记录 row_version） */
  checkSignature: (signId: string, body: Row, signVersion: number) =>
    postWrite(`${BASE}/staff/signatures/${encodeURIComponent(signId)}/checks`, body, signVersion, `ct.sign.check:${signId}`),
  /** API-03-012 修改合同主档基础资料（仅 title，If-Match 取合同 row_version） */
  patchContract: async (id: string, body: Row, contractVersion: number): Promise<Row> => {
    const res = await apiRequest<Row>('PATCH', `${BASE}/staff/records/ct-contract/${encodeURIComponent(id)}`, {
      body: cleanBody(body),
      version: contractVersion,
      idempotencyScope: `ct.contract.update:${id}`,
    })
    return asRow(res.data)
  },
  /** API-03-013 ~ 034 人工流转（路径动作尾码小写；If-Match 取对象 row_version） */
  transition: (resource: string, id: string, act: string, body: Row, objectVersion: number) =>
    postWrite(
      `${BASE}/staff/actions/${encodeURIComponent(resource)}/${encodeURIComponent(id)}/${encodeURIComponent(act)}`,
      body,
      objectVersion,
      `ct.action.${resource}.${id}.${act}`,
    ),
}
