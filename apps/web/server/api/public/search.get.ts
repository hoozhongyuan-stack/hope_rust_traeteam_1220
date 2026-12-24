import { resolveAuthorityFromHeaders, resolveHostFromHeaders, searchPublicForSite } from '../../utils/public-core'

// API-01-002 代理：直接调用后端公开检索，游标原样透传，不再做本站快照降级
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const host = resolveHostFromHeaders(event.node.req.headers, config.trustProxy)
  const authority = resolveAuthorityFromHeaders(event.node.req.headers, config.trustProxy)
  const q = getQuery(event)
  const params: Record<string, unknown> = {}
  for (const [k, v] of Object.entries(q)) params[k] = typeof v === 'string' ? v : Array.isArray(v) ? String(v[0] || '') : ''
  const res = await searchPublicForSite(config.apiBaseUrl, { host, authority: authority || host, query: params })
  setResponseStatus(event, res.status)
  if (res.retryAfter) event.node.res.setHeader('Retry-After', res.retryAfter)
  return res.body
})
