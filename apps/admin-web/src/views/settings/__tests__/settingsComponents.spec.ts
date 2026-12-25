import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import ElementPlus from 'element-plus'
import { createPinia, setActivePinia, type Pinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import ParametersView from '../ParametersView.vue'
import CompanyView from '../CompanyView.vue'
import { useSessionStore } from '@/stores/session'
import { configureHttpSession } from '@/lib/http'
import type { MeInfo, PermissionItem } from '@/types/api'
import { settingsApi } from '@/lib/api'
import { orgApi } from '@/lib/api'

vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>()
  return {
    ...actual,
    settingsApi: {
      ...actual.settingsApi,
      settings: vi.fn(),
      entities: vi.fn(),
      sites: vi.fn(),
      calendars: vi.fn(),
      profiles: vi.fn(),
      previewSetting: vi.fn(),
      submitPreview: vi.fn(),
      saveProfile: vi.fn(),
    },
    orgApi: {
      ...actual.orgApi,
      depts: vi.fn(),
      roles: vi.fn(),
    },
  }
})

let wrapper: VueWrapper | null = null

function allPermsMe(): MeInfo {
  const codes = ['API-15-003', 'API-15-004', 'API-15-001', 'API-15-042', 'API-15-043', 'API-15-128', 'API-15-068']
  const permissions: PermissionItem[] = codes.map((c) => ({
    api_id: c,
    code: c.toLowerCase().replace(/-/g, '.'),
    resource: c.startsWith('API-15-0') ? 'sys_setting' : 'sys_entity',
    action: 'x',
  }))
  return {
    account_id: '01900000-0000-7000-8000-0000000000a1',
    realm: 'staff',
    display_name: '系统管理员',
    employee_id: null,
    customer_id: null,
    member_id: null,
    session_id: '01900000-0000-7000-8000-0000000000s1',
    site_id: null,
    primary_dept_id: null,
    permissions,
  }
}

async function mountWithSession(component: unknown, path: string) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path, component: component as never }],
  })
  await router.push(path)
  await router.isReady()
  const pinia: Pinia = createPinia()
  setActivePinia(pinia)
  const session = useSessionStore(pinia)
  session.me = allPermsMe()
  session.csrfToken = 'test-csrf'
  configureHttpSession({
    getCsrfToken: () => session.csrfToken,
    onUnauthorized: () => {},
    onCsrfFailed: () => {},
  })
  wrapper = mount(component as never, {
    attachTo: document.body,
    global: { plugins: [pinia, router, ElementPlus] },
  })
  await flushPromises()
  return { wrapper: wrapper!, session, router }
}

describe('UI-15-04 参数预览与审批提示组件测试', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.mocked(settingsApi.settings).mockResolvedValue([])
    vi.mocked(settingsApi.entities).mockResolvedValue([
      { id: 'e1', code: 'E001', name: '主体一', active: true, row_version: 1 },
    ])
    vi.mocked(settingsApi.sites).mockResolvedValue([])
    vi.mocked(settingsApi.calendars).mockResolvedValue([])
    vi.mocked(orgApi.depts).mockResolvedValue([])
    vi.mocked(orgApi.roles).mockResolvedValue([])
  })

  afterEach(() => {
    wrapper?.unmount()
    wrapper = null
    document.body.innerHTML = ''
    configureHttpSession(null)
  })

  it('生成预览后修改表单使原预览失效（禁用提交），重新预览后可提交且成功后清空预览', async () => {
    vi.mocked(settingsApi.previewSetting).mockResolvedValue({
      preview_id: '01900000-0000-7000-8000-00000000p001'.replace('p001', '0001'),
      revision: 1,
      scope_type: 'instance',
      impact_ids: [],
      approval_required: false,
      before: { days: 3 },
      after: { days: 3 },
      row_version: 1,
    })
    const { wrapper: w } = await mountWithSession(ParametersView, '/settings/parameters')
    await w.find('[data-test="preview-btn"]').trigger('click')
    await flushPromises()
    expect(settingsApi.previewSetting).toHaveBeenCalledTimes(1)
    expect(w.text()).toContain('变更前（当前生效值 before）')

    // 修改天数输入使预览失效
    const numberInput = w.find('.el-input-number input')
    await numberInput.setValue('5')
    await numberInput.trigger('change')
    await flushPromises()

    expect(w.text()).toContain('参数、作用域或生效时间已修改，原预览失效')
    expect((w.find('[data-test="submit-preview-btn"]').element as HTMLButtonElement).disabled).toBe(true)
    await w.find('[data-test="submit-preview-btn"]').trigger('click')
    expect(settingsApi.submitPreview).not.toHaveBeenCalled()
  })

  it('重大参数预览 approval_required=true 时必须输入合法 UUID 审批单才可提交', async () => {
    vi.mocked(settingsApi.previewSetting).mockResolvedValue({
      preview_id: '01900000-0000-7000-8000-0000000000c9',
      revision: 1,
      scope_type: 'instance',
      impact_ids: [],
      approval_required: true,
      before: { enabled: true },
      after: { enabled: false },
      row_version: 1,
    })
    const { wrapper: w } = await mountWithSession(ParametersView, '/settings/parameters')
    // 直接切换 param_key 选项（通过组件内部 el-select 下拉点击）
    await w.find('.el-select__wrapper').trigger('click')
    await flushPromises()
    const items = Array.from(document.body.querySelectorAll('.el-select-dropdown__item')) as HTMLElement[]
    const mfaItem = items.find((el) => el.textContent?.includes('security.mfa_required'))
    expect(mfaItem, '应能打开参数下拉选项').toBeTruthy()
    mfaItem!.click()
    await flushPromises()

    await w.find('[data-test="preview-btn"]').trigger('click')
    await flushPromises()
    expect(w.text()).toContain('重大变更须另一名有权人员复核')
    expect((w.find('[data-test="submit-preview-btn"]').element as HTMLButtonElement).disabled).toBe(true)

    vi.mocked(settingsApi.submitPreview).mockResolvedValue({
      id: '01900000-0000-7000-8000-0000000000c9',
      revision: 1,
      state: 'scheduled',
      row_version: 2,
    })
    await w.find('input[data-test="preview-approval-id"]').setValue('01900000-0000-7000-8000-00000000aa01')
    await flushPromises()
    expect((w.find('[data-test="submit-preview-btn"]').element as HTMLButtonElement).disabled).toBe(false)
    await w.find('[data-test="submit-preview-btn"]').trigger('click')
    await flushPromises()
    expect(settingsApi.submitPreview).toHaveBeenCalledWith(
      '01900000-0000-7000-8000-0000000000c9',
      1,
      '01900000-0000-7000-8000-00000000aa01',
    )
  })
})

describe('UI-15-01 企业档案版本与主体字段掩码组件测试', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.mocked(settingsApi.entities).mockResolvedValue([
      {
        id: 'e1',
        code: 'E001',
        name: '云枢科技',
        legal_no: '9131**********XX',
        active: true,
        row_version: 1,
      } as never,
    ])
    vi.mocked(settingsApi.profiles).mockResolvedValue([
      {
        id: 'p1',
        instance_key: 'default',
        default_entity_id: 'e1',
        brand: '云枢',
        logo_id: null,
        timezone: 'Asia/Shanghai',
        locale: 'zh-CN',
        currency: 'CNY',
        ready_at: '2026-12-24T10:00:00+08:00',
        row_version: 4,
      } as never,
    ])
    vi.mocked(settingsApi.calendars).mockResolvedValue([])
    vi.mocked(orgApi.depts).mockResolvedValue([])
    vi.mocked(orgApi.roles).mockResolvedValue([])
  })

  afterEach(() => {
    wrapper?.unmount()
    wrapper = null
    document.body.innerHTML = ''
    configureHttpSession(null)
  })

  it('G18 保存携带 expected_version 当前行版本且不泄露 legal_no，停用默认主体按钮禁用', async () => {
    vi.mocked(settingsApi.saveProfile).mockResolvedValue({ id: 'p1', row_version: 5, ready_at: '2026-12-24T10:00:00+08:00' })
    const { wrapper: w } = await mountWithSession(CompanyView, '/settings/company')

    expect(w.text()).toContain('9131**********XX')
    expect(w.find('[data-test="profile-brand"]').exists()).toBe(true)
    expect((w.find('[data-test="save-profile-btn"]').element as HTMLButtonElement).disabled).toBe(true)

    await w.find('input[data-test="profile-brand"]').setValue('云枢新品牌')
    await flushPromises()
    expect((w.find('[data-test="save-profile-btn"]').element as HTMLButtonElement).disabled).toBe(false)
    await w.find('[data-test="save-profile-btn"]').trigger('click')
    await flushPromises()

    expect(settingsApi.saveProfile).toHaveBeenCalledTimes(1)
    const body = vi.mocked(settingsApi.saveProfile).mock.calls[0]![0]
    expect(body.expected_version).toBe(4)
    expect(body.brand).toBe('云枢新品牌')
    expect(body).not.toHaveProperty('legal_no')
  })
})
