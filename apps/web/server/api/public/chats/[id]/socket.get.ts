import { fetchPublicChatSocket, resolveAuthorityFromHeaders } from '../../../../utils/public-core'

// API-01-024 实时通道探测代理：后端返回 426 01_024_REST_POLLING 时原样透传 426 状态码与 JSON，前端据此切 REST 轮询
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const authority = resolveAuthorityFromHeaders(event.node.req.headers, config.trustProxy)
  const res = await fetchPublicChatSocket(config.apiBaseUrl, {
    authority,
    chatId: getRouterParam(event, 'id') || '',
    cookie: getHeader(event, 'cookie'),
  })
  setResponseStatus(event, res.status)
  return res.body
})
