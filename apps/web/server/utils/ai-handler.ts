import type { AiBffResult } from './ai-bff'

// 将 AiBffResult 写回 Nuxt 响应：强制 no-store / noindex，原样透传上游状态码、ETag、x-request-id 与清洗后的 hope_visitor Cookie
// 使用 Nitro 自动导入的响应头工具，避免直接依赖未在 package.json 声明的 h3 包路径。
export function sendAiBffResult(event: Parameters<typeof setResponseHeader>[0], res: AiBffResult): unknown {
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  setResponseHeader(event, 'Pragma', 'no-cache')
  setResponseHeader(event, 'X-Robots-Tag', 'noindex, nofollow, noarchive')
  if (res.headers) {
    for (const [k, v] of Object.entries(res.headers)) setResponseHeader(event, k, v)
  }
  if (res.setCookies) {
    for (const c of res.setCookies) appendResponseHeader(event, 'Set-Cookie', c)
  }
  setResponseStatus(event, res.status)
  if (res.text !== undefined) {
    setResponseHeader(event, 'Content-Type', res.contentType || 'text/event-stream; charset=utf-8')
    return res.text
  }
  return res.body ?? { code: 'UPSTREAM_ERROR', message: '后端响应为空', data: null }
}
