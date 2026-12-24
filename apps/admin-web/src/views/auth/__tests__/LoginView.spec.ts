import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import ElementPlus from 'element-plus'
import { createPinia, setActivePinia, type Pinia } from 'pinia'
import { createMemoryHistory, createRouter, type Router } from 'vue-router'
import LoginView from '../LoginView.vue'
import { useSessionStore } from '@/stores/session'
import { configureHttpSession, ApiClientError } from '@/lib/http'
import { authApi } from '@/lib/api'

vi.mock('@/lib/api', () => ({
  authApi: {
    login: vi.fn(),
    verifyMfa: vi.fn(),
    logout: vi.fn(),
    me: vi.fn(),
    completePassword: vi.fn(),
  },
}))

let wrapper: VueWrapper | null = null
let router: Router
let pinia: Pinia

async function mountLogin(path = '/login') {
  router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/login', component: LoginView },
      { path: '/activate', component: { template: '<div>激活页</div>' } },
      { path: '/org/departments', component: { template: '<div>部门页</div>' } },
      { path: '/portal/contexts', component: { template: '<div>空间页</div>' } },
    ],
  })
  await router.push(path)
  await router.isReady()
  pinia = createPinia()
  setActivePinia(pinia)
  const session = useSessionStore(pinia)
  configureHttpSession({
    getCsrfToken: () => session.csrfToken,
    onUnauthorized: () => {},
    onCsrfFailed: () => {},
  })
  wrapper = mount(LoginView, {
    attachTo: document.body,
    global: { plugins: [pinia, router, ElementPlus] },
  })
  return { wrapper, session, router }
}

describe('UI-09-05 登录及多因素验证组件测试', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })
  afterEach(() => {
    wrapper?.unmount()
    wrapper = null
    document.body.innerHTML = ''
    configureHttpSession(null)
  })

  it('渲染身份域切换、单点登录未启用禁用原因与自助激活入口', async () => {
    const { wrapper: w } = await mountLogin()
    expect(w.text()).toContain('登录经营管理平台')
    expect(w.text()).toContain('员工登录（PC 后台）')
    expect(w.text()).toContain('客户登录（本站空间）')
    expect(w.text()).toContain('单点登录 SSO / OIDC（B1 未启用）')
    expect(w.find('[data-test="go-activate"]').exists()).toBe(true)

    await w.findAll('input[type="radio"]')[1]!.setValue(true)
    await flushPromises()
    expect(w.text()).toContain('当前入口：客户域')
  })

  it('API-09-008/009 MFA 挑战: 凭据带外投递提示与倒计时展示，MFA 前不存 CSRF，验证通过后跳转', async () => {
    vi.mocked(authApi.login).mockResolvedValueOnce({
      account_id: '01900000-0000-7000-8000-0000000000a1',
      realm: 'staff',
      site_id: null,
      challenge_id: '01900000-0000-7000-8000-0000000000c1',
      expires_at: new Date(Date.now() + 120_000).toISOString(),
      authenticated: false,
    })
    const { wrapper: w, session } = await mountLogin()

    await w.find('input[data-test="login-name"]').setValue('mfa-admin')
    await w.find('input[data-test="login-password"]').setValue('Secret#123')
    await w.find('[data-test="login-submit"]').trigger('click')
    await flushPromises()

    expect(w.find('[data-test="mfa-proof"]').exists()).toBe(true)
    expect(w.find('[data-test="mfa-countdown"]').text()).toContain('剩余有效时间')
    expect(w.text()).toContain('凭据由服务端经带外渠道投递')
    expect(session.csrfToken).toBeNull()
    expect(w.find('input[data-test="login-password"]').exists()).toBe(false)

    vi.mocked(authApi.verifyMfa).mockResolvedValueOnce({
      account_id: '01900000-0000-7000-8000-0000000000a1',
      session_id: '01900000-0000-7000-8000-0000000000s2',
      realm: 'staff',
      site_id: null,
      expires_at: new Date(Date.now() + 3600_000).toISOString(),
      authenticated: true,
      csrf_token: 'mfa-csrf-token',
    })
    vi.mocked(authApi.me).mockResolvedValueOnce({
      account_id: '01900000-0000-7000-8000-0000000000a1',
      realm: 'staff',
      display_name: 'MFA 管理员',
      employee_id: null,
      customer_id: null,
      member_id: null,
      session_id: '01900000-0000-7000-8000-0000000000s2',
      site_id: null,
      primary_dept_id: null,
      permissions: [],
    })

    await w.find('input[data-test="mfa-proof"]').setValue('out-of-band-proof')
    await w.find('[data-test="mfa-submit"]').trigger('click')
    await flushPromises()

    expect(authApi.verifyMfa).toHaveBeenCalledWith({
      challenge_id: '01900000-0000-7000-8000-0000000000c1',
      proof: 'out-of-band-proof',
    })
    expect(session.csrfToken).toBe('mfa-csrf-token')
    expect(router.currentRoute.value.path).toBe('/org/departments')
  })

  it('429 锁定提示与口令清空：失败锁定显示专门提示，密码输入框清空，不落地存储', async () => {
    vi.mocked(authApi.login).mockRejectedValueOnce(new ApiClientError(429, '09_008_LOGIN_THROTTLED', '尝试过多，请稍后再试'))
    const { wrapper: w } = await mountLogin()
    await w.find('input[data-test="login-name"]').setValue('locked-user')
    await w.find('input[data-test="login-password"]').setValue('WrongPass#1')
    await w.find('[data-test="login-submit"]').trigger('click')
    await flushPromises()

    expect(w.text()).toContain('登录失败锁定提示')
    expect(w.text()).toContain('连续口令失败')
    expect((w.find('input[data-test="login-password"]').element as HTMLInputElement).value).toBe('')
    expect(localStorage.length).toBe(0)
    expect(sessionStorage.length).toBe(0)
  })

  it('安全回跳: 拒绝外部或协议相对 return_path，跳转到默认后台首页', async () => {
    vi.mocked(authApi.login).mockResolvedValueOnce({
      account_id: '01900000-0000-7000-8000-0000000000a1',
      session_id: '01900000-0000-7000-8000-0000000000s1',
      realm: 'customer',
      site_id: null,
      expires_at: new Date(Date.now() + 3600_000).toISOString(),
      authenticated: true,
      csrf_token: 'csrf-safe',
    })
    vi.mocked(authApi.me).mockResolvedValueOnce({
      account_id: '01900000-0000-7000-8000-0000000000a1',
      realm: 'customer',
      display_name: '客户',
      employee_id: null,
      customer_id: null,
      member_id: null,
      session_id: '01900000-0000-7000-8000-0000000000s1',
      site_id: null,
      primary_dept_id: null,
      permissions: [],
    })
    const { wrapper: w, router: r } = await mountLogin('/login?return_path=%2F%2Fevil.example')
    await w.findAll('input[type="radio"]')[1]!.setValue(true)
    await w.find('input[data-test="login-name"]').setValue('cust')
    await w.find('input[data-test="login-password"]').setValue('Secret#123')
    await w.find('[data-test="login-submit"]').trigger('click')
    await flushPromises()
    expect(r.currentRoute.value.path).toBe('/portal/contexts')
  })
})
