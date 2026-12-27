import { switchKbPortalContext } from '../../../utils/knowledge-portal'
import { resolveProto } from '../../../utils/public-core'

export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const headers = event.node.req.headers as Record<string, string | string[] | undefined>
  const rawBody = await readBody(event).catch(() => null)
  const res = await switchKbPortalContext(config.apiBaseUrl, {
    cookieHeader: getHeader(event, 'cookie'),
    csrfToken: getHeader(event, 'x-csrf-token'),
    idempotencyKey: getHeader(event, 'idempotency-key'),
    body: rawBody,
    proto: resolveProto(headers, config.trustProxy),
  })
  if (res.setCookie) setResponseHeader(event, 'Set-Cookie', res.setCookie)
  setResponseStatus(event, res.status)
  return res.body
})
