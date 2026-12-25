import { completePublicUpload, resolveAuthorityFromHeaders } from '../../../../utils/public-core'

// API-01-027 访客附件核验完成代理（digest + content_base64 + If-Match）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const authority = resolveAuthorityFromHeaders(event.node.req.headers, config.trustProxy)
  const body = await readBody(event)
  const res = await completePublicUpload(config.apiBaseUrl, {
    authority,
    originHeader: getHeader(event, 'origin'),
    refererHeader: getHeader(event, 'referer'),
    uploadId: getRouterParam(event, 'id') || '',
    body,
    idempotencyKey: getHeader(event, 'idempotency-key'),
    ifMatch: getHeader(event, 'if-match'),
    cookie: getHeader(event, 'cookie'),
  })
  setResponseStatus(event, res.status)
  return res.body
})
