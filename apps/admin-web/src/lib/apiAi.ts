// 模块 12 AI Agent API 客户端封装（API-12-001～093）
// 统一沿用 http.ts：If-Match 版本头、Idempotency-Key 幂等键（同载荷重试复用同键，成功后重置）、CSRF 恢复与标准错误信封解析。
import { apiRequest, ApiClientError } from './http'
import { IdempotencyKeyStore } from './idempotency'
import { AI_RECORD_DEFS } from './aiCatalog'
import { AiLocalValidationError, buildRecordQuery, isUuid, requireVersion } from './aiRules'
import { normalizeStreamAfterParam, parseSseFrames, type SseFrame } from './aiStream'

export type AiRow = Record<string, unknown>

export interface AiListResult<T = AiRow> {
  items: T[]
  hasMore: boolean
  nextCursor: string | null
  total?: number | null
  etagVersion?: number
  requestId?: string
}

export interface AiDetailResult<T = AiRow> {
  row: T
  etagVersion?: number
  requestId?: string
}

export interface AiWriteResult<T = AiRow> {
  data: T
  etagVersion?: number
  requestId?: string
}

export const aiIdempotency = new IdempotencyKeyStore()

async function writeJson<T = AiRow>(opts: {
  method: 'POST' | 'PATCH'
  path: string
  body?: unknown
  version?: number | string | null
  scope: string
  idemPayload?: unknown
}): Promise<AiWriteResult<T>> {
  const idemPayload = opts.idemPayload !== undefined ? opts.idemPayload : (opts.body !== undefined ? opts.body : { path: opts.path })
  const key = aiIdempotency.keyFor(opts.scope, idemPayload)
  const res = await apiRequest<T>(opts.method, opts.path, {
    body: opts.body,
    version: opts.version === null || opts.version === undefined ? undefined : opts.version,
    idempotencyScope: opts.scope,
    idempotencyKey: key,
  })
  aiIdempotency.reset(opts.scope)
  return { data: res.data, etagVersion: res.etagVersion, requestId: res.requestId }
}

function encodeId(id: string, label = '对象'): string {
  const v = String(id ?? '').trim()
  if (!isUuid(v)) throw new AiLocalValidationError(`${label}标识须为有效 UUID（收到：${v || '空'}）`)
  return encodeURIComponent(v)
}

export function actionBody(reason: string, extra?: { evidenceIds?: string[]; approvalId?: string }): AiRow {
  const body: AiRow = { reason }
  if (extra?.evidenceIds?.length) body.evidence_ids = extra.evidenceIds
  if (extra?.approvalId) body.approval_id = extra.approvalId
  return body
}

// ---------------------------------------------------------------------------
// 18 组记录列表/详情（API-12-050～085，逐资源安全过滤参数白名单）
// ---------------------------------------------------------------------------

export async function listAiRecords<T = AiRow>(resource: string, query: Record<string, unknown> = {}): Promise<AiListResult<T>> {
  const def = AI_RECORD_DEFS[resource]
  if (!def) throw new AiLocalValidationError(`未登记的 AI 记录资源：${resource}`)
  const res = await apiRequest<{ items?: T[] }>('GET', `/api/v1/staff/records/${def.resource}`, {
    query: buildRecordQuery(resource, query),
  })
  const rawItems = res.data && Array.isArray(res.data.items) ? res.data.items : Array.isArray(res.data) ? (res.data as unknown as T[]) : []
  return {
    items: rawItems,
    hasMore: Boolean(res.page?.has_more),
    nextCursor: res.page?.next_cursor ?? null,
    total: res.page?.total ?? undefined,
    etagVersion: res.etagVersion,
    requestId: res.requestId,
  }
}

export async function getAiRecord<T = AiRow>(resource: string, id: string): Promise<AiDetailResult<T>> {
  const def = AI_RECORD_DEFS[resource]
  if (!def) throw new AiLocalValidationError(`未登记的 AI 记录资源：${resource}`)
  const rid = encodeId(id, def.label)
  const res = await apiRequest<T>('GET', `/api/v1/staff/records/${def.resource}/${rid}`)
  return { row: res.data, etagVersion: res.etagVersion, requestId: res.requestId }
}

// 50 系列列表（18 个）
export const listAiAgents = (q: Record<string, unknown> = {}) => listAiRecords('ai-agent', q) // API-12-050
export const listAiModels = (q: Record<string, unknown> = {}) => listAiRecords('ai-model', q) // API-12-051
export const listAiVersions = (q: Record<string, unknown> = {}) => listAiRecords('ai-version', q) // API-12-052
export const listAiChannels = (q: Record<string, unknown> = {}) => listAiRecords('ai-channel', q) // API-12-053
export const listAiKnowledge = (q: Record<string, unknown> = {}) => listAiRecords('ai-knowledge', q) // API-12-054
export const listAiEgress = (q: Record<string, unknown> = {}) => listAiRecords('ai-egress', q) // API-12-055
export const listAiTools = (q: Record<string, unknown> = {}) => listAiRecords('ai-tool', q) // API-12-056
export const listAiToolScopes = (q: Record<string, unknown> = {}) => listAiRecords('ai-tool-scope', q) // API-12-057
export const listAiConversations = (q: Record<string, unknown> = {}) => listAiRecords('ai-conversation', q) // API-12-058
export const listAiMessages = (q: Record<string, unknown> = {}) => listAiRecords('ai-message', q) // API-12-059
export const listAiCalls = (q: Record<string, unknown> = {}) => listAiRecords('ai-call', q) // API-12-060
export const listAiCitations = (q: Record<string, unknown> = {}) => listAiRecords('ai-citation', q) // API-12-061
export const listAiOperations = (q: Record<string, unknown> = {}) => listAiRecords('ai-operation', q) // API-12-062
export const listAiOperationItems = (q: Record<string, unknown> = {}) => listAiRecords('ai-operation-item', q) // API-12-063
export const listAiQuotas = (q: Record<string, unknown> = {}) => listAiRecords('ai-quota', q) // API-12-064
export const listAiQuotaHolds = (q: Record<string, unknown> = {}) => listAiRecords('ai-quota-hold', q) // API-12-065
export const listAiHandoffs = (q: Record<string, unknown> = {}) => listAiRecords('ai-handoff', q) // API-12-066
export const listAiFeedback = (q: Record<string, unknown> = {}) => listAiRecords('ai-feedback', q) // API-12-067

// 按消息展开引用侧栏（API-12-061 message_id）：只传 message_id 白名单参数。
export function listCitationsByMessage(messageId: string, cursor?: string | null) {
  if (!isUuid(messageId)) throw new AiLocalValidationError('引用追踪需要有效的消息 message_id')
  return listAiCitations({ message_id: messageId.trim(), ...(cursor ? { cursor } : {}), limit: 100 })
}

// 68 系列详情（18 个）
export const getAiAgent = (id: string) => getAiRecord('ai-agent', id) // API-12-068
export const getAiModel = (id: string) => getAiRecord('ai-model', id) // API-12-069
export const getAiVersion = (id: string) => getAiRecord('ai-version', id) // API-12-070
export const getAiChannel = (id: string) => getAiRecord('ai-channel', id) // API-12-071
export const getAiKnowledge = (id: string) => getAiRecord('ai-knowledge', id) // API-12-072
export const getAiEgress = (id: string) => getAiRecord('ai-egress', id) // API-12-073
export const getAiTool = (id: string) => getAiRecord('ai-tool', id) // API-12-074
export const getAiToolScope = (id: string) => getAiRecord('ai-tool-scope', id) // API-12-075
export const getAiConversation = (id: string) => getAiRecord('ai-conversation', id) // API-12-076
export const getAiMessage = (id: string) => getAiRecord('ai-message', id) // API-12-077
export const getAiCall = (id: string) => getAiRecord('ai-call', id) // API-12-078
export const getAiCitation = (id: string) => getAiRecord('ai-citation', id) // API-12-079
export const getAiOperation = (id: string) => getAiRecord('ai-operation', id) // API-12-080
export const getAiOperationItem = (id: string) => getAiRecord('ai-operation-item', id) // API-12-081
export const getAiQuota = (id: string) => getAiRecord('ai-quota', id) // API-12-082
export const getAiQuotaHold = (id: string) => getAiRecord('ai-quota-hold', id) // API-12-083
export const getAiHandoff = (id: string) => getAiRecord('ai-handoff', id) // API-12-084
export const getAiFeedback = (id: string) => getAiRecord('ai-feedback', id) // API-12-085

// ---------------------------------------------------------------------------
// 001～010、033～049 员工后台配置与动作 API
// ---------------------------------------------------------------------------

export function createAiModel(body: AiRow) { // API-12-001
  return writeJson({ method: 'POST', path: '/api/v1/staff/ai/models', body, scope: 'api.12.001:create-model' })
}
export function createAiAgent(body: AiRow) { // API-12-002
  return writeJson({ method: 'POST', path: '/api/v1/staff/ai/agents', body, scope: 'api.12.002:create-agent' })
}
export function createAiVersion(agentId: string, body: AiRow, agentRowVersion: number | string) { // API-12-003（If-Match 为智能体 row_version）
  const aid = encodeId(agentId, '智能体')
  return writeJson({ method: 'POST', path: `/api/v1/staff/ai/agents/${aid}/versions`, body, version: requireVersion(agentRowVersion), scope: `api.12.003:create-version:${aid}` })
}
export function createAiEgress(versionId: string, body: AiRow) { // API-12-004
  const vid = encodeId(versionId, '版本')
  return writeJson({ method: 'POST', path: `/api/v1/staff/ai/versions/${vid}/egress`, body, scope: `api.12.004:create-egress:${vid}` })
}
export function createAiChannel(versionId: string, body: AiRow) { // API-12-005
  const vid = encodeId(versionId, '版本')
  return writeJson({ method: 'POST', path: `/api/v1/staff/ai/versions/${vid}/channels`, body, scope: `api.12.005:create-channel:${vid}` })
}
export function createAiQuota(body: AiRow) { // API-12-006
  return writeJson({ method: 'POST', path: `/api/v1/staff/ai/quotas`, body, scope: 'api.12.006:create-quota' })
}
export function previewAiOperation(body: { call_id: string; tool_id: string; input: AiRow }) { // API-12-007
  return writeJson({ method: 'POST', path: '/api/v1/staff/ai/operation-previews', body: { call_id: body.call_id, tool_id: body.tool_id, input: body.input }, scope: 'api.12.007:preview-operation' })
}
export function confirmAiOperation(operationId: string, confirmed: boolean, rowVersion: number | string) { // API-12-008
  const oid = encodeId(operationId, '操作单')
  return writeJson({ method: 'POST', path: `/api/v1/staff/ai/operations/${oid}/confirm`, body: { confirmed: confirmed === true }, version: requireVersion(rowVersion), scope: `api.12.008:confirm:${oid}` })
}
export function retryAiOperation(operationId: string, itemIds?: string[] | null, rowVersion?: number | string) { // API-12-009（RetryPreviewReq.item_ids 必填非空，仅 failed 明细；成功返回新 operation_id 与新 preview）
  const oid = encodeId(operationId, '操作单')
  if (rowVersion === undefined || rowVersion === null || rowVersion === '') {
    throw new AiLocalValidationError('重新预览需携带当前操作单 row_version（If-Match）')
  }
  const ids = Array.isArray(itemIds) ? Array.from(new Set(itemIds.map((s) => String(s).trim()).filter(Boolean))) : []
  if (!ids.length) throw new AiLocalValidationError('API-12-009 重试必须明确指定非空的失败明细 ID 列表（item_ids），不可留空或自动省略', 'item_ids')
  const body: AiRow = { item_ids: ids }
  return writeJson({ method: 'POST', path: `/api/v1/staff/ai/operations/${oid}/retry-preview`, body, version: requireVersion(rowVersion), scope: `api.12.009:retry:${oid}`, idemPayload: { item_ids: ids } })
}
export function acceptAiHandoff(handoffId: string, handoffRowVersion: number | string) { // API-12-010（If-Match 为接管行 row_version）
  const hid = encodeId(handoffId, '接管记录')
  return writeJson({ method: 'POST', path: `/api/v1/staff/ai/handoffs/${hid}/accept`, body: {}, version: requireVersion(handoffRowVersion), scope: `api.12.010:accept:${hid}` })
}
export function createAiTool(body: AiRow) { // API-12-033
  return writeJson({ method: 'POST', path: '/api/v1/staff/definitions/ai-tool', body, scope: 'api.12.033:create-tool' })
}
export function renameAiAgent(agentId: string, name: string, rowVersion: number | string) { // API-12-034（AgentPatch 仅含 name）
  const aid = encodeId(agentId, '智能体')
  return writeJson({ method: 'PATCH', path: `/api/v1/staff/records/ai-agent/${aid}`, body: { name }, version: requireVersion(rowVersion), scope: `api.12.034:rename:${aid}` })
}

export function postStaffAction(opts: {
  resource: string
  id: string
  actionCode: string
  permSuffix: string
  reason: string
  version: number | string
  evidenceIds?: string[]
  approvalId?: string
}) {
  const rid = encodeId(opts.id, '操作对象')
  const act = encodeURIComponent(opts.actionCode)
  return writeJson({
    method: 'POST',
    path: `/api/v1/staff/actions/${opts.resource}/${rid}/${act}`,
    body: actionBody(opts.reason, { evidenceIds: opts.evidenceIds, approvalId: opts.approvalId }),
    version: requireVersion(opts.version),
    scope: `api.12.${opts.permSuffix}:${opts.resource}:${rid}:${opts.actionCode}`,
  })
}

export const openAiAgent = (id: string, reason: string, v: number | string) => postStaffAction({ resource: 'ai-agent', id, actionCode: 'sm1201-1-a01', permSuffix: '035', reason, version: v }) // API-12-035
export const closeAiAgent = (id: string, reason: string, v: number | string) => postStaffAction({ resource: 'ai-agent', id, actionCode: 'sm1201-1-a02', permSuffix: '036', reason, version: v }) // API-12-036
export const enableAiModel = (id: string, reason: string, v: number | string) => postStaffAction({ resource: 'ai-model', id, actionCode: 'sm1202-1-a01', permSuffix: '037', reason, version: v }) // API-12-037
export const disableAiModel = (id: string, reason: string, v: number | string) => postStaffAction({ resource: 'ai-model', id, actionCode: 'sm1202-1-a02', permSuffix: '038', reason, version: v }) // API-12-038
export const trialAiVersion = (id: string, reason: string, v: number | string) => postStaffAction({ resource: 'ai-version', id, actionCode: 'sm1203-1-a01', permSuffix: '039', reason, version: v }) // API-12-039
export const reviewAiVersion = (id: string, reason: string, v: number | string) => postStaffAction({ resource: 'ai-version', id, actionCode: 'sm1203-1-a02', permSuffix: '040', reason, version: v }) // API-12-040
export const withdrawAiVersion = (id: string, reason: string, v: number | string) => postStaffAction({ resource: 'ai-version', id, actionCode: 'sm1203-1-a03', permSuffix: '041', reason, version: v }) // API-12-041
export const publishAiVersion = (id: string, reason: string, v: number | string) => postStaffAction({ resource: 'ai-version', id, actionCode: 'sm1203-1-a04', permSuffix: '042', reason, version: v }) // API-12-042
export const disableAiVersion = (id: string, reason: string, v: number | string) => postStaffAction({ resource: 'ai-version', id, actionCode: 'sm1203-1-a05', permSuffix: '043', reason, version: v }) // API-12-043
export const openAiChannel = (id: string, reason: string, v: number | string) => postStaffAction({ resource: 'ai-channel', id, actionCode: 'sm1204-1-a01', permSuffix: '044', reason, version: v }) // API-12-044
export const enableAiTool = (id: string, reason: string, v: number | string) => postStaffAction({ resource: 'ai-tool', id, actionCode: 'sm1207-1-a01', permSuffix: '045', reason, version: v }) // API-12-045
export const disableAiTool = (id: string, reason: string, v: number | string) => postStaffAction({ resource: 'ai-tool', id, actionCode: 'sm1207-1-a02', permSuffix: '046', reason, version: v }) // API-12-046
export const claimConversationVia047 = (id: string, reason: string, v: number | string) => postStaffAction({ resource: 'ai-conversation', id, actionCode: 'sm1209-1-a01', permSuffix: '047', reason, version: v }) // API-12-047
export const returnConversationToBot = (id: string, reason: string, v: number | string) => postStaffAction({ resource: 'ai-conversation', id, actionCode: 'sm1209-1-a02', permSuffix: '048', reason, version: v }) // API-12-048
export const closeFeedback049 = (id: string, reason: string, v: number | string) => postStaffAction({ resource: 'ai-feedback', id, actionCode: 'sm1219-1-a01', permSuffix: '049', reason, version: v }) // API-12-049
export const revokeAiEgress = (id: string, reason: string, v: number | string, currentValidity?: string) => {
  // sm1206-1-a03: planned->revoked；sm1206-1-a04: active->revoked（后端 handle_action 两条均映射 api.12.089）
  const actionCode = currentValidity === 'active' ? 'sm1206-1-a04' : 'sm1206-1-a03'
  return postStaffAction({ resource: 'ai-egress', id, actionCode, permSuffix: '089', reason, version: v })
}
export const closeAiChannel = (id: string, reason: string, v: number | string) => postStaffAction({ resource: 'ai-channel', id, actionCode: 'sm1204-1-a02', permSuffix: '090', reason, version: v }) // API-12-090

// ---------------------------------------------------------------------------
// 086～093 补充正式 API（D-026 已批准）与员工会话接口
// ---------------------------------------------------------------------------

export function staffReply(conversationId: string, handoffId: string, body: string, conversationRowVersion: number | string) { // API-12-086（StaffReplyReq: handoff_id + body；If-Match 为会话 row_version）
  const cid = encodeId(conversationId, '会话')
  const hid = encodeId(handoffId, '接管记录')
  return writeJson({
    method: 'POST',
    path: `/api/v1/staff/ai/conversations/${cid}/staff-replies`,
    body: { handoff_id: hid, body },
    version: requireVersion(conversationRowVersion),
    scope: `api.12.086:staff-reply:${cid}`,
  })
}

export function createContextConversation(body: { channel_id: string; resource: string; object_id: string; source_version: number; field_keys: string[] }) { // API-12-087
  return writeJson({ method: 'POST', path: '/api/v1/staff/ai/context-conversations', body, scope: 'api.12.087:context-conversation' })
}

export async function listConnections(query: { active?: boolean | string } = {}): Promise<AiListResult> { // API-12-088
  const res = await apiRequest<AiRow>('GET', '/api/v1/staff/ai/connections', {
    query: { ...(query.active !== undefined && query.active !== '' ? { active: String(query.active) } : {}), limit: 100 },
  })
  const items = Array.isArray(res.data?.items) ? (res.data!.items as AiRow[]) : []
  return { items, hasMore: Boolean(res.page?.has_more), nextCursor: res.page?.next_cursor ?? null, etagVersion: res.etagVersion, requestId: res.requestId }
}

export async function getHandoffQueue(progress: 'waiting' | 'mine' | 'closed' = 'waiting', cursor?: string | null): Promise<AiListResult> { // API-12-091
  const res = await apiRequest<AiRow>('GET', '/api/v1/staff/ai/handoff-queue', {
    query: { progress, limit: 50, ...(cursor ? { cursor } : {}) },
  })
  const items = Array.isArray(res.data?.items) ? (res.data!.items as AiRow[]) : []
  return { items, hasMore: Boolean(res.page?.has_more), nextCursor: res.page?.next_cursor ?? null, etagVersion: res.etagVersion, requestId: res.requestId }
}

export async function getQuotaWarnings(): Promise<AiRow> { // 注意：后端 quota_warnings 授权 api.12.088（见缺口说明）
  const res = await apiRequest<AiRow>('GET', '/api/v1/staff/ai/quota-warnings', { query: { limit: 50 } })
  return res.data
}

export async function getMyOperations(cursor?: string | null, limit = 20, state?: string): Promise<AiListResult> { // API-12-092
  const res = await apiRequest<AiRow>('GET', '/api/v1/staff/me/ai/operations', {
    query: { limit, ...(cursor ? { cursor } : {}), ...(state ? { state } : {}) },
  })
  const items = Array.isArray(res.data?.items) ? (res.data!.items as AiRow[]) : []
  return { items, hasMore: Boolean(res.page?.has_more), nextCursor: res.page?.next_cursor ?? null, etagVersion: res.etagVersion, requestId: res.requestId }
}

export async function getMyOperationDetail(id: string): Promise<AiDetailResult> { // API-12-093
  const rid = encodeId(id, '操作单')
  const res = await apiRequest<AiRow>('GET', `/api/v1/staff/me/ai/operations/${rid}`)
  return { row: res.data, etagVersion: res.etagVersion, requestId: res.requestId }
}

// 员工会话详情/消息（032/025/023/024）——用于复核与员工工作区，后端自带 seq/role/body 字段。
export async function getStaffConversationDetail(conversationId: string): Promise<AiDetailResult> { // API-12-032
  const cid = encodeId(conversationId, '会话')
  const res = await apiRequest<AiRow>('GET', `/api/v1/staff/ai/conversations/${cid}`)
  return { row: res.data, etagVersion: res.etagVersion, requestId: res.requestId }
}

export async function readStaffMessages(conversationId: string, after = 0, cursor?: string | null): Promise<AiListResult> { // API-12-025
  const cid = encodeId(conversationId, '会话')
  if (!Number.isSafeInteger(after) || after < 0) throw new AiLocalValidationError('after 必须为非负整数', 'after')
  const c = cursor !== undefined && cursor !== null ? String(cursor).trim() : ''
  if (c && !/^\d+$/.test(c)) {
    throw new AiLocalValidationError('cursor 分页游标必须为非负整数字符串', 'cursor')
  }
  const res = await apiRequest<AiRow>('GET', `/api/v1/staff/ai/conversations/${cid}/messages`, {
    query: { after: String(after), limit: 100, ...(c ? { cursor: c } : {}) },
  })
  const items = Array.isArray(res.data?.items) ? (res.data!.items as AiRow[]) : []
  const page = res.page || ((res.data?.page && typeof res.data.page === 'object' ? res.data.page : {}) as Record<string, unknown>)
  return {
    items,
    hasMore: Boolean(page.has_more),
    nextCursor: typeof page.next_cursor === 'string' ? page.next_cursor : null,
    etagVersion: res.etagVersion,
    requestId: res.requestId,
  }
}

export function createStaffConversation(body: { channel_id: string; subject?: string }) { // API-12-023
  return writeJson({ method: 'POST', path: '/api/v1/staff/ai/conversations', body, scope: 'api.12.023:create-staff-conversation' })
}

function cleanMessagePayload(body: { body: string; file_ids?: string[] }): { body: string; file_ids?: string[] } {
  if (!body) return {} as { body: string }
  const out: { body?: string; file_ids?: string[] } = {}
  if (body.body !== undefined) out.body = body.body
  if (Array.isArray(body.file_ids) && body.file_ids.length) out.file_ids = [...body.file_ids]
  return out as { body: string; file_ids?: string[] }
}

export async function sendStaffMessage(conversationId: string, body: { body: string; file_ids?: string[] }, rowVersion?: number | string) { // API-12-024
  const cid = encodeId(conversationId, '会话')
  let ver = rowVersion === undefined || rowVersion === null || rowVersion === '' ? undefined : requireVersion(rowVersion)
  if (ver === undefined) {
    const detail = await getStaffConversationDetail(cid)
    ver = detail.etagVersion ?? (detail.row.row_version !== undefined ? Number(detail.row.row_version) : undefined)
  }
  return writeJson({
    method: 'POST',
    path: `/api/v1/staff/ai/conversations/${cid}/messages`,
    body: cleanMessagePayload(body),
    version: requireVersion(ver),
    scope: `api.12.024:send-staff:${cid}`,
  })
}

export function feedbackStaff(body: { message_id: string; rating: string; detail?: string }) { // API-12-026
  return writeJson({ method: 'POST', path: '/api/v1/staff/ai/feedback', body, scope: `api.12.026:feedback:${body.message_id}` })
}

// ---------------------------------------------------------------------------
// SSE 流式读取（API-12-029 员工流；按 after 游标增量拉取，AbortSignal 可取消）
// ---------------------------------------------------------------------------

export interface SseStreamHandlers {
  onFrame: (frame: SseFrame) => void
  onOpen?: () => void
}

export async function streamSseUrl(
  url: string,
  signal: AbortSignal,
  handlers: SseStreamHandlers,
): Promise<void> {
  const res = await fetch(url, {
    method: 'GET',
    credentials: 'same-origin',
    cache: 'no-store',
    signal,
    headers: { Accept: 'text/event-stream', 'Cache-Control': 'no-cache' },
  })
  if (!res.ok) {
    let code = `HTTP_${res.status}`
    let message = `实时流请求失败（HTTP ${res.status}）`
    let requestId = res.headers.get('x-request-id') || undefined
    try {
      const body = await res.json() as Record<string, unknown>
      code = String(body.code || (body.error && typeof body.error === 'object' ? (body.error as Record<string, unknown>).code : code) || code)
      message = String(body.message || (body.error && typeof body.error === 'object' ? (body.error as Record<string, unknown>).message : message) || message)
      if (!requestId && typeof body.request_id === 'string') requestId = body.request_id
    } catch {
      // 非 JSON 错误体使用默认信息（不泄露路径细节）
    }
    throw new ApiClientError(res.status, code, message, requestId)
  }
  handlers.onOpen?.()
  if (!res.body) return
  const reader = res.body.getReader()
  const decoder = new TextDecoder('utf-8')
  let buffer = ''
  while (true) {
    const { done, value } = await reader.read()
    if (done) break
    buffer += decoder.decode(value, { stream: true })
    const { frames, rest } = parseSseFrames(buffer)
    buffer = rest
    for (const f of frames) handlers.onFrame(f)
  }
  buffer += decoder.decode()
  const tail = parseSseFrames(buffer, true)
  for (const f of tail.frames) handlers.onFrame(f)
}

function sseUrl(basePath: string, conversationId: string, after: string): string {
  const cid = encodeId(conversationId, '会话')
  const query = new URLSearchParams()
  const normalized = normalizeStreamAfterParam(after)
  if (normalized) query.set('after', normalized)
  return `${basePath}${cid}/stream${query.toString() ? `?${query.toString()}` : ''}`
}

export function streamStaffEvents(conversationId: string, after: string, signal: AbortSignal, handlers: SseStreamHandlers): Promise<void> { // API-12-029
  return streamSseUrl(sseUrl('/api/v1/staff/ai/conversations/', conversationId, after), signal, handlers)
}

// ---------------------------------------------------------------------------
// 官网公开会话（API-12-011 / 013～017 / 027 / 030）——Cookie 访客域、禁共享缓存
// ---------------------------------------------------------------------------

export async function createPublicConversation(body: { channel_id: string; subject?: string }, basePath = '/api/v1/public/ai/conversations') { // API-12-013
  const payload: AiRow = { channel_id: body.channel_id.trim() }
  if (body.subject && body.subject.trim()) payload.subject = body.subject.trim()
  const key = aiIdempotency.keyFor('api.12.013:create-public-conversation', payload)
  const res = await fetch(`${basePath}`, {
    method: 'POST',
    credentials: 'same-origin',
    cache: 'no-store',
    headers: { 'Content-Type': 'application/json', 'Idempotency-Key': key, Accept: 'application/json' },
    body: JSON.stringify(payload),
  })
  return parsePublicResponse(res, 'api.12.013:create-public-conversation', payload)
}

async function parsePublicResponse(
  res: Response,
  scope: string,
  idemPayload: unknown,
): Promise<{ data: AiRow; etagVersion?: number; requestId?: string }> {
  const etag = res.headers.get('etag') || ''
  const etagMatch = /^"?(\d+)"?$/.exec(etag)
  const requestId = res.headers.get('x-request-id') || undefined
  const text = await res.text()
  let json: Record<string, unknown> = {}
  try {
    json = text ? (JSON.parse(text) as Record<string, unknown>) : {}
  } catch {
    throw new ApiClientError(res.status, `HTTP_${res.status}`, res.ok ? '响应格式异常' : `请求失败（HTTP ${res.status}）`, requestId)
  }
  if (!res.ok || (typeof json.status === 'string' && json.status === 'failed')) {
    const errObj = json.error && typeof json.error === 'object' ? (json.error as Record<string, unknown>) : {}
    throw new ApiClientError(
      res.status,
      String(json.code || errObj.code || `HTTP_${res.status}`),
      String(json.message || errObj.message || '请求失败'),
      requestId || (typeof json.request_id === 'string' ? json.request_id : undefined),
    )
  }
  aiIdempotency.reset(scope)
  void idemPayload
  return {
    data: (json.data && typeof json.data === 'object' ? json.data : {}) as AiRow,
    etagVersion: etagMatch ? Number(etagMatch[1]) : undefined,
    requestId: requestId || (typeof json.request_id === 'string' ? json.request_id : undefined),
  }
}

async function publicWrite(opts: { path: string; method?: string; body: unknown; scope: string; version?: number | string | null }) {
  const headers: Record<string, string> = { 'Content-Type': 'application/json', Accept: 'application/json' }
  const idemPayload = opts.body ?? { path: opts.path }
  headers['Idempotency-Key'] = aiIdempotency.keyFor(opts.scope, idemPayload)
  if (opts.version !== undefined && opts.version !== null && opts.version !== '') {
    headers['If-Match'] = `"${requireVersion(opts.version)}"`
  }
  const csrf = await csrfTokenForPublic()
  if (csrf) headers['X-CSRF-Token'] = csrf
  const res = await fetch(opts.path, {
    method: opts.method || 'POST',
    credentials: 'same-origin',
    cache: 'no-store',
    headers,
    body: JSON.stringify(opts.body ?? {}),
  })
  return parsePublicResponse(res, opts.scope, idemPayload)
}

let publicCsrfCache = ''
export function resetPublicCsrfCache() {
  publicCsrfCache = ''
}
async function csrfTokenForPublic(): Promise<string> {
  if (publicCsrfCache) return publicCsrfCache
  try {
    const r = await fetch('/api/portal/csrf', { credentials: 'same-origin', cache: 'no-store' })
    if (r.ok) {
      const j = (await r.json()) as Record<string, unknown>
      const inner = j.data && typeof j.data === 'object' ? (j.data as Record<string, unknown>) : j
      const token = String(inner.csrf || inner.csrf_token || '')
      if (token) {
        publicCsrfCache = token
        return token
      }
    }
  } catch {
    // 访客无会话 CSRF 时后端按 Origin/Host 校验公开接口
  }
  return ''
}

export function getPublicConversationDetail(conversationId: string, basePrefix = '/api/v1/public/ai/conversations') { // API-12-030
  const cid = encodeId(conversationId, '会话')
  return apiRequestPublic(`GET`, `${basePrefix}/${cid}`)
}

async function apiRequestPublic(method: string, url: string, body?: unknown) {
  const headers: Record<string, string> = { Accept: 'application/json' }
  if (body !== undefined) headers['Content-Type'] = 'application/json'
  const res = await fetch(url, {
    method,
    credentials: 'same-origin',
    cache: 'no-store',
    headers,
    body: body !== undefined ? JSON.stringify(body) : undefined,
  })
  return parsePublicResponse(res, 'public:read', { url })
}

export function readPublicMessages(conversationId: string, afterSeq = 0, cursor?: string | null, basePrefix = '/api/v1/public/ai/conversations'): Promise<{ items: AiRow[]; hasMore: boolean; nextCursor: string | null }> { // API-12-015 / 020
  const cid = encodeId(conversationId, '会话')
  if (!Number.isSafeInteger(afterSeq) || afterSeq < 0) throw new AiLocalValidationError('after 必须为非负整数', 'after')
  const c = cursor !== undefined && cursor !== null ? String(cursor).trim() : ''
  if (c && !/^\d+$/.test(c)) {
    throw new AiLocalValidationError('cursor 分页游标必须为非负整数字符串', 'cursor')
  }
  const q = new URLSearchParams({ after: String(afterSeq), limit: '100' })
  if (c) q.set('cursor', c)
  return apiRequestPublic('GET', `${basePrefix}/${cid}/messages?${q.toString()}`).then((r) => {
    const items = Array.isArray(r.data.items) ? (r.data.items as AiRow[]) : []
    const p = (r.data.page && typeof r.data.page === 'object' ? r.data.page : {}) as Record<string, unknown>
    return { items, hasMore: Boolean(p.has_more), nextCursor: typeof p.next_cursor === 'string' ? p.next_cursor : null }
  })
}

export function sendPublicMessage(conversationId: string, body: { body: string; file_ids?: string[] }, rowVersion: number | string, basePrefix = '/api/v1/public/ai/conversations') { // API-12-014 / 019
  const cid = encodeId(conversationId, '会话')
  return publicWrite({ path: `${basePrefix}/${cid}/messages`, body: cleanMessagePayload(body), version: requireVersion(rowVersion), scope: `msg:${cid}` })
}

export function requestPublicHandoff(conversationId: string, reason: string, rowVersion?: number | string, basePrefix = '/api/v1/public/ai/conversations') { // API-12-017 / 022
  const cid = encodeId(conversationId, '会话')
  return publicWrite({ path: `${basePrefix}/${cid}/handoff`, body: { reason }, version: rowVersion, scope: `handoff:${cid}` })
}

export function createPublicInquiry(conversationId: string, body: { contact: string; consent: boolean }, rowVersion?: number | string) { // API-12-011
  const cid = encodeId(conversationId, '会话')
  return publicWrite({ path: `/api/v1/public/ai/conversations/${cid}/inquiry`, body, version: rowVersion, scope: `inquiry:${cid}` })
}

export function feedbackPublic(body: { message_id: string; rating: string; detail?: string }, basePath = '/api/v1/public/ai/feedback') { // API-12-016 / 021
  return publicWrite({ path: basePath, body, scope: `feedback:${body.message_id}` })
}

export function convertPortalToTicket(conversationId: string, body: { title: string; summary: string; confirmed: boolean }) { // API-12-012
  const cid = encodeId(conversationId, '会话')
  return publicWrite({ path: `/api/v1/portal/ai/conversations/${cid}/ticket`, body, scope: `ticket:${cid}` })
}

export function streamPublicEvents(conversationId: string, after: string, signal: AbortSignal, handlers: SseStreamHandlers, basePrefix = '/api/v1/public/ai/conversations'): Promise<void> { // API-12-027 / 028
  const cid = encodeId(conversationId, '会话')
  const q = new URLSearchParams()
  if (after) q.set('after', after)
  return streamSseUrl(`${basePrefix}/${cid}/stream${q.toString() ? `?${q.toString()}` : ''}`, signal, handlers)
}
