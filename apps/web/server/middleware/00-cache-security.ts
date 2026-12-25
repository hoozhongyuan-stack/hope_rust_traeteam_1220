// 登录区/客户中心/接口禁共享缓存；公开页安全响应头（AGENTS §5、REQ-01-1.3/1.9）
export default defineEventHandler((event) => {
  const url = event.node.req.url || '/'
  const pathname = url.split('?')[0] || '/'
  setResponseHeader(event, 'X-Content-Type-Options', 'nosniff')
  setResponseHeader(event, 'Referrer-Policy', 'strict-origin-when-cross-origin')
  setResponseHeader(event, 'X-Frame-Options', 'SAMEORIGIN')

  if (
    pathname.startsWith('/portal') ||
    pathname.startsWith('/account') ||
    pathname.startsWith('/login') ||
    pathname.startsWith('/register') ||
    pathname.startsWith('/api/')
  ) {
    setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
    setResponseHeader(event, 'Pragma', 'no-cache')
  }
})
