import { beforeEach, describe, expect, it, vi } from 'vitest'
import { configureHttpSession, idempotencyKeys } from '../http'

const apiRequestMock = vi.fn()

beforeEach(() => {
  apiRequestMock.mockReset()
})

vi.mock('../http', async (importOriginal) => {
  const orig = await importOriginal<typeof import('../http')>()
  return {
    ...orig,
    apiRequest: (...args: unknown[]) => apiRequestMock(...args),
  }
})

import {
  createKbEntry,
  createKbFeedback,
  createKbFolder,
  createKbPolicy,
  createKbRevision,
  createKbSpace,
  createTicketDraft,
  getKbEditorView,
  getKbRecord,
  listKbRecords,
  listMyKbFavorites,
  listKbDictionary,
  publishKbRevision,
  listKbSpaces,
  getKbSpace,
  readStaffKnowledge,
  renameKbSpace,
  resolveKbFeedback,
  revokeKbPublication,
  runKbAction,
  searchStaffKnowledge,
  setKbFavorite,
  submitKbRevision,
} from '../apiKnowledge'
import { KB_ACTIONS } from '../knowledgeCatalog'

const U1 = 'aaaaaaaa-0000-4000-8000-000000000001'
const U2 = 'bbbbbbbb-0000-4000-8000-000000000002'
const U3 = 'cccccccc-0000-4000-8000-000000000003'

describe('API-11 apiKnowledge 客户端封装：路径、If-Match、幂等与响应解包', () => {
  beforeEach(() => {
    apiRequestMock.mockReset()
    idempotencyKeys.reset()
    configureHttpSession({ getCsrfToken: () => 'csrf', onUnauthorized: () => {}, onCsrfFailed: () => {} })
  })

  it('001 创建空间请求体不含 entity_id / review_days，返回 space_id 包装', async () => {
    apiRequestMock.mockResolvedValueOnce({ data: { space_id: U1 }, requestId: 'r1' })
    const res = await createKbSpace({ code: 'S1', name: '内部库', kind: 'internal', owner_id: U2, visibility: 'internal', review_template_id: U3 })
    expect(apiRequestMock).toHaveBeenCalledWith('POST', '/api/v1/staff/knowledge/spaces', expect.objectContaining({
      body: { code: 'S1', name: '内部库', kind: 'internal', owner_id: U2, visibility: 'internal', review_template_id: U3 },
      idempotencyScope: 'kb.space.create',
    }))
    expect(res.data).toEqual({ space_id: U1 })
    expect(res.requestId).toBe('r1')
  })

  it('021 改名 PATCH body 只有 name 且传空间 row_version', async () => {
    apiRequestMock.mockResolvedValueOnce({ data: { space_id: U1, name: '新名', row_version: 4 } })
    await renameKbSpace(U1, ' 新名 ', 3)
    expect(apiRequestMock).toHaveBeenCalledWith('PATCH', `/api/v1/staff/records/kb-space/${U1}`, expect.objectContaining({
      body: { name: '新名' },
      version: 3,
      idempotencyScope: `kb.space.rename:${U1}`,
    }))
  })

  it('002/003 目录与策略 If-Match 传空间版本且成功后空间版本需重读', async () => {
    apiRequestMock.mockResolvedValueOnce({ data: { folder_id: U3 } })
    await createKbFolder(U1, { title: '目录 A', sort: 0 }, 5)
    expect(apiRequestMock.mock.calls[0]?.[1]).toBe(`/api/v1/staff/knowledge/spaces/${U1}/folders`)
    expect(apiRequestMock.mock.calls[0]?.[2]).toMatchObject({ version: 5, body: { title: '目录 A', sort: 0 } })

    apiRequestMock.mockResolvedValueOnce({ data: { policy_id: U3 } })
    await createKbPolicy(U1, {
      subject_kind: 'account', subject_id: U2, actions: ['read'], effect: 'allow', starts_at: '2026-12-28T10:00:00Z',
    }, 6)
    expect(apiRequestMock.mock.calls[1]?.[1]).toBe(`/api/v1/staff/knowledge/spaces/${U1}/policies`)
    expect(apiRequestMock.mock.calls[1]?.[2].version).toBe(6)
  })

  it('004/005 绝不传 file_ids；005 If-Match 校验条目 row_version（不是源修订版本）', async () => {
    apiRequestMock.mockResolvedValueOnce({ data: { entry_id: U1, revision_id: U2 } })
    await createKbEntry({ space_id: U1, kind: 'doc', owner_id: U2, title: '标题', body: '正文', file_ids: ['forbidden'] } as never)
    const body004 = apiRequestMock.mock.calls[0]?.[2].body as Record<string, unknown>
    expect('file_ids' in body004).toBe(false)

    apiRequestMock.mockResolvedValueOnce({ data: { revision_id: U3, revision: 2 } })
    await createKbRevision(U1, {
      source_id: U2, title: '标题', body: '正文', scope: { generic: true }, change_note: '派生', file_ids: ['forbidden'],
    } as never, 7)
    const call005 = apiRequestMock.mock.calls[1]!
    expect(call005[1]).toBe(`/api/v1/staff/knowledge/entries/${U1}/revisions`)
    expect(call005[2].version).toBe(7)
    expect('file_ids' in (call005[2].body as Record<string, unknown>)).toBe(false)
    expect(call005[2].body.source_id).toBe(U2)

    await expect(createKbRevision(U1, { source_id: U2, title: 't', body: 'b', scope: { generic: true }, change_note: 'c' }, 0)).rejects.toThrow('row_version')
  })

  it('006/008/009/010/011 专用接口版本与 body 契约', async () => {
    apiRequestMock.mockResolvedValue({ data: {} })
    await createTicketDraft({ ticket_id: U1, space_id: U2, summary: ' 问题摘要 ' })
    expect(apiRequestMock.mock.calls[0]?.[1]).toBe('/api/v1/staff/knowledge/ticket-drafts')
    expect(apiRequestMock.mock.calls[0]?.[2].body).toEqual({ ticket_id: U1, space_id: U2, summary: '问题摘要' })

    await submitKbRevision(U3, { external: true, humanChecked: true }, 2)
    expect(apiRequestMock.mock.calls[1]?.[1]).toBe(`/api/v1/staff/knowledge/revisions/${U3}/submit`)
    expect(apiRequestMock.mock.calls[1]?.[2]).toMatchObject({ version: 2, body: { external: true, human_checked: true } })

    await publishKbRevision(U3, { targets: [{ site_id: U1 }], startsAt: '2026-12-28T10:00:00Z' }, 3)
    expect(apiRequestMock.mock.calls[2]?.[1]).toBe(`/api/v1/staff/knowledge/revisions/${U3}/publish`)
    expect('revision_id' in (apiRequestMock.mock.calls[2]?.[2].body as Record<string, unknown>)).toBe(false)

    await revokeKbPublication(U1, ' 到期撤回 ', 4)
    expect(apiRequestMock.mock.calls[3]?.[1]).toBe(`/api/v1/staff/knowledge/publications/${U1}/revoke`)
    expect(apiRequestMock.mock.calls[3]?.[2]).toMatchObject({ version: 4, body: { reason: '到期撤回' } })

    await resolveKbFeedback(U2, { reply: ' 已改 ', mode: 'revision', revisionId: U3 }, 5)
    expect(apiRequestMock.mock.calls[4]?.[1]).toBe(`/api/v1/staff/knowledge/feedback/${U2}/resolve`)
    expect(apiRequestMock.mock.calls[4]?.[2]).toMatchObject({ version: 5, body: { reply: '已改', revision_id: U3 } })
  })

  it('018 搜索、019 阅读、020 反馈、072 编辑视图路径与返回', async () => {
    apiRequestMock.mockResolvedValueOnce({ data: { items: [{ revision_id: U1, title: 't', snippet: 's' }] }, page: { has_more: false, next_cursor: null }, requestId: 'sr' })
    const s = await searchStaffKnowledge({ query: '关键词', space_id: U2 } as never)
    expect(apiRequestMock.mock.calls[0]?.[1]).toBe('/api/v1/staff/knowledge/search')
    expect('space_id' in (apiRequestMock.mock.calls[0]?.[2].query as Record<string, unknown>)).toBe(false)
    expect(s.items).toHaveLength(1)
    expect(s.requestId).toBe('sr')

    apiRequestMock.mockResolvedValueOnce({ data: { title: 'T', body: '<p>B</p>', usage_id: U2, attachments: [], entry_id: U1, revision_id: U3 } })
    const r = await readStaffKnowledge(U3)
    expect(apiRequestMock.mock.calls[1]?.[1]).toBe(`/api/v1/staff/knowledge/revisions/${U3}`)
    expect(r.data.usage_id).toBe(U2)
    expect(r.data.entry_id).toBe(U1)

    apiRequestMock.mockResolvedValueOnce({ data: { feedback_id: U1 } })
    await createKbFeedback({ usage_id: U2, helpful: false, detail: '意见' })
    expect(apiRequestMock.mock.calls[2]?.[1]).toBe('/api/v1/staff/knowledge/feedback')
    expect(apiRequestMock.mock.calls[2]?.[2].body).toEqual({ usage_id: U2, helpful: false, detail: '意见' })

    apiRequestMock.mockResolvedValueOnce({ data: { title: 'T', body: 'B', aliases: [], scope: { generic: true }, file_ids: [], attachments: [], row_version: 1 } })
    const ed = await getKbEditorView(U3)
    expect(apiRequestMock.mock.calls[3]?.[1]).toBe(`/api/v1/staff/knowledge/revisions/${U3}/editor`)
    expect(ed.data.row_version).toBe(1)
    expect('body' in ed.data).toBe(true)
  })

  it('069 If-Match 传 entry.row_version；073 只传 cursor/limit 且解析 page.total（http.ts total 兼容 RED）', async () => {
    apiRequestMock.mockResolvedValueOnce({ data: { entry_id: U1, favorite: true } })
    const fav = await setKbFavorite(U1, true, 11)
    expect(apiRequestMock.mock.calls[0]?.[0]).toBe('PUT')
    expect(apiRequestMock.mock.calls[0]?.[1]).toBe(`/api/v1/staff/knowledge/entries/${U1}/favorite`)
    expect(apiRequestMock.mock.calls[0]?.[2]).toMatchObject({ body: { favorite: true }, version: 11 })
    expect(fav.data.favorite).toBe(true)

    apiRequestMock.mockResolvedValueOnce({
      data: { items: [{ entry_id: U1, title: '收藏', revision_id: U2, saved_at: '2026-12-27T00:00:00Z' }] },
      page: { has_more: false, next_cursor: null, total: 5 },
      requestId: 'fav-page',
    })
    const list = await listMyKbFavorites({ limit: 20, cursor: 'abc' })
    expect(apiRequestMock.mock.calls[1]?.[1]).toBe('/api/v1/staff/me/knowledge/favorites')
    expect(apiRequestMock.mock.calls[1]?.[2].query).toEqual({ limit: '20', cursor: 'abc' })
    expect(list.total).toBe(5)
    expect(list.items).toHaveLength(1)

    apiRequestMock.mockResolvedValueOnce({ data: { items: [] }, page: { has_more: false, total: 0 } })
    const p2 = await listMyKbFavorites()
    expect(apiRequestMock.mock.calls[2]?.[2].query).toEqual({ limit: '20' })
    expect(p2.total).toBe(0)
  })

  it('041~054 通用列表/详情与 073 total 经真实 http.ts apiRequest 解析（集成不 mock http 时另验）', async () => {
    apiRequestMock.mockResolvedValueOnce({ data: { items: [{ id: U1 }] }, page: { has_more: true, next_cursor: 'c2' } })
    const list = await listKbRecords('kb-entry', { space_id: U1, title: 'filtered-out' }, { limit: 20 })
    expect(apiRequestMock.mock.calls[0]?.[1]).toBe('/api/v1/staff/records/kb-entry')
    expect(apiRequestMock.mock.calls[0]?.[2].query).toEqual({ space_id: U1, limit: '20' })
    expect(list).toMatchObject({ hasMore: true, nextCursor: 'c2' })

    apiRequestMock.mockResolvedValueOnce({ data: { id: U1, content: null, row_version: 2 }, etagVersion: 2 })
    const d = await getKbRecord('kb-feedback', U1)
    expect(apiRequestMock.mock.calls[1]?.[1]).toBe(`/api/v1/staff/records/kb-feedback/${U1}`)
    expect(d.data).toHaveProperty('content', null)
    expect(d.etagVersion).toBe(2)

    apiRequestMock.mockResolvedValueOnce({ data: [] })
    const arr = await listKbRecords('kb-space', {})
    expect(arr.items).toEqual([])
  })

  it('统一动作 runKbAction 走真实尾码、require reason 与结论，39/071 不存在动作不可调用', async () => {
    apiRequestMock.mockResolvedValue({ data: { id: U1, state: 'approved', row_version: 3 } })
    await runKbAction('revision.approve', U1, { reason: '核准' }, 2)
    expect(apiRequestMock.mock.calls[0]?.[1]).toBe(`/api/v1/staff/actions/kb-revision/${U1}/sm1104-1-a04`)
    expect(apiRequestMock.mock.calls[0]?.[2]).toMatchObject({ version: 2, body: { reason: '核准' } })
    expect(apiRequestMock.mock.calls[0]?.[2].idempotencyScope).toContain(U1)

    await runKbAction('review.pass', U2, { reason: '复核', conclusion: '内容准确' }, 1)
    expect(apiRequestMock.mock.calls[1]?.[1]).toBe(`/api/v1/staff/actions/kb-review/${U2}/sm1109-1-a01`)
    expect(apiRequestMock.mock.calls[1]?.[2].body).toEqual({ reason: '复核', conclusion: '内容准确' })

    await expect(runKbAction('no.such.action' as never, U1, { reason: 'x' }, 1)).rejects.toThrow()
    await expect(runKbAction('review.pass', U1, { reason: 'r' }, 1)).rejects.toThrow('结论')
    expect(Object.values(KB_ACTIONS).every((a) => a.apiNo !== 39 && a.apiNo !== 71)).toBe(true)
    apiRequestMock.mockResolvedValueOnce({ data: null })
    expect((await listKbSpaces({ active: true }, { limit: 5 })).items).toEqual([])
    apiRequestMock.mockResolvedValueOnce({ data: { id: U1, visibility: 'internal' } })
    expect((await getKbSpace(U1)).data.visibility).toBe('internal')
    apiRequestMock.mockResolvedValueOnce({ data: 'raw-array' })
    expect((await listKbRecords('kb-space', {})).items).toEqual([])
  })

  it('http.ts apiRequest 解析带 page.total 的真实 073 响应（不 mock apiRequest，RED 验证 total 保留）', async () => {
    const actualHttp = await vi.importActual<typeof import('../http')>('../http')
    const spy = vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(new Response(JSON.stringify({
      request_id: 'req-073-real',
      code: 'OK',
      status: 'success',
      data: { items: [] },
      page: { has_more: false, next_cursor: null, total: 7 },
    }), { status: 200, headers: { 'Content-Type': 'application/json' } }))
    try {
      // 直接用真实 apiRequest 调用确认 total 透传（http.ts 修改前此处 total 丢失为 RED）
      const res = await actualHttp.apiRequest<{ items: unknown[] }>('GET', '/api/v1/staff/me/knowledge/favorites', { query: { limit: '20' } })
      expect(res.page?.total).toBe(7)
      // 无 total 的普通分页响应不额外产生 total 键（保护 S1 严格相等断言）
      const spy2 = vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(new Response(JSON.stringify({
        request_id: 'req-041', code: 'OK', status: 'success', data: { items: [] }, page: { has_more: false, next_cursor: null },
      }), { status: 200, headers: { 'Content-Type': 'application/json' } }))
      const res2 = await actualHttp.apiRequest('GET', '/api/v1/staff/records/kb-space')
      expect(res2.page).toEqual({ has_more: false, next_cursor: null })
      spy2.mockRestore()
    } finally {
      spy.mockRestore()
    }
  })
})

describe('API-11-055 空间详情 500 Path 参数缺陷的显式降级边界', () => {
  beforeEach(() => {
    apiRequestMock.mockReset()
    idempotencyKeys.reset()
    configureHttpSession({ getCsrfToken: () => 'csrf', onUnauthorized: () => {}, onCsrfFailed: () => {} })
  })

  it('055 正常 200 时不触发降级', async () => {
    apiRequestMock.mockResolvedValueOnce({ data: { id: U1, name: '内部库', visibility: 'internal', review_days: 180, row_version: 2 }, requestId: 'r-055' })
    const res = await getKbSpace(U1)
    expect(apiRequestMock).toHaveBeenCalledTimes(1)
    expect(res.data).toMatchObject({ id: U1, visibility: 'internal', review_days: 180 })
    expect(res.data._detailFallback).toBeUndefined()
  })

  it('仅纯文本框架 500（code=HTTP_ERROR）时按游标翻页回退 041 授权列表对象，且不编造 visibility/review_days', async () => {
    const { ApiClientError: ErrCls } = await import('../http')
    apiRequestMock
      .mockRejectedValueOnce(new ErrCls(500, 'HTTP_ERROR', '请求未成功（HTTP 500）', 'req-055-500'))
      .mockResolvedValueOnce({ data: { items: [{ id: U2, name: '其他空间', row_version: 1 }] }, page: { has_more: true, next_cursor: 'cur-p2' } })
      .mockResolvedValueOnce({ data: { items: [{ id: U1, name: '内部库', active: true, review_template_id: null, row_version: 9 }] }, page: { has_more: false, next_cursor: null } })
    const res = await getKbSpace(U1)
    expect(apiRequestMock).toHaveBeenCalledTimes(3)
    expect(apiRequestMock.mock.calls[0]?.slice(0, 2)).toEqual(['GET', `/api/v1/staff/records/kb-space/${U1}`])
    expect(apiRequestMock.mock.calls[2]?.[2]).toEqual(expect.objectContaining({ query: expect.objectContaining({ limit: '100', cursor: 'cur-p2' }) }))
    expect(res.data).toMatchObject({ id: U1, name: '内部库', row_version: 9, _detailFallback: true, _detailFallbackRequestId: 'req-055-500' })
    expect('visibility' in res.data).toBe(false)
    expect('review_days' in res.data).toBe(false)
  })

  it('055 返回带业务 code 的 500、403、404 时不降级，原样抛出错误且不重发列表', async () => {
    const { ApiClientError: ErrCls } = await import('../http')
    for (const err of [
      new ErrCls(500, 'DB_ERR', '数据库连接失败', 'r-500'),
      new ErrCls(500, 'HTTP_ERROR_OTHER', '请求未成功（HTTP 500）', 'r-500b'),
      new ErrCls(403, 'FORBIDDEN', '无权限', 'r-403'),
      new ErrCls(404, '11_055_HIDDEN', '不可见', 'r-404'),
    ]) {
      apiRequestMock.mockReset()
      apiRequestMock.mockRejectedValueOnce(err)
      await expect(getKbSpace(U1)).rejects.toBe(err)
      expect(apiRequestMock).toHaveBeenCalledTimes(1)
    }
  })

  it('055 命中纯文本 500 签名但 041 分页中也不存在该空间时，原样抛出原 055 错误', async () => {
    const { ApiClientError: ErrCls } = await import('../http')
    const orig = new ErrCls(500, 'HTTP_ERROR', '请求未成功（HTTP 500）', 'r-055')
    apiRequestMock
      .mockRejectedValueOnce(orig)
      .mockResolvedValueOnce({ data: { items: [] }, page: { has_more: true, next_cursor: null } })
    await expect(getKbSpace(U1)).rejects.toBe(orig)
    expect(apiRequestMock).toHaveBeenCalledTimes(2)
  })
})

describe('listKbDictionary 白名单与查询参数', () => {
  it('ticket_closed 带 status=closed，未知类型本地拦截不发请求', async () => {
    apiRequestMock.mockResolvedValueOnce({ data: { items: [{ id: U1 }] } })
    const items = await listKbDictionary('ticket_closed')
    expect(apiRequestMock.mock.calls[0]?.[1]).toBe('/api/v1/staff/records/svc-ticket')
    expect(apiRequestMock.mock.calls[0]?.[2].query).toEqual({ limit: '50', status: 'closed' })
    expect(items).toHaveLength(1)

    apiRequestMock.mockResolvedValueOnce({ data: [{ id: U2 }] })
    expect(await listKbDictionary('account')).toHaveLength(1)
    apiRequestMock.mockResolvedValueOnce({ data: null })
    expect(await listKbDictionary('site')).toEqual([])
    await expect(listKbDictionary('unknown')).rejects.toThrow('未登记的字典类型')
  })
})
