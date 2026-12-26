import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import ElementPlus from 'element-plus'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import FinancePlansView from '../FinancePlansView.vue'
import { ApiClientError, apiRequest } from '@/lib/http'
import { finApi, findManyFinRecords, getFinRecord, listFinPage } from '@/lib/apiFinance'
import { useSessionStore } from '@/stores/session'
import type { MeInfo } from '@/types/api'

vi.mock('@/lib/http', async (importOriginal) => {
  const orig = await importOriginal<typeof import('@/lib/http')>()
  return { ...orig, apiRequest: vi.fn() }
})

vi.mock('@/lib/apiFinance', async (importOriginal) => {
  const orig = await importOriginal<typeof import('@/lib/apiFinance')>()
  return {
    ...orig,
    finApi: { ...orig.finApi, cancelPlan: vi.fn(), bookPlan: vi.fn() },
    listFinPage: vi.fn(),
    getFinRecord: vi.fn(),
    findManyFinRecords: vi.fn(),
    fetchLookup: vi.fn(async () => ({ items: [], forbidden: false })),
  }
})

vi.mock('@/lib/dialogs', () => ({
  confirmDiscardIfDirty: vi.fn(async () => true),
}))

const PLAN_ID = 'aaaaaaaa-2222-4222-8222-222222222222'
const BOOKED_PLAN_ID = 'bbbbbbbb-2222-4222-8222-222222222222'
const CONTRACT_ID = '32000000-0000-4000-8000-000000000001'
const VERSION_ID = '34000000-0000-4000-8000-000000000001'

describe('UI-06-01 计划取消对齐 API-06-024（REQ-06 / D-019，无路由缺陷专项说明）', () => {
  let wrappers: VueWrapper[] = []
  let planStatus = 'waiting'
  let planVersion = 4
  let contractState = 'active'

  beforeEach(() => {
    setActivePinia(createPinia())
    planStatus = 'waiting'
    planVersion = 4
    contractState = 'active'

    const session = useSessionStore()
    session.me = {
      account_id: '20000000-0000-4000-8000-000000000002',
      employee_id: '10000000-0000-4000-8000-000000000002',
      realm: 'staff',
      permissions: [
        { api_id: 'API-06-041', code: 'fin_plan:list', resource: 'fin_plan', action: 'list' },
        { api_id: 'API-06-042', code: 'fin_trigger:list', resource: 'fin_trigger', action: 'list' },
        { api_id: 'API-06-066', code: 'fin_plan:read', resource: 'fin_plan', action: 'read' },
        { api_id: 'API-06-023', code: 'fin_plan:sm0602-1-a01', resource: 'fin_plan', action: 'sm0602-1-a01' },
        { api_id: 'API-06-024', code: 'fin_plan:sm0602-1-a02', resource: 'fin_plan', action: 'sm0602-1-a02' },
      ],
    } as unknown as MeInfo

    vi.mocked(apiRequest).mockReset()
    vi.mocked(apiRequest).mockImplementation(async (_method, path) => {
      if (String(path).includes('/ct-version/')) {
        return { data: { id: VERSION_ID, contract_id: CONTRACT_ID, revision: 1, state: 'active', currency: 'CNY', fixed_amount: '50000.00', payment_terms: [] }, requestId: 'r-ct-v' } as never
      }
      return { data: { id: CONTRACT_ID, contract_no: 'HT-CANCEL-01', legal_state: contractState, currency: 'CNY', customer_id: '31000000-0000-4000-8000-000000000001' }, requestId: 'r-ct-c' } as never
    })

    const planRow = (id: string, status: string, rv: number) => ({
      id,
      version_id: VERSION_ID,
      contract_id: CONTRACT_ID,
      customer_id: '31000000-0000-4000-8000-000000000001',
      entity_id: '01a2b003-a9dc-7b69-b9bc-afefc6d690c4',
      installment: 1,
      amount: '50000.00',
      due_on: '2027-01-31',
      status,
      row_version: rv,
    })

    vi.mocked(listFinPage).mockReset()
    vi.mocked(listFinPage).mockImplementation(async (resource) => {
      if (resource === 'fin_plan') {
        return {
          items: [planRow(PLAN_ID, planStatus, planVersion), planRow(BOOKED_PLAN_ID, 'booked', 2)],
          detailErrors: {},
          page: { has_more: false, next_cursor: null },
        } as never
      }
      return { items: [], detailErrors: {}, page: { has_more: false, next_cursor: null } } as never
    })

    vi.mocked(getFinRecord).mockReset()
    vi.mocked(getFinRecord).mockImplementation(async (resource, id) => {
      if (resource === 'fin_plan') {
        return planRow(String(id), String(id) === BOOKED_PLAN_ID ? 'booked' : planStatus, String(id) === BOOKED_PLAN_ID ? 2 : planVersion) as never
      }
      return { id: String(id) } as never
    })

    vi.mocked(findManyFinRecords).mockReset()
    vi.mocked(findManyFinRecords).mockResolvedValue({ items: [], truncated: false, detailErrors: {} } as never)

    vi.mocked(finApi.cancelPlan).mockReset()
    vi.mocked(finApi.cancelPlan).mockImplementation(async () => {
      planStatus = 'cancelled'
      planVersion += 1
      return { data: { id: PLAN_ID, status: 'cancelled', action_code: 'sm0602-1-a02', row_version: planVersion }, requestId: 'req-cancel-200' }
    })
  })

  afterEach(() => {
    for (const w of wrappers) w.unmount()
    wrappers = []
  })

  async function mountView(): Promise<VueWrapper> {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/finance/plans', component: FinancePlansView }],
    })
    await router.push({ path: '/finance/plans', query: { contract_id: CONTRACT_ID, version_id: VERSION_ID } })
    await router.isReady()
    const w = mount(FinancePlansView, {
      attachTo: document.body,
      global: {
        plugins: [ElementPlus, router],
        stubs: {
          CreatePlanDialog: true,
          UsageCreateDialog: true,
          teleport: { template: '<div><slot /></div>' },
        },
      },
    })
    wrappers.push(w)
    await flushPromises()
    return w
  }

  it('sm0602-1-a02 取消 200 后刷新计划列表、触发依据列表、合同上下文与已打开详情抽屉，已取消行不再显示取消按钮', async () => {
    const w = await mountView()
    const cancelBtns = w.findAll('[data-testid="plan-cancel-btn"]')
    expect(cancelBtns).toHaveLength(1) // 仅 waiting 行有取消按钮，booked 行无取消按钮

    // 打开计划详情抽屉（API-06-066）
    await w.findAll('button').find((b) => b.text() === '详情')!.trigger('click')
    await flushPromises()
    expect(w.find('[data-testid="plan-detail-drawer"]').exists()).toBe(true)

    const listCallsBefore = vi.mocked(listFinPage).mock.calls.length
    const planListBefore = vi.mocked(listFinPage).mock.calls.filter((c) => c[0] === 'fin_plan').length
    const triggerListBefore = vi.mocked(listFinPage).mock.calls.filter((c) => c[0] === 'fin_trigger').length
    const ctCallsBefore = vi.mocked(apiRequest).mock.calls.length

    await cancelBtns[0].trigger('click')
    await flushPromises()
    expect(w.text()).toContain('active/replaced')
    expect(w.text()).not.toContain('路由缺陷')

    await w.find('textarea').setValue('补充协议 V2 已生效，取消原未触发计划')
    await w.get('[data-testid="action-submit-btn"]').trigger('click')
    await flushPromises()
    await flushPromises()

    expect(finApi.cancelPlan).toHaveBeenCalledTimes(1)
    expect(vi.mocked(finApi.cancelPlan).mock.calls[0][2]).toBe(4)
    expect(vi.mocked(listFinPage).mock.calls.length).toBeGreaterThan(listCallsBefore)
    expect(vi.mocked(listFinPage).mock.calls.filter((c) => c[0] === 'fin_plan').length).toBeGreaterThan(planListBefore)
    expect(vi.mocked(listFinPage).mock.calls.filter((c) => c[0] === 'fin_trigger').length).toBeGreaterThan(triggerListBefore)
    expect(vi.mocked(apiRequest).mock.calls.length).toBeGreaterThan(ctCallsBefore)

    // 详情抽屉经 openDetail 重新拉取详情并回写最新 row_version 与 cancelled
    expect(vi.mocked(getFinRecord).mock.calls.some((c) => c[0] === 'fin_plan' && c[1] === PLAN_ID)).toBe(true)
    expect(w.get('[data-testid="plan-detail-drawer"]').text()).toContain('cancelled')
    expect(w.get('[data-testid="plan-detail-drawer"]').text()).toContain('5')
    expect(w.text()).not.toContain('后端路由缺陷')
  })

  it('取消返回 409 06_024_GUARD 时不伪造刷新成功、弹窗保留原因草稿并提示前置不满足（非路由缺陷）', async () => {
    vi.mocked(finApi.cancelPlan).mockRejectedValueOnce(new ApiClientError(409, '06_024_GUARD', '前置条件不满足', 'req-guard-409'))
    const w = await mountView()
    await w.find('[data-testid="plan-cancel-btn"]').trigger('click')
    await flushPromises()
    await w.find('textarea').setValue('尚无已生效变更')
    await w.get('[data-testid="action-submit-btn"]').trigger('click')
    await flushPromises()

    expect(w.find('[data-testid="fin-error-alert"]').attributes('data-code')).toBe('06_024_GUARD')
    expect(w.find('[data-testid="fin-error-alert"]').text()).toContain('req-guard-409')
    expect((w.find('textarea').element as HTMLTextAreaElement).value).toBe('尚无已生效变更')
    expect(w.text()).not.toContain('路由缺陷')
    expect(planStatus).toBe('waiting')
  })

  it('普通财务（无 API-06-024 / fin_plan:sm0602-1-a02）不显示任何取消入口', async () => {
    const session = useSessionStore()
    session.me = {
      ...session.me!,
      permissions: [
        { api_id: 'API-06-041', code: 'fin_plan:list', resource: 'fin_plan', action: 'list' },
        { api_id: 'API-06-066', code: 'fin_plan:read', resource: 'fin_plan', action: 'read' },
      ],
    } as unknown as MeInfo
    const w = await mountView()
    expect(w.find('[data-testid="plan-cancel-btn"]').exists()).toBe(false)
    expect(w.get('[data-testid="btn-batch-cancel"]').attributes('disabled')).toBeDefined()
  })
})
