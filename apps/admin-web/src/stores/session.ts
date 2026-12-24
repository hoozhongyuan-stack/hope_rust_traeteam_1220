import { defineStore } from 'pinia'
import type { ContextOption, LoginResult, MeInfo, Realm } from '@/types/api'
import { authApi, portalApi } from '@/lib/api'
import { describeApiError, ApiClientError, idempotencyKeys } from '@/lib/http'
import { hasPermission, hasResourceAction } from '@/lib/permissions'

let meInFlight: Promise<MeInfo | null> | null = null

export const useSessionStore = defineStore('session', {
  state: () => ({
    me: null as MeInfo | null,
    // 会话令牌只存 HttpOnly Cookie；csrfToken 仅驻留内存，绝不写入 localStorage/sessionStorage/JS Cookie。
    csrfToken: null as string | null,
    sessionExpiresAt: null as string | null,
    contexts: [] as ContextOption[],
    // 空间切换回执存放在会话级 store，避免 contextEpoch 重挂载路由视图后回执横幅被清空。
    lastSwitchNotice: null as { customer_id: string; site_id: string } | null,
    meChecked: false,
    // 递增触发路由视图整体重挂载，用于切换空间后清空旧视图、筛选与选择状态。
    contextEpoch: 0,
    csrfNoticeDismissed: false,
    reauthDialogVisible: false,
    reauthReason: '',
    csrfAlertMessage: '',
  }),
  getters: {
    isAuthenticated: (s) => Boolean(s.me),
    csrfReady: (s) => Boolean(s.csrfToken),
    can: (s) => (apiIdOrCode: string) => hasPermission(s.me, apiIdOrCode),
    canResource: (s) => (resource: string, action: string) =>
      hasResourceAction(s.me, resource, action),
  },
  actions: {
    applySessionPayload(result: LoginResult, token: string | null | undefined): void {
      this.csrfToken = token ?? null
      this.sessionExpiresAt = result.expires_at || null
      this.csrfNoticeDismissed = false
    },
    async login(
      realm: Realm,
      login: string,
      password: string,
      siteId?: string | null,
    ): Promise<LoginResult> {
      const result = await authApi.login({ realm, login, password }, siteId)
      if (result.authenticated) {
        const changedIdentity = this.me?.account_id !== result.account_id
        this.applySessionPayload(result, result.csrf_token)
        await this.fetchMe(true)
        if (changedIdentity || !this.me) {
          this.clearSensitiveContext()
        }
      }
      return result
    },
    async verifyMfa(challengeId: string, proof: string): Promise<LoginResult> {
      const result = await authApi.verifyMfa({ challenge_id: challengeId, proof })
      if (result.authenticated) {
        const changedIdentity = this.me?.account_id !== result.account_id
        this.applySessionPayload(result, result.csrf_token)
        await this.fetchMe(true)
        if (changedIdentity) this.clearSensitiveContext()
      }
      return result
    },
    async completeReauth(result: LoginResult): Promise<void> {
      const changedIdentity = this.me?.account_id !== result.account_id
      this.applySessionPayload(result, result.csrf_token)
      await this.fetchMe(true)
      this.csrfAlertMessage = ''
      if (changedIdentity) {
        this.clearSensitiveContext()
      }
    },
    async fetchMe(force = false): Promise<MeInfo | null> {
      if (!force && this.me) return this.me
      if (meInFlight) return meInFlight
      meInFlight = (async () => {
        try {
          const info = await authApi.me()
          this.me = info
          this.meChecked = true
          return info
        } catch (err) {
          this.meChecked = true
          if (err instanceof ApiClientError && err.status === 401) {
            this.clearLocalSession(false)
            return null
          }
          throw err
        } finally {
          meInFlight = null
        }
      })()
      return meInFlight
    },
    clearLocalSession(incrementEpoch = true): void {
      this.me = null
      this.csrfToken = null
      this.sessionExpiresAt = null
      this.contexts = []
      this.lastSwitchNotice = null
      this.csrfNoticeDismissed = false
      this.csrfAlertMessage = ''
      this.reauthDialogVisible = false
      this.meChecked = true
      meInFlight = null
      idempotencyKeys.reset()
      if (incrementEpoch) this.contextEpoch += 1
    },
    clearSensitiveContext(): void {
      this.contexts = []
      idempotencyKeys.reset()
      this.contextEpoch += 1
    },
    async logout(): Promise<{ serverRevoked: boolean; warning: string }> {
      let serverRevoked = false
      let warning = ''
      try {
        const res = await authApi.logout()
        serverRevoked = Boolean(res.revoked)
      } catch (err) {
        if (err instanceof ApiClientError && (err.status === 401 || err.code === '09_010_SESSION_INVALID')) {
          serverRevoked = true
        } else {
          serverRevoked = false
          warning = describeApiError(err)
        }
      }
      this.clearLocalSession()
      return { serverRevoked, warning }
    },
    async switchCustomerSpace(memberId: string): Promise<{ customer_id: string; site_id: string }> {
      const res = await portalApi.switchContext(memberId)
      // 空间切换已轮换 HttpOnly Cookie，响应按契约不含 csrf_token；旧防伪令牌必须立即作废。
      this.csrfToken = null
      this.csrfNoticeDismissed = false
      await this.fetchMe(true)
      this.clearSensitiveContext()
      this.lastSwitchNotice = res
      return res
    },
    clearSwitchNotice(): void {
      this.lastSwitchNotice = null
    },
    markCsrfInvalid(_err: ApiClientError): void {
      this.csrfToken = null
      this.csrfNoticeDismissed = false
      this.csrfAlertMessage =
        _err.code === 'CSRF_REQUIRED_LOCAL'
          ? '当前 Cookie 会话缺少内存中的防伪令牌。请重新口令验证以恢复写入能力。'
          : '服务端拒绝了 CSRF 防伪令牌（会话可能已轮换）。请重新口令验证后再执行写操作。'
      this.openReauth(this.csrfAlertMessage)
    },
    openReauth(reason: string): void {
      this.reauthReason = reason
      this.reauthDialogVisible = true
    },
  },
})
