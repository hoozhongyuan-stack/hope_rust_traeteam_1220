import { createTicketPortal } from '../../../utils/portal-tickets'

// UI-05-02 / API-05-001 客户提交报障（BFF 透传 CSRF / Idempotency-Key / If-Match；no-store）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  let body: unknown = null
  try {
    body = await readBody(event)
  } catch {
    setResponseStatus(event, 400)
    return { code: 'BAD_REQUEST', message: '请求体须为 JSON 对象', data: null }
  }
  const res = await createTicketPortal(config.apiBaseUrl, getHeader(event, 'cookie'), body, {
    csrfToken: getHeader(event, 'x-csrf-token'),
    idempotencyKey: getHeader(event, 'idempotency-key'),
    ifMatch: getHeader(event, 'if-match'),
  })
  setResponseStatus(event, res.status)
  return res.body
})
