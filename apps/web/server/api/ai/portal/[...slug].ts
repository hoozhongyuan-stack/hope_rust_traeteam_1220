import { forwardPortalAi, matchPortalAiRoute } from '~~/server/utils/ai-bff'
import { sendAiBffResult } from '~~/server/utils/ai-handler'

export default defineEventHandler(async (event) => {
  const config = useRuntimeConfig()
  const slug = getRouterParam(event, 'slug') || ''
  const method = getMethod(event)
  const matched = matchPortalAiRoute(method, slug)
  if (!matched) {
    return sendAiBffResult(event, {
      status: 404,
      body: { code: 'NOT_FOUND', message: '该客户智能服务接口不存在或未开放', data: null },
    })
  }

  const rawQuery: Record<string, unknown> = {}
  for (const [k, v] of Object.entries(getQuery(event))) {
    rawQuery[k] = typeof v === 'string' ? v : Array.isArray(v) ? String(v[0] ?? '') : ''
  }
  const body = method === 'POST' ? await readBody(event).catch(() => null) : undefined
  const header = (name: string) => getHeader(event, name) || undefined

  const res = await forwardPortalAi(config.apiBaseUrl, {
    method: method.toUpperCase() as 'GET' | 'POST',
    upstreamPath: matched.upstreamPath,
    cookieHeader: header('cookie'),
    csrfToken: header('x-csrf-token'),
    idempotencyKey: header('idempotency-key'),
    ifMatch: header('if-match'),
    requireIfMatch: matched.requireIfMatch,
    rawQuery,
    queryKind: matched.queryKind,
    body,
    bodyKind: matched.bodyKind,
    codePrefix: `12_${matched.apiCode}`,
  })
  return sendAiBffResult(event, res)
})
