import type { RouteRecordRaw } from 'vue-router'
import { MODULE6_S3_PAGES } from '@/lib/financeS3Catalog'

const viewLoaders: Record<string, () => Promise<unknown>> = {
  'UI-06-09': () => import('@/views/finance/FinanceStatementsView.vue'),
}

export const financeS3ChildRoutes: RouteRecordRaw[] = MODULE6_S3_PAGES.map((p) => ({
  path: p.path.replace(/^\//, ''),
  name: p.routeName,
  component: viewLoaders[p.uiCode],
  meta: {
    title: p.title,
    uiCode: p.uiCode,
    staffOnly: true,
    ...(p.permission ? { permission: p.permission } : {}),
    ...(p.anyPermissions?.length ? { anyPermissions: p.anyPermissions } : {}),
  },
}))
