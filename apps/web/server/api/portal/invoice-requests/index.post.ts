import { applyPortalInvoiceRequestBff } from '../../../utils/portal-invoices'

// UI-06-11 客户中心申请开票（API-06-012 私有转发，CSRF + Idempotency-Key，禁缓存、禁索引）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  setResponseHeader(event, 'X-Robots-Tag', 'noindex, nofollow, noarchive')

  const config = useRuntimeConfig()
  const body = await readBody(event).catch(() => null)
  const res = await applyPortalInvoiceRequestBff(config.apiBaseUrl, getHeader(event, 'cookie'), {
    body,
    csrfToken: getHeader(event, 'x-csrf-token'),
    idempotencyKey: getHeader(event, 'idempotency-key'),
  })
  setResponseStatus(event, res.status)
  return res.body
})
