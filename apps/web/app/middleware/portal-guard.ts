// 客户中心登录态守卫占位（任务要求仅留路由与守卫，不实现客户中心业务页）
// 规则：每次服务端实时经 API-09-028 核验 hope_session 且 realm=customer；401/匿名跳客户域登录占位；no-store 禁共享缓存
export default defineNuxtRouteMiddleware(async (to) => {
  const reqFetch = useRequestFetch()
  let authenticated = false
  let realm: string | null = null
  try {
    const res = (await reqFetch('/api/portal/session', { cache: 'no-store' })) as Record<string, unknown>
    const d = (res?.data || {}) as Record<string, unknown>
    authenticated = d.authenticated === true
    realm = typeof d.realm === 'string' ? d.realm : null
  } catch {
    authenticated = false
    realm = null
  }

  if (!authenticated || realm !== 'customer') {
    const rawFull = to.fullPath || '/portal'
    const safeReturn = rawFull.startsWith('/') && !rawFull.startsWith('//') && !rawFull.startsWith('/portal/login')
      ? rawFull
      : '/portal'
    return navigateTo({
      path: '/portal/login',
      query: { return_path: safeReturn },
    })
  }
})
