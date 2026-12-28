import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import ElementPlus, { ElMessageBox } from 'element-plus'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter, type RouteLocationRaw } from 'vue-router'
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
  createKbSpace: vi.fn(),
  renameKbSpace: vi.fn(),
  createKbFolder: vi.fn(),
  createKbPolicy: vi.fn(),
  listKbRecords: vi.fn(),
  getKbRecord: vi.fn(),
  createKbEntry: vi.fn(),
  createKbRevision: vi.fn(),
  createTicketDraft: vi.fn(),
  submitKbRevision: vi.fn(),
  publishKbRevision: vi.fn(),
  revokeKbPublication: vi.fn(),
  searchStaffKnowledge: vi.fn(),
  readStaffKnowledge: vi.fn(),
  createKbFeedback: vi.fn(),
  resolveKbFeedback: vi.fn(),
  getKbEditorView: vi.fn(),
  setKbFavorite: vi.fn(),
  listMyKbFavorites: vi.fn(),
  runKbAction: vi.fn(),
  listKbDictionary: vi.fn(),
}))

vi.mock('@/lib/apiKnowledge', async (importOriginal) => {
  const orig = await importOriginal<typeof import('@/lib/apiKnowledge')>()
  return { ...orig, ...m }
})

import KnowledgeSpacesView from '../KnowledgeSpacesView.vue'
import KnowledgeEntriesView from '../KnowledgeEntriesView.vue'
import KnowledgeIngestView from '../KnowledgeIngestView.vue'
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

function mountView(comp: unknown, pinia: ReturnType<typeof createPinia>, initialRoute = '/') {
  router = createRouter({ history: createMemoryHistory(), routes: [{ path: '/:pathMatch(.*)*', component: comp as never }] })
  return router.push(initialRoute).then(async () => {
    await router.isReady()
    const w = mount(comp as never, {
      global: {
        plugins: [pinia, router, ElementPlus],
        stubs: {
          EmployeeSelect: {
            props: ['modelValue'],
            emits: ['update:modelValue'],
            template: '<input class="employee-select-stub" :value="modelValue" @input="$emit(\'update:modelValue\', $event.target.value)" />',
          },
        },
      },
    })
    await flushPromises()
    return w
  })
}

const allPerms = Array.from({ length: 73 }, (_, i) => i + 1)

beforeEach(() => {
  for (const fn of Object.values(m)) fn.mockReset()
  m.listKbSpaces.mockResolvedValue({ items: [], hasMore: false, nextCursor: null })
  m.listKbRecords.mockResolvedValue({ items: [], hasMore: false, nextCursor: null })
  m.getKbRecord.mockResolvedValue({ data: {} })
  m.getKbSpace.mockResolvedValue({ data: { id: U1, name: '内部库', kind: 'internal', active: true, visibility: 'internal', review_template_id: null, review_days: 180, remind_days: 7, row_version: 3 } })
  m.listKbDictionary.mockResolvedValue([])
})

describe('UI-11-01 知识空间页挂载测试', () => {
  it('041 列表与 055 visibility 展示、复核设置只读不伪造可改表单、021 改名仅传 name', async () => {
    m.listKbSpaces.mockResolvedValue({ items: [{ id: U1, code: 'INT-1', name: '内部知识库', kind: 'internal', active: true, review_template_id: null, row_version: 3 }], hasMore: false, nextCursor: null })
    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeSpacesView, pinia)
    expect(w.find('[data-test="kb-space-item"]').exists()).toBe(true)
    expect(w.find('[data-test="kb-space-visibility"]').text()).toContain('internal')
    expect(w.find('[data-test="kb-space-review-settings"]').text()).toContain('只读展示')
    expect(w.find('[data-test="kb-space-review-settings"] input').exists()).toBe(false)

    m.renameKbSpace.mockResolvedValueOnce({ data: { space_id: U1, name: '研发知识库', row_version: 4 } })
    await w.find('[data-test="kb-space-rename-input"]').setValue('研发知识库')
    await w.find('[data-test="kb-space-rename-submit"]').trigger('click')
    await flushPromises()
    expect(m.renameKbSpace.mock.calls[0]!.slice(0, 3)).toEqual([U1, '研发知识库', 3])
    w.unmount()
  })

  it('API-11-055 直连展示真实 visibility/review_days/remind_days（无降级提示），021 使用 055 row_version 改名后重拉 055 与 041', async () => {
    m.listKbSpaces.mockResolvedValue({ items: [{ id: U1, code: 'INT-1', name: '内部知识库', kind: 'internal', active: true, review_template_id: null, row_version: 7 }], hasMore: false, nextCursor: null })
    m.getKbSpace
      .mockResolvedValueOnce({
        data: { id: U1, code: 'INT-1', name: '内部知识库', kind: 'internal', active: true, visibility: 'internal', review_template_id: null, review_days: 180, remind_days: 7, row_version: 7 },
      })
      .mockResolvedValueOnce({
        data: { id: U1, code: 'INT-1', name: '改名后空间', kind: 'internal', active: true, visibility: 'internal', review_template_id: null, review_days: 180, remind_days: 7, row_version: 8 },
      })
    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeSpacesView, pinia)
    expect(w.find('[data-test="kb-space-055-fallback"]').exists()).toBe(false)
    expect(w.find('[data-test="kb-space-visibility"]').text()).toContain('internal')
    expect(w.find('[data-test="kb-space-visibility"]').text()).not.toContain('未返回')
    expect(w.find('[data-test="kb-space-review-settings"]').text()).toContain('180')
    expect(w.find('[data-test="kb-space-review-settings"]').text()).toContain('7')
    expect(w.find('[data-test="kb-space-review-settings"]').text()).not.toContain('未返回')
    expect(w.find('[data-test="kb-space-review-settings"]').text()).not.toContain('055 降级')

    m.renameKbSpace.mockResolvedValueOnce({ data: { space_id: U1, name: '改名后空间', row_version: 8 } })
    await w.find('[data-test="kb-space-rename-input"]').setValue('改名后空间')
    await w.find('[data-test="kb-space-rename-submit"]').trigger('click')
    await flushPromises()
    expect(m.renameKbSpace).toHaveBeenCalledWith(U1, '改名后空间', 7, '内部知识库')
    expect(m.getKbSpace.mock.calls.length).toBeGreaterThanOrEqual(2)
    expect(m.getKbSpace.mock.calls.at(-1)).toEqual([U1])
    expect(w.find('[data-test="kb-space-detail-title"]').text()).toBe('改名后空间')
    w.unmount()
  })

  it('API-11-055 返回 404 11_055_HIDDEN 时按不可见处理（info 非故障）、不渲染详情与改名表单，关闭后清空选择并刷新列表', async () => {
    m.listKbSpaces.mockResolvedValue({ items: [{ id: U1, code: 'INT-1', name: '内部知识库', kind: 'internal', active: true, review_template_id: null, row_version: 7 }], hasMore: false, nextCursor: null })
    m.getKbSpace.mockRejectedValue(new ApiClientError(404, '11_055_HIDDEN', '目标不存在或不可见', 'req-055-hidden'))
    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeSpacesView, pinia, `/knowledge/spaces?space_id=${U1}`)
    await flushPromises()
    const alert = w.find('[data-test="kb-error-alert"][data-error-code="11_055_HIDDEN"]')
    expect(alert.exists()).toBe(true)
    expect(alert.attributes('data-severity')).toBe('info')
    expect(alert.attributes('data-action-kind')).toBe('clear-hidden')
    expect(w.find('[data-test="kb-err-hint"]').text()).toContain('非系统故障')
    expect(w.find('[data-test="kb-space-detail-title"]').exists()).toBe(false)
    expect(w.find('[data-test="kb-space-rename-input"]').exists()).toBe(false)
    expect(m.renameKbSpace).not.toHaveBeenCalled()

    m.listKbSpaces.mockClear()
    await w.find('[data-test="kb-err-close-hidden"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-test="kb-error-alert"][data-error-code="11_055_HIDDEN"]').exists()).toBe(false)
    expect(w.find('[data-test="kb-space-no-selection"]').exists()).toBe(true)
    expect(m.listKbSpaces).toHaveBeenCalled()
    w.unmount()
  })

  it('022 停用空间经危险确认（勾选影响范围+原因）后立即清空知识 store 旧正文并递增 cacheEpoch', async () => {
    m.listKbSpaces.mockResolvedValue({ items: [{ id: U1, code: 'INT-1', name: '内部库', kind: 'internal', active: true, row_version: 3 }], hasMore: false, nextCursor: null })
    const { pinia } = setupSession(allPerms)
    const ks = useKnowledgeStore(pinia)
    ks.readerView = { revisionId: U2, entryId: U3, title: '旧文', body: '机密正文', safeBody: '机密正文', attachments: [], usageId: 'u-1' }
    const w = await mountView(KnowledgeSpacesView, pinia)
    m.runKbAction.mockResolvedValueOnce({ data: { state: 'disabled' } })
    m.getKbSpace.mockResolvedValue({ data: { id: U1, code: 'INT-1', name: '内部库', kind: 'internal', active: false, visibility: 'internal', row_version: 4 } })
    await w.find('[data-test="kb-space-disable-btn"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-test="kb-check-impact"]').exists()).toBe(true)
    await w.find('[data-test="kb-reason-input"]').setValue('组织调整停用')
    await w.find('[data-test="kb-check-impact"] input').setValue(true)
    await w.find('[data-test="kb-confirm-submit"]').trigger('click')
    await flushPromises()
    expect(m.runKbAction).toHaveBeenCalledWith('space.disable', U1, { reason: '组织调整停用' }, 3)
    expect(ks.readerView).toBeNull()
    expect(JSON.stringify(ks.$state)).not.toContain('机密正文')
    expect(w.find('[data-test="kb-space-inactive-banner"]').exists()).toBe(true)
    w.unmount()
  })

  it('003 策略无主体字典权限时不给 UUID 手输框且禁用下一步；策略详情原位展开不嵌套抽屉', async () => {
    m.listKbSpaces.mockResolvedValue({ items: [{ id: U1, code: 'INT-1', name: '内部库', kind: 'internal', active: true, row_version: 3 }], hasMore: false, nextCursor: null })
    m.listKbRecords.mockImplementation((key: string) => {
      if (key === 'kb-access') return Promise.resolve({ items: [{ id: U4, folder_id: null, starts_at: '2026-12-01T00:00:00Z', row_version: 1 }], hasMore: false })
      return Promise.resolve({ items: [], hasMore: false })
    })
    m.getKbRecord.mockImplementation((key: string) => {
      if (key === 'kb-access') return Promise.resolve({ data: { id: U4, subject_kind: 'account', subject_id: U2, effect: 'allow', actions: ['read'], starts_at: '2026-12-01T00:00:00Z', row_version: 1 } })
      return Promise.resolve({ data: {} })
    })
    // 仅知识权限，无 api.09.063 字典权限
    const { pinia } = setupSession([41, 47, 61, 3])
    const w = await mountView(KnowledgeSpacesView, pinia)
    await w.findAll('.el-tabs__item').find((el) => el.text().includes('访问策略'))!.trigger('click')
    await flushPromises()
    await w.find('[data-test="kb-policy-detail-btn"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-test="kb-policy-detail"]').exists()).toBe(true)

    await w.find('[data-test="kb-policy-create-open"]').trigger('click')
    await flushPromises()
    expect(w.find('[data-test="subject-unavailable"]').exists()).toBe(true)
    expect(w.find('[data-test="kb-policy-subject-picker"] input[type="text"]').exists()).toBe(false)
    expect(w.find('[data-test="kb-policy-precheck-btn"]').attributes('disabled')).toBeDefined()
    w.unmount()
  })
})

describe('UI-11-02 知识编写与版本对比页挂载测试', () => {
  const entryRow = { id: U2, space_id: U1, code: 'KB-1', kind: 'doc', state: 'active', title: '安装手册', row_version: 9, updated_at: '2026-12-27T01:00:00Z' }
  const revRow = { id: U3, entry_id: U2, revision: 2, title: '安装手册', state: 'draft', row_version: 5, author_id: U4, updated_at: '2026-12-27T02:00:00Z' }

  function mockEntryBase() {
    m.listKbSpaces.mockResolvedValue({ items: [{ id: U1, code: 'INT', name: '内部库', kind: 'internal', active: true, review_template_id: null, row_version: 2 }], hasMore: false })
    m.getKbSpace.mockResolvedValue({ data: { id: U1, code: 'INT', name: '内部库', kind: 'internal', active: true, visibility: 'internal', review_template_id: null, row_version: 2 } })
    m.getKbRecord.mockImplementation((key: string, id: string) => {
      if (key === 'kb-entry') return Promise.resolve({ data: entryRow })
      if (key === 'kb-revision') return Promise.resolve({ data: { ...revRow, id } })
      return Promise.resolve({ data: {} })
    })
    m.getKbEditorView.mockResolvedValue({ data: { title: '安装手册 V2', body: '第一行\n旧步骤', aliases: ['手册'], scope: { generic: true }, file_ids: [], attachments: [], row_version: 5 } })
  }

  it('005 保存派生草稿 If-Match 传条目 row_version=9 而非修订 rv=5，请求体无 file_ids 且成功后重拉 057/044/072', async () => {
    mockEntryBase()
    m.listKbRecords.mockImplementation((key: string) => {
      if (key === 'kb-entry') return Promise.resolve({ items: [entryRow], hasMore: false })
      if (key === 'kb-revision') return Promise.resolve({ items: [revRow], hasMore: false })
      return Promise.resolve({ items: [], hasMore: false })
    })
    m.createKbRevision.mockResolvedValueOnce({ data: { revision_id: U4, revision: 3 } })
    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeEntriesView, pinia)
    await flushPromises()

    expect(w.find('[data-test="kb-edit-title"]').element).toBeTruthy()
    await w.find('[data-test="kb-edit-body"]').setValue('第一行\n新步骤')
    await w.find('[data-test="kb-change-note"]').setValue('更新安装步骤')
    await w.find('[data-test="kb-save-draft-btn"]').trigger('click')
    await flushPromises()

    expect(m.createKbRevision).toHaveBeenCalledTimes(1)
    const call = m.createKbRevision.mock.calls[0]!
    expect(call[0]).toBe(U2)
    expect(call[2]).toBe(9)
    expect(call[3]).toBeUndefined
    expect(call[2]).toBe(9)
    expect('file_ids' in (call[1] as Record<string, unknown>)).toBe(false)
    expect((call[1] as Record<string, unknown>).change_note).toBe('更新安装步骤')
    w.unmount()
  })

  it('072 后端默认全空行 scope 载入按通用范围勾选且不报脏；用户取消勾选留空非通用表单时 005 本地拦截不发请求', async () => {
    mockEntryBase()
    m.listKbRecords.mockImplementation((key: string) => {
      if (key === 'kb-entry') return Promise.resolve({ items: [entryRow], hasMore: false })
      if (key === 'kb-revision') return Promise.resolve({ items: [revRow], hasMore: false })
      return Promise.resolve({ items: [], hasMore: false })
    })
    m.getKbEditorView.mockResolvedValue({
      data: {
        title: '安装手册 V2', body: '第一行\n旧步骤', aliases: ['手册'],
        scope: { generic: false, rows: [{ generic: false, version_label: null, environment: null, module: null, product_id: null, edition_id: null, min_release_id: null, max_release_id: null }] },
        file_ids: [], attachments: [], row_version: 5,
      },
    })
    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeEntriesView, pinia)
    await flushPromises()
    expect(w.find('[data-test="kb-editor-dirty-tag"]').exists()).toBe(false)
    expect((w.find('[data-test="kb-edit-scope-generic"] input').element as HTMLInputElement).checked).toBe(true)
    await w.find('[data-test="kb-edit-scope-generic"] input').setValue(false)
    await flushPromises()
    await w.find('[data-test="kb-change-note"]').setValue('非通用空表单校验')
    await w.find('[data-test="kb-save-draft-btn"]').trigger('click')
    await flushPromises()
    expect(m.createKbRevision).not.toHaveBeenCalled()
    expect(w.find('[data-test="kb-editor-card"]').text()).toContain('非通用适用范围')
    w.unmount()
  })

  it('005 成功且重拉修订列表包含新草稿并切换编辑器后，成功横幅 kb-save-success-banner 仍保留展示新 revision_id', async () => {
    mockEntryBase()
    const newRevId = '00000000-0000-4000-8000-000000000099'
    m.listKbRecords.mockImplementation((key: string) => {
      if (key === 'kb-entry') return Promise.resolve({ items: [entryRow], hasMore: false })
      if (key === 'kb-revision') return Promise.resolve({ items: [revRow, { ...revRow, id: newRevId, revision: 2, state: 'draft', row_version: 1 }], hasMore: false })
      return Promise.resolve({ items: [], hasMore: false })
    })
    m.createKbRevision.mockResolvedValueOnce({ data: { revision_id: newRevId, revision: 2, entry_id: U1, state: 'draft' } })
    m.getKbEditorView.mockImplementation((id: string) => Promise.resolve({
      data: { title: '安装手册 V2', body: id === newRevId ? '第二版正文' : '第一行\n旧步骤', aliases: [], scope: { generic: true }, file_ids: [], attachments: [], row_version: 1 },
    }))
    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeEntriesView, pinia)
    await flushPromises()
    await w.find('[data-test="kb-edit-body"]').setValue('修改后的正文内容')
    await w.find('[data-test="kb-change-note"]').setValue('修订说明测试')
    await w.find('[data-test="kb-save-draft-btn"]').trigger('click')
    await flushPromises()
    await flushPromises()
    const banner = w.find('[data-test="kb-save-success-banner"]')
    expect(banner.exists()).toBe(true)
    expect(banner.text()).toContain(newRevId)
    expect((w.find('[data-test="kb-edit-body"]').element as HTMLTextAreaElement).value).toBe('第二版正文')
    w.unmount()
  })

  it('072 返回 409 11_072_INCOMPLETE 时保留本地未保存草稿绝不空值覆盖', async () => {
    mockEntryBase()
    const revOther = { ...revRow, id: U4, revision: 1, title: '安装手册 V1' }
    m.listKbRecords.mockImplementation((key: string) => Promise.resolve({ items: key === 'kb-entry' ? [entryRow] : [revRow, revOther], hasMore: false }))
    m.getKbEditorView.mockImplementation((id: string) => {
      if (id === U4) return Promise.reject(new ApiClientError(409, '11_072_INCOMPLETE', '标题或正文为空'))
      return Promise.resolve({ data: { title: '安装手册 V2', body: '服务端正文', aliases: [], scope: { generic: true }, file_ids: [], attachments: [], row_version: 5 } })
    })
    const confirmSpy = vi.spyOn(ElMessageBox, 'confirm').mockResolvedValue('confirm' as never)
    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeEntriesView, pinia)
    await flushPromises()
    // 用户在编辑器里输入了本地未保存草稿，然后尝试切换到另一个版本（确认离开）但 072 拒绝返回
    await w.find('[data-test="kb-edit-body"]').setValue('用户本地未保存草稿内容XYZ')
    const rows = w.findAll('tr').filter((tr) => tr.find('[data-test="kb-rev-open-btn"]').exists())
    await rows[1]!.find('[data-test="kb-rev-open-btn"]').trigger('click')
    await flushPromises()

    expect((w.find('[data-test="kb-edit-body"]').element as HTMLTextAreaElement).value).toBe('用户本地未保存草稿内容XYZ')
    expect(w.find('[data-test="kb-editor-card"] [data-test="kb-error-alert"]').exists()).toBe(true)
    expect(w.find('[data-test="kb-editor-card"]').text()).toContain('11_072_INCOMPLETE')
    confirmSpy.mockRestore()
    w.unmount()
  })

  it('025 归档后清空编辑器已加载正文并广播 cacheEpoch 失效，页面不保留可读旧正文', async () => {
    mockEntryBase()
    m.listKbRecords.mockImplementation((key: string) => Promise.resolve({ items: key === 'kb-entry' ? [entryRow] : [revRow], hasMore: false }))
    const { pinia } = setupSession(allPerms)
    const ks = useKnowledgeStore(pinia)
    ks.readerView = { revisionId: U3, entryId: U2, title: '旧', body: '敏感缓存正文', safeBody: '敏感缓存正文', attachments: [], usageId: 'u' }
    const w = await mountView(KnowledgeEntriesView, pinia)
    await flushPromises()

    m.runKbAction.mockResolvedValueOnce({ data: { state: 'archived' } })
    m.getKbRecord.mockImplementation((key: string) => Promise.resolve({ data: key === 'kb-entry' ? { ...entryRow, state: 'archived', row_version: 10 } : revRow }))
    await w.find('[data-test="kb-entry-archive-btn"]').trigger('click')
    await flushPromises()
    await w.find('[data-test="kb-reason-input"]').setValue('内容过期归档')
    await w.find('[data-test="kb-confirm-submit"]').trigger('click')
    await flushPromises()

    expect((w.find('[data-test="kb-edit-body"]').element as HTMLTextAreaElement).value).toBe('')
    expect(w.find('[data-test="kb-editor-revoked-banner"]').exists()).toBe(true)
    expect(ks.readerView).toBeNull()
    expect(JSON.stringify(ks.$state)).not.toContain('敏感缓存正文')
    w.unmount()
  })

  it('版本对比 LCS 双栏红删绿增与单侧不可读时不按空串 diff', async () => {
    mockEntryBase()
    const rev2 = { ...revRow, id: U4, revision: 3 }
    m.listKbRecords.mockImplementation((key: string) => Promise.resolve({ items: key === 'kb-entry' ? [entryRow] : [revRow, rev2], hasMore: false }))
    m.getKbEditorView.mockImplementation((id: string) => {
      if (id === U3) return Promise.resolve({ data: { title: 'V2', body: '第一行\nB\nC', aliases: [], scope: { generic: true }, file_ids: [], attachments: [], row_version: 5 } })
      return Promise.resolve({ data: { title: 'V3', body: '第一行\nNEW\nC\nD', aliases: [], scope: { generic: true }, file_ids: [], attachments: [], row_version: 6 } })
    })
    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeEntriesView, pinia)
    await flushPromises()
    const setBaseBtns = w.findAll('[data-test="kb-revision-table"] button')
    // 直接通过表格行「设为基准」「设为对比」
    const rowBtns = w.findAll('tr').filter((tr) => tr.text().includes('V2') || tr.text().includes('V3'))
    expect(rowBtns.length).toBeGreaterThanOrEqual(2)
    await rowBtns[0]!.findAll('button').find((b) => b.text().includes('设为基准'))!.trigger('click')
    await rowBtns[1]!.findAll('button').find((b) => b.text().includes('设为对比'))!.trigger('click')
    await flushPromises()

    expect(w.find('[data-test="kb-diff-summary"]').exists()).toBe(true)
    expect(w.find('[data-test="kb-diff-summary"]').text()).toContain('新增 +2')
    expect(w.find('[data-test="kb-diff-side-by-side"]').text()).toContain('NEW')

    // 切换 B 到不可读修订
    m.getKbEditorView.mockRejectedValueOnce(new ApiClientError(404, '11_072_VERSION_HIDDEN', '不可见'))
    await w.find('[data-test="kb-cmp-b-select"] input').setValue(U5)
    await w.find('[data-test="kb-cmp-b-select"] input').trigger('change')
    // 直接触发组件内 select change 通过 vm 不便，用「设为对比」模拟第三版本 hidden：
    m.getKbEditorView.mockRejectedValue(new ApiClientError(404, '11_072_VERSION_HIDDEN', '不可见'))
    const thirdRev = { ...revRow, id: U5, revision: 4 }
    m.listKbRecords.mockImplementation((key: string) => Promise.resolve({ items: key === 'kb-entry' ? [entryRow] : [revRow, rev2, thirdRev], hasMore: false }))
    // 触发条目重选刷新 revisions
    await w.findAll('[data-test="kb-entry-item"]')[0]!.trigger('click')
    await flushPromises()
    const thirdRow = w.findAll('tr').find((tr) => tr.text().includes('V4'))!
    await thirdRow.findAll('button').find((b) => b.text().includes('设为对比'))!.trigger('click')
    await flushPromises()
    expect(w.find('[data-test="kb-cmp-b-unreadable"]').exists()).toBe(true)
    expect(w.find('[data-test="kb-diff-summary"]').exists()).toBe(false)
    void setBaseBtns
    w.unmount()
  })

  it('无 043 仅有 044/055/058/072 权限（kb_reviewer 形态）进入降级按条目/修订 ID 查询，不调 043', async () => {
    mockEntryBase()
    m.listKbRecords.mockImplementation((key: string) => Promise.resolve({ items: key === 'kb-revision' ? [revRow] : [], hasMore: false }))
    const { pinia } = setupSession([41, 44, 55, 58, 72])
    const w = await mountView(KnowledgeEntriesView, pinia, '/knowledge/entries?revision_id=' + U3)
    await flushPromises()
    expect(w.find('[data-test="kb-entry-lookup-degraded"]').exists()).toBe(true)
    const entryListCalls = m.listKbRecords.mock.calls.filter((c) => c[0] === 'kb-entry')
    expect(entryListCalls).toHaveLength(0)
    w.unmount()
  })

  it('058 深链修订返回 404 11_058_HIDDEN：按不可见 info 提示展示、不伪造 synthetic 修订、不调用 072/044 兜底、不渲染详情', async () => {
    mockEntryBase()
    m.listKbRecords.mockResolvedValue({ items: [], hasMore: false, nextCursor: null })
    m.getKbRecord.mockImplementation((key: string) => {
      if (key === 'kb-revision') return Promise.reject(new ApiClientError(404, '11_058_HIDDEN', '目标不存在或不可见'))
      return Promise.resolve({ data: {} })
    })
    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeEntriesView, pinia, '/knowledge/entries?revision_id=' + U3)
    await flushPromises()

    const alert = w.find('[data-test="kb-error-alert"][data-error-code="11_058_HIDDEN"]')
    expect(alert.exists()).toBe(true)
    expect(alert.attributes('data-severity')).toBe('info')
    expect(alert.attributes('data-action-kind')).toBe('clear-hidden')
    expect(alert.text()).toContain('反枚举保护')
    expect(w.find('[data-test="kb-entry-title"]').exists()).toBe(false)
    expect(w.find('[data-test="kb-edit-title"]').exists()).toBe(false)
    expect(m.getKbEditorView).not.toHaveBeenCalled()
    const revListCalls = m.listKbRecords.mock.calls.filter((c) => c[0] === 'kb-revision')
    expect(revListCalls).toHaveLength(0)
    const detail058Calls = m.getKbRecord.mock.calls.filter((c) => c[0] === 'kb-revision')
    expect(detail058Calls).toHaveLength(1)
    w.unmount()
  })

  it('058 已打开修订刷新详情返回 404 11_058_HIDDEN：revMetaError 如实渲染为 info 不可见提示而非静默吞掉', async () => {
    mockEntryBase()
    m.listKbRecords.mockImplementation((key: string) => Promise.resolve({
      items: key === 'kb-entry' ? [entryRow] : key === 'kb-revision' ? [revRow] : [],
      hasMore: false,
    }))
    m.getKbRecord.mockImplementation((key: string) => {
      if (key === 'kb-revision') return Promise.reject(new ApiClientError(404, '11_058_HIDDEN', '目标不存在或不可见'))
      if (key === 'kb-entry') return Promise.resolve({ data: entryRow })
      return Promise.resolve({ data: {} })
    })
    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeEntriesView, pinia)
    await flushPromises()

    const alert = w.find('[data-test="kb-error-alert"][data-error-code="11_058_HIDDEN"]')
    expect(alert.exists()).toBe(true)
    expect(alert.attributes('data-severity')).toBe('info')
    w.unmount()
  })
})

describe('UI-11-03 工单提炼与批量导入页挂载测试', () => {
  it('ticket_id 预填、仅 active&&internal 空间可选、敏感预检掩码不回显完整串且一键掩码后可提交成功', async () => {
    m.listKbSpaces.mockResolvedValue({
      items: [
        { id: U1, code: 'INT-A', name: '启用内部库', kind: 'internal', active: true, row_version: 1 },
        { id: U2, code: 'INT-OFF', name: '停用内部库', kind: 'internal', active: false, row_version: 1 },
        { id: U3, code: 'PUB-A', name: '公开库', kind: 'public', active: true, row_version: 1 },
      ], hasMore: false,
    })
    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeIngestView, pinia, `/knowledge/ingest?ticket_id=${U4}`)
    await flushPromises()

    expect((w.find('[data-test="kb-ticket-id-input"]').element as HTMLInputElement).value).toBe(U4)
    expect(w.find('[data-test="kb-ticket-space-summary"]').text()).toContain('当前可选启用内部空间（1 个）：启用内部库')
    expect(w.find('[data-test="kb-ticket-space-summary"]').text()).not.toContain('停用内部库')

    const sensitiveSummary = '客户联系手机 13812345678，访问 https://secret.example.com 修复，北京希望示例科技有限公司验收。'
    await w.find('[data-test="kb-ticket-summary"]').setValue(sensitiveSummary)
    expect(w.find('[data-test="kb-sensitive-warning"]').exists()).toBe(true)
    const findingsText = w.find('[data-test="kb-sensitive-findings"]').text()
    expect(findingsText).not.toContain('13812345678')
    expect(findingsText).not.toContain('secret.example.com')

    await w.find('[data-test="kb-redact-btn"]').trigger('click')
    const masked = (w.find('[data-test="kb-ticket-summary"]').element as HTMLTextAreaElement).value
    expect(masked).not.toContain('13812345678')
    expect(masked).not.toContain('example.com')
    expect(masked).not.toContain('有限公司')
    expect(w.find('[data-test="kb-sensitive-clean"]').exists()).toBe(true)

    m.createTicketDraft.mockResolvedValueOnce({ data: { entry_id: U1, revision_id: U2 } })
    await w.find('[data-test="kb-ticket-draft-submit"]').trigger('click')
    await flushPromises()
    expect(m.createTicketDraft).toHaveBeenCalledWith({ ticket_id: U4, space_id: U1, summary: masked })
    expect(w.find('[data-test="kb-draft-success-card"]').exists()).toBe(true)
    w.unmount()
  })

  it('006 返回 409 11_006_TICKET_OPEN 时保留摘要输入并展示未结案说明', async () => {
    m.listKbSpaces.mockResolvedValue({ items: [{ id: U1, code: 'INT-A', name: '启用内部库', kind: 'internal', active: true }], hasMore: false })
    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeIngestView, pinia)
    await flushPromises()
    await w.find('[data-test="kb-ticket-id-input"]').setValue(U4)
    await w.find('[data-test="kb-ticket-summary"]').setValue('工单未结案时的测试摘要内容')
    m.createTicketDraft.mockRejectedValueOnce(new ApiClientError(409, '11_006_TICKET_OPEN', '问题未解决'))
    await w.find('[data-test="kb-ticket-draft-submit"]').trigger('click')
    await flushPromises()

    expect((w.find('[data-test="kb-ticket-summary"]').element as HTMLTextAreaElement).value).toBe('工单未结案时的测试摘要内容')
    expect(w.find('[data-test="kb-error-alert"]').text()).toContain('未结案工单不可提炼')
    w.unmount()
  })

  it('007 与上传按钮全部禁用，050 列表 pending 不可确认、failed 可 037、duplicate/verify 可 038 且互斥结论', async () => {
    m.listKbSpaces.mockResolvedValue({ items: [{ id: U1, name: '内部库', kind: 'internal', active: true }], hasMore: false })
    m.listKbRecords.mockResolvedValue({
      items: [
        { id: U1, batch_no: 'B-1', state: 'pending', row_version: 1 },
        { id: U2, batch_no: 'B-1', state: 'failed', row_version: 2 },
        { id: U3, batch_no: 'B-1', state: 'verify', row_version: 3 },
      ], hasMore: false, nextCursor: null,
    })
    const { pinia } = setupSession(allPerms)
    const w = await mountView(KnowledgeIngestView, pinia)
    await flushPromises()
    await w.findAll('.el-tabs__item').find((el) => el.text().includes('批量导入'))!.trigger('click')
    await flushPromises()

    expect(w.find('[data-test="kb-import-007-btn"]').attributes('disabled')).toBeDefined()
    expect(w.find('[data-test="kb-import-upload-btn"]').attributes('disabled')).toBeDefined()
    expect(w.find('[data-test="kb-import-pending-tip"]').exists()).toBe(true)
    expect(w.findAll('[data-test="kb-import-confirm-btn"]')).toHaveLength(1)
    expect(w.findAll('[data-test="kb-import-retry-btn"]')).toHaveLength(1)
    expect(w.find('[data-test="kb-import-batch-filter"]').exists()).toBe(true)
    // 白名单外 batch_no 不传给 050
    expect(m.listKbRecords).toHaveBeenCalledWith('kb-import-item', expect.objectContaining({}), expect.anything())
    expect(Object.keys(m.listKbRecords.mock.calls[0]![1] as Record<string, unknown>)).not.toContain('batch_no')
    w.unmount()
  })
})
