import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import ElementPlus from 'element-plus'
import ReverseAllocationDialog from '@/components/finance/ReverseAllocationDialog.vue'
import { configureHttpSession } from '@/lib/http'

vi.mock('@/lib/apiFinance', async (importOriginal) => {
  const orig = await importOriginal<typeof import('@/lib/apiFinance')>()
  return {
    ...orig,
    finApi: { reverseAllocation: vi.fn() },
    getFinRecord: vi.fn(),
    findManyFinRecords: vi.fn(),
  }
})

vi.mock('@/lib/dialogs', () => ({ confirmDiscardIfDirty: vi.fn(async () => true) }))

import { finApi, findManyFinRecords, getFinRecord } from '@/lib/apiFinance'

const ORIG_ID = 'aaaaaaaa-1111-4111-8111-111111111111'
const CLAIM_ID = 'bbbbbbbb-1111-4111-8111-111111111111'
const AR_ID = 'cccccccc-1111-4111-8111-111111111111'
const PERIOD_ID = 'dddddddd-1111-4111-8111-111111111111'
const APPROVAL_ID = 'eeeeeeee-1111-4111-8111-111111111111'
const REV_ID = 'ffffffff-1111-4111-8111-111111111111'

describe('UI-06-06 反核销弹窗 ReverseAllocationDialog（REQ-06 / API-06-009）', () => {
  let wrappers: VueWrapper[] = []

  beforeEach(() => {
    configureHttpSession({ getCsrfToken: () => 'csrf-test', onCsrfFailed: () => undefined, onUnauthorized: () => undefined })
    vi.mocked(finApi.reverseAllocation).mockReset()
    vi.mocked(getFinRecord).mockReset()
    vi.mocked(findManyFinRecords).mockReset()

    vi.mocked(getFinRecord).mockImplementation(async (resource, id) => {
      if (resource === 'fin_allocation' && id === ORIG_ID) {
        return { id: ORIG_ID, amount: '3000', row_version: 1, claim_id: CLAIM_ID, ar_id: AR_ID, original_id: null }
      }
      return {}
    })

    // 模拟真实后端投影语义：列表模式（hydrateDetails:false）返回的行不含 original_id/starts_on，
    // 只有详情补全（hydrateDetails:true）才包含 original_id 与期间起止日期。
    vi.mocked(findManyFinRecords).mockImplementation(async (resource, _filters, options) => {
      if (resource === 'fin_allocation') {
        const full = [
          { id: ORIG_ID, amount: 3000, original_id: null, row_version: 1 },
          { id: REV_ID, amount: -1000, original_id: ORIG_ID, row_version: 1 },
          { id: '99999999-1111-4111-8111-111111111111', amount: -200, original_id: '22222222-2222-4222-8222-222222222222', row_version: 1 },
        ]
        return {
          items: options?.hydrateDetails ? full : full.map(({ id, amount }) => ({ id, amount })),
          truncated: false,
          detailErrors: {},
        }
      }
      if (resource === 'fin_period') {
        return {
          items: [
            options?.hydrateDetails
              ? { id: PERIOD_ID, status: 'open', starts_on: '2026-12-01', ends_on: '2026-12-31' }
              : { id: PERIOD_ID, status: 'open' },
          ],
          truncated: false,
          detailErrors: {},
        }
      }
      return { items: [], truncated: false, detailErrors: {} }
    })

    vi.mocked(finApi.reverseAllocation).mockResolvedValue({ data: { id: 'new-rev' }, requestId: 'req-rev-1' })
  })

  afterEach(() => {
    for (const w of wrappers) w.unmount()
    wrappers = []
    configureHttpSession(null)
  })

  it('REQ-06 API-06-009 列表投影不含 original_id/starts_on 时须补详情精确累计已冲回与开放期标签', async () => {
    const w = mount(ReverseAllocationDialog, {
      attachTo: document.body,
      props: { modelValue: false, allocation: { id: ORIG_ID, allocation_no: 'AL-1', amount: 3000, claim_id: CLAIM_ID, ar_id: AR_ID } },
      global: {
        plugins: [ElementPlus],
        stubs: {
          FinApprovalField: { props: ['modelValue', 'binding'], template: '<input class="stub-appr" @input="$emit(\'update:modelValue\', $event.target.value)" />' },
          teleport: { template: '<div><slot /></div>' },
          transition: false,
        },
      },
    })
    wrappers.push(w)
    await w.setProps({ modelValue: true })
    await flushPromises()

    // 必须以详情补全模式拉取 fin_allocation 与 fin_period
    expect(findManyFinRecords).toHaveBeenCalledWith('fin_allocation', expect.any(Object), expect.objectContaining({ hydrateDetails: true }))
    expect(findManyFinRecords).toHaveBeenCalledWith('fin_period', expect.any(Object), expect.objectContaining({ hydrateDetails: true }))

    const text = w.text()
    expect(text).toContain('已反冲 1000')
    expect(text).toContain('最大可冲金额')
    expect(text.replace(/\s+/g, '')).toContain('最大可冲金额2000')

    const amountInput = w.findAll('input').find((i) => i.attributes('placeholder')?.includes('正金额'))
    expect(amountInput).toBeTruthy()
    expect((amountInput!.element as HTMLInputElement).value).toBe('2000')

    // 填写审批单号与原因后提交：Body amount 为正金额字符串、带原单 row_version
    await w.find('.stub-appr').setValue(APPROVAL_ID)
    await w.find('textarea').setValue('部分冲回剩余 1500')
    await amountInput!.setValue('1500.00')
    await w.get('[data-testid="reverse-submit"]').trigger('click')
    await flushPromises()

    expect(finApi.reverseAllocation).toHaveBeenCalledTimes(1)
    const [id, body, ver] = vi.mocked(finApi.reverseAllocation).mock.calls[0]
    expect(id).toBe(ORIG_ID)
    expect(ver).toBe(1)
    expect(typeof body.amount).toBe('string')
    expect(Number(body.amount)).toBe(1500)
    expect(body.period_id).toBe(PERIOD_ID)
    expect(body.approval_id).toBe(APPROVAL_ID)
    expect(body.reason).toBe('部分冲回剩余 1500')
  })
})
