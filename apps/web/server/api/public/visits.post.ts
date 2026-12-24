import { reportPublicVisit, resolveHostFromHeaders } from '../../utils/public-core'

// API-01-005 访问事件登记代理（失败不影响阅读）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const host = resolveHostFromHeaders(event.node.req.headers, config.trustProxy)
  if (!host) {
    setResponseStatus(event, 422)
    return { code: '01_001_SITE', message: '无法识别请求域名' }
  }
  const body = await readBody(event)
  const res = await reportPublicVisit(config.apiBaseUrl, { host, body })
  setResponseStatus(event, res.status)
  return res.body
})
