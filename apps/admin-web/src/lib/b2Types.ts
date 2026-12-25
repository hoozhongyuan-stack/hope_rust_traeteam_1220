import { isMaskedValue } from '@/lib/mask'
import { formatMoney, formatQuantity, ratioToPercentText } from '@/lib/decimal'
import { formatDateTime } from '@/lib/time'

export type Row = Record<string, unknown>

export function asRow(v: unknown): Row {
  return v !== null && typeof v === 'object' && !Array.isArray(v) ? (v as Row) : {}
}

export function asRows(v: unknown): Row[] {
  return Array.isArray(v) ? v.filter((x): x is Row => x !== null && typeof x === 'object' && !Array.isArray(x)) : []
}

export function str(row: Row | null | undefined, key: string, fallback = ''): string {
  if (!row) return fallback
  const v = row[key]
  if (typeof v === 'string') return v
  if (typeof v === 'number' && Number.isFinite(v)) return String(v)
  return fallback
}

export function optStr(row: Row | null | undefined, key: string): string | null {
  if (!row) return null
  const v = row[key]
  return typeof v === 'string' && v !== '' ? v : null
}

export function intVal(row: Row | null | undefined, key: string, fallback = 0): number {
  if (!row) return fallback
  const v = row[key]
  if (typeof v === 'number' && Number.isFinite(v)) return v
  if (typeof v === 'string' && /^-?\d+$/.test(v.trim())) return Number(v.trim())
  return fallback
}

export function boolVal(row: Row | null | undefined, key: string, fallback = false): boolean {
  if (!row) return fallback
  const v = row[key]
  return typeof v === 'boolean' ? v : fallback
}

/** 凭据/摘要类字段在后台界面一律不展示原值（含后端 scrub_public 未覆盖的 access_hash）。 */
const SECRET_KEYS = new Set([
  'access_hash',
  'access_token',
  'token_hash',
  'pwd_hash',
  'password_hash',
  'secret_ref',
  'csrf_token',
  'password',
])

export function isSecretKey(key: string): boolean {
  return SECRET_KEYS.has(key.toLowerCase())
}

export function scrubSecretFields(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(scrubSecretFields)
  if (value && typeof value === 'object') {
    const out: Row = {}
    for (const [k, v] of Object.entries(value as Row)) {
      out[k] = isSecretKey(k) ? '[凭据摘要已隐藏]' : scrubSecretFields(v)
    }
    return out
  }
  return value
}

const MONEY_FIELDS = new Set([
  'total',
  'subtotal',
  'tax',
  'public_price',
  'unit_price',
  'price',
  'standard_price',
  'amount',
  'expected',
  'discount',
  'budget',
  'budget_low',
  'budget_high',
])

const RATIO_FIELDS = new Set(['tax_rate', 'probability'])
const DATETIME_FIELDS = new Set([
  'created_at',
  'updated_at',
  'due_at',
  'happened_at',
  'sent_at',
  'confirmed_at',
  'published_at',
  'bound_at',
  'released_at',
  'starts_at',
  'ends_at',
  'reclaim_at',
  'next_due_at',
  'assigned_at',
  'first_attempt_at',
  'first_response_at',
  'last_valid_at',
  'last_follow_at',
  'matched_at',
  'finished_at',
  'handled_at',
  'expire_at',
  'deleted_at',
  'revoked_at',
  'consent_at',
  'converted_at',
])

const DATE_ONLY_FIELDS = new Set(['valid_until', 'issued_on', 'close_on', 'buy_on', 'left_on', 'start_on', 'end_on', 'resume_on'])

export type FieldKind = 'money' | 'ratio' | 'datetime' | 'date' | 'boolean' | 'json' | 'text'

export function fieldKind(key: string, value: unknown): FieldKind {
  const k = key.toLowerCase()
  if (MONEY_FIELDS.has(k)) return 'money'
  if (RATIO_FIELDS.has(k)) return 'ratio'
  if (DATETIME_FIELDS.has(k)) return 'datetime'
  if (DATE_ONLY_FIELDS.has(k)) return 'date'
  if (typeof value === 'boolean' || k.startsWith('is_') || k.endsWith('_flag') || k === 'enabled' || k === 'active') return 'boolean'
  if (value !== null && typeof value === 'object') return 'json'
  return 'text'
}

export function formatFieldText(key: string, value: unknown): string {
  if (value === undefined) return '无查看权限'
  if (value === null || value === '') return '—'
  if (isMaskedValue(value)) return String(value)
  switch (fieldKind(key, value)) {
    case 'money':
      return formatMoney(value)
    case 'ratio':
      return ratioToPercentText(value)
    case 'datetime':
      return formatDateTime(String(value))
    case 'date':
      return String(value).slice(0, 10)
    case 'boolean':
      return value ? '是' : '否'
    case 'json':
      try {
        return JSON.stringify(scrubSecretFields(value))
      } catch {
        return String(value)
      }
    default:
      return formatQuantity(value)
  }
}

export const ENUM_LABELS: Record<string, string> = {
  // 站点 / 域名 / 页面 / 版本 / 发布 / 表单 / 咨询
  draft: '草稿',
  active: '运行中',
  maintenance: '维护中',
  disabled: '已停用',
  recycled: '已回收',
  deleted: '已删除',
  pending: '待处理',
  verified: '已验证',
  failed: '失败',
  released: '已解绑',
  live: '已上线',
  offline: '已下架',
  review: '审核中',
  rejected: '已驳回',
  ready: '待发布',
  published: '已发布',
  replaced: '已替代',
  cancelled: '已取消',
  building: '构建中',
  success: '成功',
  review_ing: '待核',
  // 线索 / 客户 / 跟进 / 商机 / 报价 / 公海 / 复核 / 演示
  new: '待跟进',
  working: '跟进中',
  valid: '已确认有效',
  deferred: '暂缓',
  converted: '已转化',
  invalid: '已无效',
  assigned: '已分配',
  pool: '公海',
  prospect: '潜在客户',
  intention: '意向客户',
  won: '已成交',
  lost: '已流失',
  dormant: '休眠',
  private: '私海',
  normal: '正常',
  paused: '已暂停',
  ended: '已终止',
  watch: '重点关注',
  limited: '限制交易',
  blocked: '黑名单',
  none: '未开通',
  expiring: '即将到期',
  expired: '已过期',
  open: '进行中',
  done: '已完成',
  future: '待生效',
  revoked: '已撤销',
  withdrawn: '已撤回',
  approved: '已通过',
  review_pending: '待复核',
  collaboration: '协作申请',
  ownership: '归属申诉',
  duplicate: '查重合并',
  protection: '保护申请',
  delete: '删除申请',
  void: '已作废',
  confirmed: '已确认',
  partial: '部分占用',
  full: '已占足',
  free: '未占用',
  booked: '已预约',
  running: '演示中',
  completed: '已完成',
  moved: '已改期',
  absent: '客户缺席',
  routing: '转接中',
  human: '人工服务',
  closed: '已结束',
  legacy: '兼容版本',
  true: '启用',
  false: '停用',
  // 类型 / 来源 / 方式 / 渠道 / 角色 / 动作
  enterprise: '企业',
  individual: '个人',
  government: '政府/事业单位',
  other: '其他',
  decision_maker: '最终决策人',
  purchase: '采购/商务',
  user: '实际使用人',
  finance: '财务负责人',
  technical: '技术负责人',
  primary: '主联系人',
  phone: '电话',
  mobile: '手机',
  landline: '固话',
  wechat: '微信',
  email: '邮箱',
  visit: '拜访',
  onsite: '现场服务',
  meeting: '线上会议',
  demo: '产品演示',
  note: '内部备注',
  reminder: '系统提醒',
  ai_summary: 'AI 摘要',
  portal: '客户中心',
  sms: '短信',
  link: '受控链接',
  lead: '线索',
  customer: '客户',
  assign: '分配',
  transfer: '转交',
  claim: '领取',
  reclaim: '回收',
  merge: '合并',
  employed: '在职',
  left: '离职',
  unknown: '未知',
  no_answer: '未接通',
  有意向: '有意向',
  客户回复有效: '客户回复有效',
  拒绝: '拒绝',
  内部备注: '内部备注',
  未接通: '未接通',
  home: '首页',
  page: '普通单页',
  list: '列表页',
  detail: '详情页',
  landing: '营销落地页',
  form: '表单页',
  search: '搜索结果页',
  login: '登录页',
  register: '注册页',
  not_found: '404 页面',
  portal_page: '客户中心业务页',
  public: '公开',
  ignored: '已忽略',
  fixed: '已修复',
  succeeded: '已完成',
}

export function enumLabel(value: unknown): string {
  if (value === null || value === undefined || value === '') return '—'
  const s = String(value)
  return ENUM_LABELS[s] || s
}

/**
 * 前端默认掩码纵深防御（原缺口 B2-FE-G17 已在后端 fe33f80 P1-4 修复，本函数保留作纵深防御）：
 * 后端已将 `landline` 纳入 `FIELD_SENSITIVE_EXACT`/`_landline` 后缀，并对 `crm_contact_method` 行 `value`
 * 应用 `apply_contact_method_modes`（默认按 kind 掩码，hidden 移除，显式 full 才明文）。
 * 保留原因：纵深防御——若历史回放数据或自定义响应绕过统一字段策略，前端仍不展示未掩码固话/平铺敏感渠道值。
 * 边界：已含 `*` 的服务端掩码原样保留；phone/mobile/email/wechat 由后端敏感键策略管控（返回明文即规则为 full，不重复掩码）。
 */
export function maskSensitiveByDefault(field: string, value: unknown, sensitiveChannel = false): unknown {
  if (value === undefined || value === null || value === '') return value
  if (typeof value !== 'string') return value
  if (isMaskedValue(value)) return value
  const f = field.toLowerCase()
  const isChannelField = f === 'landline' || (f === 'value' && sensitiveChannel)
  if (!isChannelField) return value
  if (value.includes('@')) {
    const at = value.indexOf('@')
    if (at <= 0 || at >= value.length - 1) return '***'
    return `${value.slice(0, 1)}***@${value.slice(at + 1)}`
  }
  const chars = Array.from(value)
  if (chars.length < 7) return '***'
  return `${chars.slice(0, 3).join('')}****${chars.slice(-4).join('')}`
}
