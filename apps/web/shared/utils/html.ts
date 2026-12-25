// REQ-01-1.4 / AGENTS §8：富文本与装修内容防 XSS，禁脚本、事件属性与危险协议

const ALLOWED_TAGS = new Set([
  'p', 'br', 'hr', 'h2', 'h3', 'h4', 'ul', 'ol', 'li', 'strong', 'b', 'em', 'i', 'u', 's',
  'blockquote', 'code', 'pre', 'a', 'img', 'figure', 'figcaption', 'table', 'thead', 'tbody',
  'tr', 'th', 'td', 'span', 'div', 'section', 'small',
])

const GLOBAL_ATTRS = new Set(['title', 'colspan', 'rowspan'])
const TAG_ATTRS: Record<string, Set<string>> = {
  a: new Set(['href', 'target', 'rel']),
  img: new Set(['src', 'alt', 'width', 'height', 'loading']),
  th: new Set(['scope']),
  td: new Set(['scope']),
}

const DROP_WITH_CONTENT = /<(script|iframe|object|embed|style|noscript|svg|math|form|template)\b[^>]*>[\s\S]*?<\/\1\s*>/gi
const SELF_DANGEROUS = /<(script|iframe|object|embed|style|noscript|svg|math|form|template|link|meta)\b[^>]*>/gi

export function escapeHtml(value: unknown): string {
  const s = value == null ? '' : String(value)
  return s
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;')
}

export function stripHtml(html: string): string {
  return html
    .replace(DROP_WITH_CONTENT, ' ')
    .replace(/<[^>]*>/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
}

export function isSafeInternalPath(value: string): boolean {
  if (!value.startsWith('/') || value.startsWith('//')) return false
  if (value.includes('\\') || /[\u0000-\u001f]/.test(value)) return false
  const pathOnly = value.split('?')[0]?.split('#')[0] || ''
  return !pathOnly.split('/').some((seg) => seg === '..')
}

// 公开页面不得直链员工鉴权文件接口（避免把受控私密附件当成公开素材地址）
const PRIVATE_API_PREFIXES = ['/api/v1/staff/', '/api/v1/internal/', '/staff/', '/internal/']

export function safeHref(
  raw: unknown,
  options: { allowExternal?: boolean; allowHash?: boolean; allowMailTel?: boolean } = {},
): string {
  const { allowExternal = true, allowHash = true, allowMailTel = true } = options
  if (typeof raw !== 'string') return ''
  const value = raw.trim()
  if (!value) return ''
  const compact = value.replace(/[\u0000-\u0020\u007f]+/g, '')
  const lower = compact.toLowerCase()
  if (
    lower.startsWith('javascript:') ||
    lower.startsWith('vbscript:') ||
    lower.startsWith('data:') ||
    lower.startsWith('blob:') ||
    lower.startsWith('file:')
  ) {
    return ''
  }
  if (PRIVATE_API_PREFIXES.some((p) => lower.startsWith(p))) return ''
  if (allowHash && value.startsWith('#') && !value.includes('"') && !value.includes('<')) return value
  if (allowMailTel && (lower.startsWith('tel:') || lower.startsWith('mailto:'))) {
    return /^[a-z+]+:[a-z0-9@.+\-() ]*$/i.test(compact) ? compact : ''
  }
  if (isSafeInternalPath(value)) return value
  if (allowExternal && /^https?:\/\/[^\s<>"']+$/i.test(compact)) return compact
  return ''
}

export function safeImageSrc(raw: unknown): string {
  return safeHref(raw, { allowExternal: true, allowHash: false, allowMailTel: false })
}

export function sanitizeRichHtml(input: unknown): string {
  if (typeof input !== 'string' || !input) return ''
  let html = input
    .replace(/<!--[\s\S]*?-->/g, '')
    .replace(DROP_WITH_CONTENT, '')
    .replace(SELF_DANGEROUS, '')

  html = html.replace(/<\/?([a-zA-Z][a-zA-Z0-9-]*)\b[^>]*>/g, (match, rawTag: string) => {
    const tag = rawTag.toLowerCase()
    if (!ALLOWED_TAGS.has(tag)) return ''
    const closing = match.startsWith('</')
    if (closing) return `</${tag}>`
    const attrSource = match.slice(tag.length + 1, match.endsWith('/>') ? -2 : -1)
    const attrRegex = /([a-zA-Z_:][a-zA-Z0-9_:.-]*)(?:\s*=\s*("([^"]*)"|'([^']*)'|([^\s"'=<>`]+)))?/g
    const kept: string[] = []
    let m: RegExpExecArray | null
    while ((m = attrRegex.exec(attrSource)) !== null) {
      const name = (m[1] || '').toLowerCase()
      if (name.startsWith('on')) continue
      if (!GLOBAL_ATTRS.has(name) && !(TAG_ATTRS[tag] && TAG_ATTRS[tag].has(name))) continue
      const rawVal = m[3] ?? m[4] ?? m[5] ?? ''
      let val = rawVal
      if (name === 'href') val = safeHref(rawVal)
      else if (name === 'src') val = safeImageSrc(rawVal)
      else if (name === 'target') val = rawVal === '_blank' ? '_blank' : ''
      else if (name === 'loading') val = rawVal === 'lazy' ? 'lazy' : ''
      else if (name === 'colspan' || name === 'rowspan') val = /^\d{1,2}$/.test(rawVal) ? rawVal : ''
      else if (name === 'width' || name === 'height') val = /^\d{1,4}$/.test(rawVal) ? rawVal : ''
      if (val !== '' || (name === 'alt' && rawVal === '')) {
        kept.push(val === '' ? name : `${name}="${escapeHtml(val)}"`)
      }
    }
    if (tag === 'a') {
      const hrefIdx = kept.findIndex((a) => a.startsWith('href="'))
      const hrefVal = hrefIdx >= 0 ? kept[hrefIdx] : ''
      const isExternal = hrefVal.startsWith('href="http')
      const targetBlank = kept.includes('target="_blank"') || isExternal
      const filtered = kept.filter((a) => !a.startsWith('rel=') && !(targetBlank && a === 'target="_blank"'))
      if (targetBlank) {
        filtered.push('target="_blank"', 'rel="noopener noreferrer nofollow"')
      }
      kept.length = 0
      kept.push(...filtered)
    }
    if (tag === 'img' && !kept.some((k) => k === 'src' || k.startsWith('src='))) return ''
    return `<${tag}${kept.length ? ' ' + kept.join(' ') : ''}>`
  })
  return html
}

export function safeJsonLd(data: unknown): string {
  return JSON.stringify(data).replace(/</g, '\\u003c').replace(/>/g, '\\u003e').replace(/&/g, '\\u0026')
}

export function safeCssColor(raw: unknown, fallback: string): string {
  if (typeof raw !== 'string') return fallback
  const v = raw.trim()
  return /^#[0-9a-fA-F]{3,8}$/.test(v) || /^rgb\(\s*\d{1,3}\s*,\s*\d{1,3}\s*,\s*\d{1,3}\s*\)$/.test(v)
    ? v
    : fallback
}
