import { checkPortalSession, fetchRender, resolveHostFromHeaders, resolveProto, resolveTerminal } from '../../utils/public-core'
import type { PageRenderApiResponse, RenderData } from '../../../shared/types/cms'
import { normalizeBlocks, resolvePortalPolicy, sanitizeRenderForTransport, str } from '../../../shared/utils/snapshot'

// 内部 SSR 数据接口：恒返回 200 包裹，由页面组件写入真实页面状态码与缓存头，避免 ofetch 抛错
export default defineEventHandler(async (event) => {
  const config = useRuntimeConfig()
  setResponseHeader(event, 'Cache-Control', 'no-store, private, max-age=0')
  const q = getQuery(event)
  const host = resolveHostFromHeaders(event.node.req.headers, config.trustProxy)
  const terminal = resolveTerminal(getHeader(event, 'user-agent'), q.terminal)
  const rawPath = typeof q.path === 'string' ? q.path : '/'
  const path = rawPath.startsWith('/') && !rawPath.startsWith('//') ? rawPath.split('?')[0]! || '/' : '/'
  const rawAuthority = String(getHeader(event, 'host') || host).trim()
  const authority = /^[a-zA-Z0-9.:[\]-]+$/.test(rawAuthority) ? rawAuthority : host
  const origin = `${resolveProto(event.node.req.headers, config.trustProxy)}://${authority || 'localhost'}`
  const nowFallback = new Date().toISOString()

  if (!host) {
    const payload: PageRenderApiResponse = {
      status: 'site_unavailable',
      httpStatus: 403,
      code: 'ORIGIN_FORBIDDEN',
      message: '请求 Host 非法或缺失',
      host: '',
      path,
      terminal,
      origin,
      serverTime: nowFallback,
      homeRender: null,
    }
    return payload
  }

  const main = await fetchRender(config.apiBaseUrl, host, path, terminal)
  let homeRender: RenderData | null = null
  let serverTime = main.kind === 'ok' ? main.serverDate : undefined
  if ((main.kind === 'ok' && path !== '/') || main.kind === 'page_unavailable') {
    const home = await fetchRender(config.apiBaseUrl, host, '/', terminal)
    if (home.kind === 'ok') {
      homeRender = home.data
      if (!serverTime && home.serverDate) serverTime = home.serverDate
    }
  }
  if (!serverTime || Number.isNaN(Date.parse(serverTime))) serverTime = nowFallback
  else serverTime = new Date(Date.parse(serverTime)).toISOString()

  const httpStatus = main.kind === 'ok' ? 200 : main.httpStatus
  let renderOut: RenderData | undefined
  let audienceRestricted = false
  let audienceAuthed = false

  if (main.kind === 'ok') {
    const policy = resolvePortalPolicy(main.data, normalizeBlocks(main.data.blocks))
    renderOut = sanitizeRenderForTransport(main.data, policy, false)
    // 检查 audience（正式 seo 只含 description/canonical/robots，受限范围声明在区块 props.audience）：
    // 仅服务端核验为 customer 会话后才把正文块下发给浏览器（含 SSR HTML 与 __NUXT_DATA__）
    let audience = str(main.data.seo?.audience, 24)
    if (!audience) {
      for (const b of normalizeBlocks(main.data.blocks)) {
        const a = str(b.props.audience, 24)
        if (a) { audience = a; break }
      }
    }
    if (audience && audience !== 'public') {
      audienceRestricted = true
      const sess = await checkPortalSession(config.apiBaseUrl, getHeader(event, 'cookie'))
      const sd = (sess.body.data || {}) as Record<string, unknown>
      audienceAuthed = sd.authenticated === true && sd.realm === 'customer'
      if (!audienceAuthed) {
        renderOut = { ...renderOut, blocks: [], seo: { ...renderOut.seo, description: '' } }
      }
    }
  }

  const homeOut = homeRender
    ? sanitizeRenderForTransport(homeRender, resolvePortalPolicy(homeRender, normalizeBlocks(homeRender.blocks)), true)
    : null

  const payload: PageRenderApiResponse = {
    status: main.kind,
    httpStatus,
    code: main.kind === 'ok' ? 'OK' : main.code,
    message: main.kind === 'ok' ? '成功' : main.message,
    host,
    path,
    terminal,
    origin,
    serverTime,
    render: renderOut,
    homeRender: homeOut,
    audienceRestricted,
    audienceAuthed,
  }
  return payload
})
