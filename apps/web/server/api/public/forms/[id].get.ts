import { getPublicFormForSite, resolveAuthorityFromHeaders } from '../../../utils/public-core'

// API-01-003 代理：透传 Host，由后端判定 ORIGIN_FORBIDDEN / SITE_UNAVAILABLE / 01_003_FORM 并原样返回真实码
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const authority = resolveAuthorityFromHeaders(event.node.req.headers, config.trustProxy)
  const id = getRouterParam(event, 'id') || ''
  const res = await getPublicFormForSite(config.apiBaseUrl, { authority, formId: id })
  setResponseStatus(event, res.status)
  if (res.retryAfter) event.node.res.setHeader('Retry-After', res.retryAfter)
  return res.body
})
