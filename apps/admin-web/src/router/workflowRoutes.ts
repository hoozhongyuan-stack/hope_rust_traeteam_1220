import type { RouteRecordRaw } from 'vue-router'
import { MODULE10_PAGES } from '@/lib/workflowCatalog'

const viewLoaders: Record<string, () => Promise<unknown>> = {
  'UI-10-01': () => import('@/views/workflow/WorkflowTemplatesView.vue'),
  'UI-10-02': () => import('@/views/workflow/WorkflowSimulationView.vue'),
  'UI-10-03': () => import('@/views/workflow/ApprovalLaunchView.vue'),
  'UI-10-04': () => import('@/views/workflow/ApprovalMineView.vue'),
  'UI-10-05': () => import('@/views/workflow/ApprovalTasksView.vue'),
  'UI-10-06': () => import('@/views/workflow/DelegationManageView.vue'),
  'UI-10-07': () => import('@/views/workflow/CcTrackingView.vue'),
  'UI-10-08': () => import('@/views/workflow/WorkflowExecutionsView.vue'),
}

// 仅设置 anyPermissions（与 meta.permission 在守卫中为且关系，故不设 permission 单码），运行期只认 api.10.* 权限点
export const workflowChildRoutes: RouteRecordRaw[] = MODULE10_PAGES.map((p) => ({
  path: p.path.replace(/^\//, ''),
  name: p.routeName,
  component: viewLoaders[p.uiCode],
  meta: {
    title: p.title,
    uiCode: p.uiCode,
    staffOnly: true,
    anyPermissions: p.anyPermissions,
  },
}))
