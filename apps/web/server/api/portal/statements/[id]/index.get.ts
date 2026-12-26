import { getPortalBillBff } from '../../../../utils/portal-bills'

// UI-06-10 客户中心对账单详情（API-06-016 私有转发，仅 10 契约字段；no-store、noindex）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  setResponseHeader(event, 'X-Robots-Tag', 'noindex, nofollow, noarchive')

  const config = useRuntimeConfig()
  const id = getRouterParam(event, 'id') || ''
  const res = await getPortalBillBff(config.apiBaseUrl, getHeader(event, 'cookie'), id)
  setResponseStatus(event, res.status)
  if (res.etag) setResponseHeader(event, 'ETag', res.etag)
  return res.body
})
