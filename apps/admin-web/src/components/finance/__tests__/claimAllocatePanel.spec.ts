import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import ElementPlus from 'element-plus'
import { createPinia, setActivePinia } from 'pinia'
import ClaimAllocatePanel from '@/components/finance/ClaimAllocatePanel.vue'
import { configureHttpSession } from '@/lib/http'

vi.mock('@/lib/apiFinance', async (importOriginal) => {
  const orig = await importOriginal<typeof import('@/lib/apiFinance')>()
  return {
    ...orig,
    finApi: { allocateClaim: vi.fn() },
    getFinRecord: vi.fn(),
    findManyFinRecords: vi.fn(),
  }
})

import { finApi, findManyFinRecords, getFinRecord } from '@/lib/apiFinance'

const CLAIM_ID = 'aaaaaaaa-1111-4111-8111-111111111111'
const RECEIPT_ID = 'bbbbbbbb-1111-4111-8111-111111111111'
const ACCOUNT_ID = 'cccccccc-1111-4111-8111-111111111111'
const PERIOD_ID = 'dddddddd-1111-4111-8111-111111111111'
const PLAN_ID = 'eeeeeeee-1111-4111-8111-111111111111'
const AR_ID = 'ffffffff-1111-4111-8111-111111111111'
const CONTRACT_ID = '12121212-1111-4111-8111-111111111111'
const ENTITY_ID = '13131313-1111-4111-8111-111111111111'
const CUSTOMER_ID = '14141414-1111-4111-8111-111111111111'
const ALLOC_ID = '15151515-1111-4111-8111-111111111111'

describe('UI-06-06 核销分配面板 ClaimAllocatePanel（REQ-06 / API-06-008）', () => {
  let claimAllocated = '0.00'
  let claimVersion = 2
  let wrappers: VueWrapper[] = []

  beforeEach(() => {
    setActivePinia(createPinia())
    configureHttpSession({ getCsrfToken: () => 'csrf-test', onCsrfFailed: () => undefined, onUnauthorized: () => undefined })
    claimAllocated = '0.00'
    claimVersion = 2
    vi.mocked(finApi.allocateClaim).mockReset()
    vi.mocked(getFinRecord).mockReset()
    vi.mocked(findManyFinRecords).mockReset()

    vi.mocked(getFinRecord).mockImplementation(async (resource) => {
      if (resource === 'fin_claim') {
        return {
          id: CLAIM_ID,
          status: 'approved',
          amount: '25000.00',
          allocated: claimAllocated,
          frozen: '0.00',
          refunded: '0.00',
          receipt_id: RECEIPT_ID,
          customer_id: CUSTOMER_ID,
          contract_id: null,
          row_version: claimVersion,
        }
      }
      if (resource === 'fin_receipt') return { id: RECEIPT_ID, currency: 'CNY', account_id: ACCOUNT_ID }
      if (resource === 'fin_bank_account') return { id: ACCOUNT_ID, entity_id: ENTITY_ID }
      if (resource === 'fin_plan') return { id: PLAN_ID, contract_id: CONTRACT_ID, entity_id: ENTITY_ID, currency: 'CNY', customer_id: CUSTOMER_ID }
      return {}
    })

    vi.mocked(findManyFinRecords).mockImplementation(async (resource, filters = {}) => {
      if (resource === 'fin_period') {
        return { items: [{ id: PERIOD_ID, status: 'open', starts_on: '2026-12-01', ends_on: '2026-12-31' }], truncated: false, detailErrors: {} }
      }
      if (resource === 'fin_receivable' && filters.status === 'unpaid') {
        const outstanding = String(50000 - Number(claimAllocated))
        return {
          items: [
            {
              id: AR_ID,
              ar_no: 'AR-TEST-001',
              plan_id: PLAN_ID,
              due_on: '2026-12-26',
              original_amount: '50000.00',
              allocated: claimAllocated,
              outstanding: `${outstanding}.00`,
              status: claimAllocated === '0.00' ? 'unpaid' : 'partial',
            },
          ],
          truncated: false,
          detailErrors: {},
        }
      }
      return { items: [], truncated: false, detailErrors: {} }
    })

    vi.mocked(finApi.allocateClaim).mockImplementation(async () => {
      claimAllocated = '10000.00'
      claimVersion = 3
      return { data: { allocation_ids: [ALLOC_ID], remaining: '15000' }, requestId: 'req-alloc-1' }
    })
  })

  afterEach(() => {
    for (const w of wrappers) w.unmount()
    wrappers = []
    configureHttpSession(null)
  })

  async function mountPanel(): Promise<VueWrapper> {
    const w = mount(ClaimAllocatePanel, {
      props: { claimId: CLAIM_ID },
      global: {
        plugins: [ElementPlus],
        stubs: {
          FinApprovalField: { props: ['modelValue', 'binding', 'required'], template: '<div class="stub-approval" />' },
          teleport: { template: '<div><slot /></div>' },
        },
      },
    })
    wrappers.push(w)
    await flushPromises()
    await w.get('[data-testid="allocation-panel"]').trigger('click')
    return w
  }

  it('REQ-06 API-06-008 分配成功后异步刷新候选余额不清空 allocation_ids 成功结果面板', async () => {
    const w = await mountPanel()
    await w.get('[data-testid="alloc-total-input"]').setValue('10000.00')
    await flushPromises()

    // 客户预收抵合同：未勾选确认时 openConfirm 前端拦截，不发请求
    await w.get('[data-testid="alloc-open-confirm"]').trigger('click')
    await flushPromises()
    expect(finApi.allocateClaim).not.toHaveBeenCalled()
    expect(w.get('[data-testid="alloc-form-error"]').text()).toContain('客户预收跨合同')

    const ackBox = w.findAll('.el-checkbox').find((c) => c.text().includes('客户预收跨合同场景'))
    expect(ackBox).toBeTruthy()
    await ackBox!.get('input[type="checkbox"]').setValue(true)
    await flushPromises()

    await w.get('[data-testid="alloc-open-confirm"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-testid="alloc-confirm-card"]').exists()).toBe(true)

    await w.get('[data-testid="alloc-confirm-submit"]').trigger('click')
    await flushPromises()
    await flushPromises()

    expect(finApi.allocateClaim).toHaveBeenCalledTimes(1)
    const [cid, body, ver, idem] = vi.mocked(finApi.allocateClaim).mock.calls[0]
    expect(cid).toBe(CLAIM_ID)
    expect(ver).toBe(2)
    expect(typeof idem).toBe('string')
    expect(body.amount).toBe('10000.00')
    expect(body.period_id).toBe(PERIOD_ID)
    expect('items' in body).toBe(false)
    expect('approval_id' in body).toBe(false)

    // 关键回归：submitAllocation 内部 await loadContext() 完成后成功框仍须可见并展示真实 allocation_ids 与 remaining
    expect(w.find('[data-testid="allocation-success-box"]').exists()).toBe(true)
    expect(w.get('[data-testid="allocation-success-box"]').text()).toContain(ALLOC_ID)
    expect(w.get('[data-testid="allocation-success-box"]').text()).toContain('15000')
    expect(w.emitted('submitted')).toHaveLength(1)
  })
})
