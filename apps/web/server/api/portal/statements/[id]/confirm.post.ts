import { confirmPortalBillBff } from '../../../../utils/portal-bills'

// UI-06-10 客户在线确认对账单（API-06-018 私有转发，body 仅 revision；If-Match=row_version；no-store、noindex）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  setResponseHeader(event, 'X-Robots-Tag', 'noindex, nofollow, noarchive')

  const config = useRuntimeConfig()
  const body = await readBody(event).catch(() => null)
  const res = await confirmPortalBillBff(
    config.apiBaseUrl,
    getHeader(event, 'cookie'),
    {
      id: getRouterParam(event, 'id') || '',
      body,
      csrfToken: getHeader(event, 'x-csrf-token'),
      idempotencyKey: getHeader(event, 'idempotency-key'),
      ifMatch: getHeader(event, 'if-match'),
    },
  )
  setResponseStatus(event, res.status)
  if (res.etag) setResponseHeader(event, 'ETag', res.etag)
  return res.body
})
