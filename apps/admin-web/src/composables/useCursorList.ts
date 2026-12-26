import { ref } from 'vue'
import { ElMessage } from 'element-plus'
import { listFinPage, type FinFilterInput, type FinRow } from '@/lib/apiFinance'
import { ApiClientError } from '@/lib/http'
import type { FinResourceKey } from '@/lib/financeRules'

/** 游标分页通用状态（只含 cursor / has_more / next_cursor，不伪造 total）。 */
export function useCursorList(resource: FinResourceKey, defaultLimit = 20, hydrateDetails = true) {
  const rows = ref<FinRow[]>([])
  const loading = ref(false)
  const error = ref<unknown | null>(null)
  const detailErrors = ref<Record<string, string>>({})
  const limit = ref(defaultLimit)
  const hasMore = ref(false)
  const nextCursor = ref<string | null>(null)
  const currentCursor = ref<string | null>(null)
  const cursorStack = ref<Array<string | null>>([])
  const pageIndex = ref(1)

  let seq = 0

  function filters() {
    return {}
  }

  type PageOutcome = 'loaded' | 'reset' | 'failed'

  async function loadPageOutcome(cursor: string | null, customFilters?: FinFilterInput): Promise<PageOutcome> {
    const mySeq = ++seq
    loading.value = true
    error.value = null
    try {
      const res = await listFinPage(resource, {
        filters: customFilters || filters(),
        limit: limit.value,
        cursor,
        hydrateDetails,
      })
      if (mySeq !== seq) return 'failed'
      rows.value = res.items
      detailErrors.value = res.detailErrors
      hasMore.value = res.page.has_more
      nextCursor.value = res.page.next_cursor
      currentCursor.value = cursor
      return 'loaded'
    } catch (err) {
      // PRODUCT §11.3 通用约束：游标失效 400 06_0xx_CURSOR 自动重置到首屏并提示
      if (
        cursor &&
        err instanceof ApiClientError &&
        err.status === 400 &&
        (err.code.endsWith('_CURSOR') || err.code === 'INVALID_CURSOR')
      ) {
        ElMessage.warning('分页已过期，已为你回到第一页')
        cursorStack.value = []
        pageIndex.value = 1
        const retryOutcome = await loadPageOutcome(null, customFilters)
        return retryOutcome === 'loaded' ? 'reset' : 'failed'
      }
      // 筛选超范围 422 06_0xx_FILTER 保留已选值与非法筛选状态，交由页面高亮控件并展示错误
      if (mySeq === seq) error.value = err
      return 'failed'
    } finally {
      if (mySeq === seq || cursor === null) loading.value = false
    }
  }

  async function loadPage(cursor: string | null, customFilters?: FinFilterInput): Promise<boolean> {
    return (await loadPageOutcome(cursor, customFilters)) !== 'failed'
  }

  async function reload(customFilters?: FinFilterInput, resetStack = false) {
    if (resetStack) {
      cursorStack.value = []
      pageIndex.value = 1
      return loadPage(null, customFilters)
    }
    return loadPage(currentCursor.value, customFilters)
  }

  async function next(customFilters?: FinFilterInput) {
    if (!hasMore.value || !nextCursor.value) return
    const pushed = currentCursor.value
    cursorStack.value.push(pushed)
    const outcome = await loadPageOutcome(nextCursor.value, customFilters)
    if (outcome === 'loaded') pageIndex.value += 1
    else if (outcome === 'failed') cursorStack.value.pop()
  }

  async function prev(customFilters?: FinFilterInput) {
    if (cursorStack.value.length === 0) return
    const prevCursor = cursorStack.value.pop() ?? null
    const outcome = await loadPageOutcome(prevCursor, customFilters)
    if (outcome === 'loaded') pageIndex.value = Math.max(1, pageIndex.value - 1)
    else if (outcome === 'failed') cursorStack.value.push(prevCursor)
  }

  function clear() {
    seq += 1
    rows.value = []
    detailErrors.value = {}
    hasMore.value = false
    nextCursor.value = null
    currentCursor.value = null
    cursorStack.value = []
    pageIndex.value = 1
    error.value = null
  }

  return {
    rows,
    loading,
    error,
    detailErrors,
    limit,
    hasMore,
    nextCursor,
    currentCursor,
    cursorStack,
    pageIndex,
    loadPage,
    reload,
    next,
    prev,
    clear,
  }
}
