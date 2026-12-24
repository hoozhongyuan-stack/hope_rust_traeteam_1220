import { resolveHostFromHeaders, startPublicChat } from '../../../utils/public-core'

// API-01-025 + API-01-006 代理（后端未开放时不伪造会话号，返回明确降级码）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const host = resolveHostFromHeaders(event.node.req.headers, config.trustProxy)
  if (!host) {
    setResponseStatus(event, 422)
    return { code: '01_001_SITE', message: '无法识别请求域名', data: null }
  }
  const body = await readBody(event)
  const res = await startPublicChat(config.apiBaseUrl, {
    host,
    body,
    idempotencyKey: getHeader(event, 'idempotency-key'),
    cookie: getHeader(event, 'cookie'),
  })
  if (res.setCookie) {
    const clean = res.setCookie.replace(/;\s*Domain=[^;]+/i, '')
    setResponseHeader(event, 'Set-Cookie', clean)
  }
  setResponseStatus(event, res.status)
  return res.body
})
