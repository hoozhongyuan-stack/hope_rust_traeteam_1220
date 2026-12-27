import { readPortalKb } from '../../../../utils/knowledge-portal'

export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const id = getRouterParam(event, 'id') || ''
  const res = await readPortalKb(config.apiBaseUrl, {
    cookieHeader: getHeader(event, 'cookie'),
    revisionId: id,
  })
  setResponseStatus(event, res.status)
  return res.body
})
