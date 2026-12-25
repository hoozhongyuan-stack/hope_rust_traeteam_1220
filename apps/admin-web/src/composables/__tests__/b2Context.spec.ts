import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { createB2Context } from '@/composables/b2Context'
import { useSessionStore } from '@/stores/session'
import { getRecord } from '@/lib/apiB2'
import { ApiClientError } from '@/lib/http'

vi.mock('@/lib/apiB2', () => ({
  getRecord: vi.fn(),
}))

describe('B2Context runTransition（If-Match 强制与 412/428 分支，TECH §14.8）', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    const session = useSessionStore()
    session.me = {
      account_id: 'acc1',
      realm: 'staff',
      permissions: [
        { resource: 'cms_domain', action: 'create', api_id: 'API-01-012' },
        { resource: 'cms_page', action: 'create', api_id: 'API-01-030' },
        { resource: 'cms_page', action: 'update', api_id: 'API-01-035' },
        { resource: 'crm_customer', action: 'update', api_id: 'API-02-031' },
        { resource: 'crm_customer', action: 'list', api_id: 'API-02-079' },
      ],
    } as never
    vi.mocked(getRecord).mockReset()
  })

  it('runTransition 从当前对象 row 取 row_version 传 If-Match，成功后清理对照卡片并回调 onSuccess', async () => {
    const ctx = createB2Context()
    const send = vi.fn().mockResolvedValue({ ok: true })
    const onSuccess = vi.fn()

    const res = await ctx.runTransition('domain.reverify', {
      resource: 'cms-domain',
      id: 'd1',
      row: { id: 'd1', row_version: 4, verify_state: 'failed' },
      send,
      onSuccess,
    })

    expect(send).toHaveBeenCalledTimes(1)
    expect(send).toHaveBeenCalledWith(4)
    expect(res).toEqual({ ok: true })
    expect(onSuccess).toHaveBeenCalledWith({ ok: true })
    expect(ctx.conflict.value).toBeNull()
    expect(vi.mocked(getRecord)).not.toHaveBeenCalled()
  })

  it('412 旧版本进入双栏对照卡片，确认重试时使用 latestVersion 调用 retryTask 并回调成功', async () => {
    const ctx = createB2Context()
    const send = vi
      .fn()
      .mockRejectedValueOnce(new ApiClientError(412, 'STALE_VERSION', '版本过旧'))
      .mockResolvedValueOnce({ ok: true, retried: true })
    vi.mocked(getRecord).mockResolvedValue({ id: 'd1', row_version: 6, verify_state: 'pending' })
    const onSuccess = vi.fn()

    await ctx.runTransition('domain.reverify', {
      resource: 'cms-domain',
      id: 'd1',
      row: { id: 'd1', row_version: 3 },
      send,
      onSuccess,
    })

    expect(send).toHaveBeenCalledWith(3)
    expect(ctx.conflict.value).not.toBeNull()
    expect(ctx.conflict.value?.kind).toBe('conflict-412')
    expect(ctx.conflict.value?.latestVersion).toBe(6)

    await ctx.conflict.value!.retryWithVersion(6)
    expect(send).toHaveBeenNthCalledWith(2, 6)
    expect(ctx.conflict.value).toBeNull()
    expect(onSuccess).toHaveBeenCalledWith({ ok: true, retried: true })
  })

  it('428 缺版本号展示刷新重取提示，点击重试时实时重新拉取最新版本号再发送（不沿用旧值）', async () => {
    const ctx = createB2Context()
    const send = vi
      .fn()
      .mockRejectedValueOnce(new ApiClientError(428, 'VERSION_REQUIRED', '缺少 If-Match'))
      .mockResolvedValueOnce({ ok: true })
    // 第一次预读返回 8，点击「刷新重取」时再拉一次返回 9 -> 应使用 9 重试
    vi.mocked(getRecord)
      .mockResolvedValueOnce({ id: 'd1', row_version: 8 })
      .mockResolvedValueOnce({ id: 'd1', row_version: 9 })
    const onSuccess = vi.fn()

    await ctx.runTransition('page.online', {
      resource: 'cms-page',
      id: 'p1',
      row: { id: 'p1', row_version: 3 },
      send,
      onSuccess,
    })

    expect(ctx.conflict.value?.kind).toBe('refresh-428')
    expect(ctx.conflict.value?.latestVersion).toBe(8)

    await ctx.conflict.value!.retryWithVersion(8)
    expect(send).toHaveBeenNthCalledWith(1, 3)
    expect(send).toHaveBeenNthCalledWith(2, 9) // 实时重拉到的 v9，而非点击时的缓存 v8
    expect(ctx.conflict.value).toBeNull()
    expect(onSuccess).toHaveBeenCalledWith({ ok: true })
  })

  it('412 对照存在服务端掩码值时标记 hasMasked 并禁一键重提（保留安全语义）', async () => {
    const ctx = createB2Context()
    const send = vi.fn().mockRejectedValueOnce(new ApiClientError(412, 'STALE_VERSION', '冲突'))
    vi.mocked(getRecord).mockResolvedValue({ id: 'c1', row_version: 2, name: '张三', phone: '138****0000' })

    await ctx.runTransition('customer.update', {
      resource: 'crm-customer',
      id: 'c1',
      row: { id: 'c1', row_version: 1 },
      send,
      extraLocal: { phone: '13900000000' },
    })
    expect(ctx.conflict.value?.kind).toBe('conflict-412')
    expect(ctx.conflict.value?.hasMasked).toBe(true)
  })
})
