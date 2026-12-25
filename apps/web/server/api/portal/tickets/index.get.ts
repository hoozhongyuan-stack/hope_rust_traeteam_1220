import { listTicketPortal } from '../../../utils/portal-tickets'

// UI-05-01 / API-05-003 我的工单列表（BFF 白名单透传；客户会话；no-store 禁共享缓存）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const q = getQuery(event)
  const res = await listTicketPortal(
    config.apiBaseUrl,
    getHeader(event, 'cookie'),
    {
      cursor: typeof q.cursor === 'string' ? q.cursor : undefined,
      limit: typeof q.limit === 'string' ? q.limit : undefined,
      status: typeof q.status === 'string' ? q.status : undefined,
    },
  )
  setResponseStatus(event, res.status)
  return res.body
})
