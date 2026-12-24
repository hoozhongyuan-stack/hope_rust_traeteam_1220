export interface TransitionSpec {
  code: string
  from: string
  to: string
  apiId: string
  label: string
  danger?: boolean
}

export interface ResourceStateSpec {
  field: string
  transitions: TransitionSpec[]
}

/** 状态编码与 crates/iam/src/state.rs、crates/settings/src/state.rs 完全一致。 */
export const STATE_MACHINES: Record<string, ResourceStateSpec> = {
  'org_dept': {
    field: 'state',
    transitions: [
      { code: 'SM0901-1-A01', from: 'active', to: 'disabled', apiId: 'API-09-038', label: '停用部门', danger: true },
      { code: 'SM0901-1-A02', from: 'disabled', to: 'active', apiId: 'API-09-039', label: '恢复部门' },
    ],
  },
  'org_position': {
    field: 'active',
    transitions: [
      { code: 'SM0903-1-A01', from: 'true', to: 'false', apiId: 'API-09-040', label: '停用岗位', danger: true },
      { code: 'SM0903-1-A02', from: 'false', to: 'true', apiId: 'API-09-041', label: '启用岗位' },
    ],
  },
  'org_employee': {
    field: 'state',
    transitions: [
      { code: 'SM0905-1-A01', from: 'pending', to: 'active', apiId: 'API-09-042', label: '入职' },
      { code: 'SM0905-1-A02', from: 'active', to: 'leave', apiId: 'API-09-043', label: '休假', danger: true },
      { code: 'SM0905-1-A03', from: 'leave', to: 'active', apiId: 'API-09-044', label: '返岗' },
      // 后端 transition_employee 对休假状态的 A04 自动映射 A05（leave → departed）
      { code: 'SM0905-1-A04', from: 'active', to: 'departed', apiId: 'API-09-045', label: '离职', danger: true },
      { code: 'SM0905-1-A04', from: 'leave', to: 'departed', apiId: 'API-09-045', label: '离职（休假中转离职，服务端记 SM0905-1-A05）', danger: true },
    ],
  },
  'org_handover': {
    field: 'state',
    transitions: [
      { code: 'SM0907-1-A01', from: 'draft', to: 'processing', apiId: 'API-09-046', label: '发起交接' },
      { code: 'SM0907-1-A02', from: 'processing', to: 'done', apiId: 'API-09-047', label: '办结交接' },
    ],
  },
  'org_handover_item': {
    field: 'state',
    transitions: [
      { code: 'SM0908-1-A01', from: 'pending', to: 'accepted', apiId: 'API-09-048', label: '确认接收' },
      { code: 'SM0908-1-A03', from: 'failed', to: 'pending', apiId: 'API-09-049', label: '异常重派' },
    ],
  },
  'iam_role': {
    field: 'active',
    transitions: [
      { code: 'SM0916-1-A01', from: 'true', to: 'false', apiId: 'API-09-053', label: '停用角色', danger: true },
      { code: 'SM0916-1-A02', from: 'false', to: 'true', apiId: 'API-09-054', label: '恢复角色' },
    ],
  },
  'sys_entity': {
    field: 'active',
    transitions: [
      { code: 'SM1501-1-A01', from: 'true', to: 'false', apiId: 'API-15-042', label: '停用主体', danger: true },
      { code: 'SM1501-1-A02', from: 'false', to: 'true', apiId: 'API-15-043', label: '启用主体' },
    ],
  },
  'sys_setting': {
    field: 'state',
    transitions: [
      { code: 'SM1505-1-A01', from: 'draft', to: 'scheduled', apiId: 'API-15-046', label: '提交待生效' },
      { code: 'SM1505-1-A02', from: 'scheduled', to: 'canceled', apiId: 'API-15-047', label: '取消待生效', danger: true },
    ],
  },
  'sys_dict_item': {
    field: 'active',
    transitions: [
      { code: 'SM1510-1-A01', from: 'true', to: 'false', apiId: 'API-15-050', label: '停用字典项', danger: true },
      { code: 'SM1510-1-A02', from: 'false', to: 'true', apiId: 'API-15-051', label: '启用字典项' },
    ],
  },
  'cms_site': {
    field: 'status',
    transitions: [
      { code: 'SM0101-1-A01', from: 'draft', to: 'active', apiId: 'API-01-036', label: '启用站点' },
      { code: 'SM0101-1-A02', from: 'disabled', to: 'active', apiId: 'API-01-036', label: '恢复运行' },
      { code: 'SM0101-1-A03', from: 'maintenance', to: 'active', apiId: 'API-01-036', label: '结束维护' },
      { code: 'SM0101-1-A04', from: 'active', to: 'maintenance', apiId: 'API-01-037', label: '转入维护' },
      { code: 'SM0101-1-A05', from: 'active', to: 'disabled', apiId: 'API-01-038', label: '停用站点', danger: true },
      { code: 'SM0101-1-A06', from: 'maintenance', to: 'disabled', apiId: 'API-01-038', label: '维护后停用', danger: true },
      { code: 'SM0101-1-A07', from: 'disabled', to: 'recycled', apiId: 'API-01-039', label: '回收站点', danger: true },
      { code: 'SM0101-1-A08', from: 'draft', to: 'recycled', apiId: 'API-01-039', label: '回收草稿站点', danger: true },
      { code: 'SM0101-1-A09', from: 'recycled', to: 'disabled', apiId: 'API-01-040', label: '从回收恢复' },
    ],
  },
}

export function currentStateValue(resource: string, row: Record<string, unknown>): string {
  const spec = STATE_MACHINES[resource]
  if (!spec) return ''
  const raw = row[spec.field]
  return typeof raw === 'boolean' ? String(raw) : String(raw ?? '')
}

export function transitionsFor(
  resource: string,
  row: Record<string, unknown>,
): TransitionSpec[] {
  const spec = STATE_MACHINES[resource]
  if (!spec) return []
  const cur = currentStateValue(resource, row)
  return spec.transitions.filter((t) => t.from === cur)
}

const STATUS_LABELS: Record<string, string> = {
  active: '启用 / 正常',
  disabled: '停用',
  pending: '待处理',
  leave: '休假',
  departed: '离职',
  draft: '草稿',
  processing: '办理中',
  done: '已完成',
  accepted: '已接收',
  failed: '异常',
  locked: '已锁定',
  scheduled: '待生效',
  canceled: '已取消',
  cancelled: '已取消',
  expired: '已失效',
  maintenance: '维护中',
  recycled: '已回收',
  true: '启用',
  false: '停用',
}

const STATE_SPECIFIC_LABELS: Record<string, string> = {
  'org_employee:pending': '待入职',
  'iam_account:pending': '待激活',
  'iam_member:pending': '待审核',
  'org_handover:draft': '草稿',
  'sys_setting:draft': '草稿',
  'cms_site:draft': '草稿',
  'cms_site:active': '运行中',
  'org_dept:active': '启用',
  'org_employee:active': '在职',
  'iam_account:active': '正常',
}

export function statusLabel(value: unknown, context?: string): string {
  const raw = typeof value === 'boolean' ? String(value) : String(value ?? '')
  if (context && STATE_SPECIFIC_LABELS[`${context}:${raw}`]) {
    return STATE_SPECIFIC_LABELS[`${context}:${raw}`]!
  }
  return STATUS_LABELS[raw] || raw || '—'
}

export type TagTone = 'success' | 'warning' | 'danger' | 'info' | 'processing'

export function statusTone(value: unknown): TagTone {
  const raw = typeof value === 'boolean' ? String(value) : String(value ?? '')
  if (['active', 'true', 'done', 'accepted'].includes(raw)) return 'success'
  if (['pending', 'scheduled', 'leave', 'maintenance', 'processing'].includes(raw)) return 'warning'
  if (['locked', 'failed', 'departed', 'disabled'].includes(raw)) return 'danger'
  if (['processing'].includes(raw)) return 'processing'
  return 'info'
}

export const SCOPE_KIND_LABELS: Record<string, string> = {
  self: '仅本人',
  self_and_collab: '本人及协作',
  self_and_subordinates: '本人及直属下属',
  all_subordinates: '全部下属',
  dept: '本部门（按主岗/绑定任职）',
  dept_and_children: '本部门及下级',
  specified: '指定范围',
  all_authorized: '全部授权数据',
}
