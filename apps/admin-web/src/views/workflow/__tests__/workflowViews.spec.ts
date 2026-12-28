import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import ElementPlus from 'element-plus'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter, type Router } from 'vue-router'
import { ApiClientError } from '@/lib/http'
import { useSessionStore } from '@/stores/session'
import type { MeInfo } from '@/types/api'
import {
  createWfDelegation,
  createWfTemplate,
  createWfVersion,
  decideWfTask,
  disableWfTemplate,
  disableWfVersion,
  enableWfTemplate,
  getWfAction,
  getWfAttachment,
  getWfCc,
  getWfDelegation,
  getWfEdge,
  getWfExecution,
  getWfInstance,
  getWfNode,
  getWfPause,
  getWfSimulation,
  getWfStep,
  getWfTask,
  getWfTemplate,
  getWfVersion,
  getWfVersionEditor,
  listMyWfApplications,
  listMyWfCc,
  listMyWfTasks,
  listOrgEmployeesForPicker,
  listWfActions,
  listWfApprovalsByObject,
  listWfAttachments,
  listWfCcs,
  listWfDelegations,
  listWfEdges,
  listWfExecutions,
  listWfInstances,
  listWfNodes,
  listWfPauses,
  listWfSimulations,
  listWfSteps,
  listWfTasks,
  listWfTemplates,
  listWfVersions,
  markWfCcRead,
  pauseWfVersion,
  previewWfApproval,
  publishWfVersion,
  remindWfInstance,
  resumeWfInstance,
  resumeWfVersion,
  retryWfExecution,
  revokeWfDelegation,
  routeWfTask,
  simulateWfVersion,
  submitWfApproval,
  supplementWfApproval,
  terminateWfInstance,
  verifyWfExecution,
  withdrawWfApproval,
} from '@/lib/apiWorkflow'
import * as wfApi from '@/lib/apiWorkflow'
import { relaunchStorageKey } from '@/lib/workflowRules'
import WorkflowTemplatesView from '../WorkflowTemplatesView.vue'
import WorkflowSimulationView from '../WorkflowSimulationView.vue'
import ApprovalLaunchView from '../ApprovalLaunchView.vue'
import ApprovalMineView from '../ApprovalMineView.vue'
import ApprovalTasksView from '../ApprovalTasksView.vue'
import DelegationManageView from '../DelegationManageView.vue'
import CcTrackingView from '../CcTrackingView.vue'
import WorkflowExecutionsView from '../WorkflowExecutionsView.vue'

vi.mock('@/lib/apiWorkflow', async (importOriginal) => {
  const orig = await importOriginal<typeof import('@/lib/apiWorkflow')>()
  const mocked: Record<string, unknown> = { ...orig }
  for (const [k, v] of Object.entries(orig)) {
    if (typeof v === 'function') mocked[k] = vi.fn()
  }
  return mocked
})

const U_APPLICANT_ACC = 'aaaaaaaa-0000-4000-8000-000000000001'
const U_SELF_EMP = 'bbbbbbbb-0000-4000-8000-000000000001'
const U_EMP_OTHER = 'bbbbbbbb-0000-4000-8000-000000000002'
const TPL_ID = 'cccccccc-0000-4000-8000-000000000001'
const VER_ID = 'cccccccc-0000-4000-8000-000000000002'
const SIM_ID = 'cccccccc-0000-4000-8000-000000000003'
const INST_ID = 'dddddddd-0000-4000-8000-000000000001'
const TASK_ID = 'dddddddd-0000-4000-8000-000000000002'
const OBJ_ID = 'eeeeeeee-0000-4000-8000-000000000001'
const EXEC_UNKNOWN = 'ffffffff-0000-4000-8000-000000000001'
const EXEC_FAILED = 'ffffffff-0000-4000-8000-000000000002'
const FILE_ID = '12121212-0000-4000-8000-000000000001'
const DEL_ID = '13131313-0000-4000-8000-000000000001'
const CC_ID = '14141414-0000-4000-8000-000000000001'

const ALL_PERMS_10 = Array.from({ length: 56 }, (_, i) => `api.10.${String(i + 1).padStart(3, '0')}`)

function pageOf<T>(items: T[], nextCursor: string | null = null) {
  return { items, hasMore: Boolean(nextCursor), nextCursor, requestId: 'req-page' }
}

function apiErr(status: number, code: string, message = '业务失败'): ApiClientError {
  return new ApiClientError(status, code, message, `req-${code}`)
}

async function clickBtn(w: VueWrapper, selector: string) {
  const btn = w.get(selector)
  await btn.trigger('click')
  await flushPromises()
}

async function clickBtnByText(w: VueWrapper, text: string) {
  const btn = w.findAll('button').find((b) => b.text().includes(text))
  if (!btn) throw new Error(`Button with text "${text}" not found. Buttons: ${w.findAll('button').map((b) => b.text()).join(' | ')}`)
  await btn.trigger('click')
  await flushPromises()
}

async function checkByTest(w: VueWrapper, testId: string) {
  const el = w.get(`[data-test="${testId}"]`).find('input[type="checkbox"]')
  await el.setValue(true)
  await flushPromises()
}

async function checkByLabel(w: VueWrapper, text: string) {
  const box = w.findAll('.el-checkbox').find((c) => c.text().includes(text))
  if (!box) throw new Error(`Checkbox containing "${text}" not found`)
  await box.find('input[type="checkbox"]').setValue(true)
  await flushPromises()
}

async function setByPlaceholder(w: VueWrapper, placeholder: string, val: string) {
  const input = w.findAll('input').find((i) => i.attributes('placeholder') === placeholder)
  if (!input) throw new Error(`Input with placeholder "${placeholder}" not found`)
  await input.setValue(val)
  await flushPromises()
}

function nativeInputEl(w: VueWrapper, testId: string): HTMLInputElement | HTMLTextAreaElement {
  const found = w.get(`[data-test="${testId}"]`)
  const tag = (found.element as HTMLElement).tagName.toLowerCase()
  const el = tag === 'input' || tag === 'textarea' ? found.element : found.element.querySelector('input, textarea')
  if (!el) throw new Error(`No native input inside data-test=${testId}`)
  return el as HTMLInputElement | HTMLTextAreaElement
}

async function setByTest(w: VueWrapper, testId: string, val: string) {
  const el = nativeInputEl(w, testId)
  const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype
  Object.getOwnPropertyDescriptor(proto, 'value')!.set!.call(el, val)
  el.dispatchEvent(new Event('input', { bubbles: true }))
  await flushPromises()
}

function valByTest(w: VueWrapper, testId: string): string {
  return nativeInputEl(w, testId).value
}

function formItemError(w: VueWrapper, labelPart: string): string {
  const fi = w.findAllComponents({ name: 'ElFormItem' }).find((c) => String(c.props('label') || '').includes(labelPart))
  return String(fi?.props('error') || '')
}

describe('模块 10 八个页面关键交互与错误分支（REQ-10 / UI-10-01～08 / API-10-*）', () => {
  let wrappers: VueWrapper[] = []
  let router: Router

  function setPerms(perms: string[]) {
    const session = useSessionStore()
    session.me = {
      account_id: U_APPLICANT_ACC,
      employee_id: U_SELF_EMP,
      realm: 'staff',
      display_name: '测试员工',
      permissions: perms.map((code) => ({ code, api_id: '', resource: '', action: '' })),
    } as unknown as MeInfo
    session.csrfToken = 'csrf-test'
  }

  async function mountView(comp: unknown, path = '/approval', query: Record<string, string> = {}): Promise<VueWrapper> {
    router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/approval', component: { template: '<div />' } },
        { path: '/approval/:any(.*)*', component: { template: '<div />' } },
      ],
    })
    await router.push({ path, query })
    await router.isReady()
    const w = mount(comp as never, {
      attachTo: document.body,
      global: {
        plugins: [ElementPlus, router],
        stubs: {
          teleport: { template: '<div><slot /></div>' },
          transition: false,
        },
      },
    })
    wrappers.push(w)
    await flushPromises()
    return w
  }

  beforeEach(() => {
    setActivePinia(createPinia())
    vi.clearAllMocks()
    // 默认安全返回（避免未显式 mock 的调用访问真实网络）
    for (const [k, v] of Object.entries(wfApi)) {
      if (typeof v === 'function' && vi.isMockFunction(v)) {
        vi.mocked(v).mockResolvedValue({ data: { id: INST_ID, state: 'processing', row_version: 2 }, requestId: 'r' } as never)
        void k
      }
    }
    const listFns = [
      wfApi.listWfTemplates, wfApi.listWfVersions, wfApi.listWfNodes, wfApi.listWfEdges, wfApi.listWfSimulations, wfApi.listWfInstances,
      wfApi.listWfSteps, wfApi.listWfDelegations, wfApi.listWfTasks, wfApi.listWfActions, wfApi.listWfAttachments, wfApi.listWfCcs,
      wfApi.listWfPauses, wfApi.listWfExecutions, wfApi.listMyWfTasks, wfApi.listMyWfApplications, wfApi.listMyWfCc, wfApi.listWfApprovalsByObject,
    ]
    for (const f of listFns) vi.mocked(f).mockResolvedValue(pageOf([]) as never)
    vi.mocked(listOrgEmployeesForPicker).mockResolvedValue([])
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText: vi.fn(async () => undefined) },
      configurable: true,
    })
  })

  afterEach(() => {
    for (const w of wrappers) w.unmount()
    wrappers = []
  })

  // ---------- UI-10-03 发起审批 ----------
  it('UI-10-03：005 预览前本地校验 object_id；006 提交须勾选确认；10_006_APPROVAL_DUP 提供跳转我的申请且绝不自动重放', async () => {
    setPerms(['api.10.005', 'api.10.006'])
    vi.mocked(previewWfApproval).mockResolvedValue({
      data: { version_id: VER_ID, path: [{ node: 'ap1', roles: [], employees: [U_EMP_OTHER] }], warnings: [] },
    } as never)
    const w = await mountView(ApprovalLaunchView, '/approval/launch')

    await clickBtn(w, '[data-test="btn-preview"]')
    expect(previewWfApproval).not.toHaveBeenCalled()
    expect(w.get('[data-test="wf-error-alert"]').text()).toContain('UUID')

    await setByTest(w, 'launch-object-id', OBJ_ID)
    await clickBtn(w, '[data-test="btn-preview"]')
    expect(previewWfApproval).toHaveBeenCalledWith('ct_version', OBJ_ID, 'sm0303-1-a03', 1)
    expect(w.text()).toContain(VER_ID)

    await clickBtn(w, '[data-test="btn-open-submit"]')
    expect((w.get('[data-test="confirm-submit-launch"]').element as HTMLButtonElement).disabled).toBe(true)
    await checkByTest(w, 'submit-confirm-check')
    expect((w.get('[data-test="confirm-submit-launch"]').element as HTMLButtonElement).disabled).toBe(false)

    vi.mocked(submitWfApproval).mockRejectedValueOnce(apiErr(409, '10_006_APPROVAL_DUP', '已有在途审批'))
    await clickBtn(w, '[data-test="confirm-submit-launch"]')
    expect(submitWfApproval).toHaveBeenCalledTimes(1)
    expect(w.get('[data-test="submit-result-card"]').text()).toContain('10_006_APPROVAL_DUP')

    // 点击 WfErrorAlert 主按钮「前往我的申请查看进度」（route-mine）
    await clickBtn(w, '[data-test="submit-result-card"] [data-test="wf-error-primary"]')
    await flushPromises()
    expect(router.currentRoute.value.path).toBe('/approval/mine')
    expect(submitWfApproval).toHaveBeenCalledTimes(1)
  })

  it('UI-10-03：网络失败错误页重试沿用同参数，412 刷新仅重新预览不自动重提', async () => {
    setPerms(['api.10.005', 'api.10.006'])
    vi.mocked(previewWfApproval).mockResolvedValue({ data: { version_id: VER_ID, path: [] } } as never)
    vi.mocked(submitWfApproval)
      .mockRejectedValueOnce(apiErr(0, 'NETWORK_ERROR', '超时'))
      .mockResolvedValueOnce({ data: { id: INST_ID, number: 'AP-1', state: 'processing', row_version: 1 } } as never)
    const w = await mountView(ApprovalLaunchView, '/approval/launch')
    await setByTest(w, 'launch-object-id', OBJ_ID)
    await clickBtn(w, '[data-test="btn-open-submit"]')
    await checkByTest(w, 'submit-confirm-check')
    await clickBtn(w, '[data-test="confirm-submit-launch"]')
    expect(w.text()).toContain('沿用原幂等键重试')
    await clickBtnByText(w, '沿用原幂等键重试')
    expect(submitWfApproval).toHaveBeenCalledTimes(2)
    expect(w.find('[data-test="submit-result-card"]').text()).toContain(INST_ID)
  })

  // ---------- UI-10-05 待办审批与决定 ----------
  it('UI-10-05：014 遇 10_014_DELEGATE 自动清筛选重查一次；若仍 409 则保留黄条并停止自动重试', async () => {
    setPerms(['api.10.014'])
    vi.mocked(listMyWfTasks).mockRejectedValue(apiErr(409, '10_014_DELEGATE', '失效委托任务'))
    const w = await mountView(ApprovalTasksView, '/approval/tasks')
    expect(listMyWfTasks).toHaveBeenCalledTimes(2) // 首次 + 自动清筛选重查一次，绝不死循环
    expect(w.find('[data-test="delegate-stale-banner"]').exists()).toBe(true)

    // 用户手动点击「清除筛选重查」允许再次触发一次
    await clickBtn(w, '[data-test="delegate-stale-reload"]')
    expect(vi.mocked(listMyWfTasks).mock.calls.length).toBeGreaterThan(2)
  })

  it('UI-10-05：014 首次 10_014_DELEGATE 清筛选后成功则恢复列表；无 041 权限时快照区展示缺口提示', async () => {
    setPerms(['api.10.014', 'api.10.044', 'api.10.007'])
    const row = { id: TASK_ID, instance_id: INST_ID, instance_number: 'WF-100', state: 'pending', row_version: 4, node_name: '主管审批' }
    vi.mocked(listMyWfTasks)
      .mockRejectedValueOnce(apiErr(409, '10_014_DELEGATE', '失效委托'))
      .mockResolvedValueOnce(pageOf([row]))
    vi.mocked(getWfTask).mockResolvedValue({ data: row } as never)
    const w = await mountView(ApprovalTasksView, '/approval/tasks')
    expect(listMyWfTasks).toHaveBeenCalledTimes(2)
    expect(w.find('[data-test="delegate-stale-banner"]').exists()).toBe(false)
    expect(w.text()).toContain('WF-100')

    await clickBtnByText(w, '办理')
    expect(getWfTask).toHaveBeenCalledWith(TASK_ID)
    expect(getWfInstance).not.toHaveBeenCalled() // 无 041 不越权调用
    expect(w.get('[data-test="task-snapshot-box"]').text()).toContain('api.10.041')

    // 驳回无意见本地拦截，不发 007
    await clickBtn(w, '[data-test="decide-reject"]')
    expect(decideWfTask).not.toHaveBeenCalled()
    expect(formItemError(w, '审批意见')).toContain('审批意见必填')

    // 填意见后遇 10_007_TASK_DECIDED -> 本地锁定 + 保留意见可复制
    await setByTest(w, 'decide-opinion', '材料不齐，不同意')
    vi.mocked(decideWfTask).mockRejectedValueOnce(apiErr(409, '10_007_TASK_DECIDED', '已办'))
    await clickBtn(w, '[data-test="decide-reject"]')
    await checkByTest(w, 'decide-confirm-check')
    await clickBtn(w, '[data-test="confirm-decide"]')
    expect(decideWfTask).toHaveBeenCalledWith(TASK_ID, 'reject', '材料不齐，不同意', 4)
    expect(w.text()).toContain('任务已被办理（10_007_TASK_DECIDED）')
    expect((w.get('[data-test="decide-approve"]').element as HTMLButtonElement).disabled).toBe(true)
    expect(valByTest(w, 'decide-opinion')).toBe('材料不齐，不同意')
    await clickBtn(w, '[data-test="btn-copy-opinion"]')
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith('材料不齐，不同意')
  })

  it('UI-10-05：008 转交目标非 UUID 本地拦截；自审提示为后端 10_007_SELF_REVIEW 文案', async () => {
    setPerms(['api.10.014', 'api.10.044', 'api.10.007', 'api.10.008'])
    const row = { id: TASK_ID, instance_id: INST_ID, state: 'pending', row_version: 4 }
    vi.mocked(listMyWfTasks).mockResolvedValue(pageOf([row]))
    vi.mocked(getWfTask).mockResolvedValue({ data: row } as never)
    const w = await mountView(ApprovalTasksView, '/approval/tasks')
    await clickBtnByText(w, '办理')

    await clickBtn(w, '[data-test="btn-open-transfer"]')
    await setByTest(w, 'route-reason-input', '出差转交')
    // EmployeeSelect 在无目录时渲染手填 UUID input
    await setByPlaceholder(w, '请输入目标员工 UUID（org_employee.id）', 'not-uuid')
    await clickBtn(w, '[data-test="confirm-route"]')
    expect(routeWfTask).not.toHaveBeenCalled()
    expect(w.text()).toContain('合法 UUID')

    vi.mocked(routeWfTask).mockRejectedValueOnce(apiErr(422, '10_008_ROUTE_INVALID', '目标为申请人'))
    await setByPlaceholder(w, '请输入目标员工 UUID（org_employee.id）', U_EMP_OTHER)
    await clickBtn(w, '[data-test="confirm-route"]')
    expect(routeWfTask).toHaveBeenCalledWith(TASK_ID, 'transfer', U_EMP_OTHER, '出差转交', 4)
    expect(w.text()).toContain('转交/加签目标不合规')
  })

  it('UI-10-05：044 正常返回 200 详情可办理；同实例非本人 404 10_044_HIDDEN 以非故障 info 展示并引导刷新待办', async () => {
    setPerms(['api.10.014', 'api.10.044', 'api.10.007'])
    const row = { id: TASK_ID, instance_id: INST_ID, state: 'pending', row_version: 4, instance_number: 'WF-044-OK', node_name: '一级审批' }
    vi.mocked(listMyWfTasks).mockResolvedValue(pageOf([row]))
    vi.mocked(getWfTask).mockResolvedValue({ data: { ...row, instance_number: 'WF-044-OK' } } as never)
    const w = await mountView(ApprovalTasksView, '/approval/tasks')
    await clickBtnByText(w, '办理')
    expect(getWfTask).toHaveBeenCalledWith(TASK_ID)
    expect(w.findAll('[data-test="wf-error-alert"]').some((a) => a.attributes('data-error-code') === '10_044_HIDDEN')).toBe(false)
    expect((w.get('[data-test="decide-approve"]').element as HTMLButtonElement).disabled).toBe(false)

    vi.mocked(decideWfTask).mockResolvedValueOnce({ data: { state: 'approved' } } as never)
    await w.get('[data-test="decide-opinion"]').setValue('同意办理')
    await clickBtn(w, '[data-test="decide-approve"]')
    await checkByTest(w, 'decide-confirm-check')
    await clickBtn(w, '[data-test="confirm-decide"]')
    expect(decideWfTask).toHaveBeenCalledWith(TASK_ID, 'approve', '同意办理', 4)
    expect((w.get('[data-test="decide-approve"]').element as HTMLButtonElement).disabled).toBe(true)

    // 场景 2（3fcbfd2）：044 同实例非本人返回 404 10_044_HIDDEN -> 渲染 info 级隔离提示（非 error 故障样式）、不展示他人任务与办理按钮，点击主按钮刷新 014 待办
    const w2 = await mountView(ApprovalTasksView, '/approval/tasks')
    vi.mocked(getWfTask).mockRejectedValue(apiErr(404, '10_044_HIDDEN', '记录不存在或无权查看'))
    vi.mocked(listMyWfTasks).mockClear()
    await clickBtnByText(w2, '办理')
    const hiddenAlert = w2.findAll('[data-test="wf-error-alert"]').find((a) => a.attributes('data-error-code') === '10_044_HIDDEN')
    expect(hiddenAlert).toBeTruthy()
    expect(hiddenAlert!.find('.el-alert').classes()).toContain('el-alert--info')
    expect(hiddenAlert!.find('.el-alert').classes()).not.toContain('el-alert--error')
    expect(hiddenAlert!.text()).toContain('非系统故障')
    expect(w2.find('[data-test="decide-approve"]').exists()).toBe(false)

    await clickBtn(w2, '[data-test="wf-error-primary"]')
    expect(listMyWfTasks).toHaveBeenCalledTimes(1)
    expect(w2.find('[data-test="task-detail-notice"]').exists()).toBe(true)
    expect(w2.get('[data-test="task-detail-notice"]').text()).toContain('非系统故障')
  })

  it('UI-10-05：fa77e36 催办 050 带实例 row_version，成功进入 30 分钟冷却；429 10_050_REMIND_LIMIT 显示冷却警示且不自动重试', async () => {
    setPerms(['api.10.014', 'api.10.044', 'api.10.041', 'api.10.050'])
    const row = { id: TASK_ID, instance_id: INST_ID, state: 'pending', row_version: 2, instance_number: 'WF-REMIND' }
    vi.mocked(listMyWfTasks).mockResolvedValue(pageOf([row]))
    vi.mocked(getWfTask).mockResolvedValue({ data: row } as never)
    vi.mocked(getWfInstance).mockResolvedValue({ data: { id: INST_ID, state: 'processing', row_version: 6 } } as never)
    vi.mocked(remindWfInstance)
      .mockResolvedValueOnce({ data: { id: DEL_ID, reminded: 1, notified: 1, action_id: TASK_ID, row_version: 6, retry_at: new Date(Date.now() + 1700_000).toISOString() } } as never)

    const w = await mountView(ApprovalTasksView, '/approval/tasks')
    await clickBtnByText(w, '办理')
    await setByTest(w, 'remind-reason', '请优先处理')
    await clickBtn(w, '[data-test="btn-remind"]')
    expect(remindWfInstance).toHaveBeenCalledWith(INST_ID, '请优先处理', 6)
    expect(w.get('[data-test="remind-notice"]').text()).toContain('reminded=1')
    expect(w.get('[data-test="remind-notice"]').text()).toContain('notified=1')
    expect(w.get('[data-test="remind-result-summary"]').text()).toContain('notified')
    expect(w.find('[data-test="remind-cooldown-text"]').exists()).toBe(true)
    expect((w.get('[data-test="btn-remind"]').element as HTMLButtonElement).disabled).toBe(true)
    expect(w.text()).toContain('30 分钟冷却')

    // 手动输入其他实例（未冷却）触发服务端真实 429，带 retryAfter 进入冷却
    vi.mocked(getWfInstance).mockResolvedValue({ data: { id: TASK_ID, state: 'processing', row_version: 3 } } as never)
    await setByTest(w, 'remind-instance-id', TASK_ID)
    vi.mocked(remindWfInstance).mockRejectedValueOnce(Object.assign(apiErr(429, '10_050_REMIND_LIMIT', '30 分钟内已催办'), { retryAfter: '900', details: { retry_after_secs: 900 } }))
    await clickBtn(w, '[data-test="btn-remind"]')
    expect(remindWfInstance).toHaveBeenCalledTimes(2)
    const errAlert = w.findAll('[data-test="wf-error-alert"]').find((a) => a.attributes('data-error-code') === '10_050_REMIND_LIMIT')
    expect(errAlert).toBeTruthy()
    expect(errAlert!.text()).toContain('900')
    expect((w.get('[data-test="btn-remind"]').element as HTMLButtonElement).disabled).toBe(true)
  })

  it('UI-10-02：fa77e36 003 模拟返回真实 412 STALE_VERSION 时展示双栏，点击以最新版为基础仅刷新版本不自动重跑模拟', async () => {
    setPerms(['api.10.003', 'api.10.026', 'api.10.037'])
    const staleVer = { id: VER_ID, template_id: TPL_ID, revision: 1, state: 'draft', priority: 20, owner_id: U_SELF_EMP, row_version: 1 }
    const freshVer = { ...staleVer, row_version: 2 }
    vi.mocked(getWfVersion).mockResolvedValueOnce({ data: staleVer } as never).mockResolvedValue({ data: freshVer } as never)
    vi.mocked(listWfSimulations).mockResolvedValue(pageOf([]))
    vi.mocked(simulateWfVersion).mockRejectedValueOnce(
      new ApiClientError(412, 'STALE_VERSION', '原版本已失效', 'req-412', [], undefined, { current_row_version: 2 }),
    )
    const w = await mountView(WorkflowSimulationView, '/approval/simulation', { version_id: VER_ID, template_id: TPL_ID })
    await setByPlaceholder(w, '部门 UUID', U_EMP_OTHER)
    await setByPlaceholder(w, '主体 UUID', U_EMP_OTHER)
    await clickBtn(w, '[data-test="run-simulate"]')
    expect(simulateWfVersion).toHaveBeenCalledTimes(1)
    const alert = w.findAll('[data-test="wf-error-alert"]').find((a) => a.attributes('data-error-code') === 'STALE_VERSION')
    expect(alert).toBeTruthy()
    expect(alert!.text()).toContain('row_version=2')

    const refreshBtn = alert!.findAll('button').find((b) => b.text().includes('以最新版为基础重新编辑'))!
    await refreshBtn.trigger('click')
    await flushPromises()
    expect(vi.mocked(getWfVersion).mock.calls.length).toBeGreaterThanOrEqual(2)
    expect(simulateWfVersion).toHaveBeenCalledTimes(1) // 未自动重跑
    expect(w.find('[data-test="sim-refresh-notice"]').exists()).toBe(true)
    expect(w.findAll('input').some((i) => (i.element as HTMLInputElement).value === '6000.00')).toBe(true)
  })

  // ---------- UI-10-04 我的申请与补正 ----------
  it('UI-10-04：011 补正触发 10_011_RESTART_REQUIRED 可还原关键字段且不自动重提，由用户二次确认再提交；支持携带草稿重新发起', async () => {
    setPerms(['api.10.052', 'api.10.041', 'api.10.028', 'api.10.011', 'api.10.010'])
    const instRow = { id: INST_ID, number: 'WF-2026-01', resource: 'ct_version', object_id: OBJ_ID, action: 'sm0303-1-a03', state: 'return', row_version: 5, source_version: 2 }
    const detail = {
      ...instRow,
      form_snapshot: { fixed_amount: '6000.00', form: { fixed_amount: '7000.00', note: '补充说明' } },
    }
    vi.mocked(listMyWfApplications).mockResolvedValue(pageOf([instRow]))
    vi.mocked(getWfInstance).mockResolvedValue({ data: detail } as never)
    vi.mocked(supplementWfApproval)
      .mockRejectedValueOnce(apiErr(422, '10_011_RESTART_REQUIRED', '关键字段已改'))
      .mockResolvedValueOnce({ data: { id: INST_ID, state: 'processing', row_version: 6 } } as never)

    const w = await mountView(ApprovalMineView, '/approval/mine')
    expect(listMyWfApplications).toHaveBeenCalled()
    await clickBtnByText(w, '详情')
    await clickBtn(w, '[data-test="btn-supplement"]')
    expect(valByTest(w, 'supp-form-input')).toContain('7000.00')

    await clickBtn(w, '[data-test="confirm-supplement"]')
    expect(supplementWfApproval).toHaveBeenCalledTimes(1)
    expect(w.text()).toContain('10_011_RESTART_REQUIRED')

    // 点击「还原关键字段为非改值」：只改本地表单，不发请求
    await clickBtn(w, '[data-test="wf-error-primary"]')
    expect(supplementWfApproval).toHaveBeenCalledTimes(1)
    const restoredText = valByTest(w, 'supp-form-input')
    expect(restoredText).toContain('6000.00')
    expect(restoredText).not.toContain('7000.00')
    expect(restoredText).toContain('补充说明')

    // 手动再次提交 -> 成功关闭
    await clickBtn(w, '[data-test="confirm-supplement"]')
    expect(supplementWfApproval).toHaveBeenCalledTimes(2)
    expect(vi.mocked(supplementWfApproval).mock.calls[1][1]).toMatchObject({ fixed_amount: '6000.00', note: '补充说明' })

    // 重新发起草稿：写 sessionStorage（带 prior_id）并跳转发起页
    await clickBtn(w, '[data-test="btn-supplement"]')
    await clickBtn(w, '[data-test="btn-relaunch-from-supp"]')
    expect(router.currentRoute.value.path).toBe('/approval/launch')
    expect(router.currentRoute.value.query.fromRelaunch).toBe('1')
    const rawDraft = sessionStorage.getItem(relaunchStorageKey(U_APPLICANT_ACC))
    expect(rawDraft).toBeTruthy()
    expect(JSON.parse(String(rawDraft))).toMatchObject({ resource: 'ct_version', prior_id: INST_ID, object_id: OBJ_ID })
  })

  it('UI-10-04：010 撤回原因必填、If-Match 取最新读取 row_version；成功撤回后刷新详情', async () => {
    setPerms(['api.10.052', 'api.10.041', 'api.10.010'])
    const instRow = { id: INST_ID, number: 'WF-9', resource: 'ct_version', state: 'processing', row_version: 2, object_id: OBJ_ID }
    vi.mocked(listMyWfApplications).mockResolvedValue(pageOf([instRow]))
    vi.mocked(getWfInstance)
      .mockResolvedValueOnce({ data: instRow } as never)
      .mockResolvedValueOnce({ data: { ...instRow, row_version: 7 } } as never) // openWithdraw 重读 041
      .mockResolvedValue({ data: { ...instRow, state: 'withdrawn', row_version: 8 } } as never)
    vi.mocked(withdrawWfApproval).mockResolvedValue({ data: { state: 'withdrawn', row_version: 8 } } as never)

    const w = await mountView(ApprovalMineView, '/approval/mine')
    await clickBtnByText(w, '详情')
    await clickBtn(w, '[data-test="btn-withdraw"]')
    expect((w.get('[data-test="confirm-withdraw"]').element as HTMLButtonElement).disabled).toBe(true)
    await setByTest(w, 'withdraw-reason-input', '重复申请，主动撤回')
    vi.mocked(withdrawWfApproval).mockClear()
    await clickBtn(w, '[data-test="confirm-withdraw"]')
    expect(withdrawWfApproval).toHaveBeenCalledWith(INST_ID, '重复申请，主动撤回', 7)
    expect(w.text()).toContain('withdrawn')
  })

  // ---------- UI-10-06 限时委托 ----------
  it('UI-10-06：009 创建本地预检拦截自委托/通配/坏部门 UUID；053 撤销需确认勾选与原因', async () => {
    setPerms(['api.10.029', 'api.10.043', 'api.10.009', 'api.10.053'])
    const now = new Date()
    const future = new Date(now.getTime() + 7 * 24 * 3600 * 1000).toISOString()
    const nowIso = now.toISOString()
    const delRow = { id: DEL_ID, from_id: U_SELF_EMP, to_id: U_EMP_OTHER, starts_at: nowIso, ends_at: future, row_version: 3 }
    vi.mocked(listWfDelegations).mockResolvedValue(pageOf([delRow]))
    vi.mocked(createWfDelegation).mockResolvedValue({ data: { id: DEL_ID } } as never)
    vi.mocked(revokeWfDelegation).mockResolvedValue({ data: { revoked_at: nowIso } } as never)

    const w = await mountView(DelegationManageView, '/approval/delegations')
    await clickBtn(w, '[data-test="btn-open-create-delegation"]')
    expect((w.get('[data-test="confirm-create-delegation"]').element as HTMLButtonElement).disabled).toBe(true)

    // 自委托校验（EmployeeSelect 降级为 UUID 输入）
    await setByPlaceholder(w, '请输入目标员工 UUID（org_employee.id）', U_SELF_EMP)
    expect(w.text()).toContain('不能将审批权限委托给本人')
    expect((w.get('[data-test="confirm-create-delegation"]').element as HTMLButtonElement).disabled).toBe(true)

    // 合法受托人 + 部门 UUID 校验失败提示
    await setByPlaceholder(w, '请输入目标员工 UUID（org_employee.id）', U_EMP_OTHER)
    expect((w.get('[data-test="confirm-create-delegation"]').element as HTMLButtonElement).disabled).toBe(false)
    await setByPlaceholder(w, '选填：限定委托适用的申请部门 UUID 列表', 'bad-dept')
    await clickBtn(w, '[data-test="confirm-create-delegation"]')
    expect(createWfDelegation).not.toHaveBeenCalled()
    expect(w.text()).toContain('bad-dept')
    await setByPlaceholder(w, '选填：限定委托适用的申请部门 UUID 列表', '')

    // 撤销：必须勾选确认 + 原因非空才调 053
    await clickBtn(w, '[data-test="btn-revoke-delegation"]')
    expect((w.get('[data-test="confirm-revoke-delegation"]').element as HTMLButtonElement).disabled).toBe(true)
    await setByTest(w, 'revoke-reason-input', '人员返岗收回委托')
    expect((w.get('[data-test="confirm-revoke-delegation"]').element as HTMLButtonElement).disabled).toBe(true) // 未勾选确认
    await checkByLabel(w, '本人确认撤销该委托')
    await clickBtn(w, '[data-test="confirm-revoke-delegation"]')
    expect(revokeWfDelegation).toHaveBeenCalledWith(DEL_ID, '人员返岗收回委托', 3)
  })

  it('UI-10-06：无 api.10.029 权限不调用 029 列表，展示按 ID 撤销降级面板', async () => {
    setPerms(['api.10.053'])
    const w = await mountView(DelegationManageView, '/approval/delegations')
    expect(listWfDelegations).not.toHaveBeenCalled()
    expect(w.find('[data-test="delegation-no-list-perm"]').exists()).toBe(true)
    const input = w.get('[data-test="delegation-no-list-perm"] input')
    await input.setValue(DEL_ID)
    expect((w.get('[data-test="btn-revoke-by-id"]').element as HTMLButtonElement).disabled).toBe(false)
    await clickBtn(w, '[data-test="btn-revoke-by-id"]')
    expect(w.find('[data-test="confirm-revoke-delegation"]').exists()).toBe(true)
  })

  // ---------- UI-10-07 抄送与追踪 ----------
  it('UI-10-07：自动已读默认关闭，手动标记 055 已读不触发 007 审批；047 404 清空详情', async () => {
    setPerms(['api.10.054', 'api.10.047', 'api.10.055', 'api.10.031', 'api.10.034'])
    const ccRow = { id: CC_ID, instance_id: INST_ID, recipient_id: U_APPLICANT_ACC, read_at: null, row_version: 2 }
    vi.mocked(listMyWfCc).mockResolvedValue(pageOf([ccRow]))
    vi.mocked(getWfCc).mockResolvedValue({ data: { ...ccRow, content: '知会正文' } } as never)
    vi.mocked(markWfCcRead).mockResolvedValue({ data: { ...ccRow, read_at: '2026-12-27T12:00:00Z' } } as never)

    const w = await mountView(CcTrackingView, '/approval/cc', { cc_id: CC_ID })
    await flushPromises()
    expect(getWfCc).toHaveBeenCalledWith(CC_ID)
    expect(markWfCcRead).not.toHaveBeenCalled() // 默认不自动已读

    await clickBtn(w, '[data-test="btn-mark-cc-read"]')
    expect(markWfCcRead).toHaveBeenCalledWith(CC_ID, 2)
    expect(decideWfTask).not.toHaveBeenCalled()
    expect(w.get('[data-test="cc-detail-side"]').text()).toContain('已读')
    expect(w.text()).toContain('不代表已审批同意')
  })

  it('UI-10-07：047 404 HIDDEN 清空详情不残留旧正文；056 非法原单 UUID 本地拦截', async () => {
    setPerms(['api.10.054', 'api.10.047', 'api.10.056'])
    const ccRow = { id: CC_ID, instance_id: INST_ID, read_at: null, row_version: 2 }
    vi.mocked(listMyWfCc).mockResolvedValue(pageOf([ccRow]))
    vi.mocked(getWfCc).mockRejectedValueOnce(apiErr(404, '10_047_HIDDEN', '不可见'))
    const w = await mountView(CcTrackingView, '/approval/cc', { cc_id: CC_ID })
    await flushPromises()
    expect(w.get('[data-test="cc-detail-side"]').text()).not.toContain(ccRow.instance_id)

    await clickBtn(w, '[data-test="btn-query-byobject"]')
    expect(listWfApprovalsByObject).not.toHaveBeenCalled()
    expect(w.text()).toContain('object_id 须为合法 UUID')

    vi.mocked(listWfApprovalsByObject).mockResolvedValue(pageOf([{ id: INST_ID, number: 'WF-8', state: 'processing' }]))
    await setByTest(w, 'byobject-oid', OBJ_ID)
    await clickBtn(w, '[data-test="btn-query-byobject"]')
    expect(listWfApprovalsByObject).toHaveBeenCalledWith('ct_version', OBJ_ID, expect.objectContaining({ limit: 20 }))
  })

  // ---------- UI-10-08 批准后执行核实 ----------
  it('UI-10-08：unknown 仅开放 012 且禁用 013 重试；10_012_PROOF_CONFLICT 保留 business_ref 与弹窗；并发 10_012_STATE 重读后关闭面板', async () => {
    setPerms(['api.10.035', 'api.10.049', 'api.10.012', 'api.10.013', 'api.10.032'])
    const store: Record<string, Record<string, unknown>> = {
      [EXEC_UNKNOWN]: { id: EXEC_UNKNOWN, instance_id: INST_ID, state: 'unknown', row_version: 2, operation_key: 'op-1', business_ref: null },
    }
    vi.mocked(listWfExecutions).mockImplementation(async (f) => {
      const state = f && 'state' in f ? String(f.state) : ''
      const items = Object.values(store).filter((r) => !state || r.state === state)
      return pageOf(items) as never
    })
    vi.mocked(getWfExecution).mockImplementation(async (id) => ({ data: { ...store[id] } } as never))
    vi.mocked(listWfAttachments).mockResolvedValue(pageOf([]))
    vi.mocked(verifyWfExecution)
      .mockRejectedValueOnce(apiErr(409, '10_012_PROOF_CONFLICT', '回执冲突'))
      .mockRejectedValueOnce(apiErr(409, '10_012_STATE', '已被核实'))

    const w = await mountView(WorkflowExecutionsView, '/approval/executions', { execution_id: EXEC_UNKNOWN })
    expect(getWfExecution).toHaveBeenCalledWith(EXEC_UNKNOWN)
    expect(w.find('[data-test="btn-retry-disabled-unknown"]').exists()).toBe(true)
    expect((w.get('[data-test="btn-open-verify"]').element as HTMLButtonElement).disabled).toBe(false)
    expect((w.get('[data-test="btn-retry-disabled-unknown"]').element as HTMLButtonElement).disabled).toBe(true)

    await clickBtn(w, '[data-test="btn-open-verify"]')
    await setByTest(w, 'verify-evidence-input', FILE_ID)
    await setByTest(w, 'verify-business-ref', 'BANK-REF-999')
    await checkByTest(w, 'verify-confirm-check')
    await clickBtn(w, '[data-test="btn-submit-verify"]')
    expect(verifyWfExecution).toHaveBeenCalledWith(EXEC_UNKNOWN, FILE_ID, 'BANK-REF-999', 2)
    expect(w.find('[data-test="verify-conflict-banner"]').exists()).toBe(true)
    expect(valByTest(w, 'verify-business-ref')).toBe('BANK-REF-999')

    // 第二次提交触发 10_012_STATE（并发已被他人核实成功）-> 自动重读 049 发现非 unknown -> 关闭弹窗并提示
    store[EXEC_UNKNOWN].state = 'success'
    await clickBtn(w, '[data-test="btn-submit-verify"]')
    expect(w.text()).toContain('已被其他复核人核实完毕')
  })

  it('UI-10-08：012 核实成功响应不含 business_ref 时，留空提交后重读 049 展示服务端回填的规范 business_ref', async () => {
    setPerms(['api.10.035', 'api.10.049', 'api.10.012'])
    const store: Record<string, Record<string, unknown>> = {
      [EXEC_UNKNOWN]: { id: EXEC_UNKNOWN, instance_id: INST_ID, state: 'unknown', row_version: 1, operation_key: 'op-bref', business_ref: null },
    }
    vi.mocked(listWfExecutions).mockResolvedValue(pageOf([store[EXEC_UNKNOWN]]) as never)
    vi.mocked(getWfExecution).mockImplementation(async () => ({ data: { ...store[EXEC_UNKNOWN] } } as never))
    vi.mocked(listWfAttachments).mockResolvedValue(pageOf([]))
    vi.mocked(verifyWfExecution).mockImplementation(async () => {
      store[EXEC_UNKNOWN].state = 'success'
      store[EXEC_UNKNOWN].business_ref = `ct_version:${OBJ_ID}`
      store[EXEC_UNKNOWN].row_version = 2
      // 后端 012 实际返回结构：不含 business_ref
      return { data: { id: EXEC_UNKNOWN, execution_id: EXEC_UNKNOWN, state: 'success', row_version: 2, action_code: 'sm1014-1-a04' } } as never
    })

    const w = await mountView(WorkflowExecutionsView, '/approval/executions', { execution_id: EXEC_UNKNOWN })
    await clickBtn(w, '[data-test="btn-open-verify"]')
    await setByTest(w, 'verify-evidence-input', FILE_ID)
    await checkByTest(w, 'verify-confirm-check')
    await clickBtn(w, '[data-test="btn-submit-verify"]')
    expect(verifyWfExecution).toHaveBeenCalledWith(EXEC_UNKNOWN, FILE_ID, null, 1)
    expect(w.get('[data-test="exec-page-notice"]').text()).toContain(`ct_version:${OBJ_ID}`)
    expect(w.get('[data-test="exec-page-notice"]').text()).not.toContain('business_ref：—')
  })

  it('UI-10-08：013 遇 10_013_RESULT_UNKNOWN 切换引导卡并可转 012；遇 10_013_SOURCE_STALE 关闭弹窗提示原单已变', async () => {
    setPerms(['api.10.035', 'api.10.049', 'api.10.012', 'api.10.013'])
    const row = { id: EXEC_FAILED, instance_id: INST_ID, state: 'failed', row_version: 4, operation_key: 'op-fail' }
    vi.mocked(listWfExecutions).mockResolvedValue(pageOf([row]))
    vi.mocked(getWfExecution).mockResolvedValue({ data: row } as never)
    vi.mocked(retryWfExecution)
      .mockRejectedValueOnce(apiErr(422, '10_013_RESULT_UNKNOWN', '结果未知'))
      .mockRejectedValueOnce(apiErr(409, '10_013_SOURCE_STALE', '原单已变'))

    const w = await mountView(WorkflowExecutionsView, '/approval/executions', { execution_id: EXEC_FAILED })
    expect((w.get('[data-test="btn-open-retry"]').element as HTMLButtonElement).disabled).toBe(false)
    await clickBtn(w, '[data-test="btn-open-retry"]')
    await setByTest(w, 'retry-reason-input', '网关恢复重发')
    await clickBtn(w, '[data-test="btn-submit-retry"]')
    expect(retryWfExecution).toHaveBeenCalledWith(EXEC_FAILED, '网关恢复重发', 4)
    expect(w.find('[data-test="retry-unknown-guide"]').exists()).toBe(true)

    // 点击引导卡内「去核实」按钮 -> 转 012 核实弹窗
    vi.mocked(getWfExecution).mockResolvedValue({ data: { ...row, state: 'unknown', row_version: 5 } } as never)
    await clickBtnByText(w, '转核实处理')
    expect(w.find('[data-test="verify-dialog"]').text()).toContain('人工核实执行结果')
  })

  it('UI-10-08：013 遇 10_013_SOURCE_STALE 关闭重试弹窗并展示原单已变横幅（无强制忽略开关）', async () => {
    setPerms(['api.10.035', 'api.10.049', 'api.10.012', 'api.10.013'])
    const row = { id: EXEC_FAILED, instance_id: INST_ID, state: 'failed', row_version: 4, operation_key: 'op-fail' }
    vi.mocked(listWfExecutions).mockResolvedValue(pageOf([row]))
    vi.mocked(getWfExecution).mockResolvedValue({ data: row } as never)
    vi.mocked(retryWfExecution).mockRejectedValueOnce(apiErr(409, '10_013_SOURCE_STALE', '原单已变'))

    const w = await mountView(WorkflowExecutionsView, '/approval/executions', { execution_id: EXEC_FAILED })
    await clickBtn(w, '[data-test="btn-open-retry"]')
    await setByTest(w, 'retry-reason-input', '再次尝试')
    await clickBtn(w, '[data-test="btn-submit-retry"]')
    expect(w.get('[data-test="exec-page-notice"]').text()).toContain('10_013_SOURCE_STALE')
    expect(w.get('[data-test="exec-page-notice"]').text()).toContain('不提供')
  })

  it('UI-10-08：无 api.10.035 列表权限时不请求列表，支持按 ID 直达详情；非 unknown 状态（如 running）禁用核实按钮', async () => {
    setPerms(['api.10.049', 'api.10.012', 'api.10.013'])
    const runningRow = { id: EXEC_UNKNOWN, instance_id: INST_ID, state: 'running', row_version: 3 }
    vi.mocked(getWfExecution).mockResolvedValue({ data: runningRow } as never)
    const w = await mountView(WorkflowExecutionsView, '/approval/executions', { execution_id: EXEC_UNKNOWN })
    expect(listWfExecutions).not.toHaveBeenCalled()
    expect(w.find('[data-test="exec-table"]').exists()).toBe(false)
    expect(w.find('[data-test="btn-open-verify"]').exists()).toBe(false)
    const runningBtn = w.findAll('button').find((b) => b.text().includes('执行中暂不可人工核实'))
    expect(runningBtn).toBeTruthy()
    expect((runningBtn!.element as HTMLButtonElement).disabled).toBe(true)
  })

  // ---------- UI-10-02 模拟路径与发布 ----------
  it('UI-10-01：节点 name 与已声明 field_modes 可编辑并随 002 提交，未声明 field_modes 字段本地预检拦截', async () => {
    setPerms(['api.10.022', 'api.10.002', 'api.10.023', 'api.10.036', 'api.10.051', 'api.10.037'])
    const tpl = { id: TPL_ID, code: 'TPL-FM', name: '字段权限模板', resource: 'ct_version', action: 'sm0303-1-a03', active: true, owner_id: U_SELF_EMP, row_version: 5 }
    vi.mocked(listWfTemplates).mockResolvedValue(pageOf([tpl]))
    vi.mocked(getWfTemplate).mockResolvedValue({ data: tpl } as never)
    vi.mocked(listWfVersions).mockResolvedValue(pageOf([]))
    vi.mocked(createWfVersion).mockResolvedValue({ data: { id: VER_ID } } as never)

    const w = await mountView(WorkflowTemplatesView, '/approval/templates', { template_id: TPL_ID })
    await clickBtn(w, '[data-test="open-editor-fresh"]')
    await w.get('[data-node-code="approve_1"]').trigger('click')
    await flushPromises()
    await setByTest(w, 'node-name-input', '总经理特批')
    await setByTest(w, 'editor-form-spec', '{"fields":["amount"]}')

    const selects = w.findAll('[data-test="node-field-mode-select"]')
    expect(selects.length).toBeGreaterThanOrEqual(1)
    // 选择 amount 的 field mode 为 masked（原生 select 或组件 update）
    const amountSelect = w.findAllComponents({ name: 'ElSelect' }).find((s) => s.props('dataField') === 'amount' || s.attributes('data-field') === 'amount')
    expect(amountSelect).toBeTruthy()
    amountSelect!.vm.$emit('update:modelValue', 'masked')
    await flushPromises()

    // 给审批节点选人使其可保存
    const empSelect = w.findAllComponents({ name: 'ElSelect' }).find((s) => s.props('multiple') === true)!
    empSelect.vm.$emit('update:modelValue', [U_EMP_OTHER])
    empSelect.vm.$emit('change', [U_EMP_OTHER])
    await flushPromises()
    expect((w.get('[data-test="submit-create-version"]').element as HTMLButtonElement).disabled).toBe(false)
    await clickBtn(w, '[data-test="submit-create-version"]')
    expect(createWfVersion).toHaveBeenCalledTimes(1)
    const [, body] = vi.mocked(createWfVersion).mock.calls[0]
    const nodes = body.nodes as Array<Record<string, unknown>>
    expect(nodes[1].name).toBe('总经理特批')
    expect(nodes[1].field_modes).toEqual({ amount: 'masked' })
  })

  it('UI-10-02：样本缺关键字段本地标 LOCAL_VALIDATION 不伪造假服务端码且不发 003；通过后填入 004 发布候选', async () => {
    setPerms(['api.10.003', 'api.10.004', 'api.10.026', 'api.10.037'])
    const verRow = { id: VER_ID, template_id: TPL_ID, revision: 1, state: 'draft', priority: 20, owner_id: U_SELF_EMP, row_version: 3 }
    vi.mocked(getWfVersion).mockResolvedValue({ data: verRow } as never)
    vi.mocked(listWfSimulations).mockResolvedValue(pageOf([]))
    vi.mocked(simulateWfVersion).mockResolvedValue({
      data: { simulation_id: SIM_ID, passed: true, trace: [{ node: 'start' }, { node: 'ap1' }], issues: [] },
    } as never)
    vi.mocked(publishWfVersion).mockRejectedValueOnce(apiErr(409, '10_004_MATCH_CONFLICT', '复核人与编制人相同'))

    const w = await mountView(WorkflowSimulationView, '/approval/simulation', { version_id: VER_ID, template_id: TPL_ID })
    expect(getWfVersion).toHaveBeenCalledWith(VER_ID)

    // 清空部门（样本缺 dept_id）触发本地预检，不发 003
    const deptInput = w.findAll('input').find((i) => (i.element as HTMLInputElement).value === '')!
    expect(deptInput).toBeTruthy()
    await clickBtn(w, '[data-test="run-simulate"]')
    expect(simulateWfVersion).not.toHaveBeenCalled()
    expect(w.get('[data-test="wf-error-alert"]').attributes('data-error-code')).toBe('LOCAL_VALIDATION')

    await setByPlaceholder(w, '部门 UUID', U_EMP_OTHER)
    await setByPlaceholder(w, '主体 UUID', U_EMP_OTHER)
    await clickBtn(w, '[data-test="run-simulate"]')
    expect(simulateWfVersion).toHaveBeenCalledTimes(1)
    expect(vi.mocked(simulateWfVersion).mock.calls[0][0]).toBe(VER_ID)
    expect(vi.mocked(simulateWfVersion).mock.calls[0][2]).toBe(3)
    expect(w.text()).toContain('passed=true')

    await clickBtn(w, '[data-test="open-publish-dialog"]')
    await setByTest(w, 'pub-reason', '独立复核通过，发布上线')
    await checkByLabel(w, '本人确认已完成独立复核')
    await clickBtn(w, '[data-test="confirm-publish"]')
    expect(publishWfVersion).toHaveBeenCalledWith(VER_ID, SIM_ID, '独立复核通过，发布上线', 3)
    expect(w.text()).toContain('10_004_MATCH_CONFLICT')
  })

  // ---------- UI-10-01 流程模板与编排 ----------
  it('UI-10-01：三栏画布/线性清单切换，审批节点未配人时断路禁保存 002；预检展示节点与字段权限校验', async () => {
    setPerms(['api.10.022', 'api.10.002', 'api.10.023', 'api.10.036', 'api.10.051', 'api.10.037'])
    const tpl = { id: TPL_ID, code: 'TPL-UI10', name: '合同审批模板', resource: 'ct_version', action: 'sm0303-1-a03', active: true, owner_id: U_SELF_EMP, row_version: 8 }
    vi.mocked(listWfTemplates).mockResolvedValue(pageOf([tpl]))
    vi.mocked(getWfTemplate).mockResolvedValue({ data: tpl } as never)
    vi.mocked(listWfVersions).mockResolvedValue(pageOf([]))
    vi.mocked(createWfVersion).mockResolvedValue({ data: { id: VER_ID } } as never)

    const w = await mountView(WorkflowTemplatesView, '/approval/templates')
    expect(listWfTemplates).toHaveBeenCalled()
    await clickBtn(w, '[data-test="open-editor-fresh"]')
    expect(w.find('[data-test="editor-three-col"]').exists()).toBe(true)
    expect(w.find('[data-test="editor-canvas-chain"]').exists()).toBe(true)

    // 切线性清单
    const linearRadio = w.findAll('[data-test="editor-view-mode"] input[type="radio"]')
    expect(linearRadio.length).toBe(2)
    await linearRadio[1].setValue(true)
    expect(w.find('[data-test="editor-linear-list"]').exists()).toBe(true)

    // 审批节点 approve_1 默认未填 employeeIds -> 预检失败，002 按钮禁用
    expect((w.get('[data-test="submit-create-version"]').element as HTMLButtonElement).disabled).toBe(true)
    expect(w.text()).toContain('审批节点 approve_1 必须配置审批员工或角色')
    expect(createWfVersion).not.toHaveBeenCalled()
  })

  it('UI-10-01：051 编辑器重开保留 assignee_spec，002 保存 If-Match 取模板 row_version；051 加载 10_051_INCOMPLETE 保留本地草稿', async () => {
    setPerms(['api.10.022', 'api.10.002', 'api.10.023', 'api.10.036', 'api.10.051', 'api.10.037'])
    const tpl = { id: TPL_ID, code: 'TPL-UI10-B', name: '合同审批模板B', resource: 'ct_version', action: 'sm0303-1-a03', active: true, owner_id: U_SELF_EMP, row_version: 9 }
    const ver = { id: VER_ID, template_id: TPL_ID, revision: 2, state: 'draft', priority: 30, owner_id: U_SELF_EMP, row_version: 4 }
    vi.mocked(listWfTemplates).mockResolvedValue(pageOf([tpl]))
    vi.mocked(getWfTemplate).mockResolvedValue({ data: tpl } as never)
    vi.mocked(listWfVersions).mockResolvedValue(pageOf([ver]))
    vi.mocked(getWfVersion).mockResolvedValue({ data: ver } as never)
    vi.mocked(getWfVersionEditor).mockResolvedValue({
      data: {
        version: ver,
        template: tpl,
        row_version: 4,
        nodes: [
          { id: 'n1', code: 'start', kind: 'start' },
          { id: 'n2', code: 'ap1', kind: 'approve', vote_mode: 'any', assignee_spec: { employee_ids: [U_EMP_OTHER] }, deadline_days: '1' },
          { id: 'n3', code: 'end', kind: 'end' },
        ],
        edges: [
          { from_id: 'n1', to_id: 'n2', priority: 1 },
          { from_id: 'n2', to_id: 'n3', priority: 1 },
        ],
      },
    } as never)
    vi.mocked(createWfVersion).mockResolvedValue({ data: { id: VER_ID } } as never)

    const w = await mountView(WorkflowTemplatesView, '/approval/templates', { template_id: TPL_ID, version_id: VER_ID })
    await clickBtnByText(w, '重开设计（051）')
    expect(getWfVersionEditor).toHaveBeenCalledWith(VER_ID)
    expect(w.find('[data-test="editor-three-col"]').exists()).toBe(true)
    expect((w.get('[data-test="submit-create-version"]').element as HTMLButtonElement).disabled).toBe(false)

    await clickBtn(w, '[data-test="submit-create-version"]')
    expect(createWfVersion).toHaveBeenCalledTimes(1)
    const [tid, body, rv] = vi.mocked(createWfVersion).mock.calls[0]
    expect(tid).toBe(TPL_ID)
    expect(rv).toBe(9) // 模板 row_version，非版本 row_version
    const nodes = body.nodes as Array<Record<string, unknown>>
    expect(nodes[1]).toHaveProperty('name')
    expect(nodes[1]).not.toHaveProperty('field_modes')
    expect(nodes[1]).toMatchObject({ code: 'ap1', kind: 'approve', mode: 'any', assignees: { employee_ids: [U_EMP_OTHER] } })

    // 051 加载失败（10_051_INCOMPLETE）时保留本地画布
    vi.mocked(getWfVersionEditor).mockRejectedValueOnce(apiErr(409, '10_051_INCOMPLETE', '连线缺失'))
    await clickBtnByText(w, '以 051 重开设计')
    expect(w.text()).toContain('10_051_INCOMPLETE')
  })

  it('UI-10-01：001 创建模板编码冲突 KEY_CONFLICT（模板编号已存在）映射到编码输入框错误', async () => {
    setPerms(['api.10.022', 'api.10.001', 'api.10.036', 'api.10.023'])
    vi.mocked(listWfTemplates).mockResolvedValue(pageOf([]))
    vi.mocked(createWfTemplate).mockRejectedValue(apiErr(409, 'KEY_CONFLICT', '模板编号已存在'))
    const w = await mountView(WorkflowTemplatesView, '/approval/templates')
    await clickBtn(w, '[data-test="open-create-template"]')
    await setByTest(w, 'tpl-code-input', 'DUP-CODE')
    await setByPlaceholder(w, '如 合同版本审批-合成流程', '重名测试模板')
    await clickBtn(w, '[data-test="submit-create-template"]')
    expect(createWfTemplate).toHaveBeenCalledTimes(1)
    expect(w.text()).toContain('编码重复')
    expect(w.text()).not.toContain('同一 Idempotency-Key 被用于不同请求内容')
  })

  it('UI-10-01：无 022/036/037 的 wf_supervisor 通过按 ID 入口执行 015–019：412 后采用服务端返回版本号且不自动重提', async () => {
    setPerms(['api.10.015', 'api.10.016', 'api.10.017', 'api.10.018', 'api.10.019'])
    const staleErr = new ApiClientError(412, 'STALE_VERSION', '版本不一致', 'req-412', [], undefined, { current_row_version: 4 })
    vi.mocked(pauseWfVersion).mockRejectedValueOnce(staleErr).mockResolvedValueOnce({ data: { id: VER_ID, state: 'paused', action_code: 'sm1002-1-a02' } } as never)
    const w = await mountView(WorkflowTemplatesView, '/approval/templates')

    // 不填 row_version 直接点按按钮：本地拦截，不发请求（不硬编码 1）
    await setByTest(w, 'direct-version-id', VER_ID)
    await clickBtn(w, '[data-test="direct-017"]')
    expect(pauseWfVersion).not.toHaveBeenCalled()
    expect(w.find('[data-test="confirm-state-action"]').exists()).toBe(false)

    // 填入旧版本 2 后先弹确认框，勾选确认提交 -> 后端真实 412（current_row_version=4）
    await w.get('[data-test="direct-version-rv"]').findComponent({ name: 'ElInputNumber' }).vm.$emit('update:modelValue', 2)
    await flushPromises()
    await clickBtn(w, '[data-test="direct-017"]')
    expect(pauseWfVersion).not.toHaveBeenCalled()
    await checkByTest(w, 'state-confirm-checkbox')
    await clickBtn(w, '[data-test="confirm-state-action"]')
    expect(pauseWfVersion).toHaveBeenCalledWith(VER_ID, 2)
    expect(w.get('[data-test="wf-error-alert"]').attributes('data-error-code')).toBe('STALE_VERSION')

    // 点击「以最新版为基础重新编辑」：无 036/037 权限，不调用 getWfVersion，直接采用 412 details.current_row_version=4，且不自动重提
    vi.mocked(getWfVersion).mockClear()
    await clickBtnByText(w, '以最新版为基础重新编辑')
    expect(getWfVersion).not.toHaveBeenCalled()
    expect(pauseWfVersion).toHaveBeenCalledTimes(1)
    expect(w.get('[data-test="state-refresh-notice"]').text()).toContain('current_row_version=4')
    expect((w.get('[data-test="confirm-state-action"]').element as HTMLButtonElement).disabled).toBe(true)

    // 重新勾选确认后手动执行 -> 携带最新 row_version=4 成功
    await checkByTest(w, 'state-confirm-checkbox')
    await clickBtn(w, '[data-test="confirm-state-action"]')
    expect(pauseWfVersion).toHaveBeenCalledTimes(2)
    expect(pauseWfVersion).toHaveBeenLastCalledWith(VER_ID, 4)
    expect(getWfTemplate).not.toHaveBeenCalled()
  })

  it('UI-10-04：020 恢复原因 reason 必填（空/纯空白本地拦截不发请求），trim 后随请求提交并刷新实例状态', async () => {
    setPerms(['api.10.052', 'api.10.041', 'api.10.020'])
    const instRow = { id: INST_ID, number: 'WF-020', resource: 'ct_version', state: 'paused', row_version: 3, object_id: OBJ_ID }
    vi.mocked(listMyWfApplications).mockResolvedValue(pageOf([instRow]))
    vi.mocked(getWfInstance).mockResolvedValue({ data: instRow } as never)
    vi.mocked(resumeWfInstance).mockResolvedValue({ data: { state: 'processing', row_version: 4, action_code: 'sm1006-1-a05' } } as never)

    const w = await mountView(ApprovalMineView, '/approval/mine')
    await clickBtnByText(w, '详情')
    await clickBtn(w, '[data-test="btn-open-resume"]')
    expect(w.text()).not.toContain('后端 020 不接收 Body reason')

    // 勾选确认但不填 reason -> 本地校验拦截，resumeWfInstance 0 调用
    await checkByTest(w, 'resume-confirm-check')
    await clickBtn(w, '[data-test="confirm-resume"]')
    expect(resumeWfInstance).not.toHaveBeenCalled()
    expect(w.find('[data-test="wf-error-alert"]').attributes('data-error-code')).toBe('LOCAL_VALIDATION')

    // 输入纯空白 -> 自动取消确认勾选；重新勾选提交仍本地拦截
    await setByTest(w, 'resume-reason', '   ')
    expect((w.get('[data-test="confirm-resume"]').element as HTMLButtonElement).disabled).toBe(true)
    await checkByTest(w, 'resume-confirm-check')
    await clickBtn(w, '[data-test="confirm-resume"]')
    expect(resumeWfInstance).not.toHaveBeenCalled()

    // 填入合法 reason（首尾空格 trim）-> 重新勾选后提交 200
    await setByTest(w, 'resume-reason', '  异常已消除恢复  ')
    await checkByTest(w, 'resume-confirm-check')
    await clickBtn(w, '[data-test="confirm-resume"]')
    expect(resumeWfInstance).toHaveBeenCalledTimes(1)
    expect(resumeWfInstance).toHaveBeenCalledWith(INST_ID, '异常已消除恢复', 3)
  })

  it('UI-10-04：020 遇 409 10_020_GUARD 原单作废提示实例保持 paused 且保留输入；遇 412 刷新最新 row_version 不自动重提并手动重提 200', async () => {
    setPerms(['api.10.052', 'api.10.041', 'api.10.020'])
    let serverRv = 3
    const baseRow = { id: INST_ID, number: 'WF-020-G', resource: 'ct_version', state: 'paused', row_version: 3, object_id: OBJ_ID }
    vi.mocked(listMyWfApplications).mockResolvedValue(pageOf([baseRow]))
    vi.mocked(getWfInstance).mockImplementation(async () => ({ data: { ...baseRow, row_version: serverRv } } as never))

    // 409 GUARD
    const w1 = await mountView(ApprovalMineView, '/approval/mine')
    await clickBtnByText(w1, '详情')
    await clickBtn(w1, '[data-test="btn-open-resume"]')
    vi.mocked(resumeWfInstance).mockRejectedValueOnce(apiErr(409, '10_020_GUARD', '原单已失效或不存在，无法恢复'))
    await setByTest(w1, 'resume-reason', '尝试恢复已作废原单')
    await checkByTest(w1, 'resume-confirm-check')
    await clickBtn(w1, '[data-test="confirm-resume"]')
    expect(resumeWfInstance).toHaveBeenCalledTimes(1)
    const gAlert = w1.get('[data-test="wf-error-alert"]')
    expect(gAlert.attributes('data-error-code')).toBe('10_020_GUARD')
    expect(gAlert.text()).toContain('原单已失效或不存在')
    expect(gAlert.text()).toContain('result=deny')
    expect(w1.get('[data-test="resume-current-state"]').text().trim()).toBe('paused')
    expect(valByTest(w1, 'resume-reason')).toBe('尝试恢复已作废原单')

    // 412 STALE_VERSION -> 刷新
    const w2 = await mountView(ApprovalMineView, '/approval/mine')
    await clickBtnByText(w2, '详情')
    await clickBtn(w2, '[data-test="btn-open-resume"]')
    vi.mocked(resumeWfInstance)
      .mockRejectedValueOnce(Object.assign(apiErr(412, 'STALE_VERSION', '数据版本已变化'), { details: { current_row_version: 5 } }))
      .mockResolvedValueOnce({ data: { state: 'processing', row_version: 6, action_code: 'sm1006-1-a05' } } as never)
    await setByTest(w2, 'resume-reason', '并发版本恢复测试')
    await checkByTest(w2, 'resume-confirm-check')
    await clickBtn(w2, '[data-test="confirm-resume"]')
    expect(resumeWfInstance).toHaveBeenCalledTimes(2)
    expect(resumeWfInstance).toHaveBeenNthCalledWith(2, INST_ID, '并发版本恢复测试', 3)
    expect(w2.findAll('[data-test="wf-error-alert"]').some((a) => a.attributes('data-error-code') === 'STALE_VERSION')).toBe(true)
    expect((w2.get('[data-test="confirm-resume"]').element as HTMLButtonElement).disabled).toBe(true)

    serverRv = 5
    await clickBtnByText(w2, '以最新版为基础重新编辑')
    expect(w2.get('[data-test="resume-fresh-rv"]').text().trim()).toBe('5')
    expect(w2.get('[data-test="resume-refresh-notice"]').text()).toContain('row_version=5')
    expect(valByTest(w2, 'resume-reason')).toBe('并发版本恢复测试')
    expect(resumeWfInstance).toHaveBeenCalledTimes(2) // 未自动重提

    await checkByTest(w2, 'resume-confirm-check')
    await clickBtn(w2, '[data-test="confirm-resume"]')
    expect(resumeWfInstance).toHaveBeenCalledTimes(3)
    expect(resumeWfInstance).toHaveBeenLastCalledWith(INST_ID, '并发版本恢复测试', 5)
  })

  it('UI-10-05：050 催办理由 reason 超 300 字符本地拦截；催办 412 保留 reason 并支持刷新实例版本后手动重提', async () => {
    setPerms(['api.10.014', 'api.10.044', 'api.10.041', 'api.10.050'])
    const row = { id: TASK_ID, instance_id: INST_ID, state: 'pending', row_version: 2, instance_number: 'WF-REMIND-412' }
    vi.mocked(listMyWfTasks).mockResolvedValue(pageOf([row]))
    vi.mocked(getWfTask).mockResolvedValue({ data: row } as never)
    vi.mocked(getWfInstance).mockResolvedValue({ data: { id: INST_ID, state: 'processing', row_version: 6 } } as never)
    vi.mocked(remindWfInstance)
      .mockRejectedValueOnce(Object.assign(apiErr(412, 'STALE_VERSION', '实例版本已变更'), { details: { current_row_version: 8 } }))
      .mockResolvedValueOnce({ data: { id: DEL_ID, reminded: 1, notified: 1, row_version: 8, retry_at: new Date(Date.now() + 1800_000).toISOString() } } as never)

    const w = await mountView(ApprovalTasksView, '/approval/tasks')
    await clickBtnByText(w, '办理')
    await setByTest(w, 'remind-reason', '理'.repeat(301))
    await clickBtn(w, '[data-test="btn-remind"]')
    expect(remindWfInstance).not.toHaveBeenCalled()

    await setByTest(w, 'remind-reason', '请在今天下班前审完')
    await clickBtn(w, '[data-test="btn-remind"]')
    expect(remindWfInstance).toHaveBeenCalledTimes(1)
    expect(w.findAll('[data-test="wf-error-alert"]').some((a) => a.attributes('data-error-code') === 'STALE_VERSION')).toBe(true)

    vi.mocked(getWfInstance).mockResolvedValue({ data: { id: INST_ID, state: 'processing', row_version: 8 } } as never)
    await clickBtnByText(w, '以最新版为基础重新编辑')
    expect(valByTest(w, 'remind-reason')).toBe('请在今天下班前审完')
    expect(remindWfInstance).toHaveBeenCalledTimes(1) // 刷新不自动重发催办

    await clickBtn(w, '[data-test="btn-remind"]')
    expect(remindWfInstance).toHaveBeenCalledTimes(2)
    expect(remindWfInstance).toHaveBeenLastCalledWith(INST_ID, '请在今天下班前审完', 8)
  })
})
