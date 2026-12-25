import { describe, expect, it } from 'vitest'
import type { RenderData } from '../../shared/types/cms'
import {
  classifyUiPage,
  collectFormIds,
  extractSiteChrome,
  formatBeijing,
  normalizeBlocks,
  resolveCampaignWindow,
  resolvePortalPolicy,
} from '../../shared/utils/snapshot'

// REQ-01-1.2/1.3/1.4/1.8：装修快照、双端覆盖、portal_policy、活动窗口
const FORM_A = '11111111-1111-4111-8111-111111111111'

function baseRender(overrides: Partial<RenderData> = {}): RenderData {
  return {
    release_id: 'rel-1',
    title: '品牌A站首页',
    blocks: [],
    seo: {},
    ...overrides,
  }
}

describe('装修快照解析（REQ-01-1.4 双端适配与组件安全）', () => {
  it('同时兼容后端 component 字段与文档 code 字段', () => {
    const blocks = normalizeBlocks([
      { component: 'hero', revision: 1, props: { title: '后端组件' } },
      { code: 'rich', revision: 2, props: { html: '<p>文档组件</p>' } },
    ])
    expect(blocks.map((b) => b.component)).toEqual(['hero', 'rich'])
  })

  it('H5 覆盖文案仅在 terminal=h5 生效，且支持按终端隐藏', () => {
    const layout = [
      { component: 'hero', revision: 1, props: { title: 'PC标题', h5: { title: 'H5专属标题' } } },
      { component: 'rich', revision: 1, props: { html: '<p>仅PC</p>', hideOn: ['h5'] } },
      { component: 'rich', revision: 1, props: { html: '<p>仅H5</p>', terminals: ['h5'] } },
      { component: 'rich', revision: 1, props: { html: '<p>隐藏块</p>', hidden: true } },
    ]
    const pcTitles = normalizeBlocks(layout, 'pc')
    const h5Titles = normalizeBlocks(layout, 'h5')
    expect(pcTitles[0].props.title).toBe('PC标题')
    expect(pcTitles).toHaveLength(2)
    expect(h5Titles[0].props.title).toBe('H5专属标题')
    expect(h5Titles).toHaveLength(2)
  })

  it('空数据列表与空富文本不渲染空容器骨架，但保留有标题区块', () => {
    const blocks = normalizeBlocks([
      { component: 'product_list', revision: 1, props: { items: [] } },
      { component: 'rich', revision: 1, props: { html: '   ' } },
      { component: 'case_list', revision: 1, props: { cases: [], title: '客户见证' } },
    ])
    expect(blocks).toHaveLength(1)
    expect(blocks[0].props.title).toBe('客户见证')
  })

  it('collectFormIds 从页面已发布区块提取表单 ID 供归属核验', () => {
    const ids = collectFormIds([
      { component: 'form_block', revision: 1, props: { form_id: FORM_A } },
      { component: 'hero', revision: 1, props: { title: 'x', formId: FORM_A } },
    ])
    expect(ids).toEqual([FORM_A])
  })
})

describe('portal_policy 与全局页头页脚（REQ-01-1.11、DIFF-D-02）', () => {
  it('按 portal_policy.enabled / registration 控制客户入口，未声明时默认常显客户登录', () => {
    const p1 = resolvePortalPolicy(baseRender(), [])
    expect(p1.enabled).toBe(true)
    expect(p1.registration).toBe(false)

    const p2 = resolvePortalPolicy(
      baseRender({
        seo: { portal_policy: { enabled: false, registration: true, review: true } },
      }),
      [],
    )
    expect(p2.enabled).toBe(false)
    expect(p2.registration).toBe(true)
  })

  it('支持 portal_policy.menus 显式菜单键关闭过滤，未声明键不误隐藏', () => {
    const chrome = extractSiteChrome(
      baseRender({
        blocks: [
          {
            component: 'site_header',
            revision: 1,
            props: {
              brand: 'Alpha品牌A站',
              portal_policy: { enabled: true, menus: { crm_entry: false } },
              nav: [
                { label: '首页', href: '/' },
                { label: 'CRM入口', href: '/portal/crm', portal_key: 'crm_entry' },
                { label: '普通页', href: '/news', key: 'news' },
                { label: '停用项', href: '/x', enabled: false },
              ],
            },
          },
        ],
      }),
      'a.example.test',
    )
    expect(chrome.brandName).toBe('Alpha品牌A站')
    expect(chrome.nav.map((n) => n.label)).toEqual(['首页', '普通页'])
  })

  it('非首页缺少页头页脚时回退到同站首页已发布全局组件，绝不跨站取内容', () => {
    const home = baseRender({
      blocks: [
        { component: 'site_header', revision: 1, props: { brand: 'Alpha品牌', nav: [{ label: '产品', href: '/products' }] } },
        { component: 'hero', revision: 1, props: { text: 'Alpha品牌专属首页宣传语' } },
        { component: 'footer', revision: 1, props: { contacts: { phone: '010-88889999', email: 'hi@alpha.example' } } },
      ],
      seo: { icp: '京ICP备0001号' },
    })
    const sub = baseRender({ title: '产品目录', blocks: [{ component: 'rich', revision: 1, props: { html: '<p>子页正文</p>' } }] })
    const chrome = extractSiteChrome(sub, 'a.example.test', 'pc', home)
    expect(chrome.brandName).toBe('Alpha品牌')
    expect(chrome.nav[0].href).toBe('/products')
    expect(chrome.contacts.phones).toContain('010-88889999')
    expect(chrome.contacts.emails).toContain('hi@alpha.example')
    expect(chrome.icp).toBe('京ICP备0001号')
  })
})

describe('页面类型映射与推广活动窗口（UI-01-01~12, SM0117-1）', () => {
  const r = baseRender()
  it.each([
    ['/', 'UI-01-01'],
    ['/products', 'UI-01-02'],
    ['/products/crm', 'UI-01-03'],
    ['/cases', 'UI-01-04'],
    ['/solutions', 'UI-01-04'],
    ['/cases/mfg', 'UI-01-05'],
    ['/news', 'UI-01-06'],
    ['/about', 'UI-01-07'],
    ['/news/a1', 'UI-01-07'],
    ['/lp/spring', 'UI-01-08'],
    ['/search', 'UI-01-09'],
    ['/contact', 'UI-01-10'],
    ['/service', 'UI-01-11'],
    ['/custom-single-page', 'UI-01-07'],
  ])('路径 %s 映射到 %s', (path, expected) => {
    expect(classifyUiPage(path, r)).toBe(expected)
  })

  it('优先使用快照 seo.ui_code 显式指定模板', () => {
    expect(classifyUiPage('/anywhere', baseRender({ seo: { ui_code: 'UI-01-08' } }))).toBe('UI-01-08')
    expect(classifyUiPage('/anywhere', baseRender({ seo: { ui_code: 'UI-99-99' } }))).not.toBe('UI-99-99')
  })

  it('活动窗口按服务端时钟区分未开始/投放中/已结束，关闭后停止收集', () => {
    const now = '2026-01-05T02:00:00Z' // 北京 10:00
    expect(resolveCampaignWindow({ starts_at: '2026-01-06T00:00:00Z', ends_at: '2026-01-20T00:00:00Z' }, now).state).toBe('not_started')
    expect(resolveCampaignWindow({ starts_at: '2025-12-25T00:00:00Z', ends_at: '2026-01-01T00:00:00Z' }, now).state).toBe('ended')
    expect(resolveCampaignWindow({ starts_at: '2026-01-01T00:00:00Z', ends_at: '2026-01-31T00:00:00Z' }, now).state).toBe('active')
    expect(resolveCampaignWindow({ campaign: { status: 'ended', ends_at: '2026-01-31T00:00:00Z' } }, now).state).toBe('ended')
  })

  it('北京时间格式化准确（UTC+8）', () => {
    expect(formatBeijing('2026-01-05T02:00:00Z')).toBe('2026-01-05 10:00（UTC+8）')
    expect(formatBeijing('invalid')).toBe('')
  })
})
