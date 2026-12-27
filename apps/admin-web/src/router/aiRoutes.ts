import type { RouteRecordRaw } from 'vue-router'
import { AI_ADMIN_PAGES } from '@/lib/aiCatalog'

// 模块 12 PC 后台 7 个正式页（UI-12-01..04、07..09）；UI-12-05（官网）与 UI-12-06（客户中心）位于 apps/web
export const aiChildRoutes: RouteRecordRaw[] = [
  {
    path: 'ai/models',
    name: 'AiModels',
    component: () => import('@/views/ai/ModelEgressView.vue'),
    meta: {
      title: AI_ADMIN_PAGES[0]!.title,
      uiCode: 'UI-12-01',
      staffOnly: true,
      anyPermissions: [...AI_ADMIN_PAGES[0]!.anyPermissions],
    },
  },
  {
    path: 'ai/agents',
    name: 'AiAgents',
    component: () => import('@/views/ai/AgentOrchestrationView.vue'),
    meta: {
      title: AI_ADMIN_PAGES[1]!.title,
      uiCode: 'UI-12-02',
      staffOnly: true,
      anyPermissions: [...AI_ADMIN_PAGES[1]!.anyPermissions],
    },
  },
  {
    path: 'ai/tools',
    name: 'AiTools',
    component: () => import('@/views/ai/ToolPermissionView.vue'),
    meta: {
      title: AI_ADMIN_PAGES[2]!.title,
      uiCode: 'UI-12-03',
      staffOnly: true,
      anyPermissions: [...AI_ADMIN_PAGES[2]!.anyPermissions],
    },
  },
  {
    path: 'ai/quotas',
    name: 'AiQuotas',
    component: () => import('@/views/ai/QuotaConsumptionView.vue'),
    meta: {
      title: AI_ADMIN_PAGES[3]!.title,
      uiCode: 'UI-12-04',
      staffOnly: true,
      anyPermissions: [...AI_ADMIN_PAGES[3]!.anyPermissions],
    },
  },
  {
    path: 'ai/workspace',
    name: 'AiWorkspace',
    component: () => import('@/views/ai/EmployeeWorkspaceView.vue'),
    meta: {
      title: AI_ADMIN_PAGES[4]!.title,
      uiCode: 'UI-12-07',
      staffOnly: true,
      anyPermissions: [...AI_ADMIN_PAGES[4]!.anyPermissions],
    },
  },
  {
    path: 'ai/operations',
    name: 'AiOperations',
    component: () => import('@/views/ai/OperationConfirmView.vue'),
    meta: {
      title: AI_ADMIN_PAGES[5]!.title,
      uiCode: 'UI-12-08',
      staffOnly: true,
      anyPermissions: [...AI_ADMIN_PAGES[5]!.anyPermissions],
    },
  },
  {
    path: 'ai/operations/:id',
    name: 'AiOperationDetail',
    component: () => import('@/views/ai/OperationConfirmView.vue'),
    meta: {
      title: AI_ADMIN_PAGES[5]!.title,
      uiCode: 'UI-12-08',
      staffOnly: true,
      anyPermissions: [...AI_ADMIN_PAGES[5]!.anyPermissions],
    },
  },
  {
    path: 'ai/review',
    name: 'AiReview',
    component: () => import('@/views/ai/HandoffReviewView.vue'),
    meta: {
      title: AI_ADMIN_PAGES[6]!.title,
      uiCode: 'UI-12-09',
      staffOnly: true,
      anyPermissions: [...AI_ADMIN_PAGES[6]!.anyPermissions],
    },
  },
]
