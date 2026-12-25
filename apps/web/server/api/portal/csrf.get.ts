import { getPortalCsrf } from '../../utils/portal-projects'

// 获取当前客户会话防伪令牌（供验收确认/变更确认写操作放入页面内存，不落持久存储；no-store）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const res = await getPortalCsrf(config.apiBaseUrl, getHeader(event, 'cookie'))
  setResponseStatus(event, res.status)
  return res.body
})
