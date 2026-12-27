// 模块 11 企业知识库 API 客户端（API-11-001~073 正式接口映射，不含 039/071 语义索引范围外接口）
// 契约依据：apps/api/src/handlers/knowledge.rs、crates/knowledge/src/service.rs 与 query.rs（逐行核对）
// - 005 派生修订 If-Match 校验条目 kb_entry.row_version（非源修订版本），成功后须重拉 057 获取新 entry.row_version；
// - 002/003 成功后空间 space.row_version 递增 1，须重拉 055；
// - 004/005 请求体绝不携带 file_ids（B5-BLK-02）；005 缺省继承来源修订附件；
// - 018 查询白名单不含 space_id；073 查询只准 cursor/limit，返回 page.total。

import { apiRequest } from './http'
import {
  KbLocalValidationError,
  buildKbListQuery,
  buildSpaceRenameBody,
  buildStaffSearchQuery,
  isUuid,
  requireRowVersion,
  validateActionInput,
  validateEntryCreate,
  validateFeedbackCreate,
  validateFolderCreate,
  validatePolicyCreate,
  validatePublishInput,
  validateResolveInput,
  validateRevokeReason,
  validateRevisionCreate,
  validateSpaceCreate,
  validateSubmitInput,
} from './knowledgeRules'
import { KB_ACTIONS, kbRecordDef, type KbActionKey } from './knowledgeCatalog'

export type KbRow = Record<string, unknown>

export interface KbPage<T = KbRow> {
  items: T[]
  hasMore: boolean
  nextCursor: string | null
  total?: number
  requestId?: string
}

export interface KbDetail<T = KbRow> {
  data: T
  etagVersion?: number
  requestId?: string
}

export interface KbAttachmentViewItem {
  attachment_id: string
  file_id: string
  title: string
  name?: string
  media_type?: string
  byte_size?: number
  binding_id: string | null
  downloadable: boolean
}

export interface KbStaffReadData {
  title: string
  body: string
  attachments: KbAttachmentViewItem[]
  usage_id: string
  entry_id?: string
  revision_id?: string
  revision?: number
  code?: string
  [key: string]: unknown
}

export interface KbEditorData {
  title: string
  body: string
  aliases: string[]
  scope: Record<string, unknown> & { generic?: boolean; rows?: Array<Record<string, unknown>> }
  file_ids: string[]
  attachments: Array<{ attachment_id: string; file_id: string; title: string; allowed: boolean; file_status: string; parse_state: string }>
  row_version: number
}

export interface KbFavoriteItem {
  entry_id: string
  title: string
  revision_id: string
  saved_at: string
}

interface ApiEnvelope<T> {
  data: T
  etagVersion?: number
  requestId?: string
  page?: { has_more?: boolean; next_cursor?: string | null; total?: number | null }
}

function requirePathId(id: string, label = 'ID'): string {
  if (!isUuid(id)) throw new KbLocalValidationError(`${label}须为合法 UUID`, 'id')
  return id.trim()
}

async function callList<T = KbRow>(path: string, query: Record<string, string>): Promise<KbPage<T>> {
  const res = (await apiRequest<unknown>('GET', path, { query })) as ApiEnvelope<unknown>
  const raw = res.data
  const items: T[] = Array.isArray(raw)
    ? (raw as T[])
    : raw && typeof raw === 'object' && Array.isArray((raw as Record<string, unknown>).items)
      ? ((raw as Record<string, unknown>).items as T[])
      : []
  return {
    items,
    hasMore: Boolean(res.page?.has_more),
    nextCursor: res.page?.next_cursor ?? null,
    ...(typeof res.page?.total === 'number' ? { total: res.page.total } : {}),
    requestId: res.requestId,
  }
}

async function callGet<T = KbRow>(path: string): Promise<KbDetail<T>> {
  const res = (await apiRequest<T>('GET', path)) as ApiEnvelope<T>
  return { data: res.data, etagVersion: res.etagVersion, requestId: res.requestId }
}

async function callSend<T = KbRow>(
  method: 'POST' | 'PUT' | 'PATCH',
  path: string,
  body: unknown,
  version: number | undefined,
  idempotencyScope: string,
  idempotencyKey?: string,
): Promise<KbDetail<T>> {
  const res = (await apiRequest<T>(method, path, {
    body,
    version,
    idempotencyScope,
    idempotencyKey,
  })) as ApiEnvelope<T>
  return { data: res.data, etagVersion: res.etagVersion, requestId: res.requestId }
}

// ---------- 空间 001/021、目录 002、策略 003 ----------

export async function createKbSpace(input: Parameters<typeof validateSpaceCreate>[0]): Promise<KbDetail<{ space_id: string }>> {
  return callSend('POST', '/api/v1/staff/knowledge/spaces', validateSpaceCreate(input), undefined, 'kb.space.create')
}

export async function renameKbSpace(id: string, name: string, spaceRowVersion: number, currentName?: string): Promise<KbDetail> {
  return callSend('PATCH', `/api/v1/staff/records/kb-space/${requirePathId(id, '空间 ID')}`, buildSpaceRenameBody(name, currentName), requireRowVersion(spaceRowVersion), `kb.space.rename:${id}`)
}

export async function createKbFolder(spaceId: string, input: Parameters<typeof validateFolderCreate>[0], spaceRowVersion: number): Promise<KbDetail<{ folder_id: string }>> {
  return callSend('POST', `/api/v1/staff/knowledge/spaces/${requirePathId(spaceId, '空间 ID')}/folders`, validateFolderCreate(input), requireRowVersion(spaceRowVersion), `kb.folder.create:${spaceId}`)
}

export async function createKbPolicy(spaceId: string, input: Parameters<typeof validatePolicyCreate>[0], spaceRowVersion: number, nowIso?: string): Promise<KbDetail<{ policy_id: string }>> {
  return callSend('POST', `/api/v1/staff/knowledge/spaces/${requirePathId(spaceId, '空间 ID')}/policies`, validatePolicyCreate(input, nowIso), requireRowVersion(spaceRowVersion), `kb.policy.create:${spaceId}`)
}

export async function listKbSpaces(filters: { owner_id?: string; review_template_id?: string; active?: string | boolean } = {}, page: { limit?: number; cursor?: string | null } = {}): Promise<KbPage> {
  return listKbRecords('kb-space', filters, page)
}

export async function getKbSpace(id: string): Promise<KbDetail> {
  const pathId = requirePathId(id, '空间 ID')
  try {
    return await getKbRecord('kb-space', pathId)
  } catch (err) {
    // b5/backend-s2 b574414 已知后端缺陷：/records/kb-space/{id} 特化路由错挂通用 get_record（需 Path 两参数）恒返回纯文本 500。
    // http.ts 对纯文本（非 JSON 业务信封）错误统一给出 code='HTTP_ERROR'；业务错误 JSON 500 必带真实业务 code。
    // 仅命中「500 + HTTP_ERROR（纯文本框架层响应）」时显式降级读取 041 已授权列表中同一空间对象；403/404/业务码 500 一律原样抛出，不吞错。
    const e = err as { status?: number; message?: string; requestId?: string; code?: string } | null
    const isKnown055RouteDefect = Number(e?.status) === 500 && e?.code === 'HTTP_ERROR'
    if (!isKnown055RouteDefect) throw err
    let cursor: string | null = null
    for (let pageNo = 0; pageNo < 20; pageNo += 1) {
      const page = await listKbSpaces({}, { limit: 100, cursor })
      const found = page.items.find((row) => String(row.id) === pathId)
      if (found) {
        return {
          data: {
            ...found,
            _detailFallback: true,
            _detailFallbackReason: `HTTP 500 纯文本框架响应（非业务 JSON 信封，对应 Axum Path 参数提取失败）`,
            _detailFallbackRequestId: e?.requestId || '',
            _detailFallbackCode: e?.code || '',
          },
        }
      }
      if (!page.hasMore || !page.nextCursor || page.nextCursor === cursor) break
      cursor = page.nextCursor
    }
    throw err
  }
}

// ---------- 通用记录 041~068 ----------

export async function listKbRecords(recordKey: string, filters: Record<string, unknown> = {}, page: { limit?: number; cursor?: string | null } = {}): Promise<KbPage> {
  const def = kbRecordDef(recordKey)
  const query = buildKbListQuery(recordKey, filters, page)
  return callList(`/api/v1/staff/records/${def.kebab}`, query)
}

export async function getKbRecord(recordKey: string, id: string): Promise<KbDetail> {
  const def = kbRecordDef(recordKey)
  return callGet(`/api/v1/staff/records/${def.kebab}/${requirePathId(id, `${def.title} ID`)}`)
}

// ---------- 条目 004、派生修订 005、工单提炼 006、送审 008、发布 009/010 ----------

export async function createKbEntry(input: Parameters<typeof validateEntryCreate>[0]): Promise<KbDetail<{ entry_id: string; revision_id: string }>> {
  return callSend('POST', '/api/v1/staff/knowledge/entries', validateEntryCreate(input), undefined, 'kb.entry.create')
}

export async function createKbRevision(
  entryId: string,
  input: Parameters<typeof validateRevisionCreate>[0],
  entryRowVersion: number,
): Promise<KbDetail<{ revision_id: string; revision: number }>> {
  return callSend('POST', `/api/v1/staff/knowledge/entries/${requirePathId(entryId, '条目 ID')}/revisions`, validateRevisionCreate(input), requireRowVersion(entryRowVersion), `kb.revision.create:${entryId}`)
}

export async function createTicketDraft(input: { ticket_id: string; space_id: string; summary: string }): Promise<KbDetail<{ entry_id: string; revision_id: string }>> {
  const ticket_id = requirePathId(input.ticket_id, '工单 ID（ticket_id）')
  const space_id = requirePathId(input.space_id, '目标内部空间 ID（space_id）')
  const summary = (input.summary || '').trim()
  if (!summary || Array.from(summary).length > 2000) throw new KbLocalValidationError('提炼摘要 summary 长度须为 1～2000 字', 'summary')
  return callSend('POST', '/api/v1/staff/knowledge/ticket-drafts', { ticket_id, space_id, summary }, undefined, 'kb.ticket-draft.create')
}

export async function submitKbRevision(revisionId: string, input: { external: boolean; humanChecked: boolean }, revisionRowVersion: number): Promise<KbDetail<{ id: string; state: string; row_version: number; approval_id?: string | null }>> {
  return callSend('POST', `/api/v1/staff/knowledge/revisions/${requirePathId(revisionId, '修订 ID')}/submit`, validateSubmitInput(input), requireRowVersion(revisionRowVersion), `kb.revision.submit:${revisionId}`)
}

export async function publishKbRevision(
  revisionId: string,
  input: { targets: Array<Record<string, unknown>>; startsAt: string | Date; endsAt?: string | Date | null; spaceKind?: string },
  revisionRowVersion: number,
): Promise<KbDetail<{ items?: Array<Record<string, unknown>> } & Record<string, unknown>>> {
  return callSend('POST', `/api/v1/staff/knowledge/revisions/${requirePathId(revisionId, '修订 ID')}/publish`, validatePublishInput(input), requireRowVersion(revisionRowVersion), `kb.revision.publish:${revisionId}`)
}

export async function revokeKbPublication(publicationId: string, reason: string, publicationRowVersion: number): Promise<KbDetail> {
  return callSend('POST', `/api/v1/staff/knowledge/publications/${requirePathId(publicationId, '发布 ID')}/revoke`, { reason: validateRevokeReason(reason) }, requireRowVersion(publicationRowVersion), `kb.publication.revoke:${publicationId}`)
}

// ---------- 检索 018、阅读 019、反馈 020/011、编辑视图 072、收藏 069/073 ----------

export async function searchStaffKnowledge(input: Parameters<typeof buildStaffSearchQuery>[0]): Promise<KbPage> {
  return callList('/api/v1/staff/knowledge/search', buildStaffSearchQuery(input))
}

export async function readStaffKnowledge(revisionId: string): Promise<KbDetail<KbStaffReadData>> {
  return callGet<KbStaffReadData>(`/api/v1/staff/knowledge/revisions/${requirePathId(revisionId, '修订 ID')}`)
}

export async function createKbFeedback(input: { usage_id: string; helpful: boolean; detail?: string | null }): Promise<KbDetail<{ feedback_id: string }>> {
  return callSend('POST', '/api/v1/staff/knowledge/feedback', validateFeedbackCreate(input), undefined, 'kb.feedback.create')
}

export async function resolveKbFeedback(
  feedbackId: string,
  input: { reply: string; mode: 'revision' | 'merge'; revisionId?: string | null; mergedId?: string | null },
  feedbackRowVersion: number,
): Promise<KbDetail> {
  return callSend('POST', `/api/v1/staff/knowledge/feedback/${requirePathId(feedbackId, '反馈 ID')}/resolve`, validateResolveInput(input, feedbackId), requireRowVersion(feedbackRowVersion), `kb.feedback.resolve:${feedbackId}`)
}

export async function getKbEditorView(revisionId: string): Promise<KbDetail<KbEditorData>> {
  return callGet<KbEditorData>(`/api/v1/staff/knowledge/revisions/${requirePathId(revisionId, '修订 ID')}/editor`)
}

export async function setKbFavorite(entryId: string, favorite: boolean, entryRowVersion: number): Promise<KbDetail<{ entry_id?: string; favorite: boolean }>> {
  return callSend('PUT', `/api/v1/staff/knowledge/entries/${requirePathId(entryId, '条目 ID')}/favorite`, { favorite: Boolean(favorite) }, requireRowVersion(entryRowVersion), `kb.favorite.set:${entryId}`)
}

export async function listMyKbFavorites(page: { limit?: number; cursor?: string | null } = {}): Promise<KbPage<KbFavoriteItem>> {
  const limit = page.limit ?? 20
  if (!Number.isInteger(limit) || limit < 1 || limit > 100) throw new KbLocalValidationError('limit 须为 1～100 整数', 'limit')
  const query: Record<string, string> = { limit: String(limit) }
  if (page.cursor && page.cursor.trim()) query.cursor = page.cursor.trim()
  // 073 服务端严格校验仅准 cursor/limit，其余参数一律 422 11_073_CURSOR
  return callList<KbFavoriteItem>('/api/v1/staff/me/knowledge/favorites', query)
}

// ---------- 统一状态机动作（022~028、031~038、040；029/030 亦经此封装） ----------

export async function runKbAction(
  actionKey: KbActionKey,
  id: string,
  input: { reason: string; conclusion?: string | null },
  targetRowVersion: number,
): Promise<KbDetail> {
  const def = KB_ACTIONS[actionKey]
  if (!def) throw new KbLocalValidationError(`未开放的知识库动作 ${String(actionKey)}（语义索引 039/071 属范围外）`)
  const body = validateActionInput(input, { needConclusion: def.needConclusion })
  return callSend(
    'POST',
    `/api/v1/staff/actions/${def.resource}/${requirePathId(id, `${def.label}对象 ID`)}/${def.tail}`,
    body,
    requireRowVersion(targetRowVersion),
    `kb.action.${def.apiNo}:${id}`,
  )
}

import { KB_DICT_SPECS } from './knowledgeCatalog'

export async function listKbDictionary(kind: string): Promise<KbRow[]> {
  const spec = KB_DICT_SPECS[kind]
  if (!spec) throw new KbLocalValidationError(`未登记的字典类型 ${kind}`)
  const query: Record<string, string> = { limit: '50' }
  if (kind === 'ticket_closed') query.status = 'closed'
  const res = (await apiRequest<unknown>('GET', `/api/v1/staff/records/${spec.resource}`, { query })) as ApiEnvelope<unknown>
  const raw = res.data
  if (Array.isArray(raw)) return raw as KbRow[]
  if (raw && typeof raw === 'object' && Array.isArray((raw as Record<string, unknown>).items)) {
    return (raw as Record<string, unknown>).items as KbRow[]
  }
  return []
}
