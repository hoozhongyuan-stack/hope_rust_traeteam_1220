import { resolveHostFromHeaders, searchPublicForSite } from '../../utils/public-core'

// API-01-002 代理（当前后端未注册该路由时按公开快照降级并明确标注，绝不伪造上游成功）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const host = resolveHostFromHeaders(event.node.req.headers, config.trustProxy)
  if (!host) {
    setResponseStatus(event, 422)
    return { code: '01_001_SITE', message: '无法识别请求域名', data: null }
  }
  const q = getQuery(event)
  const params: Record<string, unknown> = {}
  for (const [k, v] of Object.entries(q)) params[k] = typeof v === 'string' ? v : Array.isArray(v) ? String(v[0] || '') : ''
  const res = await searchPublicForSite(config.apiBaseUrl, { host, query: params })
  setResponseStatus(event, res.status)
  return res.body
})
