import { initPublicUpload, resolveAuthorityFromHeaders } from '../../../utils/public-core'

// API-01-026 访客附件上传申请代理（需 hope_visitor Cookie 与同源 Origin）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const authority = resolveAuthorityFromHeaders(event.node.req.headers, config.trustProxy)
  const body = await readBody(event)
  const res = await initPublicUpload(config.apiBaseUrl, {
    authority,
    originHeader: getHeader(event, 'origin'),
    refererHeader: getHeader(event, 'referer'),
    cookie: getHeader(event, 'cookie'),
    idempotencyKey: getHeader(event, 'idempotency-key'),
    body,
  })
  setResponseStatus(event, res.status)
  return res.body
})
