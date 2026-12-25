import { viewTicketPortal } from '../../../utils/portal-tickets'

// UI-05-03 / API-05-004 工单进度与确认详情（BFF 严格白名单：绝不含内部备注；no-store）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const id = getRouterParam(event, 'id') || ''
  const res = await viewTicketPortal(config.apiBaseUrl, getHeader(event, 'cookie'), id)
  setResponseStatus(event, res.status)
  return res.body
})
