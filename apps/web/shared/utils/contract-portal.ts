/**
 * UI-03-07 我的合同（客户中心只读）前端纯函数：
 * 字段白名单裁剪、金额文本格式化、错误口径与切换企业清空判定。
 * 依据：docs/PRODUCT.md §3.4.7 / §6.9.2（A2 TBD-40）/ §6.9.4（A4）。
 */

export interface PortalContractItem {
  id: string
  title: string
  contract_no: string
}

export interface PortalContractView {
  title: string
  revision: number
  amount?: string
  file_ids: string[]
}

export interface PortalDocumentItem {
  file_id: string
  binding_id: string
  revision: number
}

export interface PortalPage {
  has_more: boolean
  next_cursor: string | null
}

export interface PortalErrorCopy {
  title: string
  detail: string
  removeContent?: boolean
  removeFiles?: boolean
}

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

/** 只读页面绝不出现的结论类文案（A4：不宣称已收款/已到账/已开票等）。 */
export const FORBIDDEN_CLAIM_TERMS = ['已收款', '已到账', '已核销', '已开票', '已逾期', '已结清', '已付款']

export const PORTAL_TBD40_NOTE =
  '在线确认合同能力待接口补齐（TBD-40）：合同当前尚无客户确认/拒签端点与表字段，本页不提供确认或拒签按钮，仅提供只读查阅；如需签署请联系您的销售完成线下签署。'
export const PORTAL_DOWNLOAD_NOTE = '附件下载（API-15-010）属模块 15 文件基座 / B6，本批未开放；此处仅展示已披露的签署件清单与下载上下文，不提供可用下载入口。'
export const PORTAL_NO_CACHE_NOTE = '登录区与客户中心响应 Cache-Control: no-store，切换企业/站点后清空列表、关键词、游标与附件状态。'

export function isUuid(v: unknown): v is string {
  return typeof v === 'string' && UUID_RE.test(v)
}

/** 服务端字段策略返回的掩码文本（如 K**、9***0、1***1）：允许渲染但不可当作真实标识使用。 */
export function isMaskedText(v: unknown): v is string {
  if (typeof v !== 'string') return false
  const t = v.trim()
  return t.length > 0 && t.length <= 128 && /\s/.test(t) === false && (t.includes('*') || t.includes('•'))
}

function asObject(v: unknown): Record<string, unknown> | null {
  return v !== null && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : null
}

function asText(v: unknown, maxLen: number): string {
  if (typeof v !== 'string') return ''
  return Array.from(v.trim()).slice(0, maxLen).join('')
}

export function normalizePortalList(payload: unknown): PortalContractItem[] {
  const data = asObject(payload)
  const raw = data && Array.isArray(data.items) ? data.items : []
  const out: PortalContractItem[] = []
  for (const item of raw) {
    const r = asObject(item)
    if (!r) continue
    const id = r.id
    if (!isUuid(id)) continue
    const title = asText(r.title, 200)
    const contractNo = asText(r.contract_no, 64)
    if (!title && !contractNo) continue
    out.push({ id, title: title || contractNo, contract_no: contractNo || '—' })
  }
  return out
}

/** 详情白名单投影：仅 title / revision / amount（scope 允许时）/ file_ids（scope 允许时）。 */
export function normalizePortalView(payload: unknown): PortalContractView | null {
  const data = asObject(payload)
  if (!data) return null
  const title = asText(data.title, 200)
  if (!title) return null
  const revisionNum = typeof data.revision === 'number' ? data.revision : Number(data.revision)
  const revision = Number.isInteger(revisionNum) && revisionNum > 0 ? revisionNum : 1
  const out: PortalContractView = { title, revision, file_ids: [] }
  if (typeof data.amount === 'string') {
    const amt = data.amount.trim()
    // scope 允许金额时，仍可能被账号规则 field_modes 掩码（如 9***0 / ***）；按服务端策略原样渲染，不补齐明文
    if (/^\d+(\.\d{1,2})?$/.test(amt) || isMaskedText(amt)) out.amount = amt
  }
  if (Array.isArray(data.file_ids)) {
    out.file_ids = Array.from(new Set(data.file_ids.filter((f): f is string => isUuid(f))))
  }
  return out
}

/** 凭据列表投影：只有 file_id / binding_id / revision，不展示/透传内部字段。 */
export function normalizePortalDocuments(payload: unknown, page?: unknown): { items: PortalDocumentItem[]; page: PortalPage } {
  const data = asObject(payload)
  const raw = data && Array.isArray(data.items) ? data.items : []
  const items: PortalDocumentItem[] = []
  for (const item of raw) {
    const r = asObject(item)
    if (!r) continue
    const fileId = r.file_id
    const bindingId = r.binding_id
    // 字段策略可能把 file_id/binding_id 掩码（如 1***1）；掩码项仍展示但不提供可用下载/跳转能力
    if (!(isUuid(fileId) || isMaskedText(fileId)) || !(isUuid(bindingId) || isMaskedText(bindingId))) continue
    const revNum = typeof r.revision === 'number' ? r.revision : Number(r.revision)
    items.push({ file_id: fileId, binding_id: bindingId, revision: Number.isInteger(revNum) && revNum > 0 ? revNum : 1 })
  }
  const p = asObject(page) || asObject(data?.page) || {}
  const next = typeof p.next_cursor === 'string' && p.next_cursor.trim() ? p.next_cursor.trim() : null
  return { items, page: { has_more: p.has_more === true && Boolean(next), next_cursor: next } }
}

/** 门户金额展示：正常十进制按千分位两位小数；被字段策略掩码时原样展示掩码文本（不伪造 0.00）。 */
export function displayPortalAmount(raw: unknown): string | null {
  if (typeof raw !== 'string') return null
  const v = raw.trim()
  if (!v) return null
  if (isMaskedText(v)) return v
  return formatPortalAmount(v)
}

/** 十进制字符串金额格式化（千分位两位小数，不使用浮点运算）。 */
export function formatPortalAmount(raw: unknown): string | null {
  if (typeof raw !== 'string') return null
  const v = raw.trim()
  if (!/^-?\d+(\.\d{1,2})?$/.test(v)) return null
  const negative = v.startsWith('-')
  const body = negative ? v.slice(1) : v
  const [intPart = '0', fracPart = ''] = body.split('.')
  const normalizedInt = intPart.replace(/^0+(?=\d)/, '') || '0'
  const grouped = normalizedInt.replace(/\B(?=(\d{3})+(?!\d))/g, ',')
  const frac = fracPart.padEnd(2, '0')
  return `${negative ? '-' : ''}${grouped}.${frac}`
}

export function portalErrorCopy(status: number | undefined, code: string, message?: string): PortalErrorCopy {
  const st = Number(status || 0)
  const c = String(code || '')
  if (c === 'PORTAL_LOGIN_REQUIRED' || st === 401) {
    return { title: '请先登录客户账号', detail: '当前会话不是有效的客户成员会话，请到客户登录入口登录后重试。', removeContent: true }
  }
  if (c === '03_008_PORTAL_CONTRACT' || (st === 409 && c === '03_008_PORTAL_CONTRACT')) {
    return { title: '合同查询未开通', detail: '合同查询未开通，请联系企业管理员或销售（portal_policy / 成员站点授权校验未通过）。' }
  }
  if (c === '03_009_REVOKED' || (st === 403 && c === '03_009_REVOKED')) {
    return { title: '授权已失效', detail: '版本授权已失效或被撤销（403 03_009_REVOKED），详情与附件已移除；如需查看请联系授权人重新开放。', removeContent: true, removeFiles: true }
  }
  if (st === 404 || c.endsWith('_HIDDEN')) {
    return { title: '合同不存在或无权查看', detail: '未找到该合同或当前账号无权查看（跨企业/跨站/未披露统一移除内容，不泄露存在性）。', removeContent: true, removeFiles: true }
  }
  if (c === '03_010_DISCLOSURE' || (st === 409 && c === '03_010_DISCLOSURE')) {
    return { title: '附件未开放', detail: '附件未开放或未在授权范围内（409 03_010_DISCLOSURE）。', removeFiles: true }
  }
  if (c === '03_008_CURSOR' || c === '03_010_CURSOR' || (st === 400 && c.endsWith('_CURSOR'))) {
    return { title: '列表已刷新', detail: '分页游标失效（切换企业/站点后旧游标不可用 400），已清空旧条件，请重新加载。' }
  }
  if (c === '03_008_FILTER' || c === '03_010_FILTER' || st === 422) {
    return { title: '请求参数无效', detail: message || '搜索关键词或分页参数不合法（关键词不超过 100 字，limit 1~100）。' }
  }
  if (st === 503 || st >= 500) {
    return { title: '服务暂不可用', detail: message || '上游服务暂不可用，请稍后重试；失败时保留当前列表与关键词。' }
  }
  if (st === 429) {
    return { title: '请求过于频繁', detail: '请按服务端间隔重试。' }
  }
  return { title: '加载失败', detail: message || `请求未成功（${st || '网络异常'}${c ? ` ${c}` : ''}）` }
}

export interface PortalCtx {
  customerId: string | null
  siteId: string | null
}

/** 切换企业/站点后必须清空列表、关键词、游标、详情与附件状态。 */
export function shouldClearPortalState(prev: PortalCtx | null, next: PortalCtx | null): boolean {
  if (!prev || !next) return false
  return (prev.customerId || '') !== (next.customerId || '') || (prev.siteId || '') !== (next.siteId || '')
}

export function buildPortalQuery(keyword: string, cursor?: string | null, limit = 20): Record<string, string | number> {
  const q: Record<string, string | number> = { limit: Math.min(100, Math.max(1, Math.floor(limit))) }
  const kw = Array.from(keyword.trim()).slice(0, 100).join('')
  if (kw) q.keyword = kw
  if (cursor) q.cursor = cursor
  return q
}

export function findForbiddenClaimTerms(text: string): string[] {
  return FORBIDDEN_CLAIM_TERMS.filter((t) => text.includes(t))
}
