import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import type { LoginResult, MeInfo } from '@/types/api'
import { useSessionStore } from '../session'
import { ApiClientError, configureHttpSession } from '@/lib/http'
import { authApi, portalApi } from '@/lib/api'

vi.mock('@/lib/api', () => ({
  authApi: {
    login: vi.fn(),
    verifyMfa: vi.fn(),
    logout: vi.fn(),
    me: vi.fn(),
    csrf: vi.fn(),
    completePassword: vi.fn(),
  },
  portalApi: {
    contexts: vi.fn(),
    switchContext: vi.fn(),
  },
}))

const meInfo: MeInfo = {
  account_id: '01900000-0000-7000-8000-0000000000a1',
  realm: 'staff',
  display_name: '系统管理员',
  employee_id: '01900000-0000-7000-8000-0000000000e1',
  customer_id: null,
  member_id: null,
  session_id: '01900000-0000-7000-8000-0000000000s1',
  site_id: '01900000-0000-7000-8000-0000000000f1',
  primary_dept_id: null,
  permissions: [{ api_id: 'API-09-055', code: 'api.09.055', resource: 'org_dept', action: 'list' }],
}

function loginOk(csrf = 'csrf-1'): LoginResult {
  return {
    account_id: meInfo.account_id,
    session_id: meInfo.session_id,
    realm: 'staff',
    site_id: meInfo.site_id,
    expires_at: '2026-12-24T23:59:59+08:00',
    authenticated: true,
    csrf_token: csrf,
  }
}

describe('会话与 CSRF 存储约束（令牌只走 Cookie，不落地 localStorage）', () => {
  beforeEach(() => {
    localStorage.clear()
    sessionStorage.clear()
    vi.clearAllMocks()
    setActivePinia(createPinia())
    configureHttpSession({
      getCsrfToken: () => null,
      onUnauthorized: () => {},
      onCsrfFailed: () => {},
    })
  })

  it('REQ-09 API-09-008: 口令登录成功后 CSRF 只驻内存，localStorage/sessionStorage 零写入', async () => {
    vi.mocked(authApi.login).mockResolvedValueOnce(loginOk('csrf-mem'))
    vi.mocked(authApi.me).mockResolvedValueOnce(meInfo)
    const store = useSessionStore()
    const res = await store.login('staff', 'admin', 'password')
    expect(res.authenticated).toBe(true)
    expect(store.csrfToken).toBe('csrf-mem')
    expect(store.csrfReady).toBe(true)
    expect(store.me?.display_name).toBe('系统管理员')
    expect(localStorage.length).toBe(0)
    expect(sessionStorage.length).toBe(0)
    expect(document.cookie).not.toContain('csrf-mem')
  })

  it('MFA 挑战: authenticated=false 不设置 CSRF 也不建立已登录态；verify 后建立会话', async () => {
    vi.mocked(authApi.login).mockResolvedValueOnce({
      account_id: meInfo.account_id,
      realm: 'staff',
      site_id: null,
      challenge_id: '01900000-0000-7000-8000-0000000000c1',
      expires_at: '2026-12-24T23:59:59+08:00',
      authenticated: false,
    })
    const store = useSessionStore()
    const r = await store.login('staff', 'admin', 'password')
    expect(r.authenticated).toBe(false)
    expect(r.challenge_id).toBeTruthy()
    expect(store.csrfToken).toBeNull()
    expect(store.me).toBeNull()

    vi.mocked(authApi.verifyMfa).mockResolvedValueOnce(loginOk('csrf-after-mfa'))
    vi.mocked(authApi.me).mockResolvedValueOnce(meInfo)
    await store.verifyMfa(r.challenge_id!, 'proof-code')
    expect(store.csrfToken).toBe('csrf-after-mfa')
    expect(store.isAuthenticated).toBe(true)
  })

  it('API-09-010 退出: 服务端注销成功或 401 视为已失效；CSRF 失败也清理内存并返回未确认警告', async () => {
    const store = useSessionStore()
    store.me = meInfo
    store.csrfToken = 'c'
    vi.mocked(authApi.logout).mockResolvedValueOnce({ revoked: true })
    const ok = await store.logout()
    expect(ok.serverRevoked).toBe(true)
    expect(store.me).toBeNull()
    expect(store.csrfToken).toBeNull()

    store.me = meInfo
    store.csrfToken = null
    vi.mocked(authApi.logout).mockRejectedValueOnce(new ApiClientError(403, 'CSRF_FAILED', '缺少 CSRF'))
    const csrfFail = await store.logout()
    expect(csrfFail.serverRevoked).toBe(false)
    expect(csrfFail.warning).toContain('CSRF')
    expect(store.me).toBeNull()

    store.me = meInfo
    vi.mocked(authApi.logout).mockRejectedValueOnce(new ApiClientError(401, 'UNAUTHENTICATED', '已失效'))
    expect((await store.logout()).serverRevoked).toBe(true)
  })

  it('G08 空间切换: 轮换 Cookie 后经响应头 X-CSRF-Token 与 me.csrf 恢复新 CSRF，并递增 contextEpoch 清空旧视图状态', async () => {
    const customerMe: MeInfo = {
      ...meInfo,
      realm: 'customer',
      customer_id: '01900000-0000-7000-8000-0000000000d2',
      member_id: '01900000-0000-7000-8000-0000000000m2',
      csrf: 'hdr-csrf-rotated',
    }
    vi.mocked(portalApi.switchContext).mockResolvedValueOnce({
      customer_id: customerMe.customer_id!,
      site_id: 'site-2',
      csrfFromHeader: 'hdr-csrf-rotated',
    })
    vi.mocked(authApi.me).mockResolvedValueOnce(customerMe)

    const store = useSessionStore()
    store.me = meInfo
    store.csrfToken = 'old-csrf'
    store.contexts = [{ member_id: 'm1', customer_id: 'c1', company: '旧企业', site_id: 'site-1', host: 'h1', current: true }]
    const epochBefore = store.contextEpoch

    const res = await store.switchCustomerSpace('01900000-0000-7000-8000-0000000000m2')
    expect(res.customer_id).toBe(customerMe.customer_id)
    expect(store.csrfToken).toBe('hdr-csrf-rotated')
    expect(store.csrfReady).toBe(true)
    expect(store.contexts).toEqual([])
    expect(store.lastSwitchNotice?.customer_id).toBe(customerMe.customer_id)
    expect(store.contextEpoch).toBe(epochBefore + 1)
    expect(store.me?.customer_id).toBe(customerMe.customer_id)
    expect(localStorage.length).toBe(0)
  })

  it('B1-FE-02 刷新恢复: 仅有有效 Cookie（内存 CSRF 为空）时 fetchMe 从 auth/me.csrf 恢复内存 CSRF', async () => {
    vi.mocked(authApi.me).mockResolvedValueOnce({ ...meInfo, csrf: 'csrf-from-me-after-reload' })
    const store = useSessionStore()
    store.csrfToken = null
    expect(store.csrfReady).toBe(false)
    const info = await store.fetchMe(true)
    expect(info?.account_id).toBe(meInfo.account_id)
    expect(store.csrfToken).toBe('csrf-from-me-after-reload')
    expect(store.csrfReady).toBe(true)
    expect(localStorage.length).toBe(0)
    expect(sessionStorage.length).toBe(0)
  })

  it('B1-FE-02 兜底恢复: recoverCsrf 支持 force 强制重取与并发去重，失败时返回 null 不弹重验证', async () => {
    const store = useSessionStore()
    store.csrfToken = 'cached-token'
    expect(await store.recoverCsrf()).toBe('cached-token')
    expect(authApi.csrf).not.toHaveBeenCalled()

    vi.mocked(authApi.csrf).mockResolvedValueOnce({ csrf: 'forced-fresh-csrf', expires_at: '2026-12-25T00:00:00+08:00' })
    expect(await store.recoverCsrf(true)).toBe('forced-fresh-csrf')
    expect(store.csrfToken).toBe('forced-fresh-csrf')

    store.csrfToken = null
    let release!: (v: { csrf: string; expires_at: string }) => void
    vi.mocked(authApi.csrf).mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          release = resolve
        }),
    )
    const p1 = store.recoverCsrf(true)
    const p2 = store.recoverCsrf(true)
    release({ csrf: 'dedup-csrf', expires_at: '2026-12-25T00:00:00+08:00' })
    expect(await Promise.all([p1, p2])).toEqual(['dedup-csrf', 'dedup-csrf'])
    expect(store.reauthDialogVisible).toBe(false)

    store.csrfToken = null
    vi.mocked(authApi.csrf).mockRejectedValueOnce(new ApiClientError(401, '09_032_SESSION', '会话失效'))
    expect(await store.recoverCsrf(true)).toBeNull()
  })

  it('CSRF 失效回调打开重验证对话框；fetchMe 并发去重并在 401 时清理本地会话', async () => {
    const store = useSessionStore()
    store.csrfToken = 'stale'
    store.markCsrfInvalid(new ApiClientError(403, 'CSRF_FAILED', 'bad csrf'))
    expect(store.csrfToken).toBeNull()
    expect(store.reauthDialogVisible).toBe(true)
    store.reauthDialogVisible = false
    store.markCsrfInvalid(new ApiClientError(0, 'CSRF_REQUIRED_LOCAL', 'missing'))
    expect(store.csrfAlertMessage).toContain('重新口令验证')

    let release!: (m: MeInfo) => void
    vi.mocked(authApi.me).mockImplementationOnce(
      () =>
        new Promise<MeInfo>((resolve) => {
          release = resolve
        }),
    )
    const p1 = store.fetchMe(true)
    const p2 = store.fetchMe(true)
    release(meInfo)
    const [m1, m2] = await Promise.all([p1, p2])
    expect(m1?.account_id).toBe(meInfo.account_id)
    expect(m2?.account_id).toBe(meInfo.account_id)
    expect(authApi.me).toHaveBeenCalledTimes(1)

    store.me = meInfo
    store.csrfToken = 'c'
    vi.mocked(authApi.me).mockRejectedValueOnce(new ApiClientError(401, 'UNAUTHENTICATED', 'expired'))
    expect(await store.fetchMe(true)).toBeNull()
    expect(store.me).toBeNull()
    expect(store.csrfToken).toBeNull()

    vi.mocked(authApi.me).mockRejectedValueOnce(new ApiClientError(503, 'UNAVAILABLE', 'down'))
    await expect(store.fetchMe(true)).rejects.toMatchObject({ status: 503 })

    expect(store.can('API-09-055')).toBe(false)
  })

  it('权限 getter 正确代理资源动作判断，completeReauth 刷新令牌', async () => {
    vi.mocked(authApi.me).mockResolvedValueOnce(meInfo)
    const store = useSessionStore()
    store.me = meInfo
    expect(store.can('API-09-055')).toBe(true)
    expect(store.can('API-09-001')).toBe(false)
    expect(store.canResource('org_dept', 'list')).toBe(true)
    await store.completeReauth(loginOk('csrf-new'))
    expect(store.csrfToken).toBe('csrf-new')
  })

  it('边界分支: 切换不同账号时 completeReauth/verifyMfa 清空旧上下文并递增 epoch；09_010_SESSION_INVALID 视为已撤销', async () => {
    const store = useSessionStore()
    store.me = { ...meInfo, account_id: 'other-account-id' }
    vi.mocked(authApi.me).mockResolvedValueOnce(meInfo)
    const beforeEpoch = store.contextEpoch
    await store.completeReauth(loginOk('csrf-switched'))
    expect(store.contextEpoch).toBeGreaterThan(beforeEpoch)
    expect(store.csrfToken).toBe('csrf-switched')

    const beforeVerifyEpoch = store.contextEpoch
    store.me = { ...meInfo, account_id: 'different-again' }
    vi.mocked(authApi.verifyMfa).mockResolvedValueOnce(loginOk('csrf-mfa-diff'))
    vi.mocked(authApi.me).mockResolvedValueOnce(meInfo)
    await store.verifyMfa('01900000-0000-7000-8000-0000000000c1', 'p')
    expect(store.contextEpoch).toBe(beforeVerifyEpoch + 1)

    store.me = meInfo
    vi.mocked(authApi.logout).mockRejectedValueOnce(new ApiClientError(422, '09_010_SESSION_INVALID', '会话不可用'))
    expect((await store.logout()).serverRevoked).toBe(true)
  })
})
