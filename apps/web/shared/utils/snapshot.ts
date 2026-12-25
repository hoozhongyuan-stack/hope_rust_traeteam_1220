// 装修快照解析、站点外观、portal_policy 与活动窗口（REQ-01-1.2/1.3/1.4/1.5/1.8）
import type {
  CmsBlock,
  CmsBlockInput,
  NavItem,
  PortalPolicy,
  PublicContacts,
  PublicUiCode,
  RenderData,
  SiteChrome,
  Terminal,
} from '../types/cms'
import { safeHref, safeImageSrc, stripHtml } from './html'

export const CHROME_COMPONENTS = new Set(['site_header', 'header', 'navbar', 'nav', 'site_footer', 'footer'])
const HEADER_COMPONENTS = new Set(['site_header', 'header', 'navbar', 'nav'])
const FOOTER_COMPONENTS = new Set(['site_footer', 'footer'])
export const PUBLIC_UI_CODES: PublicUiCode[] = [
  'UI-01-01', 'UI-01-02', 'UI-01-03', 'UI-01-04', 'UI-01-05', 'UI-01-06',
  'UI-01-07', 'UI-01-08', 'UI-01-09', 'UI-01-10', 'UI-01-11', 'UI-01-12',
]
const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null && !Array.isArray(v)
}

export function str(v: unknown, maxLen = 2000): string {
  if (typeof v === 'string') return v.slice(0, maxLen)
  if (typeof v === 'number' && Number.isFinite(v)) return String(v)
  return ''
}

export function normalizeBlocks(input: unknown, terminal: Terminal = 'pc'): CmsBlock[] {
  if (!Array.isArray(input)) return []
  const out: CmsBlock[] = []
  for (const raw of input as CmsBlockInput[]) {
    if (!isRecord(raw)) continue
    const component = str(raw.component, 64).trim() || str(raw.code, 64).trim()
    if (!component) continue
    const baseProps: Record<string, unknown> = isRecord(raw.props) ? { ...raw.props } : {}
    if (terminal === 'h5' && isRecord(baseProps.h5)) Object.assign(baseProps, baseProps.h5)
    if (terminal === 'h5' && isRecord(baseProps.h5Props)) Object.assign(baseProps, baseProps.h5Props)
    if (terminal === 'h5' && isRecord(baseProps.mobile)) Object.assign(baseProps, baseProps.mobile)
    if (terminal === 'pc' && isRecord(baseProps.pc)) Object.assign(baseProps, baseProps.pc)
    delete baseProps.h5
    delete baseProps.h5Props
    delete baseProps.pc
    delete baseProps.mobile

    if (baseProps.hidden === true || baseProps.visible === false || baseProps.enabled === false) continue
    const terminals = baseProps.terminals ?? baseProps.devices
    if (Array.isArray(terminals) && terminals.length > 0 && !terminals.includes(terminal)) continue
    const hideOn = baseProps.hideOn ?? baseProps.hide_on
    if (Array.isArray(hideOn) && hideOn.includes(terminal)) continue

    const revision = typeof raw.revision === 'number' && Number.isInteger(raw.revision) ? raw.revision : 1
    const block: CmsBlock = { component, revision, props: baseProps }
    if (!isMeaningfulBlock(block)) continue
    out.push(block)
  }
  return out
}

export function isMeaningfulBlock(block: CmsBlock): boolean {
  const p = block.props
  const listKey = ['items', 'products', 'cases', 'articles', 'list', 'faqs', 'features'].find((k) => Array.isArray(p[k]))
  if (
    listKey &&
    ['product_list', 'case_list', 'news_list', 'article_list', 'faq', 'features', 'feature_grid'].includes(block.component) &&
    (p[listKey] as unknown[]).length === 0
  ) {
    return Boolean(str(p.title) || str(p.text) || str(p.subtitle))
  }
  if (block.component === 'rich' || block.component === 'rich_text') {
    const text = str(p.html) || str(p.text) || str(p.content)
    if (!stripHtml(text) && !str(p.title)) return false
  }
  return true
}

export function isChromeBlock(component: string): boolean {
  return CHROME_COMPONENTS.has(component)
}

function parseNavItems(raw: unknown, policy: PortalPolicy, depth = 0): NavItem[] {
  if (!Array.isArray(raw) || depth > 3) return []
  const out: NavItem[] = []
  for (const item of raw) {
    if (!isRecord(item) || item.enabled === false || item.hidden === true) continue
    const label = str(item.label) || str(item.title) || str(item.name)
    if (!label || label.length > 80) continue
    const key = str(item.key) || str(item.id)
    const portalKey = str(item.portal_key) || str(item.portalKey)
    const menuKey = portalKey || key
    if (menuKey && policy.menus && policy.menus[menuKey] === false) continue
    const hrefRaw = item.href ?? item.path ?? item.url ?? item.to
    const href = safeHref(hrefRaw)
    const children = parseNavItems(item.children, policy, depth + 1)
    if (!href && children.length === 0) continue
    out.push({
      key: key || undefined,
      label,
      href: href || '#',
      external: /^https?:\/\//i.test(href),
      portalKey: portalKey || undefined,
      children,
    })
  }
  return out
}

function findBlock(blocks: CmsBlock[], set: Set<string>): CmsBlock | undefined {
  return blocks.find((b) => set.has(b.component))
}

function extractPortalPolicyFromProps(props: Record<string, unknown> | undefined): Record<string, unknown> | undefined {
  if (!props) return undefined
  if (isRecord(props.portal_policy)) return props.portal_policy
  if ('enabled' in props && ('registration' in props || 'review' in props) && 'menus' in props) return props
  return undefined
}

export function resolvePortalPolicy(render: RenderData, blocks: CmsBlock[]): PortalPolicy {
  const sources: Array<Record<string, unknown> | undefined> = [
    isRecord(render.seo?.portal_policy) ? (render.seo.portal_policy as Record<string, unknown>) : undefined,
  ]
  for (const b of blocks) {
    if (b.component === 'portal_entry' || HEADER_COMPONENTS.has(b.component) || FOOTER_COMPONENTS.has(b.component)) {
      sources.push(extractPortalPolicyFromProps(b.props) || (b.component === 'portal_entry' ? b.props : undefined))
    }
  }
  const merged: Record<string, unknown> = {}
  for (const s of sources) if (s) Object.assign(merged, s)

  const menus: Record<string, boolean> = {}
  if (isRecord(merged.menus)) {
    for (const [k, v] of Object.entries(merged.menus)) {
      if (typeof v === 'boolean' && k.length <= 64) menus[k] = v
    }
  }
  return {
    enabled: typeof merged.enabled === 'boolean' ? merged.enabled : true,
    registration: typeof merged.registration === 'boolean' ? merged.registration : false,
    review: typeof merged.review === 'boolean' ? merged.review : true,
    menus: Object.keys(menus).length ? menus : undefined,
  }
}

function normalizePhones(raw: unknown): string[] {
  const list = Array.isArray(raw) ? raw : raw != null ? [raw] : []
  return list
    .map((v) => str(v, 60).trim())
    .filter((v) => v && /^[0-9+()\-\s]{5,40}$/.test(v))
    .slice(0, 10)
}

export function normalizeContacts(raw: unknown): PublicContacts {
  const obj = isRecord(raw) ? raw : {}
  const emailsRaw = obj.emails ?? obj.email
  const addrRaw = obj.addresses ?? obj.address
  const emails = (Array.isArray(emailsRaw) ? emailsRaw : emailsRaw != null ? [emailsRaw] : [])
    .map((v) => str(v, 120).trim())
    .filter((v) => v.includes('@') && !v.includes(' ') && v.length <= 254)
    .slice(0, 10)
  const addresses = (Array.isArray(addrRaw) ? addrRaw : addrRaw != null ? [addrRaw] : [])
    .map((v) => str(v, 200).trim())
    .filter(Boolean)
    .slice(0, 10)
  return {
    phones: normalizePhones(obj.phones ?? obj.phone ?? obj.telephone),
    emails,
    addresses,
    wechat: str(obj.wechat, 64) || undefined,
    workWechat: str(obj.work_wechat, 64) || str(obj.workWechat, 64) || undefined,
    icp: str(obj.icp, 80) || undefined,
  }
}

export function collectFormIds(blocks: CmsBlock[]): string[] {
  const found = new Set<string>()
  let visited = 0
  const visit = (value: unknown, depth: number) => {
    if (depth > 6 || visited >= 500 || found.size >= 50) return
    visited++
    if (Array.isArray(value)) {
      for (const item of value.slice(0, 100)) visit(item, depth + 1)
      return
    }
    if (isRecord(value)) {
      for (const [k, v] of Object.entries(value)) {
        if (k === 'form_id' || k === 'formId') {
          if (typeof v === 'string' && UUID_RE.test(v.trim())) found.add(v.trim().toLowerCase())
        } else if (k === 'form_ids' || k === 'forms') {
          if (Array.isArray(v)) {
            for (const item of v) if (typeof item === 'string' && UUID_RE.test(item.trim())) found.add(item.trim().toLowerCase())
          }
        } else {
          visit(v, depth + 1)
        }
      }
    }
  }
  for (const b of blocks) visit(b.props, 0)
  return [...found]
}

export function extractSiteChrome(
  render: RenderData,
  host: string,
  terminal: Terminal = 'pc',
  homeFallback?: RenderData | null,
): SiteChrome {
  const blocks = normalizeBlocks(render.blocks, terminal)
  const homeBlocks = homeFallback ? normalizeBlocks(homeFallback.blocks, terminal) : []
  const header = findBlock(blocks, HEADER_COMPONENTS) || findBlock(homeBlocks, HEADER_COMPONENTS)
  const footer = findBlock(blocks, FOOTER_COMPONENTS) || findBlock(homeBlocks, FOOTER_COMPONENTS)
  const portalPolicy = resolvePortalPolicy(render, blocks)
  if (homeFallback && !extractPortalPolicyFromProps(header?.props) && !render.seo.portal_policy) {
    // 若当前页无 portal_policy 声明但全局页头页脚来自同一已发布首页，沿用同一站点的已发布声明
    const fromHome = resolvePortalPolicy(homeFallback, homeBlocks)
    if (isRecord(homeFallback.seo?.portal_policy) || homeBlocks.some((b) => b.component === 'portal_entry' || extractPortalPolicyFromProps(b.props))) {
      Object.assign(portalPolicy, fromHome)
    }
  }

  const hp = header?.props || {}
  const fp = footer?.props || {}
  const seo = render.seo || {}
  const homeSeo = homeFallback?.seo || {}
  const brandName =
    str(seo.brand, 80) ||
    str(seo.site_name, 80) ||
    str(hp.brandName, 80) ||
    str(hp.site_name, 80) ||
    (typeof hp.brand === 'string' ? str(hp.brand, 80) : '') ||
    str(homeSeo.brand, 80) ||
    str(homeSeo.site_name, 80) ||
    str(fp.brandName, 80) ||
    str(fp.company, 80) ||
    host

  const rawNav = hp.nav ?? hp.links ?? hp.menu ?? seo.nav ?? seo.links
  let nav = parseNavItems(rawNav, portalPolicy)
  if (nav.length === 0 && homeBlocks.length) {
    const homeHeader = findBlock(homeBlocks, HEADER_COMPONENTS)
    if (homeHeader) nav = parseNavItems(homeHeader.props.nav ?? homeHeader.props.links ?? homeHeader.props.menu, portalPolicy)
  }

  const logoUrl = safeImageSrc(hp.logo || hp.logo_url || hp.logoUrl || seo.logo)
  const themeRaw = seo.theme ?? hp.theme
  const theme = typeof themeRaw === 'string' && themeRaw ? themeRaw : '深蓝科技'
  const themeColors = isRecord(themeRaw)
    ? Object.fromEntries(Object.entries(themeRaw).filter(([, v]) => typeof v === 'string')) as Record<string, string>
    : isRecord(hp.themeColors) ? (hp.themeColors as Record<string, string>) : undefined

  const footerNav = parseNavItems(fp.links ?? fp.nav, portalPolicy)
  const mergedNav = [...nav]
  if (!mergedNav.length && footerNav.length) mergedNav.push(...footerNav)

  const contacts = normalizeContacts(footer?.props.contacts ?? seo.contacts ?? (homeFallback ? homeBlocks.find((b) => FOOTER_COMPONENTS.has(b.component))?.props.contacts : undefined))
  const icp = str(seo.icp, 80) || str(contacts.icp, 80) || str(fp.icp, 80) || str(homeSeo.icp, 80)
  const copyright = str(seo.copyright, 120) || str(fp.copyright, 120) || `© ${brandName} 版权所有`

  const formIds = new Set<string>([...collectFormIds(blocks), ...collectFormIds(homeBlocks)])

  const rawSites = Array.isArray(hp.sites) ? hp.sites : Array.isArray(seo.sites) ? seo.sites : []
  const sites: Array<{ label: string; url: string }> = []
  for (const s of rawSites.slice(0, 20)) {
    if (!isRecord(s)) continue
    const label = str(s.label || s.name, 60)
    const url = safeHref(s.url ?? s.href, { allowExternal: true, allowMailTel: false })
    if (label && url && !sites.some((x) => x.url === url)) sites.push({ label, url })
  }

  return {
    brandName,
    siteName: str(seo.site_name, 80) || brandName,
    logoUrl,
    theme,
    themeColors,
    sites,
    nav: mergedNav,
    contacts,
    icp,
    copyright,
    portalPolicy,
    consultEnabled: seo.consult_enabled !== false && hp.consult_enabled !== false,
    formIds: [...formIds],
  }
}

export function classifyUiPage(path: string, render: RenderData): PublicUiCode {
  let explicit = str(render.seo?.ui_code, 20)
  if (!explicit) {
    for (const b of normalizeBlocks(render.blocks)) {
      const code = str(b.props.ui_code, 20)
      if (code) { explicit = code; break }
    }
  }
  if (PUBLIC_UI_CODES.includes(explicit as PublicUiCode)) return explicit as PublicUiCode

  const p = (path.split('?')[0] || '/').replace(/\/+$/, '') || '/'
  const lp = p.toLowerCase()
  if (lp === '/') return 'UI-01-01'
  if (lp === '/products') return 'UI-01-02'
  if (lp.startsWith('/products/') || lp.startsWith('/product/')) return 'UI-01-03'
  if (lp === '/cases' || lp === '/solutions') return 'UI-01-04'
  if (lp.startsWith('/cases/') || lp.startsWith('/solutions/')) return 'UI-01-05'
  if (lp === '/news' || lp === '/articles' || lp === '/downloads') return 'UI-01-06'
  if (lp.startsWith('/news/') || lp.startsWith('/articles/')) return 'UI-01-07'
  if (lp === '/about' || lp === '/about-us' || lp === '/company') return 'UI-01-07'
  if (lp.startsWith('/lp/') || lp.startsWith('/landing/')) return 'UI-01-08'
  if (lp === '/search') return 'UI-01-09'
  if (['/contact', '/demo', '/trial', '/booking', '/consult'].includes(lp)) return 'UI-01-10'
  if (['/service', '/support', '/chat'].includes(lp)) return 'UI-01-11'
  if (lp === '/unavailable' || lp === '/maintenance') return 'UI-01-12'

  const blocks = normalizeBlocks(render.blocks)
  const seoKind = str(render.seo?.kind, 32)
  if (seoKind === 'landing' || seoKind === 'campaign') return 'UI-01-08'
  if (blocks.some((b) => b.component === 'form_block' && (b.props.campaign || b.props.campaign_id))) return 'UI-01-08'
  return 'UI-01-07'
}

export interface CampaignWindowResult {
  state: 'active' | 'not_started' | 'ended'
  startsAt?: string
  endsAt?: string
}

export function resolveCampaignWindow(props: Record<string, unknown>, serverNowIso: string): CampaignWindowResult {
  const campaign = isRecord(props.campaign) ? props.campaign : {}
  const startsRaw =
    str(campaign.starts_at) || str(campaign.start_at) || str(props.starts_at) || str(props.start_at) || str(props.begin_at)
  const endsRaw =
    str(campaign.ends_at) || str(campaign.end_at) || str(props.ends_at) || str(props.end_at) || str(props.end_time)
  const startsAt = startsRaw || undefined
  const endsAt = endsRaw || undefined
  const status = str(campaign.status || props.campaign_status, 20).toLowerCase()
  const nowMs = Date.parse(serverNowIso)
  const startMs = startsAt ? Date.parse(startsAt) : NaN
  const endMs = endsAt ? Date.parse(endsAt) : NaN

  if (status === 'ended' || status === 'closed' || status === 'finished') return { state: 'ended', startsAt, endsAt }
  if (Number.isFinite(nowMs)) {
    if (Number.isFinite(endMs) && nowMs > endMs) return { state: 'ended', startsAt, endsAt }
    if (Number.isFinite(startMs) && nowMs < startMs) return { state: 'not_started', startsAt, endsAt }
  }
  if (status === 'planned' && !startsAt) return { state: 'not_started', startsAt, endsAt }
  return { state: 'active', startsAt, endsAt }
}

export function formatBeijing(iso: string | undefined): string {
  if (!iso) return ''
  const ms = Date.parse(iso)
  if (!Number.isFinite(ms)) return ''
  try {
    const parts = new Intl.DateTimeFormat('zh-CN', {
      timeZone: 'Asia/Shanghai',
      year: 'numeric',
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
    }).formatToParts(new Date(ms))
    const get = (t: string) => parts.find((p) => p.type === t)?.value || ''
    return `${get('year')}-${get('month')}-${get('day')} ${get('hour')}:${get('minute')}（UTC+8）`
  } catch {
    return iso
  }
}

// 下发到浏览器前（SSR HTML __NUXT_DATA__ 与客户端导航响应）的安全裁剪：
// 去除内部成本/底价/提成、隐藏/面议产品的数值价格、未授权客户实名与 Logo、按 portal_policy 关闭的菜单项；
// chromeOnly=true 时仅保留页头页脚全局区块（防止 404/子页 HTML 源码夹带首页正文）。
const DROP_INTERNAL_KEYS = new Set([
  'cost', 'cost_price', 'bottom_price', 'floor_price', 'internal_price', 'deal_price', 'internal_note', 'internal_notes',
  'commission', 'commission_rate', 'approval_opinion', 'credit_code', 'tax_no', 'bank_account',
  'owner_id', 'employee_id', 'lead_id', 'customer_id', 'crm_lead_id', 'approval_id', 'creator_id',
  '成本', '底价', '成交价', '提成', '内部备注',
])
const PRIVATE_PRICE_MODES = new Set(['hidden', 'hide', '隐藏', 'negotiate', 'negotiated', '面议', 'consult'])
const CASE_PRIVATE_KEYS = ['customer_name', 'client', 'customer_logo', 'logo', 'contact_phone', 'contact_mobile', 'private_contact']

function cleanPropsForPublic(value: unknown, policy: PortalPolicy, depth: number, keyHint = ''): unknown {
  if (depth > 8) return null
  if (Array.isArray(value)) {
    if (keyHint === 'nav' || keyHint === 'links' || keyHint === 'menu') {
      const out: unknown[] = []
      for (const item of value) {
        if (!isRecord(item)) continue
        if (item.enabled === false || item.hidden === true) continue
        const mk = str(item.portal_key) || str(item.portalKey) || str(item.key)
        if (mk && policy.menus && policy.menus[mk] === false) continue
        out.push(cleanPropsForPublic(item, policy, depth + 1, keyHint))
      }
      return out
    }
    return value.map((v) => cleanPropsForPublic(v, policy, depth + 1, ''))
  }
  if (!isRecord(value)) return value

  const out: Record<string, unknown> = {}
  const priceMode = str(value.price_mode || value.priceMode).toLowerCase()
  const isNonPublicPrice = PRIVATE_PRICE_MODES.has(priceMode)
  const explicitlyAuthorized = value.public_authorized === true || value.authorized === true || value.publicAuthorized === true
  const isPrivateCase = !explicitlyAuthorized || value.anonymized === true

  for (const [k, v] of Object.entries(value)) {
    const lk = k.toLowerCase()
    if (DROP_INTERNAL_KEYS.has(lk) || DROP_INTERNAL_KEYS.has(k)) continue
    if (isNonPublicPrice && (lk === 'public_price' || lk === 'price' || lk === 'start_price' || lk === 'price_text')) continue
    if (isPrivateCase && CASE_PRIVATE_KEYS.includes(lk) && ('industry' in value || 'customer_name' in value || 'anonymized' in value || keyHint === 'case_list')) continue
    out[k] = cleanPropsForPublic(v, policy, depth + 1, lk)
  }
  return out
}

export function sanitizeRenderForTransport(render: RenderData, policy?: PortalPolicy, chromeOnly = false): RenderData {
  const resolvedPolicy = policy || resolvePortalPolicy(render, normalizeBlocks(render.blocks))
  const rawBlocks = Array.isArray(render.blocks) ? render.blocks : []
  const blocks: Array<Record<string, unknown>> = []
  for (const raw of rawBlocks) {
    if (!isRecord(raw)) continue
    const comp = str(raw.component, 64) || str(raw.code, 64)
    if (!comp) continue
    if (chromeOnly && !CHROME_COMPONENTS.has(comp) && comp !== 'portal_entry') continue
    const cleaned = cleanPropsForPublic(isRecord(raw.props) ? raw.props : {}, resolvedPolicy, 0)
    blocks.push({ code: comp, revision: typeof raw.revision === 'number' ? raw.revision : 1, props: cleaned })
  }
  return { release_id: render.release_id, title: render.title, blocks, seo: { ...render.seo } }
}

export function blockAnchorId(title: string, idx: number): string {
  const slug = title.replace(/[^\p{L}\p{N}]+/gu, '-').replace(/^-+|-+$/g, '').slice(0, 40)
  return `sec-${idx}${slug ? '-' + slug : ''}`
}

export function blockTextExcerpt(blocks: CmsBlock[], maxLen = 200): string {
  for (const b of blocks) {
    const p = b.props
    const t = str(p.excerpt, maxLen) || str(p.summary, maxLen) || str(p.description, maxLen)
    if (t) return t.slice(0, maxLen)
    if (b.component === 'rich') {
      const text = stripHtml(str(p.html) || str(p.text) || str(p.content))
      if (text) return text.slice(0, maxLen)
    }
  }
  return ''
}
