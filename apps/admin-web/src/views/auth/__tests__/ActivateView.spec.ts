import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import ElementPlus from 'element-plus'
import { createMemoryHistory, createRouter } from 'vue-router'
import ActivateView from '../ActivateView.vue'
import { authApi } from '@/lib/api'
import { ApiClientError } from '@/lib/http'

vi.mock('@/lib/api', () => ({
  authApi: {
    completePassword: vi.fn(),
  },
}))

let wrapper: VueWrapper | null = null

async function mountView() {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/activate', component: ActivateView },
      { path: '/login', component: { template: '<div>登录</div>' } },
    ],
  })
  await router.push('/activate')
  await router.isReady()
  wrapper = mount(ActivateView, {
    attachTo: document.body,
    global: { plugins: [router, ElementPlus] },
  })
  return { wrapper, router }
}

const VALID_CHALLENGE = '01900000-0000-7000-8000-0000000000c1'

describe('UI-09-06 激活与密码重置组件测试（API-09-012）', () => {
  beforeEach(() => vi.clearAllMocks())
  afterEach(() => {
    wrapper?.unmount()
    wrapper = null
    document.body.innerHTML = ''
  })

  it('非 UUID 挑战号与空凭据在第一步原位报错，不伪造在线验证码接口请求', async () => {
    const { wrapper: w } = await mountView()
    expect(w.text()).toContain('管理员不能代设密码')
    await w.find('input[data-test="challenge-id"]').setValue('not-uuid')
    await w.find('input[data-test="activate-proof"]').setValue('proof-123')
    await w.find('[data-test="to-password"]').trigger('click')
    await flushPromises()
    expect(w.text()).toContain('挑战编号须为合法 UUID')
    expect(authApi.completePassword).not.toHaveBeenCalled()
  })

  it('两次密码不一致与弱口令本地拦截；服务端策略错误保留凭据不清步', async () => {
    const { wrapper: w } = await mountView()
    await w.find('input[data-test="challenge-id"]').setValue(VALID_CHALLENGE)
    await w.find('input[data-test="activate-proof"]').setValue('proof-123')
    await w.find('[data-test="to-password"]').trigger('click')
    await flushPromises()

    await w.find('input[data-test="new-password"]').setValue('NewPass#1')
    await w.find('input[data-test="confirm-password"]').setValue('NewPass#2')
    await w.find('form').trigger('submit')
    await flushPromises()
    expect(w.text()).toContain('两次输入的新密码不一致')
    expect(authApi.completePassword).not.toHaveBeenCalled()

    await w.find('input[data-test="new-password"]').setValue('short')
    await w.find('input[data-test="confirm-password"]').setValue('short')
    await w.find('form').trigger('submit')
    await flushPromises()
    expect(w.text()).toContain('口令长度需为 8~128 字符')

    vi.mocked(authApi.completePassword).mockRejectedValueOnce(
      new ApiClientError(422, '09_012_PASSWORD_POLICY', '口令不符合策略（8~128 字符且不得为重复字符）'),
    )
    await w.find('input[data-test="new-password"]').setValue('ValidPass#123')
    await w.find('input[data-test="confirm-password"]').setValue('ValidPass#123')
    await w.find('form').trigger('submit')
    await flushPromises()
    expect(w.text()).toContain('口令不符合策略')
    expect(w.find('[data-test="challenge-id"]').exists()).toBe(false)
  })

  it('凭据失效清空 proof 并提供回退；成功完成后清空口令并跳转登录', async () => {
    const { wrapper: w, router } = await mountView()
    await w.find('input[data-test="challenge-id"]').setValue(VALID_CHALLENGE)
    await w.find('input[data-test="activate-proof"]').setValue('wrong-proof')
    await w.find('[data-test="to-password"]').trigger('click')
    await flushPromises()

    vi.mocked(authApi.completePassword).mockRejectedValueOnce(
      new ApiClientError(422, '09_012_RESET_INVALID', '失效或不匹配'),
    )
    await w.find('input[data-test="new-password"]').setValue('NewPass#123')
    await w.find('input[data-test="confirm-password"]').setValue('NewPass#123')
    await w.find('form').trigger('submit')
    await flushPromises()
    expect(w.text()).toContain('当前凭据无效或已失效')

    await w.findAll('button').find((b) => b.text() === '上一步')!.trigger('click')
    await flushPromises()
    expect((w.find('input[data-test="activate-proof"]').element as HTMLInputElement).value).toBe('')

    await w.find('input[data-test="activate-proof"]').setValue('correct-proof')
    await w.find('[data-test="to-password"]').trigger('click')
    await flushPromises()
    vi.mocked(authApi.completePassword).mockResolvedValueOnce({ completed: true })
    await w.find('input[data-test="new-password"]').setValue('NewPass#123')
    await w.find('input[data-test="confirm-password"]').setValue('NewPass#123')
    await w.find('form').trigger('submit')
    await flushPromises()

    expect(authApi.completePassword).toHaveBeenLastCalledWith({
      challenge_id: VALID_CHALLENGE,
      proof: 'correct-proof',
      new_password: 'NewPass#123',
    })
    expect(w.find('[data-test="activate-success"]').exists()).toBe(true)
    await w.find('[data-test="goto-login"]').trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.path).toBe('/login')
  })
})
