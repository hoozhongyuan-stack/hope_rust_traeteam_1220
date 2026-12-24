import type { MeInfo } from '@/types/api'
import { ApiClientError, describeApiError } from '@/lib/http'
import { hasPermission } from '@/lib/permissions'

/**
 * B2 前端权限守卫（fail-closed，非安全边界，最终判定以服务端逐对象鉴权为准）：
 * 1. exact：me.permissions 明确包含对应 API 编号或 (resource, action)；
 * 2. proxy：后端 handler 鉴权的 (resource, action) 未收录于 B1_PERMISSIONS，导致 me_view 不投影该动作码
 *    （详见契约缺口 B2-FE-G09）。此时要求 me.permissions 至少具备列明的同域代理权限点，
 *    一旦服务端返回 403 立即写入会话内内存拒绝集合并隐藏/禁用入口，绝不重复发送请求。
 * 3. contract-gap：后端 routes.rs 未挂载该写接口，恒不可执行，任何情况下不发业务请求。
 */

export interface B2ActionRule {
  id: string
  label: string
  anyApiIds?: string[]
  anyPairs?: Array<[string, string]>
  proxy?: boolean
  gapCode?: string
  contractGap?: string
}

const RAW_RULES: B2ActionRule[] = [
  // 模块 01
  { id: 'site.create', label: '新建站点', anyApiIds: ['API-01-010'] },
  { id: 'site.copy', label: '复制站点', anyApiIds: ['API-01-010'] },
  { id: 'site.update', label: '修改站点基础资料', anyApiIds: ['API-01-034'] },
  { id: 'site.branding', label: '保存品牌与入口', anyApiIds: ['API-01-139'] },
  { id: 'site.enable', label: '站点启用', proxy: true, anyPairs: [['cms_site', 'sm0101-1-a01']], gapCode: 'B2-FE-G09' },
  { id: 'site.maintain', label: '站点维护', anyPairs: [['cms_site', 'sm0101-1-a04']] },
  { id: 'site.disable', label: '站点停用', proxy: true, anyPairs: [['cms_site', 'sm0101-1-a05']], gapCode: 'B2-FE-G09' },
  { id: 'site.recycle', label: '站点回收', proxy: true, anyPairs: [['cms_site', 'sm0101-1-a07']], gapCode: 'B2-FE-G09' },
  { id: 'site.restore', label: '站点恢复', anyPairs: [['cms_site', 'sm0101-1-a09']] },
  { id: 'domain.create', label: '申请域名绑定', anyApiIds: ['API-01-012'] },
  { id: 'page.create', label: '新建页面', anyApiIds: ['API-01-030'] },
  { id: 'page.update', label: '修改页面资料', anyApiIds: ['API-01-035'] },
  { id: 'decoration.save', label: '保存装修草稿', anyApiIds: ['API-01-013'] },
  { id: 'pageVersion.submit', label: '页面版本提审', anyPairs: [['cms_page_version', 'sm0106-1-a01']] },
  { id: 'pageVersion.approve', label: '页面版本通过', anyPairs: [['cms_page_version', 'sm0106-1-a04']] },
  {
    id: 'pageVersion.reject',
    label: '页面版本驳回',
    proxy: true,
    anyApiIds: ['API-01-052', 'API-01-055'],
    gapCode: 'B2-FE-G09',
  },
  {
    id: 'pageVersion.revise',
    label: '驳回版本修订回草稿',
    proxy: true,
    anyApiIds: ['API-01-052', 'API-01-055'],
    gapCode: 'B2-FE-G09',
  },
  { id: 'content.createVersion', label: '编制内容版本', anyApiIds: ['API-01-016'] },
  { id: 'content.publish', label: '内容主档发布', anyPairs: [['cms_content', 'sm0108-1-a01']] },
  { id: 'content.archive', label: '内容主档归档', anyPairs: [['cms_content', 'sm0108-1-a02']] },
  { id: 'content.restore', label: '内容主档恢复草稿', anyPairs: [['cms_content', 'sm0108-1-a03']] },
  { id: 'contentVersion.submit', label: '内容版本提审', anyPairs: [['cms_content_version', 'sm0110-1-a01']] },
  { id: 'contentVersion.approve', label: '内容版本通过', anyPairs: [['cms_content_version', 'sm0110-1-a04']] },
  {
    id: 'contentVersion.reject',
    label: '内容版本驳回',
    proxy: true,
    anyApiIds: ['API-01-063', 'API-01-066'],
    gapCode: 'B2-FE-G09',
  },
  {
    id: 'contentVersion.revise',
    label: '内容版本修订',
    proxy: true,
    anyApiIds: ['API-01-063', 'API-01-066'],
    gapCode: 'B2-FE-G09',
  },
  { id: 'form.create', label: '定义表单版本', anyApiIds: ['API-01-018'] },
  { id: 'form.enable', label: '启用表单', anyPairs: [['cms_form', 'sm0116-1-a01']] },
  { id: 'form.disable', label: '停用表单', anyPairs: [['cms_form', 'sm0116-1-a03']] },
  { id: 'submission.retry', label: '失败咨询重试', anyPairs: [['cms_submission', 'sm0119-1-a03']] },
  { id: 'submission.invalid', label: '原始咨询判无效', anyPairs: [['cms_submission', 'sm0119-1-a04']] },
  {
    id: 'inquiry.confirmCreate',
    label: '核实确认新建线索',
    proxy: true,
    anyApiIds: ['API-02-053', 'API-01-074'],
    gapCode: 'B2-FE-G09',
  },
  {
    id: 'inquiry.confirmAppend',
    label: '核实确认追加',
    proxy: true,
    anyApiIds: ['API-02-053', 'API-01-074'],
    gapCode: 'B2-FE-G09',
  },
  { id: 'inquiry.invalid', label: '交接结果判无效', anyPairs: [['crm_inquiry', 'sm0209-1-a03']] },
  { id: 'release.create', label: '创建发布批次', anyApiIds: ['API-01-022'] },
  { id: 'release.restore', label: '恢复历史发布', anyPairs: [['cms_release', 'restore']] },
  {
    id: 'file.upload',
    label: '上传受控文件',
    anyApiIds: ['API-15-007'],
  },
  { id: 'file.download', label: '下载受控文件', anyApiIds: ['API-15-009'] },
  { id: 'file.export', label: '申请受控 CSV 导出', anyApiIds: ['API-15-013'] },
  // 模块 02
  { id: 'lead.create', label: '新建线索', anyApiIds: ['API-02-002'] },
  { id: 'lead.assign', label: '批量分配线索', anyApiIds: ['API-02-003'] },
  { id: 'lead.update', label: '修改线索资料', anyApiIds: ['API-02-030'] },
  { id: 'lead.merge', label: '合并线索', anyApiIds: ['API-02-030'] },
  { id: 'lead.convert', label: '线索转化', anyApiIds: ['API-02-006'] },
  {
    id: 'lead.verify',
    label: '核实有效',
    proxy: true,
    anyApiIds: ['API-02-030'],
    gapCode: 'B2-FE-G09',
  },
  {
    id: 'lead.defer',
    label: '暂缓线索',
    proxy: true,
    anyApiIds: ['API-02-030'],
    gapCode: 'B2-FE-G09',
  },
  {
    id: 'lead.resume',
    label: '恢复跟进',
    proxy: true,
    anyApiIds: ['API-02-030'],
    gapCode: 'B2-FE-G09',
  },
  {
    id: 'lead.invalidate',
    label: '线索判无效',
    proxy: true,
    anyApiIds: ['API-02-030'],
    gapCode: 'B2-FE-G09',
  },
  { id: 'lead.toPool', label: '线索入公海', anyPairs: [['crm_lead', 'sm0201-2-a03']] },
  { id: 'pool.create', label: '新建公海池', anyApiIds: ['API-02-026'] },
  { id: 'pool.disable', label: '停用公海池', anyPairs: [['crm_pool', 'sm0211-1-a01']] },
  { id: 'pool.enable', label: '启用公海池', anyPairs: [['crm_pool', 'sm0211-1-a02']] },
  { id: 'pool.claim', label: '领取公海记录', anyApiIds: ['API-02-005'] },
  { id: 'customer.create', label: '登记客户', anyApiIds: ['API-02-007'] },
  { id: 'customer.update', label: '修改客户资料', anyApiIds: ['API-02-031'] },
  { id: 'customer.addContact', label: '登记客户联系人', anyApiIds: ['API-02-009', 'API-02-031'] },
  { id: 'customer.protect', label: '申请客户保护', anyApiIds: ['API-02-031'] },
  { id: 'customer.deleteRequest', label: '客户删除申请（进回收站）', anyApiIds: ['API-02-031'] },
  { id: 'customer.collaborator', label: '主管授予协作', anyPairs: [['crm_customer', 'collaborator']] },
  { id: 'customer.transfer', label: '转交客户', anyPairs: [['crm_customer', 'transfer']] },
  {
    id: 'review.collaborationRequest',
    label: '提交协作申请',
    proxy: true,
    anyPairs: [['crm_customer', 'read'], ['crm_lead', 'read']],
    gapCode: 'B2-FE-G09',
  },
  {
    id: 'review.ownershipAppeal',
    label: '提交归属申诉',
    proxy: true,
    anyPairs: [['crm_customer', 'read'], ['crm_lead', 'read']],
    gapCode: 'B2-FE-G09',
  },
  { id: 'review.approve', label: '复核裁定通过', anyPairs: [['crm_review', 'sm0216-1-a01']] },
  { id: 'review.reject', label: '复核裁定拒绝', anyPairs: [['crm_review', 'sm0216-1-a02']] },
  { id: 'review.withdraw', label: '撤回本人复核申请', anyPairs: [['crm_review', 'sm0216-1-a03']] },
  { id: 'follow.create', label: '登记实际跟进', anyApiIds: ['API-02-013'] },
  { id: 'follow.revise', label: '更正跟进记录', anyApiIds: ['API-02-022'] },
  { id: 'plan.create', label: '创建跟进计划', anyApiIds: ['API-02-014'] },
  { id: 'plan.complete', label: '完成跟进计划', anyPairs: [['crm_follow_plan', 'sm0220-1-a01']] },
  { id: 'plan.cancel', label: '取消跟进计划', anyPairs: [['crm_follow_plan', 'sm0220-1-a02']] },
  { id: 'opp.create', label: '新建商机', anyApiIds: ['API-02-015'] },
  { id: 'opp.update', label: '修改商机名称', anyApiIds: ['API-02-033'] },
  { id: 'opp.stage', label: '推进销售阶段', anyPairs: [['crm_opportunity', 'stage']] },
  { id: 'opp.pause', label: '暂停商机', anyPairs: [['crm_opportunity', 'sm0223-1-a01']] },
  { id: 'opp.activate', label: '激活商机', anyPairs: [['crm_opportunity', 'sm0223-1-a02']] },
  { id: 'opp.lose', label: '输单登记', anyPairs: [['crm_opportunity', 'sm0223-1-a06']] },
  { id: 'quote.create', label: '编制报价版本', anyApiIds: ['API-02-018'] },
  { id: 'quote.submitReview', label: '报价提交送审', anyPairs: [['crm_quote', 'sm0228-1-a01']] },
  { id: 'quote.issue', label: '报价直接出具（免审）', anyPairs: [['crm_quote', 'sm0228-1-a02']] },
  { id: 'quote.voidDraft', label: '作废草稿报价', anyPairs: [['crm_quote', 'sm0228-1-a09']] },
  {
    id: 'quote.voidActive',
    label: '作废当前有效报价',
    proxy: true,
    anyApiIds: ['API-02-077'],
    gapCode: 'B2-FE-G09',
  },
  { id: 'quote.deliver', label: '投递发送报价', anyPairs: [['crm_quote', 'deliver']] },
  { id: 'todo.readTarget', label: '打开待办原单', anyPairs: [['desk_todo', 'read']] },
  // 契约未挂载动作：恒禁用且经守卫拒绝执行（任何权限都不可绕过）
  { id: 'domain.unbind', label: '解绑域名', contractGap: '域名解绑接口 API-01-042 未在 routes.rs 挂载（B2-FE-G02），不发请求。', gapCode: 'B2-FE-G02' },
  { id: 'cmsDir.create', label: '新建栏目', contractGap: '栏目新建接口 API-01-015 未在 routes.rs 挂载（B2-FE-G03），不发请求。', gapCode: 'B2-FE-G03' },
  { id: 'cmsDir.sort', label: '栏目拖拽排序保存', contractGap: '栏目排序/修改接口未定义（TBD-14 / B2-FE-G03），禁止拖拽后假保存。', gapCode: 'B2-FE-G03' },
  { id: 'crmMerge.submit', label: '提交客户合并', contractGap: '客户合并申请接口 API-02-010 未在 routes.rs 挂载（B2-FE-G13），不发请求。', gapCode: 'B2-FE-G13' },
  { id: 'demo.create', label: '预约产品演示', contractGap: '产品演示业务写接口按 TECH §12.7 顺延未挂载（B2-FE-G15），不发请求。', gapCode: 'B2-FE-G15' },
  { id: 'pipeline.create', label: '新建销售流程', contractGap: '销售流程新建接口 API-02-028 未在 routes.rs 挂载（B2-FE-G15），不发请求。', gapCode: 'B2-FE-G15' },
]

export const B2_ACTION_RULES: ReadonlyMap<string, B2ActionRule> = new Map(RAW_RULES.map((r) => [r.id, r]))

function matchPair(me: MeInfo, resource: string, action: string): boolean {
  return (me.permissions || []).some(
    (p) => (p.resource === resource && (p.action === action || p.action === '*')) || (p.resource === '*' && p.action === '*'),
  )
}

export interface ActionDecision {
  allowed: boolean
  mode: 'exact' | 'proxy' | 'denied' | 'contract-gap' | 'no-permission'
  reason: string
  gapCode?: string
}

export function decideAction(me: MeInfo | null, ruleId: string, deniedRules?: ReadonlySet<string>): ActionDecision {
  const rule = B2_ACTION_RULES.get(ruleId)
  if (!rule) return { allowed: false, mode: 'denied', reason: '未登记的操作规则（fail-closed 拒绝）' }
  if (rule.contractGap) {
    return { allowed: false, mode: 'contract-gap', reason: rule.contractGap, gapCode: rule.gapCode }
  }
  if (deniedRules?.has(ruleId)) {
    return { allowed: false, mode: 'denied', reason: '服务端已返回 403 拒绝，本次会话已锁定该入口，不再重复发送请求。' }
  }
  if (!me) return { allowed: false, mode: 'no-permission', reason: '未登录或会话未恢复，无法确认操作权限。' }

  const hitApi = (rule.anyApiIds || []).find((id) => hasPermission(me, id))
  const hitPair = (rule.anyPairs || []).find(([res, act]) => matchPair(me, res, act))

  if (!rule.proxy) {
    if (hitPair) return { allowed: true, mode: 'exact', reason: 'me.permissions 匹配资源与动作权限点。' }
    if (hitApi) return { allowed: true, mode: 'exact', reason: `me.permissions 包含 ${hitApi}。` }
    return { allowed: false, mode: 'no-permission', reason: `当前账号缺少「${rule.label}」所需权限点，入口按权限裁剪。` }
  }

  if (hitPair || hitApi) {
    return {
      allowed: true,
      mode: 'proxy',
      gapCode: rule.gapCode,
      reason: '动作码未收录于权限点投影目录，已按同域权限点显示入口；服务端逐对象鉴权兜底，403 后自动锁定。',
    }
  }
  return { allowed: false, mode: 'no-permission', reason: `当前账号缺少「${rule.label}」入口所需的 me.permissions 权限点。` }
}

export interface GuardedActionHooks {
  onForbidden?: (ruleId: string, err: ApiClientError) => void
  onVersionConflict?: (ruleId: string, err: ApiClientError) => void
}

/**
 * 所有 B2 写操作必须经此守卫执行：
 * - 权限未通过 / 契约缺口 / 已 403 锁定：不调用 task（保证零业务请求）；
 * - 抛出的错误统一补充可读文案，并在 403/412/428 时触发对应钩子。
 */
export async function runGuardedAction<T>(
  me: MeInfo | null,
  ruleId: string,
  task: () => Promise<T>,
  options: {
    deniedRules?: ReadonlySet<string>
    hooks?: GuardedActionHooks
  } = {},
): Promise<{ executed: false; decision: ActionDecision } | { executed: true; value: T }> {
  const decision = decideAction(me, ruleId, options.deniedRules)
  if (!decision.allowed) {
    return { executed: false, decision }
  }
  try {
    const value = await task()
    return { executed: true, value }
  } catch (err) {
    if (err instanceof ApiClientError) {
      if (err.status === 403) options.hooks?.onForbidden?.(ruleId, err)
      if (err.status === 412 || err.status === 428) options.hooks?.onVersionConflict?.(ruleId, err)
    }
    throw err
  }
}

export function formatActionError(err: unknown): string {
  return describeApiError(err)
}

export function containsUnsafeMarkup(value: unknown): boolean {
  if (typeof value === 'string') {
    const s = value.toLowerCase()
    return s.includes('<script') || s.includes('javascript:') || s.includes('vbscript:')
  }
  if (Array.isArray(value)) return value.some(containsUnsafeMarkup)
  if (value && typeof value === 'object') {
    return Object.entries(value as Record<string, unknown>).some(([k, v]) => {
      const kl = k.toLowerCase()
      return (kl.startsWith('on') && kl.length > 2) || containsUnsafeMarkup(v)
    })
  }
  return false
}

export function normalizeHost(host: string): string {
  return host.trim().toLowerCase().replace(/\.$/, '')
}

export function isValidDomainHost(host: string): boolean {
  const h = normalizeHost(host)
  if (!h || h.length > 253 || h.includes('://') || h.includes('/') || h.includes(' ')) return false
  return /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?(\.[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)*$/.test(h) || h === 'localhost'
}

export function isSafeInternalRedirect(target: string): boolean {
  const t = target.trim()
  return t.startsWith('/') && !t.startsWith('//') && !t.includes('\\') && !/[\r\n]/.test(t)
}
