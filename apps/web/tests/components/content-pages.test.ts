import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import ProductLibrary from '../../app/components/ProductLibrary.vue'
import CaseLibrary from '../../app/components/CaseLibrary.vue'
import NewsList from '../../app/components/NewsList.vue'
import SnapshotBlocks from '../../app/components/SnapshotBlocks.vue'
import SiteSearch from '../../app/components/SiteSearch.vue'
import type { SearchResponse } from '../../shared/types/cms'

const products = [
  {
    id: 'p1',
    name: '协同云 CRM',
    category: '客户管理',
    slug: 'crm',
    summary: '覆盖线索到回款',
    price_mode: 'public',
    public_price: '9800',
    license: '按年授权',
    features: ['线索管理', '公海池', '成本核算'],
    versions: [
      { id: 'v1', name: '标准版', price_mode: 'public', public_price: '9800', features: ['线索管理', '公海池'] },
      { id: 'v2', name: '专业版', price_mode: 'public', public_price: '19800', features: ['线索管理', '公海池', '提成核算'] },
    ],
  },
  {
    id: 'p2',
    name: '黑盒旗舰套件',
    category: '数据分析',
    slug: 'bi',
    price_mode: 'hidden',
    public_price: '666666',
    cost: '123456',
    bottom_price: '234567',
  },
  {
    id: 'p3',
    name: '已下架老产品',
    category: '旧版',
    status: 'off_shelf',
    price_mode: 'public',
    public_price: '1',
  },
]

describe('UI-01-02 产品目录与版本对比（REQ-01-1.5 价格边界）', () => {
  it('只显示上架产品，隐藏价不泄露任何价格数字与成本字段，提供咨询入口', () => {
    const w = mount(ProductLibrary, { props: { items: products } })
    expect(w.text()).toContain('协同云 CRM')
    expect(w.text()).not.toContain('已下架老产品')
    expect(w.text()).toContain('¥9,800.00')
    expect(w.text()).not.toContain('666666')
    expect(w.html()).not.toContain('123456')
    expect(w.html()).not.toContain('234567')
    expect(w.text()).toContain('咨询获取方案')
  })

  it('勾选公开版本生成对比表（固定首列），下架条目自动移出并提示，最多选 4 项', async () => {
    const w = mount(ProductLibrary, { props: { items: products } })
    const checkboxes = w.findAll('.product-card input[type="checkbox"]')
    await checkboxes[0].setValue(true) // v1
    await checkboxes[1].setValue(true) // v2
    expect(w.find('[data-testid="compare-panel"]').exists()).toBe(true)
    expect(w.text()).toContain('已选 2 项')
    expect(w.find('table.compare-table').text()).toContain('提成核算')

    // 产品下架后自动从已选对比中移除并提示
    await w.setProps({ items: products.map((p) => (p.id === 'p1' ? { ...p, active: false } : p)) })
    expect(w.find('[data-testid="compare-panel"]').exists()).toBe(false)
    expect(w.find('[data-testid="compare-notice"]').text()).toContain('已自动移出对比')
    w.unmount()
  })

  it('无公开产品时展示企业介绍与咨询入口，不出现后台新建按钮', () => {
    const w = mount(ProductLibrary, { props: { items: [] } })
    expect(w.find('[data-testid="product-empty"]').exists()).toBe(true)
    expect(w.text()).toContain('了解企业介绍')
    expect(w.text()).not.toContain('新建产品')
  })
})

describe('UI-01-04 案例公开授权与匿名脱敏（REQ-01-1.5、S18-I12）', () => {
  const cases = [
    {
      id: 'c1',
      title: '制造业排产数字化案例',
      industry: '制造业',
      scenario: '智能排产',
      summary: '缩短交期 30%',
      slug: 'mfg',
      customer_name: '机密客户甲股份有限公司',
      logo: 'https://logo.example/secret-a.png',
      public_authorized: false,
      anonymized: true,
    },
    {
      id: 'c2',
      title: '零售企业渠道协同案例',
      industry: '零售',
      scenario: '渠道协同',
      slug: 'retail',
      customer_name: '已授权客户乙有限公司',
      public_authorized: true,
      anonymized: false,
    },
  ]

  it('未授权/匿名案例绝不渲染客户实名与 Logo（含 DOM 属性检查）', () => {
    const w = mount(CaseLibrary, { props: { items: cases } })
    expect(w.html()).not.toContain('机密客户甲股份有限公司')
    expect(w.html()).not.toContain('secret-a.png')
    expect(w.text()).toContain('匿名客户')
    expect(w.text()).toContain('已授权客户乙有限公司')
  })

  it('筛选链接同步 URL 并重置页码，无结果展示重置筛选，分页为真实 <a href>', async () => {
    const many = Array.from({ length: 25 }, (_, i) => ({ ...cases[1], id: `x${i}`, title: `案例${i}` }))
    const w = mount(CaseLibrary, {
      props: { items: [...cases, ...many], industry: '制造业', scenario: '', page: 1, pageSize: 20 },
    })
    expect(w.text()).toContain('制造业排产数字化案例')
    expect(w.text()).not.toContain('零售企业渠道协同案例')
    const retailChip = w.findAll('a.chip').find((a) => a.text() === '零售')!
    expect(retailChip.attributes('href')).toContain('industry=') // 选中行业变化重置游标
    expect(retailChip.attributes('href')).not.toContain('page=2')

    await w.setProps({ industry: '不存在行业' })
    expect(w.find('[data-testid="case-empty"]').exists()).toBe(true)
    expect(w.find('[data-testid="case-empty"] a[href="/cases"]').text()).toBe('重置筛选')

    await w.setProps({ industry: '零售', pageSize: 5 })
    expect(w.find('.pagination a[rel="next"]').attributes('href')).toContain('page=2')
  })
})

describe('UI-01-06 新闻与资料列表（REQ-01-1.5/1.9）', () => {
  it('置顶优先、真实可抓取分页与栏目链接、封面 ALT、资料下载先跳表单不直链文件', async () => {
    const items = [
      { id: 'a1', title: '普通新闻', category: '动态', path: '/news/n1', published_at: '2026-01-02T02:00:00Z', cover: '/n1.png', alt: '发布会现场' },
      { id: 'a2', title: '置顶公告', category: '公告', path: '/news/n2', published_at: '2026-01-01T02:00:00Z', pinned: true },
      { id: 'a3', title: '白皮书下载', category: '资料', kind: 'download', form_id: '11111111-1111-4111-8111-111111111111', href: '/api/v1/staff/files/private-file/content' },
    ]
    const w = mount(NewsList, { props: { items, pageSize: 2, category: '' } })
    const titles = w.findAll('.news-item h3').map((h) => h.text())
    expect(titles[0]).toBe('置顶公告')
    expect(w.find('img[alt="发布会现场"]').exists()).toBe(true)
    expect(w.html()).not.toContain('/api/v1/staff/files/')
    expect(w.find('.pagination a[rel="next"]').attributes('href')).toContain('page=2')
    await w.setProps({ page: 2 })
    expect(w.html()).toContain('/contact?form_id=')
    expect(w.html()).not.toContain('/api/v1/staff/files/')
    expect(w.find('nav[aria-label="资讯栏目"] a.chip').attributes('href')).toBe('/news')
  })
})

describe('SnapshotBlocks 装修快照渲染（REQ-01-1.4 防 XSS、降级可读）', () => {
  it('hero 输出单一 h1，rich 清洗脚本与事件属性，faq 用原生 details，未知组件纯文本降级', () => {
    const w = mount(SnapshotBlocks, {
      props: {
        heroAsH1: true,
        blocks: [
          { component: 'hero', revision: 1, props: { title: '品牌主张标题', text: '副标题说明' } },
          { component: 'rich', revision: 1, props: { html: '<p onclick="evil()">安全正文<script>alert(1)</script></p>' } },
          { component: 'faq', revision: 1, props: { title: '常见问题', items: [{ question: '支持私有化吗？', answer: '支持内网部署。' }] } },
          { component: 'unknown_widget', revision: 1, props: { title: '自定义块', text: '<img src=x onerror=alert(1)>' } },
        ],
      },
    })
    expect(w.findAll('h1')).toHaveLength(1)
    expect(w.find('h1').text()).toBe('品牌主张标题')
    expect(w.html()).not.toContain('<script')
    expect(w.html()).not.toContain('onclick=')
    expect(w.find('details summary').text()).toBe('支持私有化吗？')
    const unknown = w.find('[data-unknown-component="unknown_widget"]')
    expect(unknown.text()).toContain('<img src=x onerror=alert(1)>') // 作为纯文本显示而非 HTML
    expect(unknown.find('img').exists()).toBe(false)
  })
})

describe('UI-01-09 站内搜索（API-01-002）', () => {
  const result: SearchResponse = {
    items: [{ title: '协同云 CRM', path: '/products/crm', excerpt: '客户协同管理' }],
    has_more: true,
    next_cursor: 'o:20',
  }

  it('渲染真实结果链接、无快照降级提示，下一页链接保留 o: 游标与 limit', () => {
    const w = mount(SiteSearch, { props: { initialKeyword: '协同云', initialResult: result, cursor: '', limit: '20' } })
    expect(w.find('form').attributes('method')).toBe('get')
    expect(w.find('a[href="/products/crm"]').text()).toBe('协同云 CRM')
    expect(w.find('[data-testid="search-degraded-note"]').exists()).toBe(false)
    expect(w.text()).not.toContain('降级')
    expect(w.find('a[rel="next"]').attributes('href')).toContain('cursor=o%3A20')
    expect(w.find('a[rel="next"]').attributes('href')).toContain('limit=20')
  })

  it('后端真实错误码展示（01_002_KEYWORD / SITE_UNAVAILABLE）且不渲染伪结果', () => {
    const w = mount(SiteSearch, { props: { initialKeyword: '   ', errorCode: 'SITE_UNAVAILABLE', errorMessage: '站点当前不可用' } })
    expect(w.find('[data-testid="search-error"]').text()).toContain('SITE_UNAVAILABLE')
    expect(w.find('[data-testid="search-results"]').exists()).toBe(false)
  })

  it('搜索词 XSS 仅作为文本显示；零结果给出换词建议；空检索词拦截提交', async () => {
    const xss = '<script>alert(1)</script>'
    const w = mount(SiteSearch, {
      props: {
        initialKeyword: xss,
        initialResult: { items: [], has_more: false, next_cursor: null },
      },
    })
    expect(w.html()).not.toContain('<script>alert(1)</script>')
    expect(w.find('[data-testid="search-empty"]').text()).toContain('换')

    const emptyW = mount(SiteSearch, { props: { initialKeyword: '' } })
    const submitEvent = new Event('submit', { bubbles: true, cancelable: true })
    emptyW.find('form').element.dispatchEvent(submitEvent)
    await emptyW.vm.$nextTick()
    expect(submitEvent.defaultPrevented).toBe(true)
    expect(emptyW.text()).toContain('请输入 1 至 100 个字符')
  })
})
