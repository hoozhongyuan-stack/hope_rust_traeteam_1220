// 模块 12 AI Agent 前端目录与元数据（REQ-12, UI-12-01～09, API-12-001..093）
// 纯常量模块：与 crates/ai/src/defs.rs、service.rs、query.rs、models.rs 及迁移表结构逐项对齐。

export function aiPerm(suffix: string | number): string {
  const raw = String(suffix).trim().replace(/^api\.12\./, '').replace(/^API-12-/, '')
  const num = Number(raw)
  if (!Number.isInteger(num) || num < 1 || num > 999) return `api.12.${raw}`
  return `api.12.${String(num).padStart(3, '0')}`
}

export function aiApiId(suffix: string | number): string {
  return aiPerm(suffix).replace('api.12.', 'API-12-').toUpperCase()
}

export interface AiAdminPageDef {
  uiCode: string
  title: string
  shortTitle: string
  path: string
  anyPermissions: string[]
  summary: string
}

// 模块 12 正式页面共 9 个：7 个 PC 后台页（01..04、07..09）+ 2 个官网/客户中心页（05、06 在 apps/web）。
export const AI_ADMIN_PAGES: AiAdminPageDef[] = [
  {
    uiCode: 'UI-12-01',
    title: '模型与外传许可管理',
    shortTitle: '模型与外传许可',
    path: '/ai/models',
    anyPermissions: ['api.12.051', 'api.12.055'],
    summary: '登记模型连接配置，启停模型，审批登记外发许可并跟踪派生有效期与撤销。',
  },
  {
    uiCode: 'UI-12-02',
    title: '智能体编排与投放',
    shortTitle: '智能体与投放',
    path: '/ai/agents',
    anyPermissions: ['api.12.050', 'api.12.052'],
    summary: '智能体档案、版本指令/策略/知识与工具绑定编排、试运行、提审发布门禁与三端渠道投放。',
  },
  {
    uiCode: 'UI-12-03',
    title: '工具版本与权限',
    shortTitle: '工具与权限',
    path: '/ai/tools',
    anyPermissions: ['api.12.056', 'api.12.050'],
    summary: '受控工具登记、硬禁拦截、绑定范围与参数 schema 只读查看、启停生命周期。',
  },
  {
    uiCode: 'UI-12-04',
    title: '调用额度与消耗',
    shortTitle: '额度与消耗',
    path: '/ai/quotas',
    anyPermissions: ['api.12.064', 'api.12.060'],
    summary: '额度上限与预警比例、预算卡勾稽、预占冻结台账、模型调用明细与结果未知核查。',
  },
  {
    uiCode: 'UI-12-07',
    title: '员工智能工作区',
    shortTitle: '员工智能工作区',
    path: '/ai/workspace',
    anyPermissions: ['api.12.023', 'api.12.024', 'api.12.087'],
    summary: '员工专属会话问答、SSE 增量与断线补拉、按消息引用追踪、业务上下文带入与我的操作入口。',
  },
  {
    uiCode: 'UI-12-08',
    title: '智能操作确认与结果',
    shortTitle: '操作确认与结果',
    path: '/ai/operations',
    anyPermissions: ['api.12.080', 'api.12.092'],
    summary: '受控变更预览、对象逐项前后值对比、本人明确确认执行、部分成功失败项重试与结果未知保护。',
  },
  {
    uiCode: 'UI-12-09',
    title: '人工接管与会话复核',
    shortTitle: '人工接管与复核',
    path: '/ai/review',
    anyPermissions: ['api.12.091', 'api.12.066'],
    summary: '待接管队列、坐席接单发言与交回机器人、会话复核质检与评价反馈办结。',
  },
]

export interface AiRecordDef {
  resource: string
  tableNo: string
  listApi: string
  detailApi: string
  listPerm: string
  detailPerm: string
  // 仅列后端 query.rs 已验证不会触发 SQL 列不存在的过滤参数；其余筛选一律在已授权结果页内客户端过滤。
  safeServerParams: readonly string[]
  label: string
}

export const AI_RECORD_DEFS: Record<string, AiRecordDef> = {
  'ai-agent': { resource: 'ai-agent', tableNo: '12.02', listApi: 'API-12-050', detailApi: 'API-12-068', listPerm: 'api.12.050', detailPerm: 'api.12.068', safeServerParams: [], label: '智能体' },
  'ai-model': { resource: 'ai-model', tableNo: '12.01', listApi: 'API-12-051', detailApi: 'API-12-069', listPerm: 'api.12.051', detailPerm: 'api.12.069', safeServerParams: [], label: '模型配置' },
  'ai-version': { resource: 'ai-version', tableNo: '12.03', listApi: 'API-12-052', detailApi: 'API-12-070', listPerm: 'api.12.052', detailPerm: 'api.12.070', safeServerParams: ['agent_id'], label: '智能体版本' },
  'ai-channel': { resource: 'ai-channel', tableNo: '12.04', listApi: 'API-12-053', detailApi: 'API-12-071', listPerm: 'api.12.053', detailPerm: 'api.12.071', safeServerParams: ['version_id'], label: '投放渠道' },
  'ai-knowledge': { resource: 'ai-knowledge', tableNo: '12.05', listApi: 'API-12-054', detailApi: 'API-12-072', listPerm: 'api.12.054', detailPerm: 'api.12.072', safeServerParams: ['version_id'], label: '知识绑定' },
  'ai-egress': { resource: 'ai-egress', tableNo: '12.06', listApi: 'API-12-055', detailApi: 'API-12-073', listPerm: 'api.12.055', detailPerm: 'api.12.073', safeServerParams: ['connection_id'], label: '外传许可' },
  'ai-tool': { resource: 'ai-tool', tableNo: '12.07', listApi: 'API-12-056', detailApi: 'API-12-074', listPerm: 'api.12.056', detailPerm: 'api.12.074', safeServerParams: [], label: '工具定义' },
  'ai-tool-scope': { resource: 'ai-tool-scope', tableNo: '12.08', listApi: 'API-12-057', detailApi: 'API-12-075', listPerm: 'api.12.057', detailPerm: 'api.12.075', safeServerParams: ['version_id'], label: '工具版本绑定' },
  'ai-conversation': { resource: 'ai-conversation', tableNo: '12.09', listApi: 'API-12-058', detailApi: 'API-12-076', listPerm: 'api.12.058', detailPerm: 'api.12.076', safeServerParams: ['state'], label: 'AI 会话' },
  'ai-message': { resource: 'ai-message', tableNo: '12.10', listApi: 'API-12-059', detailApi: 'API-12-077', listPerm: 'api.12.059', detailPerm: 'api.12.077', safeServerParams: ['conversation_id'], label: 'AI 消息' },
  'ai-call': { resource: 'ai-call', tableNo: '12.11', listApi: 'API-12-060', detailApi: 'API-12-078', listPerm: 'api.12.060', detailPerm: 'api.12.078', safeServerParams: ['state'], label: '模型调用' },
  'ai-citation': { resource: 'ai-citation', tableNo: '12.12', listApi: 'API-12-061', detailApi: 'API-12-079', listPerm: 'api.12.061', detailPerm: 'api.12.079', safeServerParams: ['call_id', 'chunk_id', 'message_id'], label: '引用记录' },
  'ai-operation': { resource: 'ai-operation', tableNo: '12.14', listApi: 'API-12-062', detailApi: 'API-12-080', listPerm: 'api.12.062', detailPerm: 'api.12.080', safeServerParams: ['state'], label: '操作单' },
  'ai-operation-item': { resource: 'ai-operation-item', tableNo: '12.15', listApi: 'API-12-063', detailApi: 'API-12-081', listPerm: 'api.12.063', detailPerm: 'api.12.081', safeServerParams: ['operation_id'], label: '操作明细项' },
  'ai-quota': { resource: 'ai-quota', tableNo: '12.16', listApi: 'API-12-064', detailApi: 'API-12-082', listPerm: 'api.12.064', detailPerm: 'api.12.082', safeServerParams: [], label: '额度配置' },
  'ai-quota-hold': { resource: 'ai-quota-hold', tableNo: '12.17', listApi: 'API-12-065', detailApi: 'API-12-083', listPerm: 'api.12.065', detailPerm: 'api.12.083', safeServerParams: ['quota_id'], label: '额度预占' },
  'ai-handoff': { resource: 'ai-handoff', tableNo: '12.18', listApi: 'API-12-066', detailApi: 'API-12-084', listPerm: 'api.12.066', detailPerm: 'api.12.084', safeServerParams: ['conversation_id', 'progress'], label: '人工接管' },
  'ai-feedback': { resource: 'ai-feedback', tableNo: '12.19', listApi: 'API-12-067', detailApi: 'API-12-085', listPerm: 'api.12.067', detailPerm: 'api.12.085', safeServerParams: [], label: '评价反馈' },
}

export const TOOL_MODES = [
  { value: 'query', label: 'query · 查询', desc: '只读查询，不产生业务变更，可直接返回' },
  { value: 'draft', label: 'draft · 草稿', desc: '生成草稿供人工确认，不直接改写生效原单' },
  { value: 'confirm', label: 'confirm · 人工确认后执行', desc: '必须生成预览并经本人勾选 confirmed=true 后执行' },
  { value: 'approve', label: 'approve · 审批通过后执行', desc: '确认后提交工作流审批，审批通过后执行' },
] as const

export const TOOL_SPEC_FIELD_TYPES = [
  { value: 'string', label: '文本 string' },
  { value: 'integer', label: '整数 integer' },
  { value: 'number', label: '小数 decimal' },
  { value: 'boolean', label: '布尔 boolean' },
  { value: 'array', label: '数组 array' },
  { value: 'object', label: '对象 object' },
] as const

// 与 crates/ai/src/defs.rs REGISTERED_METHODS 完全一致（19 个注册安全方法）。
export const REGISTERED_TOOL_METHODS: readonly string[] = [
  'ticket.note.update',
  'ticket.note.draft',
  'svc.ticket.note.update',
  'svc.ticket.note.draft',
  'crm.customer.note.update',
  'crm.customer.note.draft',
  'crm.follow.note.update',
  'crm.follow.note.draft',
  'crm.lead.note.update',
  'crm.lead.note.draft',
  'crm.opportunity.note.update',
  'crm.opportunity.note.draft',
  'crm.contact.note.update',
  'crm.contact.note.draft',
  'crm.intent.note.update',
  'crm.intent.note.draft',
  'ct.contract.note.draft',
  'kb.entry.draft',
  'knowledge.entry.draft',
]

// 与 crates/ai/src/defs.rs HARD_FORBIDDEN_TOKENS 完全一致。
export const HARD_FORBIDDEN_TOKENS: readonly string[] = [
  'approve', 'approval.decide', 'wf.decide', 'grant', 'permission.grant', 'role.assign',
  'assign_role', 'transfer', 'change_owner', 'owner.change', 'win', 'deal.confirm',
  'opportunity.win', 'contract.amount', 'change_amount', 'amount.update', 'refund',
  'payment', 'payout', 'transfer_money', 'charge', 'writeoff', 'settle', 'commission',
  'bonus.pay', 'ticket.close', 'close_ticket', 'delete.voucher', 'voucher.delete',
  'voucher.reverse', 'ledger.delete', 'withdraw', 'self_approve', 'self_grant',
]

export const HARD_FORBIDDEN_SAMPLE_METHODS: readonly string[] = [
  'wf_task.approve',
  'iam.grant_role',
  'crm.customer.transfer',
  'crm.opportunity.win',
  'ct.contract.change_amount',
  'fin.refund.create',
  'fin.payment.create',
  'fin.commission.pay',
  'svc.ticket.close',
  'fin.voucher.delete',
]

export const MODEL_CAPABILITIES = [
  { value: 'chat', label: '对话 chat' },
  { value: 'embedding', label: '向量化 embedding' },
  { value: 'rerank', label: '重排 rerank' },
] as const

export const EGRESS_PURPOSES = [
  { value: 'inference', label: '模型推理 inference' },
  { value: 'embedding', label: '向量化 embedding' },
  { value: 'parse', label: '内容解析 parse' },
] as const

export const EGRESS_DATA_CLASSES = [
  { value: 'public', label: '公开资料 public' },
  { value: 'internal', label: '内部资料 internal' },
  { value: 'customer_confidential', label: '客户受控资料 customer_confidential' },
] as const

export const CHANNEL_TYPES = [
  { value: 'visitor', label: '官网访客入口（visitor）' },
  { value: 'portal', label: '客户中心入口（portal）' },
  { value: 'staff', label: '员工专用入口（staff）' },
] as const

export const QUOTA_UNITS = [
  { value: 'count', label: '调用次数 count' },
  { value: 'token', label: '令牌数 token' },
  { value: 'currency', label: '费用额度 currency（CNY）' },
] as const

export const QUOTA_SCOPE_HINTS = [
  { prefix: 'global', label: '全局额度（global）' },
  { prefix: 'agent:', label: '按智能体（agent:<id>）' },
  { prefix: 'channel:', label: '按渠道（channel:<id>）' },
  { prefix: 'model:', label: '按模型（model:<id>）' },
  { prefix: 'customer:', label: '按客户企业（customer:<id>）' },
  { prefix: 'visitor:', label: '按访客（visitor:<key>）' },
  { prefix: 'account:', label: '按账号（account:<id>）' },
] as const

// G14 受控上下文映射（与 chat.rs resource_columns 完全一致；未登记 resource 一律禁用）。
export const G14_RESOURCES: Array<{ value: string; label: string; fields: Array<{ key: string; label: string }> }> = [
  {
    value: 'crm_customer', label: '客户档案 crm_customer',
    fields: [
      { key: 'name', label: '客户名称' }, { key: 'lifecycle', label: '生命周期' },
      { key: 'owner_id', label: '负责人标识' }, { key: 'grade', label: '客户等级' },
      { key: 'risk', label: '风险等级' }, { key: 'cooperation', label: '合作状态' },
      { key: 'service_state', label: '服务状态' }, { key: 'profile', label: '客户画像摘要' },
      { key: 'demand', label: '需求摘要' }, { key: 'region', label: '所在地区' },
      { key: 'industry', label: '所属行业' },
    ],
  },
  {
    value: 'crm_opportunity', label: '商机 crm_opportunity',
    fields: [
      { key: 'code', label: '商机编号' }, { key: 'name', label: '商机名称' },
      { key: 'state', label: '商机状态' }, { key: 'expected', label: '预计金额' },
      { key: 'probability', label: '赢单概率' }, { key: 'close_on', label: '预计成交日' },
      { key: 'owner_id', label: '负责人标识' }, { key: 'customer_id', label: '客户标识' },
      { key: 'stage_id', label: '阶段标识' }, { key: 'remark', label: '跟进备注' },
    ],
  },
  {
    value: 'crm_lead', label: '线索 crm_lead',
    fields: [
      { key: 'code', label: '线索编号' }, { key: 'title', label: '线索标题' },
      { key: 'status', label: '线索状态' }, { key: 'company', label: '企业名称' },
      { key: 'region', label: '所在地区' }, { key: 'industry', label: '所属行业' },
      { key: 'demand', label: '需求摘要' }, { key: 'budget_low', label: '预算下限' },
      { key: 'budget_high', label: '预算上限' }, { key: 'owner_id', label: '负责人标识' },
    ],
  },
  {
    value: 'ct_contract', label: '合同 ct_contract',
    fields: [
      { key: 'contract_no', label: '合同编号' }, { key: 'name', label: '合同名称' },
      { key: 'state', label: '合同状态' }, { key: 'total_amount', label: '合同金额' },
      { key: 'customer_id', label: '客户标识' }, { key: 'start_on', label: '开始日期' },
      { key: 'end_on', label: '到期日期' },
    ],
  },
  {
    value: 'svc_ticket', label: '工单 svc_ticket',
    fields: [
      { key: 'ticket_no', label: '工单编号' }, { key: 'title', label: '工单标题' },
      { key: 'status', label: '工单状态' }, { key: 'priority', label: '优先级' },
      { key: 'customer_id', label: '客户标识' }, { key: 'category_id', label: '分类标识' },
      { key: 'owner_id', label: '负责人标识' }, { key: 'details', label: '问题详情' },
    ],
  },
]

// 007/008 受控业务目标（与 chat.rs target_spec 完全一致）。
export const PREVIEW_TARGET_SPECS: Record<string, { label: string; column: string; columnLabel: string }> = {
  crm_opportunity: { label: '商机 crm_opportunity', column: 'remark', columnLabel: '备注 remark' },
  crm_contact: { label: '联系人 crm_contact', column: 'note', columnLabel: '备注 note' },
  crm_intent: { label: '意向 crm_intent', column: 'note', columnLabel: '备注 note' },
}

export interface AiStateEdge {
  from: string
  to: string
  actionCode: string
  apiNo: string
  perm: string
  label: string
  method: 'POST' | 'PATCH'
}

// 14 组 58 边中前端可触发的受控转换（action_code 与后端 ALL_EDGES 对齐）。
export const AI_STATE_EDGES: Record<string, readonly AiStateEdge[]> = {
  'ai-agent': [
    { from: 'false', to: 'true', actionCode: 'sm1201-1-a01', apiNo: 'API-12-035', perm: 'api.12.035', label: '启用智能体', method: 'POST' },
    { from: 'true', to: 'false', actionCode: 'sm1201-1-a02', apiNo: 'API-12-036', perm: 'api.12.036', label: '停用智能体', method: 'POST' },
  ],
  'ai-model': [
    { from: 'false', to: 'true', actionCode: 'sm1202-1-a01', apiNo: 'API-12-037', perm: 'api.12.037', label: '启用模型', method: 'POST' },
    { from: 'true', to: 'false', actionCode: 'sm1202-1-a02', apiNo: 'API-12-038', perm: 'api.12.038', label: '停用模型', method: 'POST' },
  ],
  'ai-version': [
    { from: 'draft', to: 'trial', actionCode: 'sm1203-1-a01', apiNo: 'API-12-039', perm: 'api.12.039', label: '进入试运行', method: 'POST' },
    { from: 'trial', to: 'reviewing', actionCode: 'sm1203-1-a02', apiNo: 'API-12-040', perm: 'api.12.040', label: '提交提审（硬门禁自检）', method: 'POST' },
    { from: 'reviewing', to: 'draft', actionCode: 'sm1203-1-a03', apiNo: 'API-12-041', perm: 'api.12.041', label: '撤回提审', method: 'POST' },
    { from: 'reviewing', to: 'published', actionCode: 'sm1203-1-a04', apiNo: 'API-12-042', perm: 'api.12.042', label: '审核发布', method: 'POST' },
    { from: 'published', to: 'disabled', actionCode: 'sm1203-1-a05', apiNo: 'API-12-043', perm: 'api.12.043', label: '停用版本', method: 'POST' },
  ],
  'ai-channel': [
    { from: 'false', to: 'true', actionCode: 'sm1204-1-a01', apiNo: 'API-12-044', perm: 'api.12.044', label: '开启渠道', method: 'POST' },
    { from: 'true', to: 'false', actionCode: 'sm1204-1-a02', apiNo: 'API-12-090', perm: 'api.12.090', label: '关闭渠道', method: 'POST' },
  ],
  'ai-egress': [
    { from: 'planned', to: 'revoked', actionCode: 'sm1206-1-a03', apiNo: 'API-12-089', perm: 'api.12.089', label: '撤销外发许可', method: 'POST' },
    { from: 'active', to: 'revoked', actionCode: 'sm1206-1-a04', apiNo: 'API-12-089', perm: 'api.12.089', label: '撤销外发许可', method: 'POST' },
  ],
  'ai-tool': [
    { from: 'false', to: 'true', actionCode: 'sm1207-1-a01', apiNo: 'API-12-045', perm: 'api.12.045', label: '启用工具', method: 'POST' },
    { from: 'true', to: 'false', actionCode: 'sm1207-1-a02', apiNo: 'API-12-046', perm: 'api.12.046', label: '停用工具', method: 'POST' },
  ],
  'ai-conversation': [
    { from: 'bot', to: 'human', actionCode: 'sm1209-1-a01', apiNo: 'API-12-047', perm: 'api.12.047', label: '受理转人工接管', method: 'POST' },
    { from: 'human', to: 'bot', actionCode: 'sm1209-1-a02', apiNo: 'API-12-048', perm: 'api.12.048', label: '交回机器人', method: 'POST' },
  ],
  'ai-feedback': [
    { from: 'open', to: 'done', actionCode: 'sm1219-1-a01', apiNo: 'API-12-049', perm: 'api.12.049', label: '办结反馈（留痕不改写）', method: 'POST' },
  ],
}

export const STATE_LABEL_MAPS: Record<string, Record<string, string>> = {
  booleanActive: { true: '已启用', false: '未启用' },
  version: { draft: '草稿', trial: '试运行', reviewing: '审批中', published: '已发布', disabled: '已停用' },
  channelType: { visitor: '官网访客', portal: '客户中心', staff: '员工专用', customer: '客户中心（旧别名）' },
  validity: { planned: '未生效', active: '生效中', expired: '已到期', revoked: '已撤销' },
  mode: { query: '查询', draft: '草稿', confirm: '人工确认执行', approve: '审批后执行' },
  conversation: { bot: '智能应答中', human: '人工接管中', closed: '已结束' },
  message: { generating: '生成中', done: '已完成', failed: '生成失败', purged: '已按留存期清理' },
  role: { user: '提问', assistant: '智能体回答', staff: '坐席回复', system: '系统提示', visitor: '访客', customer: '客户', employee: '员工' },
  call: { running: '执行中', done: '已完成', failed: '失败', unknown: '结果未知' },
  operation: {
    preview: '预览生成中', confirming: '待本人确认', reviewing: '审批中', running: '执行中',
    success: '全部成功', partial: '部分成功', failed: '全部失败', invalid: '预览已失效', unknown: '结果未知',
  },
  operationItem: { pending: '待处理', success: '成功', done: '成功（已完成写入）', failed: '失败', unknown: '结果未知' },
  hold: { reserved: '预占中', unknown: '状态未知', settled: '已结算', released: '已释放' },
  progress: { waiting: '待接入', active: '进行中', closed: '已结束' },
  feedback: { open: '待处理', done: '已办结' },
  feedbackRating: { '1': '无帮助', '5': '有帮助', '3': '一般', up: '有帮助', down: '无帮助' },
}

export const ROUTE_LABEL_MAPS: Record<string, string> = {
  local: '本地模型（local）',
  external: '外部模型桩（external）',
  degrade: '降级答复（degrade）',
}

export function stateLabel(group: string, value: unknown): string {
  if (value === null || value === undefined || value === '') return '—'
  const key = typeof value === 'boolean' ? String(value) : String(value)
  const map = STATE_LABEL_MAPS[group]
  return (map && map[key]) || key
}
