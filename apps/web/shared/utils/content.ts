// REQ-01-1.5 / S18-I12：公开案例、文章与产品卡片的安全字段白名单（禁内部价格/未授权客户实名）
import { safeHref, safeImageSrc } from './html'
import { formatPriceMode } from './form'
import { formatBeijing, str } from './snapshot'

export interface PublicCaseCard {
  key: string
  title: string
  industry: string
  scenario: string
  summary: string
  cover: string
  href: string
  clientDisplay: string
  logo: string
  anonymized: boolean
}

export function sanitizePublicCases(rawItems: unknown, limit = 100): PublicCaseCard[] {
  if (!Array.isArray(rawItems)) return []
  const out: PublicCaseCard[] = []
  rawItems.slice(0, limit).forEach((raw, idx) => {
    if (!raw || typeof raw !== 'object') return
    const r = raw as Record<string, unknown>
    const status = str(r.status, 20).toLowerCase()
    if (['archived', 'offline', 'recycled', '下架', '归档'].includes(status) || r.active === false || r.published === false) return
    const title = str(r.title, 160) || str(r.name, 160)
    if (!title) return
    const explicitlyAuthorized = r.public_authorized === true || r.authorized === true || r.publicAuthorized === true
    const anonymized = r.anonymized === true || !explicitlyAuthorized
    const industry = str(r.industry, 60) || '其他行业'
    const clientDisplay = anonymized
      ? `某${industry === '其他行业' ? '行业' : industry}客户`
      : str(r.customer_name, 120) || str(r.client, 120) || '客户信息已脱敏'
    out.push({
      key: str(r.id, 64) || str(r.slug, 64) || `c-${idx}`,
      title,
      industry,
      scenario: str(r.scenario, 60) || str(r.scene, 60),
      summary: str(r.summary, 500) || str(r.background, 500) || str(r.description, 500),
      cover: safeImageSrc(r.cover || r.image),
      href: safeHref(r.href || r.path || (str(r.slug) ? `/cases/${encodeURIComponent(str(r.slug))}` : '')),
      clientDisplay,
      logo: !anonymized && explicitlyAuthorized ? safeImageSrc(r.logo || r.customer_logo) : '',
      anonymized,
    })
  })
  return out
}

export interface PublicArticleItem {
  key: string
  title: string
  category: string
  path: string
  summary: string
  cover: string
  alt: string
  author: string
  source: string
  publishedAt: string
  dateLabel: string
  pinned: boolean
  recommended: boolean
  kind: string
  formId: string
}

export function sanitizePublicArticles(rawItems: unknown, limit = 500, nowIso?: string): PublicArticleItem[] {
  if (!Array.isArray(rawItems)) return []
  const nowMs = nowIso ? Date.parse(nowIso) : NaN
  const out: PublicArticleItem[] = []
  rawItems.slice(0, limit).forEach((raw, idx) => {
    if (!raw || typeof raw !== 'object') return
    const r = raw as Record<string, unknown>
    const status = str(r.status, 20).toLowerCase()
    if (['draft', 'archived', 'offline', 'expired', '下架'].includes(status) || r.published === false || r.expired === true) return
    const title = str(r.title, 200) || str(r.name, 200)
    if (!title) return
    const path = safeHref(r.path || r.href || r.url, { allowExternal: false })
    const publishedAt = str(r.published_at || r.publish_at || r.date, 40)
    if (Number.isFinite(nowMs)) {
      const pubMs = publishedAt ? Date.parse(publishedAt) : NaN
      if (Number.isFinite(pubMs) && pubMs > nowMs) return // 定时发布未到点不展示
      const expRaw = str(r.expires_at || r.expire_at, 40)
      const expMs = expRaw ? Date.parse(expRaw) : NaN
      if (Number.isFinite(expMs) && expMs <= nowMs) return // 已过期内容不展示
    }
    out.push({
      key: str(r.id, 64) || path || `n-${idx}`,
      title,
      category: str(r.category, 60) || str(r.category_name, 60) || '企业动态',
      path,
      summary: str(r.summary, 300) || str(r.description, 300) || str(r.excerpt, 300),
      cover: safeImageSrc(r.cover || r.image),
      alt: str(r.alt, 120) || str(r.image_alt, 120) || title,
      author: str(r.author, 60),
      source: str(r.source, 80),
      publishedAt,
      dateLabel: formatBeijing(publishedAt),
      pinned: r.pinned === true || r.top === true,
      recommended: r.recommended === true || r.featured === true,
      kind: str(r.kind, 20) || 'article',
      formId: /^[0-9a-f-]{36}$/i.test(str(r.form_id, 40)) ? str(r.form_id, 40) : '',
    })
  })
  out.sort((a, b) => {
    if (a.pinned !== b.pinned) return a.pinned ? -1 : 1
    const am = a.publishedAt ? Date.parse(a.publishedAt) : 0
    const bm = b.publishedAt ? Date.parse(b.publishedAt) : 0
    const af = Number.isFinite(am) ? am : 0
    const bf = Number.isFinite(bm) ? bm : 0
    if (af !== bf) return bf - af
    return a.title.localeCompare(b.title, 'zh-CN')
  })
  return out
}

export interface PublicProductCard {
  key: string
  name: string
  category: string
  summary: string
  cover: string
  href: string
  priceText: string
  priceKind: 'price' | 'consult' | 'none'
  tags: string[]
}

export function sanitizePublicProducts(rawItems: unknown, limit = 100): PublicProductCard[] {
  if (!Array.isArray(rawItems)) return []
  const out: PublicProductCard[] = []
  rawItems.slice(0, limit).forEach((raw, idx) => {
    if (!raw || typeof raw !== 'object') return
    const r = raw as Record<string, unknown>
    const status = str(r.status, 20).toLowerCase()
    if (['archived', 'off_shelf', 'offline', 'disabled', '下架', '停用'].includes(status) || r.active === false || r.published === false) return
    const name = str(r.name, 120) || str(r.title, 120)
    if (!name) return
    const fp = formatPriceMode(r)
    const tagsRaw = Array.isArray(r.tags) ? r.tags : []
    out.push({
      key: str(r.id, 64) || str(r.slug, 64) || `p-${idx}`,
      name,
      category: str(r.category, 60) || '软件产品',
      summary: str(r.summary, 400) || str(r.description, 400) || str(r.subtitle, 400),
      cover: safeImageSrc(r.cover || r.image),
      href: safeHref(r.href || r.path || (str(r.slug) ? `/products/${encodeURIComponent(str(r.slug))}` : '')),
      priceText: fp.text,
      priceKind: fp.kind,
      tags: tagsRaw.map((t) => str(t, 30)).filter(Boolean).slice(0, 5),
    })
  })
  return out
}
