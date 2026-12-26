import type { RouteRecordRaw } from 'vue-router'
import { MODULE6_PAGES } from '@/lib/financeCatalog'

const viewLoaders: Record<string, () => Promise<unknown>> = {
  'UI-06-01': () => import('@/views/finance/FinancePlansView.vue'),
  'UI-06-02': () => import('@/views/finance/FinanceReceivablesView.vue'),
  'UI-06-03': () => import('@/views/finance/FinancePeriodsAccountsView.vue'),
  'UI-06-04': () => import('@/views/finance/FinanceReceiptsView.vue'),
  'UI-06-05': () => import('@/views/finance/FinanceClaimsView.vue'),
  'UI-06-06': () => import('@/views/finance/FinanceAllocationsView.vue'),
}

export const financeChildRoutes: RouteRecordRaw[] = MODULE6_PAGES.map((p) => ({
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
