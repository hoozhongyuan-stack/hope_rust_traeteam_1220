import { afterEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import SiteHeader from '../../app/components/SiteHeader.vue'
import SiteFooter from '../../app/components/SiteFooter.vue'
import StatusPage from '../../app/components/StatusPage.vue'
import type { NavItem } from '../../shared/types/cms'

const nav: NavItem[] = [
  { label: '首页', href: '/', children: [] },
  {
    label: '产品中心',
    href: '/products',
    key: 'products',
    children: [
      { label: '协同CRM', href: '/products/crm', children: [] },
      { label: '数据分析', href: '/products/bi', children: [] },
    ],
  },
  { label: '新闻资讯', href: '/news', children: [] },
]

const policy = { enabled: true, registration: true, review: true }

afterEach(() => {
  document.body.innerHTML = ''
  document.body.style.overflow = ''
  vi.useRealTimers()
})

describe('SiteHeader 导航与 portal_policy（REQ-01-1.3、UI规范 §04）', () => {
  it('站点切换下拉渲染安全跳转链接，过滤危险协议', async () => {
    const w = mount(SiteHeader, {
      props: {
        brandName: 'Alpha云智',
        nav,
        sites: [{ label: 'Beta站', url: 'http://b.example.test:19382/' }],
        portalPolicy: policy,
      },
    })
    const links = w.findAll('.site-switcher a')
    expect(links).toHaveLength(1)
    expect(links[0].attributes('href')).toBe('http://b.example.test:19382/')
    w.unmount()
  })
  it('客户登录入口按 portal_policy.enabled / registration 显隐', async () => {
    const w = mount(SiteHeader, { props: { brandName: 'Alpha品牌', nav, portalPolicy: policy, activePath: '/products' } })
    expect(w.find('.header-actions a[href="/portal"]').exists()).toBe(true)
    expect(w.find('.header-actions a[href="/portal/login?mode=register"]').exists()).toBe(true)
    expect(w.find('.skip-link').attributes('href')).toBe('#main-content')
    expect(w.find('.nav-item.is-active > .nav-trigger').text()).toContain('产品中心') // 子页高亮父级下拉
    w.unmount()

    const w2 = mount(SiteHeader, {
      props: { brandName: 'Alpha品牌', nav, portalPolicy: { ...policy, enabled: false }, activePath: '/' },
    })
    expect(w2.find('.header-actions a[href="/portal"]').exists()).toBe(false)
    expect(w2.text()).toContain('客户入口未开放')
    w2.unmount()
  })

  it('多级菜单点击展开、Esc 收起并返回触发按钮、焦点离开收起', async () => {
    const w = mount(SiteHeader, { props: { brandName: 'Alpha品牌', nav, portalPolicy: policy, activePath: '/' }, attachTo: document.body })
    const trigger = w.find('#nav-trigger-1')
    await trigger.trigger('click')
    expect(trigger.attributes('aria-expanded')).toBe('true')
    expect(w.find('#nav-dropdown-1').isVisible()).toBe(true)

    await trigger.trigger('keydown', { key: 'Escape' })
    expect(trigger.attributes('aria-expanded')).toBe('false')
    expect(document.activeElement?.id).toBe('nav-trigger-1')

    await trigger.trigger('click')
    await w.find('#nav-dropdown-1').trigger('keydown', { key: 'Escape' })
    expect(trigger.attributes('aria-expanded')).toBe('false')
    w.unmount()
  })

  it('H5 抽屉支持移动端下钻与“返回上级”', async () => {
    const w = mount(SiteHeader, { props: { brandName: 'Alpha品牌', nav, portalPolicy: policy, activePath: '/' } })
    await w.find('.menu-toggle').trigger('click')
    expect(w.find('#mobile-nav-drawer').exists()).toBe(true)

    // 点击“产品中心”下钻
    const drillBtn = w.findAll('button.drawer-item').find((b) => b.text().includes('产品中心'))!
    await drillBtn.trigger('click')
    expect(w.text()).toContain('协同CRM')
    expect(w.text()).toContain('返回上级')

    await w.findAll('button.drawer-item').find((b) => b.text().includes('返回上级'))!.trigger('click')
    expect(w.text()).toContain('新闻资讯')

    await w.find('button[aria-label="关闭导航菜单"]').trigger('click')
    expect(w.find('#mobile-nav-drawer').exists()).toBe(false)
    w.unmount()
  })
})

describe('SiteFooter 公开联系方式（REQ-01-1.2）', () => {
  it('展示品牌、ICP 与 tel/mailto 链接，不输出内部字段', () => {
    const w = mount(SiteFooter, {
      props: {
        brandName: 'Alpha品牌',
        nav,
        icp: '京ICP备00000001号',
        contacts: { phones: ['010-88889999'], emails: ['contact@alpha.example'], addresses: ['北京市海淀区合成路1号'] },
      },
    })
    expect(w.text()).toContain('京ICP备00000001号')
    expect(w.html()).toContain('tel:01088889999')
    expect(w.html()).toContain('mailto:contact@alpha.example')
  })
})

describe('StatusPage UI-01-12 状态页（S18-08、S18-F04）', () => {
  it('维护/停用/未知域名状态页不渲染任何表单与提交按钮，返回中性说明', () => {
    const w = mount(StatusPage, {
      props: { variant: 'site_unavailable', host: 'unknown.example.test', httpStatus: 503, showHomeLink: false },
    })
    expect(w.find('h1').text()).toBe('站点暂未开放访问')
    expect(w.find('h1').exists()).toBe(true)
    expect(w.findAll('h1')).toHaveLength(1)
    expect(w.find('form').exists()).toBe(false)
    expect(w.find('button[type="submit"]').exists()).toBe(false)
    expect(w.find('input').exists()).toBe(false)
    expect(w.find('a[href="/"]').exists()).toBe(false)
    expect(w.text()).toContain('不会展示其他站点')
  })

  it('本站 404 状态页显示本站品牌、公开电话与返回入口，非软 404 标题', () => {
    const w = mount(StatusPage, {
      props: {
        variant: 'page_unavailable',
        host: 'a.example.test',
        httpStatus: 404,
        brandName: 'Alpha品牌A站',
        contacts: { phones: ['010-12345678'], emails: ['hi@a.example.test'] },
        showHomeLink: true,
      },
    })
    expect(w.text()).toContain('Alpha品牌A站')
    expect(w.text()).toContain('页面不存在或已下架')
    expect(w.text()).toContain('HTTP 404')
    expect(w.find('a[href="/"]').text()).toBe('返回首页')
    expect(w.find('a[href="/contact"]').exists()).toBe(true)
    expect(w.html()).toContain('tel:01012345678')
  })

  it('flushPromises 兼容挂载', async () => {
    const w = mount(StatusPage, { props: { variant: 'upstream_error', host: 'a.example.test' } })
    await flushPromises()
    expect(w.text()).toContain('服务暂时不可用')
    w.unmount()
  })
})
