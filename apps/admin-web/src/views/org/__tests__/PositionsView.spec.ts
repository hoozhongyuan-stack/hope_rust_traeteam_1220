import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import ElementPlus from 'element-plus'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import PositionsView from '../PositionsView.vue'
import { orgApi } from '@/lib/api'
import { useSessionStore } from '@/stores/session'
import type { MeInfo, OrgPosition } from '@/types/api'

vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>()
  return {
    ...actual,
    orgApi: {
      ...actual.orgApi,
      positions: vi.fn(),
      roles: vi.fn(),
      depts: vi.fn(),
      listPositionRoleConfigs: vi.fn(),
      positionRoles: vi.fn(),
    },
  }
})

let wrapper: VueWrapper | null = null

describe('UI-09-02 / API-09-058 岗位默认角色服务端回读组件测试（去除回执缓存兜底）', () => {
  let serverConfigs: Array<Record<string, unknown>>

  beforeEach(() => {
    vi.clearAllMocks()
    serverConfigs = [
      {
        id: 'c-1',
        dept_id: 'dept-1',
        position_id: 'pos-1',
        role_id: 'role-sales',
        sensitive: false,
        row_version: 1,
      },
    ]
    vi.mocked(orgApi.positions).mockResolvedValue([
      { id: 'pos-1', code: 'DEV', name: '研发工程师', duty: '开发', active: true, row_version: 3 } as OrgPosition,
    ])
    vi.mocked(orgApi.depts).mockResolvedValue([
      {
        id: 'dept-1',
        code: 'SALES',
        name: '销售部',
        parent_id: null,
        entity_id: null,
        sort: 0,
        state: 'active',
        row_version: 1,
      } as never,
    ])
    vi.mocked(orgApi.roles).mockResolvedValue([
      { id: 'role-sales', realm: 'staff', code: 'sales', name: '销售', active: true, builtin: false, scope: {}, row_version: 1 },
      { id: 'role-qa', realm: 'staff', code: 'qa', name: '测试', active: true, builtin: false, scope: {}, row_version: 1 },
    ] as never)
    vi.mocked(orgApi.listPositionRoleConfigs).mockImplementation(async () => serverConfigs as never)
    vi.mocked(orgApi.positionRoles).mockImplementation(async (_id, rv, body) => {
      serverConfigs = body.role_ids.map((rid, i) => ({
        id: `c-${i}`,
        dept_id: body.dept_id,
        position_id: 'pos-1',
        role_id: rid,
        sensitive: false,
        row_version: 1,
      }))
      return { role_ids: body.role_ids, sensitive_ids: [], row_version: rv + 1 }
    })
  })

  afterEach(() => {
    wrapper?.unmount()
    wrapper = null
    document.body.innerHTML = ''
  })

  it('打开配置抽屉时从 API-09-058 服务端列表回读变更前角色，保存后重新回读持久结果', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/org/positions', component: PositionsView }],
    })
    await router.push('/org/positions')
    await router.isReady()

    const pinia = createPinia()
    setActivePinia(pinia)
    const session = useSessionStore(pinia)
    session.me = {
      account_id: 'a1',
      realm: 'staff',
      display_name: '管理员',
      employee_id: null,
      customer_id: null,
      member_id: null,
      session_id: 's1',
      site_id: null,
      primary_dept_id: null,
      permissions: [
        { api_id: 'API-09-057', code: 'api.09.057', resource: 'org_position', action: 'list' },
        { api_id: 'API-09-058', code: 'api.09.058', resource: 'org_position', action: 'config_roles' },
        { api_id: 'API-09-085', code: 'api.09.085', resource: 'org_position', action: 'config_roles' },
      ],
    } as MeInfo

    wrapper = mount(PositionsView, {
      attachTo: document.body,
      global: { plugins: [pinia, router, ElementPlus] },
    })
    await flushPromises()

    expect(orgApi.listPositionRoleConfigs).toHaveBeenCalledTimes(1)
    expect(wrapper.text()).not.toContain('当前后端未开放')
    expect(wrapper.text()).not.toContain('首次编辑某「岗位+部门」组合时请核对')

    const btn = wrapper.findAll('button').find((b) => b.text() === '默认角色')
    expect(btn, '应存在默认角色按钮').toBeTruthy()
    await btn!.trigger('click')
    await flushPromises()

    const drawerText = wrapper.text()
    expect(drawerText).toContain('变更前（服务端 API-09-058 回读）')
    expect(drawerText).toContain('销售')
    expect((wrapper.find('[data-test="g05-save"]').element as HTMLButtonElement).disabled).toBe(true)

    await wrapper.find('[data-test="g05-role-select"] .el-select__wrapper').trigger('click')
    await flushPromises()
    const opt = Array.from(document.body.querySelectorAll('.el-select-dropdown__item')).find((el) =>
      el.textContent?.includes('测试（qa）'),
    ) as HTMLElement | undefined
    expect(opt).toBeTruthy()
    opt!.click()
    await flushPromises()

    expect((wrapper.find('[data-test="g05-save"]').element as HTMLButtonElement).disabled).toBe(false)
    await wrapper.find('[data-test="g05-save"]').trigger('click')
    await flushPromises()

    expect(orgApi.positionRoles).toHaveBeenCalledTimes(1)
    expect(vi.mocked(orgApi.positionRoles).mock.calls[0]![1]).toBe(3)
    expect(vi.mocked(orgApi.positionRoles).mock.calls[0]![2].role_ids.sort()).toEqual(['role-qa', 'role-sales'])
    expect(vi.mocked(orgApi.listPositionRoleConfigs).mock.calls.length).toBeGreaterThanOrEqual(2)
  })
})
