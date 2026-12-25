import { viewPortalChange } from '../../../../utils/portal-projects'

// API-04-018 读取客户变更版本（BFF 透传；仅对客摘要与价差；no-store）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const id = getRouterParam(event, 'id') || ''
  const res = await viewPortalChange(config.apiBaseUrl, getHeader(event, 'cookie'), id)
  setResponseStatus(event, res.status)
  return res.body
})
