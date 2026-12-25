import { viewPortalContract } from '../../../../utils/portal-contracts'

// API-03-009 查阅客户合同（BFF 透传；按披露 scope 由后端裁剪；no-store）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const id = getRouterParam(event, 'id') || ''
  const res = await viewPortalContract(config.apiBaseUrl, getHeader(event, 'cookie'), id)
  setResponseStatus(event, res.status)
  return res.body
})
