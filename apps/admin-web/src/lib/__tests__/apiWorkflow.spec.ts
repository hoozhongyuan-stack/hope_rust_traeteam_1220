import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ApiClientError, configureHttpSession, idempotencyKeys } from '../http'
import {
  API_WORKFLOW_COVERAGE,
  createWfDelegation,
  createWfTemplate,
  createWfVersion,
  decideWfTask,
  disableWfTemplate,
  disableWfVersion,
  enableWfTemplate,
  getWfAction,
  getWfAttachment,
  getWfCc,
  getWfDelegation,
  getWfEdge,
  getWfExecution,
  getWfInstance,
  getWfNode,
  getWfPause,
  getWfSimulation,
  getWfStep,
  getWfTask,
  getWfTemplate,
  getWfVersion,
  getWfVersionEditor,
  listMyWfApplications,
  listMyWfCc,
  listMyWfTasks,
  listOrgEmployeesForPicker,
  listWfActions,
  listWfApprovalsByObject,
  listWfAttachments,
  listWfCcs,
  listWfDelegations,
  listWfEdges,
  listWfExecutions,
  listWfInstances,
  listWfNodes,
  listWfPauses,
  listWfSimulations,
  listWfSteps,
  listWfTasks,
  listWfTemplates,
  listWfVersions,
  markWfCcRead,
  pauseWfVersion,
  previewWfApproval,
  publishWfVersion,
  remindWfInstance,
  resumeWfInstance,
  resumeWfVersion,
  retryWfExecution,
  revokeWfDelegation,
  routeWfTask,
  simulateWfVersion,
  submitWfApproval,
  supplementWfApproval,
  terminateWfInstance,
  verifyWfExecution,
  withdrawWfApproval,
} from '../apiWorkflow'
import { defaultGraphDraft, buildCreateVersionBody } from '../workflowRules'

const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'
const U3 = '33333333-3333-4333-8333-333333333333'

function jsonRes(body: unknown, status = 200, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json', ...headers } })
}

function ok(data: unknown, page?: Record<string, unknown>, headers?: Record<string, string>): Response {
  return jsonRes({ request_id: 'req-wf-1', code: 'OK', message: 'ok', status: 'success', data, ...(page ? { page } : {}) }, 200, headers)
}

function fail(status: number, code: string, message = '失败'): Response {
  return jsonRes({ request_id: 'req-wf-err', code, message, status: 'failed' }, status)
}

function lastCall(mock: ReturnType<typeof vi.fn>, index = -1): { url: string; method: string; headers: Record<string, string>; body: Record<string, unknown> | null } {
  const [url, init] = mock.mock.calls.at(index) as [string, RequestInit]
  return {
    url,
    method: String(init.method),
    headers: init.headers as Record<string, string>,
    body: init.body ? (JSON.parse(String(init.body)) as Record<string, unknown>) : null,
  }
}

describe('REQ-10 API-10-001～056 HTTP 契约（If-Match、幂等键、白名单 Body、CSRF）', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    configureHttpSession({
      getCsrfToken: () => 'csrf-wf-token',
      onUnauthorized: vi.fn(),
      onCsrfFailed: vi.fn(),
    })
    vi.stubGlobal('fetch', fetchMock)
    fetchMock.mockReset()
    idempotencyKeys.reset()
    fetchMock.mockImplementation(async () => ok({ id: U1, row_version: 2 }, undefined, { ETag: '"7"' }))
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    configureHttpSession(null)
  })

  it('001～013 写接口 URL、方法、If-Match 与请求体字段严格白名单（fa77e36 起 Node 发送 name 与非空 field_modes，B5-BLK-02 不发 file_ids）', async () => {
    await createWfTemplate({ code: 'T1', name: '模板1', resource: 'ct_version', action: 'sm0303-1-a03', owner_id: U2 })
    let c = lastCall(fetchMock)
    expect(c.method).toBe('POST')
    expect(c.url).toBe('/api/v1/staff/workflow-templates')
    expect(c.headers['If-Match']).toBe('"1"')
    expect(c.headers['X-CSRF-Token']).toBe('csrf-wf-token')
    expect(c.body).toEqual({ code: 'T1', name: '模板1', resource: 'ct_version', action: 'sm0303-1-a03', owner_id: U2 })
    await expect(createWfTemplate({ code: 'T1', name: '模板1', resource: 'ct_version', action: 'sm0303-1-a03', owner_id: 'bad' })).rejects.toThrow(/owner_id/)

    const draft = defaultGraphDraft()
    draft.formSpecJson = '{"fields":["amount"]}'
    draft.nodes[0].name = '发起节点'
    draft.nodes[0].fieldModes = { amount: 'full' }
    const vbody = buildCreateVersionBody(draft)
    await createWfVersion(U1, vbody, 4)
    c = lastCall(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/workflow-templates/${U1}/versions`)
    expect(c.headers['If-Match']).toBe('"4"')
    const nodes = c.body?.nodes as Array<Record<string, unknown>>
    expect(nodes[0]).toHaveProperty('name', '发起节点')
    expect(nodes[0]).toHaveProperty('field_modes', { amount: 'full' })
    expect(Object.keys(nodes[0]).sort()).toEqual(['code', 'field_modes', 'kind', 'name'].sort())
    expect(c.body).toHaveProperty('starts_at')
    expect(c.body).toHaveProperty('ends_at', null)

    await simulateWfVersion(U2, { dept_id: U3, amount: '10.00', entity_id: U1, applicant_id: U3 }, 3)
    c = lastCall(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/workflow-versions/${U2}/simulate`)
    expect(c.headers['If-Match']).toBe('"3"')
    expect(Object.keys(c.body || {})).toEqual(['sample'])

    await publishWfVersion(U2, U3, '复核通过', 3)
    c = lastCall(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/workflow-versions/${U2}/publish`)
    expect(c.body).toEqual({ simulation_id: U3, reason: '复核通过' })
    await expect(publishWfVersion(U2, 'bad', 'r', 3)).rejects.toThrow(/simulation_id/)

    await previewWfApproval('ct_version', U1, 'sm0303-1-a03', 2)
    c = lastCall(fetchMock)
    expect(c.url).toBe('/api/v1/staff/approval-previews')
    expect(c.body).toEqual({ resource: 'ct_version', object_id: U1, action: 'sm0303-1-a03', source_version: 2 })
    await expect(previewWfApproval('ct_version', U1, 'sm0303-1-a03', 0)).rejects.toThrow(/source_version/)

    await submitWfApproval({ resource: 'ct_version', object_id: U1, action: 'sm0303-1-a03', source_version: 2, form: { note: 'a' } })
    c = lastCall(fetchMock)
    expect(c.url).toBe('/api/v1/staff/approvals')
    expect(c.body).toEqual({ resource: 'ct_version', object_id: U1, action: 'sm0303-1-a03', source_version: 2, form: { note: 'a' } })
    expect(c.body).not.toHaveProperty('file_ids')
    expect(c.body).not.toHaveProperty('prior_id')

    await submitWfApproval({ resource: 'ct_version', object_id: U1, action: 'sm0303-1-a03', source_version: 2, form: {}, prior_id: U3 })
    expect(lastCall(fetchMock).body?.prior_id).toBe(U3)
    await expect(submitWfApproval({ resource: 'ct_version', object_id: U1, action: 'a', source_version: 0, form: {} })).rejects.toThrow(/source_version/)
    await expect(submitWfApproval({ resource: 'ct_version', object_id: 'bad', action: 'a', source_version: 1, form: {} })).rejects.toThrow(/object_id/)

    await decideWfTask(U1, 'reject', '  资料不全  ', 6)
    c = lastCall(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/approval-tasks/${U1}/decide`)
    expect(c.headers['If-Match']).toBe('"6"')
    expect(c.body).toEqual({ decision: 'reject', opinion: '资料不全' })
    await decideWfTask(U1, 'approve', '   ', 6)
    expect(lastCall(fetchMock).body?.opinion).toBeNull()

    await routeWfTask(U1, 'transfer', U2, '工作交接', 6)
    c = lastCall(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/approval-tasks/${U1}/route`)
    expect(c.body).toEqual({ mode: 'transfer', employee_id: U2, reason: '工作交接' })

    await withdrawWfApproval(U1, '无需审批', 9)
    c = lastCall(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/approvals/${U1}/withdraw`)
    expect(c.headers['If-Match']).toBe('"9"')
    expect(c.body).toEqual({ reason: '无需审批' })
    await withdrawWfApproval(U1, '附证', 9, [U2])
    expect(lastCall(fetchMock).body).toEqual({ reason: '附证', evidence_ids: [U2] })

    await supplementWfApproval(U1, { note: '补充' }, 11)
    c = lastCall(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/approvals/${U1}/supplement`)
    expect(c.headers['If-Match']).toBe('"11"')
    expect(c.body).toEqual({ form: { note: '补充' } })

    await createWfDelegation({ to_id: U2, scope: { resources: ['ct_version'] }, max_amount: ' 5000.00 ', starts_at: '2026-12-28T00:00:00Z', ends_at: '2027-01-04T00:00:00Z' })
    c = lastCall(fetchMock)
    expect(c.url).toBe('/api/v1/staff/delegations')
    expect(c.headers['If-Match']).toBe('"1"')
    expect(c.body?.max_amount).toBe('5000.00')
    await createWfDelegation({ to_id: U2, scope: { resources: ['ct_version'] }, max_amount: '  ', starts_at: '2026-12-28T00:00:00Z', ends_at: '2027-01-04T00:00:00Z' })
    expect(lastCall(fetchMock).body?.max_amount).toBeNull()

    await verifyWfExecution(U1, U3, ' REF-001 ', 5)
    c = lastCall(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/approval-executions/${U1}/verify`)
    expect(c.headers['If-Match']).toBe('"5"')
    expect(c.body).toEqual({ evidence_id: U3, business_ref: 'REF-001' })
    await verifyWfExecution(U1, U3, '   ', 5)
    expect(lastCall(fetchMock).body).toEqual({ evidence_id: U3 })

    await retryWfExecution(U1, '网关恢复', 7)
    c = lastCall(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/approval-executions/${U1}/retry`)
    expect(c.headers['If-Match']).toBe('"7"')
    expect(c.body).toEqual({ reason: '网关恢复' })

    // 缺 row_version（0 / NaN）本地拦截，绝不回落为 "1" 发请求
    const countBefore = fetchMock.mock.calls.length
    await expect(decideWfTask(U1, 'approve', null, 0)).rejects.toThrow(/row_version/)
    expect(fetchMock.mock.calls.length).toBe(countBefore)
  })

  it('015～021、050、053、055 状态机尾码、020 reason 必填与 050 正式 reason 字段严格按契约', async () => {
    await disableWfTemplate(U1, 3)
    let c = lastCall(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/actions/wf-template/${U1}/sm1001-1-a01`)
    expect(c.headers['If-Match']).toBe('"3"')
    expect(c.body).toBeNull()

    await enableWfTemplate(U1, 4)
    expect(lastCall(fetchMock).url).toBe(`/api/v1/staff/actions/wf-template/${U1}/sm1001-1-a02`)
    expect(lastCall(fetchMock).body).toBeNull()

    await pauseWfVersion(U2, 5)
    c = lastCall(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/actions/wf-version/${U2}/sm1002-1-a02`)
    expect(c.headers['If-Match']).toBe('"5"')
    expect(c.body).toBeNull()

    await disableWfVersion(U2, 6)
    expect(lastCall(fetchMock).url).toBe(`/api/v1/staff/actions/wf-version/${U2}/sm1002-1-a03`)

    await resumeWfVersion(U2, 7)
    expect(lastCall(fetchMock).url).toBe(`/api/v1/staff/actions/wf-version/${U2}/sm1002-1-a05`)

    await resumeWfInstance(U3, '  异常已消除恢复办理  ', 8)
    c = lastCall(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/actions/wf-instance/${U3}/sm1006-1-a05`)
    expect(c.headers['If-Match']).toBe('"8"')
    expect(c.body).toEqual({ reason: '异常已消除恢复办理' })

    await resumeWfInstance(U3, '恢复并附凭据', 9, [U1])
    expect(lastCall(fetchMock).body).toEqual({ reason: '恢复并附凭据', evidence_ids: [U1] })

    await terminateWfInstance(U3, '业务取消', 8)
    c = lastCall(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/actions/wf-instance/${U3}/sm1006-1-a11`)
    expect(c.body).toEqual({ reason: '业务取消' })

    await revokeWfDelegation(U1, '收回授权', 12)
    c = lastCall(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/actions/wf-delegation/${U1}/sm1008-1-a03`)
    expect(c.headers['If-Match']).toBe('"12"')
    expect(c.body).toEqual({ reason: '收回授权' })

    await markWfCcRead(U1, 2)
    c = lastCall(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/cc/${U1}/read`)
    expect(c.headers['If-Match']).toBe('"2"')
    expect(c.body).toBeNull()

    await remindWfInstance(U1, '  请尽快处理  ', 7)
    c = lastCall(fetchMock)
    expect(c.url).toBe(`/api/v1/staff/approvals/${U1}/reminders`)
    expect(c.headers['If-Match']).toBe('"7"')
    expect(c.body).toEqual({ reason: '请尽快处理' })
    expect('message' in (c.body as Record<string, unknown>)).toBe(false)
    await remindWfInstance(U1, null, 2)
    expect(lastCall(fetchMock).body).toEqual({ reason: null })
    expect(lastCall(fetchMock).headers['If-Match']).toBe('"2"')
  })

  it('3fcbfd2：020 reason 空/纯空白/>500 与 050 reason >300 在 API 封装层本地拦截，不发出 HTTP 请求', async () => {
    const before = fetchMock.mock.calls.length
    for (const bad of ['', '   ', '　', 'x'.repeat(501)]) {
      await expect(resumeWfInstance(U3, bad, 5)).rejects.toThrow(/reason/)
    }
    await expect(remindWfInstance(U1, '理'.repeat(301), 5)).rejects.toThrow(/300/)
    expect(fetchMock.mock.calls.length).toBe(before)

    await remindWfInstance(U1, '理'.repeat(300), 5)
    expect(lastCall(fetchMock).body).toEqual({ reason: '理'.repeat(300) })
  })

  it('fa77e36：http 基座保留错误响应 details 与 Retry-After 头（供 412 current_row_version 与 429 冷却解析）', async () => {
    fetchMock.mockResolvedValueOnce(
      jsonRes(
        { request_id: 'req-rv', code: '10_050_REMIND_LIMIT', message: '催办过于频繁', status: 'failed', details: { retry_after_secs: 1500, retry_at: '2026-12-27T14:00:00Z' } },
        429,
        { 'Retry-After': '1500' },
      ),
    )
    const err429 = await remindWfInstance(U1, '催办', 3).catch((e) => e)
    expect(err429).toBeInstanceOf(ApiClientError)
    expect(err429).toMatchObject({ status: 429, code: '10_050_REMIND_LIMIT', retryAfter: '1500', details: { retry_after_secs: 1500, retry_at: '2026-12-27T14:00:00Z' } })

    fetchMock.mockResolvedValueOnce(
      jsonRes({ request_id: 'req-stale', code: 'STALE_VERSION', message: '版本已过期', status: 'failed', details: { current_row_version: 9 } }, 412),
    )
    const err412 = await simulateWfVersion(U2, { dept_id: U3, amount: '10.00', entity_id: U1, applicant_id: U3 }, 2).catch((e) => e)
    expect(err412).toBeInstanceOf(ApiClientError)
    expect(err412).toMatchObject({ status: 412, code: 'STALE_VERSION', details: { current_row_version: 9 } })
    expect(err412.retryAfter).toBeUndefined()
  })

  it('列表与详情 URL、游标分页 page 解析、记录筛选白名单与非法参数拦截', async () => {
    fetchMock.mockImplementation(async () => ok({ items: [{ id: U1 }], extra: 1 }, { has_more: true, next_cursor: 'cur-2' }, { ETag: '"7"' }))
    const p = await listWfTemplates({ resource: 'ct_version', active: true, owner_id: U2, limitHack: undefined }, { limit: 50, cursor: 'cur-1' })
    expect(p.items).toHaveLength(1)
    expect(p.hasMore).toBe(true)
    expect(p.nextCursor).toBe('cur-2')
    expect(p.requestId).toBe('req-wf-1')
    expect(lastCall(fetchMock).url).toContain('/api/v1/staff/records/wf-template?')
    expect(lastCall(fetchMock).url).toContain('resource=ct_version')
    expect(lastCall(fetchMock).url).toContain('active=true')
    expect(lastCall(fetchMock).url).toContain('limit=50')
    expect(lastCall(fetchMock).url).toContain('cursor=cur-1')
    expect(lastCall(fetchMock).url).not.toContain('limitHack')

    // 后端返回裸数组（非 items 包装）与空对象兜底
    fetchMock.mockImplementationOnce(async () => ok([{ id: U2 }]))
    expect((await listWfVersions({ state: 'draft' })).items[0].id).toBe(U2)
    fetchMock.mockImplementationOnce(async () => ok({}))
    fetchMock.mockImplementationOnce(async () => ok({}))
    expect((await listWfVersions({ state: 'draft' })).items).toEqual([])
    fetchMock.mockImplementationOnce(async () => ok({}, undefined))
    expect((await listWfVersions({ state: 'draft' })).hasMore).toBe(false)

    // 其余 13 类记录列表 kebab 路径与筛选白名单透传
    const others: Array<[string, () => Promise<unknown>]> = [
      ['wf-version', () => listWfVersions({ state: 'published', priority: 10 })],
      ['wf-node', () => listWfNodes({ version_id: U1, kind: 'approve' })],
      ['wf-edge', () => listWfEdges({ from_id: U1, to_id: U2 })],
      ['wf-simulation', () => listWfSimulations({ version_id: U1, passed: false })],
      ['wf-instance', () => listWfInstances({ state: 'processing', resource: 'ct_version' })],
      ['wf-step', () => listWfSteps({ instance_id: U1, round_no: 1 })],
      ['wf-delegation', () => listWfDelegations({ from_id: U1, to_id: U2 })],
      ['wf-task', () => listWfTasks({ instance_id: U1, state: 'pending', assignee_id: U2 })],
      ['wf-action', () => listWfActions({ instance_id: U1, action: 'approve' })],
      ['wf-attachment', () => listWfAttachments({ instance_id: U1, file_id: U2 })],
      ['wf-cc', () => listWfCcs({ instance_id: U1, read: 'false' })],
      ['wf-pause', () => listWfPauses({ instance_id: U1, kind: 'no_approver' })],
      ['wf-execution', () => listWfExecutions({ instance_id: U1, state: 'unknown' })],
    ]
    for (const [kebab, fn] of others) {
      await fn()
      expect(lastCall(fetchMock).url.startsWith(`/api/v1/staff/records/${kebab}?`)).toBe(true)
    }
    await expect(listWfTemplates({ hacker: '1' })).rejects.toThrow(/白名单内/)
    await expect(listWfTasks({ principal_id: U1 })).rejects.toThrow(/白名单内/)
    await expect(listWfNodes({ version_id: 'bad' })).rejects.toThrow(/UUID/)
    await expect(listWfCcs({ read: 'yes' })).rejects.toThrow(/true \/ false/)
    await expect(listWfVersions({ priority: '1.5' })).rejects.toThrow(/整数/)
    await expect(listWfVersions({ state: 'weird' })).rejects.toThrow(/允许闭集/)
    await expect(listWfTemplates({ code: 'x'.repeat(129) })).rejects.toThrow(/128/)
    await expect(listWfTemplates({}, { limit: 0 })).rejects.toThrow(/1～100/)
    await expect(listWfTemplates({}, { limit: 101 })).rejects.toThrow(/1～100/)
    await expect(listWfTemplates({}, { cursor: 'x'.repeat(513) })).rejects.toThrow(/512/)

    await listMyWfTasks({ due_before: '2026-12-30T10:00:00Z' }, { limit: 15 })
    expect(lastCall(fetchMock).url).toContain('/api/v1/staff/approval-tasks?')
    expect(lastCall(fetchMock).url).toContain('due_before=2026-12-30T10%3A00%3A00.000Z')
    expect(lastCall(fetchMock).url).toContain('limit=15')
    await expect(listMyWfTasks({ state: 'pending' } as never)).rejects.toThrow(/仅支持服务端筛选 due_before/)

    await listMyWfApplications({ state: 'return' })
    expect(lastCall(fetchMock).url).toBe('/api/v1/staff/me/applications?state=return&limit=20')
    await expect(listMyWfApplications({ state: 'bad' })).rejects.toThrow(/八态闭集/)

    await listMyWfCc({ read: false }, { limit: 5, cursor: 'c9' })
    expect(lastCall(fetchMock).url).toBe('/api/v1/staff/me/cc?read=false&limit=5&cursor=c9')
    await expect(listMyWfCc({ read: 'maybe' })).rejects.toThrow(/true \/ false/)

    await listWfApprovalsByObject('ct_version', U1, { limit: 30, cursor: 'c10' })
    expect(lastCall(fetchMock).url).toBe(`/api/v1/staff/objects/ct_version/${U1}/approvals?limit=30&cursor=c10`)
    await expect(listWfApprovalsByObject('ct_version', U1, { limit: 0 })).rejects.toThrow(/1～100/)

    await getWfVersionEditor(U1)
    expect(lastCall(fetchMock).url).toBe(`/api/v1/staff/workflow-versions/${U1}/editor`)

    const detailFns: Array<[string, (id: string) => Promise<{ data: unknown; etagVersion?: number }>]> = [
      ['wf-template', getWfTemplate],
      ['wf-version', getWfVersion],
      ['wf-node', getWfNode],
      ['wf-edge', getWfEdge],
      ['wf-simulation', getWfSimulation],
      ['wf-instance', getWfInstance],
      ['wf-step', getWfStep],
      ['wf-delegation', getWfDelegation],
      ['wf-task', getWfTask],
      ['wf-action', getWfAction],
      ['wf-attachment', getWfAttachment],
      ['wf-cc', getWfCc],
      ['wf-pause', getWfPause],
      ['wf-execution', getWfExecution],
    ]
    for (const [kebab, fn] of detailFns) {
      const r = await fn(U1)
      expect(lastCall(fetchMock).url).toBe(`/api/v1/staff/records/${kebab}/${U1}`)
      expect(r.etagVersion).toBe(7)
    }
    await expect(getWfTemplate('bad-id')).rejects.toThrow(/UUID/)
  })

  it('错误响应映射 ApiClientError（412/428/409/422 code、requestId、issues、ETag），弱网失败保留幂等键，成功后换键', async () => {
    fetchMock.mockRejectedValueOnce(new TypeError('socket hang up'))
    await expect(decideWfTask(U1, 'approve', 'ok', 3)).rejects.toMatchObject({ status: 0, code: 'NETWORK_ERROR' })
    const key1 = lastCall(fetchMock).headers['Idempotency-Key']
    expect(key1).toBeTruthy()

    // 内容不变重试沿用同一幂等键
    fetchMock.mockImplementationOnce(async () => fail(412, 'STALE_VERSION', '版本过期'))
    await expect(decideWfTask(U1, 'approve', 'ok', 3)).rejects.toBeInstanceOf(ApiClientError)
    expect(lastCall(fetchMock).headers['Idempotency-Key']).toBe(key1)

    // 内容改变则换幂等键（不触发 KEY_CONFLICT）
    fetchMock.mockImplementationOnce(async () => fail(412, 'STALE_VERSION', '版本过期'))
    await expect(decideWfTask(U1, 'approve', 'changed', 3)).rejects.toMatchObject({ status: 412, code: 'STALE_VERSION' })
    const key2 = lastCall(fetchMock).headers['Idempotency-Key']
    expect(key2).not.toBe(key1)

    fetchMock.mockImplementationOnce(async () => jsonRes({
      request_id: 'req-422',
      code: 'INVALID_FIELD',
      message: '字段错误',
      status: 'failed',
      errors: [{ field: 'reason', message: '必填', row: 0, code: 'REQ' }],
    }, 422))
    let caught: unknown
    try {
      await terminateWfInstance(U1, '', 2)
    } catch (e) {
      caught = e
    }
    expect(caught).toBeInstanceOf(ApiClientError)
    const ce = caught as ApiClientError
    expect(ce.status).toBe(422)
    expect(ce.code).toBe('INVALID_FIELD')
    expect(ce.requestId).toBe('req-422')
    expect(ce.issues[0]).toMatchObject({ field: 'reason', message: '必填', row: 0 })

    // 成功后同 scope 再次提交生成新幂等键（不同业务动作不复用旧键）
    const kBeforeSuccess = idempotencyKeys.peek('wf.instance.submit')
    expect(kBeforeSuccess).toBeUndefined()
    await submitWfApproval({ resource: 'ct_version', object_id: U1, action: 'a', source_version: 1, form: { a: 1 } })
    const firstKey = lastCall(fetchMock).headers['Idempotency-Key']
    await submitWfApproval({ resource: 'ct_version', object_id: U1, action: 'a', source_version: 1, form: { a: 1 } })
    const secondKey = lastCall(fetchMock).headers['Idempotency-Key']
    expect(secondKey).not.toBe(firstKey)
  })

  it('跨模块员工选择辅助 listOrgEmployeesForPicker 过滤离职/停用与非 UUID 行', async () => {
    fetchMock.mockImplementationOnce(async () => ok({
      items: [
        { id: U1, name: '张三', staff_no: 'E001', state: 'active' },
        { id: U2, staff_no: 'E002', state: 'probation' },
        { id: U3, name: '已离职', state: 'terminated' },
        { id: U1, name: '停用', state: 'disabled' },
        { id: 'bad', name: '坏ID', state: 'active' },
      ],
    }))
    const list = await listOrgEmployeesForPicker(500)
    expect(lastCall(fetchMock).url).toBe('/api/v1/staff/records/org-employee?limit=100')
    expect(list).toEqual([
      { id: U1, name: '张三', staffNo: 'E001', state: 'active' },
      { id: U2, name: 'E002', staffNo: 'E002', state: 'probation' },
    ])
    fetchMock.mockImplementationOnce(async () => ok([]))
    expect(await listOrgEmployeesForPicker(10)).toEqual([])
    expect(lastCall(fetchMock).url).toBe('/api/v1/staff/records/org-employee?limit=10')

    expect(API_WORKFLOW_COVERAGE.codes).toHaveLength(56)
    expect(API_WORKFLOW_COVERAGE.apiIds[0]).toBe('API-10-001')
    expect(API_WORKFLOW_COVERAGE.apiIds[55]).toBe('API-10-056')
  })
})
