import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { ApiClientError } from '@/lib/http'
import { useKnowledgeStore } from '../knowledge'
import * as apiKnowledge from '@/lib/apiKnowledge'

vi.mock('@/lib/apiKnowledge', async (importOriginal) => {
  const orig = await importOriginal<typeof import('@/lib/apiKnowledge')>()
  return { ...orig, readStaffKnowledge: vi.fn() }
})

const U1 = 'aaaaaaaa-0000-4000-8000-000000000001'
const U2 = 'bbbbbbbb-0000-4000-8000-000000000002'

function deferred<T>() {
  let resolve!: (v: T) => void
  let reject!: (e: unknown) => void
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej })
  return { promise, resolve, reject }
}

describe('REQ-11 撤权与撤下即时清空 store：跨页 cacheEpoch、慢响应防串稿、019 失败零残留', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    vi.mocked(apiKnowledge.readStaffKnowledge).mockReset()
  })

  it('invalidateAll 递增 cacheEpoch、清空正文/附件/usage 并记录原因', () => {
    const s = useKnowledgeStore()
    s.readerView = {
      revisionId: U1, entryId: U2, title: '旧标题', body: '<p>旧正文</p>', safeBody: '<p>旧正文</p>',
      attachments: [{ attachment_id: 'a', file_id: 'f', title: '附件', binding_id: null, downloadable: true }],
      usageId: 'usage-1',
    }
    const before = s.cacheEpoch
    s.invalidateAll('空间已停用（022）')
    expect(s.cacheEpoch).toBe(before + 1)
    expect(s.lastInvalidationReason).toBe('空间已停用（022）')
    expect(s.readerView).toBeNull()
    expect(s.readerLoading).toBe(false)
    expect(s.readerError).toBeNull()
    expect(JSON.stringify(s.$state)).not.toContain('旧正文')
    expect(JSON.stringify(s.$state)).not.toContain('usage-1')
  })

  it('切换文章立即清空旧正文与旧 usage_id 再请求；后发的旧慢响应被 epoch 丢弃不覆盖新文', async () => {
    const s = useKnowledgeStore()
    const slow = deferred<Awaited<ReturnType<typeof apiKnowledge.readStaffKnowledge>>>()
    vi.mocked(apiKnowledge.readStaffKnowledge).mockImplementationOnce(() => slow.promise)

    const p1 = s.loadStaffReader(U1)
    expect(s.readerLoading).toBe(true)
    expect(s.readerView).toBeNull()

    vi.mocked(apiKnowledge.readStaffKnowledge).mockResolvedValueOnce({
      data: { title: '新文章', body: '<p>新正文</p>', attachments: [], usage_id: 'u-new', entry_id: U2, revision_id: U2 },
      requestId: 'r-new',
    })
    const p2 = s.loadStaffReader(U2)
    expect(await p2).toBe(true)
    expect(s.readerView?.title).toBe('新文章')
    expect(s.readerView?.usageId).toBe('u-new')

    slow.resolve({
      data: { title: '旧慢文章', body: '<p>旧慢正文</p>', attachments: [], usage_id: 'u-old' },
      requestId: 'r-old',
    })
    expect(await p1).toBe(false)
    expect(s.readerView?.title).toBe('新文章')
    expect(s.readerView?.usageId).toBe('u-new')
  })

  it('请求期间调用 invalidateAll（撤权）后，在途响应返回也不回填旧正文', async () => {
    const s = useKnowledgeStore()
    const inflight = deferred<Awaited<ReturnType<typeof apiKnowledge.readStaffKnowledge>>>()
    vi.mocked(apiKnowledge.readStaffKnowledge).mockImplementationOnce(() => inflight.promise)
    const p = s.loadStaffReader(U1)
    s.invalidateAll('条目归档（025）')
    inflight.resolve({ data: { title: '已归档', body: '秘密正文', attachments: [], usage_id: 'u-x' }, requestId: 'r' })
    expect(await p).toBe(false)
    expect(s.readerView).toBeNull()
  })

  it('019 返回 422 11_019_KB_UNAVAILABLE 立即清空视图并广播失效；其他错误也零正文残留', async () => {
    const s = useKnowledgeStore()
    s.readerView = { revisionId: U1, entryId: null, title: '旧', body: '旧正文', safeBody: '旧正文', attachments: [], usageId: 'old-u' }
    const epochBefore = s.cacheEpoch
    vi.mocked(apiKnowledge.readStaffKnowledge).mockRejectedValueOnce(new ApiClientError(422, '11_019_KB_UNAVAILABLE', '资料不可访问'))
    const ok = await s.loadStaffReader(U1)
    expect(ok).toBe(false)
    expect(s.readerView).toBeNull()
    expect(s.readerError).toBeInstanceOf(ApiClientError)
    expect(s.cacheEpoch).toBeGreaterThan(epochBefore)

    vi.mocked(apiKnowledge.readStaffKnowledge).mockRejectedValueOnce(new ApiClientError(403, 'FORBIDDEN', '无权限'))
    const ok2 = await s.loadStaffReader(U1)
    expect(ok2).toBe(false)
    expect(s.readerView).toBeNull()
    expect(s.readerError).not.toBeNull()
  })

  it('clearReaderView 清空选中态与错误且使在途失效', () => {
    const s = useKnowledgeStore()
    s.readerError = new Error('x') as never
    s.clearReaderView()
    expect(s.readerView).toBeNull()
    expect(s.readerError).toBeNull()
    expect(s.readerLoading).toBe(false)
  })
})


describe('REQ-11 store 分支补充：缺省字段降级、慢失败不覆盖新请求', () => {
  it('阅读返回缺省 entry_id/revision_id/code/revision/usage_id 时字段降级为 null/undefined', async () => {
    setActivePinia(createPinia())
    const s = useKnowledgeStore()
    vi.mocked(apiKnowledge.readStaffKnowledge).mockResolvedValueOnce({
      data: { title: '仅标题', body: '正文', attachments: null as never, usage_id: undefined as never, entry_id: undefined, revision_id: undefined } as never,
      requestId: 'r-min',
    })
    expect(await s.loadStaffReader(U1)).toBe(true)
    expect(s.readerView).toMatchObject({ revisionId: U1, entryId: null, usageId: null, code: undefined, revision: undefined, attachments: [] })
  })

  it('旧慢请求失败 reject 时若已被新请求取代则忽略，不清除新正文；撤权错误字符串/对象分支兼容', async () => {
    setActivePinia(createPinia())
    const s = useKnowledgeStore()
    const slowFail = deferred<Awaited<ReturnType<typeof apiKnowledge.readStaffKnowledge>>>()
    vi.mocked(apiKnowledge.readStaffKnowledge).mockImplementationOnce(() => slowFail.promise)
    const p1 = s.loadStaffReader(U1)
    vi.mocked(apiKnowledge.readStaffKnowledge).mockResolvedValueOnce({
      data: { title: '好文', body: 'B', attachments: [], usage_id: 'u-good' },
      requestId: 'r-good',
    })
    await s.loadStaffReader(U2)
    slowFail.reject(new ApiClientError(422, '11_019_KB_UNAVAILABLE', 'gone'))
    expect(await p1).toBe(false)
    expect(s.readerView?.title).toBe('好文')

    vi.mocked(apiKnowledge.readStaffKnowledge).mockRejectedValueOnce('plain-error')
    expect(await s.loadStaffReader(U1)).toBe(false)
    expect(s.readerError).toBe('plain-error')
    expect(s.readerView).toBeNull()
  })
})
