import { getPublicFormForSite, resolveHostFromHeaders, resolveTerminal } from '../../../utils/public-core'

// API-01-003 代理：校验本站已发布快照包含该表单，且站点处于公开运行状态
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const host = resolveHostFromHeaders(event.node.req.headers, config.trustProxy)
  const id = getRouterParam(event, 'id') || ''
  const q = getQuery(event)
  if (!host) {
    setResponseStatus(event, 422)
    return { code: '01_001_SITE', message: '无法识别请求域名', data: null }
  }
  const pagePath = typeof q.page_path === 'string' ? q.page_path : '/'
  const terminal = resolveTerminal(getHeader(event, 'user-agent'), q.terminal)
  const res = await getPublicFormForSite(config.apiBaseUrl, { host, formId: id, pagePath, terminal })
  setResponseStatus(event, res.status)
  if (res.retryAfter) event.node.res.setHeader('Retry-After', res.retryAfter)
  return res.body
})
