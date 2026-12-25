// REQ-01-1.7 / API-01-003/004：字段校验、payload 白名单、UTM 归因与幂等键规则
import type {
  AttributionValue,
  FieldErrorItem,
  FormFieldDef,
  FormFieldOption,
  FormFieldType,
  Terminal,
} from '../types/cms'

export const FIELD_LABELS: Record<string, string> = {
  name: '姓名',
  person: '姓名',
  contact_name: '联系人姓名',
  contact: '联系电话',
  company: '企业名称',
  enterprise: '企业名称',
  company_name: '企业名称',
  mobile: '手机号码',
  phone: '联系电话',
  tel: '固定电话',
  landline: '固定电话',
  email: '电子邮箱',
  wechat: '微信号',
  region: '所在地区',
  industry: '所属行业',
  demand: '需求说明',
  message: '留言内容',
  content: '咨询内容',
  note: '补充说明',
  product: '意向产品',
  intent_product: '意向产品',
  product_ids: '意向产品',
  expect_date: '期望日期',
  expected_date: '期望日期',
  date: '期望日期',
  budget: '预算范围',
  position: '职务',
  credit_code: '统一社会信用代码',
  privacy: '隐私政策确认',
  consent: '隐私政策与授权同意',
  agreement: '服务协议与授权同意',
  captcha: '验证码',
  attachment: '附件资料',
  attachment_file: '附件资料',
  file: '附件',
}

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

export function labelForField(field: FormFieldDef, labels?: Record<string, string>): string {
  if (field.label) return field.label
  if (labels?.[field.key]) return labels[field.key]
  if (field.type === 'mobile') return '手机号码'
  return FIELD_LABELS[field.key] || (field.type === 'consent' ? '隐私政策与授权同意' : field.key)
}

export function normalizeFormFields(raw: unknown): FormFieldDef[] {
  if (!Array.isArray(raw)) return []
  const out: FormFieldDef[] = []
  const seen = new Set<string>()
  for (const item of raw) {
    if (!item || typeof item !== 'object') continue
    const r = item as Record<string, unknown>
    const key = typeof r.key === 'string' ? r.key.trim() : ''
    if (!key || key.length > 64 || seen.has(key) || ['__proto__', 'constructor', 'prototype'].includes(key)) continue
    seen.add(key)
    const type: FormFieldType = typeof r.type === 'string' && r.type ? r.type.slice(0, 24) : 'text'
    const options: FormFieldOption[] = []
    if (Array.isArray(r.options)) {
      for (const opt of r.options.slice(0, 100)) {
        if (typeof opt === 'string' || typeof opt === 'number') {
          const v = String(opt).slice(0, 100)
          if (v) options.push({ label: v, value: v })
        } else if (opt && typeof opt === 'object') {
          const o = opt as Record<string, unknown>
          const value = String(o.value ?? o.key ?? o.label ?? '').slice(0, 100)
          const label = String(o.label ?? o.name ?? value).slice(0, 100)
          if (value) options.push({ label, value })
        }
      }
    }
    out.push({
      key,
      type,
      required: r.required === true,
      options,
      label: typeof r.label === 'string' ? r.label.slice(0, 80) : undefined,
    })
  }
  return out
}

function isBlank(v: unknown): boolean {
  if (v === undefined || v === null) return true
  if (typeof v === 'string') return v.trim() === ''
  if (Array.isArray(v)) return v.length === 0
  return false
}

export function validateFormValues(
  fields: FormFieldDef[],
  values: Record<string, unknown>,
  consent: boolean,
  options: { challenge?: string; challengeRequired?: boolean } = {},
): Record<string, string> {
  const errors: Record<string, string> = {}
  for (const f of fields) {
    const v = values[f.key]
    if (f.type === 'consent') {
      const checked = v === true || v === 'true' || v === '1' || v === '是'
      if (f.required && !checked) errors[f.key] = '请阅读并勾选同意后再提交'
      continue
    }
    if (f.type === 'file') {
      // 文件字段仅在 API-01-026~028 三步核验完成后把后端返回的 file_id（UUID）写入 values[key]
      if (isBlank(v)) {
        if (f.required) errors[f.key] = `请上传${labelForField(f)}并完成服务端核验`
      } else if (typeof v !== 'string' || !UUID_RE.test(v.trim())) {
        errors[f.key] = '附件尚未完成核验，请重新上传并通过核验后再提交'
      }
      continue
    }
    if (isBlank(v)) {
      if (f.required) errors[f.key] = `请填写${labelForField(f)}`
      continue
    }
    const text = typeof v === 'string' ? v.trim() : Array.isArray(v) ? v.map(String).join(',') : String(v)
    if (text.length > 2000) {
      errors[f.key] = '字段长度不能超过 2000 字'
      continue
    }
    if (f.type === 'email') {
      // 与后端 validate_submission 口径一致：含 @、不含空白、长度 ≤254
      if (!text.includes('@') || /\s/.test(text) || text.length > 254) {
        errors[f.key] = '邮箱格式不正确，请检查 @ 符号与域名'
      }
    } else if (f.type === 'phone' || f.type === 'mobile') {
      if (text.length < 5 || text.length > 40 || !/^[0-9+\-]+$/.test(text)) {
        errors[f.key] = f.type === 'mobile' ? '手机号码格式不正确（5-40位数字，可含 + 或 -）' : '电话号码格式不正确（5-40位数字，可含 + 或 -）'
      }
    } else if (f.type === 'select' || f.type === 'radio') {
      if (f.options.length > 0 && !f.options.some((o) => o.value === text)) {
        errors[f.key] = '请选择列表中的有效选项'
      }
    } else if (f.type === 'checkbox' && f.options.length > 0) {
      const arr = Array.isArray(v) ? v.map(String) : [String(v)]
      if (arr.some((x) => !f.options.some((o) => o.value === x))) errors[f.key] = '存在无效的勾选项'
    } else if (f.type === 'date' && !/^\d{4}-\d{2}-\d{2}/.test(text)) {
      errors[f.key] = '日期格式不正确'
    } else if ((f.key === 'budget' || f.type === 'number' || f.type === 'budget') && !/^\d+(\.\d{1,2})?$/.test(text)) {
      errors[f.key] = '预算请输入不小于 0 的数字（最多两位小数）'
    }
  }
  if (!consent) errors.consent = '请先阅读并勾选同意隐私政策与个人信息处理授权'
  if (options.challengeRequired && !(options.challenge || '').trim()) {
    errors.challenge = '请输入安全验证票据'
  }
  return errors
}

export function buildPayload(fields: FormFieldDef[], values: Record<string, unknown>): Record<string, unknown> {
  const payload: Record<string, unknown> = {}
  for (const f of fields) {
    const v = values[f.key]
    if (f.type === 'file') {
      // 仅写入已通过服务端核验返回的 file_id，未核验文件绝不进入 payload
      if (typeof v === 'string' && UUID_RE.test(v.trim())) payload[f.key] = v.trim().toLowerCase()
      continue
    }
    if (f.type === 'consent') {
      if (v === true || v === 'true' || v === '1' || v === '是') payload[f.key] = 'true'
      continue
    }
    if (f.type === 'checkbox' && f.options.length === 0) {
      if (v === true || v === 'true' || v === '1') payload[f.key] = 'true'
      continue
    }
    if (isBlank(v)) continue // 可空字段为空时省略，避免空串触发 email/phone 后端格式校验
    if (Array.isArray(v)) {
      const arr = v.map((x) => String(x).trim()).filter(Boolean).slice(0, 50)
      if (arr.length) payload[f.key] = arr
      continue
    }
    payload[f.key] = String(v).trim().slice(0, 2000)
  }
  return payload
}

function cleanMeta(value: unknown, maxLen: number): string {
  if (typeof value !== 'string' && typeof value !== 'number') return ''
  return String(value)
    .replace(/[\u0000-\u001f\u007f<>"'`]/g, '')
    .trim()
    .slice(0, maxLen)
}

// REQ-01-1.8 首次来源会话留存：访客首次落地页立即写入 sessionStorage（按站点 host 分键），后续提交沿用
export function captureSessionFirstTouch(
  storage: Pick<Storage, 'getItem' | 'setItem'>,
  host: string,
  path: string,
  query: Record<string, unknown>,
): Record<string, string> {
  const storeKey = `hope_b2_first_touch_v1:${host}`
  try {
    const existing = storage.getItem(storeKey)
    if (existing) {
      const parsed = JSON.parse(existing)
      if (parsed && typeof parsed === 'object') return parsed as Record<string, string>
    }
  } catch {
    // 存储不可用时回退内存对象
  }
  const clean = (v: unknown) => (typeof v === 'string' ? v.replace(/[\u0000-\u001f<>"'`]/g, '').slice(0, 128) : '')
  const value: Record<string, string> = {
    utm_source: clean(query.utm_source),
    channel: clean(query.channel) || clean(query.utm_source),
    landing_page: (path || '/').slice(0, 200),
  }
  try {
    storage.setItem(storeKey, JSON.stringify(value))
  } catch {
    // 忽略隐私模式写入失败
  }
  return value
}

export function safeReferrer(raw: string | undefined): string {
  if (!raw) return '直接访问'
  try {
    const u = new URL(raw)
    if (u.protocol !== 'http:' && u.protocol !== 'https:') return '直接访问'
    return `${u.origin}${u.pathname}`.slice(0, 300)
  } catch {
    return '直接访问'
  }
}

export function buildAttribution(input: {
  query: Record<string, unknown>
  host: string
  path: string
  referrer?: string
  device: Terminal
  entrySource?: string
  firstTouch?: Record<string, string> | null
  campaignId?: string
  channel?: string
  productHint?: string
}): Record<string, AttributionValue> {
  const q = input.query || {}
  const pick = (k: string) => cleanMeta(q[k], 128)
  const utmSource = pick('utm_source') || cleanMeta(input.firstTouch?.utm_source, 128)
  const channel = cleanMeta(input.channel, 64) || cleanMeta(q.channel, 64) || utmSource || 'direct'
  const attr: Record<string, AttributionValue> = {
    channel,
    source_site: input.host,
    source_host: input.host,
    submit_page: input.path.slice(0, 200),
    landing_page: cleanMeta(input.firstTouch?.landing_page, 200) || input.path.slice(0, 200),
    referrer: safeReferrer(input.referrer),
    device: input.device,
    entry_source: cleanMeta(input.entrySource || 'page', 32) || 'page',
    first_channel: cleanMeta(input.firstTouch?.channel || input.firstTouch?.utm_source, 64) || channel,
    last_channel: channel,
  }
  for (const k of ['utm_source', 'utm_medium', 'utm_campaign', 'utm_term', 'utm_content']) {
    const v = pick(k)
    if (v) attr[k] = v
  }
  const firstUtm = cleanMeta(input.firstTouch?.utm_source, 128)
  if (firstUtm) attr.first_utm_source = firstUtm
  if (utmSource) attr.last_utm_source = utmSource
  const campaignId = input.campaignId || cleanMeta(q.campaign_id, 40)
  if (UUID_RE.test(campaignId)) attr.campaign_id = campaignId
  if (input.productHint) {
    const ph = cleanMeta(input.productHint, 100)
    if (ph) attr.intent_product = ph
  }
  return attr
}

export function stableStringify(value: unknown): string {
  if (value === null || typeof value !== 'object') return JSON.stringify(value)
  if (Array.isArray(value)) return `[${value.map(stableStringify).join(',')}]`
  const obj = value as Record<string, unknown>
  const keys = Object.keys(obj).filter((k) => obj[k] !== undefined).sort()
  return `{${keys.map((k) => `${JSON.stringify(k)}:${stableStringify(obj[k])}`).join(',')}}`
}

export interface IdemState {
  fingerprint: string
  key: string
}

export function nextIdempotencyKey(
  fingerprintInput: unknown,
  prev: IdemState | null,
  uuidFn: () => string,
): IdemState {
  const fingerprint = stableStringify(fingerprintInput)
  if (prev && prev.fingerprint === fingerprint) return prev
  return { fingerprint, key: uuidFn() }
}

export function mergePreservedValues(
  oldValues: Record<string, unknown>,
  newFields: FormFieldDef[],
): Record<string, unknown> {
  const out: Record<string, unknown> = {}
  for (const f of newFields) {
    const v = oldValues[f.key]
    if (v === undefined || v === null) continue
    if (f.options.length > 0) {
      if (Array.isArray(v)) {
        const kept = v.map(String).filter((x) => f.options.some((o) => o.value === x))
        if (kept.length) out[f.key] = kept
      } else if (f.options.some((o) => o.value === String(v))) {
        out[f.key] = String(v)
      }
      continue
    }
    if (f.type === 'consent') {
      out[f.key] = v
      continue
    }
    if (typeof v === 'string' || typeof v === 'number') out[f.key] = String(v).slice(0, 2000)
  }
  return out
}

export function extractServerFieldErrors(body: unknown): FieldErrorItem[] {
  if (!body || typeof body !== 'object') return []
  const b = body as Record<string, unknown>
  if (Array.isArray(b.errors)) {
    return b.errors
      .filter((e) => e && typeof e === 'object')
      .map((e) => {
        const r = e as Record<string, unknown>
        return {
          field: typeof r.field === 'string' ? r.field : 'payload',
          message: typeof r.message === 'string' ? r.message : '字段校验未通过',
          row: typeof r.row === 'number' ? r.row : undefined,
        }
      })
      .slice(0, 50)
  }
  return []
}

export function formatPriceMode(item: Record<string, unknown>): { kind: 'price' | 'consult' | 'none'; text: string; price?: string } {
  const mode = String(item.price_mode ?? item.priceMode ?? '').trim().toLowerCase()
  const rawPrice = item.public_price ?? item.price ?? item.start_price ?? item.price_text
  const priceText = typeof rawPrice === 'number' || typeof rawPrice === 'string' ? String(rawPrice).trim() : ''
  const numeric = /^\d+(\.\d{1,2})?$/.test(priceText)
  const formatted = numeric ? Number(priceText).toLocaleString('zh-CN', { minimumFractionDigits: 2, maximumFractionDigits: 2 }) : ''
  if (['hidden', 'hide', '隐藏'].includes(mode)) {
    return { kind: 'consult', text: '咨询获取方案' }
  }
  if (['negotiate', 'negotiated', '面议', 'consult'].includes(mode)) {
    return { kind: 'consult', text: '面议 · 咨询获取方案' }
  }
  if (['public', 'public_price', 'fixed', '公开定价', 'fixed_price'].includes(mode)) {
    return priceText && numeric ? { kind: 'price', text: `¥${formatted}`, price: priceText } : { kind: 'consult', text: '咨询获取方案' }
  }
  if (['from', 'starting_at', '起售价', 'starting_price'].includes(mode)) {
    return priceText && numeric ? { kind: 'price', text: `¥${formatted} 起`, price: priceText } : { kind: 'consult', text: '咨询获取方案' }
  }
  // 未显式标注 price_mode：仅当有对外公开价字段时展示，绝不读取 cost/bottom_price/deal_price
  if (typeof item.public_price === 'string' && numeric) {
    return { kind: 'price', text: `¥${formatted}`, price: priceText }
  }
  return { kind: 'none', text: '价格请咨询' }
}
