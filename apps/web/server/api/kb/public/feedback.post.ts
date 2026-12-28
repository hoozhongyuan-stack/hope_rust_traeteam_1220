import { createPublicKbFeedback } from '../../../utils/knowledge-public'
import { resolveAuthorityFromHeaders, resolveProto } from '../../../utils/public-core'

export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const headers = event.node.req.headers as Record<string, string | string[] | undefined>
  const authority = resolveAuthorityFromHeaders(headers, config.trustProxy)
  const rawBody = await readBody(event).catch(() => null)
  const res = await createPublicKbFeedback(config.apiBaseUrl, {
    authority,
    proto: resolveProto(headers, config.trustProxy),
    originHeader: getHeader(event, 'origin'),
    refererHeader: getHeader(event, 'referer'),
    cookie: getHeader(event, 'cookie'),
    idempotencyKey: getHeader(event, 'idempotency-key'),
    requestId: getHeader(event, 'x-request-id'),
    body: rawBody,
  })
  setResponseStatus(event, res.status)
  return res.body
})
