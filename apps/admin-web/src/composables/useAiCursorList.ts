import { computed, ref } from 'vue'
import type { AiListResult, AiRow } from '@/lib/apiAi'

export function useAiCursorList(fetcher: (query: Record<string, unknown>) => Promise<AiListResult<AiRow>>) {
  const items = ref<AiRow[]>([])
  const loading = ref(false)
  const error = ref<unknown | null>(null)
  const hasMore = ref(false)
  const nextCursor = ref<string | null>(null)
  const currentCursor = ref<string | null>(null)
  const cursorStack = ref<Array<string | null>>([])
  const extraQuery = ref<Record<string, unknown>>({})
  let runSeq = 0

  const canPrev = computed(() => cursorStack.value.length > 0)

  async function run(query: Record<string, unknown>, pushHistory: boolean) {
    const seq = ++runSeq
    loading.value = true
    error.value = null
    try {
      const res = await fetcher(query)
      if (seq !== runSeq) return
      items.value = res.items
      hasMore.value = res.hasMore
      nextCursor.value = res.nextCursor
      currentCursor.value = (query.cursor as string | undefined) ?? null
      if (pushHistory) cursorStack.value.push(currentCursor.value)
    } catch (e) {
      if (seq !== runSeq) return
      error.value = e
    } finally {
      if (seq === runSeq) loading.value = false
    }
  }

  async function loadFirst(extra: Record<string, unknown> = {}) {
    extraQuery.value = { ...extra }
    cursorStack.value = []
    currentCursor.value = null
    await run({ ...extraQuery.value }, false)
  }

  async function loadNext() {
    if (!hasMore.value || !nextCursor.value) return
    await run({ ...extraQuery.value, cursor: nextCursor.value }, true)
  }

  async function loadPrev() {
    if (!cursorStack.value.length) return
    const prev = cursorStack.value.pop() ?? null
    await run({ ...extraQuery.value, ...(prev ? { cursor: prev } : {}) }, false)
  }

  async function refreshCurrent() {
    await run({ ...extraQuery.value, ...(currentCursor.value ? { cursor: currentCursor.value } : {}) }, false)
  }

  return {
    items, loading, error, hasMore, nextCursor, currentCursor, canPrev,
    loadFirst, loadNext, loadPrev, refreshCurrent,
  }
}
