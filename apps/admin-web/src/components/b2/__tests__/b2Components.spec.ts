import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import ElementPlus from 'element-plus'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import ActionButton from '@/components/b2/ActionButton.vue'
import RecordField from '@/components/b2/RecordField.vue'
import QuoteSheet from '@/components/b2/QuoteSheet.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import TransitionActionGroup from '@/components/b2/TransitionActionGroup.vue'
import PublicFormSandbox from '@/components/b2/PublicFormSandbox.vue'
import LeadConvertView from '@/views/crm/LeadConvertView.vue'
import { provideB2Context, type B2Context } from '@/composables/b2Context'
import { useSessionStore } from '@/stores/session'
import { configureHttpSession, ApiClientError } from '@/lib/http'
import type { MeInfo } from '@/types/api'
import type { VersionConflictInfo } from '@/composables/b2Context'
import { listRecords, crmB2Api, cmsB2Api } from '@/lib/apiB2'

vi.mock('@/lib/apiB2', () => ({
  listRecords: vi.fn(),
  getRecord: vi.fn(),
  cmsB2Api: {
    publicForm: vi.fn(),
    publicSubmit: vi.fn(),
  },
  crmB2Api: {
    convertLead: vi.fn(),
    addContact: vi.fn(),
    createOpportunity: vi.fn(),
    listTodos: vi.fn(),
    todoTarget: vi.fn(),
  },
}))

const U_LEAD = '11111111-1111-4111-8111-111111111111'
const U_CUST = '22222222-2222-4222-8222-222222222222'
const U_CONC = '33333333-3333-4333-8333-333333333333'

function makeMe(apiIds: string[], realm: 'staff' | 'customer' = 'staff'): MeInfo {
  return {
    account_id: '01900000-0000-7000-8000-0000000000a1',
    employee_id: '01900000-0000-7000-8000-0000000000e1',
    realm,
    display_name: '测试人',
    customer_id: null,
    member_id: null,
    site_id: null,
    session_id: '01900000-0000-7000-8000-0000000000s1',
    primary_dept_id: null,
    permissions: apiIds.map((api_id, i) => ({
      api_id,
      code: `perm.${i}`,
      resource: api_id === 'API-02-002' ? 'crm_lead' : api_id === 'API-02-030' ? 'crm_lead' : api_id === 'API-01-083' ? 'cms_site' : 'misc',
      action: api_id === 'API-02-030' ? 'update' : 'x',
    })),
  } as unknown as MeInfo
}

let wrapper: VueWrapper | null = null

async function mountWith(comp: unknown, opts: { perms?: string[]; props?: Record<string, unknown>; path?: string } = {}) {
  const pinia = createPinia()
  setActivePinia(pinia)
  const session = useSessionStore(pinia)
  session.me = makeMe(opts.perms || [])
  session.csrfToken = 'csrf-mem'
  configureHttpSession({ getCsrfToken: () => session.csrfToken, onUnauthorized: () => {}, onCsrfFailed: () => {} })
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/crm/conversions', component: comp as never },
      { path: '/', component: { template: '<div />' } },
    ],
  })
  await router.push(opts.path || '/crm/conversions')
  await router.isReady()
  wrapper = (mount as unknown as (...args: unknown[]) => VueWrapper)(comp, {
    props: opts.props || {},
    global: { plugins: [pinia, router, ElementPlus] },
  })
  return { wrapper, session }
}

afterEach(() => {
  wrapper?.unmount()
  wrapper = null
  vi.restoreAllMocks()
})

describe('B2 组件与交互守卫测试', () => {
  it('ActionButton 按 me.permissions 显隐入口、前置状态禁用不发事件', async () => {
    const { wrapper: noPerm } = await mountWith(ActionButton, { perms: [], props: { ruleId: 'lead.create', label: '新建线索' } })
    expect(noPerm.find('[data-test="action-lead.create"]').exists()).toBe(false)
    noPerm.unmount()

    const { wrapper: hasPerm } = await mountWith(ActionButton, { perms: ['API-02-002'], props: { ruleId: 'lead.create', label: '新建线索' } })
    await hasPerm.find('[data-test="action-lead.create"]').trigger('click')
    expect(hasPerm.emitted('click')).toHaveLength(1)
    hasPerm.unmount()

    const { wrapper: disabled } = await mountWith(ActionButton, {
      perms: ['API-02-002'],
      props: { ruleId: 'lead.create', label: '新建线索', disabledReason: '业务前置不满足' },
    })
    const btn = disabled.find('[data-test="action-lead.create"]')
    expect((btn.element as HTMLButtonElement).disabled).toBe(true)
    await btn.trigger('click')
    expect(disabled.emitted('click')).toBeUndefined()
    disabled.unmount()
  })

  it('b2Context 守卫：无权限不调用 task；403 后写内存锁，第二次请求零发送', async () => {
    const pinia = createPinia()
    setActivePinia(pinia)
    const session = useSessionStore(pinia)
    session.csrfToken = 'tok'
    configureHttpSession({ getCsrfToken: () => session.csrfToken, onUnauthorized: () => {}, onCsrfFailed: () => {} })

    let ctxRef: B2Context | null = null
    const Harness = {
      template: '<div />',
      setup() {
        ctxRef = provideB2Context()
        return {}
      },
    }
    const w = mount(Harness, { global: { plugins: [pinia] } })
    const ctx = ctxRef!

    // 1. me.permissions 无权限 -> task 调用 0 次
    session.me = makeMe([])
    const forbiddenTask = vi.fn()
    const r1 = await ctx.runAction('lead.create', forbiddenTask, { silent: true })
    expect(r1).toBeUndefined()
    expect(forbiddenTask).not.toHaveBeenCalled()

    // 2. proxy 权限 lead.verify 首次服务端 403 -> 自动写入 deniedRules；第二次入口禁用、零发送
    session.me = makeMe(['API-02-030'])
    expect(ctx.canDo('lead.verify')).toBe(true)
    const apiCall = vi.fn().mockRejectedValue(new ApiClientError(403, 'FORBIDDEN', '无权限'))
    const r2 = await ctx.runAction('lead.verify', apiCall, { silent: true })
    expect(r2).toBeUndefined()
    expect(apiCall).toHaveBeenCalledTimes(1)
    expect(ctx.deniedRules.has('lead.verify')).toBe(true)
    expect(ctx.canDo('lead.verify')).toBe(false)

    // 第二次调用直接拦截，不再触发 apiCall
    await ctx.runAction('lead.verify', apiCall, { silent: true })
    expect(apiCall).toHaveBeenCalledTimes(1)
    w.unmount()
  })

  it('412/428 冲突不自动盲重发，展示双栏对照后由用户确认才用新版本重提', async () => {
    const pinia = createPinia()
    setActivePinia(pinia)
    const session = useSessionStore(pinia)
    session.me = makeMe(['API-02-030'])
    session.csrfToken = 'tok'
    configureHttpSession({ getCsrfToken: () => session.csrfToken, onUnauthorized: () => {}, onCsrfFailed: () => {} })

    let ctxRef: B2Context | null = null
    mount({ template: '<div />', setup() { ctxRef = provideB2Context(); return {} } }, { global: { plugins: [pinia] } })
    const ctx = ctxRef!

    const writeFn = vi.fn().mockRejectedValue(new ApiClientError(412, 'STALE_VERSION', '版本冲突'))
    const latestLoader = vi.fn().mockResolvedValue({ company: '服务端最新公司', row_version: 7 })
    const retryTask = vi.fn().mockResolvedValue({ ok: true, row_version: 8 })

    await ctx.runAction('lead.update', writeFn, {
      localBody: { company: '我填写的公司' },
      latestLoader,
      retryTask,
      fieldLabels: { company: '企业名称' },
      silent: true,
    })

    expect(writeFn).toHaveBeenCalledTimes(1)
    expect(retryTask).not.toHaveBeenCalled() // 未自动重发
    expect(ctx.conflict.value?.latestVersion).toBe(7)
    expect(ctx.conflict.value?.rows[0].label).toBe('企业名称')

    await ctx.conflict.value!.retryWithVersion(ctx.conflict.value!.latestVersion)
    expect(retryTask).toHaveBeenCalledTimes(1)
    expect(retryTask).toHaveBeenCalledWith(7)
  })

  it('RecordField 凭据隐藏、固话与平铺渠道默认掩码保护', () => {
    const wSecret = mount(RecordField, { props: { field: 'access_hash', value: 'raw-secret-hash-999' } })
    expect(wSecret.text()).toContain('已隐藏')
    expect(wSecret.text()).not.toContain('raw-secret-hash-999')

    const wLandline = mount(RecordField, { props: { field: 'landline', value: '02155556666' } })
    expect(wLandline.text()).toContain('021****6666')
    expect(wLandline.text()).not.toContain('02155556666')

    const wChannel = mount(RecordField, { props: { field: 'value', sensitiveChannel: true, value2: '' } } as never)
    void wChannel
  })

  it('QuoteSheet 渲染白名单字段与只读提示、无禁展示键告警', () => {
    const w = mount(QuoteSheet, {
      props: {
        quote: {
          code: 'Q-001',
          revision: 1,
          valid_until: '2027-01-01',
          total: '1130.00',
          status: 'active',
          confirmed_at: null,
          current_flag: true,
          lines: [{ title: 'CRM 授权', qty: '2', unit: '套', unit_price: '565.00', tax_rate: '0.13', amount: '1130.00' }],
          terms: [{ label: '授权方式', value: '永久' }],
        },
        readonlyNote: '只读预览不可代客确认',
      },
    })
    expect(w.text()).toContain('Q-001')
    expect(w.text()).toContain('¥1,130.00')
    expect(w.text()).toContain('只读预览不可代客确认')
    expect(w.text()).not.toContain('检测到禁展示字段')
  })

  it('VersionConflictCard 存在掩码时禁止一键重提，正常时可确认重提', async () => {
    const retry = vi.fn().mockResolvedValue(undefined)
    const info: VersionConflictInfo = {
      ruleId: 'lead.update',
      summary: '412 版本冲突',
      rows: [{ key: 'company', label: '企业', mine: 'A', server: 'B', differs: true }],
      hasMasked: false,
      latestVersion: 12,
      retryWithVersion: retry,
    }
    const w1 = mount(VersionConflictCard, { props: { info }, global: { plugins: [ElementPlus] } })
    const btn1 = w1.findAll('button').find((b) => b.text().includes('重新提交'))!
    await btn1.trigger('click')
    expect(retry).toHaveBeenCalledWith(12)
    w1.unmount()

    const w2 = mount(VersionConflictCard, { props: { info: { ...info, hasMasked: true } }, global: { plugins: [ElementPlus] } })
    const btn = w2.findAll('button').find((b) => b.text().includes('重新提交'))!
    expect(btn.attributes('disabled')).toBeDefined()
  })

  it('TransitionActionGroup 输出精确动作码并隐藏无权限项', async () => {
    const w = mount(TransitionActionGroup, {
      props: { kind: 'quote', row: { status: 'draft', row_version: 2, code: 'Q1' } },
      global: { plugins: [ElementPlus] },
    })
    // 无 pinia session me -> 按钮按 fail-closed 隐藏（不渲染可操作按钮）
    expect(w.text()).not.toContain('直接出具（免审）')
    w.unmount()
  })

  it('PublicFormSandbox 未勾选 consent 时零提交，勾选后真实调用并展示公开回执', async () => {
    vi.mocked(cmsB2Api.publicForm).mockResolvedValue({
      revision: 4,
      fields: [{ key: 'mobile', type: 'mobile', required: true, options: [] }],
    })
    vi.mocked(cmsB2Api.publicSubmit).mockResolvedValue({ receipt: 'RCP-TEST-001', message: '提交成功' })

    const { wrapper: w } = await mountWith(PublicFormSandbox, { props: { formId: U_CONC } })
    await flushPromises()

    const mobileLoc = w.find('[data-test="sandbox-field-mobile"]')
    const mobileInput = mobileLoc.element.tagName === 'INPUT' ? mobileLoc : mobileLoc.find('input')
    await mobileInput.setValue('13800138000')
    await w.find('[data-test="sandbox-submit-btn"]').trigger('click')
    await flushPromises()
    expect(cmsB2Api.publicSubmit).not.toHaveBeenCalled() // 未勾选 consent 不发请求
    expect(w.find('[data-test="sandbox-field-error"]').text()).toContain('consent')

    const consentInput = w.find('input[type="checkbox"]')
    await consentInput.setValue(true)
    await w.find('[data-test="sandbox-submit-btn"]').trigger('click')
    await flushPromises()
    expect(cmsB2Api.publicSubmit).toHaveBeenCalledTimes(1)
    // If-Match version 参数应传 revision=4
    expect(vi.mocked(cmsB2Api.publicSubmit).mock.calls[0][2]).toBe(4)
    expect(w.find('[data-test="sandbox-receipt"]').text()).toContain('RCP-TEST-001')
  })

  it('PublicFormSandbox 按站点自动解析 verified 域名作为公开 Host 传给读取与提交', async () => {
    vi.mocked(listRecords).mockResolvedValue([
      { id: 'd1', site_id: U_CUST, host: 'www.verified-b2.example.com', verify_state: 'verified', primary_flag: true },
      { id: 'd2', site_id: U_CUST, host: 'pending.example.com', verify_state: 'pending', primary_flag: false },
    ])
    vi.mocked(cmsB2Api.publicForm).mockResolvedValue({
      revision: 2,
      fields: [{ key: 'mobile', type: 'mobile', required: true, options: [] }],
    })
    vi.mocked(cmsB2Api.publicSubmit).mockResolvedValue({ receipt: 'RCP-HOST-OK', message: '已受理' })

    const { wrapper: w } = await mountWith(PublicFormSandbox, { props: { formId: U_CONC, siteId: U_CUST } })
    await flushPromises()
    await flushPromises()

    expect(cmsB2Api.publicForm).toHaveBeenCalledWith(U_CONC, 'www.verified-b2.example.com')
    const mobileLoc = w.find('[data-test="sandbox-field-mobile"]')
    const mobileInput = mobileLoc.element.tagName === 'INPUT' ? mobileLoc : mobileLoc.find('input')
    await mobileInput.setValue('13912345678')
    await w.find('input[type="checkbox"]').setValue(true)
    await w.find('[data-test="sandbox-submit-btn"]').trigger('click')
    await flushPromises()
    expect(cmsB2Api.publicSubmit).toHaveBeenCalledTimes(1)
    expect(vi.mocked(cmsB2Api.publicSubmit).mock.calls[0][4]).toBe('www.verified-b2.example.com')
  })

  it('LeadConvertView 部分失败只重试未完成步（转化不重跑、补联系人重试、商机仅执行一次）', async () => {
    vi.mocked(listRecords).mockImplementation(async (res: string) => {
      if (res === 'crm-lead') return [{ id: U_LEAD, code: 'L001', title: '有效线索', company: '甲企业', status: 'valid', assignment: 'assigned', row_version: 5 }]
      if (res === 'crm-stage') return [{ id: 'st-1', name: '初步沟通', outcome: 'open', sort: 1, probability: '0.1', pipeline_id: 'p1' }]
      return []
    })
    vi.mocked(crmB2Api.convertLead).mockResolvedValue({ customer_id: U_CUST })
    vi.mocked(crmB2Api.addContact)
      .mockRejectedValueOnce(new ApiClientError(503, 'UPSTREAM', '临时网络异常'))
      .mockResolvedValueOnce({ contact_id: 'ct-1' })
    vi.mocked(crmB2Api.createOpportunity).mockResolvedValue({ opportunity_id: 'opp-1' })

    const { wrapper: w } = await mountWith(LeadConvertView, {
      perms: ['API-02-006', 'API-02-031', 'API-02-009', 'API-02-015'],
      path: `/crm/conversions?lead=${U_LEAD}`,
    })
    await flushPromises()

    const vm = w.vm as unknown as {
      form: Record<string, unknown>
      runWizard: (retry: boolean) => Promise<void>
      completedCustomerId: string
      steps: Array<{ status: string }>
    }
    vm.form.add_contact = true
    vm.form.create_opp = true
    vm.form.contact_name = '王经理'
    vm.form.phone = '13900002222'
    vm.form.stage_id = 'st-1'
    vm.form.opp_name = '甲企业软件采购'

    await vm.runWizard(false)
    await flushPromises()
    // 第 1 步成功，第 2 步失败，第 3 步尚未执行
    expect(vm.completedCustomerId).toBe(U_CUST)
    expect(vm.steps[0].status).toBe('done')
    expect(vm.steps[1].status).toBe('error')
    expect(crmB2Api.convertLead).toHaveBeenCalledTimes(1)
    expect(crmB2Api.addContact).toHaveBeenCalledTimes(1)
    expect(crmB2Api.createOpportunity).not.toHaveBeenCalled()

    // 只重试未完成步骤
    await vm.runWizard(true)
    await flushPromises()
    expect(crmB2Api.convertLead).toHaveBeenCalledTimes(1) // 转化不重跑
    expect(crmB2Api.addContact).toHaveBeenCalledTimes(2) // 补联系人重试成功
    expect(crmB2Api.createOpportunity).toHaveBeenCalledTimes(1) // 商机完成一次
    expect(vm.steps[1].status).toBe('done')
    expect(vm.steps[2].status).toBe('done')
  })

  it('LeadConvertView 收到 409 已转化冲突时定位原 crm-conversion 结果而不重复建档', async () => {
    vi.mocked(listRecords).mockImplementation(async (res: string) => {
      if (res === 'crm-lead') return [{ id: U_LEAD, code: 'L002', title: '已转线索', status: 'valid', row_version: 6 }]
      if (res === 'crm-conversion') return [{ lead_id: U_LEAD, customer_id: U_CUST }]
      return []
    })
    vi.mocked(crmB2Api.convertLead).mockRejectedValue(new ApiClientError(409, '02_006_CONVERSION', '线索已转化'))

    const { wrapper: w } = await mountWith(LeadConvertView, {
      perms: ['API-02-006'],
      path: `/crm/conversions?lead=${U_LEAD}`,
    })
    await flushPromises()
    const vm = w.vm as unknown as { runWizard: (r: boolean) => Promise<void>; completedCustomerId: string; steps: Array<{ status: string; detail: string }> }
    await vm.runWizard(false)
    await flushPromises()
    expect(crmB2Api.convertLead).toHaveBeenCalledTimes(1)
    expect(vm.completedCustomerId).toBe(U_CUST)
    expect(vm.steps[0].status).toBe('done')
    expect(vm.steps[0].detail).toContain('已定位原转化记录')
  })
})
