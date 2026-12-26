import { describe, expect, it } from 'vitest'
import { MODULE6_PAGES, financePageByCode } from '../financeCatalog'
import { financeChildRoutes } from '@/router/financeRoutes'

describe('UI-06-01～06 路由与权限点目录（PRODUCT §11.3）', () => {
  it('共 6 个 B4-S1 页面，路径、路由 name 与权限点精确对应正式契约', () => {
    expect(MODULE6_PAGES).toHaveLength(6)
    const expected = [
      { uiCode: 'UI-06-01', path: '/finance/plans', routeName: 'finance-plans', anyPermissions: ['API-06-041', 'API-06-043'] },
      { uiCode: 'UI-06-02', path: '/finance/receivables', routeName: 'finance-receivables', permission: 'API-06-044' },
      { uiCode: 'UI-06-03', path: '/finance/periods-accounts', routeName: 'finance-periods-accounts', anyPermissions: ['API-06-040', 'API-06-048'] },
      { uiCode: 'UI-06-04', path: '/finance/receipts', routeName: 'finance-receipts', permission: 'API-06-050' },
      { uiCode: 'UI-06-05', path: '/finance/claims', routeName: 'finance-claims', permission: 'API-06-051' },
      { uiCode: 'UI-06-06', path: '/finance/allocations', routeName: 'finance-allocations', permission: 'API-06-052' },
    ]
    for (let i = 0; i < expected.length; i += 1) {
      const e = expected[i]
      const p = MODULE6_PAGES[i]
      expect(p.uiCode).toBe(e.uiCode)
      expect(p.path).toBe(e.path)
      expect(p.routeName).toBe(e.routeName)
      // PRODUCT §11.3 明确 permission 与 anyPermissions 二选一，不同时出现
      if ('permission' in e) {
        expect(p.permission).toBe(e.permission)
        expect(p.anyPermissions).toBeUndefined()
      } else {
        expect(p.anyPermissions).toEqual(e.anyPermissions)
        expect(p.permission).toBeUndefined()
      }
      expect(financePageByCode(p.uiCode)).toBe(p)

      const r = financeChildRoutes.find((x) => x.name === p.routeName)
      expect(r).toBeDefined()
      expect(r?.path).toBe(p.path.replace(/^\//, ''))
      expect(r?.meta?.uiCode).toBe(p.uiCode)
      expect(r?.meta?.staffOnly).toBe(true)
      expect(Boolean(r?.meta?.permission)).not.toBe(Boolean(r?.meta?.anyPermissions))
    }
    expect(financePageByCode('UI-06-07')).toBeUndefined()
    expect(MODULE6_PAGES.some((p) => p.path === '/finance/refunds' || p.path === '/finance/invoices')).toBe(false)
  })
})
