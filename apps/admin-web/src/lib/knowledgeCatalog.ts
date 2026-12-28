// 模块 11 企业知识库目录与常量（UI-11-01~08 常态 8 页，UI-11-09 条件隐藏绝不注册路由/菜单）
// 依据：PRODUCT.md §12、TECH.md §21.10、crates/knowledge/src/defs.rs、crates/core/src/permissions.rs

export function kbPerm(apiNo: number): string {
  return `api.11.${String(apiNo).padStart(3, '0')}`
}

export function kbApiId(apiNo: number): string {
  return `API-11-${String(apiNo).padStart(3, '0')}`
}

const PERM_LABELS: string[] = [
  '创建空间', '新建目录', '新建策略', '新建条目', '修订知识', '工单提炼草稿', '批量导入发起', '知识送审', '发布知识', '撤回发布',
  '办结反馈', '公开检索', '公开阅读', '公开反馈', '客户检索', '客户阅读', '客户反馈', '员工检索', '员工阅读', '员工反馈',
  '空间改名', '停用空间', '启用空间', '启用条目', '归档条目', '回收条目', '恢复条目', '退回修订', '核准修订', '免审入库',
  '核实附件', '重试解析', '重试发布', '复核通过', '要求修订', '下架内容', '重试导入', '确认导入', '语义索引重建（范围外）', '认领反馈',
  '空间列表', '目录列表', '条目列表', '修订列表', '附件列表', '范围列表', '策略列表', '发布列表', '复核列表', '导入明细列表',
  '互链列表', '收藏列表（管理）', '使用记录列表', '反馈列表', '空间详情', '目录详情', '条目详情', '修订详情', '附件详情', '范围详情',
  '策略详情', '发布详情', '复核详情', '导入明细详情', '互链详情', '收藏详情（管理）', '使用记录详情', '反馈详情', '收藏切换', '公开附件下载',
  '语义索引代次（范围外）', '编辑视图读取', '我的收藏',
]

export interface KbPermissionItem {
  apiNo: number
  apiId: string
  code: string
  label: string
}

export const KB_PERMISSIONS: KbPermissionItem[] = PERM_LABELS.map((label, idx) => {
  const apiNo = idx + 1
  return { apiNo, apiId: kbApiId(apiNo), code: kbPerm(apiNo), label }
})

export const KB_PERMISSION_CODE_SET: ReadonlySet<string> = new Set(KB_PERMISSIONS.map((p) => p.code))

export interface Module11PageDef {
  uiCode: string
  title: string
  shortTitle: string
  path: string
  routeName: string
  description: string
  anyPermissions: string[]
  staffOnly: boolean
}

// 仅常态 6 个 PC 后台页：UI-11-06（/help）与 UI-11-07（/portal/help）在 apps/web；UI-11-09 范围外不进任何菜单/路由
export const MODULE11_PAGES: Module11PageDef[] = [
  {
    uiCode: 'UI-11-01',
    title: '知识空间与访问范围',
    shortTitle: '空间与范围',
    path: '/knowledge/spaces',
    routeName: 'KnowledgeSpaces',
    description: '空间建档、启停、目录结构、访问策略与复核周期设置（名称 021 可改，其余复核设置只读）',
    anyPermissions: [kbPerm(41)],
    staffOnly: true,
  },
  {
    uiCode: 'UI-11-02',
    title: '知识编写与版本对比',
    shortTitle: '编写与版本',
    path: '/knowledge/entries',
    routeName: 'KnowledgeEntries',
    description: '条目与修订管理、072 编辑器读取、LCS 版本对比、送审与内置/流程双轨审核',
    anyPermissions: [kbPerm(43), kbPerm(44)],
    staffOnly: true,
  },
  {
    uiCode: 'UI-11-03',
    title: '工单提炼与批量导入',
    shortTitle: '提炼与导入',
    path: '/knowledge/ingest',
    routeName: 'KnowledgeIngest',
    description: '已结案工单提炼内部草稿（006）与导入明细处理（050/064/037/038）；批量上传发起受 B5-BLK-02 阻断',
    anyPermissions: [kbPerm(6), kbPerm(7), kbPerm(50)],
    staffOnly: true,
  },
  {
    uiCode: 'UI-11-04',
    title: '知识发布与复核',
    shortTitle: '发布与复核',
    path: '/knowledge/publications',
    routeName: 'KnowledgePublications',
    description: '分目标发布与撤回（048/009/010/033）及周期复核（049/063/034/035/036）',
    anyPermissions: [kbPerm(48), kbPerm(49)],
    staffOnly: true,
  },
  {
    uiCode: 'UI-11-05',
    title: '检索反馈与纠错',
    shortTitle: '反馈与纠错',
    path: '/knowledge/feedback',
    routeName: 'KnowledgeFeedback',
    description: '使用记录（053/067）与反馈队列（054/068/040/011），11_068_HIDDEN 按不可见非故障处理',
    anyPermissions: [kbPerm(54), kbPerm(53)],
    staffOnly: true,
  },
  {
    uiCode: 'UI-11-08',
    title: '员工知识检索与阅读',
    shortTitle: '知识检索',
    path: '/knowledge/search',
    routeName: 'KnowledgeSearch',
    description: '员工检索（018）、正文阅读（019）、我的收藏（073/069）、互链（051）与纠错反馈（020）',
    anyPermissions: [kbPerm(18)],
    staffOnly: true,
  },
]

export const UI_11_09_HIDDEN_META = {
  uiCode: 'UI-11-09',
  outOfScope: true,
  reason: '语义索引（kb_embedding / pgvector）属模块 11 范围外，常态条件隐藏，不提供路由、菜单或可点入口，也不调用 039/071。',
} as const

export const KB_KINDS = ['internal', 'customer', 'public'] as const
export type KbKind = (typeof KB_KINDS)[number]

export const KB_VISIBILITIES = ['private', 'internal', 'restricted', 'public', 'scope', 'creator'] as const

const VISIBILITY_MAP: Record<string, string[]> = {
  public: ['public', 'scope', 'restricted'],
  internal: ['private', 'internal', 'restricted', 'scope', 'creator'],
  customer: ['restricted', 'scope', 'public'],
}

export function kbVisibilityOptions(kind: string): string[] {
  return [...(VISIBILITY_MAP[kind] || [])]
}

export function isKbVisibility(kind: string, visibility: string): boolean {
  return (VISIBILITY_MAP[kind] || []).includes(visibility)
}

export const KB_ACCESS_ACTIONS = ['search', 'read', 'download', 'write', 'review', 'publish', 'admin'] as const
export const KB_SUBJECT_KINDS = ['department', 'account', 'role', 'customer', 'project'] as const
export const KB_ENTRY_KINDS = ['doc', 'faq', 'tutorial'] as const

export const KB_KIND_LABELS: Record<string, string> = { internal: '内部空间', customer: '客户空间', public: '公开空间' }
export const KB_VISIBILITY_LABELS: Record<string, string> = {
  private: '仅负责人与授权', internal: '全体员工可见', restricted: '受限（按策略）',
  public: '公网公开', scope: '指定范围可见', creator: '仅创建者与负责人',
}
export const KB_ENTRY_KIND_LABELS: Record<string, string> = { doc: '文档', faq: '常见问题', tutorial: '操作教程' }
export const KB_SUBJECT_KIND_LABELS: Record<string, string> = {
  department: '部门', account: '员工账号', role: '角色', customer: '客户企业', project: '项目',
}
export const KB_ACCESS_ACTION_LABELS: Record<string, string> = {
  search: '检索', read: '阅读', download: '下载', write: '编写', review: '审核', publish: '发布', admin: '管理',
}

export interface KbRecordDef {
  resource: string
  kebab: string
  listApiNo: number
  readApiNo: number
  title: string
  filters: string[]
}

export const KB_RECORD_DEFS: Record<string, KbRecordDef> = {
  'kb-space': { resource: 'kb-space', kebab: 'kb-space', listApiNo: 41, readApiNo: 55, title: '知识空间', filters: ['owner_id', 'review_template_id', 'active'] },
  'kb-folder': { resource: 'kb-folder', kebab: 'kb-folder', listApiNo: 42, readApiNo: 56, title: '目录', filters: ['space_id', 'parent_id'] },
  'kb-entry': { resource: 'kb-entry', kebab: 'kb-entry', listApiNo: 43, readApiNo: 57, title: '知识条目', filters: ['space_id', 'folder_id', 'state'] },
  'kb-revision': { resource: 'kb-revision', kebab: 'kb-revision', listApiNo: 44, readApiNo: 58, title: '知识修订', filters: ['entry_id', 'author_id', 'state'] },
  'kb-attachment': { resource: 'kb-attachment', kebab: 'kb-attachment', listApiNo: 45, readApiNo: 59, title: '知识附件', filters: ['revision_id', 'file_id', 'parse_state'] },
  'kb-scope': { resource: 'kb-scope', kebab: 'kb-scope', listApiNo: 46, readApiNo: 60, title: '适用范围', filters: ['revision_id', 'product_id'] },
  'kb-access': { resource: 'kb-access', kebab: 'kb-access', listApiNo: 47, readApiNo: 61, title: '访问策略', filters: ['space_id', 'folder_id'] },
  'kb-publication': { resource: 'kb-publication', kebab: 'kb-publication', listApiNo: 48, readApiNo: 62, title: '知识发布', filters: ['entry_id', 'revision_id', 'state'] },
  'kb-review': { resource: 'kb-review', kebab: 'kb-review', listApiNo: 49, readApiNo: 63, title: '周期复核', filters: ['revision_id', 'owner_id', 'state'] },
  'kb-import-item': { resource: 'kb-import-item', kebab: 'kb-import-item', listApiNo: 50, readApiNo: 64, title: '导入明细', filters: ['space_id', 'file_id', 'state'] },
  'kb-link': { resource: 'kb-link', kebab: 'kb-link', listApiNo: 51, readApiNo: 65, title: '知识互链', filters: ['revision_id', 'target_id'] },
  'kb-favorite': { resource: 'kb-favorite', kebab: 'kb-favorite', listApiNo: 52, readApiNo: 66, title: '知识收藏', filters: ['account_id', 'entry_id'] },
  'kb-usage': { resource: 'kb-usage', kebab: 'kb-usage', listApiNo: 53, readApiNo: 67, title: '使用记录', filters: ['account_id', 'space_id'] },
  'kb-feedback': { resource: 'kb-feedback', kebab: 'kb-feedback', listApiNo: 54, readApiNo: 68, title: '检索反馈', filters: ['usage_id', 'revision_id', 'state'] },
}

export function kbRecordDef(recordKey: string): KbRecordDef {
  const def = KB_RECORD_DEFS[recordKey]
  if (!def) throw new Error(`未登记的知识库记录资源：${recordKey}`)
  return def
}

export type KbActionKey =
  | 'space.disable' | 'space.enable'
  | 'entry.activate' | 'entry.archive' | 'entry.recycle' | 'entry.restore'
  | 'revision.return' | 'revision.approve' | 'revision.exempt'
  | 'attachment.verify' | 'attachment.retry'
  | 'publication.retry'
  | 'review.pass' | 'review.revise' | 'review.remove'
  | 'import.retry' | 'import.confirm'
  | 'feedback.claim'

export interface KbActionDef {
  key: KbActionKey
  apiNo: number
  resource: string
  tail: string
  label: string
  danger?: boolean
  needConclusion?: boolean
}

export const KB_ACTIONS: Record<KbActionKey, KbActionDef> = {
  'space.disable': { key: 'space.disable', apiNo: 22, resource: 'kb-space', tail: 'sm1101-1-a01', label: '停用空间', danger: true, needConclusion: false },
  'space.enable': { key: 'space.enable', apiNo: 23, resource: 'kb-space', tail: 'sm1101-1-a02', label: '启用空间', needConclusion: false },
  'entry.activate': { key: 'entry.activate', apiNo: 24, resource: 'kb-entry', tail: 'sm1103-1-a01', label: '启用条目', needConclusion: false },
  'entry.archive': { key: 'entry.archive', apiNo: 25, resource: 'kb-entry', tail: 'sm1103-1-a02', label: '归档条目', danger: true, needConclusion: false },
  'entry.recycle': { key: 'entry.recycle', apiNo: 26, resource: 'kb-entry', tail: 'sm1103-1-a03', label: '回收条目', danger: true, needConclusion: false },
  'entry.restore': { key: 'entry.restore', apiNo: 27, resource: 'kb-entry', tail: 'sm1103-1-a06', label: '恢复条目', needConclusion: false },
  'revision.return': { key: 'revision.return', apiNo: 28, resource: 'kb-revision', tail: 'sm1104-1-a03', label: '退回修订', needConclusion: false },
  'revision.approve': { key: 'revision.approve', apiNo: 29, resource: 'kb-revision', tail: 'sm1104-1-a04', label: '核准修订', needConclusion: false },
  'revision.exempt': { key: 'revision.exempt', apiNo: 30, resource: 'kb-revision', tail: 'sm1104-1-a05', label: '免审入库', needConclusion: false },
  'attachment.verify': { key: 'attachment.verify', apiNo: 31, resource: 'kb-attachment', tail: 'sm1105-1-a03', label: '核实附件', needConclusion: true },
  'attachment.retry': { key: 'attachment.retry', apiNo: 32, resource: 'kb-attachment', tail: 'sm1105-1-a05', label: '重试解析', needConclusion: false },
  'publication.retry': { key: 'publication.retry', apiNo: 33, resource: 'kb-publication', tail: 'sm1108-1-a03', label: '重试发布', needConclusion: false },
  'review.pass': { key: 'review.pass', apiNo: 34, resource: 'kb-review', tail: 'sm1109-1-a01', label: '复核通过', needConclusion: true },
  'review.revise': { key: 'review.revise', apiNo: 35, resource: 'kb-review', tail: 'sm1109-1-a02', label: '要求修订', needConclusion: false },
  'review.remove': { key: 'review.remove', apiNo: 36, resource: 'kb-review', tail: 'sm1109-1-a03', label: '复核下架', danger: true, needConclusion: false },
  'import.retry': { key: 'import.retry', apiNo: 37, resource: 'kb-import-item', tail: 'sm1110-1-a04', label: '重试导入', needConclusion: false },
  'import.confirm': { key: 'import.confirm', apiNo: 38, resource: 'kb-import-item', tail: 'sm1110-1-a06', label: '确认导入', needConclusion: true },
  'feedback.claim': { key: 'feedback.claim', apiNo: 40, resource: 'kb-feedback', tail: 'sm1116-1-a01', label: '认领反馈', needConclusion: false },
}

export const KB_APPROVAL_CENTER_PATH = '/approval/tasks'

export interface KbDictSpec {
  kind: string
  resource: string
  perm: string
  label: string
  valueKeys: string[]
}

// 跨模块字典下拉白名单：不伪造 UUID，按真实资源与权限码加载，未授权时诚实降级
export const KB_DICT_SPECS: Record<string, KbDictSpec> = {
  employee: { kind: 'employee', resource: 'org-employee', perm: 'api.09.059', label: '在职员工（org_employee）', valueKeys: ['name'] },
  account: { kind: 'account', resource: 'iam-account', perm: 'api.09.063', label: '员工登录账号（iam_account）', valueKeys: ['login', 'display_name', 'name'] },
  department: { kind: 'department', resource: 'org-dept', perm: 'api.09.055', label: '部门', valueKeys: ['name', 'code'] },
  role: { kind: 'role', resource: 'iam-role', perm: 'api.09.067', label: '角色', valueKeys: ['name', 'code'] },
  customer: { kind: 'customer', resource: 'crm-customer', perm: 'api.02.079', label: '客户企业', valueKeys: ['name', 'company', 'code'] },
  project: { kind: 'project', resource: 'pm-project', perm: 'api.04.059', label: '交付项目', valueKeys: ['name', 'project_no'] },
  site: { kind: 'site', resource: 'cms-site', perm: 'api.01.083', label: '官网站点', valueKeys: ['name', 'code'] },
  ticket_closed: { kind: 'ticket_closed', resource: 'svc-ticket', perm: 'api.05.045', label: '已结案工单', valueKeys: ['ticket_no', 'title'] },
  wf_template: { kind: 'wf_template', resource: 'wf-template', perm: 'api.10.022', label: '审批模板', valueKeys: ['name', 'code'] },
}
