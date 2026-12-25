import { submitPublicFormForSite, resolveAuthorityFromHeaders } from '../../../../utils/public-core'

// API-01-004 代理：原样透传 Host / Origin / Referer / Idempotency-Key / If-Match 给后端判定；
// BFF 不再自造 01_025_ORIGIN / 01_003_FORM 兜底拦截，透传后端真实 ORIGIN_FORBIDDEN / SITE_UNAVAILABLE / 01_003_FORM / 01_004_REVISION；回执只含 receipt/message
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const authority = resolveAuthorityFromHeaders(event.node.req.headers, config.trustProxy)
  const id = getRouterParam(event, 'id') || ''
  const body = await readBody(event)
  const res = await submitPublicFormForSite(config.apiBaseUrl, {
    authority,
    formId: id,
    originHeader: getHeader(event, 'origin'),
    refererHeader: getHeader(event, 'referer'),
    idempotencyKey: getHeader(event, 'idempotency-key'),
    ifMatch: getHeader(event, 'if-match'),
    body,
  })
  setResponseStatus(event, res.status)
  if (res.retryAfter) event.node.res.setHeader('Retry-After', res.retryAfter)
  return res.body
})
