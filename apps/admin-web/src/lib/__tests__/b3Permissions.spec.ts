import { describe, expect, it } from 'vitest'
import type { MeInfo } from '@/types/api'
import { B3_RULES, b3ApiIdOf, canReadApi, decideB3Action } from '@/lib/b3Permissions'
import { hasPermission, PERMISSION_CATALOG } from '@/lib/permissions'
import { MODULE3_PAGES, MODULE3_PAGE_MAP, MODULE3_UI07_PORTAL } from '@/lib/b3Catalog'

function meWith(perms: Array<{ api_id?: string; code?: string; resource?: string; action?: string }>): MeInfo {
  return {
    account_id: 'a',
    realm: 'staff',
    display_name: '测试',
    employee_id: 'e',
    customer_id: null,
    member_id: null,
    session_id: 's',
    site_id: null,
    primary_dept_id: 'd',
    permissions: perms.map((p) => ({
      api_id: p.api_id || '',
      code: p.code || '',
      resource: p.resource || '',
      action: p.action || '',
    })),
  } as unknown as MeInfo
}

describe('B3 权限点目录（fail-closed）', () => {
  it('58 个 API-03 权限点全部登记且与资源/动作对应', () => {
    for (let i = 1; i <= 58; i += 1) {
      const apiId = `API-03-${String(i).padStart(3, '0')}`
      const spec = PERMISSION_CATALOG.get(apiId)
      expect(spec, apiId).toBeTruthy()
      expect(spec?.resource.startsWith('ct_')).toBe(true)
      expect(spec?.action.length).toBeGreaterThan(0)
    }
    expect(PERMISSION_CATALOG.get('API-03-019')).toMatchObject({ resource: 'ct_contract', action: 'sm0302-2-a03' })
    expect(PERMISSION_CATALOG.get('API-03-027')).toMatchObject({ resource: 'ct_version', action: 'sm0303-1-a01' })
    expect(PERMISSION_CATALOG.get('API-03-058')).toMatchObject({ resource: 'ct_effect_basis', action: 'read' })
  })

  it('未知权限点一律 false（不得默认放行）', () => {
    const me = meWith([{ api_id: 'API-03-036', code: 'api.03.036', resource: 'ct_contract', action: 'list' }])
    expect(hasPermission(me, 'API-03-036')).toBe(true)
    expect(hasPermission(me, 'API-03-999')).toBe(false)
    expect(hasPermission(me, 'API-03-019')).toBe(false)
    expect(hasPermission(null, 'API-03-036')).toBe(false)
  })

  it('B3 动作规则精确映射 API-03 编号且拒绝未知/空会话', () => {
    expect(B3_RULES.size).toBe(31)
    expect(b3ApiIdOf('ct.contract.effect')).toBe('API-03-019')
    expect(b3ApiIdOf('ct.sign.check')).toBe('API-03-011')
    expect(b3ApiIdOf('ct.disclosure.create')).toBe('API-03-007')
    expect(b3ApiIdOf('ct.job.retry')).toBe('API-03-034')
    expect(b3ApiIdOf('not.exists')).toBe('')

    const unknown = decideB3Action(meWith([]), 'not.exists')
    expect(unknown.allowed).toBe(false)
    expect(unknown.reason).toContain('fail-closed')

    const noMe = decideB3Action(null, 'ct.contract.effect')
    expect(noMe.allowed).toBe(false)
    expect(noMe.reason).toContain('未登录')

    const me = meWith([{ api_id: 'API-03-019', code: 'api.03.019', resource: 'ct_contract', action: 'sm0302-2-a03' }])
    expect(decideB3Action(me, 'ct.contract.effect').allowed).toBe(true)
    expect(decideB3Action(me, 'ct.contract.terminate').allowed).toBe(false)
    expect(decideB3Action(me, 'ct.contract.effect', new Set(['ct.contract.effect'])).allowed).toBe(false)
    expect(decideB3Action(me, 'ct.contract.effect', new Set(['ct.contract.effect'])).reason).toContain('403')
    expect(canReadApi(me, 'API-03-048')).toBe(false)
    expect(canReadApi(null, 'API-03-048')).toBe(false)
  })

  it('模块 03 页面清单 6 个员工页 + 1 个客户页与路由/权限对齐', () => {
    expect(MODULE3_PAGES.map((p) => p.uiCode)).toEqual(['UI-03-01', 'UI-03-02', 'UI-03-03', 'UI-03-04', 'UI-03-05', 'UI-03-06'])
    expect(new Set(MODULE3_PAGES.map((p) => p.path)).size).toBe(6)
    expect(MODULE3_PAGES.map((p) => p.perm)).toEqual(['API-03-035', 'API-03-036', 'API-03-037', 'API-03-040', 'API-03-042', 'API-03-044'])
    expect(MODULE3_PAGE_MAP.get('UI-03-04')?.path).toBe('/contract/signing')
    expect(MODULE3_PAGES.every((p) => p.domain === '模块 03 合同管理')).toBe(true)
    expect(MODULE3_UI07_PORTAL).toMatchObject({ uiCode: 'UI-03-07', path: '/portal/contracts', perm: 'api.03.008' })
  })
})
