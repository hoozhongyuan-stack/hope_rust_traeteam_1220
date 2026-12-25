import { listPortalContractDocuments } from '../../../../utils/portal-contracts'

// API-03-010 查询客户签署凭据（BFF 透传；file_id/binding_id/revision；no-store）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const id = getRouterParam(event, 'id') || ''
  const q = getQuery(event)
  const res = await listPortalContractDocuments(config.apiBaseUrl, getHeader(event, 'cookie'), id, {
    cursor: typeof q.cursor === 'string' ? q.cursor : undefined,
    limit: typeof q.limit === 'string' ? q.limit : undefined,
  })
  setResponseStatus(event, res.status)
  return res.body
})
