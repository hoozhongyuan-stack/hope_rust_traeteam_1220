import { listPortalInvoicesBff } from '../../../utils/portal-invoices'

// UI-06-11 客户中心已交付票据（API-06-020 私有转发，仅 6 个契约字段；禁缓存、禁索引）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  setResponseHeader(event, 'X-Robots-Tag', 'noindex, nofollow, noarchive')

  const config = useRuntimeConfig()
  const q = getQuery(event)
  const res = await listPortalInvoicesBff(
    config.apiBaseUrl,
    getHeader(event, 'cookie'),
    {
      ...(typeof q.cursor === 'string' ? { cursor: q.cursor } : {}),
      ...(typeof q.limit === 'string' ? { limit: q.limit } : {}),
      ...(typeof q.contract_id === 'string' ? { contract_id: q.contract_id } : {}),
    },
  )
  setResponseStatus(event, res.status)
  return res.body
})
