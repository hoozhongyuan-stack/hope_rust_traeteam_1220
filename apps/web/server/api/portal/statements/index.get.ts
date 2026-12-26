import { listPortalBillsBff } from '../../../utils/portal-bills'

// UI-06-10 客户中心对账单列表（API-06-015 私有转发，仅 6 契约字段；no-store、noindex）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  setResponseHeader(event, 'X-Robots-Tag', 'noindex, nofollow, noarchive')

  const config = useRuntimeConfig()
  const q = getQuery(event)
  const res = await listPortalBillsBff(
    config.apiBaseUrl,
    getHeader(event, 'cookie'),
    {
      ...(typeof q.entity_id === 'string' ? { entity_id: q.entity_id } : {}),
      ...(typeof q.starts_on === 'string' ? { starts_on: q.starts_on } : {}),
      ...(typeof q.ends_on === 'string' ? { ends_on: q.ends_on } : {}),
      ...(typeof q.cursor === 'string' ? { cursor: q.cursor } : {}),
      ...(typeof q.limit === 'string' ? { limit: q.limit } : {}),
    },
  )
  setResponseStatus(event, res.status)
  return res.body
})
