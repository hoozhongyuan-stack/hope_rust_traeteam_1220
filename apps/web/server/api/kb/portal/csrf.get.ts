import { getKbPortalCsrf } from '../../../utils/knowledge-portal'

export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const res = await getKbPortalCsrf(config.apiBaseUrl, { cookieHeader: getHeader(event, 'cookie') })
  setResponseStatus(event, res.status)
  return res.body
})
