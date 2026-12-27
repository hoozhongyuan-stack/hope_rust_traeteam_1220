import http from 'node:http'
import { afterAll, beforeAll, describe, expect, it } from 'vitest'
import {
  allSetCookies,
  buildKbUpstreamUrl,
  defaultKbHttpImpl,
  firstHeaderValue,
  kbHttp,
  kbJson,
  newKbRequestId,
  type KbHttpImpl,
} from '../../server/utils/knowledge-http'

let server: http.Server
let baseUrl = ''

beforeAll(async () => {
  server = http.createServer((req, res) => {
    const u = new URL(req.url || '/', 'http://127.0.0.1')
    if (u.pathname === '/json') {
      res.writeHead(200, { 'Content-Type': 'application/json', 'X-Custom': ['a', 'b'] })
      res.end(JSON.stringify({ ok: true, host: req.headers.host }))
      return
    }
    if (u.pathname === '/bin') {
      const buf = Buffer.from([0x25, 0x50, 0x44, 0x46, 0x00, 0xff, 0xfe])
      res.writeHead(200, { 'Content-Type': 'application/pdf', 'Content-Disposition': "attachment; filename*=UTF-8''%E6%96%87%E4%BB%B6.pdf", 'Content-Length': String(buf.length) })
      res.end(buf)
      return
    }
    if (u.pathname === '/cookies') {
      res.setHeader('Set-Cookie', ['a=1; Path=/', 'hope_session=newtok; Path=/; HttpOnly; Secure'])
      res.writeHead(200, { 'Content-Type': 'application/json', 'x-csrf-token': 'csrf-new' })
      res.end(JSON.stringify({ code: 'OK', data: {} }))
      return
    }
    if (u.pathname === '/text') {
      res.writeHead(400, { 'Content-Type': 'text/plain' })
      res.end('plain error')
      return
    }
    if (u.pathname === '/slow') {
      setTimeout(() => {
        res.writeHead(200, { 'Content-Type': 'application/json' })
        res.end('{}')
      }, 400)
      return
    }
    res.writeHead(404, { 'Content-Type': 'application/json' })
    res.end(JSON.stringify({ code: 'NOT_FOUND', message: 'not found' }))
  })
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', () => resolve()))
  const addr = server.address()
  if (addr && typeof addr === 'object') baseUrl = `http://127.0.0.1:${addr.port}`
})

afterAll(() => {
  server?.close()
})

describe('REQ-11 knowledge-http 底层传输', () => {
  it('支持自定义 Host 头、JSON 解析与数组响应头读取', async () => {
    const res = await defaultKbHttpImpl({ url: `${baseUrl}/json`, method: 'GET', headers: { Host: 'kb-test.local:13000' } })
    expect(res.status).toBe(200)
    expect(res.transportError).toBeUndefined()
    expect(kbJson(res)).toMatchObject({ ok: true, host: 'kb-test.local:13000' })
    expect(firstHeaderValue(res.headers['x-custom'])).toBe('a, b')
    expect(allSetCookies(res.headers)).toEqual([])
  })

  it('二进制响应字节完整且 Set-Cookie / x-csrf-token 可读', async () => {
    const bin = await kbHttp(undefined, { url: `${baseUrl}/bin`, method: 'GET', headers: {} })
    expect(bin.status).toBe(200)
    expect(Array.from(bin.buffer)).toEqual([0x25, 0x50, 0x44, 0x46, 0x00, 0xff, 0xfe])
    expect(kbJson(bin)).toBeNull()
    expect(firstHeaderValue(bin.headers['content-type'])).toBe('application/pdf')

    const ck = await kbHttp(undefined, { url: `${baseUrl}/cookies`, method: 'GET', headers: {} })
    expect(allSetCookies(ck.headers)).toHaveLength(2)
    expect(firstHeaderValue(ck.headers['x-csrf-token'])).toBe('csrf-new')
  })

  it('非 JSON 文本、超时、网络不可达、非法 URL 与异常注入均安全回落 transportError', async () => {
    const text = await defaultKbHttpImpl({ url: `${baseUrl}/text`, method: 'GET', headers: {} })
    expect(text.status).toBe(400)
    expect(kbJson(text)).toBeNull()

    const nf = await kbHttp(undefined, { url: `${baseUrl}/none`, method: 'GET', headers: {} })
    expect(nf.status).toBe(404)
    expect(kbJson(nf)?.code).toBe('NOT_FOUND')

    const timeout = await defaultKbHttpImpl({ url: `${baseUrl}/slow`, method: 'GET', headers: {}, timeoutMs: 60 })
    expect(timeout.transportError).toBe(true)
    expect(timeout.status).toBe(503)

    const dead = await defaultKbHttpImpl({ url: 'http://127.0.0.1:1/unreachable', method: 'GET', headers: {}, timeoutMs: 500 })
    expect(dead.transportError).toBe(true)

    const badUrl = await defaultKbHttpImpl({ url: 'not-a-valid-url', method: 'GET', headers: {} })
    expect(badUrl.transportError).toBe(true)

    const throwingImpl: KbHttpImpl = async () => { throw new Error('boom') }
    const viaWrapper = await kbHttp(throwingImpl, { url: `${baseUrl}/json`, method: 'GET', headers: {} })
    expect(viaWrapper.transportError).toBe(true)
  })

  it('buildKbUpstreamUrl 拼接白名单参数与 newKbRequestId', () => {
    expect(buildKbUpstreamUrl('http://api:18101/', '/api/v1/public/knowledge/search', { query: 'a b', empty: '' })).toBe('http://api:18101/api/v1/public/knowledge/search?query=a+b')
    expect(buildKbUpstreamUrl('http://api:18101', 'x', {})).toBe('http://api:18101/x')
    expect(newKbRequestId()).toMatch(/^[0-9a-f-]{36}$/)
  })
})
