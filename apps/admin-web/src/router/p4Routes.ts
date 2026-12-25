import type { RouteRecordRaw } from 'vue-router'
import { MODULE4_PAGES } from '@/lib/projectCatalog'

type Loader = () => Promise<unknown>

const PROJECT_COMPONENTS: Record<string, Loader> = {
  'UI-04-01': () => import('@/views/project/ProjectsView.vue'),
  'UI-04-02': () => import('@/views/project/MilestonesView.vue'),
  'UI-04-03': () => import('@/views/project/TasksView.vue'),
  'UI-04-04': () => import('@/views/project/WorklogsView.vue'),
  'UI-04-05': () => import('@/views/project/RisksView.vue'),
  'UI-04-06': () => import('@/views/project/ChangesView.vue'),
  'UI-04-07': () => import('@/views/project/DeliveriesView.vue'),
  'UI-04-08': () => import('@/views/project/AcceptancesView.vue'),
}

export const p4ChildRoutes: RouteRecordRaw[] = MODULE4_PAGES.map((p) => {
  const loader = PROJECT_COMPONENTS[p.uiCode]
  if (!loader) throw new Error(`未映射项目交付页面组件：${p.uiCode}`)
  return {
    path: p.path.replace(/^\//, ''),
    name: `p4-${p.uiCode.toLowerCase()}`,
    component: loader,
    meta: {
      title: p.name,
      uiCode: p.uiCode,
      permission: p.perm,
      staffOnly: true,
    },
  }
})
