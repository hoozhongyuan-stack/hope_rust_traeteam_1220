// 契约类型：与 docs/TECH.md §12、API-01-001/003/004 及 crates/crm/src/cms.rs 对齐

export type Terminal = 'pc' | 'h5'

export type PublicUiCode =
  | 'UI-01-01'
  | 'UI-01-02'
  | 'UI-01-03'
  | 'UI-01-04'
  | 'UI-01-05'
  | 'UI-01-06'
  | 'UI-01-07'
  | 'UI-01-08'
  | 'UI-01-09'
  | 'UI-01-10'
  | 'UI-01-11'
  | 'UI-01-12'

export interface CmsBlockInput {
  component?: unknown
  code?: unknown
  revision?: unknown
  props?: unknown
}

export interface CmsBlock {
  component: string
  revision: number
  props: Record<string, unknown>
}

export interface SeoFields {
  title?: string
  description?: string
  keywords?: string
  canonical?: string
  robots?: string
  indexable?: boolean
  share_title?: string
  share_description?: string
  share_image?: string
  og_title?: string
  og_description?: string
  og_image?: string
  site_name?: string
  brand?: string
  icp?: string
  copyright?: string
  audience?: string
  portal_policy?: Partial<PortalPolicy>
  nav?: unknown
  links?: unknown
  theme?: string | Record<string, unknown>
  contacts?: unknown
  ui_code?: string
  sitemap_urls?: unknown
  [key: string]: unknown
}

export interface RenderData {
  release_id: string
  title: string
  blocks: CmsBlockInput[]
  seo: SeoFields
}

export interface PortalPolicy {
  enabled: boolean
  registration: boolean
  review: boolean
  menus?: Record<string, boolean>
}

export interface NavItem {
  key?: string
  label: string
  href: string
  external?: boolean
  portalKey?: string
  children: NavItem[]
}

export interface PublicContacts {
  phones: string[]
  emails: string[]
  addresses: string[]
  wechat?: string
  workWechat?: string
  icp?: string
}

export interface SiteChrome {
  brandName: string
  logoUrl: string
  siteName: string
  theme: string
  themeColors?: Record<string, string>
  sites: Array<{ label: string; url: string }>
  nav: NavItem[]
  contacts: PublicContacts
  icp: string
  copyright: string
  portalPolicy: PortalPolicy
  consultEnabled: boolean
  formIds: string[]
}

export type PageResolution =
  | { kind: 'ok'; host: string; path: string; terminal: Terminal; data: RenderData; serverDate?: string }
  | {
      kind: 'site_unavailable'
      host: string
      path: string
      terminal: Terminal
      httpStatus: number
      code: string
      message: string
    }
  | {
      kind: 'page_unavailable'
      host: string
      path: string
      terminal: Terminal
      httpStatus: number
      code: string
      message: string
      home?: RenderData
    }
  | {
      kind: 'upstream_error'
      host: string
      path: string
      terminal: Terminal
      httpStatus: number
      code: string
      message: string
    }

export type FormFieldType =
  | 'text'
  | 'textarea'
  | 'mobile'
  | 'phone'
  | 'email'
  | 'select'
  | 'checkbox'
  | 'radio'
  | 'consent'
  | string

export interface FormFieldOption {
  label: string
  value: string
}

export interface FormFieldDef {
  key: string
  type: FormFieldType
  required: boolean
  options: FormFieldOption[]
  label?: string
}

export interface PublicFormDefinition {
  revision: number
  fields: FormFieldDef[]
  consent?: string
}

export interface FieldErrorItem {
  field: string
  message: string
  row?: number
}

export type AttributionValue = string | number

export interface SubmitRequestBody {
  revision: number
  payload: Record<string, unknown>
  attribution?: Record<string, AttributionValue>
  consent: boolean
  challenge?: string
  page_path?: string
}

export interface PublicSubmitResult {
  receipt: string
  message: string
}

export interface SearchItem {
  title: string
  path: string
  excerpt: string
  kind?: string
}

export interface SearchResponse {
  items: SearchItem[]
  has_more: boolean
  next_cursor?: string | null
  upstreamAvailable: boolean
  sourceNote: string
}

export interface ChatMessage {
  seq: number
  sender: string
  text: string
  sent_at?: string
  client_id?: string
  pending?: boolean
  failed?: boolean
}

export interface PageRenderApiResponse {
  status: 'ok' | 'site_unavailable' | 'page_unavailable' | 'upstream_error'
  httpStatus: number
  code: string
  message: string
  host: string
  path: string
  terminal: Terminal
  origin: string
  serverTime: string
  render?: RenderData
  homeRender?: RenderData | null
  audienceRestricted?: boolean
  audienceAuthed?: boolean
}
