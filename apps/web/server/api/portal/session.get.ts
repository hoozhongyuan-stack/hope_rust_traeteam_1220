import { checkPortalSession } from '../../utils/public-core'

// 客户中心占位守卫会话核验（API-09-028），响应禁止任何共享缓存
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const res = await checkPortalSession(config.apiBaseUrl, getHeader(event, 'cookie'))
  setResponseStatus(event, res.status)
  return res.body
})
