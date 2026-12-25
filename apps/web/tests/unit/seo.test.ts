import { describe, expect, it } from 'vitest'
import type { RenderData } from '../../shared/types/cms'
import { buildHeadDescriptor, resolveCanonical, resolveRobots } from '../../shared/utils/seo'

// REQ-01-1.9：SEO 字段、规范链接、分享卡、robots 与 JSON-LD 安全
describe('SEO 元数据与分享卡（REQ-01-1.9）', () => {
  const render: RenderData = {
    release_id: 'rel-abc',
    title: '产品页标题',
    blocks: [
      {
        component: 'product_list',
        revision: 1,
        props: {
          items: [
            { name: '协同云CRM', price_mode: 'public', public_price: '9800', summary: '销售协同' },
          ],
        },
      },
    ],
    seo: {
      title: '协同云CRM - 专属SEO标题',
      description: '专属SEO描述文案',
      canonical: '/products',
      share_title: '分享标题',
      share_image: '/og-cover.png',
      keywords: 'CRM,软件',
    },
  }

  it('seo.title 优先于页面 title，输出 canonical、OG、Twitter 卡片与 x-cms-release', () => {
    const head = buildHeadDescriptor({
      render,
      host: 'a.example.test',
      path: '/products',
      origin: 'https://a.example.test',
      uiCode: 'UI-01-02',
      status: 'ok',
    })
    expect(head.title).toContain('专属SEO标题')
    expect(head.link[0]).toEqual({ rel: 'canonical', href: 'https://a.example.test/products' })
    const ogTitle = head.meta.find((m) => m.property === 'og:title')
    expect(ogTitle?.content).toBe('分享标题')
    const ogImage = head.meta.find((m) => m.property === 'og:image')
    expect(ogImage?.content).toBe('https://a.example.test/og-cover.png')
    expect(head.meta.some((m) => m.name === 'x-cms-release' && m.content === 'rel-abc')).toBe(true)
  })

  it('默认 canonical 剔除 UTM 查询串，robots 注入字符被拒绝', () => {
    expect(resolveCanonical('https://a.example.test', '/news/', undefined)).toBe('https://a.example.test/news')
    expect(resolveCanonical('https://a.example.test', '/news', '//evil.example')).toBe('https://a.example.test/news')
    expect(resolveRobots('noindex,follow', undefined, true)).toBe('noindex,follow')
    expect(resolveRobots('index,follow"><script>', undefined, true)).toBe('index,follow')
  })

  it('UI-01-12 错误与维护页强制 noindex，不输出 release_id', () => {
    const head = buildHeadDescriptor({
      host: 'unknown.example.test',
      path: '/',
      origin: 'https://unknown.example.test',
      uiCode: 'UI-01-12',
      status: 'site_unavailable',
    })
    expect(head.meta.find((m) => m.name === 'robots')?.content).toContain('noindex')
    expect(head.meta.some((m) => m.name === 'x-cms-release')).toBe(false)
    expect(head.script).toEqual([])
  })

  it('Product JSON-LD 仅在公开定价模式输出 Offer，隐藏/面议不输出价格', () => {
    const h1 = buildHeadDescriptor({
      render,
      host: 'a.example.test',
      path: '/products/crm',
      origin: 'https://a.example.test',
      uiCode: 'UI-01-03',
      status: 'ok',
    })
    expect(h1.script[0].innerHTML).toContain('"price":"9800"')

    const hiddenRender: RenderData = {
      ...render,
      blocks: [
        {
          component: 'product_list',
          revision: 1,
          props: { items: [{ name: '面议产品', price_mode: 'hidden', cost: '123456', bottom_price: '234567' }] },
        },
      ],
    }
    const h2 = buildHeadDescriptor({
      render: hiddenRender,
      host: 'a.example.test',
      path: '/products/p2',
      origin: 'https://a.example.test',
      uiCode: 'UI-01-03',
      status: 'ok',
    })
    expect(h2.script[0].innerHTML).not.toContain('123456')
    expect(h2.script[0].innerHTML).not.toContain('234567')
    expect(h2.script[0].innerHTML).not.toContain('"offers"')
  })
})
