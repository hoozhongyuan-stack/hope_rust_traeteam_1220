import { createPublicVisitorSession, resolveAuthorityFromHeaders, resolveProto, rewriteVisitorSetCookie } from '../../utils/public-core'

// API-01-025 访客会话代理：下发 hope_visitor Cookie（仅访客令牌，不透传 hope_session）；
// 后端 Set-Cookie 带 Secure，本地 HTTP 联调按浏览器实际协议去除 Secure 使 Cookie 可被同源浏览器保存回传（HTTPS 保留 Secure）。
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const headers = event.node.req.headers as Record<string, string | string[] | undefined>
  const authority = resolveAuthorityFromHeaders(headers, config.trustProxy)
  const body = await readBody(event).catch(() => ({}))
  const challenge = body && typeof body === 'object' && typeof (body as Record<string, unknown>).challenge === 'string'
    ? String((body as Record<string, unknown>).challenge)
    : undefined
  const res = await createPublicVisitorSession(config.apiBaseUrl, {
    authority,
    originHeader: getHeader(event, 'origin'),
    refererHeader: getHeader(event, 'referer'),
    cookie: getHeader(event, 'cookie'),
    idempotencyKey: getHeader(event, 'idempotency-key'),
    challenge,
  })
  const cookieOut = rewriteVisitorSetCookie(res.setCookie, resolveProto(headers, config.trustProxy))
  if (cookieOut) event.node.res.setHeader('Set-Cookie', cookieOut)
  setResponseStatus(event, res.status)
  return res.body
})
