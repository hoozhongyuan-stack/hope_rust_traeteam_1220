import { createPortalKbFeedback } from '../../../utils/knowledge-portal'

export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const rawBody = await readBody(event).catch(() => null)
  const res = await createPortalKbFeedback(config.apiBaseUrl, {
    cookieHeader: getHeader(event, 'cookie'),
    csrfToken: getHeader(event, 'x-csrf-token'),
    idempotencyKey: getHeader(event, 'idempotency-key'),
    requestId: getHeader(event, 'x-request-id'),
    body: rawBody,
  })
  setResponseStatus(event, res.status)
  return res.body
})
