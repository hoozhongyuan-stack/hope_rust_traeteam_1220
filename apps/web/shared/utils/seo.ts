// REQ-01-1.9 / UI-01-01~12：SEO 字段优先级、规范地址、robots、分享卡与结构化数据
import type { PublicUiCode, RenderData, SiteChrome } from '../types/cms'
import { safeHref, safeImageSrc, safeJsonLd, stripHtml } from './html'
import { blockTextExcerpt, normalizeBlocks, str } from './snapshot'

export interface BreadcrumbItem {
  label: string
  href: string
}

export interface HeadDescriptor {
  title: string
  meta: Array<{ name?: string; property?: string; content: string }>
  link: Array<{ rel: string; href: string }>
  script: Array<{ type: string; 'data-seo-jsonld'?: string; innerHTML: string }>
}

export function absoluteUrl(origin: string, url: string): string {
  if (/^https?:\/\//i.test(url)) return url
  if (url.startsWith('/')) return `${origin.replace(/\/$/, '')}${url}`
  return url
}

export function buildBreadcrumbs(path: string, title: string): BreadcrumbItem[] {
  const clean = (path.split('?')[0] || '/').replace(/\/+$/, '') || '/'
  if (clean === '/') return []
  const seg = clean.slice(1).split('/')
  const crumbs: BreadcrumbItem[] = [{ label: '首页', href: '/' }]
  if (seg.length > 1) {
    const sectionMap: Record<string, string> = {
      products: '产品中心',
      product: '产品中心',
      cases: '行业方案与案例',
      solutions: '解决方案',
      news: '新闻动态',
      articles: '新闻资讯',
      downloads: '资料下载',
      lp: '活动专题',
    }
    const first = seg[0]!.toLowerCase()
    crumbs.push({
      label: sectionMap[first] || seg[0]!,
      href: `/${seg[0]}`,
    })
  }
  crumbs.push({ label: title || '详情', href: clean })
  return crumbs
}

export function resolveRobots(seoRobots: unknown, indexable: unknown, isPublicOk: boolean): string {
  if (!isPublicOk) return 'noindex, nofollow, noarchive'
  if (indexable === false) return 'noindex, nofollow'
  if (typeof seoRobots === 'string' && seoRobots.length <= 80 && /^[a-zA-Z0-9,\s_-]+$/.test(seoRobots.trim())) {
    return seoRobots.trim() || 'index,follow'
  }
  return 'index,follow'
}

export function resolveCanonical(origin: string, path: string, seoCanonical: unknown): string {
  const cleanPath = (path.split('?')[0] || '/')
  const fallback = `${origin.replace(/\/$/, '')}${cleanPath === '/' ? '/' : cleanPath.replace(/\/+$/, '')}`
  if (typeof seoCanonical !== 'string' || !seoCanonical.trim() || seoCanonical.length > 2048) return fallback
  const candidate = seoCanonical.trim()
  if (candidate.startsWith('/')) {
    const safe = safeHref(candidate, { allowExternal: false, allowHash: false, allowMailTel: false })
    return safe ? `${origin.replace(/\/$/, '')}${safe}` : fallback
  }
  const safe = safeHref(candidate, { allowExternal: true, allowHash: false, allowMailTel: false })
  return safe && /^https?:\/\//i.test(safe) ? safe : fallback
}

export function buildHeadDescriptor(input: {
  render?: RenderData | null
  host: string
  path: string
  origin: string
  uiCode: PublicUiCode
  status: 'ok' | 'site_unavailable' | 'page_unavailable' | 'upstream_error'
  chrome?: SiteChrome | null
}): HeadDescriptor {
  const { render, host, path, origin, uiCode, status, chrome } = input
  const seo = render?.seo || {}
  const isOk = status === 'ok' && Boolean(render)
  const isBrandSafe = isOk || status === 'page_unavailable'
  const brand = isBrandSafe ? (chrome?.brandName || str(seo.brand, 80) || host) : '站点访问提示'

  let rawTitle = str(seo.title, 200) || str(render?.title, 200)
  const statusTitleMap: Record<string, string> = {
    site_unavailable: '站点暂未开放访问',
    page_unavailable: '页面不存在或已下架',
    upstream_error: '服务暂时不可用',
  }
  if (!isOk) rawTitle = statusTitleMap[status] || '页面不可用'
  const title = rawTitle && rawTitle !== brand ? `${rawTitle} - ${brand}` : rawTitle || brand

  const blocks = render && isBrandSafe ? normalizeBlocks(render.blocks) : []
  const description =
    (isBrandSafe ? str(seo.description, 500) : '') ||
    blockTextExcerpt(blocks, 200) ||
    (isOk ? `${brand}官方网站，提供软件产品、行业方案、新闻资讯与在线咨询。` : '当前页面暂时无法访问，请稍后重试或通过公开联系渠道与我们联系。')

  const canonical = resolveCanonical(origin, path, isOk ? seo.canonical : undefined)
  const robots = resolveRobots(isOk ? seo.robots : undefined, isOk ? seo.indexable : false, isOk)
  const shareTitle = (str(seo.share_title, 120) || str(seo.og_title, 120) || title).slice(0, 120)
  const shareDesc = (str(seo.share_description, 200) || str(seo.og_description, 200) || description).slice(0, 200)
  const rawImage = str(seo.share_image, 512) || str(seo.og_image, 512) || str(seo.default_share_image, 512)
  const safeImg = isBrandSafe ? safeImageSrc(rawImage) : ''
  const shareImage = safeImg ? absoluteUrl(origin, safeImg) : ''

  const ogType = uiCode === 'UI-01-07' || uiCode === 'UI-01-06' ? 'article' : 'website'
  const meta: Array<{ name?: string; property?: string; content: string }> = [
    { name: 'description', content: description },
    { name: 'robots', content: robots },
    { property: 'og:type', content: ogType },
    { property: 'og:site_name', content: brand },
    { property: 'og:title', content: shareTitle },
    { property: 'og:description', content: shareDesc },
    { property: 'og:url', content: canonical },
    { property: 'og:locale', content: 'zh_CN' },
    { name: 'twitter:card', content: shareImage ? 'summary_large_image' : 'summary' },
    { name: 'twitter:title', content: shareTitle },
    { name: 'twitter:description', content: shareDesc },
    { name: 'ui-code', content: uiCode },
  ]
  if (render?.release_id && isOk) meta.push({ name: 'x-cms-release', content: render.release_id })
  if (typeof seo.keywords === 'string' && seo.keywords.trim()) {
    meta.push({ name: 'keywords', content: seo.keywords.slice(0, 200) })
  }
  if (shareImage) {
    meta.push({ property: 'og:image', content: shareImage }, { property: 'og:image:alt', content: shareTitle }, { name: 'twitter:image', content: shareImage })
  }

  const graph: Array<Record<string, unknown>> = []
  if (isBrandSafe) {
    const org: Record<string, unknown> = {
      '@type': 'Organization',
      '@id': `${origin}/#organization`,
      name: brand,
      url: origin,
    }
    if (chrome?.contacts.phones.length) {
      org.contactPoint = chrome.contacts.phones.slice(0, 3).map((tel) => ({
        '@type': 'ContactPoint',
        telephone: tel.replace(/\s+/g, ''),
        contactType: 'sales',
        areaServed: 'CN',
        availableLanguage: ['zh-CN'],
      }))
    }
    graph.push(org)
    if (uiCode === 'UI-01-01') {
      graph.push({ '@type': 'WebSite', name: chrome?.siteName || brand, url: origin, inLanguage: 'zh-CN' })
    }
    if (uiCode === 'UI-01-03' && isOk) {
      const productBlock = blocks.find((b) => ['product_list', 'product_detail', 'hero'].includes(b.component))
      const products = Array.isArray(productBlock?.props.items) ? productBlock?.props.items : Array.isArray(productBlock?.props.products) ? productBlock?.props.products : null
      const firstItem = products && products[0] && typeof products[0] === 'object' ? (products[0] as Record<string, unknown>) : productBlock?.props || {}
      const productNode: Record<string, unknown> = {
        '@type': 'Product',
        name: str(firstItem.name, 120) || str(firstItem.title, 120) || render?.title || title,
        description: str(firstItem.summary, 500) || description,
        url: canonical,
      }
      // 仅公开定价模式输出公开价格；面议/隐藏绝不输出任何价格字段
      const pm = str(firstItem.price_mode, 24).toLowerCase()
      const price = str(firstItem.public_price, 32) || str(firstItem.price, 32)
      if (['public', 'public_price', 'fixed', '公开定价', 'from', 'starting_at', '起售价'].includes(pm) && /^\d+(\.\d{1,2})?$/.test(price)) {
        productNode.offers = {
          '@type': 'Offer',
          priceCurrency: 'CNY',
          price,
          url: canonical,
        }
      }
      graph.push(productNode)
    }
    if (uiCode === 'UI-01-07' && isOk) {
      const author = str(seo.author, 80) || brand
      const article: Record<string, unknown> = {
        '@type': 'Article',
        headline: str(seo.title, 200) || str(render?.title, 200) || title,
        description: stripHtml(description).slice(0, 200),
        inLanguage: 'zh-CN',
        author: { '@type': 'Organization', name: author },
        mainEntityOfPage: canonical,
      }
      const publishedAt = str(seo.published_at, 40) || str(seo.date, 40)
      if (publishedAt && Number.isFinite(Date.parse(publishedAt))) article.datePublished = publishedAt
      graph.push(article)
    }
    const crumbs = buildBreadcrumbs(path, str(render?.title, 200) || title)
    if (crumbs.length > 1 && isOk) {
      graph.push({
        '@type': 'BreadcrumbList',
        itemListElement: crumbs.map((c, i) => ({
          '@type': 'ListItem',
          position: i + 1,
          name: c.label,
          item: absoluteUrl(origin, c.href),
        })),
      })
    }
  }

  const script: HeadDescriptor['script'] = graph.length
    ? [{ type: 'application/ld+json', 'data-seo-jsonld': '1', innerHTML: safeJsonLd({ '@context': 'https://schema.org', '@graph': graph }) }]
    : []

  return {
    title,
    meta,
    link: [{ rel: 'canonical', href: canonical }],
    script,
  }
}
