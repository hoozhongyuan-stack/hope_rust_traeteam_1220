/**
 * B4-S3 客户中心对账与账单（UI-06-10 / TECH §20.4 及 D-025）纯函数与契约字段白名单。
 * 公开 DTO 严格对齐 b4/backend-s3（9a7630d）crates/finance/src/statement.rs 实现：
 *  - API-06-015 列表每项 8 字段：id / revision / statement_no / chain_key / entity_id / currency / closing / status（draft 不返回）
 *  - API-06-016 详情 12 字段：revision / statement_no / chain_key / opening / accrued / adjusted / allocated / closing / advance / overdue / lines / row_version
 *  - lines 每行：seq / line_id / kind / source_no / amount
 *  - 06_018_OLD_REVISION 固定 HTTP 409，顶层 details 含本链最新 chain_key / statement_no / latest_revision / latest_statement_id
 * 金额全部使用 BigInt 分精确运算，禁止浮点参与任何金额计算。
 */
import { isPortalUuid } from './invoice-portal'

export const PORTAL_BILL_LIST_FIELDS = [
  'id',
  'revision',
  'statement_no',
  'chain_key',
  'entity_id',
  'currency',
  'closing',
  'status',
] as const
export const PORTAL_BILL_DETAIL_FIELDS = [
  'revision',
  'statement_no',
  'chain_key',
  'opening',
  'accrued',
  'adjusted',
  'allocated',
  'closing',
  'advance',
  'overdue',
  'lines',
  'row_version',
] as const
export const PORTAL_BILL_LINE_FIELDS = ['seq', 'line_id', 'kind', 'source_no', 'amount'] as const

export interface PortalBillSummary {
  id: string
  revision: number
  statement_no: string
  chain_key: string
  entity_id: string
  currency: string
  closing: string
  status: string
}

export interface PortalBillLine {
  seq: number
  line_id: string
  kind: string
  source_no: string
  amount: string
}

export interface PortalBillDetail {
  revision: number
  statement_no: string
  chain_key: string
  opening: string
  accrued: string
  adjusted: string
  allocated: string
  closing: string
  advance: string
  overdue: string
  lines: PortalBillLine[]
  row_version: number
}

const SIGNED_MONEY_RE = /^([+-]?)(\d+)(?:\.(\d{1,2}))?$/
const NONNEG_MONEY_RE = /^\d+(?:\.\d{1,2})?$/

function isMoneyText(v: unknown): v is string {
  return typeof v === 'string' && SIGNED_MONEY_RE.test(v.trim())
}

function moneyToCents(text: string): bigint | null {
  const m = SIGNED_MONEY_RE.exec(text.trim())
  if (!m) return null
  const frac = (m[3] || '').padEnd(2, '0')
  let cents = BigInt(m[2]) * 100n + BigInt(frac)
  if (m[1] === '-') cents = -cents
  return cents
}

export function centsToMoneyString(cents: bigint): string {
  const neg = cents < 0n
  const abs = neg ? -cents : cents
  const whole = abs / 100n
  const frac = String(abs % 100n).padStart(2, '0')
  return `${neg ? '-' : ''}${whole}.${frac}`
}

/** 千分位人民币文本（如 -1000.5 → -¥1,000.50，900 → ¥900.00），BigInt 分精确格式化。 */
export function formatBillMoney(input: string | number | undefined | null): string {
  if (input === undefined || input === null || input === '') return '—'
  const cents = moneyToCents(String(input))
  if (cents === null) return '—'
  const neg = cents < 0n
  const abs = neg ? -cents : cents
  const intPart = (abs / 100n).toString().replace(/\B(?=(\d{3})+(?!\d))/g, ',')
  const frac = String(abs % 100n).padStart(2, '0')
  return `${neg ? '-' : ''}¥${intPart}.${frac}`
}

function isNonEmptyId(v: unknown): v is string {
  return typeof v === 'string' && v.trim().length > 0 && v.trim().length <= 64 && !/\s/.test(v)
}

export function pickPortalBillLine(raw: unknown): PortalBillLine | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null
  const r = raw as Record<string, unknown>
  if (typeof r.seq !== 'number' || !Number.isInteger(r.seq) || r.seq < 0) return null
  if (!isNonEmptyId(r.line_id)) return null
  if (typeof r.kind !== 'string' || !r.kind.trim()) return null
  if (typeof r.source_no !== 'string') return null
  if (!isMoneyText(r.amount)) return null
  return {
    seq: r.seq,
    line_id: r.line_id,
    kind: r.kind,
    source_no: r.source_no,
    amount: r.amount.trim(),
  }
}

function isStatementNo(v: unknown): v is string {
  return typeof v === 'string' && v.trim().length > 0 && v.trim().length <= 64
}

/** 015 列表项严格 8 字段拣选（服务端 BFF 与客户端双端执行，剥离一切非契约字段）。 */
export function pickPortalBillSummary(raw: unknown): PortalBillSummary | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null
  const r = raw as Record<string, unknown>
  if (!isNonEmptyId(r.id)) return null
  if (typeof r.revision !== 'number' || !Number.isInteger(r.revision) || r.revision < 1) return null
  if (!isStatementNo(r.statement_no) || !isNonEmptyId(r.chain_key)) return null
  if (!isNonEmptyId(r.entity_id)) return null
  if (typeof r.currency !== 'string' || !/^[A-Z]{3}$/.test(r.currency)) return null
  if (!isMoneyText(r.closing)) return null
  if (typeof r.status !== 'string' || !r.status) return null
  return {
    id: r.id,
    revision: r.revision,
    statement_no: r.statement_no.trim(),
    chain_key: r.chain_key.trim(),
    entity_id: r.entity_id,
    currency: r.currency,
    closing: r.closing.trim(),
    status: r.status,
  }
}

export function normalizePortalBillItems(rawList: unknown): PortalBillSummary[] {
  if (!Array.isArray(rawList)) return []
  const out: PortalBillSummary[] = []
  for (const raw of rawList) {
    const picked = pickPortalBillSummary(raw)
    if (picked) out.push(picked)
  }
  return out
}

/** 016 详情严格 12 字段拣选（绝不返回 customer_id / reviewer_id / 内部备注等非契约字段）。 */
export function pickPortalBillDetail(raw: unknown): PortalBillDetail | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null
  const r = raw as Record<string, unknown>
  if (typeof r.revision !== 'number' || !Number.isInteger(r.revision) || r.revision < 1) return null
  if (typeof r.row_version !== 'number' || !Number.isInteger(r.row_version) || r.row_version < 1) return null
  if (!isStatementNo(r.statement_no) || !isNonEmptyId(r.chain_key)) return null
  const moneyKeys = ['opening', 'accrued', 'adjusted', 'allocated', 'closing', 'advance', 'overdue'] as const
  for (const k of moneyKeys) {
    if (!isMoneyText(r[k])) return null
  }
  if (!Array.isArray(r.lines)) return null
  const lines: PortalBillLine[] = []
  for (const l of r.lines) {
    const pl = pickPortalBillLine(l)
    if (pl) lines.push(pl)
  }
  return {
    revision: r.revision,
    statement_no: r.statement_no.trim(),
    chain_key: r.chain_key.trim(),
    opening: String(r.opening).trim(),
    accrued: String(r.accrued).trim(),
    adjusted: String(r.adjusted).trim(),
    allocated: String(r.allocated).trim(),
    closing: String(r.closing).trim(),
    advance: String(r.advance).trim(),
    overdue: String(r.overdue).trim(),
    lines,
    row_version: r.row_version,
  }
}

export interface BillEquationView {
  formulaText: string
  balanced: boolean
  expectedClosing: string
  diffText: string
}

/** 勾稽口径：closing = opening + accrued + adjusted − allocated；advance、overdue 绝不参与加减。 */
export function billEquation(detail: PortalBillDetail | null | undefined): BillEquationView | null {
  if (!detail) return null
  const parts = [detail.opening, detail.accrued, detail.adjusted, detail.allocated, detail.closing].map(moneyToCents)
  if (parts.some((p) => p === null)) return null
  const [opening, accrued, adjusted, allocated, closing] = parts as bigint[]
  const expected = opening + accrued + adjusted - allocated
  const diff = closing - expected
  const fmt = (c: bigint) => formatBillMoney(centsToMoneyString(c))
  return {
    formulaText: `期初未收 ${fmt(opening)} + 本期新增 ${fmt(accrued)} + 调整额 ${fmt(adjusted)} − 净核销 ${fmt(allocated)} = 期末未收 ${fmt(closing)}`,
    balanced: diff === 0n,
    expectedClosing: centsToMoneyString(expected),
    diffText: centsToMoneyString(diff),
  }
}

export interface BillBadgeMeta {
  label: string
  shortLabel: string
  className: string
}

export function billStatusMeta(status: unknown): BillBadgeMeta {
  switch (status) {
    case 'published':
      return { label: '已发布 · 待确认', shortLabel: '待确认', className: 'bill-badge-published' }
    case 'disputed':
      return { label: '异议处理中', shortLabel: '异议中', className: 'bill-badge-disputed' }
    case 'confirmed':
      return { label: '已确认', shortLabel: '已确认', className: 'bill-badge-confirmed' }
    case 'replaced':
      return { label: '已替代 · 历史版本', shortLabel: '已替代', className: 'bill-badge-replaced' }
    default:
      return { label: String(status || '未知状态'), shortLabel: String(status || '—'), className: 'bill-badge-neutral' }
  }
}

export function isDraftBillStatus(status: unknown): boolean {
  return status === 'draft'
}

export function canSubmitDisputeOnStatus(status: unknown): boolean {
  return status === 'published' || status === 'disputed'
}

export function canConfirmBillStatus(status: unknown): boolean {
  return status === 'published'
}

export function billLineKindLabel(kind: unknown): string {
  switch (kind) {
    case 'ar':
      return '应收明细'
    case 'fund':
      return '资金核销明细'
    case 'invoice':
      return '发票明细'
    default:
      return String(kind || '明细')
  }
}

/** 015 查询参数构造（仅 entity_id / starts_on / ends_on / cursor / limit，全部白名单）。 */
export function buildBillListQuery(input: {
  entityId?: string
  startsOn?: string
  endsOn?: string
  cursor?: string | null
  limit?: number
}): Record<string, string> {
  const q: Record<string, string> = {}
  const limit = input.limit ?? 20
  if (!Number.isInteger(limit) || limit < 1 || limit > 100) throw new Error('分页 limit 须为 1～100 的整数')
  q.limit = String(limit)
  const eid = (input.entityId || '').trim()
  if (eid) {
    if (!isPortalUuid(eid)) throw new Error('签约主体 entity_id 筛选须为合法 UUID')
    q.entity_id = eid
  }
  const s = (input.startsOn || '').trim()
  const e = (input.endsOn || '').trim()
  if (s) {
    if (!isIsoDateString(s)) throw new Error('开始日期 starts_on 格式须为 YYYY-MM-DD')
    q.starts_on = s
  }
  if (e) {
    if (!isIsoDateString(e)) throw new Error('结束日期 ends_on 格式须为 YYYY-MM-DD')
    q.ends_on = e
  }
  if (s && e && s > e) throw new Error('开始日期不能晚于结束日期')
  if (input.cursor && input.cursor.trim()) q.cursor = input.cursor.trim()
  return q
}

export function isIsoDateString(v: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(v)) return false
  const [y, m, d] = v.split('-').map(Number)
  const dt = new Date(Date.UTC(y, m - 1, d))
  return dt.getUTCFullYear() === y && dt.getUTCMonth() === m - 1 && dt.getUTCDate() === d
}

/** URL 深链只读取白名单参数（entity_id / starts_on / ends_on / id），忽略其余任何 query 键。 */
export function readBillRouteQuery(query: Record<string, unknown> | undefined | null): {
  entityId: string
  startsOn: string
  endsOn: string
  selectedId: string
} {
  const pick = (k: string) => {
    const v = query?.[k]
    return typeof v === 'string' ? v.trim() : ''
  }
  const eid = pick('entity_id')
  const s = pick('starts_on')
  const e = pick('ends_on')
  const id = pick('id')
  return {
    entityId: eid && isPortalUuid(eid) ? eid : '',
    startsOn: s && isIsoDateString(s) ? s : '',
    endsOn: e && isIsoDateString(e) ? e : '',
    selectedId: id && isPortalUuid(id) ? id : '',
  }
}

export function buildBillRouteQuery(input: { entityId?: string; startsOn?: string; endsOn?: string; selectedId?: string }): Record<string, string> {
  const out: Record<string, string> = {}
  if (input.entityId?.trim()) out.entity_id = input.entityId.trim()
  if (input.startsOn?.trim()) out.starts_on = input.startsOn.trim()
  if (input.endsOn?.trim()) out.ends_on = input.endsOn.trim()
  if (input.selectedId?.trim()) out.id = input.selectedId.trim()
  return out
}

const PUBLIC_ACTIVE_STATUSES = new Set(['published', 'disputed', 'confirmed'])

function isPublicActiveStatus(status: string): boolean {
  return PUBLIC_ACTIVE_STATUSES.has(status)
}

/** 在已加载的 015 项里按 chain_key 精确找同链最高有效公开版本（绝不按 entity_id 跨合同链猜测）。 */
export function findNewestActiveBillForChain(
  items: PortalBillSummary[],
  chainKey: string,
): PortalBillSummary | null {
  const ck = (chainKey || '').trim()
  if (!ck) return null
  const candidates = items
    .filter((b) => b.chain_key === ck && isPublicActiveStatus(b.status))
    .sort((a, b) => b.revision - a.revision)
  return candidates[0] || null
}

/** 找已加载列表里同 chain_key 的更高 revision 公开版本（chain_key 缺失或无同链更高版时返回 null，绝不跳转）。 */
export function findHigherPublishedBill(items: PortalBillSummary[], current: PortalBillSummary | null | undefined): PortalBillSummary | null {
  if (!current || !current.chain_key || !current.chain_key.trim()) return null
  const higher = items
    .filter(
      (b) =>
        b.chain_key === current.chain_key &&
        b.id !== current.id &&
        b.revision > current.revision &&
        isPublicActiveStatus(b.status),
    )
    .sort((a, b) => b.revision - a.revision)
  return higher[0] || null
}

/** 06_018_OLD_REVISION 409 响应 details 白名单字段（只保留链定位与版本定位标量，不接收任意内部对象）。 */
export interface OldRevisionDetails {
  chain_key: string
  statement_no: string
  latest_revision: number
  latest_statement_id: string
}

function pickPositiveInt(v: unknown): number | null {
  if (typeof v === 'number' && Number.isInteger(v) && v >= 1) return v
  if (typeof v === 'string' && /^[1-9]\d*$/.test(v.trim())) {
    const n = Number(v.trim())
    return Number.isSafeInteger(n) && n >= 1 ? n : null
  }
  return null
}

export function pickOldRevisionDetails(raw: unknown): OldRevisionDetails | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null
  const r = raw as Record<string, unknown>
  if (typeof r.chain_key !== 'string' || !isNonEmptyId(r.chain_key)) return null
  if (!isStatementNo(r.statement_no)) return null
  const rev = pickPositiveInt(r.latest_revision) ?? pickPositiveInt(r.revision)
  const sidRaw = r.latest_statement_id !== undefined ? r.latest_statement_id : r.statement_id
  if (rev === null || typeof sidRaw !== 'string' || !isPortalUuid(sidRaw)) return null
  return {
    chain_key: r.chain_key.trim(),
    statement_no: r.statement_no.trim(),
    latest_revision: rev,
    latest_statement_id: sidRaw.trim(),
  }
}

export type OldRevisionTargetResult = { status: 'exact'; target: PortalBillSummary } | { status: 'none'; reason: string }

/**
 * 旧版确认被拒后的跳转目标解析（纯函数、无副作用，绝不自动跳转）：
 *  1) 优先使用 409 details：要求 details.chain_key 非空且与当前账单 chain_key 一致；目标 ID 必须在当前已加载列表中，
 *     且该列表项自身的 chain_key 与 statement_no 均与 details 一致，revision 严格更高、状态为公开有效态；
 *  2) 无 details 时仅按当前账单 chain_key 在已加载列表精确匹配同链更高公开版本（绝不按 entity_id 猜）；
 *  3) 任一条件不满足（目标缺失、分页/筛选外、ID 指向当前版本自身、链标识不一致等）返回 none + 安全提示原因。
 */
export function resolveOldRevisionTarget(
  items: PortalBillSummary[],
  current: PortalBillSummary | null | undefined,
  details: OldRevisionDetails | null | undefined,
): OldRevisionTargetResult {
  if (!current || !current.id) {
    return { status: 'none', reason: '当前选中账单信息缺失，无法核对链归属，本页不执行跳转。' }
  }
  const currentChain = (current.chain_key || '').trim()
  if (details) {
    const dChain = (details.chain_key || '').trim()
    if (!dChain) {
      return { status: 'none', reason: '服务端 details 缺少有效 chain_key，为避免误切到其他合同链，本页不执行跳转。' }
    }
    if (currentChain && currentChain !== dChain) {
      return { status: 'none', reason: '服务端 details 的 chain_key 与当前账单 chain_key 不一致，已拦截跨链跳转。' }
    }
    if (details.latest_statement_id === current.id) {
      return {
        status: 'none',
        reason: '服务端确认当前链最新可见版本即为本版本（details 未给出更高目标），请核对提交的 revision 参数或刷新当前详情后重试，本页不跳转。',
      }
    }
    const candidate = items.find((b) => b.id === details.latest_statement_id)
    if (!candidate) {
      return {
        status: 'none',
        reason: '服务端 details 指定的本链最新版本不在当前已加载列表中（可能受主体筛选或分页限制）。为避免误跳其他版本，本页不自动跳转；请清除筛选或点击刷新列表后核对。',
      }
    }
    if (candidate.chain_key !== dChain || (currentChain && candidate.chain_key !== currentChain)) {
      return { status: 'none', reason: '列表目标项 chain_key 与 details 链标识不一致，已拦截错误跳转。' }
    }
    if (candidate.statement_no !== details.statement_no) {
      return { status: 'none', reason: '列表目标项 statement_no 与 details 单号不一致，已拦截跨单跳转。' }
    }
    if (candidate.revision <= current.revision || candidate.revision !== details.latest_revision) {
      return { status: 'none', reason: 'details 目标版本号未严格高于当前版本或与列表不一致，已拦截异常跳转。' }
    }
    if (!isPublicActiveStatus(candidate.status)) {
      return { status: 'none', reason: 'details 目标版本当前不是公开有效状态，已拦截跳转。' }
    }
    return { status: 'exact', target: candidate }
  }

  if (!currentChain) {
    return { status: 'none', reason: '当前账单缺少 chain_key 且未收到 details，无法按链精确定位，本页不跳转。' }
  }
  const higher = findHigherPublishedBill(items, current)
  if (!higher) {
    return { status: 'none', reason: '未在当前列表中找到同 chain_key 的更高公开版本，本页不做按主体猜测跳转。' }
  }
  return { status: 'exact', target: higher }
}

export interface DisputeBodyInput {
  lineId: string
  amount: string
  reason: string
}

export type DisputeBodyResult =
  | { ok: true; body: { line_id: string; amount: string; reason: string } }
  | { ok: false; errors: { lineId?: string; amount?: string; reason?: string } }

/**
 * API-06-017 请求体构造：仅 { line_id, amount, reason }。
 * line_id 必须来自 016 已披露明细 lines 集合，绝不接受明细列表之外的任意 ID；
 * 本入口不上传/不附带 proof_id（附件不在本批范围）。
 */
export function buildBillDisputeBody(input: DisputeBodyInput, disclosedLines: ReadonlyArray<PortalBillLine>): DisputeBodyResult {
  const errors: { lineId?: string; amount?: string; reason?: string } = {}
  const lineId = input.lineId.trim()
  const line = disclosedLines.find((l) => l.line_id === lineId)
  if (!lineId || !line) {
    errors.lineId = '请选择当前账单已披露的明细行（line_id 不在披露列表中则不可提交）'
  }
  const amount = input.amount.trim()
  const cents = moneyToCents(amount)
  if (!NONNEG_MONEY_RE.test(amount) || cents === null || cents <= 0n) {
    errors.amount = '异议金额须为大于 0 的金额数字（最多两位小数）'
  } else if (line) {
    const lineCents = moneyToCents(line.amount)
    if (lineCents !== null && lineCents > 0n && cents > lineCents) {
      errors.amount = `异议金额不能超过该行披露金额 ${line.amount}（超额将由服务端 06_017_DISPUTE_EXCESS 拦截）`
    }
  }
  const reason = input.reason.trim()
  if (!reason || reason.length > 1000) {
    errors.reason = '异议原因 reason 必填且长度为 1～1000 字'
  }
  if (errors.lineId || errors.amount || errors.reason) return { ok: false, errors }
  return { ok: true, body: { line_id: lineId, amount, reason } }
}

/** BFF 端白名单拣选：即使调用方夹带 proof_id、id、statement_id 等字段也一律剥离，绝不转发。 */
export function pickBillDisputeBodyFields(raw: unknown): { line_id: string; amount: string; reason: string } | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null
  const r = raw as Record<string, unknown>
  if (typeof r.line_id !== 'string' || typeof r.amount !== 'string' || typeof r.reason !== 'string') return null
  return { line_id: r.line_id.trim(), amount: r.amount.trim(), reason: r.reason }
}

/** API-06-018 请求体严格只有 { revision }；row_version 走 If-Match 头，绝不混入 body。 */
export function buildBillConfirmBody(input: { revision: number }): { ok: true; body: { revision: number } } | { ok: false; error: string } {
  if (!Number.isInteger(input.revision) || input.revision < 1) {
    return { ok: false, error: '缺少有效的账单版本号 revision，请刷新详情后再确认' }
  }
  return { ok: true, body: { revision: input.revision } }
}

export function pickBillConfirmBodyFields(raw: unknown): { revision: number } | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null
  const rev = (raw as Record<string, unknown>).revision
  if (typeof rev !== 'number' || !Number.isInteger(rev) || rev < 1) return null
  return { revision: rev }
}

export function parseIfMatchHeader(raw: string | undefined | null): string | null {
  const trimmed = String(raw || '').trim().replace(/^"|"$/g, '').trim()
  if (!/^[1-9]\d{0,14}$/.test(trimmed)) return null
  return trimmed
}

// ---------------- 错误视图映射 ----------------

export type BillErrorContext = 'query' | 'detail' | 'confirm' | 'dispute'

export interface BillErrorView {
  kind:
    | 'login'
    | 'forbidden'
    | 'scope'
    | 'hidden'
    | 'old_revision'
    | 'dispute_open'
    | 'dispute_excess'
    | 'state'
    | 'stale'
    | 'version_required'
    | 'key_conflict'
    | 'cursor'
    | 'filter'
    | 'validation'
    | 'network'
    | 'not_found'
    | 'business'
  status: number
  code: string
  title: string
  message: string
  requestId: string
  /** 清空详情（隐藏类与查询类 401/403 同时清空列表） */
  clearDetail: boolean
  clearList: boolean
  /** 06_015_STATEMENT_SCOPE 时清空 entity_id 筛选并重查 */
  clearEntityFilter: boolean
  /** 提示/触发重新读取最新列表与详情 */
  reloadLatest: boolean
  /** 重置确认勾选，绝不自动确认 */
  resetConfirmAck: boolean
  /** 网络/5xx 保持原幂等键重试；KEY_CONFLICT 与确定性 4xx 下一次新业务更换幂等键 */
  rotateIdempotencyKey: boolean
  /** 确认 403：隐藏确认按钮并显示仅查账/联系负责人提示 */
  confirmDeniedAction: boolean
  /** 017 超额等：保留异议表单并高亮当前行 */
  keepDisputeForm: boolean
  issues: Array<{ field?: string; message: string }>
  /** 仅 06_018_OLD_REVISION（HTTP 409）挂载经白名单校验的同链最新版本 details */
  oldRevisionDetails: OldRevisionDetails | null
}

export function billPortalErrorView(
  status: number,
  code: string,
  message?: string,
  opts: { requestId?: string; context?: BillErrorContext; issues?: unknown; details?: unknown } = {},
): BillErrorView {
  const ctx = opts.context || 'query'
  const c = String(code || '')
  const st = Number.isFinite(status) ? status : 0
  const requestId = String(opts.requestId || '')
  const issues = Array.isArray(opts.issues)
    ? opts.issues.map((i) => {
        if (!i || typeof i !== 'object') return { message: String(i || '') }
        const o = i as Record<string, unknown>
        return {
          ...(typeof o.field === 'string' ? { field: o.field } : {}),
          message: String(o.message || o.msg || ''),
        }
      })
    : []

  const base: BillErrorView = {
    kind: 'business',
    status: st,
    code: c || 'UNKNOWN',
    title: '操作未能完成',
    message: String(message || '请求未能完成，请稍后重试'),
    requestId,
    clearDetail: false,
    clearList: false,
    clearEntityFilter: false,
    reloadLatest: false,
    resetConfirmAck: false,
    rotateIdempotencyKey: true,
    confirmDeniedAction: false,
    keepDisputeForm: ctx === 'dispute',
    issues,
    oldRevisionDetails: null,
  }

  // 1. 按精确业务错误码优先匹配（后端 9a7630d 口径：06_018_OLD_REVISION 与 06_018_DISPUTE_OPEN 固定为 HTTP 409 guard；
  //    兼容保留按 code 识别——即便网关曾改写为 422 也不误判成普通状态/校验错误；反之 409 的普通业务码不会误落入这两类）
  if (c === '06_018_OLD_REVISION') {
    return {
      ...base,
      kind: 'old_revision',
      title: '该账单版本已失效或本链已有更高版本（HTTP 409 · 06_018_OLD_REVISION）',
      message:
        '服务端以 HTTP 409（06_018_OLD_REVISION）拒绝了本次旧版确认：请求的版本号与当前版本不一致、已存在更高有效版本或该版本已被替代，本次确认未生效，系统绝不会自动替您确认任何版本。本页已重新读取当前账单数据并停留在本账单；仅在下方精确匹配到同 chain_key 的最新版本时，才会提供手动切换按钮供您核对后自行确认。',
      clearDetail: false,
      reloadLatest: true,
      resetConfirmAck: true,
      keepDisputeForm: false,
      oldRevisionDetails: pickOldRevisionDetails(opts.details),
    }
  }

  if (c === '06_018_DISPUTE_OPEN') {
    return {
      ...base,
      kind: 'dispute_open',
      title: '存在未处理异议，暂不能确认（HTTP 409 · 06_018_DISPUTE_OPEN）',
      message:
        '服务端以 HTTP 409（06_018_DISPUTE_OPEN）拒绝了本次确认：当前账单明细上仍有未处理完毕的异议（open/processing），本次确认未生效。请先通过下方「提交对账异议」补充问题或联系对接财务处理异议，待异议全部解决并恢复发布后，再手动核对确认；系统不会自动重提确认。',
      clearDetail: false,
      reloadLatest: true,
      resetConfirmAck: true,
      keepDisputeForm: false,
    }
  }

  if (c === '06_016_STATEMENT_HIDDEN') {
    return {
      ...base,
      kind: 'hidden',
      title: '该账单当前不可查看（06_016_STATEMENT_HIDDEN）',
      message: hiddenUniformMessage(),
      clearDetail: true,
      reloadLatest: false,
      resetConfirmAck: true,
      keepDisputeForm: false,
    }
  }

  if (c === '06_015_STATEMENT_SCOPE') {
    return {
      ...base,
      kind: 'scope',
      title: '超出当前企业授权法人范围（06_015_STATEMENT_SCOPE）',
      message: '您筛选的签约主体（entity_id）不在当前登录企业获授权的法人范围内。已为您清空该主体筛选并重新加载授权范围内的账单（这不是“暂无账单”）。',
      clearDetail: true,
      clearList: true,
      clearEntityFilter: true,
      resetConfirmAck: true,
      keepDisputeForm: false,
    }
  }

  if (c === '06_017_DISPUTE_EXCESS') {
    return {
      ...base,
      kind: 'dispute_excess',
      title: '异议金额超出该行可异议范围（06_017_DISPUTE_EXCESS）',
      message: '本次异议金额与该行已有未结异议合计超过了可异议上限。您填写的明细行、金额与原因已保留，请核对调小金额后重新提交。',
      clearDetail: false,
      keepDisputeForm: true,
    }
  }

  if (c === '06_017_STATE' || c === '06_018_STATE' || c === '06_018_CONFIRMED') {
    return {
      ...base,
      kind: 'state',
      title: '账单当前状态不允许此操作',
      message:
        '在线确认仅适用于已发布（published）且未过替代的状态；提交异议适用于已发布（published）或异议中（disputed）的账单。草稿（draft）、已确认（confirmed）或已替代（replaced）版本不可执行对应操作。已为您保留页面上下文，请刷新最新状态。',
      clearDetail: false,
      reloadLatest: true,
      resetConfirmAck: true,
      keepDisputeForm: ctx === 'dispute',
    }
  }

  // 2. 认证、权限与对象存在性（跨客户/无权限绝不泄露对象是否存在）
  if (st === 401 || c === 'PORTAL_LOGIN_REQUIRED' || c === 'UNAUTHORIZED') {
    return {
      ...base,
      kind: 'login',
      title: '登录已失效，请重新登录客户中心',
      message: '您的客户中心登录会话已失效或尚未登录。请重新登录后查看本企业账单。',
      clearDetail: true,
      clearList: true,
      resetConfirmAck: true,
      keepDisputeForm: false,
    }
  }

  if (st === 403 || c === 'PORTAL_FORBIDDEN' || c === 'FORBIDDEN' || c === 'CSRF_REQUIRED' || c === 'CSRF_FAILED') {
    if (c === 'CSRF_REQUIRED' || c === 'CSRF_FAILED') {
      return {
        ...base,
        kind: 'validation',
        title: '安全校验令牌已失效（CSRF）',
        message: '防伪令牌缺失或过期，请点击重试（系统会自动重新获取令牌并沿用原幂等键重发）。',
        rotateIdempotencyKey: false,
        keepDisputeForm: ctx === 'dispute',
      }
    }
    const isConfirm = ctx === 'confirm'
    const isAction = isConfirm || ctx === 'dispute'
    return {
      ...base,
      kind: 'forbidden',
      title: isAction ? '当前账号无此操作权限（HTTP 403）' : '当前账号无权限查看客户账单（HTTP 403）',
      message: isConfirm
        ? '服务端四层准入或动作权限拒绝（403）：当前成员未获在线确认权限（portal_confirm）。您可能仅具查账权限，请联系本企业财务负责人或授权确认人完成在线确认。'
        : ctx === 'dispute'
          ? '服务端拒绝提交异议（403）：当前成员未获对账异议提交权限或超出四层准入范围。请联系本企业管理员或对接财务处理。'
          : '服务端四层准入或动作权限拒绝（403）。本页不会把权限不足伪装成“暂无账单”，也不会展示任何越权账单或金额。请联系本企业管理员确认门户查账权限。',
      clearDetail: !isAction,
      clearList: !isAction,
      resetConfirmAck: isConfirm,
      confirmDeniedAction: isConfirm,
      keepDisputeForm: ctx === 'dispute',
    }
  }

  if (c === '06_016_STATEMENT_NOT_FOUND' || (st === 404 && (ctx === 'detail' || ctx === 'confirm' || ctx === 'dispute'))) {
    return {
      ...base,
      kind: 'hidden',
      code: c || '06_016_STATEMENT_HIDDEN',
      title: '该账单当前不可查看',
      message: hiddenUniformMessage(),
      clearDetail: true,
      resetConfirmAck: true,
      keepDisputeForm: false,
    }
  }

  if (st === 412 || c === 'STALE_VERSION') {
    return {
      ...base,
      kind: 'stale',
      title: '数据已被他人更新（If-Match 412 版本冲突）',
      message:
        ctx === 'dispute'
          ? '提交异议时目标版本 row_version 已变化，或明细状态已改变。您的异议填写内容已保留，请点击“重新读取最新版本”核对最新金额后再次手动提交；系统绝不自动覆盖重发。'
          : '确认时账单 row_version 已变化。系统未执行本次确认，也不会自动确认新版本；请核对重新加载的最新数据后再次手动勾选确认。',
      reloadLatest: true,
      resetConfirmAck: ctx !== 'dispute',
      keepDisputeForm: ctx === 'dispute',
    }
  }

  if (st === 428 || c === 'VERSION_REQUIRED') {
    return {
      ...base,
      kind: 'version_required',
      title: '缺少原版本号 If-Match（428 VERSION_REQUIRED）',
      message: '服务端要求写操作携带目标行当前 row_version（If-Match）。请点击“重新读取最新版本”刷新详情后再提交。',
      reloadLatest: true,
      resetConfirmAck: ctx !== 'dispute',
      keepDisputeForm: ctx === 'dispute',
    }
  }

  if (st === 409 && c === 'KEY_CONFLICT') {
    return {
      ...base,
      kind: 'key_conflict',
      title: '幂等键冲突（409 KEY_CONFLICT）',
      message: '同一 Idempotency-Key 被用于不同的请求内容。为防重复记账，本次未重复写入；重新提交时将为您生成新的幂等键。请先核对上方最新状态。',
      reloadLatest: true,
      resetConfirmAck: true,
      rotateIdempotencyKey: true,
      keepDisputeForm: ctx === 'dispute',
    }
  }

  if (c.endsWith('_CURSOR') || (c === '06_015_CURSOR')) {
    return {
      ...base,
      kind: 'cursor',
      title: '分页游标已失效',
      message: '分页游标已过期或格式不合法，请点击刷新回到第一页重新加载。',
      clearDetail: ctx === 'query',
      clearList: false,
      reloadLatest: true,
      keepDisputeForm: false,
    }
  }

  if (c === '06_015_FILTER' || c.endsWith('_FILTER')) {
    return {
      ...base,
      kind: 'filter',
      title: '筛选条件不符合接口白名单（06_015_FILTER）',
      message: message || '请检查主体、起止日期格式或取值范围后重新筛选。',
      clearDetail: true,
      clearList: true,
      keepDisputeForm: false,
    }
  }

  if (c === 'INVALID_FIELD') {
    return {
      ...base,
      kind: 'validation',
      title: '填写内容校验未通过（INVALID_FIELD）',
      message: issues.length ? issues.map((i) => `${i.field ? i.field + '：' : ''}${i.message}`).join('；') : String(message || '请检查字段类型、长度或金额精度后修改。'),
      keepDisputeForm: ctx === 'dispute',
    }
  }

  if (c === 'IDEMPOTENCY_REQUIRED') {
    return {
      ...base,
      kind: 'validation',
      title: '缺少幂等键（IDEMPOTENCY_REQUIRED）',
      message: '请刷新页面后重新提交，系统会为本次业务动作生成唯一幂等键。',
      keepDisputeForm: ctx === 'dispute',
    }
  }

  // 网络或 5xx：结果未知，保留原幂等键重试，绝不换键重复建单
  if (st === 0 || st >= 500 || c === 'NETWORK_ERROR' || c === 'UPSTREAM_UNAVAILABLE') {
    return {
      ...base,
      kind: 'network',
      title: '网络或服务异常，请求结果尚未确认',
      message: '暂时无法确认服务端是否已处理本次请求。请点击“重试（沿用原幂等键）”确认结果，切勿更换幂等键反复提交导致重复单据。',
      rotateIdempotencyKey: false,
      keepDisputeForm: ctx === 'dispute',
    }
  }

  return {
    ...base,
    kind: st === 404 ? 'not_found' : 'business',
    title: st === 404 ? '请求的服务不存在（HTTP 404）' : `操作被拒绝${st ? `（HTTP ${st}）` : ''}`,
    message: String(message || `请求返回 ${st}（${c || 'UNKNOWN'}），请核对后重试。`),
    keepDisputeForm: ctx === 'dispute',
  }
}

export function hiddenUniformMessage(): string {
  return '该对账单不存在、尚未发布（草稿），或不在当前登录企业的授权范围内。为保护数据安全，跨客户、越权与未发布对象不做区分展示，也不返回任何金额信息。'
}

export function billErrorFromUnknown(err: unknown, context: BillErrorContext = 'query'): BillErrorView {
  if (err && typeof err === 'object') {
    const e = err as Record<string, unknown>
    const st = typeof e.status === 'number' ? e.status : 0
    const c = typeof e.code === 'string' ? e.code : typeof e.data === 'object' && e.data ? String((e.data as Record<string, unknown>).code || '') : ''
    const msg = typeof e.message === 'string' ? e.message : ''
    return billPortalErrorView(st, c || 'UNKNOWN', msg, { context })
  }
  return billPortalErrorView(0, 'NETWORK_ERROR', err instanceof Error ? err.message : String(err || ''), { context })
}
