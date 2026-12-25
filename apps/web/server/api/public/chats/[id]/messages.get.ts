import { pullPublicChatMessages, resolveAuthorityFromHeaders } from '../../../../utils/public-core'

// API-01-008 拉取访客消息代理（透传 hope_visitor Cookie，后端过滤 internal 备注并按会话归属鉴权）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const authority = resolveAuthorityFromHeaders(event.node.req.headers, config.trustProxy)
  const chatId = getRouterParam(event, 'id') || ''
  const q = getQuery(event)
  const query: Record<string, string | undefined> = {}
  for (const k of ['after_seq', 'cursor', 'limit']) {
    if (typeof q[k] === 'string') query[k] = q[k] as string
  }
  const res = await pullPublicChatMessages(config.apiBaseUrl, {
    authority,
    chatId,
    query,
    cookie: getHeader(event, 'cookie'),
  })
  setResponseStatus(event, res.status)
  return res.body
})
