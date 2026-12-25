import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ApiClientError, configureHttpSession } from '@/lib/http'
import { ctApi, getCt, listCt, versionOf } from '@/lib/apiB3'

const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'

interface Captured {
  url: string
  method: string
  headers: Record<string, string>
  body?: string
}

let captured: Captured[] = []
let nextResponse: { status: number; body: unknown; etag?: string } = { status: 200, body: { code: 'OK', data: {} } }

function mockFetch() {
  return vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const headers: Record<string, string> = {}
    const raw = (init?.headers || {}) as Record<string, string>
    for (const [k, v] of Object.entries(raw)) headers[k.toLowerCase()] = v
    captured.push({ url: String(input), method: String(init?.method || 'GET'), headers, body: init?.body as string | undefined })
    const respHeaders = new Headers({ 'content-type': 'application/json' })
    if (nextResponse.etag) respHeaders.set('etag', nextResponse.etag)
    const text = JSON.stringify(nextResponse.body)
    return {
      ok: nextResponse.status >= 200 && nextResponse.status < 300,
      status: nextResponse.status,
      headers: respHeaders,
      text: async () => text,
    } as unknown as Response
  })
}

beforeEach(() => {
  captured = []
  nextResponse = { status: 200, body: { code: 'OK', data: {} } }
  vi.stubGlobal('fetch', mockFetch())
  configureHttpSession({
    getCsrfToken: () => 'csrf-memory-token',
    onUnauthorized: () => {},
    onCsrfFailed: () => {},
  })
})

afterEach(() => {
  configureHttpSession(null)
  vi.unstubAllGlobals()
})

describe('apiB3 契约对接', () => {
  it('versionOf 从对象取 row_version；缺失按 428 VERSION_REQUIRED 拒绝', () => {
    expect(versionOf({ row_version: 5 })).toBe(5)
    try {
      versionOf({})
      throw new Error('should throw')
    } catch (err) {
      expect(err).toBeInstanceOf(ApiClientError)
      expect((err as ApiClientError).status).toBe(428)
      expect((err as ApiClientError).code).toBe('VERSION_REQUIRED')
    }
    expect(() => versionOf(null)).toThrow()
    expect(() => versionOf({ row_version: 0 })).toThrow()
    expect(() => versionOf({ row_version: 1.5 })).toThrow()
  })

  it('listCt 走通用记录列表并带白名单筛选与游标', async () => {
    nextResponse = {
      status: 200,
      body: {
        code: 'OK',
        data: { items: [{ id: U1, title: '合同一' }, 'bad-item'] },
        page: { has_more: true, next_cursor: 'c:1:abc' },
      },
    }
    const res = await listCt('ct-contract', { entity_id: U1, sign_state: 'signed', limit: 20, cursor: 'c:0:x' })
    expect(res.items).toHaveLength(1)
    expect(res.items[0]?.title).toBe('合同一')
    expect(res.hasMore).toBe(true)
    expect(res.nextCursor).toBe('c:1:abc')
    const call = captured[0]
    expect(call?.method).toBe('GET')
    expect(call?.url).toContain('/api/v1/staff/records/ct-contract?')
    expect(call?.url).toContain(`entity_id=${U1}`)
    expect(call?.url).toContain('sign_state=signed')
    expect(call?.url).toContain('limit=20')
    expect(call?.url).toContain('cursor=c%3A0%3Ax')
    expect(call?.headers['x-csrf-token']).toBe('csrf-memory-token')
  })

  it('listCt 无分页时返回空游标', async () => {
    nextResponse = { status: 200, body: { code: 'OK', data: { items: [] } } }
    const res = await listCt('ct-template')
    expect(res).toEqual({ items: [], hasMore: false, nextCursor: null })
  })

  it('getCt 读取详情（404 抛出 ApiClientError）', async () => {
    nextResponse = { status: 200, body: { code: 'OK', data: { id: U1, row_version: 2 } } }
    const row = await getCt('ct-contract', U1)
    expect(row.row_version).toBe(2)
    expect(captured[0]?.url).toBe(`/api/v1/staff/records/ct-contract/${U1}`)

    nextResponse = { status: 404, body: { code: '03_048_HIDDEN', message: '记录不存在或不可见' } }
    await expect(getCt('ct-contract', U2)).rejects.toMatchObject({ status: 404, code: '03_048_HIDDEN' })
  })

  it('模板/合同/版本/签署/依据/变更/开放/复核/主档 PATCH 全部携带幂等键、If-Match 与内存 CSRF', async () => {
    const version = 3
    await ctApi.createTemplate({ entity_id: U1, code: 'T1', kind: 'k', name: 'n', source_id: U2, clauses: [{ no: 1, content: 'c', variables: [] }] })
    await ctApi.createContract({ entity_id: U1, customer_id: U2, title: 't', kind: 'k', source: 's' })
    await ctApi.createVersion(U1, { parties: {} }, version)
    await ctApi.registerSignature(U2, { side: '甲方' }, version)
    await ctApi.verifyEvidence(U2, { condition_key: 'signed' }, version)
    await ctApi.createChange(U2, { kind: '减免' }, version)
    await ctApi.createDisclosure(U2, { member_id: U1, scope: ['body'] }, version)
    await ctApi.checkSignature(U1, { decision: 'approve' }, version)
    await ctApi.patchContract(U1, { title: '新标题', undef: undefined }, version)
    await ctApi.transition('ct-contract', U1, 'sm0302-2-a01', { reason: '待生效' }, version)

    expect(captured.map((c) => `${c.method} ${c.url.replace(/^https?:\/\/[^/]+/, '')}`)).toEqual([
      'POST /api/v1/staff/contract-templates',
      'POST /api/v1/staff/contracts',
      `POST /api/v1/staff/contracts/${U1}/versions`,
      `POST /api/v1/staff/contract-versions/${U2}/signatures`,
      `POST /api/v1/staff/contract-versions/${U2}/evidence`,
      `POST /api/v1/staff/contract-versions/${U2}/changes`,
      `POST /api/v1/staff/contract-versions/${U2}/disclosures`,
      `POST /api/v1/staff/signatures/${U1}/checks`,
      `PATCH /api/v1/staff/records/ct-contract/${U1}`,
      `POST /api/v1/staff/actions/ct-contract/${U1}/sm0302-2-a01`,
    ])
    for (const c of captured) {
      expect(c.headers['idempotency-key'], c.url).toBeTruthy()
      expect(c.headers['x-csrf-token']).toBe('csrf-memory-token')
      expect(c.headers['if-match'], c.url).toBeTruthy()
      expect(c.headers['x-request-id']).toHaveLength(36)
    }
    expect(captured[0]?.headers['if-match']).toBe('"1"')
    expect(captured[2]?.headers['if-match']).toBe('"3"')
    expect(captured[9]?.headers['if-match']).toBe('"3"')
    expect(JSON.parse(captured[8]?.body || '{}')).toEqual({ title: '新标题' })
    expect(JSON.parse(captured[9]?.body || '{}')).toEqual({ reason: '待生效' })
    expect(captured[8]?.headers['content-type']).toBe('application/json')
  })

  it('读接口族（签署/事件/变更/成员/开放/待办/依据）路径与筛选参数正确', async () => {
    nextResponse = { status: 200, body: { code: 'OK', data: { items: [] } } }
    await ctApi.listTemplates({ active: 'true' })
    await ctApi.getTemplate(U1)
    await ctApi.listContracts({ customer_id: U2 })
    await ctApi.getContract(U1)
    await ctApi.listVersions({ contract_id: U1 })
    await ctApi.getVersion(U2)
    await ctApi.listLines({ version_id: U2 })
    await ctApi.getLine(U1)
    await ctApi.listQuoteUses({ line_id: U1 })
    await ctApi.getQuoteUse(U1)
    await ctApi.listSigns({ version_id: U2 })
    await ctApi.getSign(U1)
    await ctApi.listEvents({ version_id: U2 })
    await ctApi.getEvent(U1)
    await ctApi.listChanges({ old_id: U2 })
    await ctApi.getChange(U1)
    await ctApi.listMembers({ contract_id: U1 })
    await ctApi.getMember(U1)
    await ctApi.listDisclosures({ version_id: U2 })
    await ctApi.getDisclosure(U1)
    await ctApi.listJobs({ line_id: U1 })
    await ctApi.getJob(U1)
    await ctApi.listBasis({ version_id: U2 })
    await ctApi.getBasis(U1)
    expect(captured).toHaveLength(24)
    expect(captured[0]?.url).toContain('/staff/records/ct-template?active=true')
    expect(captured[2]?.url).toContain(`/staff/records/ct-contract?customer_id=${U2}`)
    expect(captured[8]?.url).toContain(`/staff/records/ct-quote-use?line_id=${U1}`)
    expect(captured[15]?.url).toBe(`/api/v1/staff/records/ct-change/${U1}`)
    expect(captured[23]?.url).toBe(`/api/v1/staff/records/ct-effect-basis/${U1}`)
  })

  it('服务端 412/422 错误真实透传（供 412 双栏对照与 422 状态刷新使用）', async () => {
    nextResponse = { status: 412, body: { code: 'STALE_VERSION', message: '原版本已变化' }, etag: '4' }
    await expect(ctApi.transition('ct-contract', U1, 'sm0302-2-a03', { reason: '生效' }, 2)).rejects.toMatchObject({
      status: 412,
      code: 'STALE_VERSION',
      etag: '"4"',
    })
    nextResponse = { status: 422, body: { code: '03_020_STATE', message: '当前效力状态无适用边' } }
    await expect(ctApi.transition('ct-contract', U1, 'sm0302-2-a04', { reason: '终止' }, 2)).rejects.toMatchObject({
      status: 422,
      code: '03_020_STATE',
    })
  })
})
