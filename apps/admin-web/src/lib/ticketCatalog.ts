/**
 * 模块 05 工单管理（B3 S3）前端目录常量：
 * 页面编号采用正式《系统页面及交互详细设计》口径：员工端 UI-05-04～12（共 9 页）、客户中心 UI-05-01～03（共 3 页）。
 * 权限编号采用《权限目录》API-05-xxx（api.05.xxx），后端契约见 TECH.md §17。
 */

export const TICKET_STATUS_LABELS: Record<string, string> = {
  new: '待受理',
  queued: '待接单',
  working: '处理中',
  input: '待客户补充',
  verify: '待客户确认',
  closed: '已关闭',
  cancelled: '已取消',
}

export const TICKET_STATUS_TAGS: Record<string, string> = {
  new: 'primary',
  queued: 'warning',
  working: '',
  input: 'info',
  verify: 'warning',
  closed: 'success',
  cancelled: 'info',
}

export const TICKET_PRIORITY_LABELS: Record<string, string> = {
  P1: 'P1 紧急',
  P2: 'P2 高',
  P3: 'P3 普通',
  P4: 'P4 低',
}

export const URGENCY_OPTIONS = ['紧急', '较高', '普通', '低'] as const

export const TICKET_CHANNEL_OPTIONS = [
  { value: 'phone', label: '电话代录' },
  { value: 'portal', label: '客户门户' },
  { value: 'web', label: '网页表单' },
  { value: 'email', label: '邮件' },
  { value: 'wechat', label: '企业微信/微信' },
  { value: 'ai', label: 'AI 咨询转工单' },
  { value: 'onsite', label: '现场登记' },
] as const

export const SCOPE_RESULT_LABELS: Record<string, string> = {
  covered: '合同内覆盖（已核权）',
  disputed: '争议待人工核实',
  excluded: '期限/范围外（不覆盖）',
  pending: '待核实',
}

export const CHARGE_STATUS_LABELS: Record<string, string> = {
  draft: '草稿',
  pending: '待审批',
  offered: '待客户确认报价',
  accepted: '客户已确认',
  cleared: '已核清',
  declined: '已拒绝',
}

export const ASSIGNMENT_STATUS_LABELS: Record<string, string> = {
  pending: '待接收',
  accepted: '已接收',
  declined: '已退回',
  ended: '已终止/交接',
}

export const CLOCK_STATUS_LABELS: Record<string, string> = {
  running: '计时中',
  paused: '已暂停（等资料）',
  verifying: '待确认（解决钟暂止）',
  stopped: '已停止',
}

export const INCIDENT_STATUS_LABELS: Record<string, string> = {
  open: '跟进中',
  fixed: '已修复',
  closed: '已归档',
}

export const CLOSE_TYPE_LABELS: Record<string, string> = {
  confirmed: '客户确认关闭',
  automatic: '3 工作日未反馈自动关闭',
  returned: '客户退回',
}

/** 正式默认 SLA：工作日 09:00–18:00（每天 9 服务小时），合同日历与约定优先。 */
export const SLA_DEFAULTS = {
  workStartHour: 9,
  workEndHour: 18,
  workMinutesPerDay: 540,
  warnRate: 0.8,
  autoCloseWorkdays: 3,
  remindBeforeWorkdays: 1,
  reopenNaturalDays: 7,
  byPriority: {
    P1: { replyMinutes: 15, resolveMinutes: 240 },
    P2: { replyMinutes: 30, resolveMinutes: 480 },
    P3: { replyMinutes: 120, resolveMinutes: 1080 },
    P4: { replyMinutes: 240, resolveMinutes: 2700 },
  } as Record<string, { replyMinutes: number; resolveMinutes: number }>,
}

export interface SvcResourceMeta {
  resource: string
  label: string
  listApi: string
  detailApi: string
}

/** 19 张 svc_* 表对应通用记录接口 API-05-041～059（列表）与 API-05-060～078（详情）。 */
export const SVC_RESOURCE_META: Record<string, SvcResourceMeta> = {
  'svc-group': { resource: 'svc_group', label: '服务组', listApi: 'API-05-041', detailApi: 'API-05-060' },
  'svc-shift': { resource: 'svc_shift', label: '服务组排班', listApi: 'API-05-042', detailApi: 'API-05-061' },
  'svc-category': { resource: 'svc_category', label: '工单分类', listApi: 'API-05-043', detailApi: 'API-05-062' },
  'svc-incident': { resource: 'svc_incident', label: '内部故障事件', listApi: 'API-05-044', detailApi: 'API-05-063' },
  'svc-ticket': { resource: 'svc_ticket', label: '工单主档', listApi: 'API-05-045', detailApi: 'API-05-064' },
  'svc-scope': { resource: 'svc_scope', label: '工单权益判定', listApi: 'API-05-046', detailApi: 'API-05-065' },
  'svc-link': { resource: 'svc_link', label: '工单关联', listApi: 'API-05-047', detailApi: 'API-05-066' },
  'svc-assignment': { resource: 'svc_assignment', label: '工单分派', listApi: 'API-05-048', detailApi: 'API-05-067' },
  'svc-message': { resource: 'svc_message', label: '工单沟通', listApi: 'API-05-049', detailApi: 'API-05-068' },
  'svc-attachment': { resource: 'svc_attachment', label: '工单附件', listApi: 'API-05-050', detailApi: 'API-05-069' },
  'svc-transition': { resource: 'svc_transition', label: '状态与优先级轨迹', listApi: 'API-05-051', detailApi: 'API-05-070' },
  'svc-sla-rule': { resource: 'svc_sla_rule', label: '服务时限规则', listApi: 'API-05-052', detailApi: 'API-05-071' },
  'svc-clock': { resource: 'svc_clock', label: '工单时钟', listApi: 'API-05-053', detailApi: 'API-05-072' },
  'svc-pause': { resource: 'svc_pause', label: '时钟暂停区段', listApi: 'API-05-054', detailApi: 'API-05-073' },
  'svc-worklog': { resource: 'svc_worklog', label: '服务工时', listApi: 'API-05-055', detailApi: 'API-05-074' },
  'svc-remote': { resource: 'svc_remote', label: '远程操作授权', listApi: 'API-05-056', detailApi: 'API-05-075' },
  'svc-charge': { resource: 'svc_charge', label: '服务商务确认', listApi: 'API-05-057', detailApi: 'API-05-076' },
  'svc-solution': { resource: 'svc_solution', label: '解决与关闭记录', listApi: 'API-05-058', detailApi: 'API-05-077' },
  'svc-rating': { resource: 'svc_rating', label: '工单评价', listApi: 'API-05-059', detailApi: 'API-05-078' },
}

export interface TicketPageSpec {
  uiCode: string
  title: string
  path: string
  routeName: string
  permission?: string
  anyPermissions?: string[]
}

/** 员工端 9 页（正式编号 UI-05-04～UI-05-12），全部 staffOnly。 */
export const TICKET_STAFF_PAGES: readonly TicketPageSpec[] = [
  { uiCode: 'UI-05-04', title: '服务受理台', path: '/service/tickets', routeName: 'ticket-desk', permission: 'API-05-045' },
  { uiCode: 'UI-05-05', title: '服务资格与商务确认', path: '/service/eligibility', routeName: 'ticket-eligibility', anyPermissions: ['API-05-046', 'API-05-057'] },
  { uiCode: 'UI-05-06', title: '分派与接单', path: '/service/dispatch', routeName: 'ticket-dispatch', anyPermissions: ['API-05-048', 'API-05-045'] },
  { uiCode: 'UI-05-07', title: '工单处理与解决', path: '/service/processing', routeName: 'ticket-processing', anyPermissions: ['API-05-064', 'API-05-049'] },
  { uiCode: 'UI-05-08', title: '服务时限监控', path: '/service/sla', routeName: 'ticket-sla', permission: 'API-05-053' },
  { uiCode: 'UI-05-09', title: '团队与排班', path: '/service/roster', routeName: 'ticket-roster', permission: 'API-05-041' },
  { uiCode: 'UI-05-10', title: '工单分类模板', path: '/service/templates', routeName: 'ticket-templates', permission: 'API-05-043' },
  { uiCode: 'UI-05-11', title: '共性故障与关联工单', path: '/service/incidents', routeName: 'ticket-incidents', anyPermissions: ['API-05-044', 'API-05-047'] },
  { uiCode: 'UI-05-12', title: '服务评价复盘', path: '/service/reviews', routeName: 'ticket-reviews', permission: 'API-05-059' },
]

/** 客户中心 3 页（正式编号 UI-05-01～03）。 */
export const TICKET_PORTAL_PAGES = [
  { uiCode: 'UI-05-01', title: '我的工单', path: '/portal/tickets' },
  { uiCode: 'UI-05-02', title: '提交报障', path: '/portal/tickets/new' },
  { uiCode: 'UI-05-03', title: '工单进度与确认', path: '/portal/tickets/:id' },
] as const
