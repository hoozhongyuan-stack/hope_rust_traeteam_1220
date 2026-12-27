import type { RouteRecordRaw } from 'vue-router'
import { kbPerm } from '@/lib/knowledgeCatalog'

// 仅注册常态 6 个 PC 后台页面：UI-11-09（kb_embedding/pgvector）范围外，刻意不注册任何路由或别名
export const knowledgeChildRoutes: RouteRecordRaw[] = [
  {
    path: 'knowledge/spaces',
    name: 'KnowledgeSpaces',
    component: () => import('@/views/knowledge/KnowledgeSpacesView.vue'),
    meta: { title: '知识空间与访问范围', uiCode: 'UI-11-01', staffOnly: true, anyPermissions: [kbPerm(41)] },
  },
  {
    path: 'knowledge/entries',
    name: 'KnowledgeEntries',
    component: () => import('@/views/knowledge/KnowledgeEntriesView.vue'),
    meta: { title: '知识编写与版本对比', uiCode: 'UI-11-02', staffOnly: true, anyPermissions: [kbPerm(43), kbPerm(44)] },
  },
  {
    path: 'knowledge/ingest',
    name: 'KnowledgeIngest',
    component: () => import('@/views/knowledge/KnowledgeIngestView.vue'),
    meta: { title: '工单提炼与批量导入', uiCode: 'UI-11-03', staffOnly: true, anyPermissions: [kbPerm(6), kbPerm(7), kbPerm(50)] },
  },
  {
    path: 'knowledge/publications',
    name: 'KnowledgePublications',
    component: () => import('@/views/knowledge/KnowledgePublicationsView.vue'),
    meta: { title: '知识发布与复核', uiCode: 'UI-11-04', staffOnly: true, anyPermissions: [kbPerm(48), kbPerm(49)] },
  },
  {
    path: 'knowledge/feedback',
    name: 'KnowledgeFeedback',
    component: () => import('@/views/knowledge/KnowledgeFeedbackView.vue'),
    meta: { title: '检索反馈与纠错', uiCode: 'UI-11-05', staffOnly: true, anyPermissions: [kbPerm(54), kbPerm(53)] },
  },
  {
    path: 'knowledge/search',
    name: 'KnowledgeSearch',
    component: () => import('@/views/knowledge/KnowledgeSearchView.vue'),
    meta: { title: '员工知识检索与阅读', uiCode: 'UI-11-08', staffOnly: true, anyPermissions: [kbPerm(18)] },
  },
]
