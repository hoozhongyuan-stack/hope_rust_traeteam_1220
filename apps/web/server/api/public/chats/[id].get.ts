import { fetchPublicChatVersion, resolveAuthorityFromHeaders } from '../../../utils/public-core'

// API-01-029 会话版本与状态查询代理
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const authority = resolveAuthorityFromHeaders(event.node.req.headers, config.trustProxy)
  const res = await fetchPublicChatVersion(config.apiBaseUrl, {
    authority,
    chatId: getRouterParam(event, 'id') || '',
    cookie: getHeader(event, 'cookie'),
  })
  setResponseStatus(event, res.status)
  return res.body
})
