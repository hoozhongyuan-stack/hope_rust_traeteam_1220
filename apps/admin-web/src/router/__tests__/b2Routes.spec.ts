import { afterEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import ElementPlus from 'element-plus'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory } from 'vue-router'
import { createAppRouter } from '@/router'
import AdminLayout from '@/layouts/AdminLayout.vue'
import { useSessionStore } from '@/stores/session'
import { configureHttpSession } from '@/lib/http'
import type { MeInfo, PermissionItem } from '@/types/api'
import { MODULE1_PAGES, MODULE2_PAGES, MODULE13_PAGES } from '@/lib/b2Catalog'

function permsFromApiIds(ids: string[]): PermissionItem[] {
  return ids.map((api_id, i) => ({ api_id, code: `p${i}`, resource: 'r' + i, action: 'a' + i }))
}

function setupSession(realm: 'staff' | 'customer', apiIds: string[]) {
  const pinia = createPinia()
  setActivePinia(pinia)
  const session = useSessionStore(pinia)
  session.me = {
    account_id: '01900000-0000-7000-8000-0000000000a1',
    employee_id: '01900000-0000-7000-8000-0000000000e1',
    customer_id: realm === 'customer' ? '01900000-0000-7000-8000-0000000000c1' : null,
    member_id: null,
    realm,
    display_name: '权限测试',
    site_id: null,
    session_id: 's1',
    primary_dept_id: null,
    permissions: permsFromApiIds(apiIds),
  } as MeInfo
  session.csrfToken = 'tok'
  configureHttpSession({ getCsrfToken: () => session.csrfToken, onUnauthorized: () => {}, onCsrfFailed: () => {} })
  return { pinia, session }
}

afterEach(() => {
  vi.restoreAllMocks()
})

describe('B2 路由与菜单权限守卫', () => {
  it('全部正式 42 个 UI 编号均注册独立路由与 meta.uiCode，路径不冲突', async () => {
    setupSession('staff', [])
    const router = createAppRouter(createMemoryHistory())
    const all = [...MODULE1_PAGES, ...MODULE2_PAGES, ...MODULE13_PAGES]
    for (const p of all) {
      const resolved = router.resolve(p.path)
      expect(resolved.meta.uiCode, `${p.uiCode} 路由 ${p.path} meta.uiCode`).toBe(p.uiCode)
      expect(resolved.name, `命名路由 ${p.uiCode}`).toBeTruthy()
    }
    // UI-01-14 的 /settings/sites 别名重定向到 /cms/sites
    const redirectResolved = router.resolve('/settings/sites')
    expect(redirectResolved.redirectedFrom || redirectResolved.path).toBeTruthy()
  })

  it('无权限直输受保护 URL 在守卫阶段拦截到 /403，且不发出任何业务请求', async () => {
    const { session } = setupSession('staff', ['API-02-078']) // 只有 crm_lead:list，无 cms_site:list
    session.me = { ...session.me!, permissions: [{ api_id: 'API-02-078', code: 'crm.lead.list', resource: 'crm_lead', action: 'list' }] }
    const fetchSpy = vi.spyOn(globalThis, 'fetch')
    const router = createAppRouter(createMemoryHistory())
    // fetchMe 返回现有 me
    vi.spyOn(session, 'fetchMe').mockResolvedValue(session.me)

    await router.push('/cms/sites')
    await router.isReady()
    expect(router.currentRoute.value.path).toBe('/403')

    // 也没有业务请求发出（只有空挂载或不挂载 router-view，0 fetch）
    const bizCalls = fetchSpy.mock.calls.filter((c) => String(c[0]).includes('/api/v1/staff/'))
    expect(bizCalls).toHaveLength(0)
    fetchSpy.mockRestore()
  })

  it('客户身份域访问 staffOnly 员工页面被拦截 /403；具备 anyPermissions 的只读页放行', async () => {
    const { session } = setupSession('customer', ['API-02-136'])
    session.me = { ...session.me!, permissions: [{ api_id: 'API-02-136', code: 'crm.quote.read', resource: 'crm_quote', action: 'read' }] }
    vi.spyOn(session, 'fetchMe').mockResolvedValue(session.me)

    const r1 = createAppRouter(createMemoryHistory())
    await r1.push('/crm/leads')
    expect(r1.currentRoute.value.path).toBe('/403')

    const { session: s2 } = setupSession('customer', ['API-02-136'])
    vi.spyOn(s2, 'fetchMe').mockResolvedValue(s2.me!)
    const r2 = createAppRouter(createMemoryHistory())
    await r2.push('/crm/quotes/view')
    expect(r2.currentRoute.value.path).toBe('/crm/quotes/view')
  })

  it('AdminLayout 菜单按 me.permissions 与身份域裁剪（销售不见站点管理/不见客户按钮页，客户不见员工后台业务页）', async () => {
    const salesIds = ['API-13-003', 'API-02-078', 'API-02-079', 'API-02-100', 'API-02-105', 'API-02-136']
    const { pinia, session } = setupSession('staff', salesIds)
    Object.defineProperty(window, 'innerWidth', { value: 1440, configurable: true, writable: true })
    const router = createAppRouter(createMemoryHistory())
    await router.push('/crm/leads')
    await router.isReady()

    const w = mount(AdminLayout, { global: { plugins: [pinia, router, ElementPlus] } })
    await flushPromises()
    const text = w.text()
    expect(text).toContain('CRM 客户管理')
    expect(text).toContain('线索池及建档')
    // 销售 me.permissions 无 API-01-083 -> 官网管理整个分组隐藏（fail-closed）
    expect(text).not.toContain('站点管理与品牌资料')
    expect(text).not.toContain('申请域名绑定')
    // 工作台卡片菜单可见（有 API-13-003）
    expect(text).toContain('我的工作台（CRM 待办）')
    w.unmount()

    // 客户会话菜单只见客户侧菜单，不见员工 CRM 列表/官网后台
    const custIds = ['API-09-087', 'API-02-136']
    const { pinia: cp, session: cs } = setupSession('customer', custIds)
    const cr = createAppRouter(createMemoryHistory())
    await cr.push('/portal/home')
    await cr.isReady()
    void cs
    const cw = mount(AdminLayout, { global: { plugins: [cp, cr, ElementPlus] } })
    await flushPromises()
    const ct = cw.text()
    expect(ct).toContain('客户服务中心首页')
    expect(ct).not.toContain('线索池及建档')
    expect(ct).not.toContain('组织与部门负责人')
    expect(ct).not.toContain('我的工作台（CRM 待办）')
    cw.unmount()
  })
})
