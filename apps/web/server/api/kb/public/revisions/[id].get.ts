import { readPublicKb } from '../../../../utils/knowledge-public'
import { resolveAuthorityFromHeaders } from '../../../../utils/public-core'

export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const headers = event.node.req.headers as Record<string, string | string[] | undefined>
  const authority = resolveAuthorityFromHeaders(headers, config.trustProxy)
  const id = getRouterParam(event, 'id') || ''
  const res = await readPublicKb(config.apiBaseUrl, {
    authority,
    revisionId: id,
    cookie: getHeader(event, 'cookie'),
  })
  setResponseStatus(event, res.status)
  return res.body
})
