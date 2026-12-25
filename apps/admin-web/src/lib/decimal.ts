/**
 * 十进制定点计算（AGENTS §3：金额、数量、比例、折扣禁止用 f32/f64 运算）。
 * 内部统一使用 BigInt 最小刻度运算，展示千分位格式化只做字符串处理。
 */

interface Scaled {
  units: bigint
  scale: number
}

const DEC_RE = /^([+-]?)(\d*)(?:\.(\d*))?$/

export function parseScaled(input: string): Scaled | null {
  if (typeof input !== 'string') return null
  const raw = input.trim()
  if (!raw) return null
  const m = DEC_RE.exec(raw)
  if (!m) return null
  const intPart = m[2] || '0'
  const fracPart = m[3] || ''
  if (!m[2] && !m[3]) return null
  const digits = (intPart + fracPart).replace(/^0+(?=\d)/, '') || '0'
  const neg = m[1] === '-'
  const units = BigInt(digits) * (neg ? -1n : 1n)
  return { units, scale: fracPart.length }
}

function fromScaled(units: bigint, scale: number): string {
  const neg = units < 0n
  const abs = (neg ? -units : units).toString().padStart(scale + 1, '0')
  let intPart = scale > 0 ? abs.slice(0, -scale) : abs
  let fracPart = scale > 0 ? abs.slice(-scale) : ''
  fracPart = fracPart.replace(/0+$/, '')
  intPart = intPart.replace(/^0+(?=\d)/, '') || '0'
  const sign = neg && units !== 0n ? '-' : ''
  return fracPart ? `${sign}${intPart}.${fracPart}` : `${sign}${intPart}`
}

function align(a: Scaled, b: Scaled): [bigint, bigint, number] {
  const s = Math.max(a.scale, b.scale)
  return [a.units * 10n ** BigInt(s - a.scale), b.units * 10n ** BigInt(s - b.scale), s]
}

export function isDecimalText(value: unknown, maxScale?: number): boolean {
  if (typeof value !== 'string') return false
  const s = parseScaled(value)
  if (!s) return false
  return maxScale === undefined || s.scale <= maxScale
}

export function addDecimal(a: string, b: string): string {
  const pa = parseScaled(a)
  const pb = parseScaled(b)
  if (!pa || !pb) throw new Error('非法十进制数')
  const [ua, ub, s] = align(pa, pb)
  return fromScaled(ua + ub, s)
}

export function subDecimal(a: string, b: string): string {
  const pa = parseScaled(a)
  const pb = parseScaled(b)
  if (!pa || !pb) throw new Error('非法十进制数')
  const [ua, ub, s] = align(pa, pb)
  return fromScaled(ua - ub, s)
}

export function mulDecimal(a: string, b: string): string {
  const pa = parseScaled(a)
  const pb = parseScaled(b)
  if (!pa || !pb) throw new Error('非法十进制数')
  return fromScaled(pa.units * pb.units, pa.scale + pb.scale)
}

export function cmpDecimal(a: string, b: string): number {
  const pa = parseScaled(a)
  const pb = parseScaled(b)
  if (!pa || !pb) throw new Error('非法十进制数')
  const [ua, ub] = align(pa, pb)
  return ua < ub ? -1 : ua > ub ? 1 : 0
}

/** 四舍五入 HalfUp（与后端 BigDecimal RoundingMode::HalfUp 口径一致）。 */
export function roundDecimal(input: string, scale: number): string {
  const p = parseScaled(input)
  if (!p) throw new Error('非法十进制数')
  if (p.scale <= scale) {
    return fromScaled(p.units * 10n ** BigInt(scale - p.scale), scale)
  }
  const div = 10n ** BigInt(p.scale - scale)
  const q0 = p.units / div
  const rem = p.units % div
  const r = rem < 0n ? -rem : rem
  let q = q0
  if (r * 2n >= div) {
    q += p.units < 0n ? -1n : 1n
  }
  return fromScaled(q, scale)
}

export function sumDecimals(values: string[]): string {
  return values.reduce((acc, v) => addDecimal(acc, v), '0')
}

/** 百分数输入（如 '13' 表示 13%）转接口比例字符串（'0.13'）。 */
export function percentToRatio(input: string): string {
  return mulDecimal(input.trim() || '0', '0.01')
}

/** 接口比例（1=100%，如 '0.125'）转百分数展示（'12.5%'）。 */
export function ratioToPercentText(ratio: unknown): string {
  if (typeof ratio !== 'string' && typeof ratio !== 'number') return '—'
  const raw = String(ratio)
  if (!isDecimalText(raw)) return raw || '—'
  return `${mulDecimal(raw, '100')}%`
}

function groupInt(intStr: string): string {
  return intStr.replace(/\B(?=(\d{3})+(?!\d))/g, ',')
}

export function formatMoney(value: unknown): string {
  if (value === null || value === undefined || value === '') return '—'
  const raw = String(value).trim()
  if (raw.includes('*') || raw.includes('•')) return raw
  if (!isDecimalText(raw)) return '—'
  const r = roundDecimal(raw, 2)
  const neg = r.startsWith('-')
  const unsigned = neg ? r.slice(1) : r
  const [i, f = '00'] = unsigned.split('.')
  return `${neg ? '-' : ''}¥${groupInt(i)}.${(f + '00').slice(0, 2)}`
}

export function formatQuantity(value: unknown): string {
  if (value === null || value === undefined || value === '') return '—'
  const raw = String(value).trim()
  if (raw.includes('*')) return raw
  const p = parseScaled(raw)
  if (!p) return raw
  const canonical = fromScaled(p.units, p.scale)
  const neg = canonical.startsWith('-')
  const unsigned = neg ? canonical.slice(1) : canonical
  const [i, f] = unsigned.split('.')
  return `${neg ? '-' : ''}${groupInt(i)}${f ? `.${f}` : ''}`
}

/** a / b 四舍五入到指定小数位（正数 HalfUp），全 BigInt 运算。 */
function divScale(a: string, b: string, outScale: number): string {
  const pa = parseScaled(a)
  const pb = parseScaled(b)
  if (!pa || !pb || pb.units === 0n) throw new Error('除数非法')
  const num = pa.units * 10n ** BigInt(pb.scale + outScale)
  const den = pb.units * 10n ** BigInt(pa.scale)
  const posNum = num < 0n ? -num : num
  const posDen = den < 0n ? -den : den
  let q = posNum / posDen
  const r = posNum % posDen
  if (r * 2n >= posDen) q += 1n
  const neg = (num < 0n) !== (den < 0n)
  return fromScaled(neg ? -q : q, outScale)
}

export interface QuotePreviewLineInput {
  qty: string
  unit_price: string
  tax_rate: string
}

export interface QuotePreviewResult {
  valid: boolean
  error?: string
  subtotal: string
  discount: string
  tax: string
  total: string
}

const ZERO_QUOTE: QuotePreviewResult = {
  valid: false,
  subtotal: '0.00',
  discount: '0.00',
  tax: '0.00',
  total: '0.00',
}

/** 与服务端 create_quote 同公式的展示预览；落库金额始终以服务端返回 total/tax 为准。 */
export function quotePreviewTotals(
  lines: QuotePreviewLineInput[],
  discountInput = '0.00',
  taxIncluded: boolean,
): QuotePreviewResult {
  if (!lines.length) return { ...ZERO_QUOTE, error: '至少一行报价明细' }
  let subtotal = '0'
  for (const line of lines) {
    if (!isDecimalText(line.qty) || cmpDecimal(line.qty, '0') <= 0) {
      return { ...ZERO_QUOTE, error: '明细数量必须为大于 0 的十进制数' }
    }
    if (!isDecimalText(line.unit_price, 2) || cmpDecimal(line.unit_price, '0') < 0) {
      return { ...ZERO_QUOTE, error: '明细单价需为非负两位小数（匹配 NUMERIC(20,2)）' }
    }
    subtotal = addDecimal(subtotal, roundDecimal(mulDecimal(line.qty, line.unit_price), 2))
  }
  if (!isDecimalText(discountInput) || cmpDecimal(discountInput, '0') < 0) {
    return { ...ZERO_QUOTE, subtotal: roundDecimal(subtotal, 2), error: '整单优惠需为非负十进制数' }
  }
  let taxSum = '0'
  for (const line of lines) {
    const rate = line.tax_rate || '0'
    if (!isDecimalText(rate, 4) || cmpDecimal(rate, '0') < 0 || cmpDecimal(rate, '1') > 0) {
      return { ...ZERO_QUOTE, subtotal: roundDecimal(subtotal, 2), error: '税率比例需在 0..1 之间（最多 4 位小数）' }
    }
    const amount = roundDecimal(mulDecimal(line.qty, line.unit_price), 2)
    if (taxIncluded) {
      const net = divScale(amount, addDecimal('1', rate), 2)
      taxSum = addDecimal(taxSum, roundDecimal(subDecimal(amount, net), 2))
    } else {
      taxSum = addDecimal(taxSum, roundDecimal(mulDecimal(amount, rate), 2))
    }
  }
  const sub = roundDecimal(subtotal, 2)
  const disc = roundDecimal(discountInput, 2)
  if (cmpDecimal(disc, sub) > 0) {
    return { ...ZERO_QUOTE, subtotal: sub, discount: disc, error: '整单优惠不能超过明细合计' }
  }
  const afterDisc = roundDecimal(subDecimal(sub, disc), 2)
  if (taxIncluded) {
    const ratio = sub === '0' ? '0' : divScale(afterDisc, sub, 12)
    const taxTotal = roundDecimal(mulDecimal(roundDecimal(taxSum, 2), ratio), 2)
    return { valid: true, subtotal: sub, discount: disc, tax: taxTotal, total: afterDisc }
  }
  const taxTotal = roundDecimal(taxSum, 2)
  return {
    valid: true,
    subtotal: sub,
    discount: disc,
    tax: taxTotal,
    total: roundDecimal(addDecimal(afterDisc, taxTotal), 2),
  }
}
