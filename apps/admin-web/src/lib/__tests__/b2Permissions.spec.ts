import { describe, expect, it, vi } from 'vitest'
import type { MeInfo } from '@/types/api'
import { ApiClientError } from '@/lib/http'
import {
  B2_ACTION_RULES,
  containsUnsafeMarkup,
  decideAction,
  isSafeInternalRedirect,
  isValidDomainHost,
  normalizeHost,
  runGuardedAction,
} from '@/lib/b2Permissions'

function makeMe(perms: Array<Record<string, string>>): MeInfo {
  return {
    account_id: 'acc-1',
    employee_id: 'emp-1',
    realm: 'staff',
    display_name: '测试用户',
    permissions: perms.map((p, i) => ({ id: String(i), api_id: p.api_id || '', code: p.code || '', resource: p.resource || '', action: p.action || '' })),
  } as unknown as MeInfo
}

describe('B2 权限守卫 b2Permissions.ts（fail-closed + 403 锁定 + 契约禁用）', () => {
  it('decideAction 拒绝未登记动作、内存已锁定动作与未登录；P2 放开项不再 contract-gap', () => {
    const admin = makeMe([{ resource: '*', action: '*' }])
    expect(decideAction(admin, 'not.existed.rule').allowed).toBe(false)
    expect(decideAction(admin, 'not.existed.rule').mode).toBe('denied')

    // 此前 6 个 contractGap 规则全部放开为真实可执行规则（真实 me.permissions 投影目录点，不投 * 通配）
    const fullCatalog = makeMe([
      { api_id: 'API-01-012', resource: 'cms_domain', action: 'create' },
      { api_id: 'API-01-084', resource: 'cms_domain', action: 'list' },
      { api_id: 'API-01-085', resource: 'cms_page', action: 'list' },
      { api_id: 'API-01-030', resource: 'cms_page', action: 'create' },
      { api_id: 'API-02-031', resource: 'crm_customer', action: 'update' },
      { api_id: 'API-02-033', resource: 'crm_opportunity', action: 'update' },
      { api_id: 'API-02-003', resource: 'crm_lead', action: 'assign' },
    ])
    for (const rid of ['domain.unbind', 'cmsDir.create', 'cmsDir.sort', 'crmMerge.submit', 'demo.create', 'pipeline.create']) {
      const d = decideAction(fullCatalog, rid)
      expect(d.allowed).toBe(true)
      expect(d.mode).not.toBe('contract-gap')
    }
    expect(decideAction(admin, 'pipeline.create').allowed).toBe(false)

    expect(decideAction(admin, 'lead.create', new Set(['lead.create'])).mode).toBe('denied')
    expect(decideAction(null, 'lead.create').mode).toBe('no-permission')
  })

  it('P2 权限裁剪口径：crmMerge/demo 走 exact 目录对，配置写用 API-02-003 隔离普通销售', () => {
    // crmMerge.submit 需 crm_customer:update
    expect(decideAction(makeMe([{ resource: 'crm_customer', action: 'update', api_id: 'API-02-031' }]), 'crmMerge.submit').mode).toBe('exact')
    expect(decideAction(makeMe([{ api_id: 'API-02-079', resource: 'crm_customer', action: 'list' }]), 'crmMerge.submit').allowed).toBe(false)

    // demo.create 需 crm_opportunity:update
    expect(decideAction(makeMe([{ resource: 'crm_opportunity', action: 'update' }]), 'demo.create').allowed).toBe(true)
    expect(decideAction(makeMe([{ resource: 'crm_demo', action: 'read' }]), 'demo.create').allowed).toBe(false)

    // 配置写：sales（无 API-02-003）拒绝，主管（有 API-02-003）proxy 放行
    const salesLike = makeMe([
      { api_id: 'API-02-078', resource: 'crm_lead', action: 'list' },
      { api_id: 'API-02-031', resource: 'crm_customer', action: 'update' },
    ])
    for (const rid of ['routeRule.create', 'routeRule.enable', 'routeMember.create', 'pipeline.create', 'pipeline.disable', 'stage.create']) {
      expect(decideAction(salesLike, rid).allowed).toBe(false)
      expect(decideAction(makeMe([{ api_id: 'API-02-003', resource: 'crm_lead', action: 'assign' }]), rid).mode).toBe('proxy')
    }

    // 坐席回复代理权限：持 cms_chat:read（API-01-008）入口可见
    expect(decideAction(makeMe([{ api_id: 'API-01-008', resource: 'cms_chat', action: 'read' }]), 'chat.reply').allowed).toBe(true)
    // 客户成员管理：严格映射目录 API-01-132/133/134（不再错配 API-09-087/088），exact 模式
    expect(decideAction(makeMe([{ api_id: 'API-01-132' }]), 'portalMember.read')).toMatchObject({ allowed: true, mode: 'exact' })
    expect(decideAction(makeMe([{ api_id: 'API-01-133' }]), 'portalMember.update')).toMatchObject({ allowed: true, mode: 'exact' })
    expect(decideAction(makeMe([{ api_id: 'API-01-134' }]), 'portalMember.disable')).toMatchObject({ allowed: true, mode: 'exact' })
    expect(decideAction(makeMe([{ api_id: 'API-09-087' }]), 'portalMember.read').allowed).toBe(false)
    expect(decideAction(makeMe([{ api_id: 'API-09-087' }]), 'portalMember.disable').allowed).toBe(false)
    expect(decideAction(makeMe([]), 'portalMember.disable').allowed).toBe(false)

    // 所有 B2_ACTION_RULES 中均不再残留 contractGap（P2 全部挂载）
    for (const [, rule] of B2_ACTION_RULES) expect(rule.contractGap).toBeUndefined()
  })

  it('exact 规则支持命中 (resource, action)、action=*、resource=action=* 通配或 API 编号', () => {
    expect(decideAction(makeMe([{ resource: 'cms_site', action: 'sm0101-1-a04' }]), 'site.maintain').mode).toBe('exact')
    expect(decideAction(makeMe([{ resource: 'cms_site', action: '*' }]), 'site.maintain').allowed).toBe(true)
    expect(decideAction(makeMe([{ resource: '*', action: '*' }]), 'site.maintain').allowed).toBe(true)
    expect(decideAction(makeMe([{ api_id: 'API-01-010' }]), 'site.create').mode).toBe('exact')
    // 仅有 api_id 不匹配精确 resource/action 的旧规范？hasPermission 支持 API 编号 -> exact
    const miss = decideAction(makeMe([{ api_id: 'API-02-002', resource: 'crm_lead', action: 'create' }]), 'site.maintain')
    expect(miss.allowed).toBe(false)
    expect(miss.reason).toContain('缺少')
  })

  it('proxy 规则支持同域目录权限点裁剪（anyApiIds 或 anyPairs）并在无权限时不放行', () => {
    // lead.verify 走 anyApiIds API-02-030
    const salesLike = makeMe([{ api_id: 'API-02-030', resource: 'crm_lead', action: 'update' }])
    const p1 = decideAction(salesLike, 'lead.verify')
    expect(p1.allowed).toBe(true)
    expect(p1.mode).toBe('proxy')
    expect(p1.gapCode).toBe('B2-FE-G09')

    // review.collaborationRequest 走 anyPairs crm_customer:read
    const reader = makeMe([{ resource: 'crm_customer', action: 'read' }])
    expect(decideAction(reader, 'review.collaborationRequest').allowed).toBe(true)

    // 没有任何同域权限点 -> 拒绝
    expect(decideAction(makeMe([{ resource: 'sys_setting', action: 'list' }]), 'lead.verify').allowed).toBe(false)
    expect(decideAction(makeMe([]), 'quote.voidActive').allowed).toBe(false)
  })

  it('runGuardedAction 在未授权时绝不调用 task（零业务请求），403 触发锁定钩子', async () => {
    const me = makeMe([])
    const task = vi.fn().mockResolvedValue({ ok: 1 })
    const res = await runGuardedAction(me, 'lead.create', task)
    expect(res.executed).toBe(false)
    expect(task).not.toHaveBeenCalled()

    // 无权限动作（如仅有 crm_lead:read 去调 demo.create 或 routeRule.create）同样零调用
    const resGap = await runGuardedAction(makeMe([{ resource: 'crm_lead', action: 'read' }]), 'demo.create', task)
    expect(resGap.executed).toBe(false)
    expect(task).not.toHaveBeenCalled()
    const resCfg = await runGuardedAction(me, 'pipeline.create', task)
    expect(resCfg.executed).toBe(false)
    expect(task).not.toHaveBeenCalled()

    // 具备 exact 权限的 demo.create 正常执行
    const taskDemo = vi.fn().mockResolvedValue({ ok: 2 })
    const demoOk = await runGuardedAction(makeMe([{ resource: 'crm_opportunity', action: 'update' }]), 'demo.create', taskDemo)
    expect(demoOk.executed).toBe(true)
    expect(taskDemo).toHaveBeenCalledTimes(1)

    // 允许时执行并返回 value
    const okMe = makeMe([{ api_id: 'API-02-002' }])
    const okRes = await runGuardedAction(okMe, 'lead.create', task)
    expect(okRes.executed).toBe(true)
    if (okRes.executed) expect(okRes.value).toEqual({ ok: 1 })
    expect(task).toHaveBeenCalledTimes(1)

    // 服务端返回 403 -> 触发 onForbidden，抛给调用方
    const onForbidden = vi.fn()
    const onVc = vi.fn()
    await expect(
      runGuardedAction(
        okMe,
        'lead.create',
        () => Promise.reject(new ApiClientError(403, 'FORBIDDEN', '禁止')),
        { hooks: { onForbidden, onVersionConflict: onVc } },
      ),
    ).rejects.toBeInstanceOf(ApiClientError)
    expect(onForbidden).toHaveBeenCalledTimes(1)
    expect(onVc).not.toHaveBeenCalled()

    // 412 / 428 -> onVersionConflict
    for (const st of [412, 428]) {
      await expect(
        runGuardedAction(
          okMe,
          'lead.create',
          () => Promise.reject(new ApiClientError(st, 'STALE_VERSION', '版本冲突')),
          { hooks: { onVersionConflict: onVc } },
        ),
      ).rejects.toMatchObject({ status: st })
    }
    expect(onVc).toHaveBeenCalledTimes(2)

    // 500 不触发两个钩子但仍抛出
    await expect(
      runGuardedAction(
        okMe,
        'lead.create',
        () => Promise.reject(new ApiClientError(500, 'INTERNAL', '错误')),
        { hooks: { onForbidden, onVersionConflict: onVc } },
      ),
    ).rejects.toMatchObject({ status: 500 })
  })

  it('containsUnsafeMarkup 拦截 script/javascript/vbscript/on* 属性（含嵌套）', () => {
    expect(containsUnsafeMarkup('hello')).toBe(false)
    expect(containsUnsafeMarkup('<SCRIPT>alert(1)</SCRIPT>')).toBe(true)
    expect(containsUnsafeMarkup('JaVaScRiPt:alert(1)')).toBe(true)
    expect(containsUnsafeMarkup('vbscript:x')).toBe(true)
    expect(containsUnsafeMarkup(['safe', { onclick: 'x' }])).toBe(true)
    expect(containsUnsafeMarkup({ on: '允许（长度 2）', props: { title: '好' } })).toBe(false)
    expect(containsUnsafeMarkup({ nested: [{ ONCLICK: 'x' }] })).toBe(true)
    expect(containsUnsafeMarkup(null)).toBe(false)
    expect(containsUnsafeMarkup(42)).toBe(false)
  })

  it('域名与跳转安全校验', () => {
    expect(normalizeHost('  WWW.Example.COM. ')).toBe('www.example.com')
    expect(isValidDomainHost('www.example.com')).toBe(true)
    expect(isValidDomainHost('localhost')).toBe(true)
    expect(isValidDomainHost('http://a.com')).toBe(false)
    expect(isValidDomainHost('a.com/path')).toBe(false)
    expect(isValidDomainHost('')).toBe(false)
    expect(isValidDomainHost('a b.com')).toBe(false)
    expect(isValidDomainHost(`${'a'.repeat(254)}.com`)).toBe(false)
    expect(isValidDomainHost(`${'a'.repeat(64)}.com`)).toBe(false)
    expect(isValidDomainHost('a..com')).toBe(false)
    expect(isValidDomainHost('sub.a-b.cn')).toBe(true)

    expect(isSafeInternalRedirect('/thanks')).toBe(true)
    expect(isSafeInternalRedirect('//evil.com')).toBe(false)
    expect(isSafeInternalRedirect('https://evil.com')).toBe(false)
    expect(isSafeInternalRedirect('/a\\b')).toBe(false)
    expect(isSafeInternalRedirect('/a\nb')).toBe(false)
    expect(isSafeInternalRedirect('')).toBe(false)
  })

  it('B2_ACTION_RULES 目录内 id 唯一', () => {
    expect(B2_ACTION_RULES.size).toBeGreaterThan(80)
  })
})
