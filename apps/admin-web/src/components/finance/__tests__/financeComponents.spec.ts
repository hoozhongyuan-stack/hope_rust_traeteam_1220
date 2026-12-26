import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import ElementPlus from 'element-plus'
import { createPinia, setActivePinia } from 'pinia'
import FinActionDialog, { type FinActionKind, type FinActionTarget } from '@/components/finance/FinActionDialog.vue'
import FinConflictCard from '@/components/finance/FinConflictCard.vue'
import FinErrorAlert from '@/components/finance/FinErrorAlert.vue'
import FinStatusPill from '@/components/finance/FinStatusPill.vue'
import { ApiClientError, configureHttpSession } from '@/lib/http'
import { useSessionStore } from '@/stores/session'
import type { MeInfo } from '@/types/api'

vi.mock('@/lib/apiFinance', async (importOriginal) => {
  const orig = await importOriginal<typeof import('@/lib/apiFinance')>()
  return {
    ...orig,
    finApi: {
      bookPlan: vi.fn(),
      cancelPlan: vi.fn(),
      closePeriod: vi.fn(),
      bankAccountAction: vi.fn(),
      importAction: vi.fn(),
      claimAction: vi.fn(),
    },
    getFinRecord: vi.fn(),
    uploadFinanceFile: vi.fn(),
  }
})

vi.mock('@/lib/dialogs', () => ({
  confirmDiscardIfDirty: vi.fn(async () => true),
}))

import { finApi, getFinRecord } from '@/lib/apiFinance'

const U_CLAIM_1 = '11111111-1111-4111-8111-111111111111'
const U_CLAIM_2 = '22222222-2222-4222-8222-222222222222'
const U_EMP_OTHER = '33333333-3333-4333-8333-333333333333'
const U_EMP_ME = '44444444-4444-4444-8444-444444444444'

async function mountDialog(props: { kind: FinActionKind; items: FinActionTarget[]; title?: string; resource?: string; warnings?: string[] }): Promise<VueWrapper> {
  const w = mount(FinActionDialog, {
    attachTo: document.body,
    props: { ...props, modelValue: false },
    global: {
      plugins: [ElementPlus],
      stubs: { teleport: { template: '<div><slot /></div>' }, transition: false },
    },
  })
  await w.setProps({ modelValue: true })
  await flushPromises()
  return w
}

async function setFieldValue(wrapper: VueWrapper, index: number, value: string) {
  const areas = wrapper.findAll('textarea')
  expect(areas.length).toBeGreaterThan(index)
  await areas[index].setValue(value)
}

describe('UI-06-05 审批动作弹窗 FinActionDialog（API-06-028/029/030）契约断言', () => {
  let wrappers: VueWrapper[] = []

  beforeEach(() => {
    setActivePinia(createPinia())
    const session = useSessionStore()
    session.me = {
      account_id: 'acc-1',
      employee_id: U_EMP_ME,
      realm: 'staff',
      permissions: [
        { api_id: 'API-06-028', code: 'fin_claim:sm0612-1-a01', resource: 'fin_claim', action: 'sm0612-1-a01' },
        { api_id: 'API-06-029', code: 'fin_claim:sm0612-1-a02', resource: 'fin_claim', action: 'sm0612-1-a02' },
        { api_id: 'API-06-030', code: 'fin_claim:sm0612-1-a03', resource: 'fin_claim', action: 'sm0612-1-a03' },
      ],
    } as unknown as MeInfo
    configureHttpSession({ getCsrfToken: () => 'csrf-token', onUnauthorized: vi.fn(), onCsrfFailed: vi.fn() })
    vi.mocked(finApi.claimAction).mockReset()
    vi.mocked(getFinRecord).mockReset()
    vi.mocked(finApi.claimAction).mockResolvedValue({ data: {}, requestId: 'r-ok' })
  })

  afterEach(() => {
    for (const w of wrappers) w.unmount()
    wrappers = []
    document.body.innerHTML = ''
    configureHttpSession(null)
  })

  it('API-06-028 核实通过：Body 同时携带 conclusion 与 reason，If-Match 传 fin_claim.row_version', async () => {
    const w = await mountDialog({
      kind: 'claim-approve',
      resource: 'fin_claim',
      items: [{ id: U_CLAIM_1, label: '100.00', rowVersion: 5, meta: { applicant_id: U_EMP_OTHER } }],
    })
    wrappers.push(w)
    await setFieldValue(w, 0, '回单核对无误')
    await setFieldValue(w, 1, '付款方与合同方一致，同意认领')
    await w.find('[data-testid="action-submit-btn"]').trigger('click')
    await flushPromises()

    expect(finApi.claimAction).toHaveBeenCalledTimes(1)
    expect(vi.mocked(finApi.claimAction).mock.calls[0]).toEqual([
      U_CLAIM_1,
      'sm0612-1-a01',
      { reason: '回单核对无误', conclusion: '付款方与合同方一致，同意认领' },
      5,
      expect.any(String),
    ])
    expect(w.emitted('done')).toHaveLength(1)
    expect(w.emitted('done')?.[0]?.[0]).toMatchObject({ succeeded: 1, failed: 0 })
    expect(w.emitted('update:modelValue')?.at(-1)).toEqual([false])
  })

  it('API-06-029 驳回与 API-06-030 撤销：Body 绝不携带 conclusion；撤销不因申请人本人拦截', async () => {
    const wReject = await mountDialog({
      kind: 'claim-reject',
      items: [{ id: U_CLAIM_1, label: '100', rowVersion: 3, meta: { applicant_id: U_EMP_OTHER } }],
    })
    wrappers.push(wReject)
    expect(wReject.findAll('textarea')).toHaveLength(1) // 只有 reason 输入框
    await setFieldValue(wReject, 0, '资料不全退回补充')
    await wReject.find('[data-testid="action-submit-btn"]').trigger('click')
    await flushPromises()
    expect(vi.mocked(finApi.claimAction).mock.calls[0]).toEqual([
      U_CLAIM_1,
      'sm0612-1-a02',
      { reason: '资料不全退回补充' },
      3,
      expect.any(String),
    ])
    wReject.unmount()

    // 撤销：即便 applicant_id 就是当前登录人，也允许发起撤销请求（由服务端判余额前置）
    const wRevoke = await mountDialog({
      kind: 'claim-revoke',
      items: [{ id: U_CLAIM_2, label: '200', rowVersion: 9, meta: { applicant_id: U_EMP_ME } }],
    })
    wrappers.push(wRevoke)
    await setFieldValue(wRevoke, 0, '申请人主动撤销该笔认领')
    await wRevoke.find('[data-testid="action-submit-btn"]').trigger('click')
    await flushPromises()
    expect(vi.mocked(finApi.claimAction).mock.calls[1]).toEqual([
      U_CLAIM_2,
      'sm0612-1-a03',
      { reason: '申请人主动撤销该笔认领' },
      9,
      expect.any(String),
    ])
  })

  it('API-06-028/029 申请人自审前端拦截：显示 action-form-error 且不发送请求', async () => {
    const w = await mountDialog({
      kind: 'claim-approve',
      items: [{ id: U_CLAIM_1, label: '100', rowVersion: 1, meta: { applicant_id: U_EMP_ME } }],
    })
    wrappers.push(w)
    await setFieldValue(w, 0, '自审测试')
    await setFieldValue(w, 1, '自审结论')
    await w.find('[data-testid="action-submit-btn"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-testid="action-form-error"]').exists()).toBe(true)
    expect(w.find('[data-testid="action-form-error"]').text()).toContain('06_028_GUARD')
    expect(finApi.claimAction).not.toHaveBeenCalled()
  })

  it('批量/部分失败与 412：已成功项不重发；刷新版本后仅重试未成功项', async () => {
    vi.mocked(finApi.claimAction)
      .mockResolvedValueOnce({ data: {}, requestId: 'ok-1' })
      .mockRejectedValueOnce(new ApiClientError(412, 'STALE_VERSION', '版本已变更', 'r-412'))
      .mockResolvedValueOnce({ data: {}, requestId: 'ok-2' })
    vi.mocked(getFinRecord).mockResolvedValueOnce({ id: U_CLAIM_2, row_version: 12 })

    const w = await mountDialog({
      kind: 'claim-reject',
      items: [
        { id: U_CLAIM_1, label: '单1', rowVersion: 2, meta: { applicant_id: U_EMP_OTHER } },
        { id: U_CLAIM_2, label: '单2', rowVersion: 4, meta: { applicant_id: U_EMP_OTHER } },
      ],
    })
    wrappers.push(w)
    await setFieldValue(w, 0, '批量处理原因')
    await w.find('[data-testid="action-submit-btn"]').trigger('click')
    await flushPromises()

    expect(finApi.claimAction).toHaveBeenCalledTimes(2)
    expect(w.find('[data-testid="batch-result-summary"]').exists()).toBe(true)
    const firstDone = w.emitted('done')?.at(-1)?.[0] as { succeeded: number; failed: number }
    expect(firstDone).toMatchObject({ succeeded: 1, failed: 1 })
    // 失败弹窗不关闭
    expect(w.emitted('update:modelValue')).toBeUndefined()

    // 点“刷新未成功项版本”：只读未成功项 U_CLAIM_2，rowVersion 更新为 12
    const buttons = w.findAll('button')
    const refreshBtn = buttons.find((b) => b.text().includes('刷新未成功项版本'))
    expect(refreshBtn).toBeDefined()
    await refreshBtn!.trigger('click')
    await flushPromises()
    expect(getFinRecord).toHaveBeenCalledTimes(1)
    expect(getFinRecord).toHaveBeenCalledWith('fin_claim', U_CLAIM_2)

    // 点击“重试未成功项”：只发 1 次请求且 If-Match=12、幂等键与首次 U_CLAIM_2 的不同
    const firstKeyFor2 = vi.mocked(finApi.claimAction).mock.calls[1][4]
    const retryBtn = w.find('[data-testid="action-submit-btn"]')
    expect(retryBtn.text()).toContain('重试未成功项')
    await retryBtn.trigger('click')
    await flushPromises()
    expect(finApi.claimAction).toHaveBeenCalledTimes(3)
    const thirdCall = vi.mocked(finApi.claimAction).mock.calls[2]
    expect(thirdCall[0]).toBe(U_CLAIM_2)
    expect(thirdCall[3]).toBe(12)
    expect(thirdCall[4]).not.toBe(firstKeyFor2)
  })
})

describe('UI-06 公共组件：If-Match 对照卡、错误码提示与状态标签', () => {
  afterEach(() => {
    document.body.innerHTML = ''
  })

  it('FinConflictCard 双栏展示并发出 reload / keepLocal 事件，不自动提交', async () => {
    const w = mount(FinConflictCard, {
      props: {
        visible: true,
        localRows: [{ label: '本地版本', value: '3' }, { label: '本地金额', value: '100.00' }],
        serverRows: [{ label: '服务端版本', value: '4' }],
      },
      global: { plugins: [ElementPlus], stubs: { teleport: true } },
    })
    expect(w.find('[data-testid="if-match-conflict-card"]').exists()).toBe(true)
    expect(w.text()).toContain('本地版本')
    expect(w.text()).toContain('4')
    await w.find('[data-testid="conflict-reload"]').trigger('click')
    await w.find('[data-testid="conflict-keep-local"]').trigger('click')
    expect(w.emitted('reload')).toHaveLength(1)
    expect(w.emitted('keepLocal')).toHaveLength(1)

    await w.setProps({ visible: false })
    expect(w.find('[data-testid="if-match-conflict-card"]').exists()).toBe(false)
  })

  it('FinErrorAlert 区分 404、412、业务错误（无 route_gap 路由缺陷说明）、网络与 KEY_CONFLICT，不泄露堆栈', async () => {
    const w = mount(FinErrorAlert, {
      props: { error: new ApiClientError(404, 'NOT_FOUND', 'raw sql not found'), title: '详情' },
      global: { plugins: [ElementPlus], stubs: { teleport: true } },
    })
    expect(w.text()).toContain('该记录不存在或您无权查看（可能已被处理或不在当前主体范围）')
    expect(w.text()).not.toContain('raw sql not found')

    await w.setProps({ error: new ApiClientError(412, 'STALE_VERSION', 'stale') })
    expect(w.find('[data-testid="fin-error-alert"]').attributes('data-kind')).toBe('stale')
    await w.find('[data-testid="error-refresh"]').trigger('click')
    expect(w.emitted('refresh')).toHaveLength(1)

    await w.setProps({ error: new ApiClientError(422, '06_023_STATE', 'action not supported'), title: '计划取消' })
    expect(w.find('[data-testid="fin-error-alert"]').attributes('data-kind')).toBe('business')
    expect(w.text()).not.toContain('路由缺陷')
    expect(w.text()).not.toContain('03 路由')

    await w.setProps({ error: new ApiClientError(422, '06_024_STATE', 'only waiting can be cancelled'), title: '计划取消' })
    expect(w.find('[data-testid="fin-error-alert"]').attributes('data-code')).toBe('06_024_STATE')
    expect(w.find('[data-testid="fin-error-alert"]').attributes('data-kind')).toBe('business')
    expect(w.text()).toContain('booked')
    expect(w.text()).not.toContain('路由缺陷')

    await w.setProps({ error: new ApiClientError(409, '06_024_GUARD', 'guard failed'), title: '计划取消' })
    expect(w.find('[data-testid="fin-error-alert"]').attributes('data-code')).toBe('06_024_GUARD')
    expect(w.text()).toContain('active/replaced')
    expect(w.text()).toContain('草稿已保留')

    await w.setProps({ error: new ApiClientError(403, 'FORBIDDEN', 'forbidden'), title: '计划取消' })
    expect(w.find('[data-testid="fin-error-alert"]').attributes('data-kind')).toBe('forbidden')

    await w.setProps({ error: new ApiClientError(422, '06_008_APPROVAL', 'approval invalid'), title: '核销分配' })
    expect(w.find('[data-testid="fin-error-alert"]').attributes('data-code')).toBe('06_008_APPROVAL')
    expect(w.text()).toContain('客户预收')
    expect(w.text()).toContain('cross_contract')
    expect(w.text()).toContain('source_version')

    await w.setProps({ error: new ApiClientError(0, 'NETWORK_ERROR', '网络异常') })
    await w.find('[data-testid="error-retry"]').trigger('click')
    expect(w.emitted('retry')).toHaveLength(1)

    await w.setProps({ error: new ApiClientError(409, 'KEY_CONFLICT', 'idem conflict') })
    expect(w.find('[data-testid="fin-error-alert"]').attributes('data-kind')).toBe('key_conflict')

    await w.setProps({ error: null })
    expect(w.find('[data-testid="fin-error-alert"]').exists()).toBe(false)
  })

  it('API-06-024 plan-cancel 弹窗：200 取消后发出 done(succeeded=1) 并关闭，提示无后端路由缺陷说明', async () => {
    const cancelMock = vi.mocked(finApi.cancelPlan)
    cancelMock.mockReset()
    cancelMock.mockResolvedValue({ data: { id: U_CLAIM_1, status: 'cancelled', action_code: 'sm0602-1-a02', row_version: 5 }, requestId: 'req-cancel-200' } as never)
    const w = await mountDialog({
      kind: 'plan-cancel',
      resource: 'fin_plan',
      items: [{ id: U_CLAIM_1, label: '第 1 期 · 50000', rowVersion: 4 }],
    })
    expect(w.text()).toContain('active/replaced')
    expect(w.text()).toContain('06_024_STATE')
    expect(w.text()).not.toContain('路由缺陷')

    await setFieldValue(w, 0, '合同已签订补充变更 V2 生效，取消原未触发预测')
    await w.find('[data-testid="action-submit-btn"]').trigger('click')
    await flushPromises()

    expect(cancelMock).toHaveBeenCalledTimes(1)
    expect(cancelMock.mock.calls[0]).toEqual([U_CLAIM_1, { reason: '合同已签订补充变更 V2 生效，取消原未触发预测' }, 4, expect.any(String)])
    expect(w.emitted('done')?.[0]?.[0]).toMatchObject({ succeeded: 1, failed: 0 })
    expect(w.emitted('update:modelValue')?.at(-1)).toEqual([false])
    w.unmount()
  })

  it('API-06-024 plan-cancel 弹窗：409 06_024_GUARD 与 422 06_024_STATE 保留原因草稿且不关闭弹窗', async () => {
    const cancelMock = vi.mocked(finApi.cancelPlan)
    cancelMock.mockReset()
    cancelMock.mockRejectedValueOnce(new ApiClientError(409, '06_024_GUARD', '取消前置未满足', 'req-cancel-409'))
    const w = await mountDialog({
      kind: 'plan-cancel',
      resource: 'fin_plan',
      items: [{ id: U_CLAIM_1, label: '第 1 期 · 50000', rowVersion: 4 }],
    })
    await setFieldValue(w, 0, '尝试取消未生效变更计划')
    await w.find('[data-testid="action-submit-btn"]').trigger('click')
    await flushPromises()

    expect(w.emitted('done')?.[0]?.[0]).toMatchObject({ succeeded: 0, failed: 1 })
    expect(w.emitted('update:modelValue')?.at(-1)).not.toEqual([false])
    expect(w.find('[data-testid="fin-error-alert"]').attributes('data-code')).toBe('06_024_GUARD')
    expect(w.findAll('textarea')[0].element.value).toBe('尝试取消未生效变更计划')

    cancelMock.mockRejectedValueOnce(new ApiClientError(422, '06_024_STATE', 'booked 不可取消', 'req-cancel-422'))
    await w.find('[data-testid="action-submit-btn"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-testid="fin-error-alert"]').attributes('data-code')).toBe('06_024_STATE')
    expect(w.find('[data-testid="fin-error-alert"]').text()).not.toContain('路由缺陷')
    expect(w.findAll('textarea')[0].element.value).toBe('尝试取消未生效变更计划')
    w.unmount()
  })

  it('FinStatusPill 按枚举展示中文状态标签', () => {
    const w = mount(FinStatusPill, { props: { kind: 'claim', value: 'pending' }, global: { plugins: [ElementPlus] } })
    expect(w.text()).toContain('待核实')
  })
})
