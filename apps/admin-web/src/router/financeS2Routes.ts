import type { RouteRecordRaw } from 'vue-router'
import { MODULE6_S2_PAGES } from '@/lib/financeS2Catalog'

const viewLoaders: Record<string, () => Promise<unknown>> = {
  'UI-06-07': () => import('@/views/finance/FinanceRefundsView.vue'),
  'UI-06-08': () => import('@/views/finance/FinanceInvoicesView.vue'),
}

export const financeS2ChildRoutes: RouteRecordRaw[] = MODULE6_S2_PAGES.map((p) => ({
  path: p.path.replace(/^\//, ''),
  name: p.routeName,
  component: viewLoaders[p.uiCode],
  meta: {
    title: p.title,
    uiCode: p.uiCode,
    staffOnly: true,
    ...(p.permission ? { permission: p.permission } : {}),
    ...(p.anyPermissions ? { anyPermissions: p.anyPermissions } : {}),
  },
}))
