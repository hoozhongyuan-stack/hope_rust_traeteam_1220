import { searchPublicKb } from '../../../utils/knowledge-public'
import { resolveAuthorityFromHeaders } from '../../../utils/public-core'

export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const headers = event.node.req.headers as Record<string, string | string[] | undefined>
  const authority = resolveAuthorityFromHeaders(headers, config.trustProxy)
  const rawQuery: Record<string, unknown> = {}
  for (const [k, v] of Object.entries(getQuery(event))) {
    rawQuery[k] = typeof v === 'string' ? v : Array.isArray(v) ? String(v[0] ?? '') : ''
  }
  const res = await searchPublicKb(config.apiBaseUrl, {
    authority,
    rawQuery,
    cookie: getHeader(event, 'cookie'),
  })
  setResponseStatus(event, res.status)
  return res.body
})
