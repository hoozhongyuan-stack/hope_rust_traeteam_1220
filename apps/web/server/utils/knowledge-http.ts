// 模块 11 BFF 底层 HTTP 客户端：支持原始 Host authority、二进制附件响应、多 Set-Cookie 与 x-csrf-token 响应头读取
import http from 'node:http'
import https from 'node:https'

export interface KbHttpRequest {
  url: string
  method: string
  headers: Record<string, string>
  body?: string
  timeoutMs?: number
}

export interface KbHttpResponse {
  status: number
  headers: Record<string, string | string[] | undefined>
  buffer: Buffer
  transportError?: boolean
}

export type KbHttpImpl = (req: KbHttpRequest) => Promise<KbHttpResponse>

const MAX_BYTES = 16 * 1024 * 1024

export function firstHeaderValue(v: string | string[] | undefined): string {
  return Array.isArray(v) ? v[0] || '' : v || ''
}

export function allSetCookies(headers: Record<string, string | string[] | undefined>): string[] {
  const raw = headers['set-cookie'] ?? headers['Set-Cookie']
  if (Array.isArray(raw)) return raw
  if (typeof raw === 'string' && raw) return [raw]
  return []
}

export function kbJson(res: KbHttpResponse): Record<string, unknown> | null {
  try {
    const parsed = JSON.parse(res.buffer.toString('utf8'))
    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) return parsed as Record<string, unknown>
    return null
  } catch {
    return null
  }
}

export const defaultKbHttpImpl: KbHttpImpl = (req) => {
  return new Promise<KbHttpResponse>((resolve) => {
    let url: URL
    try {
      url = new URL(req.url)
    } catch {
      resolve({ status: 503, headers: {}, buffer: Buffer.alloc(0), transportError: true })
      return
    }
    const lib = url.protocol === 'https:' ? https : http
    const hdrs: Record<string, string> = { ...req.headers }
    if (!Object.keys(hdrs).some((k) => k.toLowerCase() === 'host')) hdrs.Host = url.host
    let settled = false
    const finish = (r: KbHttpResponse) => {
      if (settled) return
      settled = true
      resolve(r)
    }
    let clientReq: http.ClientRequest
    try {
      clientReq = lib.request(
        {
          protocol: url.protocol,
          hostname: url.hostname,
          port: url.port || undefined,
          path: url.pathname + url.search,
          method: req.method,
          headers: hdrs,
        },
        (res) => {
          const chunks: Buffer[] = []
          let size = 0
          res.on('data', (chunk: Buffer) => {
            size += chunk.length
            if (size > MAX_BYTES) {
              clientReq.destroy()
              finish({ status: 502, headers: {}, buffer: Buffer.alloc(0), transportError: true })
              return
            }
            chunks.push(chunk)
          })
          res.on('end', () => {
            finish({
              status: res.statusCode || 502,
              headers: res.headers as Record<string, string | string[] | undefined>,
              buffer: Buffer.concat(chunks),
            })
          })
          res.on('error', () => {
            finish({ status: 503, headers: {}, buffer: Buffer.alloc(0), transportError: true })
          })
        },
      )
    } catch {
      finish({ status: 503, headers: {}, buffer: Buffer.alloc(0), transportError: true })
      return
    }
    clientReq.setTimeout(req.timeoutMs ?? 8000, () => {
      clientReq.destroy(new Error('kb upstream timeout'))
    })
    clientReq.on('error', () => {
      finish({ status: 503, headers: {}, buffer: Buffer.alloc(0), transportError: true })
    })
    if (req.body !== undefined) clientReq.write(req.body)
    clientReq.end()
  })
}

export async function kbHttp(
  httpImpl: KbHttpImpl | undefined,
  req: KbHttpRequest,
): Promise<KbHttpResponse> {
  try {
    return await (httpImpl || defaultKbHttpImpl)(req)
  } catch {
    return { status: 503, headers: {}, buffer: Buffer.alloc(0), transportError: true }
  }
}

export function buildKbUpstreamUrl(apiBase: string, path: string, query?: Record<string, string>): string {
  const base = apiBase.replace(/\/+$/, '')
  const url = new URL(`${base}${path.startsWith('/') ? path : '/' + path}`)
  for (const [k, v] of Object.entries(query || {})) {
    if (v !== undefined && v !== '') url.searchParams.set(k, v)
  }
  return url.toString()
}

export function newKbRequestId(): string {
  return globalThis.crypto.randomUUID()
}
