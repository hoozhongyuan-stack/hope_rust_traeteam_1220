import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { createB3Context } from '@/composables/b3Context'
import { useSessionStore } from '@/stores/session'
import { getCt } from '@/lib/apiB3'
import { ApiClientError } from '@/lib/http'

vi.mock('@/lib/apiB3', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/apiB3')>()
  return { ...actual, getCt: vi.fn() }
})

function setupSession() {
  setActivePinia(createPinia())
  const session = useSessionStore()
  session.me = {
    account_id: 'acc1',
    realm: 'staff',
    employee_id: 'emp1',
    permissions: [
      { resource: 'ct_contract', action: 'sm0302-2-a03', api_id: 'API-03-019', code: 'api.03.019' },
      { resource: 'ct_contract', action: 'update', api_id: 'API-03-012', code: 'api.03.012' },
    ],
  } as never
}

describe('B3Context runWrite（对象 row_version → If-Match；412 双栏对照 / 428 刷新重取；权限 fail-closed）', () => {
  beforeEach(() => {
    setupSession()
    vi.mocked(getCt).mockReset()
  })

  it('从对象 row_version 生成 If-Match 版本号；成功后清理对照卡片并回调 onSuccess', async () => {
    const ctx = createB3Context()
    const send = vi.fn().mockResolvedValue({ legal_state: 'active' })
    const onSuccess = vi.fn()
    const res = await ctx.runWrite({
      ruleId: 'ct.contract.effect',
      resource: 'ct-contract',
      id: 'c1',
      row: { id: 'c1', row_version: 4 },
      send,
      onSuccess,
    })
    expect(send).toHaveBeenCalledTimes(1)
    expect(send).toHaveBeenCalledWith(4)
    expect(res).toEqual({ legal_state: 'active' })
    expect(onSuccess).toHaveBeenCalledWith({ legal_state: 'active' })
    expect(ctx.conflict.value).toBeNull()
    expect(vi.mocked(getCt)).not.toHaveBeenCalled()
  })

  it('412 旧版本进入双栏对照，确认后以服务端最新版本重提', async () => {
    const ctx = createB3Context()
    const send = vi
      .fn()
      .mockRejectedValueOnce(new ApiClientError(412, 'STALE_VERSION', '版本过旧'))
      .mockResolvedValueOnce({ legal_state: 'active' })
    vi.mocked(getCt).mockResolvedValue({ id: 'c1', row_version: 6, legal_state: 'pending', title: '合同一' })
    const onSuccess = vi.fn()
    await ctx.runWrite({
      ruleId: 'ct.contract.effect',
      resource: 'ct-contract',
      id: 'c1',
      row: { id: 'c1', row_version: 3, legal_state: 'pending', title: '合同一' },
      localBody: { legal_state: 'pending', title: '合同一' },
      send,
      onSuccess,
    })
    expect(send).toHaveBeenCalledWith(3)
    expect(ctx.conflict.value?.kind).toBe('conflict-412')
    expect(ctx.conflict.value?.latestVersion).toBe(6)
    expect(ctx.conflict.value?.rows.some((r) => r.key === 'row_version' && r.differs)).toBe(true)
    await ctx.conflict.value!.retryWithVersion(6)
    expect(send).toHaveBeenNthCalledWith(2, 6)
    expect(ctx.conflict.value).toBeNull()
    expect(onSuccess).toHaveBeenCalledWith({ legal_state: 'active' })
  })

  it('对象缺少 row_version 按 428 语义本地拦截并提示刷新重取（不发送业务请求）', async () => {
    const ctx = createB3Context()
    const send = vi.fn().mockResolvedValue({ ok: true })
    vi.mocked(getCt).mockResolvedValueOnce({ id: 'c1', row_version: 8 }).mockResolvedValueOnce({ id: 'c1', row_version: 9 })
    await ctx.runWrite({ ruleId: 'ct.contract.effect', resource: 'ct-contract', id: 'c1', row: { id: 'c1' }, send })
    expect(send).not.toHaveBeenCalled()
    expect(ctx.conflict.value?.kind).toBe('refresh-428')
    expect(ctx.conflict.value?.latestVersion).toBe(8)
    await ctx.conflict.value!.retryWithVersion(8)
    expect(send).toHaveBeenCalledWith(9)
    expect(ctx.conflict.value).toBeNull()
  })

  it('服务端返回 428 VERSION_REQUIRED 时展示刷新卡片并实时重取最新版本号重试', async () => {
    const ctx = createB3Context()
    const send = vi
      .fn()
      .mockRejectedValueOnce(new ApiClientError(428, 'VERSION_REQUIRED', '缺少 If-Match'))
      .mockResolvedValueOnce({ ok: true })
    vi.mocked(getCt).mockResolvedValueOnce({ id: 'c1', row_version: 5 }).mockResolvedValueOnce({ id: 'c1', row_version: 7 })
    await ctx.runWrite({ ruleId: 'ct.contract.effect', resource: 'ct-contract', id: 'c1', row: { id: 'c1', row_version: 2 }, send })
    expect(ctx.conflict.value?.kind).toBe('refresh-428')
    await ctx.conflict.value!.retryWithVersion(5)
    expect(send).toHaveBeenNthCalledWith(1, 2)
    expect(send).toHaveBeenNthCalledWith(2, 7)
  })

  it('无权限动作 fail-closed：零请求并返回 undefined；403 后锁定入口', async () => {
    const ctx = createB3Context()
    const send = vi.fn()
    const denied = await ctx.runWrite({ ruleId: 'ct.contract.deliveryStart', resource: 'ct-contract', id: 'c1', row: { row_version: 1 }, send, silent: true })
    expect(denied).toBeUndefined()
    expect(send).not.toHaveBeenCalled()
    expect(ctx.canDo('ct.contract.deliveryStart')).toBe(false)
    expect(ctx.canDo('ct.contract.effect')).toBe(true)
    expect(ctx.canDo('unknown.rule')).toBe(false)

    const send403 = vi.fn().mockRejectedValueOnce(new ApiClientError(403, 'FORBIDDEN', '无权限'))
    await ctx.runWrite({ ruleId: 'ct.contract.effect', resource: 'ct-contract', id: 'c1', row: { row_version: 1 }, send: send403, silent: true })
    expect(ctx.deniedRules.has('ct.contract.effect')).toBe(true)
    const again = vi.fn()
    await ctx.runWrite({ ruleId: 'ct.contract.effect', resource: 'ct-contract', id: 'c1', row: { row_version: 1 }, send: again, silent: true })
    expect(again).not.toHaveBeenCalled()
  })

  it('412 对照中存在掩码值时标记 hasMasked 防止掩码回填', async () => {
    const ctx = createB3Context()
    const send = vi.fn().mockRejectedValueOnce(new ApiClientError(412, 'STALE_VERSION', '冲突'))
    vi.mocked(getCt).mockResolvedValue({ id: 'c1', row_version: 2, title: '新标题', fixed_amount: '***' })
    await ctx.runWrite({
      ruleId: 'ct.contract.update',
      resource: 'ct-contract',
      id: 'c1',
      row: { id: 'c1', row_version: 1, title: '旧标题' },
      localBody: { title: '旧标题', fixed_amount: '***' },
      send,
    })
    expect(ctx.conflict.value?.kind).toBe('conflict-412')
    expect(ctx.conflict.value?.hasMasked).toBe(true)
  })

  it('guardedLoad 遇 403/404 记录禁用资源并调用 onError，不重复请求', async () => {
    const ctx = createB3Context()
    const apply = vi.fn()
    const onError = vi.fn()
    const loader = vi.fn().mockRejectedValue(new ApiClientError(404, '03_048_HIDDEN', '不可见'))
    const ok = await ctx.guardedLoad('detail:c1', loader, apply, onError)
    expect(ok).toBe(false)
    expect(apply).not.toHaveBeenCalled()
    expect(onError).toHaveBeenCalled()
    expect(ctx.forbiddenResources.has('detail:c1')).toBe(true)
    const second = await ctx.guardedLoad('detail:c1', loader, apply)
    expect(second).toBe(false)
    expect(loader).toHaveBeenCalledTimes(1)
  })
})
