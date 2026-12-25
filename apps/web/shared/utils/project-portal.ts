/**
 * 客户中心 UI-04-09/10/11（我的项目 / 项目验收确认 / 变更确认）前端纯函数：
 * 字段白名单投影、逐项确认/退回校验、变更决定校验、内存 CSRF/If-Match/幂等键写头构造与错误口径。
 * 依据：TECH.md §16.5（A 口径）、正式页面交互设计 UI-04-09～11、API-04-012/013/014/016/017/018。
 */
import { displayPortalAmount, isMaskedText, isUuid, shouldClearPortalState, type PortalCtx } from './contract-portal'

export { isUuid, isMaskedText, displayPortalAmount, shouldClearPortalState }
export type { PortalCtx }

export interface PortalProjectItem {
  id: string
  name: string
  status: string
}

export interface PortalMilestone {
  name: string
  due_on: string
  status: string
}

export interface PortalDeliveryItem {
  id: string
  name: string
  revision: number
}

export interface PortalProjectView {
  milestones: PortalMilestone[]
  deliveries: PortalDeliveryItem[]
  acceptance_ids: string[]
}

export interface PortalAcceptanceItem {
  delivery_id: string
  title: string
}

export interface PortalAcceptanceView {
  id: string
  round_no: number
  due_on: string
  items: PortalAcceptanceItem[]
  conclusion: string
  row_version: number | null
}

export interface PortalChangeView {
  id: string
  delta: string
  status: string
  summary: string
  row_version: number | null
}

export interface PortalErrorCopy {
  title: string
  detail: string
  removeContent?: boolean
}

/** 只读/受限写页面绝不出现的财务结论类文案（不宣称收款/开票/到账）。 */
export const FORBIDDEN_CLAIM_TERMS = ['已收款', '已到账', '已核销', '已开票', '已逾期', '已结清', '已付款']

export const PORTAL_PROJECT_NO_CACHE_NOTE =
  '登录区与客户中心响应 Cache-Control: no-store；切换企业/站点后清空项目列表、里程碑、交付版本与验收状态。'
export const PORTAL_PROJECT_PRIVACY_NOTE =
  '仅展示已开放的项目进度（里程碑公开状态、开放验收的交付版本与待确认验收单）；内部工时、风险、成本、未发布动态与内部评论不返回。'
export const PORTAL_PROJECT_NO_ACCESS_NOTE =
  '若当前账号未获披露项目进度，或企业成员/站点准入未通过，本页如实说明无权查看，不展示任何项目内容。'
export const PORTAL_ACCEPTANCE_NO_AUTO_PASS_NOTE =
  '逾期不会自动通过：due_on 到期后本轮仍保持待确认（pending），须逐项确认通过或填写原因退回；系统不按时间自动置通过。'
export const PORTAL_ACCEPTANCE_DUAL_NOTE =
  '存在线下验收凭据（signed_file_id）时须有独立复核人（verified_by 非空、不是项目经理、在职且具项目验收权限、凭据 ready）；缺失复核或复核人不符合资格一律拒绝，并展示服务端真实错误码。'
export const PORTAL_ACCEPTANCE_CONFIRM_NOTE =
  '逐项全部通过后提交，仅代表本轮验收意见：项目通过仍需服务端整体核准与审批依据，且不代表付款或合同变更。'
export const PORTAL_CHANGE_NOTE =
  '确认变更仅代表客户同意项目范围/排期调整，金额仍以生效合同变更为准；本页不直接修改合同金额、应收或账款。'
export const PORTAL_CSRF_NOTE =
  '防伪令牌仅保存在当前页面内存中（不写入 localStorage/sessionStorage）；每次写操作携带 If-Match、Idempotency-Key 与 X-CSRF-Token。'

function asObject(v: unknown): Record<string, unknown> | null {
  return v !== null && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : null
}

function asText(v: unknown, maxLen: number): string {
  if (typeof v !== 'string') return ''
  return Array.from(v.trim()).slice(0, maxLen).join('')
}

function toPositiveInt(v: unknown): number | null {
  const n = typeof v === 'number' ? v : Number(v)
  return Number.isInteger(n) && n > 0 ? n : null
}

/** API-04-012 项目列表投影：仅 id/name/status，丢弃多余字段。 */
export function normalizePortalProjects(payload: unknown): PortalProjectItem[] {
  const data = asObject(payload)
  const raw = data && Array.isArray(data.items) ? data.items : []
  const out: PortalProjectItem[] = []
  for (const item of raw) {
    const r = asObject(item)
    if (!r || !isUuid(r.id)) continue
    const name = asText(r.name, 200)
    const status = asText(r.status, 24)
    if (!name) continue
    out.push({ id: r.id, name, status: status || '—' })
  }
  return out
}

/** API-04-013 项目进展投影：仅公开里程碑、已开放交付版本与待确认验收轮次 id。 */
export function normalizePortalProjectView(payload: unknown): PortalProjectView | null {
  const data = asObject(payload)
  if (!data) return null
  const milestones: PortalMilestone[] = []
  if (Array.isArray(data.milestones)) {
    for (const m of data.milestones) {
      const r = asObject(m)
      if (!r) continue
      const name = asText(r.name, 160)
      if (!name) continue
      milestones.push({ name, due_on: asText(r.due_on, 32) || '—', status: asText(r.status, 24) || 'pending' })
    }
  }
  const deliveries: PortalDeliveryItem[] = []
  if (Array.isArray(data.deliveries)) {
    for (const d of data.deliveries) {
      const r = asObject(d)
      if (!r || !isUuid(r.id)) continue
      const name = asText(r.name, 180)
      if (!name) continue
      const rev = toPositiveInt(r.revision) ?? 1
      deliveries.push({ id: r.id, name, revision: rev })
    }
  }
  const acceptanceIds: string[] = []
  if (Array.isArray(data.acceptance_ids)) {
    for (const a of data.acceptance_ids) {
      if (isUuid(a) && !acceptanceIds.includes(a)) acceptanceIds.push(a)
    }
  }
  return { milestones, deliveries, acceptance_ids: acceptanceIds }
}

/** API-04-017 待验收轮次投影：round_no/due_on/items/conclusion/row_version（用于 If-Match）。 */
export function normalizePortalAcceptanceView(payload: unknown): PortalAcceptanceView | null {
  const data = asObject(payload)
  if (!data || !isUuid(data.id)) return null
  const items: PortalAcceptanceItem[] = []
  if (Array.isArray(data.items)) {
    for (const it of data.items) {
      const r = asObject(it)
      if (!r || !isUuid(r.delivery_id)) continue
      items.push({ delivery_id: r.delivery_id, title: asText(r.title, 180) || r.delivery_id.slice(0, 8) })
    }
  }
  return {
    id: data.id,
    round_no: toPositiveInt(data.round_no) ?? 1,
    due_on: asText(data.due_on, 32) || '—',
    items,
    conclusion: asText(data.conclusion, 24) || 'pending',
    row_version: toPositiveInt(data.row_version),
  }
}

/** API-04-018 对客变更视图投影：delta/status/summary/row_version，不保留内部估算与审批意见。 */
export function normalizePortalChangeView(payload: unknown): PortalChangeView | null {
  const data = asObject(payload)
  if (!data || !isUuid(data.id)) return null
  const deltaRaw = typeof data.delta === 'string' ? data.delta.trim() : ''
  const delta = deltaRaw ? (displayPortalAmount(deltaRaw) || deltaRaw) : '—'
  return {
    id: data.id,
    delta,
    status: asText(data.status, 24) || '—',
    summary: asText(data.summary, 2000),
    row_version: toPositiveInt(data.row_version),
  }
}

/** 验收结论中文标签。 */
export function portalAcceptanceLabel(v: unknown): string {
  const map: Record<string, string> = { pending: '待确认', passed: '通过', returned: '退回', revoked: '撤销' }
  return map[String(v ?? '')] || String(v ?? '—')
}

/** 公开进度状态标签（仅公开可见状态，不代表内部项目状态全集）。 */
export function portalProjectStatusLabel(v: unknown): string {
  const map: Record<string, string> = {
    planned: '已计划',
    running: '实施中',
    review: '验收中',
    accepted: '已通过',
    archived: '已归档',
    paused: '暂停',
  }
  return map[String(v ?? '')] || String(v ?? '—')
}

/** 里程碑公开状态标签。 */
export function portalMilestoneLabel(v: unknown): string {
  const map: Record<string, string> = { pending: '等待达成', reached: '已达成', revoked: '已撤销' }
  return map[String(v ?? '')] || String(v ?? '—')
}

export function isAcceptanceOverdue(dueOn: unknown, today: string): boolean {
  const d = String(dueOn ?? '').slice(0, 10)
  return Boolean(d && today && d < today)
}

/** 逐项判断状态文案。 */
export function itemDecisionLabel(passed: boolean | null | undefined): string {
  if (passed === true) return '通过'
  if (passed === false) return '退回'
  return '未选择'
}

export interface PortalErrorLike {
  status?: number
  code?: string
  message?: string
}

function appendRealErrorBadge(copy: PortalErrorCopy, st: number, code: string): PortalErrorCopy {
  const badge = code ? `${st > 0 ? `${st} ` : ''}${code}` : st > 0 ? `HTTP ${st}` : '网络异常'
  const detail = copy.detail.includes(badge) ? copy.detail : `${copy.detail}（${badge}）`
  return { ...copy, detail }
}

export function portalProjectErrorCopy(status: number | undefined, code: string, message?: string): PortalErrorCopy {
  const st = Number(status || 0)
  const c = String(code || '').trim()
  const msg = String(message || '').trim()
  let copy: PortalErrorCopy
  if (c === 'PORTAL_LOGIN_REQUIRED' || st === 401) {
    copy = { title: '请先登录客户账号', detail: msg || '当前会话不是有效的客户成员会话，请到客户登录入口登录后重试。', removeContent: true }
  } else if (c === '04_012_PROJECT_ACCESS') {
    copy = {
      title: '项目访问未开放（无权查看）',
      detail: msg || '当前账号没有已披露的项目进度，或企业成员/站点准入未通过；如实说明无权查看，不展示任何项目内容。',
      removeContent: true,
    }
  } else if (c === '04_013_PROJECT') {
    copy = {
      title: '项目不可查',
      detail: msg || '项目不存在、已终止或未向当前账号披露；不泄露项目存在性。',
      removeContent: true,
    }
  } else if (c === '04_017_ROUND' || c === '04_014_ROUND') {
    copy = {
      title: '验收轮次不可见或当前账号无权确认',
      detail:
        msg ||
        '轮次已变化、非指定验收人、未披露验收范围、站点准入未通过或线下复核人不符合在职/项目验收权限要求。',
      removeContent: true,
    }
  } else if (c === '04_014_INCOMPLETE') {
    copy = {
      title: '逐项意见不完整',
      detail: msg || '请对每个交付项选择通过或退回；任一不通过须填写退回原因。',
    }
  } else if (c === '04_018_DISCLOSURE') {
    copy = {
      title: '变更未向客户开放',
      detail: msg || '变更尚未送达客户或当前账号未获披露，不展示内容。',
      removeContent: true,
    }
  } else if (c === '04_016_SCOPE') {
    copy = { title: '不在确认范围', detail: msg || '仅待客户确认的变更可确认或退回；退回必须填写原因。' }
  } else if (c === 'VERSION_REQUIRED' || st === 428) {
    copy = { title: '缺少版本号（428 VERSION_REQUIRED）', detail: msg || '未取得当前对象版本号，本次未提交；请点击「刷新重取最新版本」后再提交。' }
  } else if (c === 'STALE_VERSION' || st === 412) {
    copy = { title: '版本已变化（412 STALE_VERSION）', detail: msg || '对象已被更新，请对照最新版本后重新提交；系统不会自动覆盖。' }
  } else if (c === 'CSRF_FAILED' || c === 'CSRF_REQUIRED_LOCAL') {
    copy = { title: '防伪校验未通过', detail: msg || '页面内存防伪令牌缺失或失效，请刷新页面或重新登录后再提交。' }
  } else if (c.endsWith('_CURSOR')) {
    copy = {
      title: '列表已刷新',
      detail: '分页游标失效（切换企业/站点后旧游标不可用或游标格式错误），已重置分页条件，请重新加载。',
    }
  } else if (c.endsWith('_FILTER') || st === 422) {
    copy = { title: '请求参数无效', detail: msg || '筛选或分页参数不合法（limit 1~100）。' }
  } else if (c === 'KEY_CONFLICT') {
    copy = { title: '幂等键冲突（KEY_CONFLICT）', detail: '同一幂等键对应了不同请求内容，请刷新页面后重新发起。' }
  } else if (st === 403) {
    copy = { title: '无权访问', detail: msg || '当前账号无权执行该操作（服务端逐对象鉴权拒绝，不泄露越权数据）。', removeContent: true }
  } else if (st === 404) {
    copy = { title: '对象不存在或无权查看', detail: msg || '未找到该对象或当前账号无权查看（不区分存在但无权）。', removeContent: true }
  } else if (st === 503 || st >= 500) {
    copy = { title: '服务暂不可用', detail: msg || '上游服务暂不可用，请稍后重试；失败时保留当前页面非敏感输入。' }
  } else if (st === 429) {
    copy = { title: '请求过于频繁', detail: msg || '请按服务端间隔重试。' }
  } else {
    copy = { title: '加载失败', detail: msg || '请求未成功' }
  }
  return appendRealErrorBadge(copy, st, c)
}

export function portalProjectErrText(err: PortalErrorLike | null | undefined): string {
  if (!err) return '请求失败，请稍后重试。'
  const copy = portalProjectErrorCopy(err.status, err.code || '', err.message)
  return `${copy.title}：${copy.detail}`
}

export interface AcceptanceDecisionInput {
  roundNo: number | null | undefined
  items: Array<{ delivery_id: string; passed: boolean | null | undefined; comment?: string }>
  comment?: string
}

export interface BuiltBody {
  ok: boolean
  body: Record<string, unknown>
  error?: string
}

/** API-04-014 客户验收意见请求体：逐项覆盖全部交付版本、退回必填原因，缺项/重复/越界拒绝。 */
export function buildAcceptanceDecisionBody(input: AcceptanceDecisionInput): BuiltBody {
  const roundNo = Number(input.roundNo)
  if (!Number.isInteger(roundNo) || roundNo < 1) return { ok: false, body: {}, error: '缺少轮次号 round_no，请刷新重取最新轮次（428 重取）' }
  if (!Array.isArray(input.items) || !input.items.length) return { ok: false, body: {}, error: '本轮无交付项可确认（422 04_014_ROUND）' }
  const seen = new Set<string>()
  const items: Array<Record<string, unknown>> = []
  let hasFailed = false
  for (let i = 0; i < input.items.length; i++) {
    const it = input.items[i]!
    const deliveryId = String(it.delivery_id || '').trim()
    if (!isUuid(deliveryId)) return { ok: false, body: {}, error: `第 ${i + 1} 项交付版本无效` }
    if (seen.has(deliveryId)) return { ok: false, body: {}, error: '逐项意见存在重复交付版本（422 04_014_INCOMPLETE）' }
    seen.add(deliveryId)
    if (it.passed !== true && it.passed !== false) {
      return { ok: false, body: {}, error: '存在未确认的交付项，请逐项选择通过或退回并定位未确认项' }
    }
    if (it.passed === false) hasFailed = true
    const row: Record<string, unknown> = { delivery_id: deliveryId, passed: it.passed }
    const c = String(it.comment ?? '').trim()
    if (Array.from(c).length > 500) return { ok: false, body: {}, error: `第 ${i + 1} 项说明不超过 500 字` }
    if (c) row.comment = c
    items.push(row)
  }
  const overall = String(input.comment ?? '').trim()
  if (Array.from(overall).length > 2000) return { ok: false, body: {}, error: '退回原因不超过 2000 字' }
  if (hasFailed && !overall) return { ok: false, body: {}, error: '存在退回项，必须填写退回原因（≤2000 字）' }
  const body: Record<string, unknown> = { round_no: roundNo, items }
  if (overall) body.comment = overall
  return { ok: true, body }
}

/** API-04-016 客户变更决定请求体：确认/退回归一化，退回必填原因，依据可选 UUID。 */
export function buildChangeDecisionBody(input: { decision: string; reason?: string; evidenceId?: string }): BuiltBody {
  const raw = String(input.decision || '').trim().toLowerCase()
  const confirm = ['confirm', 'approve', 'agree', 'accept', 'yes', '确认', '同意'].includes(raw)
  const ret = ['return', 'reject', 'refuse', '退回', '不同意', '拒绝'].includes(raw)
  if (!confirm && !ret) return { ok: false, body: {}, error: 'decision 须为确认（confirm）或退回（return）' }
  const reason = String(input.reason ?? '').trim()
  if (Array.from(reason).length > 500) return { ok: false, body: {}, error: '意见/退回原因不超过 500 字' }
  if (ret) {
    if (!reason) return { ok: false, body: {}, error: '退回必须填写原因（1~500 字，422 04_016_SCOPE）' }
    return { ok: true, body: { decision: 'return', reason } }
  }
  const body: Record<string, unknown> = { decision: 'confirm' }
  if (reason) body.reason = reason
  const evidence = String(input.evidenceId ?? '').trim()
  if (evidence) {
    if (!isUuid(evidence)) return { ok: false, body: {}, error: '确认依据 evidence_id 须为 UUID' }
    body.evidence_id = evidence
  }
  return { ok: true, body }
}

/** 写操作必需头：内存 CSRF + If-Match + Idempotency-Key；缺版本 428 刷新重取，绝不默认版本盲覆盖。 */
export function buildPortalWriteHeaders(input: {
  csrfToken: string
  rowVersion: number | null | undefined
  idempotencyKey: string
}): { ok: boolean; headers: Record<string, string>; error?: string } {
  const csrf = String(input.csrfToken || '').trim()
  if (!csrf) {
    return { ok: false, headers: {}, error: '缺少内存防伪令牌（CSRF），请刷新页面或重新登录后再提交' }
  }
  const ver = Number(input.rowVersion)
  if (!Number.isInteger(ver) || ver < 1) {
    return { ok: false, headers: {}, error: '缺少对象版本号（428 VERSION_REQUIRED），请点击「刷新重取最新版本」后再提交' }
  }
  const key = String(input.idempotencyKey || '').trim()
  if (!key) return { ok: false, headers: {}, error: '缺少幂等键（Idempotency-Key），请刷新页面后重试' }
  return {
    ok: true,
    headers: {
      'X-CSRF-Token': csrf,
      'If-Match': `"${ver}"`,
      'Idempotency-Key': key,
    },
  }
}

export function newPortalIdempotencyKey(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') return `portal-pm-${crypto.randomUUID()}`
  return `portal-pm-${Date.now()}-${Math.random().toString(16).slice(2)}`
}

export function findForbiddenClaimTerms(text: string): string[] {
  return FORBIDDEN_CLAIM_TERMS.filter((t) => text.includes(t))
}
