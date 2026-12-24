import type { TagTone } from '@/lib/stateMachine'
import { parseServerTime, todayInBusinessTz } from '@/lib/time'
import { isMaskedValue } from '@/lib/mask'
import { addDecimal, roundDecimal } from '@/lib/decimal'
import { asRow, enumLabel, formatFieldText, str, type Row } from '@/lib/b2Types'
import { isSafeInternalRedirect } from '@/lib/b2Permissions'

export type DueFilter = 'all' | 'today' | 'late' | 'week'

export const DUE_FILTER_LABELS: Record<DueFilter, string> = {
  all: '全部',
  today: '今日截止',
  late: '逾期',
  week: '未来七天',
}

/** 本地到期筛选（后端 API-13-003 未解析 due 参数，基于已返回的本人待办 due_at 计算，见 B2-FE-G11）。 */
export function filterByDue<T extends Row>(items: T[], due: DueFilter, nowMs: number): T[] {
  if (due === 'all') return [...items]
  const todayStr = todayInBusinessTz(new Date(nowMs))
  const todayStartMs = parseServerTime(`${todayStr}T00:00:00+08:00`)?.getTime() ?? nowMs
  const weekEnd = todayStartMs + 7 * 86_400_000
  return items.filter((item) => {
    const d = parseServerTime(typeof item.due_at === 'string' ? item.due_at : null)
    if (!d) return false
    const ms = d.getTime()
    if (due === 'late') return ms < nowMs
    if (due === 'today') return todayInBusinessTz(d) === todayStr
    return ms >= todayStartMs && ms <= weekEnd
  })
}

export function dueGroupOf(value: unknown, nowMs: number): DueFilter | 'future' {
  const d = parseServerTime(typeof value === 'string' ? value : null)
  if (!d) return 'future'
  const ms = d.getTime()
  if (ms < nowMs) return 'late'
  if (todayInBusinessTz(d) === todayInBusinessTz(new Date(nowMs))) return 'today'
  if (ms <= nowMs + 7 * 86_400_000) return 'week'
  return 'future'
}

export function overdueText(value: unknown, nowMs: number): string {
  const d = parseServerTime(typeof value === 'string' ? value : null)
  if (!d) return ''
  const diffMs = nowMs - d.getTime()
  if (diffMs <= 0) return ''
  const hours = Math.floor(diffMs / 3_600_000)
  if (hours >= 24) return `已逾期 ${Math.floor(hours / 24)} 天`
  if (hours >= 1) return `已逾期 ${hours} 小时`
  return `已逾期 ${Math.max(1, Math.floor(diffMs / 60_000))} 分钟`
}

export function urgencyView(value: unknown): { label: string; tone: TagTone } {
  if (typeof value === 'number' && Number.isFinite(value)) {
    if (value >= 30) return { label: `紧急（${value}）`, tone: 'danger' }
    if (value >= 20) return { label: `高优先（${value}）`, tone: 'warning' }
    return { label: `普通（${value}）`, tone: 'info' }
  }
  const s = String(value ?? '').toLowerCase()
  if (['urgent', 'high', '紧急', '高'].some((k) => s.includes(k))) return { label: String(value), tone: 'danger' }
  if (s === 'medium' || s === '中') return { label: String(value), tone: 'warning' }
  return { label: value ? String(value) : '普通', tone: 'info' }
}

export function todoSourceLabel(row: Row): string {
  const node = str(row, 'node_key')
  const obj = str(row, 'object_type')
  if (node === 'first_follow') return 'CRM 线索 · 首跟响应'
  if (node === 'follow_plan') return 'CRM 跟进计划'
  if (obj === 'crm_lead') return 'CRM 线索'
  if (obj === 'crm_customer') return 'CRM 客户'
  if (obj === 'crm_follow_plan' || obj === 'crm_follow') return 'CRM 跟进'
  if (obj === 'crm_quote') return 'CRM 报价'
  if (obj === 'crm_demo') return 'CRM 演示'
  if (obj === 'crm_review') return 'CRM 归属复核'
  if (obj === 'cms_submission') return '官网表单线索交接'
  return obj ? `CRM 业务（${obj}）` : 'CRM 业务'
}

export type TodoCardKey = 'first_lead' | 'today_follow' | 'reclaim' | 'demo' | 'quote' | 'inquiry'

export function todoCardKeyOf(row: Row): TodoCardKey | 'other' {
  const node = str(row, 'node_key').toLowerCase()
  const obj = str(row, 'object_type').toLowerCase()
  const title = str(row, 'title')
  if (node === 'first_follow' || title.includes('首次跟进')) return 'first_lead'
  if (node.includes('reclaim') || title.includes('回收')) return 'reclaim'
  if (node === 'follow_plan' || obj.includes('follow') || obj.includes('plan')) return 'today_follow'
  if (obj.includes('demo') || title.includes('演示')) return 'demo'
  if (obj.includes('quote') || title.includes('报价')) return 'quote'
  if (obj.includes('inquiry') || obj.includes('submission')) return 'inquiry'
  return 'other'
}

export interface TodoCardSpec {
  key: TodoCardKey
  title: string
  hint: string
  drillPath: string
  required?: boolean
}

export const CRM_TODO_CARDS: TodoCardSpec[] = [
  { key: 'first_lead', title: '新分配线索首跟', hint: '24h 首跟窗口与有效双向响应待办', drillPath: '/desk/todos?card=first_lead', required: true },
  { key: 'today_follow', title: '今日及逾期跟进', hint: '跟进计划到期与逾期事项', drillPath: '/desk/todos?card=today_follow&due=today', required: true },
  { key: 'reclaim', title: '回收预警', hint: '临期未有效跟进与公海回收风险', drillPath: '/desk/todos?card=reclaim', required: true },
  { key: 'demo', title: '今日演示安排', hint: '按原单业务日期与状态核对', drillPath: '/crm/demos?due=today' },
  { key: 'quote', title: '到期报价提醒', hint: '当前有效报价临期提醒与原单', drillPath: '/crm/quotes?due=expiring' },
]

export function countTodoCards(items: Row[]): Record<TodoCardKey, number> {
  const out: Record<TodoCardKey, number> = {
    first_lead: 0,
    today_follow: 0,
    reclaim: 0,
    demo: 0,
    quote: 0,
    inquiry: 0,
  }
  for (const item of items) {
    if (item.status && item.status !== 'open') continue
    const k = todoCardKeyOf(item)
    if (k !== 'other') out[k] += 1
  }
  return out
}

export function filterTodosForCard(items: Row[], card: string, nowMs: number): Row[] {
  const openItems = items.filter((i) => !i.status || i.status === 'open')
  switch (card) {
    case 'first_lead':
      return openItems.filter((i) => todoCardKeyOf(i) === 'first_lead')
    case 'today_follow':
      return openItems.filter((i) => {
        const k = todoCardKeyOf(i)
        return (k === 'today_follow' || k === 'first_lead') && dueGroupOf(i.due_at, nowMs) !== 'week' && dueGroupOf(i.due_at, nowMs) !== 'future'
      })
    case 'reclaim':
      return openItems.filter((i) => todoCardKeyOf(i) === 'reclaim')
    case 'demo':
      return openItems.filter((i) => todoCardKeyOf(i) === 'demo')
    case 'quote':
      return openItems.filter((i) => todoCardKeyOf(i) === 'quote')
    default:
      return openItems
  }
}

const TODO_ROUTE_MAP: Record<string, (id: string) => string> = {
  crm_lead: (id) => `/crm/leads?focus=${id}`,
  crm_customer: (id) => `/crm/customers?focus=${id}`,
  crm_follow_plan: (id) => `/crm/follows?focus=${id}`,
  crm_follow: (id) => `/crm/follows?focus=${id}`,
  crm_opportunity: (id) => `/crm/opportunities?focus=${id}`,
  crm_quote: (id) => `/crm/quotes?focus=${id}`,
  crm_demo: (id) => `/crm/demos?focus=${id}`,
  crm_review: (id) => `/crm/ownership?focus=${id}`,
  cms_submission: (id) => `/cms/forms?focus=${id}`,
}

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

export function safeTodoRoute(objectType: unknown, objectId: unknown): string | null {
  const t = typeof objectType === 'string' ? objectType : ''
  const id = typeof objectId === 'string' ? objectId : ''
  if (!UUID_RE.test(id)) return null
  const builder = TODO_ROUTE_MAP[t]
  return builder ? builder(id) : null
}

export function resolveTodoTargetNavigation(targetData: unknown, fallbackRow?: Row): { ok: boolean; route?: string; reason?: string } {
  const data = asRow(targetData)
  if (typeof data.route === 'string' && data.route.trim()) {
    const r = data.route.trim()
    if (!isSafeInternalRedirect(r) || r.startsWith('/crm/') === false && r.startsWith('/cms/') === false && r.startsWith('/desk/') === false) {
      return { ok: false, reason: '服务端返回的目标地址不是允许的站内业务路径，已阻止跳转。' }
    }
    return { ok: true, route: r }
  }
  const objType = data.object_type ?? fallbackRow?.object_type
  const objId = data.object_id ?? fallbackRow?.object_id
  const route = safeTodoRoute(objType, objId)
  if (!route) return { ok: false, reason: '原单类型暂未配置后台跳转路由或对象标识无效。' }
  return { ok: true, route }
}

export interface TransitionOption {
  label: string
  act: string
  ruleId: string
  reasonDefault: string
  danger?: boolean
  disabledReason?: string
  bodyKind?: 'reason' | 'leadPool' | 'planComplete' | 'inquiry' | 'followRequired'
}

/** 按当前行状态精确选择后端支持的 URL 动作尾码（差异见 b2Catalog B2-FE-G10）。 */
export function transitionsForRow(kind: string, row: Row): TransitionOption[] {
  const status = str(row, kind === 'cms_submission' ? 'process_state' : kind === 'page_version' || kind === 'content' ? 'state' : kind === 'plan' ? 'state' : 'status')
  const state = str(row, 'state')
  switch (kind) {
    case 'site': {
      const out: TransitionOption[] = []
      if (['draft', 'disabled', 'maintenance'].includes(status)) {
        const act = status === 'draft' ? 'sm0101-1-a01' : status === 'disabled' ? 'sm0101-1-a02' : 'sm0101-1-a03'
        out.push({ label: '启用', act, ruleId: 'site.enable', reasonDefault: '站点资料与主域检查完成，启用访问' })
      }
      if (status === 'active') {
        out.push({ label: '维护', act: 'sm0101-1-a04', ruleId: 'site.maintain', reasonDefault: '进入例行维护窗口' })
      }
      if (status === 'active' || status === 'maintenance') {
        const act = status === 'active' ? 'sm0101-1-a05' : 'sm0101-1-a06'
        out.push({ label: '停用', act, ruleId: 'site.disable', reasonDefault: '暂停站点对外访问', danger: true })
      }
      if (status === 'disabled' || status === 'draft') {
        const act = status === 'disabled' ? 'sm0101-1-a07' : 'sm0101-1-a08'
        out.push({ label: '回收', act, ruleId: 'site.recycle', reasonDefault: '站点归档回收，保留配置', danger: true })
      }
      if (status === 'recycled') {
        out.push({ label: '恢复', act: 'sm0101-1-a09', ruleId: 'site.restore', reasonDefault: '恢复至停用态待核验后重新启用' })
      }
      return out
    }
    case 'page_version': {
      const out: TransitionOption[] = []
      if (status === 'draft') out.push({ label: '提审', act: 'sm0106-1-a01', ruleId: 'pageVersion.submit', reasonDefault: '装修草稿提交审核' })
      if (status === 'review') {
        out.push({ label: '通过', act: 'sm0106-1-a04', ruleId: 'pageVersion.approve', reasonDefault: '内容与脱敏核验通过，进入待发布' })
        out.push({ label: '驳回', act: 'sm0106-1-a02', ruleId: 'pageVersion.reject', reasonDefault: '退回修改：请说明调整意见', danger: true })
      }
      if (status === 'rejected') out.push({ label: '修订回草稿', act: 'sm0106-1-a03', ruleId: 'pageVersion.revise', reasonDefault: '按审核意见修订后重新编辑' })
      return out
    }
    case 'content_version': {
      const out: TransitionOption[] = []
      if (status === 'draft') out.push({ label: '提审', act: 'sm0110-1-a01', ruleId: 'contentVersion.submit', reasonDefault: '内容版本提交审核' })
      if (status === 'review') {
        out.push({ label: '通过', act: 'sm0110-1-a04', ruleId: 'contentVersion.approve', reasonDefault: '人工审核通过（AI 稿须已人工确认）' })
        out.push({ label: '驳回', act: 'sm0110-1-a02', ruleId: 'contentVersion.reject', reasonDefault: '退回修改：请填写驳回依据', danger: true })
      }
      if (status === 'rejected') out.push({ label: '修订', act: 'sm0110-1-a03', ruleId: 'contentVersion.revise', reasonDefault: '修订驳回内容回草稿' })
      return out
    }
    case 'content': {
      if (status === 'draft') return [{ label: '发布主档', act: 'sm0108-1-a01', ruleId: 'content.publish', reasonDefault: '内容主档启用发布' }]
      if (status === 'active') return [{ label: '归档', act: 'sm0108-1-a02', ruleId: 'content.archive', reasonDefault: '撤回公开引用并归档主档', danger: true }]
      if (status === 'archived') return [{ label: '恢复草稿', act: 'sm0108-1-a03', ruleId: 'content.restore', reasonDefault: '归档内容恢复为草稿（不直接复活线上）' }]
      return []
    }
    case 'form': {
      if (status === 'draft' || status === 'disabled') {
        return [{ label: '启用', act: 'sm0116-1-a01', ruleId: 'form.enable', reasonDefault: '表单校验通过并启用（同编码旧启用版自动停用）' }]
      }
      if (status === 'active') return [{ label: '停用', act: 'sm0116-1-a03', ruleId: 'form.disable', reasonDefault: '停止该表单对外受理，保留历史提交', danger: true }]
      return []
    }
    case 'cms_submission': {
      const out: TransitionOption[] = []
      if (status === 'failed') {
        out.push({ label: '核对回执后重试', act: 'sm0119-1-a03', ruleId: 'submission.retry', reasonDefault: '已核对 CRM 回执，沿用原提交号重试交接' })
      }
      if (status === 'pending' || status === 'failed') {
        out.push({
          label: '判无效',
          act: 'sm0119-1-a04',
          ruleId: 'submission.invalid',
          reasonDefault: '判定为无效咨询/垃圾信息，保留原始记录',
          danger: true,
        })
      }
      return out
    }
    case 'inquiry': {
      if (str(row, 'result') !== 'review') return []
      return [
        { label: '确认为新建线索', act: 'sm0209-1-a01', ruleId: 'inquiry.confirmCreate', reasonDefault: '人工核实无重复，确认新建线索', bodyKind: 'inquiry' },
        { label: '确认追加已有档案', act: 'sm0209-1-a02', ruleId: 'inquiry.confirmAppend', reasonDefault: '人工核实为已有身份，追加到既有线索/客户', bodyKind: 'inquiry' },
        { label: '判无效', act: 'sm0209-1-a03', ruleId: 'inquiry.invalid', reasonDefault: '人工核实为无效信息', danger: true, bodyKind: 'inquiry' },
      ]
    }
    case 'lead': {
      const out: TransitionOption[] = []
      if (status === 'working') {
        out.push({ label: '核实有效', act: 'sm0201-1-a02', ruleId: 'lead.verify', reasonDefault: '需求属实，核实为有效线索', bodyKind: 'reason' })
      } else if (status === 'deferred') {
        out.push({ label: '核实恢复有效', act: 'sm0201-1-a03', ruleId: 'lead.verify', reasonDefault: '暂缓解除，核实需求有效', bodyKind: 'reason' })
        out.push({ label: '恢复跟进', act: 'sm0201-1-a06', ruleId: 'lead.resume', reasonDefault: '客户重启采购计划，恢复跟进', bodyKind: 'reason' })
      } else if (status === 'valid') {
        out.push({ label: '暂缓', act: 'sm0201-1-a05', ruleId: 'lead.defer', reasonDefault: '暂无近期采购计划，转入暂缓', bodyKind: 'reason' })
      }
      if (status === 'working') {
        out.push({ label: '暂缓', act: 'sm0201-1-a04', ruleId: 'lead.defer', reasonDefault: '客户暂无明确采购排期，暂缓跟进', bodyKind: 'reason' })
      }
      if (['new', 'working', 'deferred', 'valid'].includes(status)) {
        const map: Record<string, string> = {
          new: 'sm0201-1-a08',
          working: 'sm0201-1-a09',
          deferred: 'sm0201-1-a10',
          valid: 'sm0201-1-a11',
        }
        out.push({ label: '判无效', act: map[status], ruleId: 'lead.invalidate', reasonDefault: '', danger: true, bodyKind: 'reason' })
      }
      if (str(row, 'assignment') !== 'pool' && !['converted', 'invalid'].includes(status)) {
        out.push({ label: '入公海池', act: 'sm0201-2-a03', ruleId: 'lead.toPool', reasonDefault: '按公海规则调整归属入池', bodyKind: 'leadPool' })
      }
      return out
    }
    case 'pool': {
      const enabled = Boolean(row.enabled)
      return enabled
        ? [{ label: '停用', act: 'sm0211-1-a01', ruleId: 'pool.disable', reasonDefault: '暂停池参与分配与领取' }]
        : [{ label: '启用', act: 'sm0211-1-a02', ruleId: 'pool.enable', reasonDefault: '恢复公海池启用' }]
    }
    case 'plan': {
      if (state !== 'open') return []
      return [
        { label: '完成计划', act: 'sm0220-1-a01', ruleId: 'plan.complete', reasonDefault: '已产生关联真实跟进记录，完成计划', bodyKind: 'planComplete' },
        { label: '取消计划', act: 'sm0220-1-a02', ruleId: 'plan.cancel', reasonDefault: '事项取消，撤下提醒（不重置回收时钟）', danger: true },
      ]
    }
    case 'opportunity': {
      if (state === 'open') {
        return [
          { label: '暂停', act: 'sm0223-1-a01', ruleId: 'opp.pause', reasonDefault: '' },
          { label: '输单', act: 'sm0223-1-a06', ruleId: 'opp.lose', reasonDefault: '', danger: true },
        ]
      }
      if (state === 'paused') {
        return [
          { label: '激活', act: 'sm0223-1-a02', ruleId: 'opp.activate', reasonDefault: '重新激活商机，明确下一步推进计划' },
          { label: '输单', act: 'sm0223-1-a06', ruleId: 'opp.lose', reasonDefault: '', danger: true },
        ]
      }
      return []
    }
    case 'quote': {
      if (status === 'draft') {
        return [
          { label: '直接出具（免审）', act: 'sm0228-1-a02', ruleId: 'quote.issue', reasonDefault: '符合免审条件，直接出具生效' },
          { label: '提交送审', act: 'sm0228-1-a01', ruleId: 'quote.submitReview', reasonDefault: '折扣/条件超出免审范围，提交审批' },
          { label: '作废', act: 'sm0228-1-a09', ruleId: 'quote.voidDraft', reasonDefault: '草稿作废不再使用', danger: true },
        ]
      }
      if (status === 'pending') {
        return [
          { label: '批准（后端未验审批凭据）', act: 'sm0228-1-a03', ruleId: '', reasonDefault: '', disabledReason: '服务端 a03 分支未校验审批凭据（缺口 TBD-03，审批中心属 B5），前端不开放绕过审批的按钮；建议草稿走免审直出具。' },
          { label: '驳回', act: 'sm0228-1-a04', ruleId: '', reasonDefault: '', disabledReason: '服务端报价状态机未实现 a04 驳回边（仅支持 a01/a02/a03/a09/a10），请新建草稿版本替代。' },
        ]
      }
      if (status === 'active') {
        return [{ label: '作废当前有效报价', act: 'sm0228-1-a10', ruleId: 'quote.voidActive', reasonDefault: '作废当前有效报价并清除当前标记', danger: true }]
      }
      if (status === 'confirmed') {
        return [{ label: '作废', act: 'sm0228-1-a11', ruleId: '', reasonDefault: '', disabledReason: '服务端 transition_quote 未实现 confirmed 作废（a11）边（契约缺口）。' }]
      }
      return []
    }
    default:
      return []
  }
}

export function leadMatrix(row: Row): { canAssign: boolean; canConvert: boolean; canMerge: boolean; assignHint: string } {
  const status = str(row, 'status')
  const assignment = str(row, 'assignment')
  const merged = Boolean(row.merged_to)
  const terminal = status === 'converted' || status === 'invalid' || merged
  const canAssign = !terminal && (assignment === 'pending' || assignment === 'assigned')
  const canConvert = status === 'valid' && !merged
  const canMerge = !terminal && !row.merged_to
  const assignHint = terminal
    ? '已转化/已无效/已合并线索不可分配'
    : assignment === 'pool'
      ? '公海线索请通过公海池领取，不走主管私海分配'
      : ''
  return { canAssign, canConvert, canMerge, assignHint }
}

export interface BatchAssignItem {
  lead_id: string
  row_version: number
  employee_id: string
}

/** 批量分配部分失败后：仅保留失败行并绑定重读到的最新 row_version。 */
export function buildFailedAssignRetry(
  previousItems: BatchAssignItem[],
  responseData: unknown,
  freshLeadsById: Map<string, Row>,
): { results: Row[]; retryItems: BatchAssignItem[]; failedLeadIds: string[] } {
  const data = asRow(responseData)
  const rawResults = Array.isArray(data.results) ? data.results.map(asRow) : []
  const okIds = new Set<string>()
  for (const r of rawResults) {
    const id = str(r, 'id') || str(r, 'lead_id')
    if (r.ok === true && id) okIds.add(id)
  }
  const failedLeadIds: string[] = []
  const retryItems: BatchAssignItem[] = []
  for (const item of previousItems) {
    if (okIds.has(item.lead_id)) continue
    const fresh = freshLeadsById.get(item.lead_id)
    if (!fresh) continue
    failedLeadIds.push(item.lead_id)
    retryItems.push({
      lead_id: item.lead_id,
      row_version: typeof fresh.row_version === 'number' ? (fresh.row_version as number) : item.row_version,
      employee_id: item.employee_id,
    })
  }
  return { results: rawResults, retryItems, failedLeadIds }
}

export function deriveTermState(startsAt: unknown, endsAt: unknown, revokedAt: unknown, nowMs: number): 'future' | 'active' | 'expired' | 'revoked' {
  if (revokedAt) return 'revoked'
  const s = parseServerTime(typeof startsAt === 'string' ? startsAt : null)?.getTime()
  const e = parseServerTime(typeof endsAt === 'string' ? endsAt : null)?.getTime()
  if (s !== undefined && s > nowMs) return 'future'
  if (e !== undefined && e <= nowMs) return 'expired'
  return 'active'
}

export function leadTimers(row: Row, nowMs: number): { firstFollow: string; firstOverdue: boolean; reclaim: string; reclaimOverdue: boolean } {
  const assigned = parseServerTime(typeof row.assigned_at === 'string' ? row.assigned_at : null)?.getTime()
  const attempted = Boolean(row.first_attempt_at)
  let firstFollow = '未分配，暂无首跟时限'
  let firstOverdue = false
  if (assigned !== undefined) {
    if (attempted) {
      firstFollow = row.first_response_at ? '已完成首次有效响应' : '已首次尝试，待有效双向响应'
    } else {
      const dueMs = assigned + 24 * 3_600_000
      firstOverdue = nowMs > dueMs
      const hrs = Math.abs(Math.round((dueMs - nowMs) / 3_600_000))
      firstFollow = firstOverdue ? `首跟尝试已超时约 ${hrs}h` : `24h 首跟剩余约 ${hrs}h`
    }
  }
  const reclaimD = parseServerTime(typeof row.reclaim_at === 'string' ? row.reclaim_at : null)
  let reclaim = '—'
  let reclaimOverdue = false
  if (reclaimD) {
    const diff = reclaimD.getTime() - nowMs
    reclaimOverdue = diff <= 0
    const days = Math.floor(Math.abs(diff) / 86_400_000)
    reclaim = reclaimOverdue ? `已过回收复核时点（约 ${days} 天）` : `距回收复核约 ${days} 天`
  }
  return { firstFollow, firstOverdue, reclaim, reclaimOverdue }
}

export const QUOTE_FORBIDDEN_KEYS = [
  'cost',
  'bottom_price',
  'floor_price',
  'commission',
  'approval_comment',
  'pwd_hash',
  'token_hash',
  'access_hash',
]

export function findForbiddenQuoteKeys(value: unknown): string[] {
  const found = new Set<string>()
  const walk = (v: unknown) => {
    if (Array.isArray(v)) {
      v.forEach(walk)
      return
    }
    if (v && typeof v === 'object') {
      for (const [k, child] of Object.entries(v as Row)) {
        if (QUOTE_FORBIDDEN_KEYS.includes(k.toLowerCase())) found.add(k)
        walk(child)
      }
    }
  }
  walk(value)
  return Array.from(found).sort()
}

export interface CustomerQuoteLineView {
  title: string
  qty: string
  unit: string
  unit_price: string
  tax_rate: string
  amount: string
}

export interface CustomerQuoteView {
  code: string
  revision: number
  valid_until: string
  total: string
  status: string
  confirmed_at: string | null
  current_flag: boolean
  delivery_id?: string | null
  lines: CustomerQuoteLineView[]
  terms: Array<{ label: string; value: string }>
}

const TERM_LABELS: Record<string, string> = {
  license: '授权方式',
  delivery: '交付说明',
  payment: '付款方式',
  scope: '服务范围',
  service: '服务内容',
  note: '商务说明',
  remark: '备注说明',
  delivery_note: '交付备注',
  payment_method: '结算方式',
  terms: '商务条款',
}

/** 严格白名单投影：员工侧/客户侧原始报价对象 -> 对客安全只读视图（剔除内部成本、底价、折扣审批意见等）。 */
export function projectCustomerQuote(quoteInput: unknown, staffLines?: Row[]): CustomerQuoteView {
  const q = asRow(quoteInput)
  const rawLines = Array.isArray(q.lines) ? q.lines.map(asRow) : asRowArray(staffLines)
  const lines: CustomerQuoteLineView[] = rawLines.map((l) => ({
    title: str(l, 'title'),
    qty: str(l, 'qty') || str(l, 'quantity') || '—',
    unit: str(l, 'unit'),
    unit_price: str(l, 'unit_price') || str(l, 'price') || '0.00',
    tax_rate: str(l, 'tax_rate') || '0',
    amount: str(l, 'amount') || '0.00',
  }))
  const termsRaw = asRow(q.terms)
  const terms: Array<{ label: string; value: string }> = []
  for (const key of Object.keys(TERM_LABELS)) {
    const v = termsRaw[key]
    if (typeof v === 'string' && v.trim()) {
      terms.push({ label: TERM_LABELS[key], value: v.trim() })
    }
  }
  return {
    code: str(q, 'code') || '—',
    revision: typeof q.revision === 'number' ? q.revision : Number(q.revision) || 1,
    valid_until: str(q, 'valid_until').slice(0, 10),
    total: str(q, 'total') || '0.00',
    status: str(q, 'status'),
    confirmed_at: typeof q.confirmed_at === 'string' ? q.confirmed_at : null,
    current_flag: q.current_flag === undefined ? true : Boolean(q.current_flag),
    delivery_id: typeof q.delivery_id === 'string' ? q.delivery_id : undefined,
    lines,
    terms,
  }
}

function asRowArray(v: Row[] | undefined): Row[] {
  return Array.isArray(v) ? v : []
}

export interface ConflictDiffRow {
  key: string
  label: string
  mine: string
  server: string
  differs: boolean
}

export function buildConflictRows(localBody: Row, latest: Row, labels: Record<string, string> = {}): ConflictDiffRow[] {
  return Object.keys(localBody)
    .filter((k) => localBody[k] !== undefined)
    .map((k) => ({
      key: k,
      label: labels[k] || k,
      mine: formatFieldText(k, localBody[k]),
      server: formatFieldText(k, latest[k]),
      differs: JSON.stringify(localBody[k]) !== JSON.stringify(latest[k]),
    }))
}

export function buildPatchBody(
  draft: Row,
  baseline: Row,
  allowedKeys: string[],
): { ok: boolean; body: Row; error?: string } {
  const body: Row = {}
  for (const k of allowedKeys) {
    if (!Object.prototype.hasOwnProperty.call(draft, k)) continue
    const v = draft[k]
    if (v === undefined) continue
    if (isMaskedValue(baseline[k]) || isMaskedValue(v)) continue
    if (typeof v === 'string') {
      if (v.trim() !== String(baseline[k] ?? '').trim()) body[k] = v.trim()
    } else if (JSON.stringify(v) !== JSON.stringify(baseline[k])) {
      body[k] = v
    }
  }
  if (Object.keys(body).length === 0) {
    return { ok: false, body, error: '请至少修改一项非掩码基础资料后再提交（服务端拒绝空变更）。' }
  }
  return { ok: true, body }
}

export interface LineDiffItem {
  lineNo: number
  title: string
  changes: Array<{ field: string; label: string; a: string; b: string }>
}

export function diffQuoteVersions(linesA: Row[], linesB: Row[]): LineDiffItem[] {
  const count = Math.max(linesA.length, linesB.length)
  const out: LineDiffItem[] = []
  const fields: Array<[string, string]> = [
    ['title', '名称'],
    ['qty', '数量'],
    ['unit', '单位'],
    ['unit_price', '单价'],
    ['tax_rate', '税率'],
    ['amount', '金额'],
  ]
  for (let i = 0; i < count; i += 1) {
    const a = linesA[i] || {}
    const b = linesB[i] || {}
    const pick = (r: Row, k: string) => (k === 'qty' ? str(r, 'qty') || str(r, 'quantity') : k === 'unit_price' ? str(r, 'unit_price') || str(r, 'price') : str(r, k))
    const changes = fields
      .filter(([k]) => pick(a, k) !== pick(b, k))
      .map(([k, label]) => ({ field: k, label, a: pick(a, k) || '—', b: pick(b, k) || '—' }))
    if (changes.length) {
      out.push({ lineNo: i + 1, title: str(a, 'title') || str(b, 'title') || `第 ${i + 1} 行`, changes })
    }
  }
  return out
}

export function sumVisibleDecimals(rows: Row[], key: string): { sum: string; maskedCount: number } {
  let sum = '0'
  let maskedCount = 0
  for (const r of rows) {
    const v = r[key]
    if (v === undefined || v === null || v === '') continue
    if (isMaskedValue(v) || typeof v === 'object') {
      maskedCount += 1
      continue
    }
    try {
      sum = addDecimal(sum, String(v))
    } catch {
      maskedCount += 1
    }
  }
  return { sum: roundDecimal(sum, 2), maskedCount }
}

export interface SafeQuoteLineInput {
  title: string
  unit: string
  qty: string
  unit_price: string
  tax_rate: string
}

export function buildCreateQuoteBody(input: {
  priorId?: string
  validUntil: string
  taxIncluded: boolean
  discount: string
  lines: Array<SafeQuoteLineInput & { gift?: boolean }>
  terms: Record<string, string>
}): Row {
  const cleanTerms: Row = {}
  for (const [k, v] of Object.entries(input.terms)) {
    if (TERM_LABELS[k] && typeof v === 'string' && v.trim()) cleanTerms[k] = v.trim()
  }
  const body: Row = {
    valid_until: input.validUntil,
    tax_included: Boolean(input.taxIncluded),
    discount: input.discount || '0.00',
    lines: input.lines.map((l) => ({
      title: l.title.trim(),
      unit: l.unit.trim(),
      qty: l.qty.trim(),
      unit_price: l.gift ? '0.00' : l.unit_price.trim(),
      tax_rate: l.tax_rate.trim(),
    })),
    terms: cleanTerms,
  }
  if (input.priorId) body.prior_id = input.priorId
  return body
}

export function maskDeliverySummary(delivery: Row, nowMs: number): { status: string; tone: TagTone; channel: string; sentAt: string } {
  let status = '已发送'
  let tone: TagTone = 'processing'
  if (delivery.revoked_at) {
    status = '已撤销'
    tone = 'danger'
  } else if (delivery.confirmed_at) {
    status = '已确认'
    tone = 'success'
  } else {
    const exp = parseServerTime(typeof delivery.expire_at === 'string' ? delivery.expire_at : null)?.getTime()
    if (exp !== undefined && exp <= nowMs) {
      status = '已过期'
      tone = 'info'
    }
  }
  const sent = delivery.sent_at ? formatFieldText('sent_at', delivery.sent_at) : '—'
  return { status, tone, channel: enumLabel(delivery.channel), sentAt: sent }
}

export function buildSubmissionPayload(
  fields: Array<{ key: string; type?: string; required?: boolean }>,
  values: Row,
): { ok: boolean; payload: Row; error?: string; firstField?: string } {
  const payload: Row = {}
  for (const f of fields) {
    const key = String(f.key || '').trim()
    if (!key) continue
    const raw = values[key]
    let v: string | null = null
    if (typeof raw === 'string') v = raw.trim()
    else if (typeof raw === 'number') v = String(raw)
    else if (Array.isArray(raw)) {
      const parts = raw.map((x) => String(x).trim()).filter(Boolean)
      v = parts.length ? parts.join(',') : null
    }
    if (v === null || v === '') {
      if (f.required) return { ok: false, payload: {}, error: `请填写必填字段「${key}」`, firstField: key }
      continue
    }
    if (Array.from(v).length > 2000) return { ok: false, payload: {}, error: `字段「${key}」长度超过 2000 字符`, firstField: key }
    if (f.type === 'email' && (!v.includes('@') || v.length > 254 || v.includes(' '))) {
      return { ok: false, payload: {}, error: `字段「${key}」邮箱格式非法`, firstField: key }
    }
    if ((f.type === 'phone' || f.type === 'mobile') && (v.length < 5 || v.length > 40 || !/^[0-9+-]+$/.test(v))) {
      return { ok: false, payload: {}, error: `字段「${key}」电话格式非法（仅数字、+、-，长度 5~40）`, firstField: key }
    }
    payload[key] = v
  }
  return { ok: true, payload }
}

export function computeCampaignWindow(startsAt: unknown, endsAt: unknown, nowMs: number): { code: 'planned' | 'active' | 'ended'; label: string; collectsForm: boolean } {
  const s = parseServerTime(typeof startsAt === 'string' ? startsAt : null)?.getTime()
  const e = parseServerTime(typeof endsAt === 'string' ? endsAt : null)?.getTime()
  if (s !== undefined && nowMs < s) return { code: 'planned', label: '未开始（planned）', collectsForm: false }
  if (e !== undefined && nowMs >= e) return { code: 'ended', label: '已结束（ended）', collectsForm: false }
  return { code: 'active', label: '投放期（active）', collectsForm: true }
}

export function parseJsonObjectText(text: string, fieldLabel: string): { ok: boolean; value: Row; error?: string } {
  try {
    const parsed = JSON.parse(text || '{}')
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      return { ok: false, value: {}, error: `${fieldLabel} 必须为 JSON 对象（不能是数组或标量）` }
    }
    return { ok: true, value: parsed as Row }
  } catch {
    return { ok: false, value: {}, error: `${fieldLabel} JSON 语法不合法，请修正后再提交` }
  }
}

export function validatePoolInput(input: {
  code: string
  kind: string
  daily_limit: number
  first_hours?: number | null
  lead_days?: number | null
  customer_days?: number | null
  stale_days?: number | null
  holding_limit?: number | null
  cooldown_days?: number | null
  scopeText: string
  reminderText: string
}): { ok: boolean; error?: string; scope: Row; reminder: Row } {
  if (!input.code.trim() || input.code.trim().length > 48) return { ok: false, error: '公海池编码必填且不超过 48 字符', scope: {}, reminder: {} }
  if (input.kind !== 'lead' && input.kind !== 'customer') return { ok: false, error: '池类型仅允许 lead（线索池）或 customer（客户池）', scope: {}, reminder: {} }
  if (!Number.isInteger(input.daily_limit) || input.daily_limit <= 0 || input.daily_limit > 10000) {
    return { ok: false, error: '每日领取上限需为 1~10000 的整数', scope: {}, reminder: {} }
  }
  for (const [k, v] of [
    ['first_hours', input.first_hours],
    ['lead_days', input.lead_days],
    ['customer_days', input.customer_days],
    ['stale_days', input.stale_days],
    ['holding_limit', input.holding_limit],
    ['cooldown_days', input.cooldown_days],
  ] as Array<[string, number | null | undefined]>) {
    if (v !== undefined && v !== null && (!Number.isInteger(v) || v < 0)) {
      return { ok: false, error: `${k} 须为非负整数或留空（留空表示未启用/默认）`, scope: {}, reminder: {} }
    }
  }
  const sc = parseJsonObjectText(input.scopeText, 'scope 可见范围配置')
  if (!sc.ok) return { ok: false, error: sc.error, scope: {}, reminder: {} }
  const rm = parseJsonObjectText(input.reminderText, 'reminder 提醒策略')
  if (!rm.ok) return { ok: false, error: rm.error, scope: sc.value, reminder: {} }
  return { ok: true, scope: sc.value, reminder: rm.value }
}

export function compactUuid(id: unknown): string {
  const s = typeof id === 'string' ? id : ''
  return s.length > 12 ? `${s.slice(0, 8)}…${s.slice(-4)}` : s || '—'
}
