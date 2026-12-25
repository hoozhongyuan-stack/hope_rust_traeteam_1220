import type { RouteRecordRaw } from 'vue-router'
import { TICKET_STAFF_PAGES } from '@/lib/ticketCatalog'

const COMPONENTS = {
  'UI-05-04': () => import('@/views/service/TicketDeskView.vue'),
  'UI-05-05': () => import('@/views/service/TicketEligibilityView.vue'),
  'UI-05-06': () => import('@/views/service/TicketDispatchView.vue'),
  'UI-05-07': () => import('@/views/service/TicketProcessingView.vue'),
  'UI-05-08': () => import('@/views/service/TicketSlaMonitorView.vue'),
  'UI-05-09': () => import('@/views/service/TicketRosterView.vue'),
  'UI-05-10': () => import('@/views/service/TicketTemplatesView.vue'),
  'UI-05-11': () => import('@/views/service/TicketIncidentsView.vue'),
  'UI-05-12': () => import('@/views/service/TicketReviewsView.vue'),
} as const

/** 模块 05 员工端 9 页（正式编号 UI-05-04～12），全部 staffOnly 且按 me.permissions 精确控制路由准入（直访无权限进 /403，零业务请求）。 */
export const ticketChildRoutes: RouteRecordRaw[] = [
  {
    path: 'service',
    redirect: '/service/tickets',
    meta: { title: '工单管理', staffOnly: true },
  },
  ...TICKET_STAFF_PAGES.map((p) => ({
    path: p.path.replace(/^\//, ''),
    name: p.routeName,
    component: COMPONENTS[p.uiCode as keyof typeof COMPONENTS],
    meta: {
      title: p.title,
      uiCode: p.uiCode,
      permission: p.permission,
      anyPermissions: p.anyPermissions,
      staffOnly: true,
    },
  })),
]
