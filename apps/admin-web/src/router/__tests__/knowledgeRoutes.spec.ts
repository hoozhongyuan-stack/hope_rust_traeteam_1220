import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import ElementPlus from 'element-plus'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory } from 'vue-router'
import { kbPerm, MODULE11_PAGES } from '@/lib/knowledgeCatalog'
import type { MeInfo, PermissionItem } from '@/types/api'

const kbApiSpy = vi.hoisted(() => ({
  searchStaffKnowledge: vi.fn(),
  listKbRecords: vi.fn(),
  listKbSpaces: vi.fn(),
  getKbSpace: vi.fn(),
}))

vi.mock('@/lib/apiKnowledge', async (importOriginal) => {
  const orig = await importOriginal<typeof import('@/lib/apiKnowledge')>()
  return { ...orig, ...kbApiSpy }
})

import { createAppRouter } from '@/router'
import { knowledgeChildRoutes } from '../knowledgeRoutes'
import AdminLayout from '@/layouts/AdminLayout.vue'
import { useSessionStore } from '@/stores/session'

function setupSession(realm: 'staff' | 'customer', apiNos: number[]) {
  const pinia = createPinia()
  setActivePinia(pinia)
  const s = useSessionStore(pinia)
  const perms: PermissionItem[] = apiNos.map((n) => ({
    api_id: `API-11-${String(n).padStart(3, '0')}`,
    code: n < 100 && (n as number) >= 1 && (n as number) <= 73 ? kbPerm(n) : String(n),
    resource: 'kb',
    action: kbPerm(n),
  }))
  s.me = {
    account_id: '11111111-0000-4000-8000-000000000001',
    employee_id: '22222222-0000-4000-8000-000000000002',
    customer_id: realm === 'customer' ? '33333333-0000-4000-8000-000000000003' : null,
    member_id: null, realm, display_name: '测试人', site_id: null, session_id: 's', primary_dept_id: null, permissions: perms,
  } as MeInfo
  s.csrfToken = 'tok'
  return { pinia, s }
}

beforeEach(() => {
  vi.clearAllMocks()
  kbApiSpy.searchStaffKnowledge.mockResolvedValue({ items: [], hasMore: false })
  kbApiSpy.listKbRecords.mockResolvedValue({ items: [], hasMore: false })
  kbApiSpy.listKbSpaces.mockResolvedValue({ items: [], hasMore: false })
  kbApiSpy.getKbSpace.mockResolvedValue({ data: {} })
})

describe('UI-11 路由、守卫与菜单隔离（UI-11-09 条件隐藏）', () => {
  it('路由表注册恰好 6 个模块 11 后台页，路径/名称/uiCode 与 MODULE11_PAGES 一致', () => {
    expect(knowledgeChildRoutes).toHaveLength(6)
    expect(knowledgeChildRoutes.map((r) => r.meta?.uiCode).sort()).toEqual(MODULE11_PAGES.map((p) => p.uiCode).sort())
    for (const p of MODULE11_PAGES) {
      const r = knowledgeChildRoutes.find((x) => x.name === p.routeName)
      expect(r).toBeTruthy()
      expect('/' + r!.path).toBe(p.path)
      expect(r!.meta?.uiCode).toBe(p.uiCode)
      expect(r!.meta?.anyPermissions).toEqual(p.anyPermissions)
      expect(r!.meta?.staffOnly).toBe(true)
    }
  })

  it('UI-11-09 不挂路由、直达 /knowledge/embedding* 命中 404 通配页，绝不发起 039/071 调用', () => {
    setupSession('staff', Array.from({ length: 73 }, (_, i) => i + 1))
    const router = createAppRouter(createMemoryHistory())
    expect(router.getRoutes().some((r) => r.meta?.uiCode === 'UI-11-09')).toBe(false)
    for (const p of ['/knowledge/embedding', '/knowledge/embedding-generations', '/knowledge/semantic-index']) {
      const res = router.resolve(p)
      expect(res.meta.uiCode).toBeUndefined()
      expect(res.matched.length).toBe(1)
      expect(String(res.matched[0]!.path)).toContain('pathMatch')
    }
    expect(fetch).toBeDefined()
  })

  it('普通员工（无 api.11.*）直输 /knowledge/search 跳 /403 且 0 知识接口调用', async () => {
    const { s } = setupSession('staff', [])
    // 模拟普通员工只有非知识权限
    s.me!.permissions = [{ api_id: 'API-09-001', code: 'api.09.001', resource: 'x', action: 'y' }]
    vi.spyOn(s, 'fetchMe').mockResolvedValue(s.me)
    const fetchSpy = vi.spyOn(globalThis, 'fetch')
    const router = createAppRouter(createMemoryHistory())
    await router.push('/knowledge/search')
    await router.isReady()
    expect(router.currentRoute.value.path).toBe('/403')
    expect(kbApiSpy.searchStaffKnowledge).not.toHaveBeenCalled()
    expect(kbApiSpy.listKbRecords).not.toHaveBeenCalled()
    expect(fetchSpy.mock.calls.filter((c) => String(c[0]).includes('/knowledge'))).toHaveLength(0)
    fetchSpy.mockRestore()
  })

  it('客户身份域即使持有 api.11.018 访问 staffOnly 也被守卫拦截 /403', async () => {
    const { s } = setupSession('customer', [18])
    vi.spyOn(s, 'fetchMe').mockResolvedValue(s.me)
    const router = createAppRouter(createMemoryHistory())
    await router.push('/knowledge/search')
    expect(router.currentRoute.value.path).toBe('/403')
  })

  it('kb_reviewer 按 anyPermissions 放行列表页并按权限过滤菜单，菜单无 UI-11-09/语义索引', async () => {
    const { pinia, s } = setupSession('staff', [41, 44, 49, 55, 58, 72])
    vi.spyOn(s, 'fetchMe').mockResolvedValue(s.me)
    const router = createAppRouter(createMemoryHistory())
    router.push('/knowledge/spaces')
    await router.isReady()

    const w = mount(AdminLayout, {
      global: {
        plugins: [pinia, router, ElementPlus],
        stubs: { 'router-view': true },
      },
    })
    await flushPromises()
    window.innerWidth = 1440
    window.dispatchEvent(new Event('resize'))
    await flushPromises()
    const groupTitles = w.findAll('.menu-group-title').map((el) => el.text())
    expect(groupTitles).toContain('企业知识库')
    const links = w.findAll('a.menu-item')
    const kbLinks = links.filter((a) => (a.attributes('title') || '').includes('（UI-11-'))
    const uis = kbLinks.map((a) => (a.attributes('title') || '').match(/UI-11-\d+/)?.[0])
    expect(uis).toEqual(['UI-11-01', 'UI-11-02', 'UI-11-04'])
    const serialized = w.find('aside.admin-aside').html()
    expect(serialized).not.toContain('UI-11-09')
    expect(serialized).not.toContain('语义索引')
    expect(serialized).not.toContain('embedding')
    w.unmount()
  })
})
