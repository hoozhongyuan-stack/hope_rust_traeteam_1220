import { viewPortalAcceptance } from '../../../../utils/portal-projects'

// API-04-017 读取待验收版本（BFF 透传；返回 row_version 供 If-Match；no-store）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const id = getRouterParam(event, 'id') || ''
  const res = await viewPortalAcceptance(config.apiBaseUrl, getHeader(event, 'cookie'), id)
  setResponseStatus(event, res.status)
  return res.body
})
