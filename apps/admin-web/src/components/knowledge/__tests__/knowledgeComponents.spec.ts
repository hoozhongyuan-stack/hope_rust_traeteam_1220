import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import ElementPlus from 'element-plus'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import { ApiClientError } from '@/lib/http'
import { kbPerm } from '@/lib/knowledgeCatalog'
import type { MeInfo, PermissionItem } from '@/types/api'

const apiMock = vi.hoisted(() => ({
  listKbDictionary: vi.fn(),
  submitKbRevision: vi.fn(),
  runKbAction: vi.fn(),
}))

vi.mock('@/lib/apiKnowledge', async (importOriginal) => {
  const orig = await importOriginal<typeof import('@/lib/apiKnowledge')>()
  return { ...orig, ...apiMock }
})

import KbErrorAlert from '../KbErrorAlert.vue'
import KbSnippet from '../KbSnippet.vue'
import KbAttachmentList from '../KbAttachmentList.vue'
import KbConfirmReasonDialog from '../KbConfirmReasonDialog.vue'
import SubjectPicker from '../SubjectPicker.vue'
import KbRevisionReviewPanel from '../KbRevisionReviewPanel.vue'
import { useSessionStore } from '@/stores/session'

const U1 = 'aaaaaaaa-0000-4000-8000-000000000001'
const U2 = 'bbbbbbbb-0000-4000-8000-000000000002'
const U3 = 'cccccccc-0000-4000-8000-000000000003'

let router: ReturnType<typeof createRouter>

function setupSession(apiNos: number[], accountId = U3, employeeId = U3) {
  const pinia = createPinia()
  setActivePinia(pinia)
  const s = useSessionStore(pinia)
  const perms: PermissionItem[] = apiNos.map((n) => ({ api_id: `API-11-${String(n).padStart(3, '0')}`, code: kbPerm(n), resource: 'kb', action: kbPerm(n) }))
  s.me = {
    account_id: accountId, employee_id: employeeId, customer_id: null, member_id: null, realm: 'staff',
    display_name: '测试员工', site_id: null, session_id: 's', primary_dept_id: null, permissions: perms,
  } as MeInfo
  s.csrfToken = 'tok'
  return { pinia, s }
}

function mountWith(wrapperOptions: { component: unknown; props?: Record<string, unknown>; global?: Record<string, unknown> }, pinia: ReturnType<typeof createPinia>) {
  const opts = (wrapperOptions || {}) as { component: unknown; props?: Record<string, unknown>; global?: Record<string, unknown> }
  return mount(opts.component as never, {
    props: opts.props,
    global: {
      plugins: [pinia, router, ElementPlus],
      ...(opts.global || {}),
    },
  } as never) as unknown as VueWrapper
}

beforeEach(async () => {
  vi.clearAllMocks()
  router = createRouter({ history: createMemoryHistory(), routes: [{ path: '/:pathMatch(.*)*', component: { template: '<div />' } }] })
  router.push('/')
  await router.isReady()
  apiMock.listKbDictionary.mockResolvedValue([])
})

describe('UI-11 公共组件：KbErrorAlert / KbSnippet / KbAttachmentList', () => {
  it('KbErrorAlert 068 按 info 非故障渲染并提供关闭刷新按钮；412 显示对照表', async () => {
    const { pinia } = setupSession([])
    const err = new ApiClientError(404, '11_068_HIDDEN', '反馈不存在或不可见', 'req-1')
    const w = mountWith({ component: KbErrorAlert, props: { error: err } }, pinia)
    await flushPromises()
    const alert = w.find('[data-test="kb-error-alert"]')
    expect(alert.attributes('data-action-kind')).toBe('clear-hidden')
    expect(alert.attributes('data-severity')).toBe('info')
    expect(alert.text()).toContain('非系统故障')
    await w.find('[data-test="kb-err-close-hidden"]').trigger('click')
    expect(w.emitted('clearHidden')).toHaveLength(1)
    expect(w.emitted('close')).toHaveLength(1)
    w.unmount()

    const err412 = new ApiClientError(412, 'STALE_VERSION', '版本冲突', 'req-2', [], undefined, { current_row_version: 8 })
    const w2 = mountWith({
      component: KbErrorAlert,
      props: { error: err412, compareRows: [{ field: 'name', local: '本地名', server: '服务端名' }] },
    }, pinia)
    expect(w2.find('[data-test="kb-412-compare"]').text()).toContain('本地名')
    await w2.find('[data-test="kb-412-load-latest"]').trigger('click')
    expect(w2.emitted('refresh')).toHaveLength(1)
    w2.unmount()
  })

  it('KbErrorAlert 11_029_GUARD 模板驱动提供模块 10 跳转按钮并跳转 /approval/tasks', async () => {
    const { pinia } = setupSession([])
    const err = new ApiClientError(409, '11_029_GUARD', '已绑定审批流程，须由流程终态驱动', 'req-g')
    const w = mountWith({ component: KbErrorAlert, props: { error: err } }, pinia)
    const btn = w.find('[data-test="kb-go-approval"]')
    expect(btn.exists()).toBe(true)
    expect(w.text()).toContain('审批中心')
    await btn.trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.path).toBe('/approval/tasks')
    w.unmount()
  })

  it('KbSnippet 以纯文本节点渲染高亮 mark，不执行 HTML/XSS', () => {
    const { pinia } = setupSession([])
    const w = mountWith({ component: KbSnippet, props: { text: '前文 <img src=x onerror=alert(1)> SLA 后文', query: 'sla' } }, pinia)
    expect(w.find('mark').text().toLowerCase()).toBe('sla')
    expect(w.find('img').exists()).toBe(false)
    expect(w.html()).toContain('&lt;img')
  })

  it('KbAttachmentList 如实展示 binding_id: null 与 downloadable，员工/客户模式禁用下载，公开模式仅 downloadable 可下载', async () => {
    const { pinia } = setupSession([])
    const atts = [
      { attachment_id: 'a1', file_id: 'f1', title: '附件A', binding_id: null, downloadable: true, byte_size: 1024, media_type: 'application/pdf' },
      { attachment_id: 'a2', file_id: 'f2', title: '附件B', binding_id: null, downloadable: false },
    ]
    const wStaff = mountWith({ component: KbAttachmentList, props: { attachments: atts, mode: 'staff' } }, pinia)
    expect(wStaff.text()).toContain('binding_id：null')
    expect(wStaff.text()).toContain('downloadable：true')
    const dBtns = wStaff.findAll('[data-test="kb-attachment-download-disabled"]')
    expect(dBtns).toHaveLength(2)
    expect(dBtns.every((b) => b.attributes('disabled') !== undefined)).toBe(true)
    expect(wStaff.find('[data-test="kb-blk-download-banner"]').exists()).toBe(true)
    wStaff.unmount()

    const wPub = mountWith({ component: KbAttachmentList, props: { attachments: atts, mode: 'public' } }, pinia)
    const pubBtns = wPub.findAll('[data-test="kb-attachment-download"]')
    expect(pubBtns[0]!.attributes('disabled')).toBeUndefined()
    expect(pubBtns[1]!.attributes('disabled')).toBeDefined()
    await pubBtns[0]!.trigger('click')
    expect(wPub.emitted('download')![0]).toEqual(['f1'])
    wPub.unmount()
  })
})

describe('UI-11 公共组件：KbConfirmReasonDialog 与 SubjectPicker', () => {
  it('KbConfirmReasonDialog 原因长度、conclusion、核对勾选与 danger 属性', async () => {
    const { pinia } = setupSession([])
    const w = mountWith({
      component: KbConfirmReasonDialog,
      props: { modelValue: true, title: '测试动作', danger: true, needConclusion: true, checkLabel: '已核对影响', reasonMax: 300 },
    }, pinia)
    await flushPromises()
    expect(w.find('[data-test="kb-confirm-dialog"]').attributes('data-danger')).toBe('true')
    const submit = w.find('[data-test="kb-confirm-submit"]')
    expect(submit.attributes('disabled')).toBeDefined()

    await w.find('[data-test="kb-reason-input"]').setValue('操作原因')
    await w.find('[data-test="kb-conclusion-input"]').setValue('核实结论')
    await w.find('[data-test="kb-check-impact"] input').setValue(true)
    expect(w.find('[data-test="kb-confirm-submit"]').attributes('disabled')).toBeUndefined()
    await w.find('[data-test="kb-confirm-submit"]').trigger('click')
    expect(w.emitted('confirm')![0]).toEqual([{ reason: '操作原因', conclusion: '核实结论' }])

    // 打开时不重置（modelValue 一直 true），错误属性透传显示
    await w.setProps({ error: new ApiClientError(422, '11_011_MERGE_LOOP', '合并成环') })
    await flushPromises()
    expect(w.find('[data-test="kb-error-alert"]').text()).toContain('合并')
    w.unmount()
  })

  it('SubjectPicker 无字典权限时不提供 UUID 手输框、发出 unavailable 信号；有权限时仅从字典选项选择', async () => {
    const { pinia: pNo } = setupSession([])
    const wNo = mountWith({ component: SubjectPicker, props: { modelValue: '', kind: 'account' } }, pNo)
    await flushPromises()
    expect(wNo.find('[data-test="subject-select"]').exists()).toBe(false)
    expect(wNo.find('input').exists()).toBe(false)
    expect(wNo.find('[data-test="subject-unavailable"]').text()).toContain('暂无可选主体')
    expect(wNo.emitted('availability')!.at(-1)).toEqual([{ available: false, reason: expect.stringContaining('暂无可选主体') }])
    wNo.unmount()

    const { pinia: pYes } = setupSession([], U3)
    // 直接绑定 api.09.063
    const s = useSessionStore(pYes)
    s.me!.permissions.push({ api_id: 'API-09-063', code: 'api.09.063', resource: 'iam_account', action: 'list' })
    apiMock.listKbDictionary.mockResolvedValueOnce([
      { id: U1, realm: 'staff', state: 'active', login: 'staff-a' },
      { id: U2, realm: 'customer', state: 'active', login: 'cust-b' },
    ])
    const wYes = mountWith({ component: SubjectPicker, props: { modelValue: '', kind: 'account' } }, pYes)
    await flushPromises()
    expect(wYes.find('[data-test="subject-select"]').exists()).toBe(true)
    expect(wYes.emitted('availability')!.at(-1)![0]).toMatchObject({ available: true })
    expect(apiMock.listKbDictionary).toHaveBeenCalledWith('account')
    wYes.unmount()
  })
})

describe('UI-11 审核双轨面板 KbRevisionReviewPanel', () => {
  const baseRev = {
    id: U1, entry_id: U2, revision: 2, title: '测试修订', state: 'draft', row_version: 3,
    author_id: U1, editor_id: null, ai_generated: false, external: false, human_checked: false, approval_id: null,
  }

  it('模式 A：008 必勾 human_checked 才允许点击送审，送审调用 008', async () => {
    const { pinia } = setupSession([8], U2)
    apiMock.submitKbRevision.mockResolvedValueOnce({ data: { id: U1, state: 'reviewing', row_version: 4, approval_id: null } })
    const w = mountWith({
      component: KbRevisionReviewPanel,
      props: { spaceKind: 'internal', spaceActive: true, spaceReviewTemplateId: null, revision: baseRev },
    }, pinia)
    await w.find('[data-test="kb-open-submit-btn"]').trigger('click')
    expect(w.find('[data-test="kb-submit-confirm"]').attributes('disabled')).toBeDefined()
    await w.find('[data-test="kb-submit-human-check"] input').setValue(true)
    expect(w.find('[data-test="kb-submit-confirm"]').attributes('disabled')).toBeUndefined()
    await w.find('[data-test="kb-submit-confirm"]').trigger('click')
    await flushPromises()
    expect(apiMock.submitKbRevision).toHaveBeenCalledWith(U1, { external: false, humanChecked: true }, 3)
    expect(w.emitted('changed')).toHaveLength(1)
    w.unmount()
  })

  it('模式 A 自审禁用核准并提示；非自审可打开 029 核准弹窗', async () => {
    const revReviewing = { ...baseRev, state: 'reviewing', row_version: 5 }
    const { pinia: pSelf } = setupSession([28, 29], U1) // account_id == author_id
    const wSelf = mountWith({ component: KbRevisionReviewPanel, props: { spaceKind: 'internal', spaceActive: true, revision: revReviewing } }, pSelf)
    expect(wSelf.find('[data-test="kb-approve-direct"]').attributes('disabled')).toBeDefined()
    expect(wSelf.find('[data-test="kb-direct-review-disabled-reason"]').text()).toContain('自审')
    wSelf.unmount()

    const { pinia: pRev } = setupSession([28, 29], U2, U3)
    apiMock.runKbAction.mockResolvedValueOnce({ data: { state: 'approved' } })
    const wRev = mountWith({ component: KbRevisionReviewPanel, props: { spaceKind: 'internal', spaceActive: true, revision: revReviewing } }, pRev)
    expect(wRev.find('[data-test="kb-approve-direct"]').attributes('disabled')).toBeUndefined()
    await wRev.find('[data-test="kb-approve-direct"]').trigger('click')
    await flushPromises()
    await wRev.find('[data-test="kb-reason-input"]').setValue('内容准确，同意核准')
    await wRev.find('[data-test="kb-confirm-submit"]').trigger('click')
    await flushPromises()
    expect(apiMock.runKbAction).toHaveBeenCalledWith('revision.approve', U1, { reason: '内容准确，同意核准' }, 5)
    wRev.unmount()
  })

  it('模式 B 模板驱动：禁用直接 028/029、提供模块 10 跳转；即使本地误触收到 409 GUARD 展示可读文案与模块 10 按钮', async () => {
    const revTpl = { ...baseRev, state: 'reviewing', approval_id: U3, row_version: 4 }
    const { pinia } = setupSession([28, 29, 30], U2)
    apiMock.runKbAction.mockRejectedValueOnce(new ApiClientError(409, '11_029_GUARD', '已绑定审批流程，须由流程终态驱动'))
    const w = mountWith({
      component: KbRevisionReviewPanel,
      props: { spaceKind: 'internal', spaceActive: true, spaceReviewTemplateId: U3, revision: revTpl },
    }, pinia)
    expect(w.find('[data-test="kb-template-review-banner"]').exists()).toBe(true)
    expect(w.find('[data-test="kb-approve-template-disabled"]').attributes('disabled')).toBeDefined()
    expect(w.find('[data-test="kb-return-template-disabled"]').attributes('disabled')).toBeDefined()
    expect(w.find('[data-test="kb-approve-direct"]').exists()).toBe(false)
    w.unmount()

    // 模拟并发场景：页面加载时 spaceReviewTemplateId 为 null（内置审核显示 029 按钮），点击时后端空间刚绑了模板返回真实 409 GUARD
    const w2 = mountWith({
      component: KbRevisionReviewPanel,
      props: { spaceKind: 'internal', spaceActive: true, spaceReviewTemplateId: null, revision: revReviewingForRace() },
    }, pinia)
    expect(w2.find('[data-test="kb-approve-direct"]').exists()).toBe(true)
    apiMock.runKbAction.mockRejectedValueOnce(new ApiClientError(409, '11_029_GUARD', '已绑定审批流程，须由流程终态驱动'))
    await w2.find('[data-test="kb-approve-direct"]').trigger('click')
    await flushPromises()
    await w2.find('[data-test="kb-reason-input"]').setValue('核准')
    await w2.find('[data-test="kb-confirm-submit"]').trigger('click')
    await flushPromises()
    expect(w2.find('[data-test="kb-error-alert"]').text()).toContain('审批中心')
    expect(w2.find('[data-test="kb-go-approval"]').exists()).toBe(true)
    expect(w2.emitted('refresh')).toBeTruthy()
    w2.unmount()
  })

  function revReviewingForRace() {
    return { ...baseRev, state: 'reviewing', row_version: 4 }
  }

  it('公开空间与对外稿免审 030 禁用并明示原因；内部非对外稿草稿二次确认后可调用 030', async () => {
    const { pinia } = setupSession([30], U2)
    const wPub = mountWith({ component: KbRevisionReviewPanel, props: { spaceKind: 'public', spaceActive: true, revision: baseRev } }, pinia)
    expect(wPub.find('[data-test="kb-exempt-btn"]').attributes('disabled')).toBeDefined()
    expect(wPub.find('[data-test="kb-exempt-disabled-reason"]').text()).toContain('不可免审')
    wPub.unmount()

    apiMock.runKbAction.mockResolvedValueOnce({ data: { state: 'approved' } })
    const wIn = mountWith({ component: KbRevisionReviewPanel, props: { spaceKind: 'internal', spaceActive: true, revision: baseRev } }, pinia)
    expect(wIn.find('[data-test="kb-exempt-btn"]').attributes('disabled')).toBeUndefined()
    await wIn.find('[data-test="kb-exempt-btn"]').trigger('click')
    await flushPromises()
    expect(wIn.find('[data-test="kb-confirm-submit"]').attributes('disabled')).toBeDefined()
    await wIn.find('[data-test="kb-reason-input"]').setValue('内部校对无误')
    await wIn.find('[data-test="kb-check-impact"] input').setValue(true)
    await wIn.find('[data-test="kb-confirm-submit"]').trigger('click')
    await flushPromises()
    expect(apiMock.runKbAction).toHaveBeenCalledWith('revision.exempt', U1, { reason: '内部校对无误' }, 3)
    wIn.unmount()
  })
})
