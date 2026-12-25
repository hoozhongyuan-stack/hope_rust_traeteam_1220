import { describe, expect, it } from 'vitest'
import { ticketChildRoutes } from '../ticketRoutes'
import { TICKET_STAFF_PAGES } from '@/lib/ticketCatalog'

describe('ticketRoutes 路由守卫元数据', () => {
  it('9 个员工页路由均携带精确 permission/anyPermissions 与 staffOnly=true，无导出路由', () => {
    const pages = ticketChildRoutes.filter((r) => r.name)
    expect(pages).toHaveLength(9)
    for (const p of pages) {
      expect(p.meta?.staffOnly).toBe(true)
      expect(p.meta?.uiCode).toMatch(/^UI-05-(0[4-9]|1[0-2])$/)
      expect(Boolean(p.meta?.permission) || Boolean(p.meta?.anyPermissions?.length)).toBe(true)
      expect(typeof p.component).toBe('function')
    }
    const byName = new Map(pages.map((r) => [r.name, r.meta]))
    expect(byName.get('ticket-desk')?.permission).toBe('API-05-045')
    expect(byName.get('ticket-eligibility')?.anyPermissions).toEqual(['API-05-046', 'API-05-057'])
    expect(byName.get('ticket-reviews')?.permission).toBe('API-05-059')
    for (const spec of TICKET_STAFF_PAGES) {
      expect(pages.some((r) => r.path === spec.path.replace(/^\//, '') && r.name === spec.routeName)).toBe(true)
    }
    expect(ticketChildRoutes.some((r) => String(r.path).includes('export'))).toBe(false)
  })
})
