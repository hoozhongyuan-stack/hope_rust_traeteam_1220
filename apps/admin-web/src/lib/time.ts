export function parseServerTime(value: string | null | undefined): Date | null {
  if (!value) return null
  const raw = value.trim()
  if (!raw) return null
  // 后端统一时间（format_beijing）已含 +08:00；兼容无时区的数据库时间文本时按北京时间解析。
  const normalized = /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}/.test(raw) ? raw.replace(' ', 'T') : raw
  const hasZone = /(?:Z|[+-]\d{2}:?\d{2})$/i.test(normalized)
  const d = new Date(hasZone ? normalized : `${normalized}+08:00`)
  return Number.isNaN(d.getTime()) ? null : d
}

export function formatDateTime(value: string | null | undefined): string {
  const d = parseServerTime(value)
  if (!d) return value ? String(value) : '—'
  const parts = new Intl.DateTimeFormat('zh-CN', {
    timeZone: 'Asia/Shanghai',
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  }).formatToParts(d)
  const pick = (type: string) => parts.find((p) => p.type === type)?.value ?? ''
  return `${pick('year')}-${pick('month')}-${pick('day')} ${pick('hour')}:${pick('minute')}:${pick('second')}`
}

export function remainingSeconds(expiresAt: string | null | undefined, nowMs: number): number {
  const d = parseServerTime(expiresAt)
  if (!d) return 0
  return Math.max(0, Math.ceil((d.getTime() - nowMs) / 1000))
}

export function formatCountdown(totalSeconds: number): string {
  const safe = Math.max(0, Math.floor(totalSeconds))
  const m = Math.floor(safe / 60)
  const s = safe % 60
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`
}

/** datetime-local 值转为带 +08:00 偏移的 RFC3339，避免依赖浏览器所在时区。 */
export function localInputToRfc3339(localValue: string): string {
  if (!localValue) return ''
  const trimmed = localValue.trim()
  if (/(?:Z|[+-]\d{2}:?\d{2})$/i.test(trimmed)) return trimmed
  const withSec = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/.test(trimmed) ? `${trimmed}:00` : trimmed
  return `${withSec}+08:00`
}

export function toLocalInputValue(date: Date): string {
  const beijing = new Date(date.getTime() + 8 * 60 * 60 * 1000)
  return beijing.toISOString().slice(0, 16)
}

export function todayInBusinessTz(now: Date): string {
  const beijing = new Date(now.getTime() + 8 * 60 * 60 * 1000)
  return beijing.toISOString().slice(0, 10)
}

export interface MonthCell {
  date: string
  day: number
  inMonth: boolean
  weekday: number
}

function pad2(n: number): string {
  return String(n).padStart(2, '0')
}

/** 周一为每周首日的月历格子（固定 42 格），纯函数便于固定时钟测试。 */
export function buildMonthGrid(year: number, month: number): MonthCell[] {
  const first = new Date(Date.UTC(year, month - 1, 1))
  const jsDay = first.getUTCDay()
  const mondayIndex = jsDay === 0 ? 6 : jsDay - 1
  const start = new Date(Date.UTC(year, month - 1, 1 - mondayIndex))
  const cells: MonthCell[] = []
  for (let i = 0; i < 42; i += 1) {
    const cur = new Date(start.getTime() + i * 86_400_000)
    const y = cur.getUTCFullYear()
    const m = cur.getUTCMonth() + 1
    const d = cur.getUTCDate()
    const jsWd = cur.getUTCDay()
    cells.push({
      date: `${y}-${pad2(m)}-${pad2(d)}`,
      day: d,
      inMonth: y === year && m === month,
      weekday: jsWd === 0 ? 7 : jsWd,
    })
  }
  return cells
}
