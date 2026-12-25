import { isMaskedValue } from '@/lib/mask'
import { isUuid, newUuid } from '@/lib/ids'
import { addDecimal, cmpDecimal, formatMoney, isDecimalText, mulDecimal, roundDecimal } from '@/lib/decimal'
import { asRow, str, type Row } from '@/lib/b2Types'
import type { TagTone } from '@/lib/stateMachine'

// ---------------------------------------------------------------------------
// 常量与口径（docs/PRODUCT.md §3.4 / §6.9 A 口径 / §1.5 顺延）
// ---------------------------------------------------------------------------

export const B4_NOT_CONNECTED = '—（财务模块 B4 未接入）'
export const S2_NOT_CONNECTED = '—（项目 S2 未接入）'
export const RENEWAL_NOT_CONNECTED = '—（资产/续费 B4 未接入）'
export const ARCHIVED_NOT_SET = '未归档'
export const TBD_49_REVOKE_REASON = '收回接口未开放（TBD-49），当前仅可查看开放记录；再次开放由服务端另建凭据。'
export const TBD_40_CONFIRM_NOTE = '在线确认合同能力待接口补齐（TBD-40），S1 仅提供只读查阅；不提供内部确认/拒签替代按钮，不伪造确认。'
export const A4_PAYMENT_NOTE = '仅展示合同约定的收款节点与合同侧可证实的触发事实（签齐/生效）；应收、到账、认领、核销、开票、逾期归 B4 模块 06，本页不展示任何财务到账/核销/开票/逾期结论，不以节点触发冒充到账。'

export const APPROVAL_REQUIRED_HINT = '缺少已通过审批单，暂不能办理（审批中心 B5 未开放）；不伪造审批通过。'
export const APPROVAL_SUSPEND_HINT =
  '未携带已通过审批单提交：将进入评审（review）挂起，待审批中心（B5）处理，本页不会伪造审批通过；携带已通过审批单时将一次性消费并连续完成送审＋通过。'

export const FUEL_NOT_OPEN = '电子签约未启用，请使用线下签署归档（S1 仅线下）。'

export interface DeferredFeature {
  key: string
  label: string
  reason: string
}

/** 顺延与禁用能力（S1 不提供可用入口，如实说明，不伪造）。 */
export const DEFERRED_FEATURES: DeferredFeature[] = [
  { key: 'esign', label: '电子签约', reason: '电子签约接口独立启用，S1 未接入第三方电子签；签署方式仅线下归档。' },
  { key: 'pdf-export', label: 'PDF 导出 / 打印 / 打包', reason: '导出能力未开放（依赖模块 15 文件/导出，B6；TBD-48）。' },
  { key: 'renewal', label: '续费提醒 / 续费申请', reason: '续费属模块 07/13 与 B4 资产续费（TBD-52），S1 不新增续费入口。' },
  { key: 'schedule', label: '定时发布 / 定时生效 / 自动到期', reason: '定时发布调度与 Worker 属 B6，S1 不提供定时动作。' },
  { key: 'archive', label: '合同归档动作', reason: '无归档 API/动作（TBD-48），仅只读展示 archived_at（为空显示未归档）。' },
  { key: 'collaborator', label: '协作人维护', reason: 'ct_member 无写接口（B3-D-11 / TBD-55），协作人仅只读列表/详情。' },
  { key: 'template-new-version', label: '模板新版本 / 可选条款 / 附件清单', reason: 'TBD-56 未定义；仅支持现有字段登记与启停。' },
  { key: 'copy-contract', label: '复制合同', reason: '无复制接口（TBD-55），不以前端复制伪造。' },
  { key: 'ratio-plan', label: '比例分期 / 整单优惠 / 履约起止', reason: 'API-03-003 未收入比例与折扣入参（TBD-46），仅支持固定价按金额分期。' },
]

export const DISCLOSURE_SCOPES: Array<{ value: string; label: string }> = [
  { value: 'body', label: '正文（body）' },
  { value: 'attachments', label: '附件清单（attachments）' },
  { value: 'signature', label: '签署凭据（signature）' },
  { value: 'amount', label: '金额（amount）' },
  { value: 'payment_nodes', label: '收款节点（payment_nodes）' },
  { value: 'delivery_nodes', label: '交付节点（delivery_nodes）' },
]

export const FORBIDDEN_DISCLOSURE_SCOPES = ['cost', 'bottom_price', 'commission', 'approval_comment', 'internal_note']

export const TEMPLATE_ALLOWED_VARS = [
  'seller',
  'buyer',
  'title',
  'fixed_amount',
  'signers',
  'service_start',
  'payment_terms',
  'delivery_scope',
]

// ---------------------------------------------------------------------------
// 状态标签（中文 + 图标语义，不只靠颜色）
// ---------------------------------------------------------------------------

export function signLabel(v: unknown): string {
  return ({ unsigned: '未签', partial: '部分', signed: '签齐' } as Record<string, string>)[String(v ?? '')] || String(v ?? '—')
}
export function legalLabel(v: unknown): string {
  return (
    ({ draft: '草稿', pending: '待生效', active: '生效', terminated: '终止', void: '作废' } as Record<string, string>)[String(v ?? '')] ||
    String(v ?? '—')
  )
}
export function deliveryLabel(v: unknown): string {
  return (
    ({ pending: '待履约', running: '履约中', paused: '暂停', completed: '完成', ended: '结束' } as Record<string, string>)[
      String(v ?? '')
    ] || String(v ?? '—')
  )
}
export function versionLabel(v: unknown): string {
  return (
    ({ draft: '草稿', review: '审批中（评审）', locked: '锁定送签', active: '生效', replaced: '已替代', void: '作废' } as Record<
      string,
      string
    >)[String(v ?? '')] || String(v ?? '—')
  )
}
export function changeLabel(v: unknown): string {
  return (
    ({ draft: '草稿', review: '审批中', signing: '签署', active: '生效', withdrawn: '撤回' } as Record<string, string>)[
      String(v ?? '')
    ] || String(v ?? '—')
  )
}
export function signStatusLabel(v: unknown): string {
  return (
    ({ pending: '待签', signed: '已签', returned: '退回', review: '复核' } as Record<string, string>)[String(v ?? '')] ||
    String(v ?? '—')
  )
}
export function jobStateLabel(v: unknown): string {
  return (
    ({ pending: '待办', running: '执行', done: '完成', unknown: '未知', failed: '失败' } as Record<string, string>)[
      String(v ?? '')
    ] || String(v ?? '—')
  )
}
export function templateActiveLabel(v: unknown): string {
  return v === true ? '启用' : '停用'
}
export function disclosureAccessLabel(row: Row): string {
  return row.revoked_at ? '已撤销（revoked）' : '已授权（granted）'
}

const DANGER_STATES = new Set(['terminated', 'void', 'failed', 'returned', 'withdrawn', 'rejected'])
const SUCCESS_STATES = new Set(['signed', 'active', 'completed', 'done', 'locked', 'granted'])
const WARN_STATES = new Set(['partial', 'paused', 'review', 'signing', 'unknown', 'expiring', 'replaced'])

export function b3Tone(state: unknown): TagTone {
  const s = String(state ?? '').toLowerCase()
  if (DANGER_STATES.has(s)) return 'danger'
  if (SUCCESS_STATES.has(s)) return 'success'
  if (WARN_STATES.has(s)) return 'warning'
  if (s === 'pending' || s === 'draft' || s === 'running') return 'processing'
  return 'info'
}

// ---------------------------------------------------------------------------
// 动作矩阵（SM03xx 全部人工动作码 → API-03-xxx 规则 + 审批/凭据要求）
// ---------------------------------------------------------------------------

export type ApprovalNeed = 'none' | 'optional' | 'required'

export interface B3ActionOption {
  label: string
  act: string
  resource: 'ct-template' | 'ct-contract' | 'ct-version' | 'ct-change' | 'ct-delivery-job'
  ruleId: string
  reasonDefault?: string
  danger?: boolean
  needsEvidence?: boolean
  evidenceHint?: string
  needsEvidenceOrConclusion?: boolean
  needsApproval?: ApprovalNeed
  approvalHint?: string
  needsUntil?: boolean
  needsConclusion?: boolean
  /** 对象当前状态不满足业务前置时保留禁用并紧邻展示原因 */
  disabledReason?: string
}

export function templateActions(row: Row): B3ActionOption[] {
  if (row.active === true) {
    return [
      {
        label: '停用',
        act: 'sm0301-1-a02',
        resource: 'ct-template',
        ruleId: 'ct.template.disable',
        reasonDefault: '复核影响范围后停用模板：禁止新引用，保留已签合同引用',
        danger: true,
      },
    ]
  }
  return [
    {
      label: '启用',
      act: 'sm0301-1-a01',
      resource: 'ct-template',
      ruleId: 'ct.template.enable',
      reasonDefault: '参数及依赖有效，启用模板开放新业务引用',
    },
  ]
}

export function contractActions(row: Row, opts: { hasLockedVersion?: boolean } = {}): B3ActionOption[] {
  const sign = str(row, 'sign_state')
  const legal = str(row, 'legal_state')
  const delivery = str(row, 'delivery_state')
  const out: B3ActionOption[] = []
  const signedEvidenceHint = '已签合同须提供双方处置依据文件 UUID（evidence_ids）'

  if (sign === 'partial') {
    out.push({
      label: '齐签',
      act: 'sm0302-1-a02',
      resource: 'ct-contract',
      ruleId: 'ct.contract.signComplete',
      reasonDefault: '双方线下签署件均已复核一致，确认签齐',
    })
  }
  if ((sign === 'partial' || sign === 'signed') && (legal === 'draft' || legal === 'pending')) {
    out.push({
      label: '换版（重置签署轮次）',
      act: sign === 'partial' ? 'sm0302-1-a03' : 'sm0302-1-a04',
      resource: 'ct-contract',
      ruleId: 'ct.contract.resign',
      reasonDefault: '原签件已依法处置，换版重新签署',
      danger: true,
      needsEvidence: true,
      evidenceHint: '未生效且原签件已依法处置：须提供处置依据文件 UUID（evidence_ids 至少 1 个）',
    })
  }
  if (legal === 'draft') {
    out.push({
      label: '待生效',
      act: 'sm0302-2-a01',
      resource: 'ct-contract',
      ruleId: 'ct.contract.pending',
      reasonDefault: '合同已签齐且版本核准，进入待生效',
      needsApproval: 'required',
      approvalHint: APPROVAL_REQUIRED_HINT,
      ...(sign !== 'signed'
        ? { disabledReason: '未签齐不可进入待生效（需先完成 SM0302-1 齐签）' }
        : opts.hasLockedVersion === false
          ? { disabledReason: '缺少锁定送签版本，不可进入待生效' }
          : {}),
    })
    out.push({
      label: '作废',
      act: 'sm0302-2-a05',
      resource: 'ct-contract',
      ruleId: 'ct.contract.void',
      reasonDefault: '草稿合同作废，释放报价占用，合同编号不复用',
      danger: true,
      needsEvidence: sign !== 'unsigned',
      evidenceHint: signedEvidenceHint,
    })
  }
  if (legal === 'pending') {
    out.push({
      label: '复审（退回草稿）',
      act: 'sm0302-2-a02',
      resource: 'ct-contract',
      ruleId: 'ct.contract.recheck',
      reasonDefault: '签署差异核实并处置，退回草稿重审',
      danger: true,
    })
    out.push({
      label: '生效',
      act: 'sm0302-2-a03',
      resource: 'ct-contract',
      ruleId: 'ct.contract.effect',
      reasonDefault: '生效条件核验满足，确认生效并固化版次',
    })
    out.push({
      label: '作废',
      act: 'sm0302-2-a06',
      resource: 'ct-contract',
      ruleId: 'ct.contract.void',
      reasonDefault: '待生效合同作废，释放报价占用，合同编号不复用',
      danger: true,
      needsEvidence: sign !== 'unsigned',
      evidenceHint: signedEvidenceHint,
    })
  }
  if (legal === 'active') {
    out.push({
      label: '终止',
      act: 'sm0302-2-a04',
      resource: 'ct-contract',
      ruleId: 'ct.contract.terminate',
      reasonDefault: '审批及处置依据齐备，终止合同并记录截止日',
      danger: true,
      needsEvidence: true,
      evidenceHint: '需提供处置依据文件 UUID（evidence_ids 至少 1 个）',
      needsApproval: 'required',
      approvalHint: APPROVAL_REQUIRED_HINT,
    })
  }
  if (delivery === 'pending') {
    out.push({
      label: '启动履约',
      act: 'sm0302-3-a01',
      resource: 'ct-contract',
      ruleId: 'ct.contract.deliveryStart',
      reasonDefault: '启动履约并登记范围',
      needsApproval: legal === 'active' ? 'none' : 'required',
      approvalHint: legal === 'active' ? '' : '合同未生效，例外开工需已通过审批单（审批中心 B5 未开放）',
    })
    out.push({
      label: '结束履约',
      act: 'sm0302-3-a05',
      resource: 'ct-contract',
      ruleId: 'ct.contract.deliveryEnd',
      reasonDefault: '终止处置确认后结束履约，保留已交付范围',
      danger: true,
      needsEvidence: legal !== 'terminated' && legal !== 'void',
      evidenceHint: '需提供终止处置确认依据（或合同已终止/作废）',
    })
  }
  if (delivery === 'running') {
    out.push({
      label: '暂停履约',
      act: 'sm0302-3-a02',
      resource: 'ct-contract',
      ruleId: 'ct.contract.deliveryPause',
      reasonDefault: '暂停履约并冻结受影响项',
      needsUntil: true,
    })
    out.push({
      label: '完结履约',
      act: 'sm0302-3-a04',
      resource: 'ct-contract',
      ruleId: 'ct.contract.deliveryComplete',
      reasonDefault: '全部履约待办已完成，归集凭证完结',
    })
    out.push({
      label: '结束履约',
      act: 'sm0302-3-a06',
      resource: 'ct-contract',
      ruleId: 'ct.contract.deliveryEnd',
      reasonDefault: '终止处置确认后结束履约，保留已交付范围',
      danger: true,
      needsEvidence: legal !== 'terminated' && legal !== 'void',
      evidenceHint: '需提供终止处置确认依据（或合同已终止/作废）',
    })
  }
  if (delivery === 'paused') {
    out.push({
      label: '恢复履约',
      act: 'sm0302-3-a03',
      resource: 'ct-contract',
      ruleId: 'ct.contract.deliveryResume',
      reasonDefault: '条件恢复，更新履约计划',
      needsUntil: true,
    })
    out.push({
      label: '结束履约',
      act: 'sm0302-3-a07',
      resource: 'ct-contract',
      ruleId: 'ct.contract.deliveryEnd',
      reasonDefault: '终止处置确认后结束履约，保留已交付范围',
      danger: true,
      needsEvidence: legal !== 'terminated' && legal !== 'void',
      evidenceHint: '需提供终止处置确认依据（或合同已终止/作废）',
    })
  }
  return out
}

export function versionActions(row: Row): B3ActionOption[] {
  const state = str(row, 'state')
  const out: B3ActionOption[] = []
  if (state === 'draft') {
    out.push({
      label: '送审',
      act: 'sm0303-1-a01',
      resource: 'ct-version',
      ruleId: 'ct.version.submit',
      reasonDefault: '版本资料齐备，送审并进入审批',
      needsApproval: 'optional',
      approvalHint: APPROVAL_SUSPEND_HINT,
    })
    out.push({
      label: '废止',
      act: 'sm0303-1-a06',
      resource: 'ct-version',
      ruleId: 'ct.version.abolish',
      reasonDefault: '换版处置，废止草稿版本并释放报价占用',
      danger: true,
      needsEvidence: true,
      evidenceHint: '需提供换版处置依据文件 UUID（evidence_ids 至少 1 个）',
      needsApproval: 'required',
      approvalHint: APPROVAL_REQUIRED_HINT,
    })
  }
  if (state === 'locked') {
    out.push({
      label: '废止',
      act: 'sm0303-1-a07',
      resource: 'ct-version',
      ruleId: 'ct.version.abolish',
      reasonDefault: '换版处置，废止锁定版本并释放报价占用',
      danger: true,
      needsEvidence: true,
      evidenceHint: '需提供换版处置依据文件 UUID（evidence_ids 至少 1 个）',
      needsApproval: 'required',
      approvalHint: APPROVAL_REQUIRED_HINT,
    })
  }
  return out
}

export function changeActions(row: Row): B3ActionOption[] {
  const status = str(row, 'status')
  const out: B3ActionOption[] = []
  if (status === 'draft') {
    out.push({
      label: '送审',
      act: 'sm0308-1-a01',
      resource: 'ct-change',
      ruleId: 'ct.change.submit',
      reasonDefault: '差额及影响齐备，送审变更单',
      needsApproval: 'optional',
      approvalHint: APPROVAL_SUSPEND_HINT,
    })
    out.push({
      label: '撤回',
      act: 'sm0308-1-a05',
      resource: 'ct-change',
      ruleId: 'ct.change.withdraw',
      reasonDefault: '撤回草稿变更单并释放预留',
      danger: true,
    })
  }
  if (status === 'review') {
    out.push({
      label: '撤回（审批中）',
      act: 'sm0308-1-a06',
      resource: 'ct-change',
      ruleId: 'ct.change.withdraw',
      reasonDefault: '审批允许后撤回审批中的变更单',
      danger: true,
      needsApproval: 'required',
      approvalHint: '审批中撤回需已通过审批单（审批中心 B5 未开放）；不伪造审批通过。',
    })
  }
  if (status === 'signing') {
    out.push({
      label: '生效',
      act: 'sm0308-1-a04',
      resource: 'ct-change',
      ruleId: 'ct.change.effect',
      reasonDefault: '原版未变且签署条件满足，按差额生效',
      needsEvidence: true,
      evidenceHint: '需提供签署条件满足依据文件 UUID（evidence_ids 至少 1 个）',
    })
  }
  return out
}

export function jobActions(row: Row): B3ActionOption[] {
  const state = str(row, 'state')
  if (state === 'pending') {
    return [
      {
        label: '办理（领取）',
        act: 'sm0311-1-a01',
        resource: 'ct-delivery-job',
        ruleId: 'ct.job.start',
        reasonDefault: '领取并办理该履约待办',
        needsConclusion: true,
      },
    ]
  }
  if (state === 'running' || state === 'unknown') {
    return [
      {
        label: '确认完成',
        act: state === 'running' ? 'sm0311-1-a02' : 'sm0311-1-a03',
        resource: 'ct-delivery-job',
        ruleId: 'ct.job.confirm',
        reasonDefault: '已取得成功凭据或免立项理由，确认完成',
        needsEvidenceOrConclusion: true,
        evidenceHint: '须提供成功凭据文件 UUID（evidence_ids），或待办动作为免立项（exempt）时填写办理结论；若为 unknown 状态不可重发，只能确认或转失败。',
      },
    ]
  }
  if (state === 'failed') {
    return [
      {
        label: '重试（沿用原键）',
        act: 'sm0311-1-a07',
        resource: 'ct-delivery-job',
        ruleId: 'ct.job.retry',
        reasonDefault: '已排除重复，沿用原业务键重试',
      },
    ]
  }
  return []
}

export interface SignDecisionOption {
  label: string
  decision: 'reject' | 'review' | 'approve' | 'return'
  danger?: boolean
  disabledReason?: string
}

/** SM0306-1 签署决定：同人复核拦截（复核人不得为合同经办人，A1 / TBD-41）。 */
export function signatureDecisionActions(row: Row, opts: { isContractOwner: boolean }): SignDecisionOption[] {
  const status = str(row, 'status')
  const dualBlock = opts.isContractOwner ? '需由另一名有权限人员复核（当前账号为合同经办人，双人复核拦截）' : ''
  const out: SignDecisionOption[] = []
  if (status === 'pending') {
    out.push({ label: '拒签', decision: 'reject', danger: true })
    out.push({ label: '发起复核（发现差异）', decision: 'review' })
  } else if (status === 'signed') {
    out.push({ label: '发起复核（发现差异）', decision: 'review' })
    out.push({ label: '复核核准', decision: 'approve', ...(opts.isContractOwner ? { disabledReason: dualBlock } : {}) })
  } else if (status === 'review') {
    out.push({ label: '复核核准', decision: 'approve', ...(opts.isContractOwner ? { disabledReason: dualBlock } : {}) })
    out.push({ label: '复核退回', decision: 'return', danger: true, ...(opts.isContractOwner ? { disabledReason: dualBlock } : {}) })
  }
  return out
}

// ---------------------------------------------------------------------------
// 值展示（掩码/隐藏按后端策略渲染，绝不为掩码值伪造 0.00 或补齐明文）
// ---------------------------------------------------------------------------

export function moneyOrMasked(value: unknown): string {
  if (value === undefined) return '无查看权限'
  if (value === null || value === '') return '—'
  if (isMaskedValue(value)) return String(value)
  if (typeof value === 'string' || typeof value === 'number') return formatMoney(value)
  return '—'
}

export function textOrMasked(value: unknown): string {
  if (value === undefined) return '无查看权限'
  if (value === null || value === '') return '—'
  if (isMaskedValue(value)) return String(value)
  if (typeof value === 'boolean') return value ? '是' : '否'
  if (typeof value === 'object') {
    try {
      return JSON.stringify(value)
    } catch {
      return '—'
    }
  }
  return String(value)
}

/** 判断对象是否携带被后端掩码/隐藏的金额字段（用于禁用编辑与回填保护）。 */
export function hasMaskedAmount(row: Row): boolean {
  return ['fixed_amount', 'estimated_amount', 'net_amount', 'tax', 'discount'].some((k) => isMaskedValue(row[k]))
}

// ---------------------------------------------------------------------------
// 请求体构造与前置校验（与后端 deny_unknown_fields 严格对齐）
// ---------------------------------------------------------------------------

export interface ActionFormInput {
  reason: string
  evidenceText?: string
  approvalId?: string
  until?: string
  conclusion?: string
  maxReason?: number
}

export function parseUuidList(raw: string): { ok: boolean; ids: string[]; error?: string } {
  const parts = String(raw || '')
    .split(/[\s,，;；]+/)
    .map((s) => s.trim())
    .filter(Boolean)
  const ids: string[] = []
  for (const p of parts) {
    if (!isUuid(p)) return { ok: false, ids: [], error: `不是合法 UUID：${p}` }
    if (!ids.includes(p)) ids.push(p)
  }
  return { ok: true, ids }
}

export function splitListText(raw: string): string[] {
  return String(raw || '')
    .split(/[\s,，;；]+/)
    .map((s) => s.trim())
    .filter(Boolean)
}

export function buildActionBody(input: ActionFormInput): { ok: boolean; body: Row; error?: string } {
  const reason = String(input.reason || '').trim()
  const max = input.maxReason ?? 500
  const len = Array.from(reason).length
  if (len < 1 || len > max) return { ok: false, body: {}, error: `办理原因必填且长度 1~${max} 字` }
  const body: Row = { reason }
  const ev = parseUuidList(input.evidenceText || '')
  if (!ev.ok) return { ok: false, body: {}, error: `凭据文件：${ev.error}` }
  if (ev.ids.length) body.evidence_ids = ev.ids
  const approval = String(input.approvalId || '').trim()
  if (approval) {
    if (!isUuid(approval)) return { ok: false, body: {}, error: '审批单 UUID 格式无效' }
    body.approval_id = approval
  }
  const until = String(input.until || '').trim()
  if (until) body.until = until
  const conclusion = String(input.conclusion || '').trim()
  if (conclusion) {
    if (Array.from(conclusion).length > 1000) return { ok: false, body: {}, error: '办理结论不超过 1000 字' }
    body.conclusion = conclusion
  }
  return { ok: true, body }
}

export interface TemplateClauseInput {
  no: number | string
  content: string
  variablesText?: string
}

export function buildTemplateBody(input: {
  entityId: string
  code: string
  kind: string
  name: string
  sourceId: string
  clauses: TemplateClauseInput[]
}): { ok: boolean; body: Row; error?: string } {
  const entityId = input.entityId.trim()
  const sourceId = input.sourceId.trim()
  const code = input.code.trim()
  const kind = input.kind.trim()
  const name = input.name.trim()
  if (!isUuid(entityId)) return { ok: false, body: {}, error: '签约主体 entity_id 须为合法 UUID' }
  if (!isUuid(sourceId)) return { ok: false, body: {}, error: '模板文件 source_id 须为合法 UUID（sys_file ready）' }
  if (!code || code.length > 48) return { ok: false, body: {}, error: '模板号 code 必填且不超过 48 字' }
  if (!kind || kind.length > 24) return { ok: false, body: {}, error: '合同类型 kind 必填且不超过 24 字' }
  if (!name || name.length > 120) return { ok: false, body: {}, error: '名称 name 必填且不超过 120 字' }
  if (!Array.isArray(input.clauses) || input.clauses.length < 1 || input.clauses.length > 100) {
    return { ok: false, body: {}, error: '模板条款不能为空且不超过 100 条' }
  }
  const clauses: Row[] = []
  const nos = new Set<number>()
  for (const c of input.clauses) {
    const no = Number(c.no)
    if (!Number.isInteger(no) || no < 1) return { ok: false, body: {}, error: '条款号须为正整数且不重复' }
    if (nos.has(no)) return { ok: false, body: {}, error: `条款号重复：${no}` }
    nos.add(no)
    const content = String(c.content || '').trim()
    const len = Array.from(content).length
    if (len < 1 || len > 8000) return { ok: false, body: {}, error: `第 ${no} 条条款内容需在 1~8000 字符` }
    const variables = splitListText(c.variablesText || '')
    const bad = variables.find((v) => !TEMPLATE_ALLOWED_VARS.includes(v))
    if (bad) {
      return {
        ok: false,
        body: {},
        error: `第 ${no} 条变量无效：${bad}（允许：${TEMPLATE_ALLOWED_VARS.join('/')}）`,
      }
    }
    clauses.push({ no, content, variables })
  }
  return { ok: true, body: { entity_id: entityId, code, kind, name, source_id: sourceId, clauses } }
}

export function buildContractBody(input: {
  entityId: string
  customerId: string
  title: string
  kind: string
  source: string
  opportunityId?: string
  parentId?: string
  templateId?: string
}): { ok: boolean; body: Row; error?: string } {
  const entityId = input.entityId.trim()
  const customerId = input.customerId.trim()
  const title = input.title.trim()
  const kind = input.kind.trim()
  const source = input.source.trim()
  if (!isUuid(entityId)) return { ok: false, body: {}, error: '签约主体 entity_id 须为合法 UUID' }
  if (!isUuid(customerId)) return { ok: false, body: {}, error: '客户 customer_id 须为合法 UUID' }
  if (!title || title.length > 200) return { ok: false, body: {}, error: '合同标题必填且不超过 200 字' }
  if (!kind || kind.length > 32) return { ok: false, body: {}, error: '合同类型必填且不超过 32 字' }
  if (!source || source.length > 48) return { ok: false, body: {}, error: '起草来源 source 必填且不超过 48 字' }
  const body: Row = { entity_id: entityId, customer_id: customerId, title, kind, source }
  for (const [key, raw] of [
    ['opportunity_id', input.opportunityId],
    ['parent_id', input.parentId],
    ['template_id', input.templateId],
  ] as Array<[string, string | undefined]>) {
    const v = (raw || '').trim()
    if (!v) continue
    if (!isUuid(v)) return { ok: false, body: {}, error: `${key} 须为合法 UUID` }
    body[key] = v
  }
  return { ok: true, body }
}

export function isFloatingPricing(pricing: string): boolean {
  const p = pricing.trim()
  return p.includes('按次') || p.includes('按人天') || ['metered', 'man_day', 'time'].includes(p.toLowerCase())
}

export interface VersionLineInput {
  stableKey?: string
  quoteLineId?: string
  title: string
  pricing: string
  unit: string
  qty: string
  unitPrice: string
  taxRate: string
  workScopeText: string
}

export interface VersionFormInput {
  parties: { seller: string; buyer: string; signersText: string }
  lines: VersionLineInput[]
  effectiveRule: { mode: string; eventsText: string; firstAmount?: string; effectiveOn?: string }
  paymentTerms: Array<{ installment: number | string; amount: string; trigger: string; termDays: number | string }>
  serviceTerms: { startEvent: string; months?: number | string | null; exceptionsText?: string }
}

export function computeFixedTotal(lines: VersionLineInput[]): { ok: boolean; total: string; error?: string } {
  let total = '0'
  for (let i = 0; i < lines.length; i += 1) {
    const l = lines[i]
    if (!isDecimalText(l.qty) || cmpDecimal(l.qty.trim(), '0') <= 0) {
      return { ok: false, total: '0', error: `第 ${i + 1} 行数量 qty 须为正十进制数（最多 6 位小数）` }
    }
    if (!isDecimalText(l.unitPrice)) {
      return { ok: false, total: '0', error: `第 ${i + 1} 行单价须为非负十进制（最多 6 位小数）` }
    }
    if (isFloatingPricing(l.pricing)) continue
    total = addDecimal(total, roundDecimal(mulDecimal(l.qty.trim(), l.unitPrice.trim()), 2))
  }
  return { ok: true, total: roundDecimal(total, 2) }
}

export function buildVersionBody(input: VersionFormInput): { ok: boolean; body: Row; error?: string } {
  const seller = (input.parties?.seller || '').trim()
  const buyer = (input.parties?.buyer || '').trim()
  if (!seller || seller.length > 180) return { ok: false, body: {}, error: '甲乙方 seller 必填且不超过 180 字' }
  if (!buyer || buyer.length > 180) return { ok: false, body: {}, error: '甲乙方 buyer 必填且不超过 180 字' }
  if (!Array.isArray(input.lines) || input.lines.length < 1) return { ok: false, body: {}, error: '合同标的明细 lines 至少 1 行' }
  const fixed = computeFixedTotal(input.lines)
  if (!fixed.ok) return { ok: false, body: {}, error: fixed.error }
  const lines: Row[] = []
  const stableKeys = new Set<string>()
  for (let i = 0; i < input.lines.length; i += 1) {
    const l = input.lines[i]
    const title = l.title.trim()
    if (!title || title.length > 200) return { ok: false, body: {}, error: `第 ${i + 1} 行名称必填且不超过 200 字` }
    const pricing = l.pricing.trim()
    if (!pricing || pricing.length > 20) return { ok: false, body: {}, error: `第 ${i + 1} 行计价方式 pricing 必填且不超过 20 字` }
    const unit = l.unit.trim()
    if (!unit || unit.length > 24) return { ok: false, body: {}, error: `第 ${i + 1} 行单位 unit 必填且不超过 24 字` }
    const taxRate = l.taxRate.trim()
    if (!isDecimalText(taxRate) || cmpDecimal(taxRate, '0') < 0 || cmpDecimal(taxRate, '1') > 0) {
      return { ok: false, body: {}, error: `第 ${i + 1} 行税率 tax_rate 须为 0~1 的比例字符串（如 0.06）` }
    }
    let workScope: Row
    try {
      const parsed = JSON.parse(l.workScopeText || '{}')
      if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) throw new Error('not-object')
      workScope = parsed as Row
    } catch {
      return { ok: false, body: {}, error: `第 ${i + 1} 行 work_scope 须为 JSON 对象` }
    }
    let stableKey = (l.stableKey || '').trim()
    if (!stableKey) stableKey = newUuid()
    if (!isUuid(stableKey)) return { ok: false, body: {}, error: `第 ${i + 1} 行 stable_key 须为合法 UUID` }
    if (stableKeys.has(stableKey)) return { ok: false, body: {}, error: `第 ${i + 1} 行 stable_key 在版本内重复` }
    stableKeys.add(stableKey)
    const quoteLineId = (l.quoteLineId || '').trim()
    if (quoteLineId && !isUuid(quoteLineId)) return { ok: false, body: {}, error: `第 ${i + 1} 行 quote_line_id 须为合法 UUID` }
    lines.push({
      stable_key: stableKey,
      ...(quoteLineId ? { quote_line_id: quoteLineId } : {}),
      title,
      pricing,
      unit,
      qty: l.qty.trim(),
      unit_price: l.unitPrice.trim(),
      tax_rate: taxRate,
      work_scope: workScope,
    })
  }

  const mode = (input.effectiveRule?.mode || 'all').trim() || 'all'
  const events = splitListText(input.effectiveRule?.eventsText || '')
  const effectiveRule: Row = { mode, events }
  const firstAmount = (input.effectiveRule?.firstAmount || '').trim()
  if (firstAmount) {
    if (!isDecimalText(firstAmount)) return { ok: false, body: {}, error: '首款金额 first_amount 须为非负十进制字符串' }
    effectiveRule.first_amount = firstAmount
  }
  const effectiveOn = (input.effectiveRule?.effectiveOn || '').trim()
  if (effectiveOn) {
    if (!/^\d{4}-\d{2}-\d{2}$/.test(effectiveOn)) return { ok: false, body: {}, error: '生效日期 effective_on 须为 YYYY-MM-DD' }
    effectiveRule.effective_on = effectiveOn
  }

  if (!Array.isArray(input.paymentTerms) || input.paymentTerms.length < 1) {
    return { ok: false, body: {}, error: '收款节点 payment_terms 至少 1 期' }
  }
  const terms: Row[] = []
  let termSum = '0'
  for (let i = 0; i < input.paymentTerms.length; i += 1) {
    const t = input.paymentTerms[i]
    const installment = Number(t.installment)
    const termDays = Number(t.termDays)
    const amount = String(t.amount ?? '').trim()
    const trigger = String(t.trigger ?? '').trim()
    if (!Number.isInteger(installment) || installment < 1) return { ok: false, body: {}, error: `第 ${i + 1} 期 installment 须为正整数` }
    if (!isDecimalText(amount)) return { ok: false, body: {}, error: `第 ${i + 1} 期金额须为非负十进制字符串（两位小数）` }
    if (!trigger || trigger.length > 24) return { ok: false, body: {}, error: `第 ${i + 1} 期触发事件 trigger 必填且不超过 24 字` }
    if (!Number.isInteger(termDays) || termDays < 0) return { ok: false, body: {}, error: `第 ${i + 1} 期账期天数须为非负整数` }
    termSum = addDecimal(termSum, roundDecimal(amount, 2))
    terms.push({ installment, amount: roundDecimal(amount, 2), trigger, term_days: termDays })
  }
  termSum = roundDecimal(termSum, 2)
  if (cmpDecimal(termSum, fixed.total) !== 0) {
    return {
      ok: false,
      body: {},
      error: `固定价分期合计 ${termSum} 与固定含税合同额 ${fixed.total} 不一致（服务端将返回 422 03_003_PLAN）`,
    }
  }

  const startEvent = (input.serviceTerms?.startEvent || '').trim()
  if (!startEvent || startEvent.length > 48) return { ok: false, body: {}, error: '服务起算 start_event 必填且不超过 48 字' }
  const serviceTerms: Row = { start_event: startEvent }
  if (input.serviceTerms.months !== undefined && input.serviceTerms.months !== null && String(input.serviceTerms.months).trim() !== '') {
    const months = Number(input.serviceTerms.months)
    if (!Number.isInteger(months) || months < 0) return { ok: false, body: {}, error: '服务期限 months 须为非负整数或留空' }
    serviceTerms.months = months
  }
  const exceptions = splitListText(input.serviceTerms.exceptionsText || '')
  if (exceptions.length) serviceTerms.exceptions = exceptions

  return {
    ok: true,
    body: {
      parties: { seller, buyer, signers: splitListText(input.parties.signersText || '') },
      lines,
      effective_rule: effectiveRule,
      payment_terms: terms,
      service_terms: serviceTerms,
    },
  }
}

export function buildSignBody(input: {
  side: string
  signer: string
  channel: string
  evidenceId: string
  signedAt: string
}): { ok: boolean; body: Row; error?: string } {
  const side = input.side.trim()
  if (!['甲方', '乙方', 'seller', 'buyer', 'party_a', 'party_b'].includes(side)) {
    return { ok: false, body: {}, error: '签署方须为甲方或乙方' }
  }
  const signer = input.signer.trim()
  if (!signer || signer.length > 100) return { ok: false, body: {}, error: '签署人 signer 必填且不超过 100 字' }
  const channel = input.channel.trim()
  if (channel !== 'offline' && channel !== '线下') {
    return { ok: false, body: {}, error: FUEL_NOT_OPEN }
  }
  const evidenceId = input.evidenceId.trim()
  if (!isUuid(evidenceId)) return { ok: false, body: {}, error: '签署件 evidence_id 须为合法 UUID（sys_file ready）' }
  const signedAt = input.signedAt.trim()
  if (!signedAt) return { ok: false, body: {}, error: '签署时刻 signed_at 必填（RFC3339）' }
  return { ok: true, body: { side, signer, channel: 'offline', evidence_id: evidenceId, signed_at: signedAt } }
}

export function buildCheckBody(input: { decision: string; evidenceId: string; reason: string }): { ok: boolean; body: Row; error?: string } {
  const decision = input.decision.trim().toLowerCase()
  if (!['reject', 'review', 'approve', 'return'].includes(decision)) {
    return { ok: false, body: {}, error: 'decision 仅允许 reject/review/approve/return' }
  }
  const evidenceId = input.evidenceId.trim()
  if (!isUuid(evidenceId)) return { ok: false, body: {}, error: '复核依据 evidence_id 须为合法 UUID（sys_file ready）' }
  const reason = input.reason.trim()
  const len = Array.from(reason).length
  if (len < 1 || len > 500) return { ok: false, body: {}, error: '复核说明 reason 必填且长度 1~500 字' }
  return { ok: true, body: { decision, evidence_id: evidenceId, reason } }
}

export function buildEvidenceBody(input: {
  conditionKey: string
  proofId: string
  receiptId?: string
}): { ok: boolean; body: Row; error?: string } {
  const conditionKey = input.conditionKey.trim()
  if (!conditionKey || conditionKey.length > 80) return { ok: false, body: {}, error: '约定条件编号 condition_key 必填且不超过 80 字' }
  const proofId = input.proofId.trim()
  if (!isUuid(proofId)) return { ok: false, body: {}, error: '证明材料 proof_id 须为合法 UUID（sys_file ready）' }
  const body: Row = { condition_key: conditionKey, proof_id: proofId }
  const receiptId = (input.receiptId || '').trim()
  if (receiptId) {
    if (!isUuid(receiptId)) return { ok: false, body: {}, error: '已认领预收款 receipt_id 须为合法 UUID（B4 fin_claim）' }
    body.receipt_id = receiptId
  }
  return { ok: true, body }
}

export function buildChangeBody(input: {
  kind: string
  delta: string
  lineIdsText?: string
  receivableIdsText?: string
  projectIdsText?: string
  rightIdsText?: string
  reason: string
}): { ok: boolean; body: Row; error?: string } {
  const kind = input.kind.trim()
  if (!kind || kind.length > 24) return { ok: false, body: {}, error: '变更类型 kind 必填且不超过 24 字（增补/减免/延期）' }
  if (kind.includes('终止')) {
    return { ok: false, body: {}, error: '合同终止请使用 SM0302-2-A04 终止动作，变更单仅处理增补/减免/延期（TBD-50）' }
  }
  const delta = input.delta.trim()
  if (!/^-?\d+(\.\d{1,2})?$/.test(delta)) {
    return { ok: false, body: {}, error: '固定含税差额 delta 须为十进制金额（可为负，最多两位小数）' }
  }
  const reason = input.reason.trim()
  const len = Array.from(reason).length
  if (len < 1 || len > 1000) return { ok: false, body: {}, error: '变更依据 reason 必填且长度 1~1000 字' }
  const lineIds = parseUuidList(input.lineIdsText || '')
  if (!lineIds.ok) return { ok: false, body: {}, error: `影响标的行 line_ids：${lineIds.error}` }
  const impact: Row = { line_ids: lineIds.ids }
  for (const [key, raw] of [
    ['receivable_ids', input.receivableIdsText],
    ['project_ids', input.projectIdsText],
    ['right_ids', input.rightIdsText],
  ] as Array<[string, string | undefined]>) {
    const parsed = parseUuidList(raw || '')
    if (!parsed.ok) return { ok: false, body: {}, error: `影响清单 ${key}：${parsed.error}` }
    if (parsed.ids.length) impact[key] = parsed.ids
  }
  return { ok: true, body: { kind, delta, impact, reason } }
}

export function buildDisclosureBody(input: { memberId: string; scopes: string[] }): { ok: boolean; body: Row; error?: string } {
  const memberId = input.memberId.trim()
  if (!isUuid(memberId)) return { ok: false, body: {}, error: '客户成员 member_id 须为合法 UUID（且属于签约客户有效成员）' }
  const allowed = new Set(DISCLOSURE_SCOPES.map((s) => s.value))
  const scopes = Array.from(new Set((input.scopes || []).map((s) => s.trim()).filter(Boolean)))
  if (!scopes.length) return { ok: false, body: {}, error: '开放范围 scope 至少选择 1 项' }
  if (scopes.length > 10) return { ok: false, body: {}, error: '开放范围 scope 不超过 10 项' }
  const forbidden = scopes.find((s) => !allowed.has(s))
  if (forbidden) {
    return {
      ok: false,
      body: {},
      error: `开放范围不允许包含「${forbidden}」（成本/审批意见/提成/内部备注不得对客开放；服务端将返回 422 03_007_DISCLOSURE）`,
    }
  }
  return { ok: true, body: { member_id: memberId, scope: scopes } }
}

// ---------------------------------------------------------------------------
// A4：收款节点仅展示合同侧触发事实
// ---------------------------------------------------------------------------

export interface PaymentTermFact {
  installment: number
  amount: string
  trigger: string
  termDays: number
  fact: string
  triggered: boolean
}

export function paymentTermFacts(version: Row | null | undefined, contract: Row | null | undefined): PaymentTermFact[] {
  const v = asRow(version)
  const c = asRow(contract)
  const raw = Array.isArray(v.payment_terms) ? v.payment_terms : []
  const legal = str(c, 'legal_state')
  const sign = str(c, 'sign_state')
  const out: PaymentTermFact[] = []
  for (const item of raw) {
    const t = asRow(item)
    const trigger = str(t, 'trigger')
    const amount = t.amount
    const isEffectNode = trigger.includes('生效')
    let fact = '待触发（来源：项目 S2 / 财务 B4，合同侧暂无可证事实）'
    let triggered = false
    if (isEffectNode && legal === 'active') {
      fact = '生效节点已触发（合同生效，来源：合同）'
      triggered = true
    } else if (isEffectNode && sign === 'signed' && legal !== 'active') {
      fact = '合同已签齐，待生效确认后触发（来源：合同）'
    }
    out.push({
      installment: Number(t.installment) || out.length + 1,
      amount: isMaskedValue(amount) ? String(amount) : typeof amount === 'string' ? amount : '—',
      trigger,
      termDays: Number(t.term_days) || 0,
      fact,
      triggered,
    })
  }
  return out
}

export function derivedStatusText(kind: 'payment' | 'invoice' | 'delivery' | 'maintenance' | 'renewal'): string {
  switch (kind) {
    case 'delivery':
      return S2_NOT_CONNECTED
    case 'renewal':
      return RENEWAL_NOT_CONNECTED
    default:
      return B4_NOT_CONNECTED
  }
}

// ---------------------------------------------------------------------------
// 错误文案（按服务端错误码给出可操作说明，不泄露他方对象存在性）
// ---------------------------------------------------------------------------

export interface B3ErrorLike {
  status?: number
  code?: string
  message?: string
}

/** 模板/通用入口：把任意错误对象规整为可读文案。 */
export function errText(err: unknown): string {
  if (err && typeof err === 'object') return describeB3Error(err as B3ErrorLike)
  return describeB3Error(null)
}

export function describeB3Error(err: B3ErrorLike | null | undefined): string {
  const status = Number(err?.status || 0)
  const code = String(err?.code || '')
  const message = String(err?.message || '')
  if (!err) return '请求失败，请稍后重试。'
  if ((status === 0 && !code) || code === 'NETWORK_ERROR') return '网络连接异常或服务无响应；请先刷新列表核实是否已写入，再决定是否重试。'
  if (code === 'VERSION_REQUIRED' || status === 428) return `缺少对象版本号（428 VERSION_REQUIRED）：已提示刷新重取最新版本，${message || '本次未执行'}。`
  if (code === 'STALE_VERSION' || status === 412) return `版本已变化（412 STALE_VERSION）：请对照服务端最新值后使用新 If-Match 重新提交；${message || ''}`
  if (code === 'KEY_CONFLICT') return '幂等键与原请求内容不一致（KEY_CONFLICT）；请勿修改同一幂等键对应参数，核对后重试。'
  if (status === 403) return `${message || '无权限执行该操作'}（服务端逐对象鉴权拒绝，未泄露越权数据）`
  if (status === 404) return '对象不存在或当前账号不可见（已移除失效内容，不区分存在但无权）。'
  if (code === '03_011_SIGN_STATE') return `${message || '当前签署阶段不支持该决定'}（409 ${code}；已刷新签署记录状态）`
  if (code.endsWith('_STATE')) return `${message || '当前状态无适用操作'}（422 ${code}；已刷新页面状态与可办按钮）`
  if (code === '03_012_LOCKED') return '合同资料已冻结（409 03_012_LOCKED），仅草稿/待生效可修改标题。'
  if (code === '03_012_EMPTY') return '无变更字段（422 03_012_EMPTY）：请修改标题后再提交。'
  if (code === '03_006_BASE') return '原版本已替代（409 03_006_BASE）：请刷新当前有效版本后再提交补充协议。'
  if (code === '03_004_SIGNATURE') return `${message || '仅锁定送签版本允许签署'}（422 03_004_SIGNATURE）`
  if (code === '03_005_BASIS') return `${message || '生效依据不匹配'}（422 03_005_BASIS）`
  if (code === '03_003_QUOTE_BALANCE') return `${message || '报价剩余额度不足'}（409 03_003_QUOTE_BALANCE；请保留输入并检查超量行）`
  if (code === '03_003_PLAN') return `${message || '固定价分期合计须等于含税合同额'}（422 03_003_PLAN）`
  if (code === '03_002_PARTY') return `${message || '签约主体/客户/商机不一致'}（409 03_002_PARTY；表单已保留）`
  if (code === '03_001_TEMPLATE') return `${message || '模板条款或变量无效'}（422 03_001_TEMPLATE；请定位条款与变量）`
  if (code === '03_007_DISCLOSURE') return `${message || '开放范围超出允许项'}（422 03_007_DISCLOSURE）`
  if (code === '03_030_GUARD') return `${message || '原版已变化或签署条件未满足'}（409 03_030_GUARD；请重新核对差异）`
  if (code.endsWith('_GUARD')) return `${message || '前置条件不满足'}（409 ${code}；未写入数据，请核对原单）`
  if (code.endsWith('_EVIDENCE')) return `${message || '审批凭据或处置依据不满足'}（422 ${code}；未写入数据）`
  if (code === 'CSRF_FAILED' || code === 'CSRF_REQUIRED_LOCAL') return 'CSRF 防伪校验未通过，请重新口令验证后再执行写操作。'
  if (status === 429 || status === 503 || status >= 500) return `${message || '服务暂不可用'}；请按服务端间隔重试，未确认成功前不要重复新建对象。`
  if (status === 409) return `${message || '业务冲突'}（409 ${code || 'CONFLICT'}；未写入数据）`
  if (status === 422) return `${message || '参数校验未通过'}（422 ${code || 'INVALID'}）`
  if (message) return `${message}${code ? `（${code}）` : status ? `（HTTP ${status}）` : ''}`
  return `请求失败（HTTP ${status || '?'}${code ? ` ${code}` : ''}）`
}

/** 变更对照字段清单（原版 vs 新版并排展示）。 */
export function changeCompareRows(oldVersion: Row | null, newVersion: Row | null): Array<{ label: string; oldValue: string; newValue: string; differs: boolean }> {
  const o = asRow(oldVersion)
  const n = asRow(newVersion)
  const fields: Array<[string, string, (v: unknown) => string]> = [
    ['revision', '版本号', (v) => (v === undefined || v === null ? '—' : `第 ${v} 版`)],
    ['state', '状态', (v) => versionLabel(v)],
    ['fixed_amount', '固定含税金额', moneyOrMasked],
    ['estimated_amount', '浮动预计额（不计固定额）', moneyOrMasked],
    ['net_amount', '未税金额', moneyOrMasked],
    ['tax', '税额', moneyOrMasked],
    ['discount', '折扣', moneyOrMasked],
    ['effective_at', '生效时间', textOrMasked],
  ]
  return fields.map(([key, label, fmt]) => {
    const a = fmt(o[key])
    const b = fmt(n[key])
    return { label, oldValue: a, newValue: b, differs: a !== b }
  })
}

/** 合同台账状态带（签署/法律/履约三段摘要）。 */
export function contractStatusBand(row: Row): Array<{ key: string; label: string; value: string; tone: TagTone }> {
  return [
    { key: 'sign', label: '签署 sign_state', value: signLabel(row.sign_state), tone: b3Tone(row.sign_state) },
    { key: 'legal', label: '法律 legal_state', value: legalLabel(row.legal_state), tone: b3Tone(row.legal_state) },
    { key: 'delivery', label: '履约 delivery_state', value: deliveryLabel(row.delivery_state), tone: b3Tone(row.delivery_state) },
  ]
}
