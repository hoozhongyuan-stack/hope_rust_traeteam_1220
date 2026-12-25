import { resolveAuthorityFromHeaders, sendPublicChatMessage } from '../../../../utils/public-core'

// API-01-007 提交访客消息代理
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const authority = resolveAuthorityFromHeaders(event.node.req.headers, config.trustProxy)
  const chatId = getRouterParam(event, 'id') || ''
  const body = await readBody(event)
  const res = await sendPublicChatMessage(config.apiBaseUrl, {
    authority,
    originHeader: getHeader(event, 'origin'),
    refererHeader: getHeader(event, 'referer'),
    chatId,
    body,
    idempotencyKey: getHeader(event, 'idempotency-key'),
    ifMatch: getHeader(event, 'if-match'),
    cookie: getHeader(event, 'cookie'),
  })
  setResponseStatus(event, res.status)
  return res.body
})
