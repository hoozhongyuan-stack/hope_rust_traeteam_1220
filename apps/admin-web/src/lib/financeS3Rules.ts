/**
 * B4-S3 对账与账单中心前端规则（UI-06-09 / UI-06-10 后台部分）。
 * 契约依据 docs/TECH.md §20、apps/api/src/handlers/finance_s3.rs、crates/finance/src/statement.rs、query.rs。
 * 金额一律使用 decimal.ts 的 BigInt 十进制运算，禁止 Number/f64 参与金额计算。
 */
import { addDecimal, cmpDecimal, formatMoney, isDecimalText, roundDecimal, subDecimal } from './decimal'
import type { FinS2Spec } from './financeS2Rules'
import { isPositiveMoney, isUuid, strOrEmpty } from './financeRules'

export type FinS3ResourceKey = 'fin_statement' | 'fin_statement_line' | 'fin_dispute' | 'fin_statement_action'

/** 与 crates/finance/src/query.rs 060～063 / 085～088 的 filters 严格一致（未列出的字段不得作为服务端 query 传入）。 */
export const FIN_S3_RESOURCE_SPECS: Record<FinS3ResourceKey, FinS2Spec> = {
  fin_statement: {
    kebab: 'fin-statement',
    listNo: '060',
    detailNo: '085',
    filters: {
      previous_id: { type: 'uuid' },
      entity_id: { type: 'uuid' },
      status: { type: 'enum', values: ['draft', 'published', 'disputed', 'confirmed', 'replaced'] },
    },
  },
  fin_statement_line: {
    kebab: 'fin-statement-line',
    listNo: '061',
    detailNo: '086',
    filters: {
      statement_id: { type: 'uuid' },
    },
  },
  fin_dispute: {
    kebab: 'fin-dispute',
    listNo: '062',
    detailNo: '087',
    filters: {
      line_id: { type: 'uuid' },
      applicant_id: { type: 'uuid' },
      status: { type: 'enum', values: ['open', 'processing', 'resolved'] },
    },
  },
  fin_statement_action: {
    kebab: 'fin-statement-action',
    listNo: '063',
    detailNo: '088',
    filters: {
      statement_id: { type: 'uuid' },
      actor_id: { type: 'uuid' },
    },
  },
}

export interface S3TagMeta {
  label: string
  type: 'primary' | 'success' | 'warning' | 'danger' | 'info'
}

const STATEMENT_STATUS: Record<string, S3TagMeta> = {
  draft: { label: '草稿', type: 'info' },
  published: { label: '已发布', type: 'success' },
  disputed: { label: '异议中', type: 'warning' },
  confirmed: { label: '已确认', type: 'success' },
  replaced: { label: '已替代', type: 'info' },
}

const DISPUTE_STATUS: Record<string, S3TagMeta> = {
  open: { label: '待处理', type: 'danger' },
  processing: { label: '处理中', type: 'warning' },
  resolved: { label: '已解决', type: 'success' },
}

const STATEMENT_ACTIONS: Record<string, string> = {
  publish: '定版发布',
  resolve: '解决异议恢复发布',
  confirm: '客户在线确认',
  replace: '替代旧版',
}

const LINE_KINDS: Record<string, string> = {
  ar: '应收明细',
  fund: '资金明细',
  invoice: '发票明细',
}

export function statementStatusMeta(status: unknown): S3TagMeta {
  const key = strOrEmpty(status)
  return STATEMENT_STATUS[key] || { label: key || '—', type: 'info' }
}

export function disputeStatusMeta(status: unknown): S3TagMeta {
  const key = strOrEmpty(status)
  return DISPUTE_STATUS[key] || { label: key || '—', type: 'info' }
}

export function statementActionLabel(action: unknown): string {
  const key = strOrEmpty(action)
  return STATEMENT_ACTIONS[key] || key || '—'
}

export function statementLineKindLabel(kind: unknown): string {
  const key = strOrEmpty(kind)
  return LINE_KINDS[key] || key || '—'
}

export function isPendingDisputeStatus(status: unknown): boolean {
  return status === 'open' || status === 'processing'
}

export interface StatementEquation {
  ready: boolean
  balanced: boolean
  expectedClosing: string
  diff: string
}

/** closing = opening + accrued + adjusted − allocated（预收 advance、逾期 overdue 均不参与加减）。 */
function fixed2(raw: string): string {
  const r = roundDecimal(raw, 2)
  const neg = r.startsWith('-') && r !== '0' && r !== '-0'
  const unsigned = neg ? r.slice(1) : r
  const [i, f = ''] = unsigned.split('.')
  return `${neg ? '-' : ''}${i}.${(f + '00').slice(0, 2)}`
}

export function computeStatementEquation(row: Record<string, unknown> | null | undefined): StatementEquation {
  const empty: StatementEquation = { ready: false, balanced: false, expectedClosing: '0.00', diff: '0.00' }
  if (!row) return empty
  const keys = ['opening', 'accrued', 'adjusted', 'allocated', 'closing'] as const
  const vals: string[] = []
  for (const k of keys) {
    const v = row[k]
    if (typeof v !== 'string' && typeof v !== 'number') return empty
    const s = String(v)
    if (!isDecimalText(s)) return empty
    vals.push(s)
  }
  const [opening, accrued, adjusted, allocated, closing] = vals
  const expected = subDecimal(addDecimal(addDecimal(opening, accrued), adjusted), allocated)
  const diff = subDecimal(roundDecimal(closing, 2), roundDecimal(expected, 2))
  return {
    ready: true,
    balanced: cmpDecimal(roundDecimal(expected, 2), roundDecimal(closing, 2)) === 0,
    expectedClosing: fixed2(expected),
    diff: fixed2(diff),
  }
}

export function sumPendingDisputeAmount(disputes: Array<Record<string, unknown>>): string {
  let sum = '0'
  for (const d of disputes) {
    if (!isPendingDisputeStatus(d.status)) continue
    const amt = strOrEmpty(d.amount)
    if (!isDecimalText(amt)) continue
    sum = addDecimal(sum, amt)
  }
  return fixed2(sum)
}

export interface StatementVersionGroup {
  statementNo: string
  versions: Array<Record<string, unknown>>
}

/** 左栏版本链：同一 statement_no 归为一组，组内按 revision DESC 排列。 */
export function groupStatementVersions(rows: Array<Record<string, unknown>>): StatementVersionGroup[] {
  const map = new Map<string, Array<Record<string, unknown>>>()
  for (const row of rows) {
    const no = strOrEmpty(row.statement_no) || strOrEmpty(row.id)
    if (!no) continue
    const arr = map.get(no) || []
    arr.push(row)
    map.set(no, arr)
  }
  const groups: StatementVersionGroup[] = []
  for (const [statementNo, versions] of map.entries()) {
    versions.sort((a, b) => {
      const ra = Number(a.revision ?? 0)
      const rb = Number(b.revision ?? 0)
      if (rb !== ra) return rb - ra
      return strOrEmpty(b.updated_at).localeCompare(strOrEmpty(a.updated_at))
    })
    groups.push({ statementNo, versions })
  }
  groups.sort((a, b) => {
    const ta = strOrEmpty(a.versions[0]?.updated_at)
    const tb = strOrEmpty(b.versions[0]?.updated_at)
    return tb.localeCompare(ta) || a.statementNo.localeCompare(b.statementNo)
  })
  return groups
}

export interface LoadedStatementViewFilter {
  customerId?: string
  statementNo?: string
  startsOn?: string
  endsOn?: string
  hideDraft?: boolean
}

/**
 * 060 仅支持 previous_id/entity_id/status 服务端筛选；客户、期间、单号关键字仅对当前已加载数据做视图筛选。
 * 调用方必须在界面上标注“仅筛选当前已加载数据”。
 */
export function filterLoadedStatements(
  rows: Array<Record<string, unknown>>,
  f: LoadedStatementViewFilter,
): Array<Record<string, unknown>> {
  const cid = (f.customerId || '').trim()
  const kw = (f.statementNo || '').trim().toLowerCase()
  const s = (f.startsOn || '').trim()
  const e = (f.endsOn || '').trim()
  return rows.filter((r) => {
    if (f.hideDraft && r.status === 'draft') return false
    if (cid && strOrEmpty(r.customer_id) !== cid) return false
    if (kw && !strOrEmpty(r.statement_no).toLowerCase().includes(kw)) return false
    const rs = strOrEmpty(r.starts_on)
    const re = strOrEmpty(r.ends_on)
    if (s && (!re || re < s)) return false
    if (e && (!rs || rs > e)) return false
    return true
  })
}

/** 链上更高有效公开版本（published/disputed/confirmed 且 revision 更大）。 */
export function findHigherActiveVersion(
  rows: Array<Record<string, unknown>>,
  current: Record<string, unknown> | null,
): Record<string, unknown> | null {
  if (!current) return null
  const no = strOrEmpty(current.statement_no)
  const rev = Number(current.revision ?? 0)
  if (!no) return null
  const higher = rows
    .filter(
      (r) =>
        strOrEmpty(r.statement_no) === no &&
        Number(r.revision ?? 0) > rev &&
        ['published', 'disputed', 'confirmed'].includes(strOrEmpty(r.status)),
    )
    .sort((a, b) => Number(b.revision ?? 0) - Number(a.revision ?? 0))
  return higher[0] || null
}

export type ReplaceTailCode = 'sm0621-1-a05' | 'sm0621-1-a06' | 'sm0621-1-a07'

export function replaceTailCodeForStatus(status: unknown): ReplaceTailCode | null {
  switch (status) {
    case 'published':
      return 'sm0621-1-a05'
    case 'disputed':
      return 'sm0621-1-a06'
    case 'confirmed':
      return 'sm0621-1-a07'
    default:
      return null
  }
}

export function isReplaceableStatementStatus(status: unknown): boolean {
  return replaceTailCodeForStatus(status) !== null
}

export interface CreateStatementBody {
  entity_id: string
  customer_id: string
  currency: string
  starts_on: string
  ends_on: string
  contract_id?: string
  previous_id?: string
}

export interface CreateStatementInput {
  entity_id: string
  customer_id: string
  currency: string
  starts_on: string
  ends_on: string
  contract_id?: string
  previous_id?: string
}

function isIsoDate(v: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(v)) return false
  const [y, m, d] = v.split('-').map((x) => Number(x))
  const dt = new Date(Date.UTC(y, m - 1, d))
  return dt.getUTCFullYear() === y && dt.getUTCMonth() === m - 1 && dt.getUTCDate() === d
}

export function validateCreateStatement(input: CreateStatementInput): {
  ok: boolean
  errors: Record<string, string>
  body?: CreateStatementBody
} {
  const errors: Record<string, string> = {}
  const entityId = input.entity_id.trim()
  const customerId = input.customer_id.trim()
  const currency = input.currency.trim().toUpperCase()
  const starts = input.starts_on.trim()
  const ends = input.ends_on.trim()
  const contractId = (input.contract_id || '').trim()
  const previousId = (input.previous_id || '').trim()

  if (!isUuid(entityId)) errors.entity_id = '主体 entity_id 须为合法 UUID'
  if (!isUuid(customerId)) errors.customer_id = '客户法人 customer_id 须为合法 UUID'
  if (!/^[A-Z]{3}$/.test(currency)) errors.currency = '币种 currency 须为 3 位字母（如 CNY）'
  if (!isIsoDate(starts)) errors.starts_on = '开始日期 starts_on 须为有效日期（YYYY-MM-DD）'
  if (!isIsoDate(ends)) errors.ends_on = '结束日期 ends_on 须为有效日期（YYYY-MM-DD）'
  if (!errors.starts_on && !errors.ends_on && starts > ends) {
    errors.ends_on = '起日不得晚于止日（starts_on <= ends_on）'
  }
  if (contractId && !isUuid(contractId)) errors.contract_id = '合同 contract_id 选填但须为合法 UUID'
  if (previousId && !isUuid(previousId)) errors.previous_id = 'previous_id 须为合法 UUID'

  if (Object.keys(errors).length) return { ok: false, errors }
  const body: CreateStatementBody = {
    entity_id: entityId,
    customer_id: customerId,
    currency,
    starts_on: starts,
    ends_on: ends,
  }
  if (contractId) body.contract_id = contractId
  if (previousId) body.previous_id = previousId
  return { ok: true, errors, body }
}

export interface StatementActionSpec {
  code: string
  label: string
  shortLabel: string
  kind: 'statement' | 'dispute'
  fromStates: string[]
  conclusionRequired: boolean
  showConclusion: boolean
  approvalMode: 'none' | 'optional'
  danger?: boolean
  summary: string
}

export const S3_ACTION_SPECS = {
  publish: {
    code: 'sm0621-1-a01',
    label: '定版发布（035 / SM0621-1-A01）',
    shortLabel: '定版发布',
    kind: 'statement',
    fromStates: ['draft'],
    conclusionRequired: false,
    showConclusion: false,
    approvalMode: 'none',
    summary: '定版后将立即发布给客户中心，客户可见并可提交异议。执行 draft → published，服务端复核账务等式并写入 issued_at、confirm_by（北京发布日 +7 自然日）与发布凭据。',
  },
  resolve: {
    code: 'sm0621-1-a03',
    label: '解决对账异议（036 / SM0621-1-A03）',
    shortLabel: '解决恢复发布',
    kind: 'statement',
    fromStates: ['disputed'],
    conclusionRequired: true,
    showConclusion: true,
    approvalMode: 'none',
    summary: '仅在全部异议均为 resolved 且等式平衡时可执行（否则 409 06_036_GUARD）。disputed → published 不改明细金额快照；若金额需更正请走「替代」生成新版。',
  },
  replace: {
    code: 'sm0621-1-a05',
    label: '替代旧版（037）',
    shortLabel: '替代旧版',
    kind: 'statement',
    fromStates: ['published', 'disputed', 'confirmed'],
    conclusionRequired: false,
    showConclusion: false,
    approvalMode: 'optional',
    danger: true,
    summary: '严格执行「先发布新版再替代旧版」：仅当存在指向本版、revision 更高且已发布（含 publish 凭据）的新版时服务端才允许执行。成功后旧版进入 replaced 终态，不可撤销，历史确认与异议凭据保留。',
  },
  disputeAccept: {
    code: 'sm0623-1-a01',
    label: '异议接办（038 / SM0623-1-A01）',
    shortLabel: '接办',
    kind: 'dispute',
    fromStates: ['open'],
    conclusionRequired: false,
    showConclusion: false,
    approvalMode: 'none',
    summary: 'open → processing，处理人记为当前员工（org_employee.id）。接办后请先核对原单凭证与银行/核销记录，再答复处理结论。',
  },
  disputeResolve: {
    code: 'sm0623-1-a02',
    label: '异议答复（039 / SM0623-1-A02）',
    shortLabel: '答复',
    kind: 'dispute',
    fromStates: ['processing'],
    conclusionRequired: true,
    showConclusion: true,
    approvalMode: 'none',
    summary: 'processing → resolved，仅关闭本条异议并收口待办，不会自动把父账单 disputed 改回 published。全部异议处理完后请使用「解决对账异议」或「替代」。',
  },
} satisfies Record<string, StatementActionSpec>

export type S3ActionSpecKey = keyof typeof S3_ACTION_SPECS

export interface ActionDialogTarget {
  kind: 'statement' | 'dispute'
  id: string
  rowVersion: number
  status: string
  label: string
  closing?: string
  amount?: string
  revision?: number | string
}

export interface StatementPublishStats {
  closing: string
  advance: string
  lineCount: number
  pendingDisputeCount: number
  equationBalanced: boolean
}

export interface ActionReceipt {
  status: string
  row_version: number
  history_id?: string
  requestId?: string
  actionLabel: string
}

export function actionSpecWithTarget(key: S3ActionSpecKey, targetStatus: string): StatementActionSpec | null {
  const base: StatementActionSpec = S3_ACTION_SPECS[key]
  if (!base.fromStates.includes(targetStatus)) return null
  if (key === 'replace') {
    const tail = replaceTailCodeForStatus(targetStatus)
    if (!tail) return null
    return { ...base, code: tail, label: `替代旧版（037 / ${tail.toUpperCase()}）` }
  }
  return base
}

export interface S3ActionBody {
  reason: string
  conclusion?: string
  approval_id?: string
}

export function buildStatementActionBody(
  spec: StatementActionSpec,
  input: { reason: string; conclusion?: string; approvalId?: string },
): { ok: boolean; error?: string; conclusionError?: string; body?: S3ActionBody } {
  const reason = input.reason.trim()
  if (!reason || reason.length > 500) return { ok: false, error: '原因 reason 必填且长度须为 1～500 字' }
  const body: S3ActionBody = { reason }
  if (spec.showConclusion) {
    const c = (input.conclusion || '').trim()
    if (!c || c.length > 1000) {
      return { ok: false, conclusionError: '处理结论 conclusion 必填且长度须为 1～1000 字' }
    }
    body.conclusion = c
  }
  if (spec.approvalMode === 'optional') {
    const aid = (input.approvalId || '').trim()
    if (aid) {
      if (!isUuid(aid)) return { ok: false, error: '审批单号 approval_id 选填，填写时须为合法 UUID' }
      body.approval_id = aid
    }
  }
  return { ok: true, body }
}

export function isStaleVersionError(err: unknown): boolean {
  const e = err as { status?: unknown; code?: unknown } | null | undefined
  return Boolean(e && (e.status === 412 || e.code === 'STALE_VERSION'))
}

export function isVersionRequiredError(err: unknown): boolean {
  const e = err as { status?: unknown; code?: unknown } | null | undefined
  return Boolean(e && (e.status === 428 || e.code === 'VERSION_REQUIRED'))
}

/** If-Match 412 对照卡行构造：不自动覆盖、不静默重提。 */
export function buildConflictComparisonRows(
  kind: 'statement' | 'dispute',
  local: Record<string, unknown>,
  server: Record<string, unknown> | null,
  draft: { reason: string; conclusion?: string },
): { localRows: Array<{ label: string; value: string }>; serverRows: Array<{ label: string; value: string }> } {
  const moneyField = kind === 'statement' ? 'closing' : 'amount'
  const localRows = [
    { label: '本地基线 row_version', value: strOrEmpty(local.row_version) },
    { label: '本地记录状态', value: statementStatusLabelByKind(kind, local.status) },
    { label: kind === 'statement' ? '本地期末未收' : '本地争议金额', value: formatMoney(local[moneyField]) },
    ...(kind === 'statement' ? [{ label: '本地版本序号', value: strOrEmpty(local.revision) }] : []),
    { label: '本次填写 reason', value: draft.reason || '—' },
    ...(draft.conclusion !== undefined ? [{ label: '本次填写 conclusion', value: draft.conclusion || '—' }] : []),
  ]
  const serverRows = server
    ? [
        { label: '服务端 row_version', value: strOrEmpty(server.row_version) },
        { label: '最新状态', value: statementStatusLabelByKind(kind, server.status) },
        { label: kind === 'statement' ? '最新期末未收' : '最新争议金额', value: formatMoney(server[moneyField]) },
        ...(kind === 'statement'
          ? [
              { label: '服务端版本序号', value: strOrEmpty(server.revision) },
              { label: '更新时间', value: strOrEmpty(server.updated_at) },
            ]
          : [{ label: '解决时间', value: strOrEmpty(server.resolved_at) || '—' }]),
      ]
    : [{ label: '服务端最新数据', value: '尚未拉取成功，请点击重新拉取' }]
  return { localRows, serverRows }
}

function statementStatusLabelByKind(kind: 'statement' | 'dispute', status: unknown): string {
  const meta = kind === 'statement' ? statementStatusMeta(status) : disputeStatusMeta(status)
  return `${meta.label}（${strOrEmpty(status) || '—'}）`
}

/**
 * 087 字段展示模式（b4/backend-s3 9a7630d：get_record 按 field_modes 返回全文 / 掩码 / 省略键）：
 *  服务端 get_record 对 reason/decision 的处理：
 *   - field_modes=full → 原样字符串（full）
 *   - field_modes=hidden → 从 JSON 对象删除该键（省略）
 *   - field_modes=masked 或其他缺省 → mask_sensitive_text：长度 1 输出 "***"，长度 >=2 输出 "{首字符}***"
 *  087 响应不附带 field_modes 元数据，因此前端以「087 对象是否含该键 + 值是否为服务端掩码形态（末尾 ***）」确定性判定，
 *  绝不用字符串猜测全文、绝不把掩码值标注成原文、也绝不回退到 sys_audit 拼凑文本。
 */
export type DisputeFieldMode = 'full' | 'masked' | 'hidden' | 'empty' | 'error' | 'loading'

export interface DisputeFieldView {
  mode: DisputeFieldMode
  text: string
  tagText: string
  tagType: 'success' | 'warning' | 'info' | 'danger'
  /** 是否为服务端返回的完整原文（仅 full 为 true） */
  isOriginal: boolean
}

/** 服务端 mask_sensitive_text 的输出形态：恰为 "***"（单字符原值掩码）或以 "***" 结尾（首字符+***）。 */
export function isMaskedFieldText(v: unknown): boolean {
  return typeof v === 'string' && v.endsWith('***') && v.trim().length >= 3
}

export function dispute087FieldView(opts: {
  field: 'reason' | 'decision'
  loading: boolean
  row: Record<string, unknown> | null | undefined
  error?: string
}): DisputeFieldView {
  const { field, loading, row, error } = opts
  if (error) {
    return {
      mode: 'error',
      text: `087 详情读取失败（${error}），本页不展示未经 087 确认的文本。`,
      tagText: '087失败',
      tagType: 'danger',
      isOriginal: false,
    }
  }
  if (!row) {
    return {
      mode: 'loading',
      text: loading ? '正在通过 087 详情接口读取受控字段…' : '087 未返回该条异议详情记录。',
      tagText: loading ? '加载中' : '未返回',
      tagType: 'info',
      isOriginal: false,
    }
  }
  if (!Object.prototype.hasOwnProperty.call(row, field)) {
    return {
      mode: 'hidden',
      text: '当前账号按服务端字段权限（field_modes=hidden）未获返回该字段，087 响应已省略此键，非空文本原文。',
      tagText: '权限省略',
      tagType: 'warning',
      isOriginal: false,
    }
  }
  const raw = row[field]
  if (raw === null || raw === undefined || (typeof raw === 'string' && !raw.trim())) {
    if (field === 'decision' && raw === null) {
      return {
        mode: 'empty',
        text: '尚未形成处理结论（087 decision 为空；异议尚未答复或结论字段为空）。',
        tagText: '暂无结论',
        tagType: 'info',
        isOriginal: false,
      }
    }
    return {
      mode: field === 'decision' ? 'empty' : 'hidden',
      text: field === 'decision' ? '尚未形成处理结论（decision 为空文本）。' : '087 返回的 reason 为空文本。',
      tagText: field === 'decision' ? '暂无结论' : '原文为空',
      tagType: 'info',
      isOriginal: false,
    }
  }
  if (typeof raw !== 'string') {
    return {
      mode: 'error',
      text: `087 返回的 ${field} 类型异常（非文本），已拒绝按原文展示。`,
      tagText: '类型异常',
      tagType: 'danger',
      isOriginal: false,
    }
  }
  if (isMaskedFieldText(raw)) {
    return {
      mode: 'masked',
      text: `已按字段权限掩码（masked，以下仅为掩码值而非完整原文）：${raw}`,
      tagText: '已掩码',
      tagType: 'warning',
      isOriginal: false,
    }
  }
  return {
    mode: 'full',
    text: raw,
    tagText: '全文',
    tagType: 'success',
    isOriginal: true,
  }
}

export function rowVersionOf(row: Record<string, unknown> | null | undefined): number {
  const v = Number(row?.row_version)
  return Number.isInteger(v) && v > 0 ? v : 0
}

export function positiveMoneyOrZero(raw: string): boolean {
  return isPositiveMoney(raw)
}
