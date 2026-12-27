import { describe, expect, it, vi } from 'vitest'
import {
  createPublicKbFeedback,
  downloadPublicKbAttachment,
  readPublicKb,
  searchPublicKb,
  validateKbFeedbackBody,
} from '../../server/utils/knowledge-public'
import type { KbHttpImpl, KbHttpRequest, KbHttpResponse } from '../../server/utils/knowledge-http'

const REV = '11111111-1111-4111-8111-111111111111'
const FILE = '22222222-2222-4222-8222-222222222222'
const USAGE = '33333333-3333-4333-8333-333333333333'
const FB = '44444444-4444-4444-8444-444444444444'

function jsonRes(status: number, body: unknown, headers: Record<string, string | string[] | undefined> = {}): KbHttpResponse {
  return { status, headers, buffer: Buffer.from(JSON.stringify(body)) }
}

function captureHttp(handler: (req: KbHttpRequest) => KbHttpResponse) {
  const calls: KbHttpRequest[] = []
  const impl: KbHttpImpl = async (req) => {
    calls.push(req)
    return handler(req)
  }
  return { calls, impl }
}

describe('API-11-012 公开检索 BFF', () => {
  it('白名单查询透传 + Host(含端口) 透传 + 仅 hope_visitor Cookie 不带 hope_session + 无 total', async () => {
    const { calls, impl } = captureHttp(() => jsonRes(200, {
      code: 'OK',
      data: { items: [{ revision_id: REV, title: '部署手册', snippet: '安装步骤', internal_note: '秘密' }] },
      page: { has_more: true, next_cursor: 'cur-2', total: null },
    }))
    const res = await searchPublicKb('http://api:18101', {
      authority: 'kb-test.local:13000',
      rawQuery: { query: ' 部署 ', space_id: 'should-drop', site_id: 'drop', product_id: FILE, limit: '20' },
      cookie: 'hope_visitor=vis123; hope_session=secret_session',
      httpImpl: impl,
    })
    expect(res.status).toBe(200)
    expect(calls).toHaveLength(1)
    const u = new URL(calls[0]!.url)
    expect(u.searchParams.get('query')).toBe('部署')
    expect(u.searchParams.get('product_id')).toBe(FILE)
    expect(u.searchParams.get('space_id')).toBeNull()
    expect(u.searchParams.get('site_id')).toBeNull()
    expect(calls[0]!.headers.Host).toBe('kb-test.local:13000')
    expect(calls[0]!.headers.Cookie).toBe('hope_visitor=vis123')
    expect(res.body.page).toEqual({ has_more: true, next_cursor: 'cur-2' })
    expect((res.body.data as { items: unknown[] }).items[0]).toEqual({ revision_id: REV, title: '部署手册', snippet: '安装步骤' })
  })

  it('兼容 page 嵌在 data 内、缺 page、无 hope_visitor 不带 Cookie', async () => {
    const { calls, impl } = captureHttp(() => jsonRes(200, { code: 'OK', data: { items: [], page: { has_more: true, next_cursor: 'c1' } } }))
    const r1 = await searchPublicKb('http://api:18101', { authority: 'a.local', rawQuery: { query: 'x' }, cookie: 'hope_session=s1', httpImpl: impl })
    expect(r1.body.page).toEqual({ has_more: true, next_cursor: 'c1' })
    expect(calls[0]!.headers.Cookie).toBeUndefined()

    const r2 = await searchPublicKb('http://api:18101', {
      authority: 'a.local',
      rawQuery: { query: 'x' },
      httpImpl: async () => jsonRes(200, { code: 'OK', data: { items: [] } }),
    })
    expect(r2.body.page).toEqual({ has_more: false, next_cursor: null })
  })

  it('本地拦截空关键词、超长关键词、非法 UUID、非法 limit 且不调用后端', async () => {
    const { calls, impl } = captureHttp(() => jsonRes(200, { code: 'OK', data: { items: [] } }))
    for (const q of [{ query: '   ' }, { query: '😀'.repeat(121) }, { query: 'ok', product_id: 'bad' }, { query: 'ok', release_id: 'bad' }, { query: 'ok', limit: '999' }]) {
      const r = await searchPublicKb('http://api:18101', { authority: 'a.local', rawQuery: q, httpImpl: impl })
      expect(r.status).toBe(422)
    }
    expect(calls).toHaveLength(0)
  })

  it('透传后端 422 错误码与字段错误，传输失败映射 503', async () => {
    const { impl } = captureHttp(() => jsonRes(422, { code: '11_012_CURSOR', message: '游标无效', errors: [{ field: 'cursor', message: 'bad' }] }))
    const r = await searchPublicKb('http://api:18101', { authority: 'a.local', rawQuery: { query: 'ok', cursor: 'bad' }, httpImpl: impl })
    expect(r.status).toBe(422)
    expect(r.body.code).toBe('11_012_CURSOR')
    expect(r.body.data).toBeNull()
    expect(Array.isArray(r.body.errors)).toBe(true)

    const r503 = await searchPublicKb('http://api:18101', { authority: 'a.local', rawQuery: { query: 'ok' }, httpImpl: async () => ({ status: 503, headers: {}, buffer: Buffer.alloc(0), transportError: true }) })
    expect(r503.status).toBe(503)
    expect(r503.body.code).toBe('UPSTREAM_UNAVAILABLE')

    const r403 = await searchPublicKb('http://api:18101', { authority: 'unregistered.local', rawQuery: { query: 'ok' }, httpImpl: async () => jsonRes(403, { code: 'ORIGIN_FORBIDDEN', message: 'origin forbidden' }) })
    expect(r403.status).toBe(403)
    expect(r403.body.code).toBe('ORIGIN_FORBIDDEN')
  })
})

describe('API-11-013 公开正文 BFF', () => {
  it('非 UUID 本地拦截，正文白名单投影与 usage_id null 保留', async () => {
    const { calls, impl } = captureHttp(() => jsonRes(200, {
      code: 'OK',
      data: { title: '标题', body: '<p>净化后</p>', attachments: [{ attachment_id: 'at1', file_id: FILE, name: '附件.pdf', byte_size: 120, binding_id: null, downloadable: true, object_key: 'oss/private/key' }], usage_id: null, revision_id: REV, entry_id: 'entry-secret' },
    }))
    const bad = await readPublicKb('http://api:18101', { authority: 'a.local', revisionId: 'bad', httpImpl: impl })
    expect(bad.status).toBe(422)
    expect(calls).toHaveLength(0)

    const r = await readPublicKb('http://api:18101', { authority: 'a.local:13000', revisionId: REV, httpImpl: impl })
    expect(r.status).toBe(200)
    const d = r.body.data as Record<string, unknown>
    expect(d.usage_id).toBeNull()
    expect(d).not.toHaveProperty('entry_id')
    expect(JSON.stringify(r.body)).not.toContain('oss/private/key')
    expect(calls[0]!.headers.Host).toBe('a.local:13000')
  })

  it('422 11_013_KB_UNAVAILABLE 原样透传且 data 为 null', async () => {
    const r = await readPublicKb('http://api:18101', {
      authority: 'a.local',
      revisionId: REV,
      httpImpl: async () => jsonRes(422, { code: '11_013_KB_UNAVAILABLE', message: '不可查看', data: { title: '不应泄露' } }),
    })
    expect(r.status).toBe(422)
    expect(r.body.code).toBe('11_013_KB_UNAVAILABLE')
    expect(r.body.data).toBeNull()
  })
})

describe('API-11-014 公开反馈 BFF', () => {
  it('字段校验全覆盖：非法对象、缺 usage_id、helpful 非布尔、detail 非文本或超 1000 码点', () => {
    expect(validateKbFeedbackBody(null).ok).toBe(false)
    expect(validateKbFeedbackBody([]).ok).toBe(false)
    expect(validateKbFeedbackBody({ usage_id: 'bad', helpful: true }).ok).toBe(false)
    expect(validateKbFeedbackBody({ usage_id: USAGE, helpful: 'true' }).ok).toBe(false)
    expect(validateKbFeedbackBody({ usage_id: USAGE, helpful: true, detail: 123 }).ok).toBe(false)
    expect(validateKbFeedbackBody({ usage_id: USAGE, helpful: true, detail: '😀'.repeat(1001) }).ok).toBe(false)
    const ok = validateKbFeedbackBody({ usage_id: USAGE, helpful: true, detail: '   ' })
    expect(ok.ok && ok.body).toEqual({ usage_id: USAGE, helpful: true })
  })

  it('Body 仅含 usage_id/helpful/detail，忽略调用方夹带 revision_id/state；Origin 与 Cookie 边界正确', async () => {
    const { calls, impl } = captureHttp(() => jsonRes(200, { code: 'OK', data: { feedback_id: FB } }))
    const r = await createPublicKbFeedback('http://api:18101', {
      authority: 'kb-test.local:13000',
      proto: 'http',
      cookie: 'hope_session=staff_session; hope_visitor=v-1',
      idempotencyKey: 'idem-custom-1',
      requestId: 'req-custom-1',
      body: { usage_id: USAGE, helpful: false, detail: '  有错别字  ', revision_id: REV, state: 'closed' },
      httpImpl: impl,
    })
    expect(r.status).toBe(200)
    expect(r.body.data).toEqual({ feedback_id: FB })
    const sent = calls[0]!
    expect(JSON.parse(sent.body!)).toEqual({ usage_id: USAGE, helpful: false, detail: '有错别字' })
    expect(sent.headers.Origin).toBe('http://kb-test.local:13000')
    expect(sent.headers['Idempotency-Key']).toBe('idem-custom-1')
    expect(sent.headers['X-Request-ID']).toBe('req-custom-1')
    expect(sent.headers.Cookie).toBe('hope_visitor=v-1')
    expect(sent.headers['X-CSRF-Token']).toBeUndefined()

    // 有浏览器 Origin 与 Referer 时优先使用浏览器值
    await createPublicKbFeedback('http://api:18101', {
      authority: 'kb-test.local:13000',
      originHeader: 'http://kb-test.local:13000',
      refererHeader: 'http://kb-test.local:13000/help/revisions/' + REV,
      body: { usage_id: USAGE, helpful: true },
      httpImpl: impl,
    })
    expect(calls[1]!.headers.Referer).toContain('/help/revisions/')
    expect(calls[1]!.headers.Cookie).toBeUndefined()
    expect(calls[1]!.headers['Idempotency-Key']).toBeTruthy()

    const badBody = await createPublicKbFeedback('http://api:18101', { authority: 'a.local', body: { helpful: true }, httpImpl: impl })
    expect(badBody.status).toBe(422)

    const scopeErr = await createPublicKbFeedback('http://api:18101', {
      authority: 'a.local',
      body: { usage_id: USAGE, helpful: true },
      httpImpl: async () => jsonRes(422, { code: '11_014_USAGE_SCOPE', message: 'usage 越权' }),
    })
    expect(scopeErr.status).toBe(422)
    expect(scopeErr.body.code).toBe('11_014_USAGE_SCOPE')

    const netErr = await createPublicKbFeedback('http://api:18101', {
      authority: 'a.local',
      body: { usage_id: USAGE, helpful: true },
      httpImpl: async () => { throw new Error('offline') },
    })
    expect(netErr.status).toBe(503)
  })
})

describe('API-11-070 公开附件流式下载 BFF', () => {
  it('二进制字节原样透传不损坏，头透传 Content-Type/Disposition/no-store，无 302 无 object_key', async () => {
    const raw = Buffer.from([0x25, 0x50, 0x44, 0x46, 0x00, 0xff, 0x01])
    const { calls, impl } = captureHttp(() => ({
      status: 200,
      headers: { 'content-type': 'application/pdf', 'content-disposition': "attachment; filename*=UTF-8''spec.pdf", 'content-length': String(raw.length), location: 'https://oss.example.com/secret' },
      buffer: raw,
    }))
    const r = await downloadPublicKbAttachment('http://api:18101', { authority: 'kb-test.local:13000', revisionId: REV, fileId: FILE, cookie: 'hope_session=x; hope_visitor=v9', httpImpl: impl })
    expect(r.status).toBe(200)
    expect(r.buffer?.equals(raw)).toBe(true)
    expect(r.headers['Content-Type']).toBe('application/pdf')
    expect(r.headers['Content-Disposition']).toContain('spec.pdf')
    expect(r.headers['Cache-Control']).toBe('no-store')
    expect(r.headers['X-Content-Type-Options']).toBe('nosniff')
    expect(r.headers.location).toBeUndefined()
    expect(calls[0]!.headers.Cookie).toBe('hope_visitor=v9')
    expect(new URL(calls[0]!.url).searchParams.get('file_id')).toBe(FILE)
    expect(new URL(calls[0]!.url).searchParams.get('binding_id')).toBeNull()

    // 206 Range 透传
    const r206 = await downloadPublicKbAttachment('http://api:18101', {
      authority: 'kb-test.local',
      revisionId: REV,
      fileId: FILE,
      rangeHeader: 'bytes=0-99',
      httpImpl: async (_req) => ({ status: 206, headers: { 'content-type': 'application/pdf', 'content-range': 'bytes 0-99/200' }, buffer: raw }),
    })
    expect(r206.status).toBe(206)
    expect(r206.headers['Content-Range']).toBe('bytes 0-99/200')
  })

  it('404 11_070_FILE_HIDDEN、429 11_070_DOWNLOAD_LIMIT（有/无 Retry-After）与 503 处理', async () => {
    const badId = await downloadPublicKbAttachment('http://api:18101', { authority: 'a', revisionId: 'bad', fileId: FILE })
    expect(badId.status).toBe(404)
    expect(badId.body?.code).toBe('11_070_FILE_HIDDEN')

    const r404 = await downloadPublicKbAttachment('http://api:18101', { authority: 'a', revisionId: REV, fileId: FILE, httpImpl: async () => jsonRes(404, { code: '11_070_FILE_HIDDEN', message: '不可下载' }) })
    expect(r404.status).toBe(404)
    expect(r404.body?.code).toBe('11_070_FILE_HIDDEN')
    expect(r404.buffer).toBeUndefined()

    const r429 = await downloadPublicKbAttachment('http://api:18101', { authority: 'a', revisionId: REV, fileId: FILE, httpImpl: async () => jsonRes(429, { code: '11_070_DOWNLOAD_LIMIT', message: '限频' }, { 'retry-after': '30' }) })
    expect(r429.status).toBe(429)
    expect(r429.headers['Retry-After']).toBe('30')

    const r429NoHdr = await downloadPublicKbAttachment('http://api:18101', { authority: 'a', revisionId: REV, fileId: FILE, httpImpl: async () => jsonRes(429, { code: '11_070_DOWNLOAD_LIMIT', message: '限频' }) })
    expect(r429NoHdr.headers['Retry-After']).toBeUndefined()

    const r503 = await downloadPublicKbAttachment('http://api:18101', { authority: 'a', revisionId: REV, fileId: FILE, httpImpl: async () => ({ status: 0, headers: {}, buffer: Buffer.alloc(0), transportError: true }) })
    expect(r503.status).toBe(503)
  })
})

void vi
