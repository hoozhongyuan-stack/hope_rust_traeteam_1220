import { describe, expect, it } from 'vitest'
import { extractServerFieldErrors, mergePreservedValues, normalizeFormFields, buildPayload, safeReferrer, validateFormValues } from '../../shared/utils/form'
import { absoluteUrl, buildBreadcrumbs, buildHeadDescriptor, resolveCanonical } from '../../shared/utils/seo'
import { blockTextExcerpt, classifyUiPage, collectFormIds, extractSiteChrome, normalizeBlocks, resolveCampaignWindow, resolvePortalPolicy, str } from '../../shared/utils/snapshot'
import type { RenderData } from '../../shared/types/cms'

// 覆盖核心业务边界分支（字段、SEO、快照异常输入）
describe('表单异常输入与边界分支', () => {
  it('normalizeFormFields 处理非对象项、数字选项、对象选项与非法键', () => {
    const fields = normalizeFormFields([
      null,
      'bad',
      { key: '__proto__', type: 'text' },
      { key: 'constructor', type: 'text' },
      { key: 'k'.repeat(65), type: 'text' },
      { key: 'dup', type: 'text' },
      { key: 'dup', type: 'email' },
      { key: 'opts', type: 'select', options: [1, '', { value: 'v1', label: '选项1' }, { label: '仅标签' }, {}] },
      { key: 'emptytype', type: '' },
      { key: 'lbl', label: '自定义标签', type: 123 },
    ])
    expect(fields).toHaveLength(4)
    expect(fields.find((f) => f.key === 'opts')!.options.map((o) => o.value)).toEqual(['1', 'v1', '仅标签'])
    expect(fields.find((f) => f.key === 'lbl')!.type).toBe('text')
    expect(fields.find((f) => f.key === 'emptytype')!.type).toBe('text')
  })

  it('validateFormValues 覆盖日期、预算、无选项 checkbox 分支', () => {
    const fields = normalizeFormFields([
      { key: 'date', type: 'date', required: true },
      { key: 'budget', type: 'text', required: false },
      { key: 'agree', type: 'checkbox', required: false },
    ])
    const errs = validateFormValues(fields, { date: '2026/01/05', budget: 'abc' }, true)
    expect(errs.date).toContain('日期')
    expect(errs.budget).toContain('预算')
    const ok = validateFormValues(fields, { date: '2026-01-05', budget: '100.50', agree: true }, true)
    expect(ok).toEqual({})
    expect(buildPayload(fields, { date: '2026-01-05', agree: true })).toEqual({ date: '2026-01-05', agree: 'true' })
    expect(buildPayload(fields, { date: '2026-01-05', agree: false })).toEqual({ date: '2026-01-05' })
    // 数字输入转字符串
    const numField = normalizeFormFields([{ key: 'num', type: 'number', required: true }])
    expect(buildPayload(numField, { num: 42 })).toEqual({ num: '42' })
    expect(validateFormValues(numField, { num: 42 }, true)).toEqual({})
  })

  it('safeReferrer 与 extractServerFieldErrors 非标准输入保护', () => {
    expect(safeReferrer('javascript:alert(1)')).toBe('直接访问')
    expect(safeReferrer('not a url')).toBe('直接访问')
    expect(safeReferrer('')).toBe('直接访问')
    expect(extractServerFieldErrors(null)).toEqual([])
    expect(extractServerFieldErrors({ errors: 'not-array' })).toEqual([])
    expect(
      extractServerFieldErrors({ errors: [null, 'x', { field: 'a', message: 'err1', row: 2 }, { field: 1 }] }),
    ).toEqual([{ field: 'a', message: 'err1', row: 2 }, { field: 'payload', message: '字段校验未通过', row: undefined }])
  })

  it('mergePreservedValues 多选数组过滤与 consent 保留', () => {
    const fields = normalizeFormFields([
      { key: 'tags', type: 'checkbox', options: ['a', 'b'] },
      { key: 'emptyArr', type: 'checkbox', options: ['a'] },
      { key: 'privacy', type: 'consent' },
    ])
    const merged = mergePreservedValues({ tags: ['a', 'z'], emptyArr: ['z'], privacy: true, skipMe: null }, fields)
    expect(merged).toEqual({ tags: ['a'], privacy: true })
  })
})

describe('SEO 分支与面包屑', () => {
  it('absoluteUrl 与 buildBreadcrumbs 路径规则', () => {
    expect(absoluteUrl('https://a.example.test/', '/img.png')).toBe('https://a.example.test/img.png')
    expect(absoluteUrl('https://a.example.test', 'plain')).toBe('plain')
    expect(buildBreadcrumbs('/', '首页')).toEqual([])
    expect(buildBreadcrumbs('/about', '关于我们')).toHaveLength(2)
    expect(buildBreadcrumbs('/products/crm', 'CRM')).toEqual([
      { label: '首页', href: '/' },
      { label: '产品中心', href: '/products' },
      { label: 'CRM', href: '/products/crm' },
    ])
  })

  it('canonical 外部绝对地址与非 / 开头相对路径回退', () => {
    expect(resolveCanonical('https://a.example.test', '/p', 'https://main.example.test/canonical')).toBe('https://main.example.test/canonical')
    expect(resolveCanonical('https://a.example.test', '/p', 'javascript:x')).toBe('https://a.example.test/p')
    expect(resolveCanonical('https://a.example.test', '/p', 'ftp://x')).toBe('https://a.example.test/p')
  })

  it('Article JSON-LD 与 Organization contactPoint 生成及 og_description/og_image 回退', () => {
    const render: RenderData = {
      release_id: 'r',
      title: '企业新闻稿',
      blocks: [],
      seo: { og_description: 'OG摘要', og_image: '/og2.jpg', published_at: '2026-01-05T01:00:00Z', author: '品牌部' },
    }
    const h = buildHeadDescriptor({
      render,
      host: 'a.example.test',
      path: '/news/2026',
      origin: 'https://a.example.test',
      uiCode: 'UI-01-07',
      status: 'ok',
      chrome: {
        brandName: 'Alpha',
        siteName: 'Alpha',
        logoUrl: '',
        theme: '',
        sites: [],
        nav: [],
        contacts: { phones: ['010-12345678'], emails: [], addresses: [] },
        icp: '',
        copyright: '',
        portalPolicy: { enabled: true, registration: false, review: true },
        consultEnabled: true,
        formIds: [],
      },
    })
    expect(h.script[0].innerHTML).toContain('"@type":"Article"')
    expect(h.script[0].innerHTML).toContain('contactPoint')
    expect(h.script[0].innerHTML).toContain('"datePublished":"2026-01-05T01:00:00Z"')
    expect(h.meta.some((m) => m.property === 'og:image' && m.content === 'https://a.example.test/og2.jpg')).toBe(true)
    expect(h.meta.some((m) => m.property === 'og:description' && m.content === 'OG摘要')).toBe(true)

    const hBadDate = buildHeadDescriptor({
      render: { ...render, seo: { published_at: 'not-date' } },
      host: 'a.example.test', path: '/news/x', origin: 'https://a.example.test', uiCode: 'UI-01-07', status: 'ok',
    })
    expect(hBadDate.script[0].innerHTML).not.toContain('datePublished')
  })
})

describe('快照解析剩余边界分支', () => {
  it('str 类型转换、normalizeBlocks 空项过滤与多键覆盖', () => {
    expect(str(12)).toBe('12')
    expect(str(true)).toBe('')
    const blocks = normalizeBlocks([
      null,
      { component: '', code: '', props: {} },
      {
        code: 'hero',
        revision: 2.5,
        props: {
          title: 'PC原值',
          h5Props: { title: 'H5Props值' },
          hide_on: [],
          devices: ['pc', 'h5'],
        },
      },
      { component: 'hero', revision: 1, props: { title: '移动覆盖', mobile: { title: 'mobile键值' } } },
    ], 'h5')
    expect(blocks[0].revision).toBe(1) // 非整数 revision 默认 1
    expect(blocks[0].props.title).toBe('H5Props值')
    expect(blocks[1].props.title).toBe('mobile键值')

    const pcBlocks = normalizeBlocks([{ component: 'hero', revision: 1, props: { title: '原值', pc: { title: 'PC覆盖值' } } }], 'pc')
    expect(pcBlocks[0].props.title).toBe('PC覆盖值')
  })

  it('portal_entry 区块 props 直接作为 portal_policy 解析', () => {
    const p = resolvePortalPolicy(
      { release_id: 'r', title: 't', blocks: [], seo: {} },
      [{ component: 'portal_entry', revision: 1, props: { enabled: false, registration: true, review: false, menus: { quotes: true, bad: 'yes' } } }],
    )
    expect(p.enabled).toBe(false)
    expect(p.registration).toBe(true)
    expect(p.review).toBe(false)
    expect(p.menus).toEqual({ quotes: true })
  })

  it('collectFormIds 从 form_ids 数组提取并忽略普通文本', () => {
    const id = '11111111-1111-4111-8111-111111111111'
    const ids = collectFormIds([
      { component: 'rich', revision: 1, props: { text: id } }, // 非表单字段里的 UUID 不提取
      { component: 'form_block', revision: 1, props: { form_ids: [id], note: 'not-uuid' } },
    ])
    expect(ids).toEqual([id])
  })

  it('extractSiteChrome 主题色对象、consult 开关与页头主题色来源', () => {
    const render: RenderData = {
      release_id: 'r',
      title: 't',
      blocks: [
        { component: 'header', revision: 1, props: { logoUrl: '/logo.png', consult_enabled: false, themeColors: { accent: '#112233', bg: '#ffffff' } } },
        { component: 'site_footer', revision: 1, props: { contacts: { phones: ['010-11112222', 'invalid<script>'], emails: 'a@b.test', address: '北京' } } },
      ],
      seo: { site_name: '站点名', theme: { accent: '#445566' } },
    }
    const chrome = extractSiteChrome(render, 'a.example.test')
    expect(chrome.logoUrl).toBe('/logo.png')
    expect(chrome.consultEnabled).toBe(false)
    expect(chrome.siteName).toBe('站点名')
    expect(chrome.contacts.phones).toEqual(['010-11112222'])
    expect(chrome.contacts.emails).toEqual(['a@b.test'])
    expect(chrome.contacts.addresses).toEqual(['北京'])
    expect(chrome.themeColors).toBeDefined()
    expect(chrome.copyright).toContain('版权所有')
  })

  it('classifyUiPage 其余路径与 campaign 自动识别分支', () => {
    const r: RenderData = { release_id: 'r', title: 't', blocks: [], seo: {} }
    expect(classifyUiPage('/downloads', r)).toBe('UI-01-06')
    expect(classifyUiPage('/articles', r)).toBe('UI-01-06')
    expect(classifyUiPage('/solutions/mfg', r)).toBe('UI-01-05')
    expect(classifyUiPage('/product/x', r)).toBe('UI-01-03')
    for (const p of ['/demo', '/trial', '/booking', '/consult']) expect(classifyUiPage(p, r)).toBe('UI-01-10')
    for (const p of ['/support', '/chat']) expect(classifyUiPage(p, r)).toBe('UI-01-11')
    for (const p of ['/unavailable', '/maintenance']) expect(classifyUiPage(p, r)).toBe('UI-01-12')
    expect(classifyUiPage('/landingx', { ...r, seo: { kind: 'campaign' } })).toBe('UI-01-08')
    expect(classifyUiPage('/custom', { ...r, blocks: [{ component: 'form_block', revision: 1, props: { form_id: 'x', campaign_id: 'c' } }] })).toBe('UI-01-08')
    expect(classifyUiPage('/custom2', { ...r, blocks: [{ component: 'hero', revision: 1, props: { ui_code: 'UI-01-04' } }] })).toBe('UI-01-04')
  })

  it('resolveCampaignWindow 日期回退字段与 planned 状态分支', () => {
    const now = '2026-01-05T00:00:00Z'
    expect(resolveCampaignWindow({ status: 'planned' }, now).state).toBe('active')
    expect(resolveCampaignWindow({ campaign_status: 'planned' }, now).state).toBe('not_started')
    expect(resolveCampaignWindow({ start_at: '2026-02-01T00:00:00Z' }, now).state).toBe('not_started')
    expect(resolveCampaignWindow({ begin_at: '2026-01-01T00:00:00Z', end_at: '2026-01-10T00:00:00Z' }, now).state).toBe('active')
    expect(resolveCampaignWindow({ end_time: '2026-01-01T00:00:00Z' }, now).state).toBe('ended')
    expect(resolveCampaignWindow({}, now)).toEqual({ state: 'active', startsAt: undefined, endsAt: undefined })
  })

  it('blockTextExcerpt 优先级与空回退', () => {
    expect(blockTextExcerpt([{ component: 'rich', revision: 1, props: { summary: '摘要优先' } }])).toBe('摘要优先')
    expect(blockTextExcerpt([{ component: 'rich', revision: 1, props: { html: '<p>富文本摘要</p>' } }])).toBe('富文本摘要')
    expect(blockTextExcerpt([])).toBe('')
  })
})
