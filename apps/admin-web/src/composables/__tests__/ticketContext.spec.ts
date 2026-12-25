import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { ApiClientError } from '@/lib/http'
import { createTicketContext } from '@/composables/ticketContext'
import { useSessionStore } from '@/stores/session'

vi.mock('element-plus', () => ({
  ElMessage: { success: vi.fn(), warning: vi.fn(), error: vi.fn() },
}))

function setupMe(apiIds: string[]) {
  setActivePinia(createPinia())
  const session = useSessionStore()
  session.me = {
    account_id: 'acc1',
    realm: 'staff',
    employee_id: 'emp1',
    permissions: apiIds.map((api_id) => ({ api_id, resource: 'svc_ticket', action: 'x', code: api_id.toLowerCase().replace(/-/g, '.') })),
  } as never
  return session
}

describe('ticketContext：fail-closed、412 双栏对照确认重提、428 刷新、403 锁定与受保护加载', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    setupMe(['API-05-006', 'API-05-030'])
  })

  it('无权限点规则未调用 send（零业务写请求），并给出权限裁剪原因', async () => {
    setupMe([])
    const ctx = createTicketContext()
    const send = vi.fn()
    const res = await ctx.runWrite({ ruleId: 'ticket.verifyScope', label: '核权', row: { row_version: 3 }, send })
    expect(res).toBeUndefined()
    expect(send).not.toHaveBeenCalled()
    expect(ctx.lastError.value?.code).toBe('PERMISSION_PRUNED')
  })

  it('row_version 缺失时本地按 428 处理：不发请求，调用 refetch 获取最新版本并支持确认后重提', async () => {
    const ctx = createTicketContext()
    const send = vi.fn().mockResolvedValue({ ok: true })
    const refetch = vi.fn().mockResolvedValue({ id: 't1', status: 'new', row_version: 6 })
    await ctx.runWrite({ ruleId: 'ticket.accept', label: '受理', row: { id: 't1' }, send, refetch })
    expect(send).not.toHaveBeenCalled()
    expect(refetch).toHaveBeenCalledTimes(1)
    expect(ctx.conflict.value?.kind).toBe('refresh-428')
    expect(ctx.conflict.value?.latestVersion).toBe(6)

    await ctx.conflict.value!.retry!()
    expect(send).toHaveBeenCalledTimes(1)
    expect(send).toHaveBeenCalledWith(6)
    expect(ctx.conflict.value).toBeNull()
  })

  it('412 STALE_VERSION 进入双栏对照，不自动重放；确认 retry 才用最新版本重提', async () => {
    const ctx = createTicketContext()
    const send = vi
      .fn()
      .mockRejectedValueOnce(new ApiClientError(412, 'STALE_VERSION', '版本过期'))
      .mockResolvedValueOnce({ ticket_id: 't1', status: 'queued' })
    const refetch = vi.fn().mockResolvedValue({ id: 't1', status: 'working', row_version: 9 })
    await ctx.runWrite({
      ruleId: 'ticket.accept',
      label: '受理',
      row: { id: 't1', status: 'new', row_version: 3 },
      localCompare: { status: 'new' },
      send,
      refetch,
      onSuccess: undefined,
    })
    expect(send).toHaveBeenCalledTimes(1)
    expect(send).toHaveBeenLastCalledWith(3)
    expect(refetch).toHaveBeenCalledTimes(1)
    expect(ctx.conflict.value?.kind).toBe('conflict-412')
    expect(ctx.lastError.value?.kind).toBe('conflict-412')

    await ctx.conflict.value!.retry!()
    expect(send).toHaveBeenCalledTimes(2)
    expect(send).toHaveBeenLastCalledWith(9)
    expect(ctx.conflict.value).toBeNull()
  })

  it('并发防重：busy 期间第二次写操作被拦截不发请求', async () => {
    const ctx = createTicketContext()
    let release!: () => void
    const first = ctx.runWrite({
      ruleId: 'ticket.accept',
      label: '受理',
      row: { row_version: 1 },
      send: () => new Promise((resolve) => { release = () => resolve({ ok: 1 }) }),
    })
    await new Promise((r) => setTimeout(r, 5))
    const second = await ctx.runWrite({ ruleId: 'ticket.accept', label: '受理', row: { row_version: 1 }, send: vi.fn().mockResolvedValue({}) })
    expect(second).toBeUndefined()
    release()
    await first
  })

  it('403 非 CSRF 锁定规则防重复越权；CSRF_FAILED 403 不锁定规则；成功回调 onSuccess 与自定义成功文案', async () => {
    const ctx = createTicketContext()
    const send403 = vi.fn().mockRejectedValue(new ApiClientError(403, 'FORBIDDEN', '拒绝'))
    await ctx.runWrite({ ruleId: 'ticket.accept', label: '受理', row: { row_version: 1 }, send: send403 })
    expect(send403).toHaveBeenCalledTimes(1)
    expect(ctx.deniedRules.has('ticket.accept')).toBe(true)
    await ctx.runWrite({ ruleId: 'ticket.accept', label: '受理', row: { row_version: 1 }, send: send403 })
    expect(send403).toHaveBeenCalledTimes(1) // 第二次不发请求

    const csrfFail = vi.fn().mockRejectedValue(new ApiClientError(403, 'CSRF_FAILED', '防伪失败'))
    await ctx.runWrite({ ruleId: 'ticket.verifyScope', label: '核权', row: { row_version: 1 }, send: csrfFail })
    expect(ctx.deniedRules.has('ticket.verifyScope')).toBe(false)

    const onSuccess = vi.fn()
    const freshCtx = createTicketContext()
    await freshCtx.runWrite({
      ruleId: 'ticket.accept',
      label: '受理',
      row: { row_version: 2 },
      send: vi.fn().mockResolvedValue({ status: 'queued' }),
      successText: (r: { status?: string }) => `状态已更新为 ${r.status}`,
      onSuccess,
    })
    expect(onSuccess).toHaveBeenCalledTimes(1)
  })

  it('guardedLoad 缓存 403 资源封禁避免反复请求，其他错误记录后可重试；refetch 失败显示原错误', async () => {
    const ctx = createTicketContext()
    const loader = vi.fn().mockRejectedValue(new ApiClientError(403, 'FORBIDDEN', '无权限'))
    expect(await ctx.guardedLoad('svc-clock', loader)).toBe(false)
    expect(await ctx.guardedLoad('svc-clock', loader)).toBe(false)
    expect(loader).toHaveBeenCalledTimes(1)

    const loader500 = vi.fn().mockRejectedValueOnce(new Error('500')).mockResolvedValueOnce(undefined)
    expect(await ctx.guardedLoad('svc-ticket', loader500)).toBe(false)
    expect(await ctx.guardedLoad('svc-ticket', loader500)).toBe(true)
    expect(ctx.resourceErrors['svc-ticket']).toBeUndefined()

    const ctx2 = createTicketContext()
    await ctx2.runWrite({
      ruleId: 'ticket.accept',
      label: '受理',
      row: { id: 't', row_version: 1 },
      send: vi.fn().mockRejectedValue(new ApiClientError(412, 'STALE_VERSION', '冲突')),
      refetch: vi.fn().mockRejectedValue(new Error('refetch failed')),
    })
    expect(ctx2.conflict.value).toBeNull()
  })
})
