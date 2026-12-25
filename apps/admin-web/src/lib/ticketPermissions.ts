/**
 * 模块 05 权限裁剪（fail-closed）：只按 me.permissions 中精确 API-05-xxx 权限点判定，
 * 不按角色中文名、不做通配放行、不前端默认授予；服务端 403 后锁定对应规则避免重复越权请求。
 */
import type { MeInfo } from '@/types/api'
import { hasPermission } from '@/lib/permissions'

export interface TicketRuleSpec {
  apiId: string
  label: string
  realm: 'staff' | 'customer'
}

const STAFF_RULES: Array<[string, string, string]> = [
  ['ticket.create', 'API-05-002', '代录客户工单'],
  ['ticket.verifyScope', 'API-05-006', '核实工单权益'],
  ['ticket.assign', 'API-05-007', '派单及转派'],
  ['ticket.staffMessage', 'API-05-008', '登记服务回复'],
  ['ticket.changePriority', 'API-05-009', '变更服务优先级'],
  ['ticket.worklog', 'API-05-010', '登记服务工时'],
  ['ticket.solution', 'API-05-013', '提交解决方案'],
  ['ticket.chargeCreate', 'API-05-017', '客服发起收费确认'],
  ['ticket.groupCreate', 'API-05-018', '新建服务组'],
  ['ticket.categoryCreate', 'API-05-019', '新建工单分类'],
  ['ticket.shiftCreate', 'API-05-020', '新建服务组排班'],
  ['ticket.incidentCreate', 'API-05-021', '新建内部故障事件'],
  ['ticket.groupUpdate', 'API-05-022', '修改服务组基础资料'],
  ['ticket.groupDisable', 'API-05-023', '停用服务组'],
  ['ticket.groupEnable', 'API-05-024', '恢复服务组'],
  ['ticket.categoryDisable', 'API-05-025', '停用工单分类'],
  ['ticket.categoryEnable', 'API-05-026', '启用工单分类'],
  ['ticket.incidentFix', 'API-05-027', '故障事件标记修复'],
  ['ticket.incidentRecur', 'API-05-028', '故障事件复发重开'],
  ['ticket.incidentClose', 'API-05-029', '归档故障事件'],
  ['ticket.accept', 'API-05-030', '受理（A01）'],
  ['ticket.take', 'API-05-031', '接单（A02）'],
  ['ticket.askInfo', 'API-05-032', '索取信息（A03）'],
  ['ticket.reassignClosed', 'API-05-033', '重派（A10）'],
  ['ticket.cancel', 'API-05-034', '取消（A11 路由按状态映射 A11～A15）'],
  ['ticket.assignAccept', 'API-05-035', '接收分派'],
  ['ticket.assignDecline', 'API-05-036', '退回分派'],
  ['ticket.assignEnd', 'API-05-037', '终止分派'],
  ['ticket.chargeSubmit', 'API-05-038', '收费送审'],
  ['ticket.chargeClear', 'API-05-039', '收费核清'],
  ['ticket.chargeReject', 'API-05-040', '收费拒绝'],
  ['ticket.callback', 'API-05-079', '登记评价回访'],
]

const PORTAL_RULES: Array<[string, string, string]> = [
  ['portalTicket.create', 'API-05-001', '客户报障'],
  ['portalTicket.list', 'API-05-003', '客户工单列表'],
  ['portalTicket.read', 'API-05-004', '客户工单进度'],
  ['portalTicket.message', 'API-05-005', '补充材料或催办'],
  ['portalTicket.remote', 'API-05-011', '确认远程协助范围'],
  ['portalTicket.chargeConfirm', 'API-05-012', '确认额外服务费'],
  ['portalTicket.feedback', 'API-05-014', '客户反馈解决结果'],
  ['portalTicket.reopen', 'API-05-015', '申请原问题重开'],
  ['portalTicket.rating', 'API-05-016', '提交服务评价'],
]

export const TICKET_RULES: ReadonlyMap<string, TicketRuleSpec> = new Map<string, TicketRuleSpec>(
  [
    ...STAFF_RULES.map(([id, apiId, label]): [string, TicketRuleSpec] => [id, { apiId, label, realm: 'staff' }]),
    ...PORTAL_RULES.map(([id, apiId, label]): [string, TicketRuleSpec] => [id, { apiId, label, realm: 'customer' }]),
  ],
)

export interface TicketDecision {
  allowed: boolean
  apiId: string
  reason: string
}

export function decideTicketAction(
  me: MeInfo | null,
  ruleId: string,
  deniedRules?: ReadonlySet<string>,
): TicketDecision {
  const spec = TICKET_RULES.get(ruleId)
  if (!spec) return { allowed: false, apiId: '', reason: '未登记的工单操作规则（fail-closed 拒绝）' }
  if (deniedRules?.has(ruleId)) {
    return { allowed: false, apiId: spec.apiId, reason: '服务端已返回 403 拒绝，本次会话已锁定该入口，不再重复发送请求。' }
  }
  if (!me) return { allowed: false, apiId: spec.apiId, reason: '未登录或会话未恢复，无法确认操作权限。' }
  if (me.realm !== spec.realm) {
    return { allowed: false, apiId: spec.apiId, reason: `当前身份域为 ${me.realm}，不允许执行 ${spec.realm} 域操作。` }
  }
  if (!hasPermission(me, spec.apiId)) {
    return { allowed: false, apiId: spec.apiId, reason: `当前账号缺少「${spec.label}」所需权限点 ${spec.apiId}，入口按权限裁剪。` }
  }
  return { allowed: true, apiId: spec.apiId, reason: `me.permissions 精确匹配 ${spec.apiId}` }
}

export function canTicket(me: MeInfo | null, ruleId: string, deniedRules?: ReadonlySet<string>): boolean {
  return decideTicketAction(me, ruleId, deniedRules).allowed
}

export function canApi(me: MeInfo | null, apiId: string): boolean {
  return Boolean(me && hasPermission(me, apiId))
}

/** 页面路由可读判定（与 router beforeEach 同一 fail-closed 语义，供菜单与单测复用）。 */
export function canEnterTicketPage(me: MeInfo | null, spec: { permission?: string; anyPermissions?: string[] }): boolean {
  if (!me || me.realm !== 'staff') return false
  if (spec.permission) return hasPermission(me, spec.permission)
  if (spec.anyPermissions?.length) return spec.anyPermissions.some((p) => hasPermission(me, p))
  return false
}
