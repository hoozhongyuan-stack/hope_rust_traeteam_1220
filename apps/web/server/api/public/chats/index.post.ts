import { resolveAuthorityFromHeaders, startPublicChat } from '../../../utils/public-core'

// API-01-006 创建咨询会话代理（需浏览器已持有 hope_visitor Cookie；本接口不自造会话号、不自动建假会话）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const authority = resolveAuthorityFromHeaders(event.node.req.headers, config.trustProxy)
  const body = await readBody(event)
  const res = await startPublicChat(config.apiBaseUrl, {
    authority,
    originHeader: getHeader(event, 'origin'),
    refererHeader: getHeader(event, 'referer'),
    cookie: getHeader(event, 'cookie'),
    idempotencyKey: getHeader(event, 'idempotency-key'),
    body,
  })
  setResponseStatus(event, res.status)
  return res.body
})
