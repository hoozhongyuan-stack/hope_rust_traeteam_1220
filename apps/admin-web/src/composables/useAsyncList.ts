import { computed, ref, type Ref } from 'vue'
import { ApiClientError, describeApiError } from '@/lib/http'

export function useAsyncData<T>(fetcher: () => Promise<T>, initial: T) {
  const data = ref(initial) as Ref<T>
  const loading = ref(false)
  const loadedOnce = ref(false)
  const error = ref<unknown>(null)

  const forbidden = computed(
    () => error.value instanceof ApiClientError && (error.value.status === 403 || error.value.status === 404),
  )
  const errorMessage = computed(() => (error.value ? describeApiError(error.value) : ''))
  const errorCode = computed(() => (error.value instanceof ApiClientError ? error.value.code : ''))

  async function load(): Promise<void> {
    loading.value = true
    error.value = null
    try {
      data.value = await fetcher()
      loadedOnce.value = true
    } catch (err) {
      error.value = err
    } finally {
      loading.value = false
    }
  }

  return { data, loading, loadedOnce, error, forbidden, errorMessage, errorCode, load }
}
