import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ElMessage } from 'element-plus'
import { ApiClientError } from '@/lib/http'
import { useCursorList } from '../useCursorList'
import { listFinPage } from '@/lib/apiFinance'

vi.mock('@/lib/apiFinance', () => ({
  listFinPage: vi.fn(),
  fetchLookup: vi.fn(async () => ({ items: [], error: null, forbidden: false })),
}))

describe('UI-06 游标分页 Hook useCursorList（PRODUCT §11.2.3.4 / §11.2.5）', () => {
  beforeEach(() => {
    vi.mocked(listFinPage).mockReset()
  })

  it('cursor/has_more 翻页栈维护、上一页回退且不伪造 total', async () => {
    vi.mocked(listFinPage)
      .mockResolvedValueOnce({ items: [{ id: '1' }], page: { has_more: true, next_cursor: 'cur-2', limit: 20 }, detailErrors: {} })
      .mockResolvedValueOnce({ items: [{ id: '2' }], page: { has_more: false, next_cursor: null, limit: 20 }, detailErrors: {} })
      .mockResolvedValueOnce({ items: [{ id: '1' }], page: { has_more: true, next_cursor: 'cur-2', limit: 20 }, detailErrors: {} })

    const l = useCursorList('fin_claim', 20, true)
    await l.reload({ status: 'pending' }, true)
    expect(l.rows.value).toEqual([{ id: '1' }])
    expect(l.pageIndex.value).toBe(1)
    expect(l.cursorStack.value).toEqual([])
    expect(l.hasMore.value).toBe(true)

    await l.next({ status: 'pending' })
    expect(l.pageIndex.value).toBe(2)
    expect(l.rows.value).toEqual([{ id: '2' }])
    expect(l.hasMore.value).toBe(false)
    expect(l.cursorStack.value).toEqual([null])

    await l.prev({ status: 'pending' })
    expect(l.pageIndex.value).toBe(1)
    expect(l.cursorStack.value).toEqual([])
    expect(l.rows.value).toEqual([{ id: '1' }])
  })

  it('400 *_CURSOR 游标过期自动回到首屏并给出提示；422 *_FILTER 保留筛选错误不重置游标', async () => {
    const warnSpy = vi.spyOn(ElMessage, 'warning').mockImplementation(() => ({ close: () => {} }) as never)
    vi.mocked(listFinPage)
      .mockResolvedValueOnce({ items: [{ id: '1' }], page: { has_more: true, next_cursor: 'cur-2', limit: 20 }, detailErrors: {} })
      .mockRejectedValueOnce(new ApiClientError(400, '06_051_CURSOR', '游标已过期'))
      .mockResolvedValueOnce({ items: [{ id: 'fresh' }], page: { has_more: false, next_cursor: null, limit: 20 }, detailErrors: {} })

    const l = useCursorList('fin_claim', 20, true)
    await l.reload({ status: 'pending' }, true)
    await l.next({ status: 'pending' })
    expect(l.pageIndex.value).toBe(1)
    expect(l.cursorStack.value).toEqual([])
    expect(l.rows.value).toEqual([{ id: 'fresh' }])
    expect(warnSpy).toHaveBeenCalledWith('分页已过期，已为你回到第一页')
    warnSpy.mockRestore()

    // 422 筛选白名单拒绝：保留错误供页面高亮
    vi.mocked(listFinPage).mockRejectedValueOnce(new ApiClientError(422, '06_051_FILTER', 'filter not allowed'))
    const ok = await l.reload({ bad: 'x' }, true)
    expect(ok).toBe(false)
    expect(l.error.value).toBeInstanceOf(ApiClientError)
    expect(l.rows.value).toEqual([{ id: 'fresh' }]) // 不清空原有已加载列表

    l.clear()
    expect(l.rows.value).toEqual([])
    expect(l.error.value).toBeNull()
    expect(l.pageIndex.value).toBe(1)
  })
})
