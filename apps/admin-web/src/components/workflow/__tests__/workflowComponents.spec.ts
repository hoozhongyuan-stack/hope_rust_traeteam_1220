import { afterEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import ElementPlus from 'element-plus'
import WfErrorAlert from '../WfErrorAlert.vue'
import WfTag from '../WfTag.vue'
import WfSmPanel from '../WfSmPanel.vue'
import EmployeeSelect from '../EmployeeSelect.vue'
import { listOrgEmployeesForPicker } from '@/lib/apiWorkflow'
import { workflowChildRoutes } from '@/router/workflowRoutes'

vi.mock('@/lib/apiWorkflow', async (importOriginal) => {
  const orig = await importOriginal<typeof import('@/lib/apiWorkflow')>()
  return { ...orig, listOrgEmployeesForPicker: vi.fn() }
})

describe('UI-10 通用错误提示组件 WfErrorAlert（REQ-10 / TECH §21 错误码与恢复）', () => {
  let wrappers: VueWrapper[] = []
  function mountAlert(props: InstanceType<typeof WfErrorAlert>['$props']) {
    const w = mount(WfErrorAlert, { props, global: { plugins: [ElementPlus] } })
    wrappers.push(w)
    return w
  }
  afterEach(() => {
    for (const w of wrappers) w.unmount()
    wrappers = []
  })

  it('412 STALE_VERSION 展示双栏对照与两个手动选择按钮，绝不自动合并提交', async () => {
    const w = mountAlert({
      error: { status: 412, code: 'STALE_VERSION', message: '版本过期', requestId: 'req-412' },
      compareRows: [{ field: 'reason', before: '本地新原因', after: '服务端旧原因', critical: false }],
      compareSourceNote: '重读 049 于 12:00',
    })
    expect(w.get('[data-test="wf-error-alert"]').attributes('data-error-code')).toBe('STALE_VERSION')
    expect(w.get('[data-test="stale-compare-card"]').text()).toContain('本地待提交值')
    const table = w.findAllComponents({ name: 'ElTable' }).find((t) => (t.props('data') as unknown[])?.length === 1)
    expect(table?.props('data')).toEqual([{ field: 'reason', before: '本地新原因', after: '服务端旧原因', critical: false }])
    expect(w.text()).toContain('req-412')

    await w.get('[data-test="stale-use-latest"]').trigger('click')
    expect(w.emitted('refresh')).toHaveLength(1)

    await w.get('[data-test="stale-discard"]').trigger('click')
    expect(w.emitted('discard')).toHaveLength(1)
    expect(w.emitted('close')).toHaveLength(1)
  })

  it('412 无对照行时展示占位说明，428 VERSION_REQUIRED 主按钮触发 refresh', async () => {
    const w412 = mountAlert({ error: { status: 412, code: 'STALE_VERSION', details: { current_row_version: 7 } } })
    expect(w412.find('[data-test="stale-compare-empty"]').exists()).toBe(true)
    expect(w412.find('[data-test="stale-compare-empty"]').text()).toContain('7')
    await w412.findAll('button').find((b) => b.text().includes('以最新版为基础重新编辑'))!.trigger('click')
    expect(w412.emitted('refresh')).toHaveLength(1)

    const w428 = mountAlert({ error: { status: 428, code: 'VERSION_REQUIRED', message: '缺 If-Match' } })
    expect(w428.text()).toContain('428')
    await w428.get('[data-test="wf-error-primary"]').trigger('click')
    expect(w428.emitted('refresh')).toHaveLength(1)
  })

  it('各 actionKind 主按钮精确 emit 对应恢复事件（retry/resetCursor/resetFilter/restoreFields/goVerify/routeMine/reauth/clear-hidden）', async () => {
    const cases: Array<[Record<string, unknown>, string, string]> = [
      [{ code: 'NETWORK_ERROR', status: 0, message: '断网' }, 'retry-network', 'retry'],
      [{ code: '10_027_CURSOR', status: 400 }, 'reset-cursor', 'resetCursor'],
      [{ code: '10_027_FILTER', status: 422, message: '' }, 'reset-filter', 'resetFilter'],
      [{ code: '10_011_RESTART_REQUIRED', status: 422 }, 'restore-fields', 'restoreFields'],
      [{ code: '10_013_RESULT_UNKNOWN', status: 422 }, 'go-verify', 'goVerify'],
      [{ code: '10_006_APPROVAL_DUP', status: 409 }, 'route-mine', 'routeMine'],
      [{ code: 'CSRF_REQUIRED_LOCAL', status: 0 }, 'reauth', 'reauth'],
      [{ code: '10_055_HIDDEN', status: 404 }, 'clear-hidden', 'refresh'],
      [{ code: '10_007_STATE', status: 422 }, 'refresh-version', 'refresh'],
    ]
    for (const [err, _kind, evt] of cases) {
      const w = mountAlert({ error: err })
      const btn = w.find('[data-test="wf-error-primary"]')
      expect(btn.exists()).toBe(true)
      await btn.trigger('click')
      expect(w.emitted(evt)).toHaveLength(1)
    }
  })

  it('本地预检错误（WfLocalValidationError / LOCAL_VALIDATION）提示未发送请求，主按钮仅关闭，issues 与字段定位可读', async () => {
    const localErr = Object.assign(new Error('缺少字段 amount'), { code: 'LOCAL_VALIDATION', status: 0, field: 'amount' })
    const w = mountAlert({ error: localErr })
    expect(w.text()).toContain('尚未发送请求')
    expect(w.findAll('button').some((b) => b.text() === '知道了')).toBe(true)
    await w.get('[data-test="wf-error-primary"]').trigger('click')
    expect(w.emitted('close')).toHaveLength(1)

    const iss = mountAlert({
      error: { code: 'INVALID_FIELD', status: 422, issues: [{ field: 'amount', message: '必填', row: 1 }] },
    })
    expect(iss.get('[data-test="wf-error-issues"]').text()).toContain('amount（第 1 行/节点）：必填')
    expect(mountAlert({ error: null }).find('[data-test="wf-error-alert"]').exists()).toBe(false)
  })
})

describe('UI-10 状态标签、状态机面板与员工选择器（REQ-10 / api.09.059 降级）', () => {
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('WfTag 渲染标签、编码与可选圆点', () => {
    const w = mount(WfTag, { props: { label: '审批中', type: 'primary', code: 'processing' }, global: { plugins: [ElementPlus] } })
    expect(w.text()).toContain('审批中')
    expect(w.text()).toContain('processing')
    expect(w.find('.wf-tag-dot').exists()).toBe(true)
    const w2 = mount(WfTag, { props: { label: '无点', dot: false }, global: { plugins: [ElementPlus] } })
    expect(w2.find('.wf-tag-dot').exists()).toBe(false)
  })

  it('WfSmPanel 按 smIds 展示关联边、当前状态（含布尔）与「当前可行」标记', async () => {
    const w = mount(WfSmPanel, { props: { smIds: ['SM1001-1'], currentState: true }, global: { plugins: [ElementPlus] } })
    await flushPromises()
    expect(w.text()).toContain('SM1001-1')
    if (!w.text().includes('SM1001-1-A01')) {
      await w.find('.el-collapse-item__header').trigger('click')
      await flushPromises()
    }
    const table = w.findComponent({ name: 'ElTable' })
    expect(table.exists()).toBe(true)
    expect((table.props('data') as Array<{ code: string }>).map((r) => r.code)).toEqual(['SM1001-1-A01', 'SM1001-1-A02'])
    expect(w.text()).toContain('当前状态：true')

    const wb = mount(WfSmPanel, { props: { smIds: ['SM1006-1'], currentState: false, title: '自定义' }, global: { plugins: [ElementPlus] } })
    await flushPromises()
    expect(wb.text()).toContain('自定义')
    expect(wb.text()).toContain('false')
    const wn = mount(WfSmPanel, { props: { smIds: ['SM1006-1'] }, global: { plugins: [ElementPlus] } })
    await flushPromises()
    expect(wn.text()).not.toContain('当前状态：')
  })

  it('EmployeeSelect：目录可用时排除 excludeIds 并支持手动 UUID 切换；目录无权限时降级手填且不弹错', async () => {
    const U1 = '11111111-1111-4111-8111-111111111111'
    const U2 = '22222222-2222-4222-8222-222222222222'
    vi.mocked(listOrgEmployeesForPicker).mockResolvedValue([
      { id: U1, name: '员工甲', staffNo: 'E01', state: 'active' },
      { id: U2, name: '员工乙', staffNo: 'E02', state: 'active' },
    ])
    const w = mount(EmployeeSelect, { props: { modelValue: U2, excludeIds: [U1] }, global: { plugins: [ElementPlus] } })
    await flushPromises()
    expect(w.text()).toContain('改用手动输入员工 UUID')
    expect(w.find('el-select-stub, .el-select').exists()).toBe(true)

    // 初始值不在候选内时自动进入手动模式
    vi.mocked(listOrgEmployeesForPicker).mockResolvedValueOnce([{ id: U2, name: '乙', staffNo: 'E02', state: 'active' }])
    const wManual = mount(EmployeeSelect, { props: { modelValue: '33333333-3333-4333-8333-333333333333' }, global: { plugins: [ElementPlus] } })
    await flushPromises()
    expect(wManual.text()).toContain('改用员工下拉选择')
    const input = wManual.find('input')
    await input.setValue('not-uuid')
    expect(wManual.emitted('update:modelValue')?.at(-1)).toEqual(['not-uuid'])
    expect(wManual.text()).toContain('UUID 格式不正确')
    // 切回下拉模式
    await wManual.findAll('.el-link').find((l) => l.text().includes('改用员工下拉选择'))!.trigger('click')
    expect(wManual.find('.el-select').exists()).toBe(true)

    // 无 api.09.059 权限 -> 静默降级手填 UUID
    vi.mocked(listOrgEmployeesForPicker).mockRejectedValueOnce(new Error('403'))
    const wNoDir = mount(EmployeeSelect, { props: { modelValue: '' }, global: { plugins: [ElementPlus] } })
    await flushPromises()
    expect(wNoDir.text()).toContain('api.09.059）当前未授权')
    expect(wNoDir.find('input').exists()).toBe(true)
  })
})

describe('UI-10 路由表绑定（api.10.* anyPermissions，不设置单一 meta.permission，不写死角色）', () => {
  it('8 个审批子路由编号、路径、组件加载器与权限元数据正确', async () => {
    expect(workflowChildRoutes).toHaveLength(8)
    for (const r of workflowChildRoutes) {
      expect(r.path).toMatch(/^approval\//)
      expect(r.meta?.uiCode).toMatch(/^UI-10-0[1-8]$/)
      expect(r.meta?.staffOnly).toBe(true)
      expect(r.meta?.permission).toBeUndefined()
      expect(Array.isArray(r.meta?.anyPermissions)).toBe(true)
      expect((r.meta?.anyPermissions as string[]).every((p) => p.startsWith('api.10.'))).toBe(true)
      expect(typeof r.component).toBe('function')
    }
  })
})
