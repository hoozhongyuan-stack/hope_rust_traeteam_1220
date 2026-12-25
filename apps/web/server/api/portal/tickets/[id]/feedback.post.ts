import { feedbackTicketPortal } from '../../../../utils/portal-tickets'

// API-05-014 客户反馈解决结果（确认关闭或退回）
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
  const res = await feedbackTicketPortal(config.apiBaseUrl, getHeader(event, 'cookie'), id, body, {
    csrfToken: getHeader(event, 'x-csrf-token'),
    idempotencyKey: getHeader(event, 'idempotency-key'),
    ifMatch: getHeader(event, 'if-match'),
  })
  setResponseStatus(event, res.status)
  return res.body
})
