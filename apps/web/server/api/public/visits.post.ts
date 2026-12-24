import { reportPublicVisit, resolveAuthorityFromHeaders } from '../../utils/public-core'

// API-01-005 访问事件登记代理（失败不影响阅读）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const authority = resolveAuthorityFromHeaders(event.node.req.headers, config.trustProxy)
  const body = await readBody(event)
  const res = await reportPublicVisit(config.apiBaseUrl, {
    authority,
    originHeader: getHeader(event, 'origin'),
    refererHeader: getHeader(event, 'referer'),
    body,
  })
  setResponseStatus(event, res.status)
  return res.body
})
