import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ApiClientError, configureHttpSession, idempotencyKeys } from '@/lib/http'
import {
  TICKET_ACTION_ROUTE_CODES,
  assignTicket,
  buildSvcQuery,
  changePriority,
  createCharge,
  createStaffTicket,
  createSvcDef,
  getSvc,
  getSvcDetails,
  isAllowedTicketActionRoute,
  listLookupRecords,
  listSvc,
  patchSvcGroup,
  postAssignmentAction,
  postChargeAction,
  postDefTransition,
  postRatingCallback,
  postTicketAction,
  staffMessage,
  submitSolution,
  submitWorklog,
  ticketRowVersion,
  verifyTicketScope,
} from '../apiTicket'

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })
}

function ok(data: unknown, page?: Record<string, unknown>): Response {
  return jsonResponse({ request_id: 'r1', code: 'OK', message: 'ok', status: 'success', data, ...(page ? { page } : {}) })
}

describe('apiTicket：端点、If-Match 真实 row_version、动作路由白名单与幂等', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    vi.stubGlobal('fetch', fetchMock)
    fetchMock.mockReset()
    idempotencyKeys.reset()
    configureHttpSession({
      getCsrfToken: () => 'mem-csrf-token',
      onUnauthorized: vi.fn(),
      onCsrfFailed: vi.fn(),
    })
  })

  afterEach(() => {
    configureHttpSession(null)
    vi.unstubAllGlobals()
  })

  function lastCall(index = -1): { url: string; init: RequestInit; headers: Record<string, string>; body: Record<string, unknown> | null } {
    const [url, init] = fetchMock.mock.calls.at(index) as [string, RequestInit]
    return {
      url,
      init,
      headers: init.headers as Record<string, string>,
      body: init.body ? JSON.parse(String(init.body)) : null,
    }
  }

  it('ticketRowVersion 缺失/0/小数/负数抛本地 428；isAllowedTicketActionRoute 只认 5 码', () => {
    expect(ticketRowVersion({ row_version: 7 })).toBe(7)
    expect(ticketRowVersion({ row_version: '8' })).toBe(8)
    for (const bad of [null, undefined, {}, { row_version: 0 }, { row_version: -1 }, { row_version: 1.5 }, { row_version: 'abc' }]) {
      try {
        ticketRowVersion(bad as never)
        throw new Error('should have thrown')
      } catch (e) {
        expect(e).toBeInstanceOf(ApiClientError)
        expect((e as ApiClientError).status).toBe(428)
      }
    }
    expect(TICKET_ACTION_ROUTE_CODES).toEqual(['sm0505-1-a01', 'sm0505-1-a02', 'sm0505-1-a03', 'sm0505-1-a10', 'sm0505-1-a11'])
    expect(isAllowedTicketActionRoute('sm0505-1-a11')).toBe(true)
    for (const bad of ['sm0505-1-a04', 'sm0505-1-a05', 'sm0505-1-a06', 'sm0505-1-a07', 'sm0505-1-a08', 'sm0505-1-a09', 'sm0505-1-a12', 'sm0505-1-a15', 'hack']) {
      expect(isAllowedTicketActionRoute(bad)).toBe(false)
    }
  })

  it('动作路由 A04～A09/A12～A15 与越界分派/收费动作码在前端直接拦截（零 HTTP 请求）', async () => {
    for (const bad of ['sm0505-1-a04', 'sm0505-1-a05', 'sm0505-1-a06', 'sm0505-1-a07', 'sm0505-1-a08', 'sm0505-1-a09', 'sm0505-1-a12']) {
      await expect(postTicketAction('t1', bad, { reason: 'x' }, 2)).rejects.toThrow('A04')
    }
    await expect(postAssignmentAction('a1', 'sm0508-1-a09', { reason: 'x' }, 2)).rejects.toThrow('分派动作码')
    await expect(postChargeAction('c1', 'sm0517-1-a02', { reason: 'x' }, 2)).rejects.toThrow('收费动作码')
    expect(fetchMock).not.toHaveBeenCalled()
  })

  it('全部允许的 5 个工单动作码发往对应路径并携带 CSRF、幂等键与精确 If-Match', async () => {
    fetchMock.mockImplementation(() => Promise.resolve(ok({ ticket_id: 't1', status: 'working' })))
    for (const code of TICKET_ACTION_ROUTE_CODES) {
      await postTicketAction('t1', code, { reason: '办理', receiver_id: undefined }, 5)
      const c = lastCall()
      expect(c.url).toContain(`/api/v1/staff/actions/svc-ticket/t1/${code}`)
      expect(c.init.method).toBe('POST')
      expect(c.headers['X-CSRF-Token']).toBe('mem-csrf-token')
      expect(c.headers['If-Match']).toBe('"5"')
      expect(c.headers['Idempotency-Key']).toBeTruthy()
      expect(c.body).toEqual({ reason: '办理' })
    }
  })

  it('工单写接口透传 body、去掉 undefined、使用显式版本；核权与收费/工时/方案均正确', async () => {
    fetchMock.mockImplementation(() => Promise.resolve(ok({ id: 'x1' })))
    await createStaffTicket({ title: 't', urgency: '普通', extra: undefined })
    expect(lastCall().body).toEqual({ title: 't', urgency: '普通' })
    expect(lastCall().headers['If-Match']).toBe('"1"')

    await verifyTicketScope('t1', { reason: 'r', contract_id: undefined }, 11)
    expect(lastCall().url).toContain('/api/v1/staff/tickets/t1/scopes')
    expect(lastCall().headers['If-Match']).toBe('"11"')

    await assignTicket('t1', { group_id: 'g1', employee_id: 'e1', role: 'primary', reason: 'r' }, 12)
    expect(lastCall().url).toContain('/tickets/t1/assignments')

    await staffMessage('t1', { visibility: 'internal', body: '备注' }, 13)
    expect(lastCall().url).toContain('/tickets/t1/messages')

    await changePriority('t1', { priority: 'P1', reason: '升' }, 14)
    expect(lastCall().url).toContain('/tickets/t1/priority')

    await submitWorklog('t1', { starts_at: 'a', ends_at: 'b', content: 'c' }, 15)
    expect(lastCall().url).toContain('/tickets/t1/worklogs')

    await submitSolution('t1', { cause: 'a', solution: 'b', verification: 'c' }, 16)
    expect(lastCall().url).toContain('/tickets/t1/solutions')

    await createCharge('t1', { scope: 's', amount: '100' }, 17)
    expect(lastCall().url).toContain('/tickets/t1/charges')
    expect(lastCall().headers['If-Match']).toBe('"17"')
  })

  it('分派/收费动作码、定义创建/PATCH/启停迁移路径正确', async () => {
    fetchMock.mockImplementation(() => Promise.resolve(ok({ ok: true })))
    await postAssignmentAction('as1', 'sm0508-1-a01', { reason: '收' }, 4)
    expect(lastCall().url).toContain('/staff/actions/svc-assignment/as1/sm0508-1-a01')
    await postChargeAction('ch1', 'sm0517-1-a04', { reason: '核清' }, 9)
    expect(lastCall().url).toContain('/staff/actions/svc-charge/ch1/sm0517-1-a04')
    await createSvcDef('svc-group', { code: 'G', name: '组' })
    expect(lastCall().url).toContain('/staff/definitions/svc-group')
    await patchSvcGroup('g1', { name: '新名' }, 3)
    expect(lastCall().init.method).toBe('PATCH')
    expect(lastCall().headers['If-Match']).toBe('"3"')
    await postDefTransition('svc-group', 'g1', 'sm0501-1-a01', { reason: '停' }, 4)
    expect(lastCall().url).toContain('/staff/actions/svc-group/g1/sm0501-1-a01')
    await postDefTransition('svc-category', 'cat1', 'sm0503-1-a02', { reason: '启' }, 2)
    expect(lastCall().url).toContain('/staff/actions/svc-category/cat1/sm0503-1-a02')
    await postDefTransition('svc-incident', 'inc1', 'sm0504-1-a03', { reason: '归档' }, 6)
    expect(lastCall().url).toContain('/staff/actions/svc-incident/inc1/sm0504-1-a03')
  })

  it('回访幂等：显式 Idempotency-Key 连续两次请求完全复用同一键与精确 svc_rating.row_version', async () => {
    fetchMock.mockImplementation(() => Promise.resolve(ok({ callback: 'done', row_version: 5 })))
    await postRatingCallback('rt1', { callback_at: '2026-12-25T10:00:00Z', callback_result: '已回访' }, 4, 'fixed-callback-key-001')
    await postRatingCallback('rt1', { callback_at: '2026-12-25T10:00:00Z', callback_result: '已回访' }, 4, 'fixed-callback-key-001')
    const keys = fetchMock.mock.calls.map((c) => (c[1].headers as Record<string, string>)['Idempotency-Key'])
    expect(keys).toEqual(['fixed-callback-key-001', 'fixed-callback-key-001'])
    const vs = fetchMock.mock.calls.map((c) => (c[1].headers as Record<string, string>)['If-Match'])
    expect(vs).toEqual(['"4"', '"4"'])
    // 不显式传 key 时，不同对象生成不同键
    await postRatingCallback('rt2', { callback_at: '2026-12-25T10:00:00Z', callback_result: 'r' }, 1)
    expect(fetchMock.mock.calls[2]![1].headers['Idempotency-Key']).not.toBe('fixed-callback-key-001')
  })

  it('listSvc 清理空筛选、返回游标；getSvc 与 getSvcDetails 并发受控且记录失败项', async () => {
    expect(buildSvcQuery({ status: 'new', priority: '', active: true, x: null, y: undefined }, null, 15)).toEqual({
      status: 'new', active: true, limit: 15,
    })
    fetchMock.mockImplementation((input: string) => {
      const u = new URL(input, 'http://local')
      if (u.pathname.endsWith('/svc-ticket/ok1')) return Promise.resolve(ok({ id: 'ok1', title: 'A' }))
      if (u.pathname.endsWith('/svc-ticket/bad1')) return Promise.resolve(jsonResponse({ code: 'FORBIDDEN', message: '无权限' }, 403))
      return Promise.resolve(ok({ items: [{ id: 't1', row_version: 2 }] }, { has_more: true, next_cursor: 'cursor-xyz' }))
    })
    const p = await listSvc('svc-ticket', { status: 'new', priority: '' }, 'cur-0', 10)
    expect(p.items).toHaveLength(1)
    expect(p.hasMore).toBe(true)
    expect(p.nextCursor).toBe('cursor-xyz')
    expect(String(fetchMock.mock.calls[0]![0])).toContain('cursor=cur-0')
    expect(String(fetchMock.mock.calls[0]![0])).not.toContain('priority=')

    expect((await getSvc('svc-ticket', 'ok1')).title).toBe('A')
    const d = await getSvcDetails('svc-ticket', ['ok1', 'ok1', 'bad1', ''], 2)
    expect(d.byId.ok1.title).toBe('A')
    expect(d.failedIds).toEqual(['bad1'])

    fetchMock.mockResolvedValueOnce(ok({}))
    const p2 = await listSvc('svc-group', {})
    expect(p2.hasMore).toBe(false)
    expect(p2.nextCursor).toBeNull()
    expect(p2.items).toEqual([])
  })

  it('listLookupRecords 无权限零请求、403 转 forbidden 不抛错', async () => {
    const r1 = await listLookupRecords('crm-customer', 'API-02-079', () => false)
    expect(r1.forbidden).toBe(true)
    expect(fetchMock).not.toHaveBeenCalled()

    fetchMock.mockResolvedValueOnce(jsonResponse({ code: 'FORBIDDEN', message: '无权限' }, 403))
    const r2 = await listLookupRecords('crm-customer', 'API-02-079', () => true)
    expect(r2).toEqual({ items: [], forbidden: true })

    fetchMock.mockResolvedValueOnce(jsonResponse({ code: 'INTERNAL', message: '错' }, 500))
    const r3 = await listLookupRecords('crm-customer', 'API-02-079', () => true)
    expect(r3).toEqual({ items: [], forbidden: false })

    fetchMock.mockResolvedValueOnce(ok({ items: [{ id: 'c1' }] }))
    const r4 = await listLookupRecords('crm-customer', 'API-02-079', () => true)
    expect(r4.items).toHaveLength(1)
  })
})
