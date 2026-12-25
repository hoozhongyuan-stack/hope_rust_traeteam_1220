import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { configureHttpSession } from '@/lib/http'
import { getPm, listPm, loadContractFacts, pmApi, pmVersionOf } from '@/lib/apiProject'

const U1 = '11111111-1111-4111-8111-111111111111'
const U2 = '22222222-2222-4222-8222-222222222222'
const U3 = '33333333-3333-4333-8333-333333333333'

interface Captured {
  url: string
  method: string
  headers: Record<string, string>
  body?: string
}

let captured: Captured[] = []
type RouteHandler = (url: URL, method: string, body: unknown) => { status: number; body: unknown }
let router: RouteHandler = () => ({ status: 200, body: { code: 'OK', data: {} } })

function mockFetch() {
  return vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const headers: Record<string, string> = {}
    const raw = (init?.headers || {}) as Record<string, string>
    for (const [k, v] of Object.entries(raw)) headers[k.toLowerCase()] = v
    const url = new URL(String(input), 'http://localhost')
    const method = String(init?.method || 'GET').toUpperCase()
    captured.push({ url: String(input), method, headers, body: init?.body as string | undefined })
    let parsedBody: unknown = undefined
    if (typeof init?.body === 'string') {
      try {
        parsedBody = JSON.parse(init.body)
      } catch {
        parsedBody = init.body
      }
    }
    const res = router(url, method, parsedBody)
    const respHeaders = new Headers({ 'content-type': 'application/json' })
    const text = JSON.stringify(res.body)
    return {
      ok: res.status >= 200 && res.status < 300,
      status: res.status,
      headers: respHeaders,
      text: async () => text,
    } as unknown as Response
  })
}

beforeEach(() => {
  captured = []
  router = () => ({ status: 200, body: { code: 'OK', data: {} } })
  vi.stubGlobal('fetch', mockFetch())
  configureHttpSession({
    getCsrfToken: () => 'csrf-pm-token',
    onUnauthorized: () => {},
    onCsrfFailed: () => {},
  })
})

afterEach(() => {
  configureHttpSession(null)
  vi.unstubAllGlobals()
})

describe('apiProject 模块 04 契约对接', () => {
  it('pmVersionOf 取 row_version，缺失/非法抛 428 VERSION_REQUIRED', () => {
    expect(pmVersionOf({ row_version: 7 })).toBe(7)
    for (const bad of [null, {}, { row_version: 0 }, { row_version: 2.5 }, { row_version: '3' }]) {
      try {
        pmVersionOf(bad)
        throw new Error('should throw')
      } catch (err) {
        expect((err as { status?: number }).status).toBe(428)
        expect((err as { code?: string }).code).toBe('VERSION_REQUIRED')
      }
    }
  })

  it('listPm / getPm 走 pm-* 通用记录接口并返回分页游标', async () => {
    router = () => ({
      status: 200,
      body: {
        code: 'OK',
        data: { items: [{ id: U1, project_no: 'PM-1' }, 'bad'] },
        page: { has_more: true, next_cursor: 'c:1:x' },
      },
    })
    const res = await listPm('pm-project', { contract_id: U1, status: 'running', limit: 20, cursor: 'c:0:y' })
    expect(res.items).toHaveLength(1)
    expect(res.items[0]?.project_no).toBe('PM-1')
    expect(res.hasMore).toBe(true)
    expect(res.nextCursor).toBe('c:1:x')
    expect(captured[0]?.method).toBe('GET')
    expect(captured[0]?.url).toContain('/api/v1/staff/records/pm-project?')
    expect(captured[0]?.url).toContain(`contract_id=${U1}`)
    expect(captured[0]?.url).toContain('status=running')
    expect(captured[0]?.headers['x-csrf-token']).toBe('csrf-pm-token')

    router = () => ({ status: 200, body: { code: 'OK', data: { items: [] } } })
    expect(await listPm('pm-task')).toEqual({ items: [], hasMore: false, nextCursor: null })

    router = () => ({ status: 200, body: { code: 'OK', data: { id: U1, row_version: 2 } } })
    expect((await getPm('pm-task', U1)).row_version).toBe(2)
    expect(captured[captured.length - 1]?.url).toBe(`/api/v1/staff/records/pm-task/${U1}`)
  })

  it('全部 pmApi 写接口携带 If-Match、Idempotency-Key、内存 CSRF，方法/路径与后端对齐', async () => {
    router = () => ({ status: 200, body: { code: 'OK', data: { ok: true } } })
    const v = 3
    await pmApi.createProject({ contract_id: U1, name: 'p', scopes: [], early_approval_id: undefined })
    await pmApi.createMilestone(U1, { code: 'M1' }, v)
    await pmApi.createRequirement(U1, { title: 'r' }, v)
    await pmApi.createTask(U1, { title: 't' }, v)
    await pmApi.createWorklog(U2, { hours: '2' }, v)
    await pmApi.createRisk(U1, { severity: '高' }, v)
    await pmApi.createChange(U1, { delta: '0' }, v)
    await pmApi.createDefect(U1, { severity: '阻断' }, v)
    await pmApi.createDeployment(U1, { rollback_plan: 'r' }, v)
    await pmApi.createDelivery(U1, { code: 'D' }, v)
    await pmApi.createAcceptance(U1, { due_on: '2026-01-20' }, v)
    await pmApi.createHandover(U1, { group_id: U2 }, v)
    await pmApi.createTemplate({ code: 'T', spec: {} })
    await pmApi.patchProject(U1, { name: 'n' }, v)
    await pmApi.patchTask(U2, { title: 't' }, v)
    await pmApi.transition('pm-project', U1, 'sm0401-1-a02', { reason: '开工' }, v)

    const expected: Array<[string, string]> = [
      ['POST', '/api/v1/staff/projects'],
      ['POST', `/api/v1/staff/projects/${U1}/milestones`],
      ['POST', `/api/v1/staff/projects/${U1}/requirements`],
      ['POST', `/api/v1/staff/projects/${U1}/tasks`],
      ['POST', `/api/v1/staff/tasks/${U2}/worklogs`],
      ['POST', `/api/v1/staff/projects/${U1}/risks`],
      ['POST', `/api/v1/staff/projects/${U1}/changes`],
      ['POST', `/api/v1/staff/projects/${U1}/defects`],
      ['POST', `/api/v1/staff/projects/${U1}/deployments`],
      ['POST', `/api/v1/staff/projects/${U1}/deliveries`],
      ['POST', `/api/v1/staff/projects/${U1}/acceptances`],
      ['POST', `/api/v1/staff/projects/${U1}/handovers`],
      ['POST', '/api/v1/staff/definitions/pm-template'],
      ['PATCH', `/api/v1/staff/records/pm-project/${U1}`],
      ['PATCH', `/api/v1/staff/records/pm-task/${U2}`],
      ['POST', `/api/v1/staff/actions/pm-project/${U1}/sm0401-1-a02`],
    ]
    expect(captured.map((c) => [c.method, new URL(c.url, 'http://x').pathname])).toEqual(expected)
    for (const c of captured) {
      expect(c.headers['idempotency-key'], c.url).toBeTruthy()
      expect(c.headers['x-csrf-token'], c.url).toBe('csrf-pm-token')
    }
    // createProject/createTemplate 使用版本 1；子创建/补丁/流转使用对象 row_version
    expect(captured[0]?.headers['if-match']).toBe('"1"')
    expect(captured[12]?.headers['if-match']).toBe('"1"')
    expect(captured[1]?.headers['if-match']).toBe('"3"')
    expect(captured[4]?.headers['if-match']).toBe('"3"')
    expect(captured[13]?.headers['if-match']).toBe('"3"')
    expect(captured[15]?.headers['if-match']).toBe('"3"')
    // undefined 字段被剔除，不发送空 early_approval_id
    expect(captured[0]?.body).toBe(JSON.stringify({ contract_id: U1, name: 'p', scopes: [] }))
    // 网关 412/404 透传为 ApiClientError
    router = () => ({ status: 412, body: { code: 'STALE_VERSION', message: '版本过期' } })
    await expect(pmApi.patchTask(U2, { title: 't' }, 1)).rejects.toMatchObject({ status: 412, code: 'STALE_VERSION' })
  })

  it('pmApi 列表与详情方法映射到对应 pm-* 资源', async () => {
    router = () => ({ status: 200, body: { code: 'OK', data: { items: [], id: U1 } } })
    const calls: Array<() => Promise<unknown>> = [
      () => pmApi.listProjects(),
      () => pmApi.getProject(U1),
      () => pmApi.listScopes(),
      () => pmApi.getScope(U1),
      () => pmApi.listMembers(),
      () => pmApi.getMember(U1),
      () => pmApi.listTemplates(),
      () => pmApi.getTemplate(U1),
      () => pmApi.listMilestones(),
      () => pmApi.getMilestone(U1),
      () => pmApi.listRequirements(),
      () => pmApi.getRequirement(U1),
      () => pmApi.listTasks(),
      () => pmApi.getTask(U1),
      () => pmApi.listDependencies(),
      () => pmApi.getDependency(U1),
      () => pmApi.listWorklogs(),
      () => pmApi.getWorklog(U1),
      () => pmApi.listRisks(),
      () => pmApi.getRisk(U1),
      () => pmApi.listChanges(),
      () => pmApi.getChange(U1),
      () => pmApi.listDefects(),
      () => pmApi.getDefect(U1),
      () => pmApi.listDeployments(),
      () => pmApi.getDeployment(U1),
      () => pmApi.listDeliveries(),
      () => pmApi.getDelivery(U1),
      () => pmApi.listAcceptances(),
      () => pmApi.getAcceptance(U1),
      () => pmApi.listAcceptItems(),
      () => pmApi.getAcceptItem(U1),
      () => pmApi.listHandovers(),
      () => pmApi.getHandover(U1),
      () => pmApi.listEvents(),
      () => pmApi.getEvent(U1),
    ]
    for (const c of calls) await c()
    const resources = captured.map((c) => new URL(c.url, 'http://x').pathname)
    expect(resources).toContain('/api/v1/staff/records/pm-accept-item')
    expect(resources).toContain(`/api/v1/staff/records/pm-event/${U1}`)
    expect(resources).toContain('/api/v1/staff/records/pm-handover')
    expect(resources.filter((p) => p.includes('/pm-')).length).toBe(36)
  })

  it('loadContractFacts 读取主合同、生效版本收款约定与 CT-06 触发/调整/节点事实', async () => {
    router = (url, method) => {
      const p = url.pathname
      if (p === `/api/v1/staff/records/ct-contract/${U1}`) {
        return { status: 200, body: { code: 'OK', data: { id: U1, contract_no: 'HT-1', title: '合同一' } } }
      }
      if (p === '/api/v1/staff/records/ct-version') {
        expect(url.searchParams.get('contract_id')).toBe(U1)
        expect(url.searchParams.get('state')).toBe('active')
        return { status: 200, body: { code: 'OK', data: { items: [{ id: U2 }] } } }
      }
      if (p === `/api/v1/staff/records/ct-version/${U2}`) {
        return {
          status: 200,
          body: { code: 'OK', data: { id: U2, revision: 2, state: 'active', payment_terms: [{ installment: 1, amount: '50000.00', trigger: '上线', term_days: 10 }] } },
        }
      }
      if (p === '/api/v1/staff/records/ct-event') {
        expect(url.searchParams.get('version_id')).toBe(U2)
        return { status: 200, body: { code: 'OK', data: { items: [{ id: U3 }, { id: '44444444-4444-4444-8444-444444444444' }] } } }
      }
      if (p === `/api/v1/staff/records/ct-event/${U3}`) {
        return { status: 200, body: { code: 'OK', data: { id: U3, kind: 'installment_trigger', event_key: 'ct_installment_trigger:c:v:1', facts: { installment: 1, amount: '50000.00', source: 'pm_deployment' } } } }
      }
      if (p === '/api/v1/staff/records/ct-event/44444444-4444-4444-8444-444444444444') {
        return { status: 200, body: { code: 'OK', data: { id: '44444444-4444-4444-8444-444444444444', kind: 'notify', event_key: 'ct_notify:x' } } }
      }
      return { status: 404, body: { code: 'NOT_FOUND', message: 'not found' } }
    }
    const bundle = await loadContractFacts(U1)
    expect(bundle.errors).toEqual([])
    expect(bundle.contract?.contract_no).toBe('HT-1')
    expect(bundle.version?.revision).toBe(2)
    expect(bundle.paymentTerms).toHaveLength(1)
    expect(bundle.facts.map((f) => f.kind)).toEqual(['installment_trigger'])
  })

  it('loadContractFacts 在缺少合同/无生效版本/读取受限时返回如实的 errors', async () => {
    const empty = await loadContractFacts('')
    expect(empty.errors[0]).toContain('未关联主合同')
    expect(empty.contract).toBeNull()

    router = () => ({ status: 404, body: { code: '03_048_HIDDEN', message: '隐藏' } })
    const hidden = await loadContractFacts(U1)
    expect(hidden.errors[0]).toContain('主合同读取受限')

    router = (url) => {
      if (url.pathname === `/api/v1/staff/records/ct-contract/${U1}`) {
        return { status: 200, body: { code: 'OK', data: { id: U1, contract_no: 'HT-1' } } }
      }
      if (url.pathname === '/api/v1/staff/records/ct-version') {
        return { status: 200, body: { code: 'OK', data: { items: [] } } }
      }
      return { status: 404, body: { code: 'NOT_FOUND' } }
    }
    const noActive = await loadContractFacts(U1)
    expect(noActive.errors.join(';')).toContain('暂无生效版本')

    router = (url) => {
      if (url.pathname === `/api/v1/staff/records/ct-contract/${U1}`) {
        return { status: 200, body: { code: 'OK', data: { id: U1, contract_no: 'HT-1' } } }
      }
      return { status: 403, body: { code: 'FORBIDDEN', message: '无权限' } }
    }
    const denied = await loadContractFacts(U1)
    expect(denied.errors.join(';')).toContain('读取受限')
  })
})
