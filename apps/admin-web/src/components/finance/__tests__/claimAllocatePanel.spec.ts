import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import ElementPlus from 'element-plus'
import { createPinia, setActivePinia } from 'pinia'
import ClaimAllocatePanel from '@/components/finance/ClaimAllocatePanel.vue'
import { ApiClientError, configureHttpSession } from '@/lib/http'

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
const APPROVAL_ID = '99999999-1111-4111-8111-111111111111'
const APPROVAL_ID_2 = '88888888-1111-4111-8111-111111111111'

describe('UI-06-06 核销分配面板 ClaimAllocatePanel（REQ-06 / API-06-008 / D-019）', () => {
  let claimAllocated = '0.00'
  let claimVersion = 2
  let claimContractId: string | null = null
  let wrappers: VueWrapper[] = []

  beforeEach(() => {
    setActivePinia(createPinia())
    configureHttpSession({ getCsrfToken: () => 'csrf-test', onCsrfFailed: () => undefined, onUnauthorized: () => undefined })
    claimAllocated = '0.00'
    claimVersion = 2
    claimContractId = null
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
          contract_id: claimContractId,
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
      claimAllocated = String(Number(claimAllocated) + 10000)
      claimVersion += 1
      return { data: { allocation_ids: [ALLOC_ID], remaining: String(25000 - Number(claimAllocated)) }, requestId: 'req-alloc-1' }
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
          FinApprovalField: {
            props: ['modelValue', 'binding', 'required'],
            emits: ['update:modelValue'],
            template:
              '<div class="stub-approval" data-testid="stub-approval-field" :data-required="String(required)">' +
              '<input data-testid="stub-approval-input" :value="modelValue" @input="$emit(\'update:modelValue\', $event.target.value)" />' +
              '</div>',
          },
          teleport: { template: '<div><slot /></div>' },
        },
      },
    })
    wrappers.push(w)
    await flushPromises()
    await w.get('[data-testid="allocation-panel"]').trigger('click')
    return w
  }

  it('D-019：客户预收（contract_id=NULL）缺 approval_id 前端拦截且不再提供勾选降级路径', async () => {
    const w = await mountPanel()
    await w.get('[data-testid="alloc-total-input"]').setValue('500.00')
    await flushPromises()

    expect(w.find('[data-testid="alloc-cross-approval-alert"]').exists()).toBe(true)
    expect(w.get('[data-testid="stub-approval-field"]').attributes('data-required')).toBe('true')
    const ackBox = w.findAll('.el-checkbox').find((c) => c.text().includes('客户预收跨合同场景') || c.text().includes('线下/受控授权依据'))
    expect(ackBox).toBeUndefined()
    expect(w.text()).not.toContain('服务端当前未强制消费')

    await w.get('[data-testid="alloc-open-confirm"]').trigger('click')
    await flushPromises()

    expect(finApi.allocateClaim).not.toHaveBeenCalled()
    expect(w.find('[data-testid="alloc-confirm-card"]').exists()).toBe(false)
    expect(w.get('[data-testid="alloc-form-error"]').text()).toContain('cross_contract')
    expect(w.get('[data-testid="alloc-form-error"]').text()).toContain('approval_id')
  })

  it('D-019：客户预收填写合法 approval_id 后提交携带 approval_id 与 If-Match，成功后保留 allocation_ids 面板', async () => {
    const w = await mountPanel()
    await w.get('[data-testid="alloc-total-input"]').setValue('10000.00')
    await w.get('[data-testid="stub-approval-input"]').setValue(APPROVAL_ID)
    await flushPromises()

    await w.get('[data-testid="alloc-open-confirm"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-testid="alloc-confirm-card"]').exists()).toBe(true)
    expect(w.get('[data-testid="alloc-confirm-card"]').text()).toContain('跨合同抵扣')

    await w.get('[data-testid="alloc-confirm-submit"]').trigger('click')
    await flushPromises()
    await flushPromises()

    expect(finApi.allocateClaim).toHaveBeenCalledTimes(1)
    const [cid, body, ver, idem] = vi.mocked(finApi.allocateClaim).mock.calls[0]
    expect(cid).toBe(CLAIM_ID)
    expect(ver).toBe(2)
    expect(typeof idem).toBe('string')
    expect(body).toEqual({
      period_id: PERIOD_ID,
      amount: '10000.00',
      approval_id: APPROVAL_ID,
    })
    expect('items' in body).toBe(false)

    expect(w.find('[data-testid="allocation-success-box"]').exists()).toBe(true)
    expect(w.get('[data-testid="allocation-success-box"]').text()).toContain(ALLOC_ID)
    expect(w.get('[data-testid="allocation-success-box"]').text()).toContain('15000')
    expect(w.emitted('submitted')).toHaveLength(1)
  })

  it('D-019：后端返回 422 06_008_APPROVAL 时 FinErrorAlert 显示真实审批提示、关闭确认卡并保留金额草稿', async () => {
    const w = await mountPanel()
    await w.get('[data-testid="alloc-total-input"]').setValue('600.00')
    await w.get('[data-testid="stub-approval-input"]').setValue(APPROVAL_ID)
    vi.mocked(finApi.allocateClaim).mockRejectedValueOnce(
      new ApiClientError(422, '06_008_APPROVAL', '跨合同抵扣审批单校验未通过', 'req-422-adv'),
    )
    await flushPromises()

    await w.get('[data-testid="alloc-open-confirm"]').trigger('click')
    await flushPromises()
    await w.get('[data-testid="alloc-confirm-submit"]').trigger('click')
    await flushPromises()
    await flushPromises()

    const errAlert = w.get('[data-testid="fin-error-alert"]')
    expect(errAlert.attributes('data-code')).toBe('06_008_APPROVAL')
    expect(errAlert.text()).toContain('req-422-adv')
    expect(errAlert.text()).toContain('客户预收')
    expect(errAlert.text()).toContain('cross_contract')
    expect(w.find('[data-testid="alloc-confirm-card"]').exists()).toBe(false)
    expect((w.get('[data-testid="alloc-total-input"]').element as HTMLInputElement).value).toBe('600.00')
    expect(w.find('[data-testid="allocation-success-box"]').exists()).toBe(false)

    // 更换审批单后重新确认提交可成功（4xx 拒绝后幂等键已轮换）
    await w.get('[data-testid="stub-approval-input"]').setValue(APPROVAL_ID_2)
    await flushPromises()
    await w.get('[data-testid="alloc-open-confirm"]').trigger('click')
    await flushPromises()
    await w.get('[data-testid="alloc-confirm-submit"]').trigger('click')
    await flushPromises()
    await flushPromises()

    expect(finApi.allocateClaim).toHaveBeenCalledTimes(2)
    expect(vi.mocked(finApi.allocateClaim).mock.calls[1][1].approval_id).toBe(APPROVAL_ID_2)
    expect(vi.mocked(finApi.allocateClaim).mock.calls[0][3]).not.toBe(vi.mocked(finApi.allocateClaim).mock.calls[1][3])
    expect(w.find('[data-testid="allocation-success-box"]').exists()).toBe(true)
  })

  it('同合同非客户预收（claim.contract_id 非空）同合同自动核销时 approval_id 非必填且不传', async () => {
    claimContractId = CONTRACT_ID
    const w = await mountPanel()
    await w.get('[data-testid="alloc-total-input"]').setValue('300.00')
    await flushPromises()

    expect(w.find('[data-testid="alloc-cross-approval-alert"]').exists()).toBe(false)
    expect(w.find('[data-testid="stub-approval-field"]').exists()).toBe(false)

    await w.get('[data-testid="alloc-open-confirm"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-testid="alloc-confirm-card"]').exists()).toBe(true)
    expect(w.get('[data-testid="alloc-confirm-card"]').text()).toContain('否（同合同）')

    await w.get('[data-testid="alloc-confirm-submit"]').trigger('click')
    await flushPromises()
    await flushPromises()

    expect(finApi.allocateClaim).toHaveBeenCalledTimes(1)
    const body = vi.mocked(finApi.allocateClaim).mock.calls[0][1]
    expect(body).toEqual({ period_id: PERIOD_ID, amount: '300.00' })
    expect('approval_id' in body).toBe(false)
  })
})
