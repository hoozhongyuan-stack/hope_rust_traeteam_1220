import { resolvePublicRedirect, resolveAuthorityFromHeaders } from '../utils/public-core'

// G05 公开 301/302 跳转执行：SSR 服务端中间件直连后端 GET /api/v1/public/redirects（不经 Nuxt 自身 BFF，防自调循环）
// 无规则（404）或规则异常时继续正常页面渲染；命中安全 301/302 时返回真实状态码与 Location，并禁缓存。
export default defineEventHandler(async (event) => {
  if (event.node.req.method !== 'GET') return
  const rawUrl = event.node.req.url || '/'
  const pathname = rawUrl.split('?')[0] || '/'
  if (
    pathname.startsWith('/api/') ||
    pathname.startsWith('/_nuxt') ||
    pathname.startsWith('/__nuxt') ||
    pathname.startsWith('/portal') ||
    pathname.startsWith('/account') ||
    pathname.startsWith('/login') ||
    pathname.startsWith('/register') ||
    /\.(ico|png|jpe?g|svg|webp|gif|css|m?js|map|json|txt|xml|woff2?)$/i.test(pathname)
  ) {
    return
  }

  const config = useRuntimeConfig()
  const authority = resolveAuthorityFromHeaders(event.node.req.headers, config.trustProxy)
  if (!authority) return

  const r = await resolvePublicRedirect(config.apiBaseUrl, { authority, path: pathname })
  if ((r.status === 301 || r.status === 302) && r.location) {
    setResponseHeader(event, 'Cache-Control', 'no-store')
    return sendRedirect(event, r.location, r.status)
  }
})
