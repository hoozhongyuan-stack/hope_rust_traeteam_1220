import { newUuid } from './ids'

function stableStringify(value: unknown): string {
  if (value === null || typeof value !== 'object') {
    return JSON.stringify(value)
  }
  if (Array.isArray(value)) {
    return `[${value.map((v) => stableStringify(v)).join(',')}]`
  }
  const obj = value as Record<string, unknown>
  const keys = Object.keys(obj).sort()
  return `{${keys.map((k) => `${JSON.stringify(k)}:${stableStringify(obj[k])}`).join(',')}}`
}

interface Entry {
  fingerprint: string
  key: string
}

/**
 * 幂等键管理：同一业务动作载荷不变重试时沿用原键；载荷变化生成新键。
 * 仅驻留内存，不写 localStorage。
 */
export class IdempotencyKeyStore {
  private entries = new Map<string, Entry>()

  constructor(private readonly maxScopes = 256) {}

  keyFor(scope: string, payload: unknown): string {
    const fingerprint = stableStringify(payload)
    const existing = this.entries.get(scope)
    if (existing && existing.fingerprint === fingerprint) {
      return existing.key
    }
    const key = `b1-${newUuid().replace(/-/g, '')}`
    if (this.entries.size >= this.maxScopes) {
      const oldest = this.entries.keys().next().value
      if (oldest !== undefined) this.entries.delete(oldest)
    }
    this.entries.set(scope, { fingerprint, key })
    return key
  }

  peek(scope: string): string | undefined {
    return this.entries.get(scope)?.key
  }

  reset(scope?: string): void {
    if (scope === undefined) {
      this.entries.clear()
    } else {
      this.entries.delete(scope)
    }
  }
}
