import type { MeInfo } from '@/types/api'
import { hasPermission } from '@/lib/permissions'

/**
 * B3 S2 模块 04 项目交付动作级权限（fail-closed）：
 * 每个规则只对应 crates/core/src/permissions.rs 中的精确权限点（API-04-001～094），
 * 不使用角色中文名、不做通配放行；未登记规则或 me.permissions 未含该点时一律拒绝。
 */
export interface ProjectRuleSpec {
  apiId: string
  label: string
}

const RAW_PROJECT_RULES: Array<[string, string, string]> = [
  // 业务操作与建档/资料维护
  ['pm.project.create', 'API-04-001', '按合同立项'],
  ['pm.project.milestone', 'API-04-002', '设定里程碑'],
  ['pm.project.requirement', 'API-04-003', '登记项目需求'],
  ['pm.project.task', 'API-04-004', '拆分项目任务'],
  ['pm.task.worklog', 'API-04-005', '登记工时'],
  ['pm.project.risk', 'API-04-006', '登记交付风险'],
  ['pm.project.change', 'API-04-007', '拟定范围变更'],
  ['pm.project.defect', 'API-04-008', '登记缺陷'],
  ['pm.project.deployment', 'API-04-009', '申请上线窗口'],
  ['pm.project.delivery', 'API-04-010', '登记交付版本'],
  ['pm.project.acceptance', 'API-04-011', '发起验收'],
  ['pm.project.handover', 'API-04-015', '登记售后移交'],
  ['pm.template.create', 'API-04-019', '新建项目模板'],
  ['pm.project.update', 'API-04-020', '修改交付项目基础资料'],
  ['pm.task.update', 'API-04-021', '修改项目任务基础资料'],
  // 交付项目 SM0401-1
  ['pm.project.sm0401-1-a01', 'API-04-022', '交付项目·编制计划'],
  ['pm.project.sm0401-1-a02', 'API-04-023', '交付项目·开工'],
  ['pm.project.sm0401-1-a03', 'API-04-024', '交付项目·整体验收'],
  ['pm.project.sm0401-1-a05', 'API-04-025', '交付项目·通过'],
  ['pm.project.sm0401-1-a06', 'API-04-026', '交付项目·归档'],
  ['pm.project.sm0401-1-a07', 'API-04-027', '交付项目·暂停'],
  ['pm.project.sm0401-1-a08', 'API-04-028', '交付项目·复工'],
  ['pm.project.sm0401-1-a09', 'API-04-029', '交付项目·终止'],
  // 模板 SM0404-1
  ['pm.template.sm0404-1-a01', 'API-04-030', '项目模板·启用'],
  ['pm.template.sm0404-1-a02', 'API-04-031', '项目模板·停用'],
  // 里程碑 SM0405-1
  ['pm.milestone.sm0405-1-a01', 'API-04-032', '里程碑·确认'],
  ['pm.milestone.sm0405-1-a02', 'API-04-033', '里程碑·撤销'],
  ['pm.milestone.sm0405-1-a03', 'API-04-034', '里程碑·取消'],
  // 需求 SM0406-1
  ['pm.requirement.sm0406-1-a01', 'API-04-035', '项目需求·核准'],
  ['pm.requirement.sm0406-1-a02', 'API-04-036', '项目需求·转变更'],
  ['pm.requirement.sm0406-1-a03', 'API-04-037', '项目需求·拒绝'],
  // 任务 SM0407-1
  ['pm.task.sm0407-1-a01', 'API-04-038', '项目任务·开始'],
  ['pm.task.sm0407-1-a02', 'API-04-039', '项目任务·阻塞'],
  ['pm.task.sm0407-1-a03', 'API-04-040', '项目任务·解除'],
  ['pm.task.sm0407-1-a04', 'API-04-041', '项目任务·提交'],
  ['pm.task.sm0407-1-a05', 'API-04-042', '项目任务·验证'],
  ['pm.task.sm0407-1-a06', 'API-04-043', '项目任务·退回'],
  ['pm.task.sm0407-1-a07', 'API-04-044', '项目任务·取消'],
  // 变更 SM0411-1
  ['pm.change.sm0411-1-a01', 'API-04-045', '项目变更·申请'],
  ['pm.change.sm0411-1-a02', 'API-04-046', '项目变更·驳回'],
  ['pm.change.sm0411-1-a03', 'API-04-047', '项目变更·请求确认'],
  ['pm.change.sm0411-1-a04', 'API-04-048', '项目变更·内部调整'],
  ['pm.change.sm0411-1-a05', 'API-04-049', '项目变更·确认'],
  ['pm.change.sm0411-1-a07', 'API-04-050', '项目变更·关闭'],
  // 缺陷 SM0412-1
  ['pm.defect.sm0412-1-a01', 'API-04-051', '项目缺陷·修复'],
  ['pm.defect.sm0412-1-a03', 'API-04-052', '项目缺陷·通过'],
  ['pm.defect.sm0412-1-a04', 'API-04-053', '项目缺陷·重开'],
  // 上线批次 SM0413-1
  ['pm.deployment.sm0413-1-a01', 'API-04-054', '项目上线批次·部署'],
  ['pm.deployment.sm0413-1-a02', 'API-04-055', '项目上线批次·验证'],
  ['pm.deployment.sm0413-1-a03', 'API-04-056', '项目上线批次·失败'],
  ['pm.deployment.sm0413-1-a04', 'API-04-057', '项目上线批次·回退'],
  // 验收轮次 SM0415-1
  ['pm.acceptance.sm0415-1-a03', 'API-04-058', '验收轮次·撤销'],
]

export const PROJECT_RULES: ReadonlyMap<string, ProjectRuleSpec> = new Map(
  RAW_PROJECT_RULES.map(([id, apiId, label]) => [id, { apiId, label }]),
)

export interface ProjectDecision {
  allowed: boolean
  apiId: string
  reason: string
}

export function decideProjectAction(
  me: MeInfo | null,
  ruleId: string,
  deniedRules?: ReadonlySet<string>,
): ProjectDecision {
  const spec = PROJECT_RULES.get(ruleId)
  if (!spec) {
    return { allowed: false, apiId: '', reason: '未登记的项目交付操作规则（fail-closed 拒绝）。' }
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

export function projectApiIdOf(ruleId: string): string {
  return PROJECT_RULES.get(ruleId)?.apiId || ''
}

/** 列表/详情读取权限点（API-04-059～094）fail-closed 判定。 */
export function canProjectApi(me: MeInfo | null, apiId: string): boolean {
  if (!me || !apiId) return false
  return hasPermission(me, apiId)
}
