/**
 * 模块 05 API 客户端封装（只读/写入统一走 apiRequest：CSRF 内存令牌自动恢复、Idempotency-Key 按键与内容哈希、
 * If-Match 显式传对象 row_version——绝不回退默认 1 盲写）。
 * 动作路由白名单：A01/A02/A03/A10/A11（A11 路由由后端按状态映射实际 A11～A15）；A04～A09/A12～A15 直达一律前端拦截不发请求。
 */
import { apiRequest, ApiClientError } from '@/lib/http'
import type { Row } from '@/lib/b2Types'
import { SVC_RESOURCE_META } from './ticketCatalog'

const BASE = '/api/v1'

/** 动作路由允许的 5 个动作码（其余一律禁止直达路由）。 */
export const TICKET_ACTION_ROUTE_CODES = [
  'sm0505-1-a01',
  'sm0505-1-a02',
  'sm0505-1-a03',
  'sm0505-1-a10',
  'sm0505-1-a11',
] as const

export type TicketActionRouteCode = (typeof TICKET_ACTION_ROUTE_CODES)[number]

export const ASSIGNMENT_ACTION_CODES = ['sm0508-1-a01', 'sm0508-1-a02', 'sm0508-1-a03'] as const
export type AssignmentActionCode = (typeof ASSIGNMENT_ACTION_CODES)[number]

export const CHARGE_ACTION_CODES = ['sm0517-1-a01', 'sm0517-1-a04', 'sm0517-1-a05'] as const
export type ChargeActionCode = (typeof CHARGE_ACTION_CODES)[number]

export type GroupActionCode = 'sm0501-1-a01' | 'sm0501-1-a02'
export type CategoryActionCode = 'sm0503-1-a01' | 'sm0503-1-a02'
export type IncidentActionCode = 'sm0504-1-a01' | 'sm0504-1-a02' | 'sm0504-1-a03'

export interface TicketActionReq {
  reason: string
  approval_id?: string | null
  receiver_id?: string | null
  evidence_ids?: string[] | null
}

export interface SvcPage {
  items: Row[]
  hasMore: boolean
  nextCursor: string | null
}

function cleanQuery(query: Record<string, unknown> = {}): Record<string, string | number | boolean> {
  const out: Record<string, string | number | boolean> = {}
  for (const [k, v] of Object.entries(query)) {
    if (v === undefined || v === null || v === '') continue
    if (typeof v === 'string' || typeof v === 'number' || typeof v === 'boolean') out[k] = v
  }
  return out
}

function cleanBody(body: Row): Row {
  const out: Row = {}
  for (const [k, v] of Object.entries(body)) {
    if (v !== undefined) out[k] = v
  }
  return out
}

/** 取对象真实 row_version；缺失时本地抛 428（不发写请求，不伪造版本 1）。 */
export function ticketRowVersion(row: Row | null | undefined): number {
  const v = row?.row_version
  const n = typeof v === 'string' ? Number(v) : v
  if (typeof n === 'number' && Number.isInteger(n) && n > 0) return n
  throw new ApiClientError(428, 'VERSION_REQUIRED', '缺少对象 row_version，请刷新重取最新对象后再提交')
}

export function isAllowedTicketActionRoute(code: string): code is TicketActionRouteCode {
  return (TICKET_ACTION_ROUTE_CODES as readonly string[]).includes(code)
}

export async function listSvc(resource: string, filters: Record<string, unknown> = {}, cursor?: string | null, limit = 20): Promise<SvcPage> {
  const meta = SVC_RESOURCE_META[resource]
  const query = cleanQuery({ ...filters, limit, cursor: cursor || undefined })
  const res = await apiRequest<{ items?: Row[] }>('GET', `${BASE}/staff/records/${encodeURIComponent(resource)}`, { query })
  void meta
  return {
    items: Array.isArray(res.data?.items) ? res.data.items : [],
    hasMore: Boolean(res.page?.has_more),
    nextCursor: typeof res.page?.next_cursor === 'string' ? res.page.next_cursor : null,
  }
}

export async function getSvc(resource: string, id: string): Promise<Row> {
  const res = await apiRequest<Row>('GET', `${BASE}/staff/records/${encodeURIComponent(resource)}/${encodeURIComponent(id)}`)
  return res.data || {}
}

/** 批量取详情（并发受控，单条无权限/不可见不中断整批），返回按 id 索引的字典与失败 id 列表。 */
export async function getSvcDetails(
  resource: string,
  ids: string[],
  concurrency = 6,
): Promise<{ byId: Record<string, Row>; failedIds: string[] }> {
  const unique = Array.from(new Set(ids.filter(Boolean)))
  const byId: Record<string, Row> = {}
  const failedIds: string[] = []
  let idx = 0
  async function worker(): Promise<void> {
    while (idx < unique.length) {
      const id = unique[idx]
      idx += 1
      try {
        byId[id] = await getSvc(resource, id)
      } catch {
        failedIds.push(id)
      }
    }
  }
  const workers = Array.from({ length: Math.max(1, Math.min(concurrency, unique.length || 1)) }, () => worker())
  await Promise.all(workers)
  return { byId, failedIds }
}

export async function createStaffTicket(body: Row): Promise<Row> {
  const r = await apiRequest<Row>('POST', `${BASE}/staff/tickets`, {
    body: cleanBody(body),
    version: 1,
    idempotencyScope: 'ticket.staff_create',
  })
  return r.data
}

export async function verifyTicketScope(ticketId: string, body: Row, rowVersion: number): Promise<Row> {
  const r = await apiRequest<Row>('POST', `${BASE}/staff/tickets/${encodeURIComponent(ticketId)}/scopes`, {
    body: cleanBody(body),
    version: rowVersion,
    idempotencyScope: `ticket.scope:${ticketId}`,
  })
  return r.data
}

export async function assignTicket(ticketId: string, body: Row, rowVersion: number): Promise<Row> {
  const r = await apiRequest<Row>('POST', `${BASE}/staff/tickets/${encodeURIComponent(ticketId)}/assignments`, {
    body: cleanBody(body),
    version: rowVersion,
    idempotencyScope: `ticket.assign:${ticketId}`,
  })
  return r.data
}

export async function staffMessage(ticketId: string, body: Row, rowVersion: number): Promise<Row> {
  const r = await apiRequest<Row>('POST', `${BASE}/staff/tickets/${encodeURIComponent(ticketId)}/messages`, {
    body: cleanBody(body),
    version: rowVersion,
    idempotencyScope: `ticket.message:${ticketId}`,
  })
  return r.data
}

export async function changePriority(ticketId: string, body: Row, rowVersion: number): Promise<Row> {
  const r = await apiRequest<Row>('POST', `${BASE}/staff/tickets/${encodeURIComponent(ticketId)}/priority`, {
    body: cleanBody(body),
    version: rowVersion,
    idempotencyScope: `ticket.priority:${ticketId}`,
  })
  return r.data
}

export async function submitWorklog(ticketId: string, body: Row, rowVersion: number): Promise<Row> {
  const r = await apiRequest<Row>('POST', `${BASE}/staff/tickets/${encodeURIComponent(ticketId)}/worklogs`, {
    body: cleanBody(body),
    version: rowVersion,
    idempotencyScope: `ticket.worklog:${ticketId}`,
  })
  return r.data
}

export async function submitSolution(ticketId: string, body: Row, rowVersion: number): Promise<Row> {
  const r = await apiRequest<Row>('POST', `${BASE}/staff/tickets/${encodeURIComponent(ticketId)}/solutions`, {
    body: cleanBody(body),
    version: rowVersion,
    idempotencyScope: `ticket.solution:${ticketId}`,
  })
  return r.data
}

export async function createCharge(ticketId: string, body: Row, rowVersion: number): Promise<Row> {
  const r = await apiRequest<Row>('POST', `${BASE}/staff/tickets/${encodeURIComponent(ticketId)}/charges`, {
    body: cleanBody(body),
    version: rowVersion,
    idempotencyScope: `ticket.charge.create:${ticketId}`,
  })
  return r.data
}

export async function postTicketAction(
  ticketId: string,
  action: TicketActionRouteCode | string,
  body: TicketActionReq,
  rowVersion: number,
): Promise<Row> {
  if (!isAllowedTicketActionRoute(action)) {
    throw new Error(`动作路由仅允许 A01/A02/A03/A10/A11（收到 ${action}，A04～A09 等直接调用将被服务端 422 05_030_STATE 拒绝，前端已拦截）`)
  }
  const r = await apiRequest<Row>('POST', `${BASE}/staff/actions/svc-ticket/${encodeURIComponent(ticketId)}/${action}`, {
    body: cleanBody(body as unknown as Row),
    version: rowVersion,
    idempotencyScope: `ticket.transition:${ticketId}:${action}`,
  })
  return r.data
}

export async function postAssignmentAction(assignmentId: string, action: string, body: TicketActionReq, rowVersion: number): Promise<Row> {
  if (!(ASSIGNMENT_ACTION_CODES as readonly string[]).includes(action)) {
    throw new Error(`分派动作码不允许：${action}`)
  }
  const r = await apiRequest<Row>('POST', `${BASE}/staff/actions/svc-assignment/${encodeURIComponent(assignmentId)}/${action}`, {
    body: cleanBody(body as unknown as Row),
    version: rowVersion,
    idempotencyScope: `ticket.assign_action:${assignmentId}:${action}`,
  })
  return r.data
}

export async function postChargeAction(chargeId: string, action: string, body: TicketActionReq, rowVersion: number): Promise<Row> {
  if (!(CHARGE_ACTION_CODES as readonly string[]).includes(action)) {
    throw new Error(`收费动作码仅允许送审/核清/拒绝：${action}`)
  }
  const r = await apiRequest<Row>('POST', `${BASE}/staff/actions/svc-charge/${encodeURIComponent(chargeId)}/${action}`, {
    body: cleanBody(body as unknown as Row),
    version: rowVersion,
    idempotencyScope: `ticket.charge_action:${chargeId}:${action}`,
  })
  return r.data
}

export async function createSvcDef(resource: 'svc-group' | 'svc-category' | 'svc-shift' | 'svc-incident', body: Row): Promise<Row> {
  const r = await apiRequest<Row>('POST', `${BASE}/staff/definitions/${resource}`, {
    body: cleanBody(body),
    version: 1,
    idempotencyScope: `ticket.def_create:${resource}`,
  })
  return r.data
}

export async function patchSvcGroup(id: string, body: Row, rowVersion: number): Promise<Row> {
  const r = await apiRequest<Row>('PATCH', `${BASE}/staff/records/svc-group/${encodeURIComponent(id)}`, {
    body: cleanBody(body),
    version: rowVersion,
    idempotencyScope: `ticket.group_patch:${id}`,
  })
  return r.data
}

export async function postDefTransition(resource: 'svc-group' | 'svc-category' | 'svc-incident', id: string, action: string, body: TicketActionReq, rowVersion: number): Promise<Row> {
  const r = await apiRequest<Row>('POST', `${BASE}/staff/actions/${resource}/${encodeURIComponent(id)}/${encodeURIComponent(action)}`, {
    body: cleanBody(body as unknown as Row),
    version: rowVersion,
    idempotencyScope: `ticket.def_action:${resource}:${id}:${action}`,
  })
  return r.data
}

/** 回访幂等核验：显式携带同一 Idempotency-Key 重放时，服务端返回首响应快照且不重复写入。 */
export async function postRatingCallback(
  ratingId: string,
  body: { callback_at: string; callback_result: string },
  ratingRowVersion: number,
  explicitIdempotencyKey?: string,
): Promise<Row> {
  const r = await apiRequest<Row>('POST', `${BASE}/staff/ratings/${encodeURIComponent(ratingId)}/callback`, {
    body: cleanBody(body as unknown as Row),
    version: ratingRowVersion,
    idempotencyScope: `ticket.callback:${ratingId}`,
    idempotencyKey: explicitIdempotencyKey?.trim() || undefined,
  })
  return r.data
}

/** 通用只读关联字典：无权限时返回 forbidden=true 不抛错，页面转为手工 UUID 录入并如实说明。 */
export interface LookupResult {
  items: Row[]
  forbidden: boolean
}

export async function listLookupRecords(resource: string, allowedApiId: string, hasPerm: (id: string) => boolean): Promise<LookupResult> {
  if (!hasPerm(allowedApiId)) return { items: [], forbidden: true }
  try {
    const r = await apiRequest<{ items?: Row[] }>('GET', `${BASE}/staff/records/${encodeURIComponent(resource)}`)
    return { items: Array.isArray(r.data?.items) ? r.data.items : [], forbidden: false }
  } catch (e) {
    if (e instanceof ApiClientError && (e.status === 403 || e.status === 404)) return { items: [], forbidden: true }
    return { items: [], forbidden: false }
  }
}

export interface PortalPageResult<T = Row> {
  items: T[]
  hasMore: boolean
  nextCursor: string | null
}

/** 供非组件纯函数/脚本调用的通用筛选清理测试辅助。 */
export function buildSvcQuery(filters: Record<string, unknown>, cursor?: string | null, limit = 20): Record<string, unknown> {
  return cleanQuery({ ...filters, limit, cursor: cursor || undefined })
}
