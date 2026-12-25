import { isUuid } from '@/lib/ids'
import { isMaskedValue } from '@/lib/mask'
import { cmpDecimal, formatMoney, formatQuantity, isDecimalText, ratioToPercentText, sumDecimals } from '@/lib/decimal'
import { asRow, str, type Row } from '@/lib/b2Types'
import { parseUuidList, splitListText, textOrMasked, moneyOrMasked } from '@/lib/b3Logic'
import type { TagTone } from '@/lib/stateMachine'

// ---------------------------------------------------------------------------
// 口径与禁用说明（TECH §16 / 正式页面交互设计 04 / A 口径）
// ---------------------------------------------------------------------------

export const FINANCE_FACTS_NOTE =
  '收款仅展示合同约定的收款节点与项目节点触发/调整事实（CT-06，只写事实、不建应收）；应收、开票、到账、核销与对账归 B4 财务模块，本页不展示财务结论，不以节点触发冒充收款。'
export const NO_AUTO_PASS_NOTE =
  '验收逾期不会自动通过：due_on 到期后轮次仍保持待确认（pending），须客户逐项确认通过或退回，或由员工凭审批依据走整体通过；系统不会按时间自动置通过。'
export const OFFLINE_DUAL_REVIEW_NOTE =
  '线下验收凭据（signed_file_id）须双人复核：客户在线确认与员工整体通过均强制要求独立复核人（verified_by 非空且不是项目经理、凭据文件 ready）；缺失复核或越权一律拒绝，不伪造通过。'
export const LAUNCH_NOT_ACCEPT_NOTE =
  '上线批次验证成功（success）只写上线节点事实并评估收款节点，不代表项目验收通过；交付签收与验收分离，项目通过须整体验收核准与审批依据。'
export const CT05_NOTE =
  '开工口径（CT-05）：里程碑权重合计须为 100%，且主合同已生效或立项时已持有并一次性消费提前开工批准；首款要求与生效依据条件仅写入事实，不建应收、不校验财务余额（归属 B4）。'
export const CHANGE_BASELINE_NOTE =
  '变更基线由服务端拟定变更时冻结并更新排期；金额差额仍以生效合同变更（B3 模块 03）为准，项目变更不直接改合同金额或应收。'
export const PROJECT_SCOPE_NOTE =
  '按合同立项锁定标的可用数量并领取项目类履约待办（ct_delivery_job action=project）；超额或重复分配被拒绝（409 04_001_SCOPE_BALANCE）。'

export const APPROVAL_REQUIRED_HINT = '缺少已通过审批单，暂不能办理（审批中心 B5）；不伪造审批通过。'
export const APPROVAL_OPTIONAL_HINT =
  '审批单可选：携带已通过且未消费的审批单将一次性消费并登记；未携带时进入 review 挂起待 B5 审批中心处理（不伪造通过）。'

export interface DeferredFeature {
  key: string
  label: string
  reason: string
}

/** 模块 04 未挂载能力（禁用并注明归属批次，不伪造入口）。 */
export const PROJECT_DEFERRED_FEATURES: DeferredFeature[] = [
  {
    key: 'worklog-audit',
    label: '工时审核 / 计费',
    reason: '工时确认/计费（SM0409-1）无独立 API（B3-D-21）；本批仅登记工时并按 approved_by/billable 派生结算视图，审核与浮动计费归 B4 模块 06。',
  },
  {
    key: 'risk-resolve',
    label: '风险解除 / 到期巡检',
    reason: '风险解除/到期巡检（SM0410-1）无独立 API（B3-D-21）；本批仅登记风险并按 closed_at/due_on 派生处理状态，解除与巡检归 B4/B6。',
  },
  {
    key: 'delivery-sign',
    label: '交付签收',
    reason: '交付签收（SM0414-1-A02）无独立接口（B3-D-22）；登记交付版本仅记 delivered_at，signed_at 待后续签收接口，验收与签收分离。',
  },
  {
    key: 'handover-receipt',
    label: '售后独立接收',
    reason: '售后移交接收（SM0416-1-A01）无独立接口（B3-D-20）；登记移交（API-04-015）同事务记录接收人=经办人与接收时间，独立待接收流属后续批次。',
  },
  {
    key: 'member-write',
    label: '项目成员 / 客户披露维护',
    reason: 'pm_member 无写接口（B3-D-18）；立项自动创建项目经理成员，客户成员披露 scope（rights）由数据夹具或后续批次维护。',
  },
  {
    key: 'event-publish',
    label: '项目动态发布',
    reason: '项目动态发布无独立接口（B3-D-30）；pm_event 仅由业务动作同事务写入，对客发布标记由服务端决定。',
  },
  {
    key: 'offline-proof',
    label: '线下验收凭据上传 / 复核',
    reason: '线下验收凭据无上传/复核端点（B3-D-19）；含 signed_file_id 时强制双人复核校验，凭据落库由数据夹具或后续批次提供。',
  },
  {
    key: 'finance-receivable',
    label: '应收 / 开票 / 对账',
    reason: '应收、开票、到账、核销与对账归 B4 模块 06；本批只写节点触发与调整事实（CT-06）并按合同模块只读展示。',
  },
]

export const PROJECT_DEFERRED_MAP: ReadonlyMap<string, DeferredFeature> = new Map(
  PROJECT_DEFERRED_FEATURES.map((f) => [f.key, f]),
)

export const PROJECT_STATUS_OPTIONS = [
  { value: 'draft', label: '立项' },
  { value: 'planned', label: '计划' },
  { value: 'running', label: '实施' },
  { value: 'review', label: '提验' },
  { value: 'accepted', label: '通过' },
  { value: 'archived', label: '归档' },
  { value: 'paused', label: '暂停' },
  { value: 'ended', label: '终止' },
]
export const MILESTONE_RESULT_OPTIONS = [
  { value: 'pending', label: '等待' },
  { value: 'reached', label: '达成' },
  { value: 'revoked', label: '撤销' },
  { value: 'cancelled', label: '取消' },
]
export const REQUIREMENT_STATE_OPTIONS = [
  { value: 'pending', label: '待澄清' },
  { value: 'included', label: '范围内' },
  { value: 'change', label: '转变更' },
  { value: 'rejected', label: '拒绝' },
]
export const TASK_STATE_OPTIONS = [
  { value: 'todo', label: '待办' },
  { value: 'running', label: '执行' },
  { value: 'blocked', label: '阻塞' },
  { value: 'verifying', label: '待验证' },
  { value: 'done', label: '完成' },
  { value: 'cancelled', label: '取消' },
]
export const CHANGE_STATUS_OPTIONS = [
  { value: 'draft', label: '草稿' },
  { value: 'review', label: '审批' },
  { value: 'customer', label: '待客户' },
  { value: 'running', label: '执行' },
  { value: 'closed', label: '关闭' },
]
export const DEFECT_STATUS_OPTIONS = [
  { value: 'open', label: '待修' },
  { value: 'retest', label: '复测' },
  { value: 'closed', label: '关闭' },
  { value: 'reopened', label: '重开' },
]
export const DEPLOYMENT_RESULT_OPTIONS = [
  { value: 'planned', label: '计划' },
  { value: 'running', label: '执行' },
  { value: 'success', label: '成功' },
  { value: 'failed', label: '失败' },
  { value: 'rolled_back', label: '回退' },
]
export const ACCEPTANCE_CONCLUSION_OPTIONS = [
  { value: 'pending', label: '待确认' },
  { value: 'passed', label: '通过' },
  { value: 'returned', label: '退回' },
  { value: 'revoked', label: '撤销' },
]

// ---------------------------------------------------------------------------
// 状态标签与语义色（不只靠颜色，中文标签可读）
// ---------------------------------------------------------------------------

function mapLabel(map: Record<string, string>, v: unknown): string {
  const key = String(v ?? '')
  return map[key] || key || '—'
}

export function projectLabel(v: unknown): string {
  return mapLabel(
    { draft: '立项', planned: '计划', running: '实施', review: '提验', accepted: '通过', archived: '归档', paused: '暂停', ended: '终止' },
    v,
  )
}
export function templateActiveLabel(v: unknown): string {
  return v === true ? '启用' : '停用'
}
export function milestoneLabel(v: unknown): string {
  return mapLabel({ pending: '等待', reached: '达成', revoked: '撤销', cancelled: '取消' }, v)
}
export function requirementLabel(v: unknown): string {
  return mapLabel({ pending: '待澄清', included: '范围内', change: '转变更', rejected: '拒绝' }, v)
}
export function taskLabel(v: unknown): string {
  return mapLabel({ todo: '待办', running: '执行', blocked: '阻塞', verifying: '待验证', done: '完成', cancelled: '取消' }, v)
}
export function changeLabel(v: unknown): string {
  return mapLabel({ draft: '草稿', review: '审批', customer: '待客户', running: '执行', closed: '关闭' }, v)
}
export function defectLabel(v: unknown): string {
  return mapLabel({ open: '待修', retest: '复测', closed: '关闭', reopened: '重开' }, v)
}
export function deploymentLabel(v: unknown): string {
  return mapLabel({ planned: '计划', running: '执行', success: '成功', failed: '失败', rolled_back: '回退' }, v)
}
export function acceptanceLabel(v: unknown): string {
  return mapLabel({ pending: '待确认', passed: '通过', returned: '退回', revoked: '撤销' }, v)
}

const DANGER_STATES = new Set(['ended', 'revoked', 'rejected', 'cancelled', 'failed', 'returned', 'rolled_back', 'reopened', 'blocked'])
const SUCCESS_STATES = new Set(['accepted', 'archived', 'done', 'closed', 'reached', 'included', 'passed', 'success', 'run'])
const WARN_STATES = new Set(['paused', 'review', 'customer', 'retest', 'verifying', 'pending_review'])

export function pmTone(state: unknown): TagTone {
  const s = String(state ?? '').toLowerCase()
  if (DANGER_STATES.has(s)) return 'danger'
  if (SUCCESS_STATES.has(s)) return 'success'
  if (WARN_STATES.has(s)) return 'warning'
  if (['draft', 'planned', 'todo', 'open', 'pending', 'running', 'change'].includes(s)) return 'processing'
  return 'info'
}

/** 工时派生结算（SM0409-1 无独立 API）：仅确认量可送浮动结算，未确认不计可结算量。 */
export function worklogSettlement(row: Row): { code: 'approved_billable' | 'approved_unbillable' | 'pending'; label: string; tone: TagTone } {
  const approved = Boolean(row.approved_by)
  if (!approved) return { code: 'pending', label: '待确认（不计可结算量）', tone: 'warning' }
  if (row.billable === true) return { code: 'approved_billable', label: '已确认 · 可计费', tone: 'success' }
  return { code: 'approved_unbillable', label: '已确认 · 不计费', tone: 'info' }
}

/** 工时合计（仅十进制文本参与合计；掩码/隐藏值不参与，避免伪造 0 或推算）。 */
export function worklogTotals(rows: Row[]): { totalHours: string; pendingHours: string; approvedHours: string; billableHours: string } {
  const all: string[] = []
  const pending: string[] = []
  const approved: string[] = []
  const billable: string[] = []
  for (const r of rows) {
    const h = String(r.hours ?? '').trim()
    if (!isDecimalText(h)) continue
    all.push(h)
    if (!r.approved_by) pending.push(h)
    else {
      approved.push(h)
      if (r.billable === true) billable.push(h)
    }
  }
  const sum = (arr: string[]) => (arr.length ? sumDecimals(arr) : '0')
  return {
    totalHours: sum(all),
    pendingHours: sum(pending),
    approvedHours: sum(approved),
    billableHours: sum(billable),
  }
}

/** 风险处理派生视图（SM0410-1 无独立 API）：closed_at 解除；due_on 过期且未关闭视为逾期。 */
export function riskResolution(row: Row, today: string): { code: 'closed' | 'overdue' | 'open'; label: string; tone: TagTone } {
  if (row.closed_at) return { code: 'closed', label: '已解除（closed_at）', tone: 'success' }
  const due = String(row.due_on ?? '').slice(0, 10)
  if (due && today && due < today) return { code: 'overdue', label: `超过处理期限（期限 ${due}，未自动解除）`, tone: 'danger' }
  return { code: 'open', label: '处理中（未关闭）', tone: 'processing' }
}

/** 交付签收派生视图（SM0414-1-A02 无独立 API）：登记交付即 delivered_at，signed_at 由后续签收接口写入。 */
export function deliverySignLabel(row: Row): string {
  if (row.signed_at) return `已签收（${String(row.signed_at)}）`
  if (row.delivered_at) return '已交付（未签收）'
  return '未交付'
}

/** 售后移交接收派生视图：API-04-015 同事务记录接收，独立接收流未挂载。 */
export function handoverReceiptLabel(row: Row): string {
  return row.accepted_at ? `已接收（登记移交同事务记录，${String(row.accepted_at)}）` : '待接收（独立接收动作未挂载）'
}

export function acceptItemLabel(row: Row): string {
  if (row.passed === true) return '通过'
  if (row.passed === false) return '不通过（退回）'
  return '待判断'
}

/** 里程碑加权进度（按 reached 权重累计；不把未达成/取消计入）。 */
export function milestoneProgress(milestones: Row[]): { ratio: string; percent: string } {
  const reached = milestones
    .filter((m) => str(m, 'result') === 'reached')
    .map((m) => String(m.weight ?? '0'))
    .filter((w) => isDecimalText(w))
  const total = reached.length ? sumDecimals(reached) : '0'
  return { ratio: total, percent: ratioToPercentText(total) }
}

export function isOverdueDate(dueOn: unknown, today: string): boolean {
  const d = String(dueOn ?? '').slice(0, 10)
  return Boolean(d && today && d < today)
}

// ---------------------------------------------------------------------------
// 动作矩阵（SM04xx 全部人工动作码 → API-04-xxx 规则 + 审批/凭据要求）
// ---------------------------------------------------------------------------

export type ApprovalNeed = 'none' | 'optional' | 'required'

export interface ProjectActionOption {
  label: string
  act: string
  resource: 'pm-project' | 'pm-template' | 'pm-milestone' | 'pm-requirement' | 'pm-task' | 'pm-change' | 'pm-defect' | 'pm-deployment' | 'pm-acceptance'
  ruleId: string
  reasonDefault?: string
  danger?: boolean
  needsEvidence?: boolean
  evidenceHint?: string
  needsApproval?: ApprovalNeed
  approvalHint?: string
  needsConclusion?: boolean
  conclusionHint?: string
  needsOwner?: boolean
  needsDueOn?: boolean
  impactText?: string
  disabledReason?: string
}

export function projectActions(row: Row): ProjectActionOption[] {
  const status = str(row, 'status')
  const base = { resource: 'pm-project' as const, act: '' }
  switch (status) {
    case 'draft':
      return [
        { ...base, label: '编制计划', act: 'sm0401-1-a01', ruleId: 'pm.project.sm0401-1-a01', reasonDefault: '范围不重复，编制项目计划并生成节点' },
        { ...base, label: '终止', act: 'sm0401-1-a09', ruleId: 'pm.project.sm0401-1-a09', danger: true, reasonDefault: '成果费用移交明确，终止立项', impactText: '终止后项目不可恢复，未履约里程碑将登记。' },
      ]
    case 'planned':
      return [
        {
          ...base,
          label: '开工',
          act: 'sm0401-1-a02',
          ruleId: 'pm.project.sm0401-1-a02',
          reasonDefault: '权重合计 100% 且合同已生效或提前开工已获批准，开工并锁定基线',
          impactText: CT05_NOTE,
        },
        { ...base, label: '终止', act: 'sm0401-1-a09', ruleId: 'pm.project.sm0401-1-a09', danger: true, reasonDefault: '成果费用移交明确，终止项目', impactText: '终止后项目不可恢复。' },
      ]
    case 'running':
      return [
        {
          ...base,
          label: '整体验收',
          act: 'sm0401-1-a03',
          ruleId: 'pm.project.sm0401-1-a03',
          reasonDefault: '必交交付物齐备且无阻断缺陷/风险，提交整体验收并冻结清单',
          impactText: '提验后项目资料冻结，交付清单与授权验收人冻结，退回时项目回到实施。',
        },
        {
          ...base,
          label: '暂停',
          act: 'sm0401-1-a07',
          ruleId: 'pm.project.sm0401-1-a07',
          needsApproval: 'required',
          approvalHint: APPROVAL_REQUIRED_HINT,
          danger: true,
          reasonDefault: '风险核准，暂停项目实施并保留进度',
        },
        { ...base, label: '终止', act: 'sm0401-1-a09', ruleId: 'pm.project.sm0401-1-a09', danger: true, reasonDefault: '成果费用移交明确，终止项目' },
      ]
    case 'paused':
      return [
        { ...base, label: '复工', act: 'sm0401-1-a08', ruleId: 'pm.project.sm0401-1-a08', reasonDefault: '条件恢复，复工并恢复计划' },
        { ...base, label: '终止', act: 'sm0401-1-a09', ruleId: 'pm.project.sm0401-1-a09', danger: true, reasonDefault: '成果费用移交明确，终止项目' },
      ]
    case 'review':
      return [
        {
          ...base,
          label: '通过',
          act: 'sm0401-1-a05',
          ruleId: 'pm.project.sm0401-1-a05',
          needsApproval: 'required',
          approvalHint: APPROVAL_REQUIRED_HINT,
          needsConclusion: true,
          conclusionHint: '整体验收核准结论与依据（必填，≤1000 字）',
          reasonDefault: '整体验收核准并校验审批依据，项目通过',
          impactText: `客户在线通过不自动把项目置为通过，须由本动作校验审批依据与整体核准；${OFFLINE_DUAL_REVIEW_NOTE}`,
        },
        { ...base, label: '终止', act: 'sm0401-1-a09', ruleId: 'pm.project.sm0401-1-a09', danger: true, reasonDefault: '成果费用移交明确，终止项目' },
      ]
    case 'accepted':
      return [
        {
          ...base,
          label: '归档',
          act: 'sm0401-1-a06',
          ruleId: 'pm.project.sm0401-1-a06',
          reasonDefault: '售后移交完成且无阻断缺陷遗留，归档项目',
          impactText: '归档前须完成售后移交（accepted_at 非空）且无未关闭阻断缺陷。',
        },
      ]
    default:
      return []
  }
}

export function templateActions(row: Row): ProjectActionOption[] {
  if (row.active === true) {
    return [
      {
        label: '停用',
        act: 'sm0404-1-a02',
        resource: 'pm-template',
        ruleId: 'pm.template.sm0404-1-a02',
        danger: true,
        reasonDefault: '复核影响范围后停用模板：禁止新引用，保留已用版本',
      },
    ]
  }
  return [
    {
      label: '启用',
      act: 'sm0404-1-a01',
      resource: 'pm-template',
      ruleId: 'pm.template.sm0404-1-a01',
      reasonDefault: '模板参数与阶段依赖有效，启用并开放新项目引用',
    },
  ]
}

export function milestoneActions(row: Row): ProjectActionOption[] {
  const result = str(row, 'result')
  if (result === 'pending') {
    return [
      {
        label: '确认达成',
        act: 'sm0405-1-a01',
        resource: 'pm-milestone',
        ruleId: 'pm.milestone.sm0405-1-a01',
        needsEvidence: true,
        evidenceHint: '须提供已就绪凭据文件 UUID（evidence_ids）；凭据齐备方写节点事实并评估收款节点',
        needsConclusion: true,
        conclusionHint: '达成结论与依据（必填）',
        reasonDefault: '核验凭据后确认节点达成',
        impactText: '确认达成写交付节点事实并评估合同收款节点（CT-06 只写触发事实，不建应收）。',
      },
      {
        label: '取消',
        act: 'sm0405-1-a03',
        resource: 'pm-milestone',
        ruleId: 'pm.milestone.sm0405-1-a03',
        needsApproval: 'required',
        approvalHint: APPROVAL_REQUIRED_HINT,
        danger: true,
        reasonDefault: '基线修改已批准，取消该里程碑并调整权重',
      },
    ]
  }
  if (result === 'reached') {
    return [
      {
        label: '撤销',
        act: 'sm0405-1-a02',
        resource: 'pm-milestone',
        ruleId: 'pm.milestone.sm0405-1-a02',
        needsApproval: 'required',
        approvalHint: APPROVAL_REQUIRED_HINT,
        danger: true,
        reasonDefault: '审批通过，撤销已达成节点并冲回权重',
        impactText: '撤销不删除原触发事实；已触发的收款节点将写调整事实（installment_adjust）与财务通知。',
      },
    ]
  }
  return []
}

export function requirementActions(row: Row): ProjectActionOption[] {
  if (str(row, 'state') !== 'pending') return []
  return [
    {
      label: '核准',
      act: 'sm0406-1-a01',
      resource: 'pm-requirement',
      ruleId: 'pm.requirement.sm0406-1-a01',
      needsApproval: 'required',
      approvalHint: APPROVAL_REQUIRED_HINT,
      reasonDefault: '需求在合同范围内，核准并自动拆解初始任务',
    },
    {
      label: '转变更',
      act: 'sm0406-1-a02',
      resource: 'pm-requirement',
      ruleId: 'pm.requirement.sm0406-1-a02',
      reasonDefault: '需求超出当前合同范围，转为项目变更草稿（金额以合同变更生效为准）',
    },
    {
      label: '拒绝',
      act: 'sm0406-1-a03',
      resource: 'pm-requirement',
      ruleId: 'pm.requirement.sm0406-1-a03',
      danger: true,
      reasonDefault: '需求依据不足或不属本项目范围，拒绝并记录理由',
    },
  ]
}

export function taskActions(row: Row): ProjectActionOption[] {
  const state = str(row, 'state')
  const cancel: ProjectActionOption = {
    label: '取消',
    act: 'sm0407-1-a07',
    resource: 'pm-task',
    ruleId: 'pm.task.sm0407-1-a07',
    danger: true,
    reasonDefault: '已检查后续依赖，取消任务并重排',
  }
  if (state === 'todo') {
    return [
      {
        label: '开始',
        act: 'sm0407-1-a01',
        resource: 'pm-task',
        ruleId: 'pm.task.sm0407-1-a01',
        reasonDefault: '前置依赖已完成，开始执行任务',
        impactText: '前置任务未全部完成（done）时服务端拒绝开始（409 04_038_GUARD）。',
      },
      { ...cancel, act: 'sm0407-1-a07' },
    ]
  }
  if (state === 'running') {
    return [
      {
        label: '阻塞',
        act: 'sm0407-1-a02',
        resource: 'pm-task',
        ruleId: 'pm.task.sm0407-1-a02',
        needsOwner: true,
        needsDueOn: true,
        reasonDefault: '任务阻塞，登记责任人与预计解除日期',
      },
      {
        label: '提交',
        act: 'sm0407-1-a04',
        resource: 'pm-task',
        ruleId: 'pm.task.sm0407-1-a04',
        reasonDefault: '任务产物齐备，提交待验证',
      },
      { ...cancel, act: 'sm0407-1-a07' },
    ]
  }
  if (state === 'blocked') {
    return [
      {
        label: '解除',
        act: 'sm0407-1-a03',
        resource: 'pm-task',
        ruleId: 'pm.task.sm0407-1-a03',
        reasonDefault: '阻塞因素解除，恢复执行',
      },
      { ...cancel, act: 'sm0407-1-a07' },
    ]
  }
  if (state === 'verifying') {
    return [
      {
        label: '验证通过',
        act: 'sm0407-1-a05',
        resource: 'pm-task',
        ruleId: 'pm.task.sm0407-1-a05',
        needsConclusion: true,
        conclusionHint: '验证结论与依据（必填）；验收人不得为任务责任人本人',
        reasonDefault: '验证通过，更新任务进度为完成',
      },
      {
        label: '退回',
        act: 'sm0407-1-a06',
        resource: 'pm-task',
        ruleId: 'pm.task.sm0407-1-a06',
        danger: true,
        reasonDefault: '验证不通过，退回返工并保留验证记录',
      },
    ]
  }
  return []
}

export function changeActions(row: Row): ProjectActionOption[] {
  const status = str(row, 'status')
  if (status === 'draft') {
    return [
      {
        label: '申请（送审）',
        act: 'sm0411-1-a01',
        resource: 'pm-change',
        ruleId: 'pm.change.sm0411-1-a01',
        needsApproval: 'optional',
        approvalHint: APPROVAL_OPTIONAL_HINT,
        reasonDefault: '影响已评估，申请变更进入审批',
      },
    ]
  }
  if (status === 'review') {
    return [
      {
        label: '驳回',
        act: 'sm0411-1-a02',
        resource: 'pm-change',
        ruleId: 'pm.change.sm0411-1-a02',
        danger: true,
        reasonDefault: '变更依据不足，驳回退回草稿并记录理由',
      },
      {
        label: '请求确认',
        act: 'sm0411-1-a03',
        resource: 'pm-change',
        ruleId: 'pm.change.sm0411-1-a03',
        needsApproval: 'optional',
        approvalHint:
          '若申请时未携带审批单，须已有内审记录或本次携带绑定审批单；否则服务端返回 422 04_047_EVIDENCE（B5 未开放前不伪造内审）。',
        reasonDefault: '内审通过且改变对客承诺，送客户确认（涉及金额仍以合同变更生效为准）',
      },
      {
        label: '内部调整',
        act: 'sm0411-1-a04',
        resource: 'pm-change',
        ruleId: 'pm.change.sm0411-1-a04',
        needsApproval: 'required',
        approvalHint: APPROVAL_REQUIRED_HINT,
        reasonDefault: '范围内且无承诺变化，按审批依据更新基线排期',
      },
    ]
  }
  if (status === 'customer') {
    return [
      {
        label: '确认',
        act: 'sm0411-1-a05',
        resource: 'pm-change',
        ruleId: 'pm.change.sm0411-1-a05',
        needsApproval: 'required',
        approvalHint: APPROVAL_REQUIRED_HINT,
        needsConclusion: true,
        conclusionHint: '确认结论与依据（必填）；客户同意且必要协议生效后更新基线',
        reasonDefault: '客户同意且必要协议生效，确认变更并更新基线',
        impactText: '差额不为零时写 contract_change_pending 事实，金额以生效合同变更为准；客户退回由客户中心驱动（portal decide）。',
      },
    ]
  }
  if (status === 'running') {
    return [
      {
        label: '关闭',
        act: 'sm0411-1-a07',
        resource: 'pm-change',
        ruleId: 'pm.change.sm0411-1-a07',
        needsApproval: 'required',
        approvalHint: APPROVAL_REQUIRED_HINT,
        reasonDefault: '调整已验证，关闭归档变更',
      },
    ]
  }
  return []
}

export function defectActions(row: Row): ProjectActionOption[] {
  const status = str(row, 'status')
  const reopen: ProjectActionOption = {
    label: '重开',
    act: 'sm0412-1-a04',
    resource: 'pm-defect',
    ruleId: 'pm.defect.sm0412-1-a04',
    danger: true,
    reasonDefault: '复测失败或问题复现，重新打开缺陷并恢复阻断',
  }
  if (status === 'open') {
    return [
      {
        label: '修复',
        act: 'sm0412-1-a01',
        resource: 'pm-defect',
        ruleId: 'pm.defect.sm0412-1-a01',
        needsEvidence: true,
        evidenceHint: '修复须提交有效证据文件 UUID（evidence_ids）',
        reasonDefault: '缺陷已修复并提交验证证据',
      },
    ]
  }
  if (status === 'reopened') {
    return [{ ...reopen, label: '修复', act: 'sm0412-1-a01', ruleId: 'pm.defect.sm0412-1-a01', danger: false, needsEvidence: true, evidenceHint: '修复须提交有效证据文件 UUID（evidence_ids）', reasonDefault: '重开缺陷已再次修复并提交证据' }]
  }
  if (status === 'retest') {
    return [
      {
        label: '复测通过',
        act: 'sm0412-1-a03',
        resource: 'pm-defect',
        ruleId: 'pm.defect.sm0412-1-a03',
        needsConclusion: true,
        conclusionHint: '复测结论与依据（必填）；复测人不得为缺陷责任人本人',
        reasonDefault: '复测通过，关闭缺陷并解除阻断',
      },
      { ...reopen, act: 'sm0412-1-a04' },
    ]
  }
  if (status === 'closed') {
    return [{ ...reopen, act: 'sm0412-1-a04' }]
  }
  return []
}

export function deploymentActions(row: Row): ProjectActionOption[] {
  const result = str(row, 'result')
  if (result === 'planned') {
    return [
      {
        label: '部署',
        act: 'sm0413-1-a01',
        resource: 'pm-deployment',
        ruleId: 'pm.deployment.sm0413-1-a01',
        needsApproval: 'required',
        approvalHint: APPROVAL_REQUIRED_HINT,
        reasonDefault: '审批与备份齐备、检查清单全部通过且无阻断项，开始部署',
        impactText: '前置：检查清单全部通过、无未关闭阻断缺陷/风险；缺任一项服务端返回 409 04_054_GUARD。',
      },
    ]
  }
  if (result === 'running') {
    return [
      {
        label: '验证成功',
        act: 'sm0413-1-a02',
        resource: 'pm-deployment',
        ruleId: 'pm.deployment.sm0413-1-a02',
        needsEvidence: true,
        evidenceHint: '上线证据齐全：提供已就绪凭据文件 UUID（evidence_ids）',
        needsConclusion: true,
        conclusionHint: '上线验证结论与依据（必填）',
        reasonDefault: '上线验证成功，登记上线节点事实并评估收款节点',
        impactText: LAUNCH_NOT_ACCEPT_NOTE,
      },
      {
        label: '失败',
        act: 'sm0413-1-a03',
        resource: 'pm-deployment',
        ruleId: 'pm.deployment.sm0413-1-a03',
        danger: true,
        reasonDefault: '上线验证失败，记录异常并可在回退后新建批次重试',
      },
    ]
  }
  if (result === 'failed') {
    return [
      {
        label: '回退',
        act: 'sm0413-1-a04',
        resource: 'pm-deployment',
        ruleId: 'pm.deployment.sm0413-1-a04',
        danger: true,
        reasonDefault: '回退验证完成，记录恢复版本',
      },
    ]
  }
  if (result === 'success') {
    return [
      {
        label: '回退（已成功批次）',
        act: 'sm0413-1-a04',
        resource: 'pm-deployment',
        ruleId: 'pm.deployment.sm0413-1-a04',
        danger: true,
        reasonDefault: '回退已成功的上线批次，记录恢复版本',
        impactText: '回退已成功批次将对已触发上线款写调整事实（installment_adjust + 财务通知），不删除原触发事实。',
      },
    ]
  }
  return []
}

export function acceptanceActions(row: Row): ProjectActionOption[] {
  if (str(row, 'conclusion') !== 'passed') return []
  return [
    {
      label: '撤销通过',
      act: 'sm0415-1-a03',
      resource: 'pm-acceptance',
      ruleId: 'pm.acceptance.sm0415-1-a03',
      needsApproval: 'required',
      approvalHint: APPROVAL_REQUIRED_HINT,
      danger: true,
      reasonDefault: '纠正审批通过，撤销已通过的验收轮次并保留原结论事件',
      impactText: '撤销保留原结论事件；已触发验收款将写调整事实（installment_adjust）与财务通知，不删除原触发事实。',
    },
  ]
}

// ---------------------------------------------------------------------------
// 请求体构造与前置校验（与后端 models.rs deny_unknown_fields 严格对齐）
// ---------------------------------------------------------------------------

export interface BuildResult {
  ok: boolean
  body: Row
  error?: string
}

const DATE_RE = /^\d{4}-\d{2}-\d{2}$/
export function isIsoDate(v: unknown): boolean {
  if (typeof v !== 'string' || !DATE_RE.test(v.trim())) return false
  const t = Date.parse(`${v.trim()}T00:00:00Z`)
  return Number.isFinite(t)
}

function textLen(s: string): number {
  return Array.from(s).length
}

function reqText(value: unknown, label: string, min: number, max: number): string | null {
  const s = String(value ?? '').trim()
  const len = textLen(s)
  if (len < min || len > max) return `${label}长度须为 ${min}~${max} 字`
  return null
}

function fail(error: string): BuildResult {
  return { ok: false, body: {}, error }
}

function ok(body: Row): BuildResult {
  return { ok: true, body }
}

export interface ProjectScopeRowInput {
  lineId: string
  quantity: string
  scope: string
}

export function buildCreateProjectBody(input: {
  contractId: string
  name: string
  managerId: string
  target: string
  planStart: string
  planEnd: string
  scopes: ProjectScopeRowInput[]
  earlyApprovalId?: string
}): BuildResult {
  if (!isUuid(input.contractId.trim())) return fail('合同 contract_id 须为 UUID')
  const nameErr = reqText(input.name, '项目名称', 1, 180)
  if (nameErr) return fail(nameErr)
  if (!isUuid(input.managerId.trim())) return fail('项目经理 manager_id 须为 UUID')
  const targetErr = reqText(input.target, '项目目标', 1, 1000)
  if (targetErr) return fail(targetErr)
  if (!isIsoDate(input.planStart)) return fail('计划开始 plan_start 须为 YYYY-MM-DD')
  if (!isIsoDate(input.planEnd)) return fail('计划结束 plan_end 须为 YYYY-MM-DD')
  if (input.planEnd.trim() < input.planStart.trim()) return fail('计划结束不得早于计划开始')
  if (!input.scopes.length) return fail('至少分配一个合同标的（scopes）')
  const seen = new Set<string>()
  const scopes: Row[] = []
  for (let i = 0; i < input.scopes.length; i++) {
    const sc = input.scopes[i]!
    const lineId = String(sc.lineId ?? '').trim()
    if (!isUuid(lineId)) return fail(`第 ${i + 1} 行标的 line_id 须为 UUID`)
    if (seen.has(lineId)) return fail('同一标的不得重复分配（409 04_001_SCOPE_BALANCE）')
    seen.add(lineId)
    const qty = String(sc.quantity ?? '').trim()
    if (!isDecimalText(qty, 6) || cmpDecimal(qty, '0') <= 0) return fail(`第 ${i + 1} 行分配数量须为大于 0 的十进制文本（最多 6 位小数）`)
    const scopeErr = reqText(sc.scope, `第 ${i + 1} 行交付边界 scope`, 1, 2000)
    if (scopeErr) return fail(scopeErr)
    scopes.push({ line_id: lineId, quantity: qty, scope: String(sc.scope).trim() })
  }
  const body: Row = {
    contract_id: input.contractId.trim(),
    name: input.name.trim(),
    manager_id: input.managerId.trim(),
    target: input.target.trim(),
    plan_start: input.planStart.trim(),
    plan_end: input.planEnd.trim(),
    scopes,
  }
  const early = String(input.earlyApprovalId ?? '').trim()
  if (early) {
    if (!isUuid(early)) return fail('提前开工批准 early_approval_id 须为 UUID')
    body.early_approval_id = early
  }
  return ok(body)
}

export function buildTemplateBody(input: {
  code: string
  name: string
  phasesText: string
  durationDays: string | number
  tasksText: string
  acceptanceText: string
}): BuildResult {
  const codeErr = reqText(input.code, '模板号', 1, 48)
  if (codeErr) return fail(codeErr)
  const nameErr = reqText(input.name, '模板名称', 1, 100)
  if (nameErr) return fail(nameErr)
  const phases = splitListText(input.phasesText)
  if (!phases.length) return fail('阶段顺序 phases 至少一项')
  const durRaw = String(input.durationDays ?? '').trim()
  if (!/^\d+$/.test(durRaw)) return fail('时长 duration_days 须为非负整数')
  const acceptance = splitListText(input.acceptanceText)
  if (!acceptance.length) return fail('验收条件 acceptance 至少一项')
  const tasks: unknown[] = []
  for (const line of String(input.tasksText || '').split(/\n+/).map((s) => s.trim()).filter(Boolean)) {
    if (line.startsWith('{') || line.startsWith('[')) {
      try {
        const parsed: unknown = JSON.parse(line)
        if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return fail('任务行 JSON 须为对象')
        tasks.push(parsed)
      } catch {
        return fail('任务行 JSON 解析失败')
      }
    } else {
      tasks.push({ title: line })
    }
  }
  return ok({
    code: input.code.trim(),
    name: input.name.trim(),
    spec: { phases, duration_days: Number(durRaw), tasks, acceptance },
  })
}

export function buildPatchProjectBody(input: { name?: string; planStart?: string; planEnd?: string }): BuildResult {
  const body: Row = {}
  if (input.name !== undefined) {
    const nameErr = reqText(input.name, '项目名称', 1, 180)
    if (nameErr) return fail(nameErr)
    body.name = String(input.name).trim()
  }
  if (input.planStart !== undefined && String(input.planStart).trim() !== '') {
    if (!isIsoDate(input.planStart)) return fail('计划开始 plan_start 须为 YYYY-MM-DD')
    body.plan_start = String(input.planStart).trim()
  }
  if (input.planEnd !== undefined && String(input.planEnd).trim() !== '') {
    if (!isIsoDate(input.planEnd)) return fail('计划结束 plan_end 须为 YYYY-MM-DD')
    body.plan_end = String(input.planEnd).trim()
  }
  if (!Object.keys(body).length) return fail('至少修改一项（name / plan_start / plan_end），空变更返回 422 04_020_EMPTY')
  if (body.plan_start && body.plan_end && String(body.plan_end) < String(body.plan_start)) return fail('计划结束不得早于计划开始')
  return ok(body)
}

export function buildPatchTaskBody(input: { title: string }): BuildResult {
  const titleErr = reqText(input.title, '任务标题', 1, 180)
  if (titleErr) return fail(titleErr)
  return ok({ title: String(input.title).trim() })
}

export function buildMilestoneBody(input: {
  code: string
  title: string
  ownerId: string
  dueOn: string
  criteriaText: string
  weight: string
}): BuildResult {
  const codeErr = reqText(input.code, '节点编号', 1, 48)
  if (codeErr) return fail(codeErr)
  const titleErr = reqText(input.title, '节点名称', 1, 160)
  if (titleErr) return fail(titleErr)
  if (!isUuid(input.ownerId.trim())) return fail('责任人 owner_id 须为 UUID')
  if (!isIsoDate(input.dueOn)) return fail('期限 due_on 须为 YYYY-MM-DD')
  const criteria = splitListText(input.criteriaText)
  if (!criteria.length) return fail('达成条件 criteria 至少一项')
  const weight = String(input.weight ?? '').trim()
  if (!isDecimalText(weight, 8) || cmpDecimal(weight, '0') < 0 || cmpDecimal(weight, '1') > 0) {
    return fail('权重 weight 须为 0~1 的十进制文本（最多 8 位小数）')
  }
  return ok({
    code: input.code.trim(),
    title: input.title.trim(),
    owner_id: input.ownerId.trim(),
    due_on: input.dueOn.trim(),
    criteria,
    weight,
  })
}

export function buildRequirementBody(input: { title: string; detail: string; criteriaText: string; priority: string }): BuildResult {
  const titleErr = reqText(input.title, '需求标题', 1, 180)
  if (titleErr) return fail(titleErr)
  const detailErr = reqText(input.detail, '需求说明', 1, 4000)
  if (detailErr) return fail(detailErr)
  const criteria = splitListText(input.criteriaText)
  if (!criteria.length) return fail('验收依据 criteria 不得缺失（422 04_003_REQUIREMENT）')
  const priority = String(input.priority ?? '').trim()
  if (!/^-?\d+$/.test(priority)) return fail('优先级 priority 须为整数')
  return ok({ title: input.title.trim(), detail: input.detail.trim(), criteria, priority })
}

export function buildTaskBody(input: {
  title: string
  ownerId: string
  plannedHours: string
  startOn: string
  dueOn: string
  dependsText?: string
}): BuildResult {
  const titleErr = reqText(input.title, '任务标题', 1, 180)
  if (titleErr) return fail(titleErr)
  if (!isUuid(input.ownerId.trim())) return fail('责任人 owner_id 须为 UUID（须属项目团队）')
  const hours = String(input.plannedHours ?? '').trim()
  if (!isDecimalText(hours, 6) || cmpDecimal(hours, '0') < 0) return fail('计划工时 planned_hours 须为不小于 0 的十进制文本')
  if (!isIsoDate(input.startOn)) return fail('开始日期 start_on 须为 YYYY-MM-DD')
  if (!isIsoDate(input.dueOn)) return fail('截止日期 due_on 须为 YYYY-MM-DD')
  if (input.dueOn.trim() < input.startOn.trim()) return fail('截止日期不得早于开始日期')
  const body: Row = {
    title: input.title.trim(),
    owner_id: input.ownerId.trim(),
    planned_hours: hours,
    start_on: input.startOn.trim(),
    due_on: input.dueOn.trim(),
  }
  const deps = parseUuidList(input.dependsText || '')
  if (!deps.ok) return fail(`前置依赖：${deps.error}`)
  if (deps.ids.length) body.depends_ids = deps.ids
  return ok(body)
}

export function buildWorklogBody(input: { workedOn: string; hours: string; content: string }): BuildResult {
  if (!isIsoDate(input.workedOn)) return fail('工作日期 worked_on 须为 YYYY-MM-DD')
  const hours = String(input.hours ?? '').trim()
  if (!isDecimalText(hours, 6) || cmpDecimal(hours, '0') <= 0 || cmpDecimal(hours, '24') > 0) {
    return fail('工时 hours 须大于 0 且不超过 24 小时（422 04_005_HOURS）')
  }
  const contentErr = reqText(input.content, '工作内容', 1, 2000)
  if (contentErr) return fail(contentErr)
  return ok({ worked_on: input.workedOn.trim(), hours, content: input.content.trim() })
}

export function buildRiskBody(input: {
  ownerId: string
  severity: string
  description: string
  mitigation: string
  dueOn: string
}): BuildResult {
  if (!isUuid(input.ownerId.trim())) return fail('责任人 owner_id 须为 UUID（有效在职员工）')
  const sevErr = reqText(input.severity, '风险等级', 1, 16)
  if (sevErr) return fail(sevErr)
  const descErr = reqText(input.description, '风险说明', 1, 2000)
  if (descErr) return fail(descErr)
  const mitErr = reqText(input.mitigation, '应对措施', 1, 2000)
  if (mitErr) return fail(mitErr)
  if (!isIsoDate(input.dueOn)) return fail('处理期限 due_on 须为 YYYY-MM-DD')
  return ok({
    owner_id: input.ownerId.trim(),
    severity: input.severity.trim(),
    description: input.description.trim(),
    mitigation: input.mitigation.trim(),
    due_on: input.dueOn.trim(),
  })
}

export function buildProjectChangeBody(input: { scope: string; endsOn: string; milestonesText?: string; delta: string }): BuildResult {
  const scopeErr = reqText(input.scope, '新范围说明 after_spec.scope', 1, 4000)
  if (scopeErr) return fail(scopeErr)
  if (!isIsoDate(input.endsOn)) return fail('新结束日期 after_spec.ends_on 须为 YYYY-MM-DD')
  const ms = parseUuidList(input.milestonesText || '')
  if (!ms.ok) return fail(`里程碑：${ms.error}`)
  const delta = String(input.delta ?? '').trim()
  if (!isDecimalText(delta, 2)) return fail('预计价差 delta 须为金额十进制文本（最多 2 位小数，可为负）')
  return ok({
    after_spec: { scope: input.scope.trim(), ends_on: input.endsOn.trim(), milestones: ms.ids },
    delta,
  })
}

export function buildDefectBody(input: {
  foundVersion: string
  environment: string
  detail: string
  severity: string
  ownerId: string
}): BuildResult {
  const vErr = reqText(input.foundVersion, '发现版本', 1, 64)
  if (vErr) return fail(vErr)
  const envErr = reqText(input.environment, '复现环境', 1, 80)
  if (envErr) return fail(envErr)
  const detailErr = reqText(input.detail, '复现过程', 1, 4000)
  if (detailErr) return fail(detailErr)
  const sevErr = reqText(input.severity, '严重度', 1, 16)
  if (sevErr) return fail(sevErr)
  if (!isUuid(input.ownerId.trim())) return fail('责任人 owner_id 须为 UUID（有效在职员工）')
  return ok({
    found_version: input.foundVersion.trim(),
    environment: input.environment.trim(),
    detail: input.detail.trim(),
    severity: input.severity.trim(),
    owner_id: input.ownerId.trim(),
  })
}

export interface ChecklistInput {
  item: string
  passed: boolean
  remark?: string
}

export function buildDeploymentBody(input: { windowAt: string; checklist: ChecklistInput[]; rollbackPlan: string }): BuildResult {
  const at = String(input.windowAt ?? '').trim()
  if (!at || !Number.isFinite(Date.parse(at))) return fail('执行窗口 window_at 须为 RFC3339 时间')
  if (!input.checklist.length) return fail('上线检查清单不能为空（409 04_009_CHECKLIST）')
  const checklist: Row[] = []
  for (let i = 0; i < input.checklist.length; i++) {
    const c = input.checklist[i]!
    const itemErr = reqText(c.item, `第 ${i + 1} 项检查项`, 1, 160)
    if (itemErr) return fail(itemErr)
    if (!c.passed) return fail(`第 ${i + 1} 项检查项未通过：检查缺项阻断上线（409 04_009_CHECKLIST）`)
    const row: Row = { item: c.item.trim(), passed: true }
    if (c.remark !== undefined && String(c.remark).trim() !== '') {
      const remarkErr = reqText(c.remark, `第 ${i + 1} 项备注`, 0, 500)
      if (remarkErr) return fail(remarkErr)
      row.remark = String(c.remark).trim()
    }
    checklist.push(row)
  }
  const rbErr = reqText(input.rollbackPlan, '回退步骤 rollback_plan', 1, 4000)
  if (rbErr) return fail(rbErr)
  return ok({ window_at: at, checklist, rollback_plan: input.rollbackPlan.trim() })
}

export function buildDeliveryBody(input: { code: string; fileId: string }): BuildResult {
  const codeErr = reqText(input.code, '交付编码', 1, 48)
  if (codeErr) return fail(codeErr)
  if (!isUuid(input.fileId.trim())) return fail('交付文件 file_id 须为 UUID（须 sys_file ready）')
  return ok({ code: input.code.trim(), file_id: input.fileId.trim() })
}

export function buildAcceptanceBody(input: { milestoneId?: string; deliveryIdsText: string; dueOn: string }): BuildResult {
  const ids = parseUuidList(input.deliveryIdsText)
  if (!ids.ok) return fail(`交付版本：${ids.error}`)
  if (!ids.ids.length) return fail('交付版本清单 delivery_ids 不能为空')
  if (!isIsoDate(input.dueOn)) return fail('确认截止 due_on 须为 YYYY-MM-DD')
  const body: Row = { delivery_ids: ids.ids, due_on: input.dueOn.trim() }
  const mid = String(input.milestoneId ?? '').trim()
  if (mid) {
    if (!isUuid(mid)) return fail('关联节点 milestone_id 须为 UUID')
    body.milestone_id = mid
  }
  return ok(body)
}

export function buildHandoverBody(input: { groupId: string; packageId: string }): BuildResult {
  if (!isUuid(input.groupId.trim())) return fail('接收服务组 group_id 须为 UUID（不可为空）')
  if (!isUuid(input.packageId.trim())) return fail('移交材料 package_id 须为 UUID（须 sys_file ready）')
  return ok({ group_id: input.groupId.trim(), package_id: input.packageId.trim() })
}

export interface ProjectActionInput {
  reason: string
  evidenceText?: string
  approvalId?: string
  until?: string
  conclusion?: string
  ownerId?: string
  dueOn?: string
  maxReason?: number
}

export function buildProjectActionBody(input: ProjectActionInput): BuildResult {
  const reason = String(input.reason || '').trim()
  const max = input.maxReason ?? 500
  const len = textLen(reason)
  if (len < 1 || len > max) return fail(`办理原因必填且长度 1~${max} 字`)
  const body: Row = { reason }
  const ev = parseUuidList(input.evidenceText || '')
  if (!ev.ok) return fail(`凭据文件：${ev.error}`)
  if (ev.ids.length) body.evidence_ids = ev.ids
  const approval = String(input.approvalId || '').trim()
  if (approval) {
    if (!isUuid(approval)) return fail('审批单 UUID 格式无效')
    body.approval_id = approval
  }
  const until = String(input.until || '').trim()
  if (until) {
    if (!Number.isFinite(Date.parse(until))) return fail('约定恢复或新截止时间须为 RFC3339')
    body.until = until
  }
  const conclusion = String(input.conclusion || '').trim()
  if (conclusion) {
    if (textLen(conclusion) > 1000) return fail('办理结论不超过 1000 字')
    body.conclusion = conclusion
  }
  const owner = String(input.ownerId || '').trim()
  if (owner) {
    if (!isUuid(owner)) return fail('阻塞责任人 owner_id 须为 UUID')
    body.owner_id = owner
  }
  const due = String(input.dueOn || '').trim()
  if (due) {
    if (!isIsoDate(due)) return fail('预计解除日期 due_on 须为 YYYY-MM-DD')
    body.due_on = due
  }
  return ok(body)
}

/** 掩码字段不允许被回填或提交覆盖（字段策略返回 masked 时禁止编辑）。 */
export function isMaskedField(value: unknown): boolean {
  return isMaskedValue(value)
}

/** 仅收集用户实际修改的字段（脏字段），防止掩码/未改动字段被整表单回写。 */
export function dirtyFields(original: Row, form: Row, keys: string[]): Row {
  const out: Row = {}
  for (const k of keys) {
    if (!(k in form)) continue
    const next = form[k]
    if (next === undefined) continue
    if (isMaskedValue(original[k])) continue
    if (String(original[k] ?? '') !== String(next ?? '')) out[k] = next
  }
  return out
}

// ---------------------------------------------------------------------------
// CT-06 收款节点事实与调整记录（只读合同模块；不展示财务结论）
// ---------------------------------------------------------------------------

export interface PaymentTermRow {
  installment: string
  amount: string
  trigger: string
  termDays: string
}

export function paymentTermRows(version: Row | null | undefined): PaymentTermRow[] {
  if (!version) return []
  const raw = version.payment_terms
  if (!Array.isArray(raw)) return []
  return raw.map((t) => {
    const r = asRow(t)
    return {
      installment: textOrMasked(r.installment),
      amount: moneyOrMasked(r.amount),
      trigger: textOrMasked(r.trigger),
      termDays: textOrMasked(r.term_days),
    }
  })
}

export function factKindLabel(kind: unknown): string {
  return mapLabel(
    {
      installment_trigger: '收款节点触发事实（只写事实，不建应收）',
      installment_adjust: '收款节点调整事实（保留原触发事实，不删除）',
      delivery_node: '交付节点达成事实',
    },
    kind,
  )
}

export function factSubKindLabel(kind: unknown): string {
  return mapLabel({ launch: '上线', acceptance: '验收', milestone: '里程碑' }, kind)
}

export interface ContractFactRow {
  id: string
  kind: string
  kindLabel: string
  eventKey: string
  installment: string
  amount: string
  trigger: string
  source: string
  node: string
  occurredAt: string
  fromState: string
  toState: string
}

/** 将 ct_event 详情行投影为界面展示行：只读取节点触发/调整事实与通用节点事实。 */
export function contractFactRows(facts: Row[]): ContractFactRow[] {
  return facts.map((f) => {
    const data = asRow(f.facts)
    const kind = String(f.kind ?? '')
    const source = data.source !== undefined ? textOrMasked(data.source) : data.sub_kind !== undefined ? factSubKindLabel(data.sub_kind) : '—'
    const node =
      data.milestone_id !== undefined
        ? `里程碑 ${String(data.milestone_id)}`
        : data.acceptance_id !== undefined
          ? `验收轮次 ${String(data.acceptance_id)}`
          : data.deployment_id !== undefined
            ? `上线批次 ${String(data.deployment_id)}`
            : '—'
    return {
      id: String(f.id ?? ''),
      kind,
      kindLabel: factKindLabel(kind),
      eventKey: f.event_key !== undefined ? textOrMasked(f.event_key) : '—',
      installment: data.installment !== undefined ? textOrMasked(data.installment) : '—',
      amount: data.amount !== undefined ? moneyOrMasked(data.amount) : '—',
      trigger: data.trigger !== undefined ? textOrMasked(data.trigger) : '—',
      source,
      node,
      occurredAt: textOrMasked(f.occurred_at ?? f.created_at),
      fromState: textOrMasked(f.from_state),
      toState: textOrMasked(f.to_state),
    }
  })
}

export function projectEventKindLabel(kind: unknown): string {
  return mapLabel(
    {
      initiated: '项目立项',
      milestone_set: '设定里程碑',
      task_created: '拆分任务',
      defect_added: '登记缺陷',
      project_status_changed: '项目状态变化',
      project_returned: '客户退回验收，项目转整改',
      milestone_status_changed: '里程碑状态变化',
      requirement_added: '登记项目需求',
      requirement_status_changed: '需求状态变化',
      task_status_changed: '任务状态变化',
      worklog_added: '登记工时',
      risk_added: '登记风险',
      change_drafted: '拟定范围变更',
      change_status_changed: '变更状态变化',
      change_confirmed: '客户确认项目变更',
      change_returned: '客户退回项目变更',
      defect_status_changed: '缺陷状态变化',
      deployment_requested: '申请上线窗口',
      deployment_status_changed: '上线批次状态变化',
      delivery_registered: '登记交付版本',
      acceptance_requested: '发起验收',
      acceptance_passed: '验收通过',
      acceptance_returned: '验收退回',
      acceptance_revoked: '验收撤销',
      handover_registered: '登记售后移交并记录接收',
    },
    kind,
  )
}

// ---------------------------------------------------------------------------
// 错误口径
// ---------------------------------------------------------------------------

export interface ProjectErrorLike {
  status?: number
  code?: string
  message?: string
}

export function projectErrText(err: unknown): string {
  if (err && typeof err === 'object') return describeProjectError(err as ProjectErrorLike)
  return describeProjectError(null)
}

export function describeProjectError(err: ProjectErrorLike | null | undefined): string {
  const status = Number(err?.status || 0)
  const code = String(err?.code || '')
  const message = String(err?.message || '')
  if (!err) return '请求失败，请稍后重试。'
  if ((status === 0 && !code) || code === 'NETWORK_ERROR') return '网络连接异常或服务无响应；请先刷新列表核实是否已写入，再决定是否重试。'
  if (code === 'VERSION_REQUIRED' || status === 428) return `缺少对象版本号（428 VERSION_REQUIRED）：已提示刷新重取最新版本，${message || '本次未执行'}。`
  if (code === 'STALE_VERSION' || status === 412) return `版本已变化（412 STALE_VERSION）：请对照服务端最新值后使用新 If-Match 重新提交；${message || ''}`
  if (code === 'KEY_CONFLICT') return '幂等键与原请求内容不一致（KEY_CONFLICT）；请勿修改同一幂等键对应参数，核对后重试。'
  if (code === 'CSRF_FAILED' || code === 'CSRF_REQUIRED_LOCAL') return 'CSRF 防伪校验未通过，请重新口令验证后再执行写操作。'
  if (status === 403) return `${message || '无权限执行该操作'}（服务端逐对象鉴权拒绝，未泄露越权数据）`
  if (status === 404 || code.endsWith('_HIDDEN')) return '对象不存在或当前账号不可见（统一隐藏，不区分存在但无权）。'
  if (code === '04_001_SCOPE_BALANCE') return `${message || '范围重复分配或超出标的可用数量'}（409 04_001_SCOPE_BALANCE）`
  if (code === '04_001_START') return `${message || '未满足开工/立项条件'}（409 04_001_START；未生效合同须提前开工批准，项目类履约待办须存在）`
  if (code === '04_002_WEIGHT') return `${message || '里程碑权重超出范围'}（422 04_002_WEIGHT；权重合计不得超过 100%）`
  if (code === '04_003_REQUIREMENT') return `${message || '验收依据缺失'}（422 04_003_REQUIREMENT）`
  if (code === '04_004_DEPENDENCY') return `${message || '前置依赖冲突'}（409 04_004_DEPENDENCY；禁用跨项目/重复/环路依赖）`
  if (code === '04_005_HOURS') return `${message || '工时不合法'}（422 04_005_HOURS；须 >0 且单日累计 ≤24 小时并在项目计划期间内）`
  if (code === '04_006_RISK_OWNER') return `${message || '风险责任人无效'}（422 04_006_RISK_OWNER）`
  if (code === '04_007_BASELINE') return `${message || '缺少已核基线'}（409 04_007_BASELINE；须先完成里程碑等基线）`
  if (code === '04_008_VERSION') return `${message || '项目版本不符'}（409 04_008_VERSION；已刷新重取）`
  if (code === '04_009_CHECKLIST') return `${message || '上线检查清单未全部通过或存在阻断项'}（409 04_009_CHECKLIST）`
  if (code === '04_010_ARTIFACT') return `${message || '交付文件未就绪'}（422 04_010_ARTIFACT）`
  if (code === '04_011_ACCEPTANCE') return `${message || '存在未决验收轮次或阶段不符'}（409 04_011_ACCEPTANCE）`
  if (code === '04_012_PROJECT_ACCESS') return `${message || '项目访问未开放'}（409 04_012_PROJECT_ACCESS；当前账号无已披露项目或站点准入未通过）`
  if (code === '04_013_PROJECT') return `${message || '项目不可查'}（422 04_013_PROJECT；仅展示已披露公开进度）`
  if (code === '04_014_ROUND') return `${message || '验收轮次失效或当前账号无权确认'}（422 04_014_ROUND；可能轮次已变化、非指定验收人或未披露）`
  if (code === '04_014_INCOMPLETE') return `${message || '缺少逐项意见或退回未填写原因'}（422 04_014_INCOMPLETE）`
  if (code === '04_015_HANDOVER') return `${message || '移交材料未就绪或阶段不符'}（422 04_015_HANDOVER）`
  if (code === '04_016_SCOPE') return `${message || '不在确认范围'}（422 04_016_SCOPE；仅待客户确认且已披露变更可确认/退回）`
  if (code === '04_018_DISCLOSURE') return `${message || '变更未向客户开放'}（409 04_018_DISCLOSURE）`
  if (code === '04_019_DUPLICATE') return `${message || '模板业务键重复'}（409 04_019_DUPLICATE）`
  if (code === '04_019_CONSTRAINT') return `${message || '模板结构不满足约束'}（422 04_019_CONSTRAINT；须含阶段、时长、任务与验收条件）`
  if (code === '04_019_REFERENCE') return `${message || '模板引用无效'}（422 04_019_REFERENCE）`
  if (code === '04_020_LOCKED') return '项目资料已冻结（409 04_020_LOCKED），仅立项/计划阶段可修改基础资料。'
  if (code === '04_020_EMPTY' || code === '04_021_EMPTY') return '无变更字段（422 04_020_EMPTY / 04_021_EMPTY）：请修改后再提交。'
  if (code === '04_021_LOCKED') return '任务或项目资料已冻结（409 04_021_LOCKED）。'
  if (code.endsWith('_STATE')) return `${message || '当前状态无适用操作'}（422 ${code}；已刷新页面状态与可办按钮）`
  if (code.endsWith('_GUARD')) return `${message || '前置条件不满足'}（409 ${code}；未写入数据，请核对原单）`
  if (code.endsWith('_EVIDENCE')) return `${message || '审批凭据或处置依据不满足'}（422 ${code}；未写入数据）`
  if (status === 429 || status === 503 || status >= 500) return `${message || '服务暂不可用'}；请按服务端间隔重试，未确认成功前不要重复新建对象。`
  if (status === 409) return `${message || '业务冲突'}（409 ${code || 'CONFLICT'}；未写入数据）`
  if (status === 422) return `${message || '参数校验未通过'}（422 ${code || 'INVALID'}）`
  if (message) return `${message}${code ? `（${code}）` : status ? `（HTTP ${status}）` : ''}`
  return `请求失败（HTTP ${status || '?'}${code ? ` ${code}` : ''}）`
}

// ---------------------------------------------------------------------------
// 展示格式化快捷（掩码/隐藏按后端策略渲染，不回填、不伪造 0.00）
// ---------------------------------------------------------------------------

export function pmText(value: unknown): string {
  return textOrMasked(value)
}

export function pmMoney(value: unknown): string {
  return moneyOrMasked(value)
}

export function pmQuantity(value: unknown): string {
  if (value === undefined) return '无查看权限'
  if (value === null || value === '') return '—'
  if (isMaskedField(value)) return String(value)
  return formatQuantity(value)
}

export function pmDate(value: unknown): string {
  if (value === undefined) return '无查看权限'
  if (value === null || value === '') return '—'
  return String(value)
}

export function formatProjectMoney(value: unknown): string {
  if (isMaskedField(value)) return String(value)
  return formatMoney(value)
}
