import { describe, expect, it } from 'vitest'
import type { MeInfo } from '@/types/api'
import {
  TICKET_RULES,
  decideTicketAction,
  canTicket,
  canApi,
  canEnterTicketPage,
} from '../ticketPermissions'
import { TICKET_STAFF_PAGES, TICKET_PORTAL_PAGES, SVC_RESOURCE_META } from '../ticketCatalog'

function staffMe(apiIds: string[], realm = 'staff'): MeInfo {
  return {
    account_id: 'acc-1',
    realm,
    employee_id: 'emp-1',
    permissions: apiIds.map((id) => ({ api_id: id, code: id.toLowerCase().replace(/-/g, '.'), resource: 'svc_ticket', action: 'read' })),
  } as unknown as MeInfo
}

describe('模块 05 权限裁剪与页面目录（fail-closed）', () => {
  it('员工 9 页与门户 3 页正式编号、路由与 API 映射完整', () => {
    expect(TICKET_STAFF_PAGES).toHaveLength(9)
    expect(TICKET_STAFF_PAGES.map((p) => p.uiCode)).toEqual([
      'UI-05-04', 'UI-05-05', 'UI-05-06', 'UI-05-07', 'UI-05-08',
      'UI-05-09', 'UI-05-10', 'UI-05-11', 'UI-05-12',
    ])
    expect(TICKET_PORTAL_PAGES.map((p) => p.uiCode)).toEqual(['UI-05-01', 'UI-05-02', 'UI-05-03'])
    const paths = new Set(TICKET_STAFF_PAGES.map((p) => p.path))
    expect(paths.size).toBe(9)
    expect(Object.keys(SVC_RESOURCE_META)).toHaveLength(19)
    const listApis = new Set(Object.values(SVC_RESOURCE_META).map((m) => m.listApi))
    const detailApis = new Set(Object.values(SVC_RESOURCE_META).map((m) => m.detailApi))
    expect(listApis.size).toBe(19)
    expect(detailApis.size).toBe(19)
    expect(listApis.has('API-05-041')).toBe(true)
    expect(detailApis.has('API-05-078')).toBe(true)
  })

  it('未知规则、空会话、身份域不符、无权限点均 fail-closed 拒绝', () => {
    expect(canTicket(null, 'ticket.accept')).toBe(false)
    expect(canTicket(staffMe(['API-05-030']), 'ticket.unknown-rule')).toBe(false)
    expect(canTicket(staffMe(['API-05-001'], 'customer'), 'ticket.accept')).toBe(false)
    expect(canTicket(staffMe(['API-05-030'], 'staff'), 'portalTicket.create')).toBe(false)
    expect(canTicket(staffMe([]), 'ticket.accept')).toBe(false)
    expect(decideTicketAction(staffMe(['API-05-030']), 'ticket.accept').allowed).toBe(true)
    expect(decideTicketAction(staffMe(['API-05-030']), 'ticket.accept').apiId).toBe('API-05-030')
  })

  it('服务端 403 锁定规则后不再放行（防重复越权请求）', () => {
    const me = staffMe(['API-05-030'])
    expect(canTicket(me, 'ticket.accept')).toBe(true)
    const denied = new Set(['ticket.accept'])
    expect(canTicket(me, 'ticket.accept', denied)).toBe(false)
    expect(decideTicketAction(me, 'ticket.accept', denied).reason).toContain('锁定')
  })

  it('角色中文名或通配字符串不能绕过精确 API 权限点；门户权限互不串用', () => {
    const roleOnly = staffMe([]) as MeInfo & { role: string }
    roleOnly.role = '项目服务主管'
    expect(canTicket(roleOnly, 'ticket.accept')).toBe(false)
    expect(canTicket(staffMe(['API-05-030']), 'ticket.take')).toBe(false)
    expect(canTicket(staffMe(['API-05-030']), 'portalTicket.message')).toBe(false)
    expect(canTicket(staffMe(['API-05-001'], 'customer'), 'portalTicket.create')).toBe(true)
    expect(canApi(staffMe(['API-05-045']), 'API-05-045')).toBe(true)
    expect(canApi(null, 'API-05-045')).toBe(false)
  })

  it('canEnterTicketPage 覆盖 permission、anyPermissions、realm 与缺省', () => {
    expect(canEnterTicketPage(null, { permission: 'API-05-045' })).toBe(false)
    expect(canEnterTicketPage(staffMe(['API-05-045'], 'customer'), { permission: 'API-05-045' })).toBe(false)
    expect(canEnterTicketPage(staffMe(['API-05-045']), { permission: 'API-05-045' })).toBe(true)
    expect(canEnterTicketPage(staffMe(['API-05-045']), { permission: 'API-05-059' })).toBe(false)
    expect(canEnterTicketPage(staffMe(['API-05-057']), { anyPermissions: ['API-05-046', 'API-05-057'] })).toBe(true)
    expect(canEnterTicketPage(staffMe(['API-05-001']), { anyPermissions: ['API-05-046'] })).toBe(false)
    expect(canEnterTicketPage(staffMe(['API-05-001']), {})).toBe(false)
    expect(TICKET_RULES.size).toBeGreaterThan(40)
  })
})
