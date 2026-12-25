import { getTicketPortalCsrf } from '../../../utils/portal-tickets'

// 获取内存 CSRF 令牌（前端仅存于 ref 内存，不落 localStorage/cookie 自定义存储；no-store）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const res = await getTicketPortalCsrf(config.apiBaseUrl, getHeader(event, 'cookie'))
  setResponseStatus(event, res.status)
  return res.body
})
