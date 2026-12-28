// 模块 10 审批中心目录与常量（UI-10-01～08、API-10-001～056、8 组状态机 40 边）
// 依据：PRODUCT.md §12.4/§12.5、TECH.md §21、crates/core/src/permissions.rs B5 目录、crates/workflow/src/defs.rs

export interface WfPermissionItem {
  apiNo: number
  apiId: string
  code: string
  resource: string
  action: string
  label: string
}

const RAW_PERMISSIONS: Array<[number, string, string, string]> = [
  [1, 'wf_template', 'create', '创建流程模板'],
  [2, 'wf_version', 'create_version', '创建版本与编排'],
  [3, 'wf_simulation', 'simulate', '模拟审批路径'],
  [4, 'wf_version', 'publish', '复核发布版本'],
  [5, 'wf_instance', 'preview', '预览审批路径'],
  [6, 'wf_instance', 'submit', '提交审批申请'],
  [7, 'wf_task', 'decide', '审批办理决定'],
  [8, 'wf_task', 'route', '转交与加签'],
  [9, 'wf_delegation', 'create', '创建限时委托'],
  [10, 'wf_instance', 'withdraw', '撤回申请'],
  [11, 'wf_instance', 'supplement', '补正重提'],
  [12, 'wf_execution', 'verify', '执行结果核实'],
  [13, 'wf_execution', 'retry', '执行失败重试'],
  [14, 'wf_task', 'list_pending', '查询待我审批'],
  [15, 'wf_template', 'sm1001-1-a01', '停用流程模板'],
  [16, 'wf_template', 'sm1001-1-a02', '恢复流程模板'],
  [17, 'wf_version', 'sm1002-1-a02', '版本紧急暂停'],
  [18, 'wf_version', 'sm1002-1-a03', '停用流程版本'],
  [19, 'wf_version', 'sm1002-1-a05', '恢复流程版本'],
  [20, 'wf_instance', 'sm1006-1-a05', '恢复挂起实例'],
  [21, 'wf_instance', 'sm1006-1-a11', '终止审批实例'],
  [22, 'wf_template', 'list', '模板列表'],
  [23, 'wf_version', 'list', '版本列表'],
  [24, 'wf_node', 'list', '节点定义列表'],
  [25, 'wf_edge', 'list', '连线定义列表'],
  [26, 'wf_simulation', 'list', '模拟记录列表'],
  [27, 'wf_instance', 'list', '实例列表（管理）'],
  [28, 'wf_step', 'list', '审批轮次列表'],
  [29, 'wf_delegation', 'list', '委托列表'],
  [30, 'wf_task', 'list', '审批任务列表'],
  [31, 'wf_action', 'list', '动作轨迹列表'],
  [32, 'wf_attachment', 'list', '附件关联列表'],
  [33, 'wf_cc', 'list', '抄送记录列表'],
  [34, 'wf_pause', 'list', '异常时段列表'],
  [35, 'wf_execution', 'list', '执行项列表'],
  [36, 'wf_template', 'read', '模板详情'],
  [37, 'wf_version', 'read', '版本详情'],
  [38, 'wf_node', 'read', '节点详情'],
  [39, 'wf_edge', 'read', '连线详情'],
  [40, 'wf_simulation', 'read', '模拟记录详情'],
  [41, 'wf_instance', 'read', '审批实例详情'],
  [42, 'wf_step', 'read', '审批轮次详情'],
  [43, 'wf_delegation', 'read', '委托详情'],
  [44, 'wf_task', 'read', '审批任务详情'],
  [45, 'wf_action', 'read', '动作详情'],
  [46, 'wf_attachment', 'read', '附件关联详情'],
  [47, 'wf_cc', 'read', '抄送记录详情'],
  [48, 'wf_pause', 'read', '异常时段详情'],
  [49, 'wf_execution', 'read', '执行项详情'],
  [50, 'wf_instance', 'remind', '催办审批'],
  [51, 'wf_version', 'editor', '编辑器聚合读取'],
  [52, 'wf_instance', 'list_me', '我的申请列表'],
  [53, 'wf_delegation', 'sm1008-1-a03', '撤销委托（补口）'],
  [54, 'wf_cc', 'list_me', '本人抄送列表（补口）'],
  [55, 'wf_cc', 'read_mark', '抄送标记已读（补口）'],
  [56, 'wf_instance', 'list_by_object', '按原单查审批（补口）'],
]

export function wfPerm(apiNo: number): string {
  return `api.10.${String(apiNo).padStart(3, '0')}`
}

export function wfApiId(apiNo: number): string {
  return `API-10-${String(apiNo).padStart(3, '0')}`
}

export const WF_PERMISSIONS: WfPermissionItem[] = RAW_PERMISSIONS.map(([apiNo, resource, action, label]) => ({
  apiNo,
  apiId: wfApiId(apiNo),
  code: wfPerm(apiNo),
  resource,
  action,
  label,
}))

export const WF_PERMISSION_CODE_SET: ReadonlySet<string> = new Set(WF_PERMISSIONS.map((p) => p.code))

export interface Module10PageDef {
  uiCode: string
  title: string
  shortTitle: string
  path: string
  routeName: string
  description: string
  permission?: string
  anyPermissions: string[]
  boundApis: number[]
  supplementaryApis: number[]
}

export const MODULE10_PAGES: Module10PageDef[] = [
  {
    uiCode: 'UI-10-01',
    title: '流程模板与编排',
    shortTitle: '模板与编排',
    path: '/approval/templates',
    routeName: 'WfTemplates',
    description: '模板登记、版本编排、节点连线校验、启停与版本紧停/停用/恢复',
    anyPermissions: [wfPerm(22), wfPerm(1), wfPerm(2), wfPerm(15), wfPerm(17)],
    boundApis: [22, 36, 1, 23, 37, 24, 38, 25, 39, 2, 15, 16, 17, 18, 19, 51],
    supplementaryApis: [],
  },
  {
    uiCode: 'UI-10-02',
    title: '模拟路径与发布',
    shortTitle: '模拟与发布',
    path: '/approval/simulation',
    routeName: 'WfSimulation',
    description: '样本试算、路径轨迹、模拟历史与独立复核发布（职责分离）',
    anyPermissions: [wfPerm(3), wfPerm(4), wfPerm(26)],
    boundApis: [26, 40, 3, 4],
    supplementaryApis: [],
  },
  {
    uiCode: 'UI-10-03',
    title: '发起审批',
    shortTitle: '发起审批',
    path: '/approval/launch',
    routeName: 'WfLaunch',
    description: '路径预览、原单快照绑定提交、表单校验与来源版本守卫',
    anyPermissions: [wfPerm(6), wfPerm(5)],
    boundApis: [5, 6],
    supplementaryApis: [],
  },
  {
    uiCode: 'UI-10-04',
    title: '我的申请与补正',
    shortTitle: '我的申请',
    path: '/approval/mine',
    routeName: 'WfMine',
    description: '申请进度、轮次详情、撤回、补正重提及主管恢复/终止',
    anyPermissions: [wfPerm(52), wfPerm(27)],
    boundApis: [27, 41, 28, 42, 10, 11, 35, 20, 21, 52],
    supplementaryApis: [],
  },
  {
    uiCode: 'UI-10-05',
    title: '待办审批与决定',
    shortTitle: '待办审批',
    path: '/approval/tasks',
    routeName: 'WfTasks',
    description: '待办任务、同意/驳回/退补、转交/加签、催办与附件只读关联',
    anyPermissions: [wfPerm(14), wfPerm(30)],
    boundApis: [14, 30, 44, 32, 46, 7, 8, 50],
    supplementaryApis: [],
  },
  {
    uiCode: 'UI-10-06',
    title: '限时委托',
    shortTitle: '限时委托',
    path: '/approval/delegations',
    routeName: 'WfDelegations',
    description: '创建委托、我发出/我受托双视角、派生有效期与提前撤销',
    anyPermissions: [wfPerm(29), wfPerm(9), wfPerm(53)],
    boundApis: [29, 43, 9],
    supplementaryApis: [53],
  },
  {
    uiCode: 'UI-10-07',
    title: '抄送与审批追踪',
    shortTitle: '抄送与追踪',
    path: '/approval/cc',
    routeName: 'WfCcTracking',
    description: '我的抄送、已读标记、动作时间线、异常时段与原单进度追踪',
    anyPermissions: [wfPerm(54), wfPerm(33), wfPerm(31), wfPerm(34), wfPerm(56)],
    boundApis: [33, 47, 31, 45, 34, 48],
    supplementaryApis: [54, 55, 56],
  },
  {
    uiCode: 'UI-10-08',
    title: '批准后执行核实',
    shortTitle: '执行核实',
    path: '/approval/executions',
    routeName: 'WfExecutions',
    description: '批后执行项台账、失败重试、结果未知凭据核实与幂等执行键',
    anyPermissions: [wfPerm(35), wfPerm(12), wfPerm(13)],
    boundApis: [35, 49, 12, 13],
    supplementaryApis: [],
  },
]

export interface EnumMeta {
  label: string
  type: 'success' | 'warning' | 'info' | 'primary' | 'danger'
}

export function metaOf(map: Record<string, EnumMeta>, value: unknown): EnumMeta {
  const key = String(value ?? '').trim()
  return map[key] || { label: key || '未知', type: 'info' }
}

export const WF_NODE_KINDS = ['start', 'end', 'approve', 'condition', 'parallel', 'join', 'handle', 'cc'] as const
export type WfNodeKind = (typeof WF_NODE_KINDS)[number]

export const WF_NODE_KIND_LABELS: Record<string, string> = {
  start: '开始',
  end: '结束',
  approve: '审批',
  condition: '条件分支',
  parallel: '并行网关',
  join: '汇合网关',
  handle: '办理节点',
  cc: '抄送节点',
}

export const WF_VOTE_MODES = ['sequential', 'all', 'any'] as const
export type WfVoteMode = (typeof WF_VOTE_MODES)[number]

export const WF_VOTE_MODE_LABELS: Record<string, string> = {
  sequential: '串签（依次）',
  all: '会签（全员通过）',
  any: '或签（任一通过）',
}

export const WF_VERSION_STATE_META: Record<string, EnumMeta> = {
  draft: { label: '草稿', type: 'info' },
  published: { label: '已发布', type: 'success' },
  paused: { label: '紧急暂停', type: 'warning' },
  disabled: { label: '已停用', type: 'danger' },
}

export const WF_INSTANCE_STATE_META: Record<string, EnumMeta> = {
  draft: { label: '草稿', type: 'info' },
  processing: { label: '审批中', type: 'primary' },
  return: { label: '待补正', type: 'warning' },
  paused: { label: '已挂起', type: 'warning' },
  approved: { label: '已通过', type: 'success' },
  rejected: { label: '已驳回', type: 'danger' },
  withdrawn: { label: '已撤回', type: 'info' },
  terminated: { label: '已终止', type: 'danger' },
}

export const WF_STEP_STATE_META: Record<string, EnumMeta> = {
  pending: { label: '待激活', type: 'info' },
  processing: { label: '审批中', type: 'primary' },
  approved: { label: '已通过', type: 'success' },
  rejected: { label: '已驳回', type: 'danger' },
  invalid: { label: '已失效', type: 'info' },
}

export const WF_TASK_STATE_META: Record<string, EnumMeta> = {
  pending: { label: '待办理', type: 'primary' },
  done: { label: '已办理', type: 'success' },
  transferred: { label: '已转交', type: 'warning' },
  invalid: { label: '已失效', type: 'info' },
}

export const WF_TASK_KIND_LABELS: Record<string, string> = {
  vote: '审批表决',
  handle: '业务办理',
  add_sign: '加签办理',
}

export const WF_EXECUTION_STATE_META: Record<string, EnumMeta> = {
  pending: { label: '待执行', type: 'info' },
  running: { label: '执行中', type: 'primary' },
  success: { label: '执行成功', type: 'success' },
  failed: { label: '执行失败', type: 'danger' },
  unknown: { label: '结果待核实', type: 'warning' },
}

export const WF_DELEGATION_VALIDITY_META: Record<string, EnumMeta> = {
  planned: { label: '待生效', type: 'info' },
  active: { label: '生效中', type: 'success' },
  expired: { label: '已到期', type: 'info' },
  revoked: { label: '已撤销', type: 'danger' },
}

export const WF_PAUSE_KIND_LABELS: Record<string, string> = {
  supplement: '补正等待',
  no_approver: '无人可审',
  version_paused: '版本紧停',
  fault: '系统故障',
  system_fault: '系统故障',
}

export const WF_DECISION_LABELS: Record<string, string> = {
  approve: '同意',
  reject: '驳回',
  return: '退回补正',
}

export const WF_ROUTE_MODE_LABELS: Record<string, string> = {
  transfer: '转交',
  add_sign: '加签',
}

export const WF_ACTION_LABELS: Record<string, string> = {
  'sm1006-1-a01': '提交送审',
  'sm1006-1-a02': '退回补正',
  'sm1006-1-a03': '补正重提',
  'sm1006-1-a04': '实例挂起',
  'sm1006-1-a05': '恢复审批',
  'sm1006-1-a06': '审批通过',
  'sm1006-1-a07': '审批驳回',
  'sm1006-1-a08': '撤回申请',
  'sm1006-1-a09': '补正中撤回',
  'sm1006-1-a10': '挂起中撤回',
  'sm1006-1-a11': '终止实例',
  'sm1006-1-a12': '终止（补正中）',
  'sm1006-1-a13': '终止（挂起中）',
  'sm1007-1-a02': '节点通过',
  'sm1007-1-a03': '节点驳回',
  'sm1009-1-a01': '办理完成',
  'sm1009-1-a02': '转交任务',
  'sm1009-1-a03': '任务失效',
  add_sign: '加签任务',
  withdraw: '撤回',
  supplement: '补正提交',
  return: '退回补正',
  reject: '驳回',
  approve: '同意',
  remind: '催办',
}

export interface SmEdgeDef {
  code: string
  name: string
  from: string
  to: string
  apiNos: number[]
  persistent: boolean
  actorHint: string
}

export interface SmGroupDef {
  id: string
  tableField: string
  title: string
  persistent: boolean
  edges: SmEdgeDef[]
}

export const SM_CATALOG: SmGroupDef[] = [
  {
    id: 'SM1001-1',
    tableField: 'wf_template.active',
    title: '模板启停',
    persistent: true,
    edges: [
      { code: 'SM1001-1-A01', name: '停用', from: 'true', to: 'false', apiNos: [15], persistent: true, actorHint: '流程主管' },
      { code: 'SM1001-1-A02', name: '恢复', from: 'false', to: 'true', apiNos: [16], persistent: true, actorHint: '流程主管' },
    ],
  },
  {
    id: 'SM1002-1',
    tableField: 'wf_version.state',
    title: '流程版本',
    persistent: true,
    edges: [
      { code: 'SM1002-1-A01', name: '发布', from: 'draft', to: 'published', apiNos: [4], persistent: true, actorHint: '独立复核人' },
      { code: 'SM1002-1-A02', name: '紧急暂停', from: 'published', to: 'paused', apiNos: [17], persistent: true, actorHint: '流程主管' },
      { code: 'SM1002-1-A03', name: '停用', from: 'published', to: 'disabled', apiNos: [18], persistent: true, actorHint: '流程主管' },
      { code: 'SM1002-1-A04', name: '停用', from: 'paused', to: 'disabled', apiNos: [18], persistent: true, actorHint: '流程主管（同源路由）' },
      { code: 'SM1002-1-A05', name: '恢复', from: 'paused', to: 'published', apiNos: [19], persistent: true, actorHint: '流程主管' },
    ],
  },
  {
    id: 'SM1006-1',
    tableField: 'wf_instance.state',
    title: '审批实例',
    persistent: true,
    edges: [
      { code: 'SM1006-1-A01', name: '送审', from: 'draft', to: 'processing', apiNos: [6], persistent: true, actorHint: '申请人' },
      { code: 'SM1006-1-A02', name: '退补', from: 'processing', to: 'return', apiNos: [7], persistent: true, actorHint: '审批人' },
      { code: 'SM1006-1-A03', name: '补交', from: 'return', to: 'processing', apiNos: [11], persistent: true, actorHint: '申请人' },
      { code: 'SM1006-1-A04', name: '挂起', from: 'processing', to: 'paused', apiNos: [], persistent: true, actorHint: '审批服务内部（无人可审/紧停）' },
      { code: 'SM1006-1-A05', name: '恢复', from: 'paused', to: 'processing', apiNos: [20], persistent: true, actorHint: '流程主管' },
      { code: 'SM1006-1-A06', name: '通过', from: 'processing', to: 'approved', apiNos: [], persistent: true, actorHint: '末个有效同意内部触发（007）' },
      { code: 'SM1006-1-A07', name: '驳回', from: 'processing', to: 'rejected', apiNos: [], persistent: true, actorHint: '审批人否决内部触发（007）' },
      { code: 'SM1006-1-A08', name: '撤回', from: 'processing', to: 'withdrawn', apiNos: [10], persistent: true, actorHint: '申请人本人' },
      { code: 'SM1006-1-A09', name: '撤回', from: 'return', to: 'withdrawn', apiNos: [10], persistent: true, actorHint: '申请人本人' },
      { code: 'SM1006-1-A10', name: '撤回', from: 'paused', to: 'withdrawn', apiNos: [10], persistent: true, actorHint: '申请人本人' },
      { code: 'SM1006-1-A11', name: '终止', from: 'processing', to: 'terminated', apiNos: [21], persistent: true, actorHint: '流程主管' },
      { code: 'SM1006-1-A12', name: '终止', from: 'return', to: 'terminated', apiNos: [21], persistent: true, actorHint: '流程主管' },
      { code: 'SM1006-1-A13', name: '终止', from: 'paused', to: 'terminated', apiNos: [21], persistent: true, actorHint: '流程主管' },
    ],
  },
  {
    id: 'SM1007-1',
    tableField: 'wf_step.state',
    title: '审批节点轮次',
    persistent: true,
    edges: [
      { code: 'SM1007-1-A01', name: '激活', from: 'pending', to: 'processing', apiNos: [], persistent: true, actorHint: '审批服务内部' },
      { code: 'SM1007-1-A02', name: '通过', from: 'processing', to: 'approved', apiNos: [], persistent: true, actorHint: '审批服务内部' },
      { code: 'SM1007-1-A03', name: '拒绝', from: 'processing', to: 'rejected', apiNos: [], persistent: true, actorHint: '审批服务内部' },
      { code: 'SM1007-1-A04', name: '失效', from: 'pending', to: 'invalid', apiNos: [], persistent: true, actorHint: '审批服务内部' },
      { code: 'SM1007-1-A05', name: '失效', from: 'processing', to: 'invalid', apiNos: [], persistent: true, actorHint: '审批服务内部' },
    ],
  },
  {
    id: 'SM1008-1',
    tableField: 'wf_delegation.validity',
    title: '限时委托（派生）',
    persistent: false,
    edges: [
      { code: 'SM1008-1-A01', name: '生效', from: 'planned', to: 'active', apiNos: [], persistent: false, actorHint: '派生判定（到达开始时间）' },
      { code: 'SM1008-1-A02', name: '到期', from: 'active', to: 'expired', apiNos: [], persistent: false, actorHint: '派生判定（到达截止时间）' },
      { code: 'SM1008-1-A03', name: '撤销', from: 'planned', to: 'revoked', apiNos: [53], persistent: true, actorHint: '委托人本人' },
      { code: 'SM1008-1-A04', name: '撤销', from: 'active', to: 'revoked', apiNos: [53], persistent: false, actorHint: '委托人本人（同源路由）' },
    ],
  },
  {
    id: 'SM1009-1',
    tableField: 'wf_task.state',
    title: '审批任务',
    persistent: true,
    edges: [
      { code: 'SM1009-1-A01', name: '办理', from: 'pending', to: 'done', apiNos: [7], persistent: true, actorHint: '实际处理人' },
      { code: 'SM1009-1-A02', name: '转交', from: 'pending', to: 'transferred', apiNos: [8], persistent: true, actorHint: '当前办理人/主管' },
      { code: 'SM1009-1-A03', name: '失效', from: 'pending', to: 'invalid', apiNos: [], persistent: true, actorHint: '审批服务内部（或签他人先决/节点关闭）' },
    ],
  },
  {
    id: 'SM1012-1',
    tableField: 'wf_cc.read_state',
    title: '抄送已读（派生）',
    persistent: false,
    edges: [
      { code: 'SM1012-1-A01', name: '查看', from: 'unread', to: 'read', apiNos: [55], persistent: true, actorHint: '接收人本人' },
    ],
  },
  {
    id: 'SM1014-1',
    tableField: 'wf_execution.state',
    title: '批后执行',
    persistent: true,
    edges: [
      { code: 'SM1014-1-A01', name: '领取办理', from: 'pending', to: 'running', apiNos: [], persistent: true, actorHint: '批后执行器内部' },
      { code: 'SM1014-1-A02', name: '重试', from: 'failed', to: 'running', apiNos: [13], persistent: true, actorHint: '原模块经办人' },
      { code: 'SM1014-1-A03', name: '验实成功', from: 'running', to: 'success', apiNos: [], persistent: true, actorHint: '执行器或 API-10-012 核实' },
      { code: 'SM1014-1-A04', name: '核实验实', from: 'unknown', to: 'success', apiNos: [12], persistent: true, actorHint: '原模块复核人' },
      { code: 'SM1014-1-A05', name: '确认失败', from: 'running', to: 'failed', apiNos: [], persistent: true, actorHint: '批后执行器内部' },
      { code: 'SM1014-1-A06', name: '核实失败', from: 'unknown', to: 'failed', apiNos: [12], persistent: true, actorHint: '复核人确认未办理' },
      { code: 'SM1014-1-A07', name: '结果不明', from: 'running', to: 'unknown', apiNos: [], persistent: true, actorHint: '批后执行器内部' },
    ],
  },
]

export function findSmEdge(actionCode: string | null | undefined): SmEdgeDef | undefined {
  if (!actionCode) return undefined
  const code = actionCode.toUpperCase()
  for (const g of SM_CATALOG) {
    const hit = g.edges.find((e) => e.code === code)
    if (hit) return hit
  }
  return undefined
}

export interface ApprovalResourceSpec {
  resource: string
  canonicalAction: string
  allowedActions: string[]
  snapshotFields: string[]
  hasVerifier: boolean
  flow: string
  snapshotSupported: boolean
  label: string
}

// 快照支持集合严格对应 crates/iam/src/binding.rs snapshot_for 的 17 个匹配分支；其余 9 个资源提交时后端返回 422 10_006_SOURCE_CHANGED
const SNAPSHOT_SUPPORTED: ReadonlySet<string> = new Set([
  'ct_version', 'ct_change', 'svc_charge', 'kb_revision', 'ai_version', 'ai_operation', 'ai_egress',
  'ct_contract', 'svc_ticket', 'fin_period', 'fin_adjustment', 'fin_refund', 'fin_allocation',
  'fin_bill_request', 'fin_statement', 'crm_quote', 'sys_setting',
])

const RAW_APPROVAL_SPECS: Array<[string, string, string[], string[] | 'legacy', boolean, string, string]> = [
  ['ct_version', 'sm0303-1-a03', ['sm0303-1-a01', 'sm0303-1-a02', 'sm0303-1-a03', 'sm0303-1-a04', 'sm0303-1-a05', 'sm0303-1-a06', 'sm0303-1-a07'], ['fixed_amount', 'net_amount', 'tax', 'discount', 'parties', 'payment_terms'], true, '批后异步执行', '合同版本'],
  ['ct_change', 'sm0308-1-a03', ['sm0308-1-a01', 'sm0308-1-a03', 'sm0308-1-a04', 'sm0308-1-a05', 'sm0308-1-a06'], ['delta', 'kind', 'old_id', 'new_id', 'impact'], true, '批后异步执行', '合同变更'],
  ['svc_charge', 'sm0517-1-a02', ['sm0517-1-a02', 'sm0517-1-a01'], ['amount', 'scope', 'ticket_id', 'line_id'], true, '批后异步执行', '工单收费'],
  ['kb_revision', 'sm1101-1-a01', ['sm1101-1-a01'], ['entry_id', 'title', 'body'], false, '本地原子落库', '知识修订'],
  ['ai_version', 'sm1202-1-a01', ['sm1202-1-a01'], ['agent_id', 'instructions', 'policy'], false, '本地原子落库', '智能体版本'],
  ['ai_operation', 'sm1214-1-a01', ['sm1214-1-a01'], ['call_id', 'tool_id', 'request_key'], false, '本地原子落库', '智能体操作'],
  ['ai_egress', 'ai_egress.grant', ['ai_egress.grant'], ['connection_id', 'purpose', 'data_class', 'fields'], false, '本地原子落库', '外发授权'],
  ['ct_contract', 'sm0302-3-a01', ['sm0302-1-a01', 'sm0302-1-a02', 'sm0302-1-a03', 'sm0302-1-a04', 'sm0302-2-a01', 'sm0302-2-a02', 'sm0302-2-a03', 'sm0302-2-a04', 'sm0302-2-a05', 'sm0302-2-a06', 'sm0302-3-a01', 'sm0302-3-a02', 'sm0302-3-a03', 'sm0302-3-a04', 'sm0302-3-a05', 'sm0302-3-a06', 'sm0302-3-a07'], 'legacy', false, '本地原子落库', '合同签订/用印'],
  ['svc_ticket', 'sm0505-1-priority', ['sm0505-1-priority'], 'legacy', false, '本地原子落库', '服务工单优先级'],
  ['fin_period', 'sm0601-1-a01', ['sm0601-1-a01'], 'legacy', false, '本地原子落库', '财务期间'],
  ['fin_adjustment', 'create', ['create'], 'legacy', false, '本地原子落库', '调整应收'],
  ['fin_refund', 'create', ['create', 'reverse', 'cross_contract', 'sm0615-1-a01', 'sm0615-1-a04', 'sm0615-1-a06', 'sm0615-1-a07', 'sm0615-1-a08'], 'legacy', false, '本地原子落库', '退款申请'],
  ['fin_allocation', 'reverse', ['reverse', 'cross_contract'], 'legacy', false, '本地原子落库', '核销调整'],
  ['fin_bill_request', 'create', ['create', 'sm0617-1-a01', 'sm0617-1-a02', 'sm0617-1-a03', 'sm0617-1-a04', 'sm0617-1-a05', 'sm0617-1-a06'], 'legacy', false, '本地原子落库', '开票申请'],
  ['fin_statement', 'sm0621-1-a01', ['sm0621-1-a01', 'sm0621-1-a02', 'sm0621-1-a03', 'sm0621-1-a04', 'sm0621-1-a05', 'sm0621-1-a06', 'sm0621-1-a07'], 'legacy', false, '本地原子落库', '对账单'],
  ['iam_role', 'org_position.config_roles', ['org_position.config_roles'], 'legacy', false, '本地原子落库', '岗位角色配置'],
  ['iam_binding', 'iam_account.binding', ['iam_account.binding'], 'legacy', false, '本地原子落库', '角色绑定'],
  ['iam_rule', 'iam_rule.create', ['iam_rule.create'], 'legacy', false, '本地原子落库', '权限规则'],
  ['sys_setting', 'publish', ['publish'], 'legacy', false, '本地原子落库', '系统参数发布'],
  ['crm_quote', 'sm0228-1-a03', ['sm0228-1-a03'], 'legacy', false, '本地原子落库', 'CRM 报价'],
  ['pm_project', 'sm0401-1-a05', ['sm0401-1-a05', 'sm0401-1-a07'], 'legacy', false, '本地原子落库', '项目立项'],
  ['pm_milestone', 'sm0405-1-a02', ['sm0405-1-a02', 'sm0405-1-a03'], 'legacy', false, '本地原子落库', '里程碑'],
  ['pm_requirement', 'sm0406-1-a01', ['sm0406-1-a01'], 'legacy', false, '本地原子落库', '需求基线'],
  ['pm_change', 'sm0411-1-a01', ['sm0411-1-a01', 'sm0411-1-a02', 'sm0411-1-a03', 'sm0411-1-a04', 'sm0411-1-a05', 'sm0411-1-a07'], 'legacy', false, '本地原子落库', '项目变更'],
  ['pm_deployment', 'sm0413-1-a01', ['sm0413-1-a01'], 'legacy', false, '本地原子落库', '发布部署'],
  ['pm_acceptance', 'sm0415-1-a03', ['sm0415-1-a03'], 'legacy', false, '本地原子落库', '验收确认'],
]

export const APPROVAL_RESOURCE_SPECS: ApprovalResourceSpec[] = RAW_APPROVAL_SPECS.map(
  ([resource, canonicalAction, allowedActions, snap, hasVerifier, flow, label]) => ({
    resource,
    canonicalAction,
    allowedActions,
    snapshotFields: snap === 'legacy' ? [] : snap,
    hasVerifier,
    flow,
    snapshotSupported: SNAPSHOT_SUPPORTED.has(resource),
    label: `${label}（${resource}）`,
  }),
)

export function approvalSpecOf(resource: string | null | undefined): ApprovalResourceSpec | undefined {
  if (!resource) return undefined
  return APPROVAL_RESOURCE_SPECS.find((s) => s.resource === resource)
}

export const CONDITION_OPERATORS: Array<{ value: string; label: string }> = [
  { value: 'eq', label: '等于 (eq)' },
  { value: 'ne', label: '不等于 (ne)' },
  { value: 'gt', label: '大于 (gt)' },
  { value: 'gte', label: '大于等于 (gte)' },
  { value: 'lt', label: '小于 (lt)' },
  { value: 'lte', label: '小于等于 (lte)' },
]

// 关键字段闭集用于补正差异提示（与服务端 ApprovalBindingSpec.required_snapshot_fields 叠加，最终以后端裁决为准）
export const CRITICAL_SUPPLEMENT_FIELDS: string[] = Array.from(
  new Set(
    APPROVAL_RESOURCE_SPECS.flatMap((s) => s.snapshotFields).concat([
      'amount', 'fixed_amount', 'net_amount', 'tax', 'discount', 'entity_id', 'dept_id', 'parties',
      'payment_terms', 'account', 'bank_account', 'beneficiary', 'currency', 'scope', 'ticket_id',
      'contract_id', 'line_id', 'opportunity_id', 'quota', 'entitlement',
    ]),
  ),
)
