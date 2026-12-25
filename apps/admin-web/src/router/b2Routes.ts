import type { RouteRecordRaw } from 'vue-router'
import { MODULE1_PAGES, MODULE2_PAGES, MODULE13_PAGES, type FormalPageEntry } from '@/lib/b2Catalog'

type Loader = () => Promise<unknown>

const STAFF_COMPONENTS: Record<string, Loader> = {
  'UI-01-14': () => import('@/views/settings/SitesView.vue'),
  'UI-01-15': () => import('@/views/cms/DomainsView.vue'),
  'UI-01-16': () => import('@/views/cms/PagesView.vue'),
  'UI-01-17': () => import('@/views/cms/DecorationsView.vue'),
  'UI-01-18': () => import('@/views/cms/ContentsView.vue'),
  'UI-01-19': () => import('@/views/cms/MediaView.vue'),
  'UI-01-20': () => import('@/views/cms/FormsView.vue'),
  'UI-01-21': () => import('@/views/cms/CampaignsView.vue'),
  'UI-01-22': () => import('@/views/cms/SeoView.vue'),
  'UI-01-23': () => import('@/views/cms/ChatDeskView.vue'),
  'UI-01-24': () => import('@/views/cms/ReleasesView.vue'),
  'UI-02-01': () => import('@/views/crm/CrmWorkbenchView.vue'),
  'UI-02-02': () => import('@/views/crm/LeadsView.vue'),
  'UI-02-03': () => import('@/views/crm/PoolsView.vue'),
  'UI-02-04': () => import('@/views/crm/LeadConvertView.vue'),
  'UI-02-05': () => import('@/views/crm/CustomersView.vue'),
  'UI-02-06': () => import('@/views/crm/ContactsView.vue'),
  'UI-02-07': () => import('@/views/crm/OwnershipView.vue'),
  'UI-02-08': () => import('@/views/crm/FollowsView.vue'),
  'UI-02-09': () => import('@/views/crm/PipelinesView.vue'),
  'UI-02-10': () => import('@/views/crm/OpportunitiesView.vue'),
  'UI-02-11': () => import('@/views/crm/DemosView.vue'),
  'UI-02-12': () => import('@/views/crm/QuotesView.vue'),
  'UI-02-13': () => import('@/views/crm/QuoteConfirmView.vue'),
  'UI-13-01': () => import('@/views/desk/DeskWorkbenchView.vue'),
  'UI-13-03': () => import('@/views/desk/DeskTodosView.vue'),
}

function buildFormalRoute(p: FormalPageEntry): RouteRecordRaw {
  const meta: {
    title: string
    uiCode: string
    permission?: string
    anyPermissions?: string[]
    staffOnly?: boolean
  } = {
    title: p.name,
    uiCode: p.uiCode,
  }

  // 报价客户确认只读视图：员工（API-02-105/136）与客户（API-02-020）各自按 me.permissions 进入
  if (p.uiCode === 'UI-02-13') {
    meta.anyPermissions = ['API-02-105', 'API-02-136', 'API-02-020']
  } else if (p.realmKind === 'customer') {
    // 客户中心首页/企业/下载/续费：客户持 portal:contexts，员工持 cms_site:list 作只读预览
    meta.anyPermissions = ['API-09-087', 'API-01-083']
  } else {
    meta.staffOnly = true
    if (p.anyPerms && p.anyPerms.length) meta.anyPermissions = [...p.anyPerms]
    else if (p.perm) meta.permission = p.perm
  }

  const relPath = p.path.replace(/^\//, '')
  if (p.realmKind === 'visitor') {
    return {
      path: relPath,
      name: `b2-${p.uiCode.toLowerCase()}`,
      component: () => import('@/views/cms/VisitorPageSpecView.vue'),
      props: { uiCode: p.uiCode },
      meta,
    }
  }
  if (p.realmKind === 'customer' && p.domain === '模块 01 官网管理') {
    const section = p.uiCode === 'UI-01-13' ? 'home' : p.uiCode === 'UI-01-25' ? 'company' : p.uiCode === 'UI-01-26' ? 'downloads' : 'renewals'
    return {
      path: relPath,
      name: `b2-${p.uiCode.toLowerCase()}`,
      component: () => import('@/views/portal/CustomerSectionView.vue'),
      props: { section },
      meta,
    }
  }
  const loader = STAFF_COMPONENTS[p.uiCode]
  if (!loader) throw new Error(`未映射正式页面组件：${p.uiCode}`)
  return {
    path: relPath,
    name: `b2-${p.uiCode.toLowerCase()}`,
    component: loader,
    meta,
  }
}

export const b2ChildRoutes: RouteRecordRaw[] = [
  ...[...MODULE1_PAGES, ...MODULE2_PAGES, ...MODULE13_PAGES].map(buildFormalRoute),
  {
    path: 'cms/page-inventory',
    name: 'b2-page-inventory',
    component: () => import('@/views/cms/PageInventoryView.vue'),
    meta: { title: 'B2 正式页面清单与契约边界', uiCode: 'B2-INVENTORY', permission: 'API-01-083', staffOnly: true },
  },
  {
    path: 'portal/quotes',
    name: 'b2-portal-quotes-alias',
    redirect: (to) => ({ path: '/crm/quotes/view', query: to.query }),
    meta: { title: '查看与确认报价（只读视图）', uiCode: 'UI-02-13' },
  },
  {
    path: 'crm/todos',
    name: 'b2-crm-todos-alias',
    redirect: (to) => ({ path: '/desk/todos', query: to.query }),
    meta: { title: '个人与团队待办', uiCode: 'UI-13-03', permission: 'API-13-003', staffOnly: true },
  },
]
