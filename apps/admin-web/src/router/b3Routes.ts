import type { RouteRecordRaw } from 'vue-router'
import { MODULE3_PAGES } from '@/lib/b3Catalog'

type Loader = () => Promise<unknown>

const CONTRACT_COMPONENTS: Record<string, Loader> = {
  'UI-03-01': () => import('@/views/contract/TemplatesView.vue'),
  'UI-03-02': () => import('@/views/contract/ContractsView.vue'),
  'UI-03-03': () => import('@/views/contract/VersionsView.vue'),
  'UI-03-04': () => import('@/views/contract/SigningView.vue'),
  'UI-03-05': () => import('@/views/contract/ChangesView.vue'),
  'UI-03-06': () => import('@/views/contract/DisclosuresView.vue'),
}

export const b3ChildRoutes: RouteRecordRaw[] = MODULE3_PAGES.map((p) => {
  const loader = CONTRACT_COMPONENTS[p.uiCode]
  if (!loader) throw new Error(`未映射合同管理页面组件：${p.uiCode}`)
  return {
    path: p.path.replace(/^\//, ''),
    name: `b3-${p.uiCode.toLowerCase()}`,
    component: loader,
    meta: {
      title: p.name,
      uiCode: p.uiCode,
      permission: p.perm,
      staffOnly: true,
    },
  }
})
