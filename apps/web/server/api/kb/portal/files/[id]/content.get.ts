import { downloadPortalKbFile } from '../../../../../utils/knowledge-portal'

export default defineEventHandler(async (event) => {
  const config = useRuntimeConfig()
  const id = getRouterParam(event, 'id') || ''
  const q = getQuery(event)
  const bindingId = typeof q.binding_id === 'string' ? q.binding_id : ''
  const res = await downloadPortalKbFile(config.apiBaseUrl, {
    cookieHeader: getHeader(event, 'cookie'),
    fileId: id,
    bindingId,
  })
  setResponseStatus(event, res.status)
  for (const [k, v] of Object.entries(res.headers)) {
    setResponseHeader(event, k, v)
  }
  if (res.buffer) return res.buffer
  return res.body || { code: 'NOT_FOUND', message: '客户附件下载服务暂未开放' }
})
