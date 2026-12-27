import { downloadPublicKbAttachment } from '../../../../../utils/knowledge-public'
import { resolveAuthorityFromHeaders } from '../../../../../utils/public-core'

export default defineEventHandler(async (event) => {
  const config = useRuntimeConfig()
  const headers = event.node.req.headers as Record<string, string | string[] | undefined>
  const authority = resolveAuthorityFromHeaders(headers, config.trustProxy)
  const id = getRouterParam(event, 'id') || ''
  const q = getQuery(event)
  const fileId = typeof q.file_id === 'string' ? q.file_id : ''
  const res = await downloadPublicKbAttachment(config.apiBaseUrl, {
    authority,
    revisionId: id,
    fileId,
    cookie: getHeader(event, 'cookie'),
    rangeHeader: getHeader(event, 'range'),
  })
  setResponseStatus(event, res.status)
  for (const [k, v] of Object.entries(res.headers)) {
    setResponseHeader(event, k, v)
  }
  if (res.buffer) return res.buffer
  return res.body || { code: 'NOT_FOUND', message: '附件不存在' }
})
