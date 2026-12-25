import type { MeInfo } from '@/types/api'
import { hasPermission } from '@/lib/permissions'

/**
 * B3 模块 03 动作级权限（fail-closed）：
 * 每个动作规则只对应 docs/requirements 权限目录中的精确 API 编号（api.03.xxx），
 * 不使用角色中文名、不做通配放行；未知规则或 me.permissions 未含该点时一律拒绝。
 */
export interface B3RuleSpec {
  apiId: string
  label: string
}

const RAW_B3_RULES: Array<[string, string, string]> = [
  // 模板与主档
  ['ct.template.create', 'API-03-001', '登记合同模板'],
  ['ct.template.enable', 'API-03-013', '启用合同模板'],
  ['ct.template.disable', 'API-03-014', '停用合同模板'],
  ['ct.contract.create', 'API-03-002', '起草合同'],
  ['ct.contract.update', 'API-03-012', '修改合同主档基础资料'],
  // 合同主档动作 SM0302-1 / SM0302-2 / SM0302-3
  ['ct.contract.signComplete', 'API-03-015', '合同主档齐签'],
  ['ct.contract.resign', 'API-03-016', '合同主档换版'],
  ['ct.contract.pending', 'API-03-017', '合同主档待生效'],
  ['ct.contract.recheck', 'API-03-018', '合同主档复审'],
  ['ct.contract.effect', 'API-03-019', '合同主档生效'],
  ['ct.contract.terminate', 'API-03-020', '合同主档终止'],
  ['ct.contract.void', 'API-03-021', '合同主档作废'],
  ['ct.contract.deliveryStart', 'API-03-022', '合同主档履约启动'],
  ['ct.contract.deliveryPause', 'API-03-023', '合同主档履约暂停'],
  ['ct.contract.deliveryResume', 'API-03-024', '合同主档履约恢复'],
  ['ct.contract.deliveryComplete', 'API-03-025', '合同主档履约完结'],
  ['ct.contract.deliveryEnd', 'API-03-026', '合同主档履约结束'],
  // 版本与标的 SM0303-1
  ['ct.version.create', 'API-03-003', '编制合同版本'],
  ['ct.version.submit', 'API-03-027', '合同版本送审'],
  ['ct.version.abolish', 'API-03-028', '合同版本废止'],
  // 签署与生效核验
  ['ct.sign.register', 'API-03-004', '登记签署凭证'],
  ['ct.sign.check', 'API-03-011', '签署拒签与复核'],
  ['ct.evidence.verify', 'API-03-005', '核验生效依据'],
  // 变更单
  ['ct.change.create', 'API-03-006', '提交补充协议'],
  ['ct.change.submit', 'API-03-029', '合同变更单送审'],
  ['ct.change.effect', 'API-03-030', '合同变更单生效'],
  ['ct.change.withdraw', 'API-03-031', '合同变更单撤回'],
  // 履约待办
  ['ct.job.start', 'API-03-032', '合同履约待办办理'],
  ['ct.job.confirm', 'API-03-033', '合同履约待办确认'],
  ['ct.job.retry', 'API-03-034', '合同履约待办重试'],
  // 客户资料开放
  ['ct.disclosure.create', 'API-03-007', '开放合同资料'],
]

export const B3_RULES: ReadonlyMap<string, B3RuleSpec> = new Map(
  RAW_B3_RULES.map(([id, apiId, label]) => [id, { apiId, label }]),
)

export interface B3Decision {
  allowed: boolean
  apiId: string
  reason: string
}

export function decideB3Action(me: MeInfo | null, ruleId: string, deniedRules?: ReadonlySet<string>): B3Decision {
  const spec = B3_RULES.get(ruleId)
  if (!spec) {
    return { allowed: false, apiId: '', reason: '未登记的合同操作规则（fail-closed 拒绝）。' }
  }
  if (deniedRules?.has(ruleId)) {
    return { allowed: false, apiId: spec.apiId, reason: '服务端已返回 403 拒绝，本次会话已锁定该入口，不再重复发送请求。' }
  }
  if (!me) {
    return { allowed: false, apiId: spec.apiId, reason: '未登录或会话未恢复，无法确认操作权限。' }
  }
  if (!hasPermission(me, spec.apiId)) {
    return { allowed: false, apiId: spec.apiId, reason: `当前账号缺少「${spec.label}」所需权限点 ${spec.apiId}，入口按权限裁剪。` }
  }
  return { allowed: true, apiId: spec.apiId, reason: `me.permissions 精确匹配 ${spec.apiId}。` }
}

export function b3ApiIdOf(ruleId: string): string {
  return B3_RULES.get(ruleId)?.apiId || ''
}

/** 列表/详情读取权限点（api.03.035～058），用于页面内部按钮显隐 fail-closed。 */
export function canReadApi(me: MeInfo | null, apiId: string): boolean {
  if (!me) return false
  return hasPermission(me, apiId)
}
