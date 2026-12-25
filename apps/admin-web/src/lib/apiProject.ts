import { apiRequest } from '@/lib/http'
import { asRow, asRows, type Row } from '@/lib/b2Types'
import { versionOf, ctApi } from '@/lib/apiB3'

const BASE = '/api/v1'

export interface PmPageResult {
  items: Row[]
  hasMore: boolean
  nextCursor: string | null
}

export type PmQuery = Record<string, string | number | boolean | undefined>

/** 从对象取 row_version 作为 If-Match；缺失按 428 语义提示刷新重取。 */
export function pmVersionOf(row: Row | null | undefined): number {
  return versionOf(row)
}

function cleanBody(body: Row): Row {
  const out: Row = {}
  for (const [k, v] of Object.entries(body)) {
    if (v !== undefined) out[k] = v
  }
  return out
}

/** 模块 04 通用记录列表（pm-* 白名单筛选 + keyset 游标；逐对象鉴权与字段策略由后端执行）。 */
export async function listPm(resource: string, query: PmQuery = {}): Promise<PmPageResult> {
  const res = await apiRequest<{ items?: unknown[] }>('GET', `${BASE}/staff/records/${encodeURIComponent(resource)}`, {
    query,
  })
  return {
    items: asRows(res.data?.items),
    hasMore: Boolean(res.page?.has_more),
    nextCursor: typeof res.page?.next_cursor === 'string' ? res.page.next_cursor : null,
  }
}

export async function getPm(resource: string, id: string): Promise<Row> {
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

async function patchWrite(path: string, body: Row, version: number, scope: string): Promise<Row> {
  const res = await apiRequest<Row>('PATCH', path, {
    body: cleanBody(body),
    version,
    idempotencyScope: scope,
  })
  return asRow(res.data)
}

export const pmApi = {
  // ---------------- 列表（API-04-059 ~ 076） ----------------
  listProjects: (q: PmQuery = {}) => listPm('pm-project', q),
  getProject: (id: string) => getPm('pm-project', id),
  listScopes: (q: PmQuery = {}) => listPm('pm-scope', q),
  getScope: (id: string) => getPm('pm-scope', id),
  listMembers: (q: PmQuery = {}) => listPm('pm-member', q),
  getMember: (id: string) => getPm('pm-member', id),
  listTemplates: (q: PmQuery = {}) => listPm('pm-template', q),
  getTemplate: (id: string) => getPm('pm-template', id),
  listMilestones: (q: PmQuery = {}) => listPm('pm-milestone', q),
  getMilestone: (id: string) => getPm('pm-milestone', id),
  listRequirements: (q: PmQuery = {}) => listPm('pm-requirement', q),
  getRequirement: (id: string) => getPm('pm-requirement', id),
  listTasks: (q: PmQuery = {}) => listPm('pm-task', q),
  getTask: (id: string) => getPm('pm-task', id),
  listDependencies: (q: PmQuery = {}) => listPm('pm-dependency', q),
  getDependency: (id: string) => getPm('pm-dependency', id),
  listWorklogs: (q: PmQuery = {}) => listPm('pm-worklog', q),
  getWorklog: (id: string) => getPm('pm-worklog', id),
  listRisks: (q: PmQuery = {}) => listPm('pm-risk', q),
  getRisk: (id: string) => getPm('pm-risk', id),
  listChanges: (q: PmQuery = {}) => listPm('pm-change', q),
  getChange: (id: string) => getPm('pm-change', id),
  listDefects: (q: PmQuery = {}) => listPm('pm-defect', q),
  getDefect: (id: string) => getPm('pm-defect', id),
  listDeployments: (q: PmQuery = {}) => listPm('pm-deployment', q),
  getDeployment: (id: string) => getPm('pm-deployment', id),
  listDeliveries: (q: PmQuery = {}) => listPm('pm-delivery', q),
  getDelivery: (id: string) => getPm('pm-delivery', id),
  listAcceptances: (q: PmQuery = {}) => listPm('pm-acceptance', q),
  getAcceptance: (id: string) => getPm('pm-acceptance', id),
  listAcceptItems: (q: PmQuery = {}) => listPm('pm-accept-item', q),
  getAcceptItem: (id: string) => getPm('pm-accept-item', id),
  listHandovers: (q: PmQuery = {}) => listPm('pm-handover', q),
  getHandover: (id: string) => getPm('pm-handover', id),
  listEvents: (q: PmQuery = {}) => listPm('pm-event', q),
  getEvent: (id: string) => getPm('pm-event', id),

  // ---------------- 业务操作（API-04-001 ~ 011、015、019） ----------------
  /** API-04-001 按合同立项 */
  createProject: (body: Row) => postWrite(`${BASE}/staff/projects`, body, 1, 'pm.project.create'),
  /** API-04-002 设定里程碑（If-Match 取项目 row_version） */
  createMilestone: (projectId: string, body: Row, projectVersion: number) =>
    postWrite(`${BASE}/staff/projects/${encodeURIComponent(projectId)}/milestones`, body, projectVersion, `pm.project.milestone:${projectId}`),
  /** API-04-003 登记项目需求（If-Match 取项目 row_version） */
  createRequirement: (projectId: string, body: Row, projectVersion: number) =>
    postWrite(`${BASE}/staff/projects/${encodeURIComponent(projectId)}/requirements`, body, projectVersion, `pm.project.requirement:${projectId}`),
  /** API-04-004 拆分项目任务（If-Match 取项目 row_version） */
  createTask: (projectId: string, body: Row, projectVersion: number) =>
    postWrite(`${BASE}/staff/projects/${encodeURIComponent(projectId)}/tasks`, body, projectVersion, `pm.project.task:${projectId}`),
  /** API-04-005 登记工时（If-Match 取任务 row_version） */
  createWorklog: (taskId: string, body: Row, taskVersion: number) =>
    postWrite(`${BASE}/staff/tasks/${encodeURIComponent(taskId)}/worklogs`, body, taskVersion, `pm.task.worklog:${taskId}`),
  /** API-04-006 登记交付风险（If-Match 取项目 row_version） */
  createRisk: (projectId: string, body: Row, projectVersion: number) =>
    postWrite(`${BASE}/staff/projects/${encodeURIComponent(projectId)}/risks`, body, projectVersion, `pm.project.risk:${projectId}`),
  /** API-04-007 拟定范围变更（If-Match 取项目 row_version） */
  createChange: (projectId: string, body: Row, projectVersion: number) =>
    postWrite(`${BASE}/staff/projects/${encodeURIComponent(projectId)}/changes`, body, projectVersion, `pm.project.change:${projectId}`),
  /** API-04-008 登记缺陷（If-Match 取项目 row_version） */
  createDefect: (projectId: string, body: Row, projectVersion: number) =>
    postWrite(`${BASE}/staff/projects/${encodeURIComponent(projectId)}/defects`, body, projectVersion, `pm.project.defect:${projectId}`),
  /** API-04-009 申请上线窗口（If-Match 取项目 row_version） */
  createDeployment: (projectId: string, body: Row, projectVersion: number) =>
    postWrite(`${BASE}/staff/projects/${encodeURIComponent(projectId)}/deployments`, body, projectVersion, `pm.project.deployment:${projectId}`),
  /** API-04-010 登记交付版本（If-Match 取项目 row_version） */
  createDelivery: (projectId: string, body: Row, projectVersion: number) =>
    postWrite(`${BASE}/staff/projects/${encodeURIComponent(projectId)}/deliveries`, body, projectVersion, `pm.project.delivery:${projectId}`),
  /** API-04-011 发起验收（If-Match 取项目 row_version） */
  createAcceptance: (projectId: string, body: Row, projectVersion: number) =>
    postWrite(`${BASE}/staff/projects/${encodeURIComponent(projectId)}/acceptances`, body, projectVersion, `pm.project.acceptance:${projectId}`),
  /** API-04-015 登记售后移交（If-Match 取项目 row_version） */
  createHandover: (projectId: string, body: Row, projectVersion: number) =>
    postWrite(`${BASE}/staff/projects/${encodeURIComponent(projectId)}/handovers`, body, projectVersion, `pm.project.handover:${projectId}`),
  /** API-04-019 新建项目模板 */
  createTemplate: (body: Row) => postWrite(`${BASE}/staff/definitions/pm-template`, body, 1, 'pm.template.create'),

  // ---------------- 资料维护（API-04-020/021） ----------------
  patchProject: (id: string, body: Row, version: number) =>
    patchWrite(`${BASE}/staff/records/pm-project/${encodeURIComponent(id)}`, body, version, `pm.project.update:${id}`),
  patchTask: (id: string, body: Row, version: number) =>
    patchWrite(`${BASE}/staff/records/pm-task/${encodeURIComponent(id)}`, body, version, `pm.task.update:${id}`),

  // ---------------- 人工流转（API-04-022 ~ 058） ----------------
  transition: (resource: string, id: string, act: string, body: Row, objectVersion: number) =>
    postWrite(
      `${BASE}/staff/actions/${encodeURIComponent(resource)}/${encodeURIComponent(id)}/${encodeURIComponent(act)}`,
      body,
      objectVersion,
      `pm.action.${resource}.${id}.${act}`,
    ),
}

export interface ContractFactBundle {
  contract: Row | null
  version: Row | null
  paymentTerms: Row[]
  /** 仅节点触发/调整事实与交付节点事件（不含财务到账/开票结论） */
  facts: Row[]
  errors: string[]
}

/**
 * 读取项目主合同的收款节点约定与 CT-06 触发/调整事实（A 口径只写事实，财务归属 B4）。
 * 依赖模块 03 只读接口 API-03-048/049/037/041/053；缺权限或失败时返回 errors，由页面如实展示为不可见。
 */
export async function loadContractFacts(contractId: string): Promise<ContractFactBundle> {
  const out: ContractFactBundle = { contract: null, version: null, paymentTerms: [], facts: [], errors: [] }
  if (!contractId) {
    out.errors.push('项目未关联主合同')
    return out
  }
  try {
    out.contract = await ctApi.getContract(contractId)
  } catch {
    out.errors.push('主合同读取受限或不存在（需合同读取权限 API-03-048）')
    return out
  }
  try {
    const vres = await ctApi.listVersions({ contract_id: contractId, state: 'active', limit: 5 })
    const active = vres.items[0] || null
    if (active) {
      out.version = await ctApi.getVersion(String(active.id))
      const terms = out.version.payment_terms
      out.paymentTerms = Array.isArray(terms) ? terms.map((t) => asRow(t)) : []
      const evRes = await ctApi.listEvents({ version_id: String(active.id), limit: 100 })
      const details = await Promise.all(evRes.items.map((e) => ctApi.getEvent(String(e.id)).catch(() => null)))
      out.facts = details
        .filter((e): e is Row => Boolean(e))
        .filter((e) => ['installment_trigger', 'installment_adjust', 'delivery_node'].includes(String(e.kind || '')))
    } else {
      out.errors.push('主合同暂无生效版本')
    }
  } catch {
    out.errors.push('合同版本/节点事实读取受限（需 API-03-037/041/049/053 权限）')
  }
  return out
}
