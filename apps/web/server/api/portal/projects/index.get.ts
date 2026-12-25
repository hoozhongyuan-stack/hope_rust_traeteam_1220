import { listPortalProjects } from '../../../utils/portal-projects'

// API-04-012 我的项目列表（BFF 透传；客户成员会话；no-store）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const q = getQuery(event)
  const res = await listPortalProjects(config.apiBaseUrl, getHeader(event, 'cookie'), {
    cursor: typeof q.cursor === 'string' ? q.cursor : undefined,
    limit: typeof q.limit === 'string' ? q.limit : undefined,
  })
  setResponseStatus(event, res.status)
  return res.body
})
