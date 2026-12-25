import { listPublishedSitemapUrls, resolveHostFromHeaders, resolveProto } from '../utils/public-core'

function escapeXml(s: string): string {
  return s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&apos;')
}

// REQ-01-1.9：Sitemap 仅收录当前域名经 API-01-001 返回 200 且允许索引的已发布公开路径
export default defineEventHandler(async (event) => {
  const config = useRuntimeConfig()
  const host = resolveHostFromHeaders(event.node.req.headers, config.trustProxy)
  const rawAuthority = String(getHeader(event, 'host') || host).trim()
  const authority = /^[a-zA-Z0-9.:[\]-]+$/.test(rawAuthority) ? rawAuthority : host
  const origin = `${resolveProto(event.node.req.headers, config.trustProxy)}://${authority || 'localhost'}`

  setResponseHeader(event, 'Content-Type', 'application/xml; charset=utf-8')
  const urls = host ? await listPublishedSitemapUrls(config.apiBaseUrl, host) : []
  setResponseHeader(event, 'Cache-Control', urls.length ? 'public, max-age=0, must-revalidate' : 'no-store')
  const body = urls
    .map((u) => `  <url><loc>${escapeXml(`${origin}${u.path === '/' ? '/' : u.path}`)}</loc></url>`)
    .join('\n')
  return `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${body}${body ? '\n' : ''}</urlset>\n`
})
