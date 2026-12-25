import { viewPortalProject } from '../../../../utils/portal-projects'

// API-04-013 查阅项目进展（BFF 透传；按披露 scope 由后端裁剪；no-store）
export default defineEventHandler(async (event) => {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  const config = useRuntimeConfig()
  const id = getRouterParam(event, 'id') || ''
  const res = await viewPortalProject(config.apiBaseUrl, getHeader(event, 'cookie'), id)
  setResponseStatus(event, res.status)
  return res.body
})
