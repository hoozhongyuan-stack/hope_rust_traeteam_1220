import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import ElementPlus from 'element-plus'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import { ApiClientError } from '@/lib/http'
import { kbPerm } from '@/lib/knowledgeCatalog'
import type { MeInfo, PermissionItem } from '@/types/api'

const U1 = 'aaaaaaaa-0000-4000-8000-000000000001'
const U2 = 'bbbbbbbb-0000-4000-8000-000000000002'
const U3 = 'cccccccc-0000-4000-8000-000000000003'
const U4 = 'dddddddd-0000-4000-8000-000000000004'
const U5 = 'eeeeeeee-0000-4000-8000-000000000005'

const m = vi.hoisted(() => ({
  listKbSpaces: vi.fn(),
  getKbSpace: vi.fn(),
  listKbRecords: vi.fn(),
  getKbRecord: vi.fn(),
  publishKbRevision: vi.fn(),
  revokeKbPublication: vi.fn(),
  runKbAction: vi.fn(),
  resolveKbFeedback: vi.fn(),
  listKbDictionary: vi.fn(),
  getKbEditorView: vi.fn(),
  searchStaffKnowledge: vi.fn(),
  readStaffKnowledge: vi.fn(),
  createKbFeedback: vi.fn(),
  setKbFavorite: vi.fn(),
  listMyKbFavorites: vi.fn(),
}))

vi.mock('@/lib/apiKnowledge', async (importOriginal) => {
  const orig = await importOriginal<typeof import('@/lib/apiKnowledge')>()
  return { ...orig, ...m }
})

import KnowledgePublicationsView from '../KnowledgePublicationsView.vue'
import KnowledgeFeedbackView from '../KnowledgeFeedbackView.vue'
import KnowledgeSearchView from '../KnowledgeSearchView.vue'
import { useKnowledgeStore } from '@/stores/knowledge'
import { useSessionStore } from '@/stores/session'

let router: ReturnType<typeof createRouter>

function setupSession(apiNos: number[], accountId = U5, employeeId = U5) {
  const pinia = createPinia()
  setActivePinia(pinia)
  const s = useSessionStore(pinia)
  const perms: PermissionItem[] = apiNos.map((n) => ({ api_id: `API-11-${String(n).padStart(3, '0')}`, code: kbPerm(n), resource: 'kb', action: kbPerm(n) }))
  s.me = {
    account_id: accountId, employee_id: employeeId, customer_id: null, member_id: null, realm: 'staff',
    display_name: '测试人', site_id: null, session_id: 's', primary_dept_id: null, permissions: perms,
  } as MeInfo
  s.csrfToken = 'tok'
  return { pinia, s }
}

async function mountView(comp: unknown, pinia: ReturnType<typeof createPinia>, initialRoute = '/') {
  router = createRouter({ history: createMemoryHistory(), routes: [{ path: '/:pathMatch(.*)*', component: comp as never }] })
  await router.push(initialRoute)
  await router.isReady()
  const w = mount(comp as never, { global: { plugins: [pinia, router, ElementPlus] } })
  await flushPromises()
  return w
}

async function setFieldValue(w: ReturnType<typeof mount>, selector: string, val: string) {
  const root = w.find(selector)
  const el = (root.element as HTMLElement).matches('input,textarea') ? root : root.find('input,textarea')
  await el.setValue(val)
}

const allPerms = Array.from({ length: 73 }, (_, i) => i + 1)

beforeEach(() => {
  for (const fn of Object.values(m)) fn.mockReset()
  m.listKbSpaces.mockResolvedValue({ items: [], hasMore: false })
  m.getKbSpace.mockResolvedValue({ data: { id: U1, kind: 'public', active: true, visibility: 'public', row_version: 1 } })
  m.listKbRecords.mockResolvedValue({ items: [], hasMore: false, nextCursor: null })
  m.getKbRecord.mockResolvedValue({ data: {} })
  m.getKbEditorView.mockResolvedValue({ data: { title: '正文标题', body: '<p>正文</p>', aliases: [], scope: { generic: true }, file_ids: [], attachments: [], row_version: 1 } })
  m.listKbDictionary.mockResolvedValue([])
  m.listMyKbFavorites.mockResolvedValue({ items: [], hasMore: false, nextCursor: null, total: 0 })
})

describe('UI-11-04 知识发布与周期复核页挂载测试', () => {
  it('062 详情展示 asset/right 未开放，010 撤回成功后清缓存、关抽屉并刷新列表', async () => {
    m.listKbRecords.mockImplementation((key: string) => Promise.resolve({
      items: key === 'kb-publication' ? [{ id: U1, target_key: `site=${U4}`, revision_id: U2, state: 'active', starts_at: '2026-12-01T00:00:00Z', row_version: 2 }] : [],
      hasMore: false, nextCursor: null,
    }))
    m.getKbRecord.mockResolvedValue({ data: { id: U1, target_key: `site=${U4}`, site_id: U4, customer_id: null, project_id: null, revision_id: U2, state: 'active', starts_at: '2026-12-01T00:00:00Z', row_version: 2 } })
    m.revokeKbPublication.mockResolvedValueOnce({ data: { state: 'revoked' } })

    const { pinia } = setupSession(allPerms)
    const ks = useKnowledgeStore(pinia)
    ks.readerView = { revisionId: U2, entryId: null, title: '旧', body: '将被撤下的正文', safeBody: '将被撤下的正文', attachments: [], usageId: 'u-1' }
    const w = await mountView(KnowledgePublicationsView, pinia)
    await w.find('[data-test="kb-pub-detail-btn"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-test="kb-pub-asset-na"]').text()).toContain('模块 07 未开放')
    expect(w.find('[data-test="kb-pub-right-na"]').text()).toContain('模块 07 未开放')

    await w.find('[data-test="kb-pub-revoke-btn"]').trigger('click')
    await flushPromises()
    await w.find('[data-test="kb-reason-input"]').setValue('站点内容已过期')
    await w.find('[data-test="kb-confirm-submit"]').trigger('click')
    await flushPromises()

    expect(m.revokeKbPublication).toHaveBeenCalledWith(U1, '站点内容已过期', 2)
    expect(ks.readerView).toBeNull()
    expect(ks.cacheEpoch).toBeGreaterThan(0)
    w.unmount()
  })

  it('009 发布表单逐目标结果渲染，本地校验不通过不发请求', async () => {
    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgePublicationsView, pinia)
    await w.find('[data-test="kb-publish-panel-open"]').trigger('click')
    await flushPromises()
    await w.find('[data-test="kb-publish-submit"]').trigger('click')
    await flushPromises()
    expect(m.publishKbRevision).not.toHaveBeenCalled()

    m.publishKbRevision.mockResolvedValueOnce({ data: { items: [{ publication_id: U1, target_key: `site=${U4}`, state: 'active', row_version: 2, action_code: 'sm1108-1-a01' }] } })
    await w.find('[data-test="kb-pub-rev-input"]').setValue(U2)
    await w.find('[data-test="kb-target-site-input"]').setValue(U4)
    await w.find('[data-test="kb-pub-rev-rv"] input').setValue('5')
    await w.find('[data-test="kb-publish-submit"]').trigger('click')
    await flushPromises()
    expect(m.publishKbRevision).toHaveBeenCalledTimes(1)
    expect(w.find('[data-test="kb-publish-all-success"]').exists()).toBe(true)
    expect(w.findAll('[data-test="kb-publish-result-item"]')).toHaveLength(1)
    w.unmount()
  })

  it('复核页默认筛选 pending；非负责人禁用；072 失败禁 034 但可 036，036 后立即清空复核正文与缓存', async () => {
    const reviewRow = { id: U1, revision_id: U2, owner_id: U5, due_on: '2026-12-28', state: 'pending', row_version: 3 }
    m.listKbRecords.mockImplementation((key: string) => Promise.resolve({
      items: key === 'kb-review' ? [reviewRow] : [], hasMore: false, nextCursor: null,
    }))
    m.getKbRecord.mockResolvedValue({ data: reviewRow })
    m.getKbEditorView.mockRejectedValueOnce(new ApiClientError(404, '11_072_VERSION_HIDDEN', '正文不可见'))
    m.runKbAction.mockResolvedValueOnce({ data: { state: 'removed' } })

    const { pinia } = setupSession(allPerms, U5, U5)
    const ks = useKnowledgeStore(pinia)
    ks.readerView = { revisionId: U2, entryId: null, title: '旧', body: '旧缓存正文', safeBody: '旧缓存正文', attachments: [], usageId: 'u' }
    const w = await mountView(KnowledgePublicationsView, pinia)
    await w.findAll('.el-tabs__item').find((el) => el.text().includes('周期复核'))!.trigger('click')
    await flushPromises()

    const reviewCalls = m.listKbRecords.mock.calls.filter((c) => c[0] === 'kb-review')
    expect((reviewCalls[0]![1] as Record<string, unknown>).state).toBe('pending')

    await w.find('[data-test="kb-review-row"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-test="kb-review-body-unreadable"]').exists()).toBe(true)
    expect(w.find('[data-test="review-pass-btn"]').attributes('disabled')).toBeDefined()
    expect(w.find('[data-test="review-remove-btn"]').attributes('disabled')).toBeUndefined()

    await w.find('[data-test="review-remove-btn"]').trigger('click')
    await flushPromises()
    await w.findAll('[data-test="kb-reason-input"]').filter((el) => (el.element as HTMLTextAreaElement).offsetParent !== null || true).at(-1)!.setValue('内容已过期不再适用')
    await w.findAll('[data-test="kb-confirm-submit"]').at(-1)!.trigger('click')
    await flushPromises()

    expect(m.runKbAction).toHaveBeenCalledWith('review.remove', U1, { reason: '内容已过期不再适用' }, 3)
    expect(w.find('[data-test="kb-review-body-html"]').exists()).toBe(false)
    expect(ks.readerView).toBeNull()
    w.unmount()

    // 非负责人场景
    m.listKbRecords.mockImplementation((key: string) => Promise.resolve({ items: key === 'kb-review' ? [reviewRow] : [], hasMore: false }))
    m.getKbRecord.mockResolvedValue({ data: { ...reviewRow, owner_id: U3 } })
    const { pinia: p2 } = setupSession(allPerms, U5, U5)
    const w2 = await mountView(KnowledgePublicationsView, p2)
    await w2.findAll('.el-tabs__item').find((el) => el.text().includes('周期复核'))!.trigger('click')
    await flushPromises()
    await w2.find('[data-test="kb-review-row"]').trigger('click')
    await flushPromises()
    expect(w2.find('[data-test="kb-review-owner-reason"]').text()).toContain('非本人负责复核')
    expect(w2.find('[data-test="review-pass-btn"]').attributes('disabled')).toBeDefined()
    expect(w2.find('[data-test="review-remove-btn"]').attributes('disabled')).toBeDefined()
    w2.unmount()
  })
})

describe('UI-11-05 检索反馈与纠错页挂载测试（068 HIDDEN 非故障与 011 门槛）', () => {
  const baseFb = { id: U1, kind: 'correction', helpful: false, state: 'processing', owner_id: U5, usage_id: U2, revision_id: U3, due_at: '2026-12-30T00:00:00Z', row_version: 4 }

  it('068 详情 content 纯文本展示；040 认领后 reply 草稿保留；11_011_MERGE_LOOP 保留回复与合并 ID', async () => {
    m.listKbRecords.mockImplementation((key: string) => Promise.resolve({
      items: key === 'kb-feedback' ? [{ id: U1, kind: 'correction', helpful: false, state: 'processing', feedback_owner: U5, row_version: 4 }] : [],
      hasMore: false, nextCursor: null,
    }))
    m.getKbRecord.mockImplementation((key: string) => {
      if (key === 'kb-feedback') return Promise.resolve({ data: { ...baseFb, content: '客户 <script>alert(1)</script> 原文' } })
      if (key === 'kb-usage') return Promise.resolve({ data: { id: U2, action: 'search', hit_count: 3 } })
      return Promise.resolve({ data: {} })
    })
    m.resolveKbFeedback.mockRejectedValueOnce(new ApiClientError(422, '11_011_MERGE_LOOP', '合并关系成环'))

    const { pinia } = setupSession(allPerms, U5, U5)
    const w = await mountView(KnowledgeFeedbackView, pinia)
    await w.find('[data-test="kb-fb-open-btn"]').trigger('click')
    await flushPromises()

    expect(w.find('[data-test="kb-feedback-content"]').text()).toContain('<script>alert(1)</script>')
    expect(w.find('[data-test="kb-feedback-content"] script').exists()).toBe(false)

    await w.find('[data-test="kb-resolve-reply"]').setValue('用户辛苦编写的处理回复草稿')
    await w.findAll('[data-test="kb-resolve-mode"] input').at(1)!.setValue(true)
    await flushPromises()
    await w.find('[data-test="kb-resolve-merged-id"]').setValue(U4)
    await w.find('[data-test="kb-resolve-submit"]').trigger('click')
    await flushPromises()

    expect(m.resolveKbFeedback).toHaveBeenCalledWith(U1, expect.objectContaining({ mode: 'merge', mergedId: U4, reply: '用户辛苦编写的处理回复草稿' }), 4)
    expect(w.find('[data-test="kb-error-alert"]').text()).toContain('11_011_MERGE_LOOP')
    expect((w.find('[data-test="kb-resolve-reply"]').element as HTMLTextAreaElement).value).toBe('用户辛苦编写的处理回复草稿')
    expect((w.find('[data-test="kb-resolve-merged-id"]').element as HTMLInputElement).value).toBe(U4)
    w.unmount()
  })

  it('068 返回 404 11_068_HIDDEN：非故障 info 提示、关抽屉清详情、刷新列表第一页并保留未提交回复草稿供复制', async () => {
    const openRow = { id: U1, kind: 'correction', helpful: false, state: 'open', feedback_owner: null, row_version: 2 }
    m.listKbRecords.mockImplementation((key: string) => Promise.resolve({ items: key === 'kb-feedback' ? [openRow] : [], hasMore: false, nextCursor: null }))
    let callCount = 0
    m.getKbRecord.mockImplementation((key: string) => {
      if (key === 'kb-feedback') {
        callCount++
        if (callCount === 1) return Promise.resolve({ data: { ...baseFb, state: 'open', owner_id: null, row_version: 2, content: '他人稍后认领的反馈正文' } })
        return Promise.reject(new ApiClientError(404, '11_068_HIDDEN', '反馈不存在或不可见', 'req-hidden'))
      }
      return Promise.resolve({ data: { id: U2, action: 'read' } })
    })

    const { pinia } = setupSession(allPerms, U5, U5)
    const w = await mountView(KnowledgeFeedbackView, pinia)
    await w.find('[data-test="kb-fb-open-btn"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-test="kb-feedback-content"]').exists()).toBe(true)

    await w.find('[data-test="kb-resolve-reply"]').setValue('尚未提交就被别人认领的回复草稿ABC')
    // 关闭抽屉模拟稍后重新打开
    await w.find('.el-drawer__close-btn').trigger('click')
    await flushPromises()

    await w.find('[data-test="kb-fb-open-btn"]').trigger('click')
    await flushPromises()

    const alerts = w.findAll('[data-test="kb-error-alert"]')
    const infoAlert = alerts.find((a) => a.attributes('data-error-code') === '11_068_HIDDEN')!
    expect(infoAlert).toBeTruthy()
    expect(infoAlert.attributes('data-severity')).toBe('info')
    expect(infoAlert.text()).toContain('非系统故障')
    // 抽屉已关闭、正文不在文档中
    expect(w.find('[data-test="kb-feedback-content"]').exists()).toBe(false)
    // 用户未提交的回复草稿完整保留在页面上供复制
    expect(w.find('[data-test="kb-preserved-reply-draft"]').exists()).toBe(true)
    expect(w.find('[data-test="kb-preserved-draft-text"]').text()).toContain('尚未提交就被别人认领的回复草稿ABC')
    // 列表已刷新第一页
    const listCalls = m.listKbRecords.mock.calls.filter((c) => c[0] === 'kb-feedback')
    expect(listCalls.length).toBeGreaterThanOrEqual(2)
    expect((listCalls.at(-1)![2] as { limit: number }).limit).toBe(20)
    w.unmount()
  })

  it('067 失败只显示在关联使用卡片内，不遮蔽 068 正文 content；非本人/未认领不可办结', async () => {
    m.listKbRecords.mockImplementation((key: string) => Promise.resolve({ items: key === 'kb-feedback' ? [{ id: U1, state: 'open', row_version: 1 }] : [], hasMore: false }))
    m.getKbRecord.mockImplementation((key: string) => {
      if (key === 'kb-feedback') return Promise.resolve({ data: { ...baseFb, state: 'open', owner_id: null, content: '这里是我的反馈正文内容' } })
      return Promise.reject(new ApiClientError(403, 'FORBIDDEN', '无使用记录权限'))
    })
    const { pinia } = setupSession(allPerms, U5, U5)
    const w = await mountView(KnowledgeFeedbackView, pinia)
    await w.find('[data-test="kb-fb-open-btn"]').trigger('click')
    await flushPromises()

    expect(w.find('[data-test="kb-feedback-content"]').text()).toBe('这里是我的反馈正文内容')
    expect(w.find('[data-test="kb-feedback-usage-error"]').exists()).toBe(true)
    expect(w.find('[data-test="kb-resolve-submit"]').attributes('disabled')).toBeDefined()
    expect(w.find('[data-test="kb-resolve-disabled-reason"]').text()).toContain('尚未认领')
    w.unmount()
  })

  it('011 新增 422（11_011_REVISION_NOT_APPROVED 草稿/审核中、11_011_REVISION_INVALID）：可读提示、保持 processing、抽屉与输入均保留，核准后办结成功', async () => {
    m.listKbRecords.mockImplementation((key: string) => Promise.resolve({
      items: key === 'kb-feedback' ? [{ id: U1, kind: 'correction', helpful: false, state: 'processing', feedback_owner: U5, row_version: 4 }] : [],
      hasMore: false, nextCursor: null,
    }))
    m.getKbRecord.mockImplementation((key: string) => {
      if (key === 'kb-feedback') return Promise.resolve({ data: { ...baseFb, revision_id: U4, content: '需要补充排查步骤' } })
      if (key === 'kb-usage') return Promise.resolve({ data: { id: U2, action: 'search' } })
      return Promise.resolve({ data: {} })
    })
    m.resolveKbFeedback
      .mockRejectedValueOnce(new ApiClientError(422, '11_011_REVISION_NOT_APPROVED', '仅可关联已核准版本办结（当前状态：draft）'))
      .mockRejectedValueOnce(new ApiClientError(422, '11_011_REVISION_NOT_APPROVED', '仅可关联已核准版本办结（当前状态：reviewing）'))
      .mockRejectedValueOnce(new ApiClientError(422, '11_011_REVISION_INVALID', '解决版本不存在'))
      .mockResolvedValueOnce({ data: { state: 'closed', row_version: 5 } })

    const { pinia } = setupSession(allPerms, U5, U5)
    const w = await mountView(KnowledgeFeedbackView, pinia)
    await w.find('[data-test="kb-fb-open-btn"]').trigger('click')
    await flushPromises()

    await w.find('[data-test="kb-resolve-reply"]').setValue('已核实问题，按回复说明处理')
    const draftUuid = '11111111-1111-4111-8111-111111111111'
    const reviewingUuid = '22222222-2222-4222-8222-222222222222'
    const missingUuid = '33333333-3333-4333-8333-333333333333'
    const cases: Array<[string, string, string]> = [
      [draftUuid, '11_011_REVISION_NOT_APPROVED', 'draft'],
      [reviewingUuid, '11_011_REVISION_NOT_APPROVED', 'reviewing'],
      [missingUuid, '11_011_REVISION_INVALID', '不存在'],
    ]

    for (const [revUuid, expectedCode, msgPart] of cases) {
      await w.find('[data-test="kb-resolve-revision-id"]').setValue(revUuid)
      await w.find('[data-test="kb-resolve-submit"]').trigger('click')
      await flushPromises()

      const alert = w.find(`[data-test="kb-error-alert"][data-error-code="${expectedCode}"]`)
      expect(alert.exists()).toBe(true)
      expect(alert.attributes('data-severity')).toBe('warning')
      expect(alert.attributes('data-action-kind')).toBe('none')
      const hint = w.find('[data-test="kb-err-hint"]').text()
      expect(hint).toContain('处理中（processing）')
      expect(hint).toContain('保留')
      expect(hint).toContain(msgPart)
      // 抽屉未关、正文仍在、状态仍为 processing、提示条明确、输入未丢、提交按钮仍可重试
      expect(w.find('[data-test="kb-feedback-content"]').exists()).toBe(true)
      expect(w.find('[data-test="kb-resolve-state-keep"]').exists()).toBe(true)
      expect(w.find('[data-test="kb-resolve-state-keep"]').text()).toContain('processing')
      expect(w.find('[data-test="kb-resolve-disabled-reason"]').exists()).toBe(false)
      expect(w.find('[data-test="kb-resolve-submit"]').attributes('disabled')).toBeUndefined()
      expect((w.find('[data-test="kb-resolve-reply"]').element as HTMLTextAreaElement).value).toBe('已核实问题，按回复说明处理')
      expect((w.find('[data-test="kb-resolve-revision-id"]').element as HTMLInputElement).value).toBe(revUuid)
      expect(w.text()).toContain('处理中')
    }
    expect(m.resolveKbFeedback).toHaveBeenCalledTimes(3)
    expect(m.resolveKbFeedback.mock.calls[0]![2]).toBe(4)

    // 更换为已核准修订后可正常办结（反馈状态未被前面 422 改成非 processing）
    await w.find('[data-test="kb-resolve-revision-id"]').setValue(U3)
    await w.find('[data-test="kb-resolve-submit"]').trigger('click')
    await flushPromises()
    expect(m.resolveKbFeedback).toHaveBeenCalledTimes(4)
    expect(m.resolveKbFeedback.mock.calls[3]).toEqual([U1, expect.objectContaining({ mode: 'revision', revisionId: U3, reply: '已核实问题，按回复说明处理' }), 4])
    expect(w.find('[data-test="kb-feedback-content"]').exists()).toBe(false)
    expect(w.find('[data-test="kb-error-alert"]').exists()).toBe(false)
    w.unmount()
  })

  it('054/053 行范围收紧后列表为空：按正常空态展示、无故障告警、仅按 limit=20 常规分页查询不翻页扫描', async () => {
    m.listKbRecords.mockResolvedValue({ items: [], hasMore: false, nextCursor: null })
    const { pinia } = setupSession(allPerms, U5, U5)
    const w = await mountView(KnowledgeFeedbackView, pinia)

    expect(w.find('[data-test="kb-fb-empty"]').exists()).toBe(true)
    expect(w.find('[data-test="kb-usage-empty"]').exists()).toBe(true)
    expect(w.find('[data-test="kb-error-alert"]').exists()).toBe(false)
    const calls = m.listKbRecords.mock.calls
    expect(calls.some((c) => c[0] === 'kb-feedback' && (c[2] as { limit: number }).limit === 20)).toBe(true)
    expect(calls.some((c) => c[0] === 'kb-usage' && (c[2] as { limit: number }).limit === 20)).toBe(true)
    expect(calls.every((c) => (c[2] as { limit: number }).limit !== 100)).toBe(true)
    w.unmount()
  })
})

describe('UI-11-08 员工检索、阅读、收藏与互链页挂载测试', () => {
  it('空关键词拦截不发 018；检索高亮纯文本无 XSS；018 参数绝无 space_id', async () => {
    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeSearchView, pinia)
    await w.find('[data-test="kb-search-form"]').trigger('submit')
    await flushPromises()
    expect(m.searchStaffKnowledge).not.toHaveBeenCalled()
    expect(w.find('[data-test="kb-search-input-error"]').text()).toContain('请输入关键词')

    m.searchStaffKnowledge.mockResolvedValueOnce({
      items: [{ revision_id: U1, title: 'SLA 手册', snippet: '关于 <img src=x onerror=alert(1)> 的 SLA 说明', space_kind: 'internal' }],
      hasMore: false, nextCursor: null,
    })
    await setFieldValue(w, '[data-test="kb-search-input"]', 'SLA')
    await w.find('[data-test="kb-search-form"]').trigger('submit')
    await flushPromises()

    expect(m.searchStaffKnowledge).toHaveBeenCalledTimes(1)
    expect('space_id' in (m.searchStaffKnowledge.mock.calls[0]![0] as Record<string, unknown>)).toBe(false)
    expect(w.find('[data-test="kb-search-result-item"]').find('img').exists()).toBe(false)
    expect(w.find('mark').text()).toBe('SLA')
    w.unmount()
  })

  it('019 阅读展示正文与附件 binding_id:null，020 提交后按 usage_id 锁重；11_020_USAGE_SCOPE 保草稿刷新 usage_id', async () => {
    m.searchStaffKnowledge.mockResolvedValue({ items: [{ revision_id: U1, title: 'A', snippet: 's', space_kind: 'internal' }], hasMore: false })
    m.readStaffKnowledge
      .mockResolvedValueOnce({ data: { title: '第一篇', body: '<p>正文内容</p>', attachments: [{ attachment_id: 'a1', file_id: 'f1', title: '附件', binding_id: null, downloadable: true }], usage_id: U4, entry_id: U2, revision_id: U1 }, requestId: 'r1' })
      .mockResolvedValueOnce({ data: { title: '第一篇', body: '<p>正文内容</p>', attachments: [], usage_id: U5, entry_id: U2, revision_id: U1 }, requestId: 'r2' })
      .mockResolvedValueOnce({ data: { title: '第一篇', body: '<p>正文内容</p>', attachments: [], usage_id: U5, entry_id: U2, revision_id: U1 }, requestId: 'r3' })
    m.createKbFeedback
      .mockRejectedValueOnce(new ApiClientError(422, '11_020_USAGE_SCOPE', '使用记录无效'))
      .mockResolvedValueOnce({ data: { feedback_id: U3 } })

    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeSearchView, pinia)
    await setFieldValue(w, '[data-test="kb-search-input"]', '第一篇')
    await w.find('[data-test="kb-search-form"]').trigger('submit')
    await flushPromises()
    await w.find('[data-test="kb-result-open-btn"]').trigger('click')
    await flushPromises()

    expect(w.find('[data-test="kb-reader-title"]').text()).toBe('第一篇')
    expect(w.find('[data-test="kb-attachment-download-disabled"]').attributes('disabled')).toBeDefined()
    expect(w.find('[data-test="kb-reader-usage-id"]').text()).toContain(U4)

    await setFieldValue(w, '[data-test="kb-fb-detail-input"]', '这里有个错别字需要修改')
    await w.find('[data-test="kb-fb-submit-btn"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-test="kb-error-alert"]').exists()).toBe(true)
    expect((w.find('[data-test="kb-fb-detail-input"]').element as HTMLTextAreaElement).value).toBe('这里有个错别字需要修改')

    // 刷新 usage_id，草稿保留
    await w.find('[data-test="kb-err-refresh-usage"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-test="kb-reader-usage-id"]').text()).toContain(U5)
    expect((w.find('[data-test="kb-fb-detail-input"]').element as HTMLTextAreaElement).value).toBe('这里有个错别字需要修改')

    await w.find('[data-test="kb-fb-submit-btn"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-test="kb-fb-success-card"]').exists()).toBe(true)
    expect(m.createKbFeedback.mock.calls[1]![0]).toMatchObject({ usage_id: U5 })
    w.unmount()
  })

  it('019 阅读撤权（11_019_KB_UNAVAILABLE）与慢响应丢弃：旧正文与 usage 零残留', async () => {
    let resolveSlow!: (v: unknown) => void
    const slowPromise = new Promise((res) => { resolveSlow = res })
    m.readStaffKnowledge.mockImplementation((id: string) => {
      if (id === U1) return slowPromise
      if (id === U2) return Promise.resolve({ data: { title: '新文章', body: '新正文', attachments: [], usage_id: U5, entry_id: U3, revision_id: U2 }, requestId: 'r2' })
      return Promise.reject(new ApiClientError(422, '11_019_KB_UNAVAILABLE', '资料不可访问'))
    })
    m.searchStaffKnowledge.mockResolvedValue({ items: [], hasMore: false })
    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeSearchView, pinia)
    const ks = useKnowledgeStore(pinia)

    const p1 = ks.loadStaffReader(U1)
    await flushPromises()
    const p2 = ks.loadStaffReader(U2)
    expect(await p2).toBe(true)
    resolveSlow({ data: { title: '迟到旧文', body: '旧文机密', attachments: [], usage_id: 'old' } })
    expect(await p1).toBe(false)
    await flushPromises()
    expect(w.find('[data-test="kb-reader-title"]').text()).toBe('新文章')
    expect(w.text()).not.toContain('旧文机密')

    // 打开一篇已撤下文章 -> 返回 422 KB_UNAVAILABLE
    await w.find('[data-test="kb-reader-close-btn"]').trigger('click')
    await ks.loadStaffReader(U3)
    await flushPromises()
    expect(w.find('[data-test="kb-reader-title"]').exists()).toBe(false)
    expect(w.find('[data-test="kb-reader-body"]').exists()).toBe(false)
    expect(JSON.stringify(ks.$state)).not.toContain('新正文')
    expect(w.find('[data-test="kb-error-alert"]').attributes('data-action-kind')).toBe('clear-content')
    await w.find('[data-test="kb-err-clear-content"]').trigger('click')
    expect(w.find('[data-test="kb-reader-access-notice"]').exists()).toBe(true)
    w.unmount()
  })

  it('我的收藏 073 显示过滤后 total；游标 422 11_073_CURSOR 自动重置一次；019 失效收藏本地移除且不删服务端收藏', async () => {
    const oneFav = [{ entry_id: U2, title: '收藏文档', revision_id: U1, saved_at: '2026-12-20T00:00:00Z' }]
    m.listMyKbFavorites
      .mockRejectedValueOnce(new ApiClientError(422, '11_073_CURSOR', '游标失效'))
      .mockResolvedValue({ items: oneFav, hasMore: false, nextCursor: null, total: 1 })
    m.readStaffKnowledge.mockRejectedValueOnce(new ApiClientError(422, '11_019_KB_UNAVAILABLE', '资料不可访问'))

    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeSearchView, pinia)
    await flushPromises()
    expect(m.listMyKbFavorites.mock.calls.length).toBe(2)
    expect(m.listMyKbFavorites.mock.calls[1]![0]).toEqual({ limit: 20, cursor: null })

    await w.findAll('.el-tabs__item').find((el) => el.text().includes('我的收藏'))!.trigger('click')
    await flushPromises()
    expect(w.find('[data-test="kb-fav-total-label"]').text()).toContain('共 1 篇')
    expect(w.find('[data-test="kb-fav-title"]').text()).toBe('收藏文档')

    // 修改后续加载返回空（模拟已失效收藏被服务端过滤）
    m.listMyKbFavorites.mockResolvedValue({ items: [], hasMore: false, nextCursor: null, total: 0 })
    await w.find('[data-test="kb-fav-open-btn"]').trigger('click')
    await flushPromises()
    expect(m.setKbFavorite).not.toHaveBeenCalled()
    expect(w.text()).not.toContain('data-test="kb-fav-title"')
    expect(w.findAll('[data-test="kb-fav-item"]')).toHaveLength(0)
    w.unmount()
  })

  it('互链 051 使用 revision_id 查询，不可点击链接 target_available=false 禁用', async () => {
    m.readStaffKnowledge.mockResolvedValue({ data: { title: '正文', body: '正文', attachments: [], usage_id: U4, entry_id: U2, revision_id: U1 }, requestId: 'r' })
    m.listKbRecords.mockImplementation((key: string) => {
      if (key === 'kb-link') return Promise.resolve({ items: [
        { id: U1, target_id: U2, target_title: '禁用互链', target_available: false },
        { id: U2, target_id: U3, target_title: '正常互链', target_available: true },
      ], hasMore: false })
      if (key === 'kb-revision') return Promise.resolve({ items: [{ id: U5, revision: 2, state: 'approved' }], hasMore: false })
      return Promise.resolve({ items: [], hasMore: false })
    })
    m.getKbRecord.mockResolvedValue({ data: { id: U2, row_version: 1 } })

    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeSearchView, pinia)
    const ks = useKnowledgeStore(pinia)
    await ks.loadStaffReader(U1)
    // 通过 openRead 触发互链加载：直接点击检索路径或触发 reader
    await setFieldValue(w, '[data-test="kb-search-input"]', '正文')
    m.searchStaffKnowledge.mockResolvedValueOnce({ items: [{ revision_id: U1, title: '正文', snippet: '正文', space_kind: 'internal' }], hasMore: false })
    await w.find('[data-test="kb-search-form"]').trigger('submit')
    await flushPromises()
    await w.find('[data-test="kb-result-open-btn"]').trigger('click')
    await flushPromises()

    const linkCalls = m.listKbRecords.mock.calls.filter((c) => c[0] === 'kb-link')
    expect(linkCalls[0]![1]).toEqual({ revision_id: U1 })
    const disabled = w.find('[data-test="kb-link-disabled"]')
    expect(disabled.exists()).toBe(true)
    expect(disabled.attributes('disabled')).toBeDefined()
    expect(w.findAll('[data-test="kb-link-open"]')).toHaveLength(1)
    w.unmount()
  })

  it('互链 051 目标 target_title=null/target_available=false 或下架时按不可见占位展示，绝不渲染标题与空标题、不显示故障告警', async () => {
    m.readStaffKnowledge.mockResolvedValue({ data: { title: '源文档', body: '源正文', attachments: [], usage_id: U4, entry_id: U5, revision_id: U1 }, requestId: 'r' })
    m.listKbRecords.mockImplementation((key: string) => {
      if (key === 'kb-link') return Promise.resolve({
        items: [
          { id: U3, target_id: U2, target_title: null, target_available: false, anchor: '锚点甲' },
          { id: U4, target_id: U3, target_title: '不可见目标残留标题严禁显示', target_available: false, anchor: '' },
          { id: U2, target_id: U4, target_title: '可见目标文档', target_available: true, anchor: '' },
        ],
        hasMore: false,
      })
      if (key === 'kb-revision') return Promise.resolve({ items: [{ id: U5, revision: 1, state: 'approved' }], hasMore: false })
      return Promise.resolve({ items: [], hasMore: false })
    })
    m.getKbRecord.mockResolvedValue({ data: { id: U4, row_version: 1 } })

    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeSearchView, pinia)
    await setFieldValue(w, '[data-test="kb-search-input"]', '源文档')
    m.searchStaffKnowledge.mockResolvedValueOnce({ items: [{ revision_id: U1, title: '源文档', snippet: '源文档', space_kind: 'internal' }], hasMore: false })
    await w.find('[data-test="kb-search-form"]').trigger('submit')
    await flushPromises()
    await w.find('[data-test="kb-result-open-btn"]').trigger('click')
    await flushPromises()

    const section = w.find('[data-test="kb-links-section"]')
    expect(section.exists()).toBe(true)
    const titles = section.findAll('[data-test="kb-link-title"]').map((t) => t.text())
    expect(titles).toEqual(['目标知识不可见或已下架', '目标知识不可见或已下架', '可见目标文档'])
    expect(section.text()).not.toContain('不可见目标残留标题严禁显示')
    expect(section.findAll('[data-test="kb-link-placeholder"]')).toHaveLength(2)
    expect(section.findAll('[data-test="kb-link-disabled"]')).toHaveLength(2)
    expect(section.findAll('[data-test="kb-link-open"]')).toHaveLength(1)
    expect(section.find('[data-test="kb-error-alert"]').exists()).toBe(false)
    w.unmount()
  })

  it('互链点击瞬间目标被撤权/隐藏（044 或 058 404 *_HIDDEN）：按不可见占位提示处理，不弹故障 KbErrorAlert', async () => {
    m.readStaffKnowledge.mockResolvedValue({ data: { title: '源文档', body: '源正文', attachments: [], usage_id: U4, entry_id: U5, revision_id: U1 }, requestId: 'r' })
    m.listKbRecords.mockImplementation((key: string) => {
      if (key === 'kb-link') return Promise.resolve({ items: [{ id: U3, target_id: U2, target_title: '原本可见互链', target_available: true }], hasMore: false })
      if (key === 'kb-revision') return Promise.reject(new ApiClientError(404, '11_044_HIDDEN', '目标不可见'))
      return Promise.resolve({ items: [], hasMore: false })
    })
    m.getKbRecord.mockResolvedValue({ data: { id: U2, row_version: 1 } })

    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeSearchView, pinia)
    await setFieldValue(w, '[data-test="kb-search-input"]', '源文档')
    m.searchStaffKnowledge.mockResolvedValueOnce({ items: [{ revision_id: U1, title: '源文档', snippet: '源文档', space_kind: 'internal' }], hasMore: false })
    await w.find('[data-test="kb-search-form"]').trigger('submit')
    await flushPromises()
    await w.find('[data-test="kb-result-open-btn"]').trigger('click')
    await flushPromises()

    expect(w.findAll('[data-test="kb-link-open"]')).toHaveLength(1)
    await w.find('[data-test="kb-link-open"]').trigger('click')
    await flushPromises()

    const section = w.find('[data-test="kb-links-section"]')
    expect(section.find('[data-test="kb-error-alert"]').exists()).toBe(false)
    expect(section.find('[data-test="kb-link-notice"]').exists()).toBe(true)
    expect(section.find('[data-test="kb-link-notice"]').text()).toContain('11_044_HIDDEN')
    expect(section.find('[data-test="kb-link-notice"]').text()).toContain('非系统故障')
    expect(w.findAll('[data-test="kb-link-open"]')).toHaveLength(0)
    expect(w.find('[data-test="kb-link-disabled"]').attributes('disabled')).toBeDefined()
    w.unmount()
  })
})
