// @vitest-environment node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

// 客户中心路由守卫占位单测（任务范围第 4 项：登录态路由与守卫占位）
type MiddlewareFn = (to: { path: string; fullPath: string }) => Promise<unknown>

async function loadGuard(fetchImpl: (url: string, init?: unknown) => Promise<unknown>) {
  const navigateCalls: unknown[] = []
  vi.stubGlobal('defineNuxtRouteMiddleware', (fn: MiddlewareFn) => fn)
  vi.stubGlobal('useRequestFetch', () => fetchImpl)
  vi.stubGlobal('navigateTo', (target: unknown) => {
    navigateCalls.push(target)
    return { redirect: target }
  })
  vi.resetModules()
  const mod = await import('../../app/middleware/portal-guard')
  return { guard: mod.default as MiddlewareFn, navigateCalls }
}

describe('portal-guard 客户会话守卫占位（禁止共享缓存与跨域混跳）', () => {
  beforeEach(() => {
    vi.unstubAllGlobals()
  })
  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it('匿名访客访问 /portal 被重定向至客户域登录占位并携带安全 return_path', async () => {
    const { guard, navigateCalls } = await loadGuard(async () => ({ code: 'OK', data: { authenticated: false, realm: null } }))
    await guard({ path: '/portal', fullPath: '/portal' })
    expect(navigateCalls).toEqual([{ path: '/portal/login', query: { return_path: '/portal' } }])
  })

  it('员工会话（realm=staff）不能进入客户中心，跳客户域登录占位', async () => {
    const { guard, navigateCalls } = await loadGuard(async () => ({ code: 'OK', data: { authenticated: true, realm: 'staff' } }))
    await guard({ path: '/portal/quotes', fullPath: '/portal/quotes' })
    expect(navigateCalls[0]).toEqual({ path: '/portal/login', query: { return_path: '/portal/quotes' } })
  })

  it('客户会话（realm=customer）允许进入占位页', async () => {
    const { guard, navigateCalls } = await loadGuard(async () => ({ code: 'OK', data: { authenticated: true, realm: 'customer' } }))
    const res = await guard({ path: '/portal', fullPath: '/portal' })
    expect(res).toBeUndefined()
    expect(navigateCalls).toHaveLength(0)
  })

  it('会话接口异常时 fail-closed 跳登录占位，不开放受保护页面', async () => {
    const { guard, navigateCalls } = await loadGuard(async () => { throw new Error('network down') })
    await guard({ path: '/portal', fullPath: '/portal' })
    expect(navigateCalls).toHaveLength(1)
  })
})
