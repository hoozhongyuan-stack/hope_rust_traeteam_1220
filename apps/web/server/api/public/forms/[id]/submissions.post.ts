import { submitPublicFormForSite, resolveHostFromHeaders } from '../../../../utils/public-core'

// API-01-004 代理：Origin 核验 + 本站运行态与表单归属核验 + 幂等键透传 + 回执白名单裁剪
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const host = resolveHostFromHeaders(event.node.req.headers, config.trustProxy)
  const id = getRouterParam(event, 'id') || ''
  if (!host) {
    setResponseStatus(event, 422)
    return { code: '01_001_SITE', message: '无法识别请求域名', data: null }
  }
  const body = await readBody(event)
  const res = await submitPublicFormForSite(config.apiBaseUrl, {
    host,
    formId: id,
    originHeader: getHeader(event, 'origin'),
    refererHeader: getHeader(event, 'referer'),
    idempotencyKey: getHeader(event, 'idempotency-key'),
    body,
  })
  setResponseStatus(event, res.status)
  if (res.retryAfter) event.node.res.setHeader('Retry-After', res.retryAfter)
  return res.body
})
