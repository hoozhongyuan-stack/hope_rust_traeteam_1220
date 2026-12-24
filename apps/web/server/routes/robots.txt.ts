import { fetchRender, resolveHostFromHeaders, resolveProto } from '../utils/public-core'

// REQ-01-1.9：自动生成 Robots，客户中心/登录区禁抓，停用或未发布站点拒绝收录
export default defineEventHandler(async (event) => {
  const config = useRuntimeConfig()
  const host = resolveHostFromHeaders(event.node.req.headers, config.trustProxy)
  const rawAuthority = String(getHeader(event, 'host') || host).trim()
  const authority = /^[a-zA-Z0-9.:[\]-]+$/.test(rawAuthority) ? rawAuthority : host
  const origin = `${resolveProto(event.node.req.headers, config.trustProxy)}://${authority || 'localhost'}`

  setResponseHeader(event, 'Content-Type', 'text/plain; charset=utf-8')
  let text = 'User-agent: *\nDisallow: /\n'
  if (host) {
    const home = await fetchRender(config.apiBaseUrl, host, '/', 'pc')
    if (home.kind === 'ok') {
      text = [
        'User-agent: *',
        'Allow: /',
        'Disallow: /portal',
        'Disallow: /account',
        'Disallow: /login',
        'Disallow: /api/',
        '',
        `Sitemap: ${origin}/sitemap.xml`,
        '',
      ].join('\n')
      setResponseHeader(event, 'Cache-Control', 'public, max-age=0, must-revalidate')
    } else {
      setResponseHeader(event, 'Cache-Control', 'no-store')
    }
  } else {
    setResponseHeader(event, 'Cache-Control', 'no-store')
  }
  return text
})
