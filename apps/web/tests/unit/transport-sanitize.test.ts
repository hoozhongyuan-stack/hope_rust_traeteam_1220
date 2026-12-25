import { describe, expect, it } from 'vitest'
import { sanitizeRenderForTransport } from '../../shared/utils/snapshot'
import { captureSessionFirstTouch } from '../../shared/utils/form'
import type { RenderData } from '../../shared/types/cms'

// S18-I09 / S18-I12：SSR HTML 与 __NUXT_DATA__ 序列化载荷同样不得泄露受限字段与未授权客户信息
describe('公开快照下发前传输清洗（HTML 源码与 JSON 双零泄露）', () => {
  it('去除成本/底价/提成键，隐藏与面议模式去除数值价格，未授权案例去除客户实名与 Logo', () => {
    const render: RenderData = {
      release_id: 'r1',
      title: '测试页',
      blocks: [
        {
          component: 'product_list',
          revision: 1,
          props: {
            items: [
              { name: '隐藏价产品', price_mode: 'hidden', public_price: '888888', cost: '111', bottom_price: '222' },
              { name: '面议产品', price_mode: 'negotiate', price: '777777', commission: '9' },
              { name: '公开价产品', price_mode: 'public', public_price: '9800' },
            ],
          },
        },
        {
          component: 'case_list',
          revision: 1,
          props: {
            items: [
              { title: '匿名案例', industry: '制造', customer_name: '机密客户全称有限公司', logo: '/secret-logo.png', anonymized: true, public_authorized: true },
              { title: '授权案例', industry: '金融', customer_name: '公开客户有限公司', public_authorized: true, anonymized: false },
            ],
          },
        },
        {
          component: 'site_header',
          revision: 1,
          props: {
            portal_policy: { enabled: true, menus: { offKey: false } },
            nav: [
              { label: '保留菜单', href: '/ok' },
              { label: '关闭菜单项', href: '/off', portal_key: 'offKey' },
            ],
          },
        },
        { component: 'hero', revision: 1, props: { title: '首页专属正文宣传语 XYZ' } },
      ],
      seo: { description: '页面描述' },
    }

    const full = JSON.stringify(sanitizeRenderForTransport(render))
    for (const secret of ['888888', '777777', '111', '222', '机密客户全称有限公司', 'secret-logo.png', '关闭菜单项']) {
      expect(full).not.toContain(secret)
    }
    expect(full).toContain('9800') // 公开价正常保留
    expect(full).toContain('公开客户有限公司') // 明确授权公开客户保留
    expect(full).toContain('保留菜单')
    expect(full).toContain('首页专属正文宣传语 XYZ')
    const cleanedObj = sanitizeRenderForTransport(render)
    // G02：下发 transport 块使用正式 code 字段，同时兼容 normalizeBlocks
    expect(Object.prototype.hasOwnProperty.call(cleanedObj.blocks[0] as object, 'code')).toBe(true)
    expect((cleanedObj.blocks[0] as Record<string, unknown>).code).toBe('product_list')

    // chromeOnly 仅保留全局页头页脚，不携带首页正文
    const chromeOnly = JSON.stringify(sanitizeRenderForTransport(render, undefined, true))
    expect(chromeOnly).not.toContain('首页专属正文宣传语 XYZ')
    expect(chromeOnly).toContain('保留菜单')
  })
})

describe('首次来源会话归因（REQ-01-1.8）', () => {
  function memStorage() {
    const map = new Map<string, string>()
    return { getItem: (k: string) => map.get(k) ?? null, setItem: (k: string, v: string) => { map.set(k, v) } }
  }

  it('首次落地记录 UTM 与落地页，后续无 UTM 页面不覆盖首次来源，不同站点键相互独立', () => {
    const s = memStorage()
    const first = captureSessionFirstTouch(s, 'a.example.test', '/lp/spring', { utm_source: 'baidu', channel: 'cpc' })
    const later = captureSessionFirstTouch(s, 'a.example.test', '/contact', {})
    expect(later.landing_page).toBe('/lp/spring')
    expect(later.utm_source).toBe('baidu')
    expect(first.channel).toBe('cpc')

    const otherSite = captureSessionFirstTouch(s, 'b.example.test', '/lp/other', { utm_source: 'douyin' })
    expect(otherSite.landing_page).toBe('/lp/other')
    expect(otherSite.utm_source).toBe('douyin')
  })
})
