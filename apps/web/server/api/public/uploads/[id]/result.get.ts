import { resolveAuthorityFromHeaders, resultPublicUpload } from '../../../../utils/public-core'

// API-01-028 访客附件核验结果查询代理
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const config = useRuntimeConfig()
  const authority = resolveAuthorityFromHeaders(event.node.req.headers, config.trustProxy)
  const res = await resultPublicUpload(config.apiBaseUrl, {
    authority,
    uploadId: getRouterParam(event, 'id') || '',
    cookie: getHeader(event, 'cookie'),
  })
  setResponseStatus(event, res.status)
  return res.body
})
