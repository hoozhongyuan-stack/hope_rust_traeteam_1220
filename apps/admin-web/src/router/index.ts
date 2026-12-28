import { createRouter, createWebHistory, type RouteRecordRaw, type Router } from 'vue-router'
import { isSafeReturnPath } from '@/lib/validators'
import { useSessionStore } from '@/stores/session'
import { b2ChildRoutes } from './b2Routes'
import { b3ChildRoutes } from './b3Routes'
import { p4ChildRoutes } from './p4Routes'
import { ticketChildRoutes } from './ticketRoutes'
import { financeChildRoutes } from './financeRoutes'
import { financeS2ChildRoutes } from './financeS2Routes'
import { financeS3ChildRoutes } from './financeS3Routes'
import { workflowChildRoutes } from './workflowRoutes'
import { knowledgeChildRoutes } from './knowledgeRoutes'
import { aiChildRoutes } from './aiRoutes'

declare module 'vue-router' {
  interface RouteMeta {
    public?: boolean
    title?: string
    uiCode?: string
    permission?: string
    anyPermissions?: string[]
    staffOnly?: boolean
  }
}

const routes: RouteRecordRaw[] = [
  {
    path: '/login',
    name: 'login',
    component: () => import('@/views/auth/LoginView.vue'),
    meta: { public: true, title: '登录及多因素验证', uiCode: 'UI-09-05' },
  },
  {
    path: '/activate',
    name: 'activate',
    component: () => import('@/views/auth/ActivateView.vue'),
    meta: { public: true, title: '激活与密码重置', uiCode: 'UI-09-06' },
  },
  {
    path: '/',
    component: () => import('@/layouts/AdminLayout.vue'),
    children: [
      { path: '', redirect: '/portal/contexts' },
      {
        path: 'org/departments',
        name: 'org-departments',
        component: () => import('@/views/org/DepartmentsView.vue'),
        meta: { title: '组织树与部门负责人', uiCode: 'UI-09-01', permission: 'API-09-055' },
      },
      {
        path: 'org/positions',
        name: 'org-positions',
        component: () => import('@/views/org/PositionsView.vue'),
        meta: { title: '岗位与默认角色', uiCode: 'UI-09-02', permission: 'API-09-057' },
      },
      {
        path: 'org/employees',
        name: 'org-employees',
        component: () => import('@/views/org/EmployeesView.vue'),
        meta: { title: '员工档案与任职', uiCode: 'UI-09-03', permission: 'API-09-059' },
      },
      {
        path: 'org/accounts',
        name: 'org-accounts',
        component: () => import('@/views/org/AccountsView.vue'),
        meta: { title: '账号处置与设备退出', uiCode: 'UI-09-04', permission: 'API-09-063' },
      },
      {
        path: 'org/roles',
        name: 'org-roles',
        component: () => import('@/views/org/RolesView.vue'),
        meta: { title: '角色与限时授权', uiCode: 'UI-09-14', permission: 'API-09-067' },
      },
      {
        path: 'org/permissions',
        name: 'org-permissions',
        component: () => import('@/views/org/PermissionsView.vue'),
        meta: { title: '权限矩阵与实际核验', uiCode: 'UI-09-15' },
      },
      {
        path: 'org/handovers',
        name: 'org-handovers',
        component: () => import('@/views/org/HandoversView.vue'),
        meta: { title: '调岗离职交接', uiCode: 'UI-09-16' },
      },
      {
        path: 'portal/contexts',
        name: 'portal-contexts',
        component: () => import('@/views/portal/ContextsView.vue'),
        meta: { title: '切换企业与站点', uiCode: 'UI-09-12' },
      },
      {
        path: 'settings/company',
        name: 'settings-company',
        component: () => import('@/views/settings/CompanyView.vue'),
        meta: { title: '企业初始化与主体', uiCode: 'UI-15-01', permission: 'API-15-068' },
      },
      {
        path: 'settings/parameters',
        name: 'settings-parameters',
        component: () => import('@/views/settings/ParametersView.vue'),
        meta: { title: '参数版本与影响预览', uiCode: 'UI-15-04', permission: 'API-15-072' },
      },
      {
        path: 'settings/calendars',
        name: 'settings-calendars',
        component: () => import('@/views/settings/CalendarsView.vue'),
        meta: { title: '工作日历', uiCode: 'UI-15-05', permission: 'API-15-073' },
      },
      {
        path: 'settings/dictionaries',
        name: 'settings-dictionaries',
        component: () => import('@/views/settings/DictionariesView.vue'),
        meta: { title: '字典管理', uiCode: 'UI-15-07', permission: 'API-15-077' },
      },
      {
        path: 'settings/sites',
        name: 'settings-sites',
        redirect: (to) => ({ path: '/cms/sites', query: to.query }),
        meta: { title: '站点管理与品牌资料', uiCode: 'UI-01-14', permission: 'API-01-083', staffOnly: true },
      },
      ...b2ChildRoutes,
      ...b3ChildRoutes,
      ...p4ChildRoutes,
      ...ticketChildRoutes,
      ...financeChildRoutes,
      ...financeS2ChildRoutes,
      ...financeS3ChildRoutes,
      ...workflowChildRoutes,
      ...knowledgeChildRoutes,
      ...aiChildRoutes,
      {
        path: '403',
        name: 'forbidden',
        component: () => import('@/views/error/StatusView.vue'),
        meta: { title: '无权访问' },
        props: { kind: '403' },
      },
    ],
  },
  {
    path: '/:pathMatch(.*)*',
    name: 'not-found',
    component: () => import('@/views/error/StatusView.vue'),
    meta: { public: true, title: '页面不存在' },
    props: { kind: '404' },
  },
]

export function createAppRouter(history = createWebHistory()): Router {
  const router = createRouter({ history, routes })

  router.beforeEach(async (to) => {
    const session = useSessionStore()
    document.title = `${to.meta.title || '经营管理平台'} · 经营管理平台`

    if (to.meta.public) return true

    if (!session.me) {
      try {
        const info = await session.fetchMe(true)
        if (!info) {
          return {
            path: '/login',
            query: { return_path: to.fullPath, reason: 'expired' },
            replace: true,
          }
        }
      } catch {
        return {
          path: '/login',
          query: { return_path: to.fullPath, reason: 'unavailable' },
          replace: true,
        }
      }
    }

    // 后端 reauth 参数只接受本站相对路径（防止开放重定向）
    if (to.query.return_path !== undefined && !isSafeReturnPath(to.query.return_path)) {
      return { path: to.path, query: {}, replace: true }
    }

    if (to.meta.permission && !session.can(to.meta.permission)) {
      return { path: '/403', query: { from: to.fullPath }, replace: true }
    }
    if (to.meta.anyPermissions?.length && !to.meta.anyPermissions.some((p) => session.can(p))) {
      return { path: '/403', query: { from: to.fullPath }, replace: true }
    }
    if (to.meta.staffOnly && session.me?.realm !== 'staff') {
      return { path: '/403', query: { from: to.fullPath }, replace: true }
    }
    return true
  })

  return router
}
