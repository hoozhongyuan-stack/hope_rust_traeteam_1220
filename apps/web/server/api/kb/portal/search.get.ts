import { searchPortalKb } from '../../../utils/knowledge-portal'

export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const rawQuery: Record<string, unknown> = {}
  for (const [k, v] of Object.entries(getQuery(event))) {
    rawQuery[k] = typeof v === 'string' ? v : Array.isArray(v) ? String(v[0] ?? '') : ''
  }
  const res = await searchPortalKb(config.apiBaseUrl, {
    cookieHeader: getHeader(event, 'cookie'),
    rawQuery,
  })
  setResponseStatus(event, res.status)
  return res.body
})
