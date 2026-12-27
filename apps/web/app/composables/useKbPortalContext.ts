// UI-11-07 客户帮助中心共享上下文与切企业控制（CT-14、B5M11-20~22、B5-GATE-08）
// - CSRF 仅存内存；每次写前经 /api/kb/portal/csrf 实时确认，不落 localStorage；
// - 切企业：自增 contextEpoch + AbortController.abort() + 立即清空私有视图（页面 watch contextEpoch flush:'sync'）；
// - 切换后更新服务端确认的新 customer_id/member_id/site_id 与 new CSRF（BFF 已轮换 hope_session Cookie）；
// - pageshow persisted / 窗口 focus 时复核会话上下文，若 customer/member/site 变化立即清空并 bump epoch。
import { onBeforeUnmount, ref } from 'vue'
import {
  isKbResponseCurrent,
  kbContextKey,
  nextKbEpoch,
  shouldResetKbForContext,
} from '#shared/utils/knowledge'
import type { KbContextOption } from '#shared/utils/knowledge'

export interface PortalHttpResult {
  status: number
  body: Record<string, unknown> | null
}

export type SwitchEnterpriseResult = { ok: true; company: string } | { ok: false; message: string; status: number }

async function fetchJson(url: string, init?: RequestInit, signal?: AbortSignal): Promise<PortalHttpResult> {
  const res = await fetch(url, {
    ...init,
    credentials: 'include',
    cache: 'no-store',
    signal,
    headers: {
      Accept: 'application/json',
      ...(init?.body ? { 'Content-Type': 'application/json' } : {}),
      ...((init?.headers as Record<string, string>) || {}),
    },
  })
  let body: Record<string, unknown> | null = null
  try {
    const parsed = await res.json()
    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) body = parsed as Record<string, unknown>
  } catch {
    body = null
  }
  return { status: res.status, body }
}

export function useKbPortalContext() {
  const ready = ref(false)
  const csrfToken = ref('')
  const contexts = ref<KbContextOption[]>([])
  const contextsError = ref<string | null>(null)
  const company = ref<string | null>(null)
  const siteLabel = ref<string | null>(null)
  const customerId = ref<string | null>(null)
  const memberId = ref<string | null>(null)
  const siteId = ref<string | null>(null)
  const contextEpoch = ref(0)
  const switching = ref(false)
  const switcherOpen = ref(false)
  const contextError = ref<string | null>(null)

  let controller: AbortController | null = null

  function getSignal(): AbortSignal {
    if (!controller || controller.signal.aborted) controller = new AbortController()
    return controller.signal
  }

  function abortInflight() {
    if (controller) controller.abort()
    controller = new AbortController()
  }

  function applyContextPayload(data: Record<string, unknown>) {
    const itemsRaw = Array.isArray(data.items) ? data.items : []
    contexts.value = itemsRaw as KbContextOption[]
    const cur = (data.current || {}) as Record<string, unknown>
    customerId.value = typeof cur.customer_id === 'string' ? cur.customer_id : null
    memberId.value = typeof cur.member_id === 'string' ? cur.member_id : null
    siteId.value = typeof cur.site_id === 'string' ? cur.site_id : null
    const active = contexts.value.find((c) => c.member_id === memberId.value) || contexts.value.find((c) => c.current)
    // active.company 为 cms_site.company（站点所属公司），仅作站点附属信息保留，不作为客户企业名展示
    company.value = active?.company || null
    siteLabel.value = active?.host ? `代码 ${active.host}` : siteId.value || null
  }

  async function refreshContextsAndCsrf(): Promise<boolean> {
    try {
      const [ctxRes, csrfRes] = await Promise.all([
        fetchJson('/api/kb/portal/contexts'),
        fetchJson('/api/kb/portal/csrf'),
      ])
      if (ctxRes.status === 401 || csrfRes.status === 401) {
        const full = typeof window !== 'undefined' ? window.location.pathname + window.location.search : '/portal/help'
        await navigateTo({ path: '/portal/login', query: { return_path: full } })
        return false
      }
      if (ctxRes.status !== 200 || !ctxRes.body?.data || csrfRes.status !== 200 || !csrfRes.body?.data) {
        const msg = (ctxRes.body?.message || csrfRes.body?.message || '企业上下文加载失败，请稍后重试') as string
        contextsError.value = msg
        ready.value = true
        return false
      }
      applyContextPayload(ctxRes.body.data as Record<string, unknown>)
      const cd = csrfRes.body.data as Record<string, unknown>
      csrfToken.value = typeof cd.csrf === 'string' ? cd.csrf : ''
      contextsError.value = null
      ready.value = true
      return true
    } catch {
      contextsError.value = '网络异常，未能确认企业上下文，请重试'
      ready.value = true
      return false
    }
  }

  async function ensureCsrf(): Promise<string> {
    try {
      const r = await fetchJson('/api/kb/portal/csrf')
      if (r.status === 401) {
        csrfToken.value = ''
        return ''
      }
      if (r.status === 200 && r.body?.data) {
        const c = (r.body.data as Record<string, unknown>).csrf
        if (typeof c === 'string' && c) {
          csrfToken.value = c
          return c
        }
      }
    } catch {
      // 下方回退内存值
    }
    return csrfToken.value
  }

  async function switchEnterprise(targetMemberId: string): Promise<SwitchEnterpriseResult> {
    if (switching.value || !targetMemberId) return { ok: false, message: '当前正在切换或目标企业无效', status: 409 }
    if (targetMemberId === memberId.value) {
      switcherOpen.value = false
      return { ok: true, company: company.value || '' }
    }
    switching.value = true
    switcherOpen.value = false
    contextError.value = null
    contextEpoch.value = nextKbEpoch(contextEpoch.value)
    abortInflight()

    try {
      const csrf = await ensureCsrf()
      if (!csrf) {
        await refreshContextsAndCsrf()
        return { ok: false, message: '安全校验令牌获取失败，未能切换企业', status: 403 }
      }
      const res = await fetchJson('/api/kb/portal/context', {
        method: 'POST',
        headers: {
          'X-CSRF-Token': csrf,
          'Idempotency-Key': `kbsw-${globalThis.crypto.randomUUID()}`,
          'X-Request-ID': globalThis.crypto.randomUUID(),
        },
        body: JSON.stringify({ member_id: targetMemberId }),
      })
      if (res.status === 200 && res.body?.data && typeof (res.body.data as Record<string, unknown>).csrf === 'string') {
        csrfToken.value = String((res.body.data as Record<string, unknown>).csrf)
        const refreshed = await refreshContextsAndCsrf()
        if (!refreshed) {
          return { ok: false, message: '企业会话已切换，但上下文信息刷新未完成，请重新加载页面', status: 503 }
        }
        const cid = customerId.value || ''
        return { ok: true, company: cid ? `客户标识 ${cid}` : '目标企业上下文' }
      }

      const message = typeof res.body?.message === 'string' && res.body.message ? res.body.message : '切换企业未成功，当前仍保持原企业上下文'
      await refreshContextsAndCsrf()
      contextError.value = message
      contextEpoch.value = nextKbEpoch(contextEpoch.value)
      abortInflight()
      return { ok: false, message, status: res.status }
    } catch {
      await refreshContextsAndCsrf()
      const message = '网络异常，已重新确认当前企业上下文，请在确认企业名称后继续操作'
      contextError.value = message
      contextEpoch.value = nextKbEpoch(contextEpoch.value)
      abortInflight()
      return { ok: false, message, status: 503 }
    } finally {
      switching.value = false
    }
  }

  async function verifyIdentityOnResume(): Promise<boolean> {
    if (switching.value) return true
    const prevKey = kbContextKey({ customer_id: customerId.value, member_id: memberId.value, site_id: siteId.value })
    const ok = await refreshContextsAndCsrf()
    if (!ok) return false
    const nextKey = kbContextKey({ customer_id: customerId.value, member_id: memberId.value, site_id: siteId.value })
    if (shouldResetKbForContext(prevKey, nextKey)) {
      contextEpoch.value = nextKbEpoch(contextEpoch.value)
      abortInflight()
      return true
    }
    return false
  }

  function isCurrent(reqEpoch: number, reqCustomerId: string | null, signal?: AbortSignal): boolean {
    return isKbResponseCurrent({
      reqEpoch,
      curEpoch: contextEpoch.value,
      reqCustomerId,
      curCustomerId: customerId.value,
      aborted: Boolean(signal?.aborted),
    })
  }

  onBeforeUnmount(() => {
    if (controller) controller.abort()
  })

  return {
    ready,
    csrfToken,
    contexts,
    contextsError,
    company,
    siteLabel,
    customerId,
    memberId,
    siteId,
    contextEpoch,
    switching,
    switcherOpen,
    contextError,
    refreshContextsAndCsrf,
    ensureCsrf,
    switchEnterprise,
    verifyIdentityOnResume,
    isCurrent,
    getSignal,
    abortInflight,
  }
}
