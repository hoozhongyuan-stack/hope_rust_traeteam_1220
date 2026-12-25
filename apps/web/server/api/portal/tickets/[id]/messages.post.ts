import { messageTicketPortal } from '../../../../utils/portal-tickets'

// API-05-005 补充材料（supplement）或催办（urge）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const id = getRouterParam(event, 'id') || ''
  let body: unknown = null
  try {
    body = await readBody(event)
  } catch {
    setResponseStatus(event, 400)
    return { code: 'BAD_REQUEST', message: '请求体须为 JSON 对象', data: null }
  }
  const res = await messageTicketPortal(config.apiBaseUrl, getHeader(event, 'cookie'), id, body, {
    csrfToken: getHeader(event, 'x-csrf-token'),
    idempotencyKey: getHeader(event, 'idempotency-key'),
    ifMatch: getHeader(event, 'if-match'),
  })
  setResponseStatus(event, res.status)
  return res.body
})
