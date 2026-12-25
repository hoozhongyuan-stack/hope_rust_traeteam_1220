import type { Shift } from '@/types/api'

export interface ValidationResult {
  ok: boolean
  message?: string
  field?: string
  rowIndex?: number
}

export function validatePasswordPolicy(password: string): ValidationResult {
  const len = Array.from(password || '').length
  if (len < 8 || len > 128) {
    return { ok: false, field: 'new_password', message: '口令长度需为 8~128 字符' }
  }
  const chars = Array.from(password)
  if (chars.every((c) => c === chars[0])) {
    return { ok: false, field: 'new_password', message: '口令不能全部为同一字符' }
  }
  return { ok: true }
}

/** 纯十进制字符串校验 0..1，不使用浮点数。 */
export function isValidRatioDecimal(raw: string): boolean {
  const s = raw.trim()
  const match = /^(\d+)(?:\.(\d+))?$/.exec(s)
  if (!match) return false
  const whole = Number(match[1])
  if (whole > 1) return false
  if (whole === 1) {
    const frac = match[2]
    return !frac || /^0+$/.test(frac)
  }
  return true
}

export function validateRatioValue(ratio: string): ValidationResult {
  if (!isValidRatioDecimal(ratio)) {
    return { ok: false, field: 'ratio', message: '比例须为 0 到 1 之间的十进制字符串（如 0.5 或 0.80）' }
  }
  return { ok: true }
}

export function isValidHhmm(value: string): boolean {
  if (!/^\d{2}:\d{2}$/.test(value)) return false
  const [h, m] = value.split(':').map(Number)
  return (h ?? -1) >= 0 && (h ?? 99) < 24 && (m ?? -1) >= 0 && (m ?? 99) < 60
}

export function validateShifts(shifts: Shift[], requireNonEmpty = true): ValidationResult {
  if (!Array.isArray(shifts) || (requireNonEmpty && shifts.length === 0)) {
    return { ok: false, field: 'shifts', message: '至少需要一条班次' }
  }
  for (let i = 0; i < shifts.length; i += 1) {
    const s = shifts[i]!
    if (!Number.isInteger(s.weekday) || s.weekday < 1 || s.weekday > 7) {
      return { ok: false, field: 'shifts', rowIndex: i, message: `第 ${i + 1} 行星期需在 1~7 之间` }
    }
    if (!isValidHhmm(s.start) || !isValidHhmm(s.end) || s.start >= s.end) {
      return { ok: false, field: 'shifts', rowIndex: i, message: `第 ${i + 1} 行班次须为合法 HH:mm 且开始早于结束` }
    }
  }
  for (let wd = 1; wd <= 7; wd += 1) {
    const dayShifts = shifts
      .map((s, idx) => ({ ...s, idx }))
      .filter((s) => s.weekday === wd)
      .sort((a, b) => a.start.localeCompare(b.start))
    for (let j = 1; j < dayShifts.length; j += 1) {
      if (dayShifts[j]!.start < dayShifts[j - 1]!.end) {
        return {
          ok: false,
          field: 'shifts',
          rowIndex: dayShifts[j]!.idx,
          message: `周${weekdayLabel(wd)}第 ${dayShifts[j]!.idx + 1} 行班次与 ${dayShifts[j - 1]!.start}-${dayShifts[j - 1]!.end} 重叠`,
        }
      }
    }
  }
  return { ok: true }
}

export function weekdayLabel(weekday: number): string {
  return ['', '一', '二', '三', '四', '五', '六', '日'][weekday] ?? String(weekday)
}

export function validatePortalPolicy(policy: {
  enabled: boolean
  registration: boolean
  review: boolean
}): ValidationResult {
  if (!policy.enabled && policy.registration) {
    return {
      ok: false,
      field: 'portal_policy.registration',
      message: '关闭客户入口时不允许同时开放客户注册，请先关闭注册开关或开启入口',
    }
  }
  return { ok: true }
}

export function isSafeReturnPath(raw: unknown): string | null {
  if (typeof raw !== 'string') return null
  if (!raw.startsWith('/') || raw.startsWith('//') || raw.includes('\\') || raw.includes('\n')) return null
  return raw
}
