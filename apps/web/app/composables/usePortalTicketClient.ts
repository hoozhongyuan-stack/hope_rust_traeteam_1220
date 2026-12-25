import { onBeforeUnmount, onMounted, ref, type Ref } from 'vue'
import {
  createPortalTicketTransport,
  shouldClearPortalTicketState,
  type PortalRequestAdapter,
} from '#shared/utils/ticket-portal'

export interface PortalIdentityContext {
  customerId: string | null
  siteId: string | null
  authenticated: boolean
}

/**
 * 门户工单页面公共客户端上下文：
 * - $fetch.raw + ignoreResponseError（HTTP 错误状态原样交纯函数处理，网络异常单独返回 503 NETWORK_ERROR）；
 * - SSR 透传浏览器 hope_session Cookie，浏览器端同源自动携带 Cookie；
 * - CSRF 仅存于内存 transport；监听焦点/可见性检测 customer_id / site_id 切换并触发本地状态清空。
 */
export function usePortalTicketClient(onContextReset: () => void | Promise<void>) {
  const ssrHeaders = import.meta.server ? useRequestHeaders(['cookie']) : undefined

  const adapter: PortalRequestAdapter = async (url, init) => {
    try {
      const headers: Record<string, string> = { ...init.headers }
      if (ssrHeaders?.cookie) headers.cookie = ssrHeaders.cookie
      const res = await $fetch.raw(url, {
        method: init.method,
        headers,
        body: init.body as Record<string, unknown> | undefined,
        ignoreResponseError: true,
        cache: 'no-store',
      })
      const data = res._data && typeof res._data === 'object' && !Array.isArray(res._data)
        ? (res._data as Record<string, unknown>)
        : {}
      return { status: res.status, body: data }
    } catch (err: unknown) {
      return {
        status: 503,
        body: { code: 'NETWORK_ERROR', message: err instanceof Error ? err.message : '网络连接异常，未确认请求结果' },
      }
    }
  }

  const transport = createPortalTicketTransport(adapter)
  const contextKey: Ref<string | null> = ref(null)
  const resetCount = ref(0)

  async function readIdentity(): Promise<PortalIdentityContext> {
    try {
      const res = await $fetch.raw('/api/portal/session', {
        headers: ssrHeaders?.cookie ? { cookie: ssrHeaders.cookie } : {},
        ignoreResponseError: true,
        cache: 'no-store',
      })
      const raw = res._data && typeof res._data === 'object' ? (res._data as Record<string, unknown>) : {}
      const d = (raw.data || {}) as Record<string, unknown>
      return {
        customerId: typeof d.customer_id === 'string' ? d.customer_id : null,
        siteId: typeof d.site_id === 'string' ? d.site_id : null,
        authenticated: d.authenticated === true,
      }
    } catch {
      return { customerId: null, siteId: null, authenticated: false }
    }
  }

  function keyOf(id: PortalIdentityContext): string | null {
    if (!id.authenticated) return null
    return `${id.customerId || 'unknown-customer'}|${id.siteId || 'unknown-site'}`
  }

  async function checkIdentitySwitch(): Promise<boolean> {
    const id = await readIdentity()
    const nextKey = keyOf(id)
    const changed = shouldClearPortalTicketState(contextKey.value, nextKey)
    if (changed) {
      transport.clearCsrf()
      contextKey.value = nextKey
      resetCount.value += 1
      await onContextReset()
    } else if (contextKey.value === null && nextKey !== null) {
      contextKey.value = nextKey
    }
    return changed
  }

  async function initIdentityKey(): Promise<void> {
    const id = await readIdentity()
    contextKey.value = keyOf(id)
  }

  let lastCheck = 0
  const onVisibility = (): void => {
    const now = Date.now()
    if (typeof document !== 'undefined' && document.visibilityState === 'hidden') return
    if (now - lastCheck < 1500) return
    lastCheck = now
    void checkIdentitySwitch()
  }

  onMounted(() => {
    window.addEventListener('focus', onVisibility)
    document.addEventListener('visibilitychange', onVisibility)
  })

  onBeforeUnmount(() => {
    window.removeEventListener('focus', onVisibility)
    document.removeEventListener('visibilitychange', onVisibility)
  })

  return {
    transport,
    contextKey,
    resetCount,
    readIdentity,
    initIdentityKey,
    checkIdentitySwitch,
  }
}
