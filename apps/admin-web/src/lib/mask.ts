export const SENSITIVE_PARAM_KEYS = new Set(['finance.bank_account', 'restore.source'])

/** 判断服务端返回值是否已经是掩码文本，避免把掩码原样回填覆盖真实数据。 */
export function isMaskedValue(value: unknown): boolean {
  if (typeof value !== 'string') return false
  const trimmed = value.trim()
  return trimmed === '[REDACTED]' || trimmed.includes('*') || trimmed.includes('••')
}

export function isHiddenField(row: Record<string, unknown>, key: string): boolean {
  return !(key in row)
}

export function maskSensitiveParamValue(paramKey: string, value: unknown): unknown {
  if (!SENSITIVE_PARAM_KEYS.has(paramKey)) return value
  if (!value || typeof value !== 'object') return { credential_ref: '••••（敏感引用）' }
  const map = { ...(value as Record<string, unknown>) }
  if ('credential_ref' in map) {
    map.credential_ref = '••••（敏感引用已掩码）'
  }
  return map
}

export function formatDisplay(value: unknown): string {
  if (value === null || value === undefined || value === '') return '—'
  if (typeof value === 'boolean') return value ? '是' : '否'
  if (typeof value === 'string') return value
  if (typeof value === 'number') return String(value)
  try {
    return JSON.stringify(value, null, 2)
  } catch {
    return String(value)
  }
}

export function formatCompact(value: unknown): string {
  if (value === null || value === undefined || value === '') return '—'
  if (typeof value === 'string') return value
  try {
    return JSON.stringify(value)
  } catch {
    return String(value)
  }
}

/** 构建 PATCH 差异体：只提交发生变化的字段，绝不把掩码值或空值误传。 */
export function changedFields<T extends Record<string, unknown>>(
  before: T,
  after: T,
  keys: Array<keyof T>,
): Partial<T> {
  const out: Partial<T> = {}
  for (const key of keys) {
    const b = before[key]
    const a = after[key]
    if (a === undefined) continue
    if (isMaskedValue(b)) continue
    if (a !== b) {
      out[key] = a
    }
  }
  return out
}
