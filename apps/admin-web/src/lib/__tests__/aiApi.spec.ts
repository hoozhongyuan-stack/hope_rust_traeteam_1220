import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ApiClientError, configureHttpSession } from '../http'
import { AiLocalValidationError } from '../aiRules'

const apiRequestMock = vi.fn()
const fetchMock = vi.fn()

vi.mock('../http', async (importOriginal) => {
  const orig = await importOriginal<typeof import('../http')>()
  return {
    ...orig,
    apiRequest: (...args: unknown[]) => apiRequestMock(...args),
  }
})

import {
  actionBody,
  acceptAiHandoff,
  aiIdempotency,
  claimConversationVia047,
  closeAiAgent,
  closeAiChannel,
  closeFeedback049,
  confirmAiOperation,
  convertPortalToTicket,
  createAiAgent,
  createAiChannel,
  createAiEgress,
  createAiModel,
  createAiQuota,
  createAiTool,
  createAiVersion,
  createContextConversation,
  createPublicConversation,
  createPublicInquiry,
  createStaffConversation,
  disableAiModel,
  disableAiTool,
  disableAiVersion,
  enableAiModel,
  enableAiTool,
  feedbackPublic,
  feedbackStaff,
  getAiAgent,
  getAiCall,
  getAiChannel,
  getAiCitation,
  getAiConversation,
  getAiEgress,
  getAiFeedback,
  getAiHandoff,
  getAiKnowledge,
  getAiMessage,
  getAiModel,
  getAiOperation,
  getAiOperationItem,
  getAiQuota,
  getAiQuotaHold,
  getAiRecord,
  getAiTool,
  getAiToolScope,
  getAiVersion,
  getHandoffQueue,
  getMyOperationDetail,
  getMyOperations,
  getPublicConversationDetail,
  getQuotaWarnings,
  getStaffConversationDetail,
  listAiAgents,
  listAiCalls,
  listAiChannels,
  listAiCitations,
  listAiConversations,
  listAiEgress,
  listAiFeedback,
  listAiHandoffs,
  listAiKnowledge,
  listAiMessages,
  listAiModels,
  listAiOperationItems,
  listAiOperations,
  listAiQuotaHolds,
  listAiQuotas,
  listAiRecords,
  listAiToolScopes,
  listAiTools,
  listAiVersions,
  listCitationsByMessage,
  listConnections,
  openAiAgent,
  openAiChannel,
  postStaffAction,
  previewAiOperation,
  publishAiVersion,
  readPublicMessages,
  readStaffMessages,
  requestPublicHandoff,
  resetPublicCsrfCache,
  retryAiOperation,
  returnConversationToBot,
  reviewAiVersion,
  revokeAiEgress,
  sendPublicMessage,
  sendStaffMessage,
  staffReply,
  streamPublicEvents,
  streamSseUrl,
  streamStaffEvents,
  trialAiVersion,
  withdrawAiVersion,
  renameAiAgent,
  type AiRow,
} from '../apiAi'

const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'
const U3 = '33333333-3333-4333-8333-333333333333'

function jsonRes(body: unknown, status = 200, headers: Record<string, string> = {}): Response {
  return new Response(typeof body === 'string' ? body : JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json', ...headers },
  })
}

function publicOk(data: unknown = { ok: true }, headers: Record<string, string> = {}): Response {
  return jsonRes({ request_id: 'r-ok', code: 'OK', status: 'success', data }, 200, headers)
}

function sseStreamResponse(chunks: Array<string | Uint8Array>, status = 200, headers: Record<string, string> = {}): Response {
  const encoder = new TextEncoder()
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      for (const c of chunks) controller.enqueue(typeof c === 'string' ? encoder.encode(c) : c)
      controller.close()
    },
  })
  return new Response(body, { status, headers: { 'Content-Type': 'text/event-stream', ...headers } })
}

beforeEach(() => {
  apiRequestMock.mockReset()
  apiRequestMock.mockResolvedValue({ data: { id: U1 }, etagVersion: 2, requestId: 'req-def' })
  fetchMock.mockReset()
  vi.stubGlobal('fetch', fetchMock)
  aiIdempotency.reset()
  resetPublicCsrfCache()
  configureHttpSession(null)
})

afterEach(() => {
  vi.unstubAllGlobals()
  configureHttpSession(null)
})

describe('API-12-061 / API-12-050～085 引用追踪白名单与 18 组记录查询', () => {
  it('API-12-061 / CT-13 listCitationsByMessage 只传 message_id、limit:100 与白名单 cursor', async () => {
    apiRequestMock.mockResolvedValueOnce({ data: { items: [{ id: 'cit-1' }] }, page: { has_more: true, next_cursor: 'nc' } })
    const res = await listCitationsByMessage(U1, 'cur-1')
    expect(apiRequestMock).toHaveBeenCalledTimes(1)
    const [method, path, opts] = apiRequestMock.mock.calls[0] as [string, string, { query: Record<string, unknown> }]
    expect(method).toBe('GET')
    expect(path).toBe('/api/v1/staff/records/ai-citation')
    expect(opts.query).toEqual({ message_id: U1, cursor: 'cur-1', limit: 100 })
    expect(Object.keys(opts.query).sort()).toEqual(['cursor', 'limit', 'message_id'])
    expect(res).toMatchObject({ items: [{ id: 'cit-1' }], hasMore: true, nextCursor: 'nc' })

    await listCitationsByMessage(` ${U1} `)
    expect(apiRequestMock.mock.calls[1]?.[2]).toEqual({ query: { message_id: U1, limit: 100 } })
    await listCitationsByMessage(U1, '')
    expect(apiRequestMock.mock.calls[2]?.[2].query).toEqual({ message_id: U1, limit: 100 })
    await listCitationsByMessage(U1, null)
    expect(apiRequestMock.mock.calls[3]?.[2].query).toEqual({ message_id: U1, limit: 100 })

    apiRequestMock.mockClear()
    expect(() => listCitationsByMessage('not-uuid')).toThrow(AiLocalValidationError)
    expect(apiRequestMock).not.toHaveBeenCalled()
  })

  it('API-12-059～067 listAiRecords 仅下推 safeServerParams 与合法分页，兼容多种响应形状', async () => {
    apiRequestMock.mockResolvedValueOnce({
      data: { items: [{ id: U1 }] }, page: { has_more: true, next_cursor: 'n1', total: 5 }, etagVersion: 4, requestId: 'lr',
    })
    const r = await listAiRecords('ai-citation', { message_id: U1, call_id: 'c1', title: '禁止下推', limit: 20, cursor: 'cur' })
    expect(apiRequestMock.mock.calls[0]).toEqual(['GET', '/api/v1/staff/records/ai-citation', {
      query: { call_id: 'c1', message_id: U1, cursor: 'cur', limit: 20 },
    }])
    expect(r).toEqual({ items: [{ id: U1 }], hasMore: true, nextCursor: 'n1', total: 5, etagVersion: 4, requestId: 'lr' })

    apiRequestMock.mockResolvedValueOnce({ data: [{ id: U2 }], page: { has_more: true, next_cursor: null, total: null } })
    const arr = await listAiRecords('ai-agent', {})
    expect(arr.items).toEqual([{ id: U2 }])
    expect(arr.total).toBeUndefined()
    expect(arr.nextCursor).toBeNull()

    apiRequestMock.mockResolvedValueOnce({ data: null })
    expect((await listAiRecords('ai-agent')).items).toEqual([])
    expect(apiRequestMock.mock.calls.at(-1)?.[2].query).toEqual({ limit: 50 })

    await expect(listAiRecords('not-registered')).rejects.toThrow('未登记的 AI 记录资源')
  })

  it('API-12-050～067 全部 18 个列表便捷函数路由到对应 resource', async () => {
    const wrappers: Array<[string, (q?: Record<string, unknown>) => Promise<unknown>]> = [
      ['ai-agent', listAiAgents], ['ai-model', listAiModels], ['ai-version', listAiVersions], ['ai-channel', listAiChannels],
      ['ai-knowledge', listAiKnowledge], ['ai-egress', listAiEgress], ['ai-tool', listAiTools], ['ai-tool-scope', listAiToolScopes],
      ['ai-conversation', listAiConversations], ['ai-message', listAiMessages], ['ai-call', listAiCalls], ['ai-citation', listAiCitations],
      ['ai-operation', listAiOperations], ['ai-operation-item', listAiOperationItems], ['ai-quota', listAiQuotas],
      ['ai-quota-hold', listAiQuotaHolds], ['ai-handoff', listAiHandoffs], ['ai-feedback', listAiFeedback],
    ]
    expect(wrappers).toHaveLength(18)
    for (const [resource, fn] of wrappers) {
      apiRequestMock.mockClear()
      await fn({ limit: 10 })
      expect(apiRequestMock.mock.calls[0]?.[1]).toBe(`/api/v1/staff/records/${resource}`)
    }
  })

  it('API-12-068～085 getAiRecord 与全部 18 个详情便捷函数路径、UUID 校验与响应解包', async () => {
    apiRequestMock.mockResolvedValueOnce({ data: { id: U1 }, etagVersion: 3, requestId: 'g1' })
    const d = await getAiRecord('ai-model', ` ${U1} `)
    expect(apiRequestMock.mock.calls[0]).toEqual(['GET', `/api/v1/staff/records/ai-model/${U1}`])
    expect(d).toEqual({ row: { id: U1 }, etagVersion: 3, requestId: 'g1' })

    await expect(getAiRecord('bad-res', U1)).rejects.toThrow('未登记')
    await expect(getAiRecord('ai-model', 'bad-uuid')).rejects.toThrow('模型配置标识须为有效 UUID')

    const wrappers: Array<[string, (id: string) => Promise<unknown>]> = [
      ['ai-agent', getAiAgent], ['ai-model', getAiModel], ['ai-version', getAiVersion], ['ai-channel', getAiChannel],
      ['ai-knowledge', getAiKnowledge], ['ai-egress', getAiEgress], ['ai-tool', getAiTool], ['ai-tool-scope', getAiToolScope],
      ['ai-conversation', getAiConversation], ['ai-message', getAiMessage], ['ai-call', getAiCall], ['ai-citation', getAiCitation],
      ['ai-operation', getAiOperation], ['ai-operation-item', getAiOperationItem], ['ai-quota', getAiQuota],
      ['ai-quota-hold', getAiQuotaHold], ['ai-handoff', getAiHandoff], ['ai-feedback', getAiFeedback],
    ]
    expect(wrappers).toHaveLength(18)
    for (const [resource, fn] of wrappers) {
      apiRequestMock.mockClear()
      const out = await fn(U2) as { row: AiRow }
      expect(apiRequestMock.mock.calls[0]).toEqual(['GET', `/api/v1/staff/records/${resource}/${U2}`])
      expect(out.row.id).toBe(U1)
    }
  })
})

describe('API-12-007/008/009 预览、本人确认与失败项重试网络契约', () => {
  it('API-12-008 confirmAiOperation(id, false, 3) 发送 { confirmed:false }、version:3 与 confirm 路径', async () => {
    await confirmAiOperation(U1, false, 3)
    expect(apiRequestMock).toHaveBeenCalledTimes(1)
    const [method, path, opts] = apiRequestMock.mock.calls[0] as [string, string, Record<string, unknown>]
    expect(method).toBe('POST')
    expect(path).toBe(`/api/v1/staff/ai/operations/${U1}/confirm`)
    expect(opts.body).toEqual({ confirmed: false })
    expect(opts.version).toBe(3)
    expect(opts.idempotencyScope).toBe(`api.12.008:confirm:${U1}`)
    expect(typeof opts.idempotencyKey).toBe('string')

    await confirmAiOperation(U1, true, '4')
    expect(apiRequestMock.mock.calls[1]?.[2]).toMatchObject({ body: { confirmed: true }, version: 4 })
    // 非严格 true 的值一律转 false
    await confirmAiOperation(U1, 1 as unknown as boolean, 3)
    expect(apiRequestMock.mock.calls[2]?.[2].body).toEqual({ confirmed: false })
  })

  it('API-12-008 confirmAiOperation 版本缺失/0/null 或非法 UUID 同步抛 AiLocalValidationError 且不发请求', () => {
    for (const badVer of [0, -1, null, undefined, '', 'abc']) {
      expect(() => confirmAiOperation(U1, true, badVer as number)).toThrow(AiLocalValidationError)
    }
    expect(() => confirmAiOperation('bad-uuid', true, 3)).toThrow(AiLocalValidationError)
    expect(apiRequestMock).not.toHaveBeenCalled()
  })

  it('API-12-007 previewAiOperation 仅发送 call_id / tool_id / input 三字段，不泄漏额外字段', async () => {
    await previewAiOperation({
      call_id: 'call-1', tool_id: U2, input: { text: 'hi' },
      staff_id: U3, confirmed: true, extra: 'secret',
    } as never)
    expect(apiRequestMock).toHaveBeenCalledTimes(1)
    const [method, path, opts] = apiRequestMock.mock.calls[0] as [string, string, { body: AiRow }]
    expect(method).toBe('POST')
    expect(path).toBe('/api/v1/staff/ai/operation-previews')
    expect(opts.body).toEqual({ call_id: 'call-1', tool_id: U2, input: { text: 'hi' } })
    expect(Object.keys(opts.body).sort()).toEqual(['call_id', 'input', 'tool_id'])
  })

  it('API-12-009 retryAiOperation item_ids 必填非空（空/null/undefined 本地拒绝不发请求），非空列表去重传 item_ids，缺失版本本地拒绝', async () => {
    await retryAiOperation(U1, [U2, U3], 3)
    expect(apiRequestMock.mock.calls[0]?.[1]).toBe(`/api/v1/staff/ai/operations/${U1}/retry-preview`)
    expect(apiRequestMock.mock.calls[0]?.[2].body).toEqual({ item_ids: [U2, U3] })
    expect(apiRequestMock.mock.calls[0]?.[2].version).toBe(3)

    await retryAiOperation(U1, [` ${U2} `, U2, U3], 2)
    expect(apiRequestMock.mock.calls[1]?.[2].body).toEqual({ item_ids: [U2, U3] })
    expect(apiRequestMock.mock.calls[1]?.[2].version).toBe(2)

    apiRequestMock.mockClear()
    for (const call of [
      () => retryAiOperation(U1, [], 2),
      () => retryAiOperation(U1, null, 2),
      () => retryAiOperation(U1, undefined, 2),
      () => retryAiOperation(U1, ['', '   '], 2),
      () => retryAiOperation(U1, [U2], undefined),
      () => retryAiOperation(U1, [U2], null as unknown as number),
      () => retryAiOperation(U1, [U2], ''),
      () => retryAiOperation(U1, [U2], 0),
      () => retryAiOperation('bad', [U2], 2),
    ]) {
      expect(call).toThrow(AiLocalValidationError)
    }
    expect(apiRequestMock).not.toHaveBeenCalled()
  })
})

describe('REQ-12 写操作幂等键复用（writeJson / aiIdempotency）与真实 http.ts If-Match 头验证', () => {
  it('REQ-12 writeJson 失败重试复用同一 Idempotency-Key，成功后 reset，修改载荷换键', async () => {
    const payload = { code: 'm1', name: '模型' }
    apiRequestMock.mockRejectedValueOnce(new ApiClientError(0, 'NETWORK_ERROR', '网络中断'))

    await expect(createAiModel(payload)).rejects.toThrow('网络中断')
    const key1 = apiRequestMock.mock.calls[0]?.[2].idempotencyKey

    await createAiModel(payload)
    const key2 = apiRequestMock.mock.calls[1]?.[2].idempotencyKey
    expect(key2).toBe(key1)

    await createAiModel(payload)
    const key3 = apiRequestMock.mock.calls[2]?.[2].idempotencyKey
    expect(key3).not.toBe(key2)
    expect(key3).toMatch(/^b1-[0-9a-f]{32}$/)

    // 失败未重置，但修改载荷导致 fingerprint 变化 → 新键
    apiRequestMock.mockRejectedValueOnce(new ApiClientError(500, 'ERR', 'fail'))
    await expect(createAiModel({ code: 'm2' })).rejects.toThrow('fail')
    const key4 = apiRequestMock.mock.calls[3]?.[2].idempotencyKey
    expect(key4).not.toBe(key3)
  })

  it('REQ-12 writeJson body 为 undefined 时幂等载荷回退 path，retryAiOperation 显式 idemPayload 生效', async () => {
    await createAiQuota(undefined as unknown as AiRow)
    expect(apiRequestMock.mock.calls[0]?.[2].body).toBeUndefined()
    expect(typeof apiRequestMock.mock.calls[0]?.[2].idempotencyKey).toBe('string')

    aiIdempotency.reset()
    apiRequestMock.mockRejectedValueOnce(new Error('timeout'))
    await expect(retryAiOperation(U1, [U2], 2)).rejects.toThrow('timeout')
    await retryAiOperation(U1, [U2], 2)
    expect(apiRequestMock.mock.calls[2]?.[2].idempotencyKey).toBe(apiRequestMock.mock.calls[1]?.[2].idempotencyKey)
  })

  it('API-12-008 / API-12-024 经真实 http.ts apiRequest 在 wire 上生成精确 If-Match 与 Idempotency-Key 头', async () => {
    const actualHttp = await vi.importActual<typeof import('../http')>('../http')
    configureHttpSession({ getCsrfToken: () => 'csrf-wire', onUnauthorized: () => {}, onCsrfFailed: () => {} })

    // 从 mock apiRequest 捕获 apiAi 生成的 options，再交给未 mock 的真实 http.apiRequest 执行
    await confirmAiOperation(U1, false, 3)
    const confirmArgs = apiRequestMock.mock.calls[0] as [string, string, Parameters<typeof actualHttp.apiRequest>[2]]
    fetchMock.mockResolvedValueOnce(jsonRes({ request_id: 'r-w1', code: 'OK', status: 'success', data: { ok: true } }, 200, { ETag: '"4"' }))
    const r1 = await actualHttp.apiRequest(confirmArgs[0], confirmArgs[1], confirmArgs[2])
    const [, init1] = fetchMock.mock.calls[0] as [string, RequestInit]
    const h1 = init1.headers as Record<string, string>
    expect(h1['If-Match']).toBe('"3"')
    expect(h1['Idempotency-Key']).toBe(confirmArgs[2]?.idempotencyKey)
    expect(h1['X-CSRF-Token']).toBe('csrf-wire')
    expect(init1.body).toBe(JSON.stringify({ confirmed: false }))
    expect(r1.etagVersion).toBe(4)

    await sendStaffMessage(U1, { body: '你好', file_ids: [U2] }, 7)
    const sendArgs = apiRequestMock.mock.calls[1] as [string, string, Parameters<typeof actualHttp.apiRequest>[2]]
    fetchMock.mockResolvedValueOnce(jsonRes({ request_id: 'r-w2', code: 'OK', status: 'success', data: { message_id: U3 } }, 200))
    await actualHttp.apiRequest(sendArgs[0], sendArgs[1], sendArgs[2])
    const [, init2] = fetchMock.mock.calls[1] as [string, RequestInit]
    expect((init2.headers as Record<string, string>)['If-Match']).toBe('"7"')
    expect(JSON.parse(String(init2.body))).toEqual({ body: '你好', file_ids: [U2] })
  })
})

describe('API-12-001～006/010/033～049/090 后台创建、改名与状态机动作客户端', () => {
  it('API-12-001～006/010/033/034 各创建与修改接口路径、版本与载荷', async () => {
    await createAiAgent({ code: 'a1' })
    expect(apiRequestMock.mock.calls[0]).toEqual(['POST', '/api/v1/staff/ai/agents', expect.objectContaining({ body: { code: 'a1' } })])

    await createAiVersion(U1, { instructions: 'i' }, 5)
    expect(apiRequestMock.mock.calls[1]?.[1]).toBe(`/api/v1/staff/ai/agents/${U1}/versions`)
    expect(apiRequestMock.mock.calls[1]?.[2]).toMatchObject({ version: 5, body: { instructions: 'i' } })
    expect(() => createAiVersion(U1, { instructions: 'i' }, 0)).toThrow(AiLocalValidationError)
    expect(() => createAiVersion('bad', {}, 1)).toThrow(AiLocalValidationError)

    await createAiEgress(U2, { purpose: 'inference' })
    expect(apiRequestMock.mock.calls[2]?.[1]).toBe(`/api/v1/staff/ai/versions/${U2}/egress`)
    expect(() => createAiEgress('bad', {})).toThrow(AiLocalValidationError)

    await createAiChannel(U2, { channel: 'staff' })
    expect(apiRequestMock.mock.calls[3]?.[1]).toBe(`/api/v1/staff/ai/versions/${U2}/channels`)
    expect(() => createAiChannel('bad', {})).toThrow(AiLocalValidationError)

    await createAiTool({ code: 't' })
    expect(apiRequestMock.mock.calls[4]?.[1]).toBe('/api/v1/staff/definitions/ai-tool')

    await renameAiAgent(U1, '新名称', 7)
    expect(apiRequestMock.mock.calls[5]).toEqual(['PATCH', `/api/v1/staff/records/ai-agent/${U1}`, expect.objectContaining({ body: { name: '新名称' }, version: 7 })])
    expect(() => renameAiAgent(U1, 'x', 0)).toThrow(AiLocalValidationError)

    await acceptAiHandoff(U3, 4)
    expect(apiRequestMock.mock.calls[6]).toEqual(['POST', `/api/v1/staff/ai/handoffs/${U3}/accept`, expect.objectContaining({ body: {}, version: 4 })])
    expect(() => acceptAiHandoff('bad', 4)).toThrow(AiLocalValidationError)
  })

  it('API-12-035～049/089/090 postStaffAction 与全部状态转换便捷函数及 actionBody', async () => {
    expect(actionBody('原因')).toEqual({ reason: '原因' })
    expect(actionBody('原因', { evidenceIds: ['e1'], approvalId: 'ap1' })).toEqual({ reason: '原因', evidence_ids: ['e1'], approval_id: 'ap1' })
    expect(actionBody('原因', { evidenceIds: [], approvalId: '' })).toEqual({ reason: '原因' })

    const cases: Array<[string, string, (id: string, r: string, v: number) => Promise<unknown>]> = [
      ['ai-agent', 'sm1201-1-a01', openAiAgent], ['ai-agent', 'sm1201-1-a02', closeAiAgent],
      ['ai-model', 'sm1202-1-a01', enableAiModel], ['ai-model', 'sm1202-1-a02', disableAiModel],
      ['ai-version', 'sm1203-1-a01', trialAiVersion], ['ai-version', 'sm1203-1-a02', reviewAiVersion],
      ['ai-version', 'sm1203-1-a03', withdrawAiVersion], ['ai-version', 'sm1203-1-a04', publishAiVersion],
      ['ai-version', 'sm1203-1-a05', disableAiVersion], ['ai-channel', 'sm1204-1-a01', openAiChannel],
      ['ai-tool', 'sm1207-1-a01', enableAiTool], ['ai-tool', 'sm1207-1-a02', disableAiTool],
      ['ai-conversation', 'sm1209-1-a01', claimConversationVia047], ['ai-conversation', 'sm1209-1-a02', returnConversationToBot],
      ['ai-feedback', 'sm1219-1-a01', closeFeedback049],
    ]
    for (const [resource, actionCode, fn] of cases) {
      apiRequestMock.mockClear()
      await fn(U1, '业务原因', 3)
      expect(apiRequestMock.mock.calls[0]?.[1]).toBe(`/api/v1/staff/actions/${resource}/${U1}/${actionCode}`)
      expect(apiRequestMock.mock.calls[0]?.[2]).toMatchObject({ version: 3, body: { reason: '业务原因' } })
    }

    await revokeAiEgress(U1, '撤销', 2, 'active')
    expect(apiRequestMock.mock.calls.at(-1)?.[1]).toBe(`/api/v1/staff/actions/ai-egress/${U1}/sm1206-1-a04`)
    await revokeAiEgress(U1, '撤销', 2, 'planned')
    expect(apiRequestMock.mock.calls.at(-1)?.[1]).toBe(`/api/v1/staff/actions/ai-egress/${U1}/sm1206-1-a03`)
    await revokeAiEgress(U1, '撤销', 2)
    expect(apiRequestMock.mock.calls.at(-1)?.[1]).toBe(`/api/v1/staff/actions/ai-egress/${U1}/sm1206-1-a03`)

    await closeAiChannel(U1, '关闭渠道', 6)
    expect(apiRequestMock.mock.calls.at(-1)?.[1]).toBe(`/api/v1/staff/actions/ai-channel/${U1}/sm1204-1-a02`)

    await postStaffAction({
      resource: 'ai-model', id: U1, actionCode: 'sm1202-1-a01', permSuffix: '037', reason: '启用', version: 8,
      evidenceIds: [U2], approvalId: U3,
    })
    expect(apiRequestMock.mock.calls.at(-1)?.[2]).toMatchObject({
      version: 8, body: { reason: '启用', evidence_ids: [U2], approval_id: U3 },
    })
    expect(() => postStaffAction({ resource: 'ai-model', id: U1, actionCode: 'a', permSuffix: '1', reason: 'r', version: 0 })).toThrow(AiLocalValidationError)
  })
})

describe('API-12-023～026/032/086～093 会话、我的操作与接管队列接口', () => {
  it('API-12-086/087/023/026 staffReply、上下文会话、员工会话创建与评价', async () => {
    await staffReply(U1, U2, '坐席回复', 4)
    expect(apiRequestMock.mock.calls[0]).toEqual(['POST', `/api/v1/staff/ai/conversations/${U1}/staff-replies`, expect.objectContaining({
      body: { handoff_id: U2, body: '坐席回复' }, version: 4,
    })])
    expect(() => staffReply(U1, 'bad-handoff', 'x', 4)).toThrow(AiLocalValidationError)
    expect(() => staffReply('bad-conv', U2, 'x', 4)).toThrow(AiLocalValidationError)

    const ctxBody = { channel_id: U1, resource: 'crm_customer', object_id: U2, source_version: 2, field_keys: ['name'] }
    await createContextConversation(ctxBody)
    expect(apiRequestMock.mock.calls[1]).toEqual(['POST', '/api/v1/staff/ai/context-conversations', expect.objectContaining({ body: ctxBody })])

    await createStaffConversation({ channel_id: U1, subject: '主题' })
    expect(apiRequestMock.mock.calls[2]?.[1]).toBe('/api/v1/staff/ai/conversations')

    await feedbackStaff({ message_id: U3, rating: 'up', detail: '好' })
    expect(apiRequestMock.mock.calls[3]).toEqual(['POST', '/api/v1/staff/ai/feedback', expect.objectContaining({ body: { message_id: U3, rating: 'up', detail: '好' } })])
  })

  it('API-12-088/091/092/093 连接列表、接管队列、额度预警与我的操作查询参数', async () => {
    await listConnections()
    expect(apiRequestMock.mock.calls[0]).toEqual(['GET', '/api/v1/staff/ai/connections', { query: { limit: 100 } }])

    apiRequestMock.mockResolvedValueOnce({ data: { items: [{ id: 'conn1' }] }, page: { has_more: false, next_cursor: null } })
    const conn = await listConnections({ active: true })
    expect(apiRequestMock.mock.calls[1]?.[2]).toEqual({ query: { active: 'true', limit: 100 } })
    expect(conn.items).toEqual([{ id: 'conn1' }])

    await listConnections({ active: false })
    expect(apiRequestMock.mock.calls[2]?.[2]).toEqual({ query: { active: 'false', limit: 100 } })
    await listConnections({ active: '' })
    expect(apiRequestMock.mock.calls[3]?.[2]).toEqual({ query: { limit: 100 } })

    apiRequestMock.mockResolvedValueOnce({ data: {} })
    expect((await listConnections()).items).toEqual([])

    await getHandoffQueue()
    expect(apiRequestMock.mock.calls.at(-1)).toEqual(['GET', '/api/v1/staff/ai/handoff-queue', { query: { progress: 'waiting', limit: 50 } }])
    apiRequestMock.mockResolvedValueOnce({ data: { items: [{ id: 'h1' }] } })
    const q = await getHandoffQueue('mine', 'cur1')
    expect(apiRequestMock.mock.calls.at(-1)).toEqual(['GET', '/api/v1/staff/ai/handoff-queue', { query: { progress: 'mine', limit: 50, cursor: 'cur1' } }])
    expect(q.items).toEqual([{ id: 'h1' }])

    apiRequestMock.mockResolvedValueOnce({ data: { warnings: [1] } })
    expect(await getQuotaWarnings()).toEqual({ warnings: [1] })
    expect(apiRequestMock.mock.calls.at(-1)).toEqual(['GET', '/api/v1/staff/ai/quota-warnings', { query: { limit: 50 } }])

    await getMyOperations()
    expect(apiRequestMock.mock.calls.at(-1)).toEqual(['GET', '/api/v1/staff/me/ai/operations', { query: { limit: 20 } }])
    await getMyOperations('cur9', 5, 'partial')
    expect(apiRequestMock.mock.calls.at(-1)).toEqual(['GET', '/api/v1/staff/me/ai/operations', { query: { limit: 5, cursor: 'cur9', state: 'partial' } }])
    await getMyOperations('', 20, '')
    expect(apiRequestMock.mock.calls.at(-1)).toEqual(['GET', '/api/v1/staff/me/ai/operations', { query: { limit: 20 } }])

    apiRequestMock.mockResolvedValueOnce({ data: { id: U1, state: 'partial' }, etagVersion: 3 })
    const detail = await getMyOperationDetail(U1)
    expect(apiRequestMock.mock.calls.at(-1)).toEqual(['GET', `/api/v1/staff/me/ai/operations/${U1}`])
    expect(detail.row.state).toBe('partial')
    await expect(getMyOperationDetail('bad')).rejects.toThrow(AiLocalValidationError)
  })

  it('API-12-032/025 getStaffConversationDetail 与 readStaffMessages 游标/page 兼容解析', async () => {
    await getStaffConversationDetail(U1)
    expect(apiRequestMock.mock.calls[0]).toEqual(['GET', `/api/v1/staff/ai/conversations/${U1}`])

    apiRequestMock.mockResolvedValueOnce({ data: { items: [{ seq: 1 }], page: { has_more: true, next_cursor: 'inner-c' } } })
    const m1 = await readStaffMessages(U1)
    expect(apiRequestMock.mock.calls[1]).toEqual(['GET', `/api/v1/staff/ai/conversations/${U1}/messages`, { query: { after: '0', limit: 100 } }])
    expect(m1).toMatchObject({ items: [{ seq: 1 }], hasMore: true, nextCursor: 'inner-c' })

    apiRequestMock.mockResolvedValueOnce({ data: { items: [] }, page: { has_more: true, next_cursor: 'outer-c' } })
    const m2 = await readStaffMessages(U1, 5, ' 50 ')
    expect(apiRequestMock.mock.calls[2]).toEqual(['GET', `/api/v1/staff/ai/conversations/${U1}/messages`, { query: { after: '5', limit: 100, cursor: '50' } }])
    expect(m2).toMatchObject({ hasMore: true, nextCursor: 'outer-c' })

    apiRequestMock.mockClear()
    for (const call of [
      () => readStaffMessages(U1, 5, 'cur'),
      () => readStaffMessages(U1, 5, '-1'),
      () => readStaffMessages(U1, -1),
      () => readStaffMessages(U1, 1.5),
      () => readStaffMessages(U1, Number.NaN),
    ]) {
      await expect(call()).rejects.toThrow(AiLocalValidationError)
    }
    expect(apiRequestMock).not.toHaveBeenCalled()

    apiRequestMock.mockResolvedValueOnce({ data: { items: 'bad', page: { next_cursor: 123 } } })
    const m3 = await readStaffMessages(U1, 0, null)
    expect(m3).toMatchObject({ items: [], hasMore: false, nextCursor: null })

    apiRequestMock.mockResolvedValueOnce({ data: null })
    const m4 = await readStaffMessages(U1)
    expect(m4).toMatchObject({ items: [], hasMore: false, nextCursor: null })
  })

  it('API-12-024 sendStaffMessage 显式/自动 If-Match 版本与干净 body 契约', async () => {
    await sendStaffMessage(U1, { body: '仅正文' }, 7)
    expect(apiRequestMock).toHaveBeenCalledTimes(1)
    expect(apiRequestMock.mock.calls[0]?.[0]).toBe('POST')
    expect(apiRequestMock.mock.calls[0]?.[1]).toBe(`/api/v1/staff/ai/conversations/${U1}/messages`)
    expect(apiRequestMock.mock.calls[0]?.[2]).toMatchObject({ version: 7, body: { body: '仅正文' } })
    expect(apiRequestMock.mock.calls[0]?.[2].body).toEqual({ body: '仅正文' })

    await sendStaffMessage(U1, { body: '带附件', file_ids: [U2] }, '8')
    expect(apiRequestMock.mock.calls[1]?.[2]).toMatchObject({ version: 8, body: { body: '带附件', file_ids: [U2] } })

    await expect(sendStaffMessage(U1, { body: 'x' }, 0)).rejects.toThrow(AiLocalValidationError)

    // 未传 rowVersion → 先 GET 032 详情取 etagVersion
    apiRequestMock.mockReset()
    apiRequestMock
      .mockResolvedValueOnce({ data: { id: U1, row_version: 9 }, etagVersion: 9 })
      .mockResolvedValueOnce({ data: { message_id: U3 } })
    await sendStaffMessage(U1, { body: '自动取版本' })
    expect(apiRequestMock.mock.calls[0]).toEqual(['GET', `/api/v1/staff/ai/conversations/${U1}`])
    expect(apiRequestMock.mock.calls[1]?.[0]).toBe('POST')
    expect(apiRequestMock.mock.calls[1]?.[2]).toMatchObject({ version: 9, body: { body: '自动取版本' } })

    // etagVersion 缺失时回退 detail.row.row_version（字符串转 Number）
    apiRequestMock.mockReset()
    apiRequestMock
      .mockResolvedValueOnce({ data: { id: U1, row_version: '11' } })
      .mockResolvedValueOnce({ data: {} })
    await sendStaffMessage(U1, { body: '回退版本' }, null as unknown as number)
    expect(apiRequestMock.mock.calls[1]?.[2].version).toBe(11)

    // 详情无 etagVersion 且无 row_version → 本地拦截不发 POST
    apiRequestMock.mockReset()
    apiRequestMock.mockResolvedValueOnce({ data: { id: U1 } })
    await expect(sendStaffMessage(U1, { body: '缺版本' }, '')).rejects.toThrow(AiLocalValidationError)
    expect(apiRequestMock).toHaveBeenCalledTimes(1)
  })
})

describe('API-12-029 / CT-10 SSE 流式读取（fetch ReadableStream 分片与游标）', () => {
  it('API-12-029 streamStaffEvents URL 带 after 游标，跨 chunk 拼接 message 帧与 done 帧并 flush 尾帧', async () => {
    fetchMock.mockResolvedValueOnce(sseStreamResponse([
      'event: message\r\nid: e1\r\ndata: {"message_id":"m1","text":"你',
      '"}\r\n\r\nevent: done\r\n',
      'data: {"kind":"done"}\n\n',
      'data: {"tail":true}',
    ]))
    const frames: unknown[] = []
    const onOpen = vi.fn()
    const controller = new AbortController()
    await streamStaffEvents(U1, '2', controller.signal, { onOpen, onFrame: (f) => frames.push(f) })

    expect(onOpen).toHaveBeenCalledTimes(1)
    expect(frames).toHaveLength(3)
    expect(frames[0]).toEqual({ id: 'e1', event: 'message', data: '{"message_id":"m1","text":"你"}' })
    expect(frames[1]).toEqual({ event: 'done', data: '{"kind":"done"}' })
    expect(frames[2]).toEqual({ data: '{"tail":true}' })

    const [url, init] = fetchMock.mock.calls[0] as [string, RequestInit]
    expect(url).toBe(`/api/v1/staff/ai/conversations/${U1}/stream?after=2`)
    expect(init.method).toBe('GET')
    expect(init.credentials).toBe('same-origin')
    expect(init.cache).toBe('no-store')
    expect(init.signal).toBe(controller.signal)
    const headers = init.headers as Record<string, string>
    expect(headers.Accept).toBe('text/event-stream')
    expect(headers['Cache-Control']).toBe('no-cache')
  })

  it('CT-10 SSE UTF-8 多字节字符跨 chunk 拆分仍能正确解码，非法 after 本地拒绝不发请求，空 after 省略 query', async () => {
    const full = new TextEncoder().encode('data: {"text":"中文"}\n\n')
    // 'data: {"text":"' 占 14 字节，'中' 的 3 字节位于 14..16，从第 15 字节处切开
    const splitAt = 15
    fetchMock.mockResolvedValueOnce(sseStreamResponse([full.slice(0, splitAt), full.slice(splitAt)]))
    const frames: string[] = []
    await streamStaffEvents(U1, '12', new AbortController().signal, { onFrame: (f) => frames.push(f.data) })
    expect(frames).toEqual(['{"text":"中文"}'])
    expect(fetchMock.mock.calls[0]?.[0]).toBe(`/api/v1/staff/ai/conversations/${U1}/stream?after=12`)

    fetchMock.mockClear()
    for (const badAfter of ['a b&c', 'done', 'evt-2', '-1', '1.5']) {
      expect(() => streamStaffEvents(U1, badAfter, new AbortController().signal, { onFrame: () => {} })).toThrow(AiLocalValidationError)
    }
    expect(fetchMock).not.toHaveBeenCalled()

    fetchMock.mockResolvedValueOnce(sseStreamResponse(['data: {"x":1}\n\n']))
    await streamStaffEvents(U1, '', new AbortController().signal, { onFrame: () => {} })
    expect(fetchMock.mock.calls[0]?.[0]).toBe(`/api/v1/staff/ai/conversations/${U1}/stream`)

    expect(() => streamStaffEvents('bad-id', '1', new AbortController().signal, { onFrame: () => {} })).toThrow(AiLocalValidationError)
  })

  it('API-12-029 streamSseUrl 响应无 body 时触发 onOpen 后直接返回', async () => {
    fetchMock.mockResolvedValueOnce(new Response(null, { status: 200 }))
    const onOpen = vi.fn()
    const onFrame = vi.fn()
    await streamSseUrl('/stream-test', new AbortController().signal, { onFrame, onOpen })
    expect(onOpen).toHaveBeenCalledTimes(1)
    expect(onFrame).not.toHaveBeenCalled()
  })

  it('API-12-029 SSE 非 2xx 抛出含后端 code/message/requestId 的 ApiClientError（平铺/嵌套/空对象/非 JSON）', async () => {
    // 1) 平铺错误体，request_id 来自 body
    fetchMock.mockResolvedValueOnce(jsonRes({ code: '12_024_PROVIDER_BLOCKED', message: '未获准外发', request_id: 'req-body-1' }, 503))
    await expect(streamSseUrl('/s1', new AbortController().signal, { onFrame: () => {} })).rejects.toMatchObject({
      status: 503, code: '12_024_PROVIDER_BLOCKED', message: '未获准外发', requestId: 'req-body-1',
    })
    await expect(Promise.resolve()).resolves.toBeUndefined()

    // 2) 嵌套 error 对象，requestId 优先 x-request-id 响应头
    fetchMock.mockResolvedValueOnce(jsonRes({ error: { code: 'STREAM_CONFLICT', message: 'nested msg' } }, 409, { 'x-request-id': 'hdr-req' }))
    try {
      await streamSseUrl('/s2', new AbortController().signal, { onFrame: () => {} })
      expect.unreachable('应当抛错')
    } catch (e) {
      expect(e).toBeInstanceOf(ApiClientError)
      expect(e).toMatchObject({ status: 409, code: 'STREAM_CONFLICT', message: 'nested msg', requestId: 'hdr-req' })
    }

    // 3) 空 JSON 对象 {} → 回退 HTTP_502 与默认提示，requestId undefined
    fetchMock.mockResolvedValueOnce(jsonRes({}, 502))
    await expect(streamSseUrl('/s3', new AbortController().signal, { onFrame: () => {} })).rejects.toMatchObject({
      status: 502, code: 'HTTP_502', message: '实时流请求失败（HTTP 502）', requestId: undefined,
    })

    // 4) 非 JSON 错误体 → catch 回退默认 code/message，保留响应头 x-request-id
    fetchMock.mockResolvedValueOnce(new Response('bad gateway html', { status: 504, headers: { 'x-request-id': 'hdr-504' } }))
    await expect(streamSseUrl('/s4', new AbortController().signal, { onFrame: () => {} })).rejects.toMatchObject({
      status: 504, code: 'HTTP_504', message: '实时流请求失败（HTTP 504）', requestId: 'hdr-504',
    })
  })

  it('API-12-027 streamPublicEvents 构造公开流 URL 并支持自定义前缀与空 after', async () => {
    fetchMock.mockResolvedValueOnce(sseStreamResponse(['data: {"m":1}\n\n']))
    const frames: unknown[] = []
    await streamPublicEvents(U2, 'ev-5', new AbortController().signal, { onFrame: (f) => frames.push(f) })
    expect(fetchMock.mock.calls[0]?.[0]).toBe(`/api/v1/public/ai/conversations/${U2}/stream?after=ev-5`)
    expect(frames).toHaveLength(1)

    fetchMock.mockResolvedValueOnce(sseStreamResponse(['data: {"m":2}\n\n']))
    await streamPublicEvents(U2, '', new AbortController().signal, { onFrame: () => {} }, '/portal/api')
    expect(fetchMock.mock.calls[1]?.[0]).toBe(`/portal/api/${U2}/stream`)
  })
})

describe('API-12-011～022/027/030 官网公开会话 API（Cookie 域、CSRF、幂等与公开错误解析）', () => {
  it('API-12-013 createPublicConversation 裁剪 channel_id/subject、直连公开 URL 且不带 CSRF/If-Match', async () => {
    fetchMock.mockResolvedValueOnce(publicOk({ conversation_id: U1 }, { ETag: '"5"', 'x-request-id': 'hdr-req' }))
    const res = await createPublicConversation({ channel_id: ` ${U2} `, subject: '  咨询主题  ' })
    expect(fetchMock).toHaveBeenCalledTimes(1)
    const [url, init] = fetchMock.mock.calls[0] as [string, RequestInit]
    expect(url).toBe('/api/v1/public/ai/conversations')
    expect(init.method).toBe('POST')
    expect(init.credentials).toBe('same-origin')
    expect(init.cache).toBe('no-store')
    const headers = init.headers as Record<string, string>
    expect(headers['Idempotency-Key']).toMatch(/^b1-/)
    expect('X-CSRF-Token' in headers).toBe(false)
    expect('If-Match' in headers).toBe(false)
    expect(JSON.parse(String(init.body))).toEqual({ channel_id: U2, subject: '咨询主题' })
    expect(res).toEqual({ data: { conversation_id: U1 }, etagVersion: 5, requestId: 'hdr-req' })

    fetchMock.mockResolvedValueOnce(publicOk({ conversation_id: U2 }))
    await createPublicConversation({ channel_id: U2, subject: '   ' }, '/api/v1/portal/ai/conversations')
    expect(fetchMock.mock.calls[1]?.[0]).toBe('/api/v1/portal/ai/conversations')
    expect(JSON.parse(String((fetchMock.mock.calls[1]?.[1] as RequestInit).body))).toEqual({ channel_id: U2 })
  })

  it('API-12-013 parsePublicResponse 幂等键失败复用/成功重置、ETag 与 requestId 回退', async () => {
    // 第一次非 JSON 502 → 失败不重置幂等键
    fetchMock.mockResolvedValueOnce(new Response('bad gateway', { status: 502 }))
    await expect(createPublicConversation({ channel_id: U1 })).rejects.toMatchObject({ status: 502, code: 'HTTP_502', message: '请求失败（HTTP 502）' })
    const k1 = ((fetchMock.mock.calls[0]?.[1] as RequestInit).headers as Record<string, string>)['Idempotency-Key']

    // 第二次成功但 ETag 为弱校验 W/"7" → etagVersion undefined，requestId 取 body.request_id
    fetchMock.mockResolvedValueOnce(jsonRes({ code: 'OK', status: 'success', data: { id: U1 }, request_id: 'body-rid' }, 200, { ETag: 'W/"7"' }))
    const r2 = await createPublicConversation({ channel_id: U1 })
    const k2 = ((fetchMock.mock.calls[1]?.[1] as RequestInit).headers as Record<string, string>)['Idempotency-Key']
    expect(k2).toBe(k1)
    expect(r2.etagVersion).toBeUndefined()
    expect(r2.requestId).toBe('body-rid')

    // 第三次（成功后已 reset）→ 新键
    fetchMock.mockResolvedValueOnce(publicOk({ id: U2 }))
    await createPublicConversation({ channel_id: U1 })
    const k3 = ((fetchMock.mock.calls[2]?.[1] as RequestInit).headers as Record<string, string>)['Idempotency-Key']
    expect(k3).not.toBe(k2)
  })

  it('API-12-014 parsePublicResponse 处理 status:failed（含 HTTP 200）、嵌套错误与空响应体', async () => {
    // HTTP 200 但 status:'failed'，code/message 在嵌套 error 对象内
    fetchMock.mockResolvedValueOnce(jsonRes({ status: 'failed', error: { code: '12_014_FAIL', message: '发送失败' } }, 200))
    await expect(createPublicConversation({ channel_id: U1 })).rejects.toMatchObject({
      status: 200, code: '12_014_FAIL', message: '发送失败',
    })

    // 顶层 code 优先于嵌套 code，requestId 回退 body.request_id
    fetchMock.mockResolvedValueOnce(jsonRes({ code: 'TOP_CODE', error: { code: 'NESTED' }, request_id: 'rid-in-body' }, 409))
    await expect(createPublicConversation({ channel_id: U1 })).rejects.toMatchObject({ code: 'TOP_CODE', requestId: 'rid-in-body' })

    // 缺 code/message → HTTP_409 / 请求失败 兜底
    fetchMock.mockResolvedValueOnce(jsonRes({ error: {} }, 409))
    await expect(createPublicConversation({ channel_id: U1 })).rejects.toMatchObject({ code: 'HTTP_409', message: '请求失败' })

    // 200 但非 JSON → 响应格式异常
    fetchMock.mockResolvedValueOnce(new Response('<html>oops</html>', { status: 200 }))
    await expect(createPublicConversation({ channel_id: U1 })).rejects.toMatchObject({ code: 'HTTP_200', message: '响应格式异常' })

    // 空响应文本 → data 回退 {}；data 为非对象字符串 → {}
    fetchMock.mockResolvedValueOnce(new Response('', { status: 200 }))
    expect((await createPublicConversation({ channel_id: U1 })).data).toEqual({})
    fetchMock.mockResolvedValueOnce(publicOk('string-data'))
    expect((await createPublicConversation({ channel_id: U1 })).data).toEqual({})
  })

  it('API-12-014 / 019 sendPublicMessage 携带 If-Match、Idempotency-Key 与 CSRF 头，缓存 CSRF 不重复拉取', async () => {
    fetchMock.mockResolvedValueOnce(jsonRes({ data: { csrf: 'csrf-pub-tok' } }))
    fetchMock.mockResolvedValueOnce(publicOk({ message_id: U3 }, { ETag: '"10"' }))

    await sendPublicMessage(U1, { body: '公开提问' }, 4)
    expect(fetchMock).toHaveBeenCalledTimes(2)
    expect(fetchMock.mock.calls[0]?.[0]).toBe('/api/portal/csrf')

    const [url, init] = fetchMock.mock.calls[1] as [string, RequestInit]
    expect(url).toBe(`/api/v1/public/ai/conversations/${U1}/messages`)
    expect(init.method).toBe('POST')
    const headers = init.headers as Record<string, string>
    expect(headers['If-Match']).toBe('"4"')
    expect(headers['X-CSRF-Token']).toBe('csrf-pub-tok')
    expect(headers['Idempotency-Key']).toBeTruthy()
    expect(JSON.parse(String(init.body))).toEqual({ body: '公开提问' })

    // 第二次 publicWrite 命中 CSRF 缓存：不再请求 /api/portal/csrf
    fetchMock.mockResolvedValueOnce(publicOk({ ok: true }))
    await sendPublicMessage(U1, { body: '第二条', file_ids: [U2] }, '5')
    expect(fetchMock).toHaveBeenCalledTimes(3)
    const [url2, init2] = fetchMock.mock.calls[2] as [string, RequestInit]
    expect(url2).toBe(`/api/v1/public/ai/conversations/${U1}/messages`)
    expect((init2.headers as Record<string, string>)['If-Match']).toBe('"5"')
    expect(JSON.parse(String(init2.body))).toEqual({ body: '第二条', file_ids: [U2] })

    // 版本非法 → 同步抛 AiLocalValidationError 且不发任何请求
    fetchMock.mockClear()
    expect(() => sendPublicMessage(U1, { body: 'x' }, 0)).toThrow(AiLocalValidationError)
    expect(fetchMock).not.toHaveBeenCalled()

    // resetPublicCsrfCache 后重新拉取 CSRF（覆盖 csrf_token 字段回退）
    resetPublicCsrfCache()
    fetchMock.mockResolvedValueOnce(jsonRes({ csrf_token: 'csrf-token-field' }))
    fetchMock.mockResolvedValueOnce(publicOk({}))
    await sendPublicMessage(U1, { body: '新会话' }, 6, '/custom/prefix')
    expect(fetchMock.mock.calls[0]?.[0]).toBe('/api/portal/csrf')
    expect(fetchMock.mock.calls[1]?.[0]).toBe(`/custom/prefix/${U1}/messages`)
    expect(((fetchMock.mock.calls[1]?.[1] as RequestInit).headers as Record<string, string>)['X-CSRF-Token']).toBe('csrf-token-field')
  })

  it('REQ-12 公开 CSRF 不可用（非 2xx / 无 token 字段 / 网络异常）时不阻断公开写入且不携带空头', async () => {
    let csrfImpl: () => Promise<Response> = async () => jsonRes({ data: {} })
    const writeCalls: Array<[string, RequestInit]> = []
    fetchMock.mockImplementation(async (url: string, init: RequestInit) => {
      if (String(url) === '/api/portal/csrf') return csrfImpl()
      writeCalls.push([String(url), init])
      return publicOk({})
    })

    // r.ok = false → 无 X-CSRF-Token；未传 rowVersion → 无 If-Match
    csrfImpl = async () => jsonRes({ error: 'unauth' }, 401)
    await requestPublicHandoff(U1, '请求人工')
    const h1 = writeCalls[0]?.[1].headers as Record<string, string>
    expect('X-CSRF-Token' in h1).toBe(false)
    expect('If-Match' in h1).toBe(false)
    expect(JSON.parse(String(writeCalls[0]?.[1].body))).toEqual({ reason: '请求人工' })

    // r.ok = true 但无 token → rowVersion=null 无 If-Match
    resetPublicCsrfCache()
    csrfImpl = async () => jsonRes({ data: {} })
    await requestPublicHandoff(U1, '请求人工', null as unknown as number)
    const h2 = writeCalls[1]?.[1].headers as Record<string, string>
    expect('X-CSRF-Token' in h2).toBe(false)
    expect('If-Match' in h2).toBe(false)

    // CSRF 请求抛异常 → catch 回退 ''；rowVersion='' 无 If-Match
    resetPublicCsrfCache()
    csrfImpl = async () => { throw new TypeError('network error on csrf') }
    await requestPublicHandoff(U1, '请求人工', '' as unknown as number)
    const h3 = writeCalls[2]?.[1].headers as Record<string, string>
    expect('If-Match' in h3).toBe(false)
    expect('X-CSRF-Token' in h3).toBe(false)

    // CSRF 恢复成功后缓存，后续请求带缓存 token；显式 rowVersion=9 → If-Match '"9"'
    csrfImpl = async () => jsonRes({ csrf: 'inner-csrf' })
    await requestPublicHandoff(U1, '请求人工', 9)
    const h4 = writeCalls[3]?.[1].headers as Record<string, string>
    expect(h4['If-Match']).toBe('"9"')
    expect(h4['X-CSRF-Token']).toBe('inner-csrf')

    // 覆盖 publicWrite body 为 null 时的 ?? {} 与 ?? { path } 回退
    await sendPublicMessage(U1, null as unknown as { body: string }, 3)
    expect(String(writeCalls[4]?.[1].body)).toBe('{}')
  })

  it('API-12-011/016/012 createPublicInquiry / feedbackPublic / convertPortalToTicket 路径与载荷', async () => {
    const writeCalls: Array<[string, RequestInit]> = []
    let failNextWrite = false
    fetchMock.mockImplementation(async (url: string, init: RequestInit) => {
      if (String(url) === '/api/portal/csrf') return jsonRes({ data: { csrf: 'tok-pub' } })
      writeCalls.push([String(url), init])
      if (failNextWrite) {
        failNextWrite = false
        throw new TypeError('offline')
      }
      return publicOk({})
    })

    await createPublicInquiry(U1, { contact: 'a@b.co', consent: true }, 2)
    const [u1, i1] = writeCalls[0]!
    expect(u1).toBe(`/api/v1/public/ai/conversations/${U1}/inquiry`)
    expect((i1.headers as Record<string, string>)['If-Match']).toBe('"2"')
    expect(JSON.parse(String(i1.body))).toEqual({ contact: 'a@b.co', consent: true })

    await feedbackPublic({ message_id: U3, rating: 'down' })
    expect(writeCalls[1]?.[0]).toBe('/api/v1/public/ai/feedback')
    await feedbackPublic({ message_id: U3, rating: 'up' }, '/custom/fb')
    expect(writeCalls[2]?.[0]).toBe('/custom/fb')

    await convertPortalToTicket(U1, { title: '工单标题', summary: '摘要', confirmed: true })
    expect(writeCalls[3]?.[0]).toBe(`/api/v1/portal/ai/conversations/${U1}/ticket`)

    // 公开写失败（网络 reject）→ 幂等键不重置，重试沿用同一键
    aiIdempotency.reset()
    failNextWrite = true
    await expect(convertPortalToTicket(U1, { title: 't', summary: 's', confirmed: true })).rejects.toThrow('offline')
    const failKey = (writeCalls[4]?.[1].headers as Record<string, string>)['Idempotency-Key']
    await convertPortalToTicket(U1, { title: 't', summary: 's', confirmed: true })
    const retryKey = (writeCalls[5]?.[1].headers as Record<string, string>)['Idempotency-Key']
    expect(retryKey).toBe(failKey)
  })

  it('API-12-030 / API-12-015 / API-12-020 公开详情与公开消息游标分页读取', async () => {
    fetchMock.mockResolvedValueOnce(publicOk({ id: U1, state: 'bot' }, { ETag: '"3"' }))
    const d = await getPublicConversationDetail(` ${U1} `)
    expect(fetchMock).toHaveBeenCalledTimes(1)
    const [url, init] = fetchMock.mock.calls[0] as [string, RequestInit]
    expect(url).toBe(`/api/v1/public/ai/conversations/${U1}`)
    expect(init.method).toBe('GET')
    expect('Content-Type' in (init.headers as Record<string, string>)).toBe(false)
    expect(d.data.id).toBe(U1)
    expect(d.etagVersion).toBe(3)

    expect(() => getPublicConversationDetail('bad-uuid')).toThrow(AiLocalValidationError)

    fetchMock.mockResolvedValueOnce(publicOk({ items: [{ seq: 6, body: 'hi' }], page: { has_more: true, next_cursor: 'nc2' } }))
    const m = await readPublicMessages(U1, 5, ' 31 ')
    expect(fetchMock.mock.calls.at(-1)?.[0]).toBe(`/api/v1/public/ai/conversations/${U1}/messages?after=5&limit=100&cursor=31`)
    expect(m).toEqual({ items: [{ seq: 6, body: 'hi' }], hasMore: true, nextCursor: 'nc2' })

    fetchMock.mockClear()
    expect(() => readPublicMessages(U1, 5, 'c 1')).toThrow(AiLocalValidationError)
    expect(() => readPublicMessages(U1, -2)).toThrow(AiLocalValidationError)
    expect(() => readPublicMessages(U1, 1.2)).toThrow(AiLocalValidationError)
    expect(fetchMock).not.toHaveBeenCalled()

    fetchMock.mockResolvedValueOnce(publicOk({ items: 'bad', page: 'not-obj' }))
    const m2 = await readPublicMessages(U1, 0, null)
    expect(m2).toEqual({ items: [], hasMore: false, nextCursor: null })

    fetchMock.mockResolvedValueOnce(publicOk({ items: [{ seq: 1 }], page: { has_more: true, next_cursor: 123 } }))
    const m3 = await readPublicMessages(U1, 0, undefined, '/custom/pub')
    expect(fetchMock.mock.calls.at(-1)?.[0]).toBe(`/custom/pub/${U1}/messages?after=0&limit=100`)
    expect(m3).toEqual({ items: [{ seq: 1 }], hasMore: true, nextCursor: null })
  })
})
