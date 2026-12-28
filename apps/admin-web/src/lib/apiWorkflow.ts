// 模块 10 审批中心 API 客户端（56 项正式与已批准补口接口 1:1 映射）
// 严格遵循后端 workflow.rs / service.rs：deny_unknown_fields 请求体、require_if_match（18 项写接口显式 row_version）、
// query.rs 14 类记录筛选白名单。权限判定在页面层用 session.can('api.10.*') 完成，服务端逐对象二次鉴权。

import { apiRequest } from './http'
import {
  WfLocalValidationError,
  charLength,
  WF_RECORD_DEFS,
  buildMyApplicationsQuery,
  buildMyCcQuery,
  buildMyTasksQuery,
  buildWfListQuery,
  isUuid,
  recordDefOf,
  requireRowVersion,
} from './workflowRules'
import { wfApiId, wfPerm } from './workflowCatalog'

export type WfRow = Record<string, unknown>

export interface WfPageResult<T = WfRow> {
  items: T[]
  hasMore: boolean
  nextCursor: string | null
  requestId?: string
}

export interface WfDetailResult<T = WfRow> {
  data: T
  etagVersion?: number
  requestId?: string
}

interface ApiEnvelope<T> {
  data: T
  etagVersion?: number
  requestId?: string
  page?: { has_more?: boolean; next_cursor?: string | null }
}

async function callList<T = WfRow>(path: string, query: Record<string, string>): Promise<WfPageResult<T>> {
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
    requestId: res.requestId,
  }
}

async function callDetail<T = WfRow>(path: string): Promise<WfDetailResult<T>> {
  const res = (await apiRequest<T>('GET', path)) as ApiEnvelope<T>
  return { data: res.data, etagVersion: res.etagVersion, requestId: res.requestId }
}

async function callWrite<T = WfRow>(
  path: string,
  body: unknown,
  version?: number,
  idempotencyScope?: string,
  idempotencyKey?: string,
): Promise<WfDetailResult<T>> {
  const res = (await apiRequest<T>('POST', path, {
    body,
    version: version !== undefined ? requireRowVersion(version) : undefined,
    idempotencyScope,
    idempotencyKey,
  })) as ApiEnvelope<T>
  return { data: res.data, etagVersion: res.etagVersion, requestId: res.requestId }
}

function requirePathId(id: string, label = '对象 ID'): string {
  if (!isUuid(id)) throw new WfLocalValidationError(`${label} 须为合法 UUID`, 'id')
  return id.trim()
}

function requireUuidField(value: unknown, field: string): string {
  if (!isUuid(value)) throw new WfLocalValidationError(`${field} 须为合法 UUID`, field)
  return String(value).trim()
}

function recordListPath(recordKey: string, filters: Record<string, unknown>, limit?: number, cursor?: string | null): { path: string; query: Record<string, string> } {
  const def = recordDefOf(recordKey)
  return {
    path: `/api/v1/staff/records/${def.kebab}`,
    query: buildWfListQuery(recordKey, filters, { limit, cursor }),
  }
}

async function callRecordList<T = WfRow>(recordKey: string, filters: Record<string, unknown> = {}, page?: { limit?: number; cursor?: string | null }): Promise<WfPageResult<T>> {
  const { path, query } = recordListPath(recordKey, filters, page?.limit, page?.cursor)
  return callList<T>(path, query)
}

async function callRecordGet<T = WfRow>(recordKey: string, id: string): Promise<WfDetailResult<T>> {
  const def = recordDefOf(recordKey)
  return callDetail<T>(`/api/v1/staff/records/${def.kebab}/${encodeURIComponent(requirePathId(id, `${def.title} ID`))}`)
}

// ---------- 业务发起与模板编排（001～006） ----------

export interface CreateTemplateInput {
  code: string
  name: string
  resource: string
  action: string
  owner_id: string
}

/** API-10-001 创建模板（权限 api.10.001） */
export async function createWfTemplate(body: CreateTemplateInput): Promise<WfDetailResult> {
  requireUuidField(body.owner_id, 'owner_id（编制人员工 UUID）')
  return callWrite('/api/v1/staff/workflow-templates', {
    code: body.code,
    name: body.name,
    resource: body.resource,
    action: body.action,
    owner_id: body.owner_id,
  }, undefined, 'wf.template.create')
}

/** API-10-002 创建版本并保存编排（权限 api.10.002，需 If-Match 模板 row_version） */
export async function createWfVersion(templateId: string, body: Record<string, unknown>, templateRowVersion: number): Promise<WfDetailResult> {
  return callWrite(`/api/v1/staff/workflow-templates/${requirePathId(templateId, '模板 ID')}/versions`, body, requireRowVersion(templateRowVersion), 'wf.version.create')
}

/** API-10-003 模拟路径（权限 api.10.003，需 If-Match 版本 row_version） */
export async function simulateWfVersion(versionId: string, sample: Record<string, unknown>, versionRowVersion: number): Promise<WfDetailResult> {
  return callWrite(`/api/v1/staff/workflow-versions/${requirePathId(versionId, '版本 ID')}/simulate`, { sample }, requireRowVersion(versionRowVersion), 'wf.version.simulate')
}

/** API-10-004 发布版本（权限 api.10.004，需 If-Match 版本 row_version） */
export async function publishWfVersion(versionId: string, simulationId: string, reason: string, versionRowVersion: number): Promise<WfDetailResult> {
  return callWrite(`/api/v1/staff/workflow-versions/${requirePathId(versionId, '版本 ID')}/publish`, {
    simulation_id: requireUuidField(simulationId, 'simulation_id'),
    reason,
  }, requireRowVersion(versionRowVersion), 'wf.version.publish')
}

/** API-10-005 预览审批路径（权限 api.10.005，后端 PreviewReq 仅四字段） */
export async function previewWfApproval(resource: string, objectId: string, action: string, sourceVersion: number): Promise<WfDetailResult> {
  if (!Number.isSafeInteger(sourceVersion) || sourceVersion < 1) throw new WfLocalValidationError('source_version 须为正整数', 'source_version')
  return callWrite('/api/v1/staff/approval-previews', {
    resource,
    object_id: requireUuidField(objectId, 'object_id'),
    action,
    source_version: sourceVersion,
  }, undefined, 'wf.instance.preview')
}

export interface SubmitApprovalInput {
  resource: string
  object_id: string
  action: string
  source_version: number
  form: Record<string, unknown>
  prior_id?: string | null
}

/** API-10-006 提交审批（权限 api.10.006；B5-BLK-02 暂停附件绑定入口，不发送非空 file_ids） */
export async function submitWfApproval(input: SubmitApprovalInput): Promise<WfDetailResult> {
  if (!Number.isSafeInteger(input.source_version) || input.source_version < 1) throw new WfLocalValidationError('source_version 须为正整数', 'source_version')
  const body: Record<string, unknown> = {
    resource: input.resource,
    object_id: requireUuidField(input.object_id, 'object_id'),
    action: input.action,
    source_version: input.source_version,
    form: input.form,
  }
  if (input.prior_id) body.prior_id = requireUuidField(input.prior_id, 'prior_id')
  return callWrite('/api/v1/staff/approvals', body, undefined, 'wf.instance.submit')
}

// ---------- 审批决定、转交加签、撤回补正（007～008、010～011） ----------

/** API-10-007 办理决定（权限 api.10.007，If-Match 任务 row_version） */
export async function decideWfTask(taskId: string, decision: 'approve' | 'reject' | 'return', opinion: string | null, taskRowVersion: number): Promise<WfDetailResult> {
  return callWrite(`/api/v1/staff/approval-tasks/${requirePathId(taskId, '任务 ID')}/decide`, {
    decision,
    opinion: opinion && opinion.trim() ? opinion.trim() : null,
  }, requireRowVersion(taskRowVersion), 'wf.task.decide')
}

/** API-10-008 转交/加签（权限 api.10.008，If-Match 任务 row_version） */
export async function routeWfTask(taskId: string, mode: 'transfer' | 'add_sign', employeeId: string, reason: string, taskRowVersion: number): Promise<WfDetailResult> {
  return callWrite(`/api/v1/staff/approval-tasks/${requirePathId(taskId, '任务 ID')}/route`, {
    mode,
    employee_id: requireUuidField(employeeId, 'employee_id'),
    reason,
  }, requireRowVersion(taskRowVersion), 'wf.task.route')
}

/** API-10-010 撤回申请（权限 api.10.010，If-Match 实例 row_version，ReasonReq） */
export async function withdrawWfApproval(instanceId: string, reason: string, instanceRowVersion: number, evidenceIds?: string[]): Promise<WfDetailResult> {
  const body: Record<string, unknown> = { reason }
  if (evidenceIds && evidenceIds.length > 0) body.evidence_ids = evidenceIds
  return callWrite(`/api/v1/staff/approvals/${requirePathId(instanceId, '实例 ID')}/withdraw`, body, requireRowVersion(instanceRowVersion), 'wf.instance.withdraw')
}

/** API-10-011 补正重提（权限 api.10.011，If-Match 实例 row_version，SupplementReq） */
export async function supplementWfApproval(instanceId: string, form: Record<string, unknown>, instanceRowVersion: number): Promise<WfDetailResult> {
  return callWrite(`/api/v1/staff/approvals/${requirePathId(instanceId, '实例 ID')}/supplement`, { form }, requireRowVersion(instanceRowVersion), 'wf.instance.supplement')
}

// ---------- 委托（009、053） ----------

export interface CreateDelegationInput {
  to_id: string
  scope: { resources: string[]; dept_ids?: string[] }
  max_amount?: string | null
  starts_at: string
  ends_at: string
}

/** API-10-009 创建限时委托（权限 api.10.009；服务端强制 from_id=本人 employee_id） */
export async function createWfDelegation(input: CreateDelegationInput): Promise<WfDetailResult> {
  return callWrite('/api/v1/staff/delegations', {
    to_id: requireUuidField(input.to_id, 'to_id'),
    scope: input.scope,
    max_amount: input.max_amount && input.max_amount.trim() ? input.max_amount.trim() : null,
    starts_at: input.starts_at,
    ends_at: input.ends_at,
  }, undefined, 'wf.delegation.create')
}

/** API-10-053 撤销委托（补口，权限 api.10.053，If-Match 委托 row_version，尾码固定 sm1008-1-a03） */
export async function revokeWfDelegation(delegationId: string, reason: string, delegationRowVersion: number): Promise<WfDetailResult> {
  return callWrite(`/api/v1/staff/actions/wf-delegation/${requirePathId(delegationId, '委托 ID')}/sm1008-1-a03`, { reason }, requireRowVersion(delegationRowVersion), 'wf.delegation.revoke')
}

// ---------- 执行核实与重试（012～013） ----------

/** API-10-012 执行核实（权限 api.10.012，If-Match 执行项 row_version） */
export async function verifyWfExecution(executionId: string, evidenceId: string, businessRef: string | null, executionRowVersion: number): Promise<WfDetailResult> {
  const body: Record<string, unknown> = { evidence_id: requireUuidField(evidenceId, 'evidence_id') }
  if (businessRef && businessRef.trim()) body.business_ref = businessRef.trim()
  return callWrite(`/api/v1/staff/approval-executions/${requirePathId(executionId, '执行项 ID')}/verify`, body, requireRowVersion(executionRowVersion), 'wf.execution.verify')
}

/** API-10-013 执行重试（权限 api.10.013，If-Match 执行项 row_version） */
export async function retryWfExecution(executionId: string, reason: string, executionRowVersion: number): Promise<WfDetailResult> {
  return callWrite(`/api/v1/staff/approval-executions/${requirePathId(executionId, '执行项 ID')}/retry`, { reason }, requireRowVersion(executionRowVersion), 'wf.execution.retry')
}

// ---------- 列表与专用查询（014、022～035、051、052、054、056） ----------

/** API-10-014 待我审批列表（权限 api.10.014，Query 仅 due_before/cursor/limit） */
export async function listMyWfTasks(filters: { due_before?: unknown } = {}, page?: { limit?: number; cursor?: string | null }): Promise<WfPageResult> {
  return callList('/api/v1/staff/approval-tasks', buildMyTasksQuery(filters, page))
}

/** API-10-022 模板列表（api.10.022） */
export const listWfTemplates = (filters: Record<string, unknown> = {}, page?: { limit?: number; cursor?: string | null }) => callRecordList(WF_RECORD_DEFS.wf_template.resource, filters, page)
/** API-10-023 版本列表（api.10.023） */
export const listWfVersions = (filters: Record<string, unknown> = {}, page?: { limit?: number; cursor?: string | null }) => callRecordList(WF_RECORD_DEFS.wf_version.resource, filters, page)
/** API-10-024 节点列表（api.10.024） */
export const listWfNodes = (filters: Record<string, unknown> = {}, page?: { limit?: number; cursor?: string | null }) => callRecordList(WF_RECORD_DEFS.wf_node.resource, filters, page)
/** API-10-025 连线列表（api.10.025，仅 from_id/to_id） */
export const listWfEdges = (filters: Record<string, unknown> = {}, page?: { limit?: number; cursor?: string | null }) => callRecordList(WF_RECORD_DEFS.wf_edge.resource, filters, page)
/** API-10-026 模拟列表（api.10.026，仅 version_id/passed） */
export const listWfSimulations = (filters: Record<string, unknown> = {}, page?: { limit?: number; cursor?: string | null }) => callRecordList(WF_RECORD_DEFS.wf_simulation.resource, filters, page)
/** API-10-027 实例列表（api.10.027） */
export const listWfInstances = (filters: Record<string, unknown> = {}, page?: { limit?: number; cursor?: string | null }) => callRecordList(WF_RECORD_DEFS.wf_instance.resource, filters, page)
/** API-10-028 轮次列表（api.10.028） */
export const listWfSteps = (filters: Record<string, unknown> = {}, page?: { limit?: number; cursor?: string | null }) => callRecordList(WF_RECORD_DEFS.wf_step.resource, filters, page)
/** API-10-029 委托列表（api.10.029，仅 from_id/to_id） */
export const listWfDelegations = (filters: Record<string, unknown> = {}, page?: { limit?: number; cursor?: string | null }) => callRecordList(WF_RECORD_DEFS.wf_delegation.resource, filters, page)
/** API-10-030 任务列表（api.10.030，白名单含 assignee_id 不含 principal_id） */
export const listWfTasks = (filters: Record<string, unknown> = {}, page?: { limit?: number; cursor?: string | null }) => callRecordList(WF_RECORD_DEFS.wf_task.resource, filters, page)
/** API-10-031 动作列表（api.10.031） */
export const listWfActions = (filters: Record<string, unknown> = {}, page?: { limit?: number; cursor?: string | null }) => callRecordList(WF_RECORD_DEFS.wf_action.resource, filters, page)
/** API-10-032 附件关联列表（api.10.032，白名单不含 action_id） */
export const listWfAttachments = (filters: Record<string, unknown> = {}, page?: { limit?: number; cursor?: string | null }) => callRecordList(WF_RECORD_DEFS.wf_attachment.resource, filters, page)
/** API-10-033 抄送列表（api.10.033） */
export const listWfCcs = (filters: Record<string, unknown> = {}, page?: { limit?: number; cursor?: string | null }) => callRecordList(WF_RECORD_DEFS.wf_cc.resource, filters, page)
/** API-10-034 异常时段列表（api.10.034，白名单不含 step_id） */
export const listWfPauses = (filters: Record<string, unknown> = {}, page?: { limit?: number; cursor?: string | null }) => callRecordList(WF_RECORD_DEFS.wf_pause.resource, filters, page)
/** API-10-035 执行项列表（api.10.035，白名单不含 evidence_id） */
export const listWfExecutions = (filters: Record<string, unknown> = {}, page?: { limit?: number; cursor?: string | null }) => callRecordList(WF_RECORD_DEFS.wf_execution.resource, filters, page)

/** API-10-051 编辑器聚合读取（权限 api.10.051） */
export async function getWfVersionEditor(versionId: string): Promise<WfDetailResult> {
  return callDetail(`/api/v1/staff/workflow-versions/${requirePathId(versionId, '版本 ID')}/editor`)
}

/** API-10-052 我的申请列表（权限 api.10.052，路由 GET /api/v1/staff/me/applications，Query 仅 state/cursor/limit） */
export async function listMyWfApplications(filters: { state?: unknown } = {}, page?: { limit?: number; cursor?: string | null }): Promise<WfPageResult> {
  return callList('/api/v1/staff/me/applications', buildMyApplicationsQuery(filters, page))
}

/** API-10-054 本人抄送列表（补口，权限 api.10.054，Query read 仅 true/false） */
export async function listMyWfCc(filters: { read?: unknown } = {}, page?: { limit?: number; cursor?: string | null }): Promise<WfPageResult> {
  return callList('/api/v1/staff/me/cc', buildMyCcQuery(filters, page))
}

/** API-10-056 按原单查审批进度（补口，权限 api.10.056） */
export async function listWfApprovalsByObject(resource: string, objectId: string, page?: { limit?: number; cursor?: string | null }): Promise<WfPageResult> {
  const query: Record<string, string> = { limit: String(page?.limit ?? 20) }
  const limitNum = Number(query.limit)
  if (!Number.isInteger(limitNum) || limitNum < 1 || limitNum > 100) throw new WfLocalValidationError('limit 须在 1～100', 'limit')
  if (page?.cursor) query.cursor = page.cursor
  return callList(`/api/v1/staff/objects/${encodeURIComponent(resource)}/${encodeURIComponent(requirePathId(objectId, '原单 object_id'))}/approvals`, query)
}

// ---------- 详情接口（036～049） ----------

/** API-10-036 模板详情（api.10.036） */
export const getWfTemplate = (id: string) => callRecordGet(WF_RECORD_DEFS.wf_template.resource, id)
/** API-10-037 版本详情（api.10.037） */
export const getWfVersion = (id: string) => callRecordGet(WF_RECORD_DEFS.wf_version.resource, id)
/** API-10-038 节点详情（api.10.038） */
export const getWfNode = (id: string) => callRecordGet(WF_RECORD_DEFS.wf_node.resource, id)
/** API-10-039 连线详情（api.10.039） */
export const getWfEdge = (id: string) => callRecordGet(WF_RECORD_DEFS.wf_edge.resource, id)
/** API-10-040 模拟详情（api.10.040） */
export const getWfSimulation = (id: string) => callRecordGet(WF_RECORD_DEFS.wf_simulation.resource, id)
/** API-10-041 实例详情（api.10.041） */
export const getWfInstance = (id: string) => callRecordGet(WF_RECORD_DEFS.wf_instance.resource, id)
/** API-10-042 轮次详情（api.10.042） */
export const getWfStep = (id: string) => callRecordGet(WF_RECORD_DEFS.wf_step.resource, id)
/** API-10-043 委托详情（api.10.043） */
export const getWfDelegation = (id: string) => callRecordGet(WF_RECORD_DEFS.wf_delegation.resource, id)
/** API-10-044 任务详情（api.10.044） */
export const getWfTask = (id: string) => callRecordGet(WF_RECORD_DEFS.wf_task.resource, id)
/** API-10-045 动作详情（api.10.045） */
export const getWfAction = (id: string) => callRecordGet(WF_RECORD_DEFS.wf_action.resource, id)
/** API-10-046 附件关联详情（api.10.046） */
export const getWfAttachment = (id: string) => callRecordGet(WF_RECORD_DEFS.wf_attachment.resource, id)
/** API-10-047 抄送详情（api.10.047） */
export const getWfCc = (id: string) => callRecordGet(WF_RECORD_DEFS.wf_cc.resource, id)
/** API-10-048 异常时段详情（api.10.048） */
export const getWfPause = (id: string) => callRecordGet(WF_RECORD_DEFS.wf_pause.resource, id)
/** API-10-049 执行项详情（api.10.049，仅用户显式查看详情时单条调用，不 N+1） */
export const getWfExecution = (id: string) => callRecordGet(WF_RECORD_DEFS.wf_execution.resource, id)

// ---------- 状态机动作与催办（015～021、050、055） ----------

/** API-10-015 停用模板（api.10.015，SM1001-1-A01，无 body） */
export const disableWfTemplate = (id: string, templateRowVersion: number) =>
  callWrite(`/api/v1/staff/actions/wf-template/${requirePathId(id, '模板 ID')}/sm1001-1-a01`, undefined, requireRowVersion(templateRowVersion), 'wf.template.a01')

/** API-10-016 恢复模板（api.10.016，SM1001-1-A02，无 body） */
export const enableWfTemplate = (id: string, templateRowVersion: number) =>
  callWrite(`/api/v1/staff/actions/wf-template/${requirePathId(id, '模板 ID')}/sm1001-1-a02`, undefined, requireRowVersion(templateRowVersion), 'wf.template.a02')

/** API-10-017 版本紧急暂停（api.10.017，SM1002-1-A02，无 body） */
export const pauseWfVersion = (id: string, versionRowVersion: number) =>
  callWrite(`/api/v1/staff/actions/wf-version/${requirePathId(id, '版本 ID')}/sm1002-1-a02`, undefined, requireRowVersion(versionRowVersion), 'wf.version.a02')

/** API-10-018 版本停用（api.10.018，URL 固定 sm1002-1-a03 承载 A03/A04，不自行拼尾码，无 body） */
export const disableWfVersion = (id: string, versionRowVersion: number) =>
  callWrite(`/api/v1/staff/actions/wf-version/${requirePathId(id, '版本 ID')}/sm1002-1-a03`, undefined, requireRowVersion(versionRowVersion), 'wf.version.a03')

/** API-10-019 版本恢复（api.10.019，SM1002-1-A05，无 body） */
export const resumeWfVersion = (id: string, versionRowVersion: number) =>
  callWrite(`/api/v1/staff/actions/wf-version/${requirePathId(id, '版本 ID')}/sm1002-1-a05`, undefined, requireRowVersion(versionRowVersion), 'wf.version.a05')

/** API-10-020 恢复挂起（api.10.020，URL 固定 sm1006-1-a05；3fcbfd2 起 ReasonReq reason 必填 trim 后 1～500，选填 evidence_ids，deny_unknown_fields） */
export async function resumeWfInstance(id: string, reason: string, instanceRowVersion: number, evidenceIds?: string[]): Promise<WfDetailResult> {
  const clean = String(reason ?? '').trim()
  if (!clean || charLength(clean) > 500) {
    throw new WfLocalValidationError('恢复原因 reason 必填，trim 后长度须在 1～500 个字符之间', 'reason')
  }
  const body: Record<string, unknown> = { reason: clean }
  if (evidenceIds && evidenceIds.length) body.evidence_ids = evidenceIds
  return callWrite(`/api/v1/staff/actions/wf-instance/${requirePathId(id, '实例 ID')}/sm1006-1-a05`, body, requireRowVersion(instanceRowVersion), 'wf.instance.a05')
}

/** API-10-021 终止实例（api.10.021，URL 固定 sm1006-1-a11 承载 A11/A12/A13，ReasonReq reason 1～500） */
export const terminateWfInstance = (id: string, reason: string, instanceRowVersion: number) =>
  callWrite(`/api/v1/staff/actions/wf-instance/${requirePathId(id, '实例 ID')}/sm1006-1-a11`, { reason }, requireRowVersion(instanceRowVersion), 'wf.instance.a11')

/** API-10-050 催办（api.10.050，强制 If-Match 实例 row_version；正式契约字段 reason 选填 ≤300（message 仅为后端兼容别名，前端统一发 reason）；30 分钟冷却 429 带 Retry-After） */
export async function remindWfInstance(instanceId: string, reason: string | null, instanceRowVersion: number): Promise<WfDetailResult> {
  const clean = String(reason ?? '').trim()
  if (charLength(clean) > 300) {
    throw new WfLocalValidationError('催办理由 reason 长度不能超过 300 个字符（trim 后按字符计）', 'reason')
  }
  return callWrite(`/api/v1/staff/approvals/${requirePathId(instanceId, '实例 ID')}/reminders`, { reason: clean || null }, requireRowVersion(instanceRowVersion), 'wf.instance.remind')
}

/** API-10-055 抄送标记已读（补口 api.10.055，需 If-Match 抄送 row_version，无 body，重复调用不改写首次 read_at） */
export async function markWfCcRead(ccId: string, ccRowVersion: number): Promise<WfDetailResult> {
  return callWrite(`/api/v1/staff/cc/${requirePathId(ccId, '抄送 ID')}/read`, undefined, requireRowVersion(ccRowVersion), 'wf.cc.read')
}

// ---------- 跨模块辅助：员工目录查询（仅用于姓名映射与选人下拉，api.09.059） ----------

export interface OrgEmployeeOption {
  id: string
  name: string
  staffNo: string
  state: string
}

export async function listOrgEmployeesForPicker(limit = 100): Promise<OrgEmployeeOption[]> {
  const res = await apiRequest<{ items?: WfRow[] } | WfRow[]>('GET', '/api/v1/staff/records/org-employee', {
    query: { limit: String(Math.min(100, Math.max(1, limit))) },
  })
  const raw = res.data
  const rows: WfRow[] = Array.isArray(raw) ? raw : raw && Array.isArray(raw.items) ? raw.items : []
  return rows
    .filter((r) => r.state !== 'terminated' && r.state !== 'disabled')
    .map((r) => ({
      id: String(r.id || ''),
      name: String(r.name || r.staff_no || r.id || ''),
      staffNo: String(r.staff_no || ''),
      state: String(r.state || ''),
    }))
    .filter((e) => isUuid(e.id))
}

export const API_WORKFLOW_COVERAGE = {
  codes: Array.from({ length: 56 }, (_, i) => wfPerm(i + 1)),
  apiIds: Array.from({ length: 56 }, (_, i) => wfApiId(i + 1)),
}
