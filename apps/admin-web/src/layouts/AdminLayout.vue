<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { ArrowDown, Expand, Fold, Switch } from '@element-plus/icons-vue'
import { useSessionStore } from '@/stores/session'
import { MODULE1_PAGES, MODULE2_PAGES } from '@/lib/b2Catalog'
import { MODULE3_PAGES } from '@/lib/b3Catalog'
import { MODULE4_PAGES } from '@/lib/projectCatalog'
import { TICKET_STAFF_PAGES } from '@/lib/ticketCatalog'
import { MODULE6_PAGES } from '@/lib/financeCatalog'
import { MODULE6_S2_PAGES } from '@/lib/financeS2Catalog'
import { MODULE6_S3_PAGES } from '@/lib/financeS3Catalog'
import { MODULE10_PAGES } from '@/lib/workflowCatalog'
import { MODULE11_PAGES } from '@/lib/knowledgeCatalog'
import { AI_ADMIN_PAGES } from '@/lib/aiCatalog'
import { formatDateTime } from '@/lib/time'
import ReauthDialog from '@/components/ReauthDialog.vue'
import MySessionsDrawer from '@/components/MySessionsDrawer.vue'

interface MenuItem {
  title: string
  uiCode: string
  path: string
  perm?: string
  anyPerms?: string[]
  staffOnly?: boolean
}

interface MenuGroup {
  title: string
  items: MenuItem[]
}

const MENU_GROUPS: MenuGroup[] = [
  {
    title: '组织架构与权限',
    items: [
      { title: '组织与部门负责人', uiCode: 'UI-09-01', path: '/org/departments', perm: 'API-09-055' },
      { title: '岗位与默认角色', uiCode: 'UI-09-02', path: '/org/positions', perm: 'API-09-057' },
      { title: '员工档案与任职', uiCode: 'UI-09-03', path: '/org/employees', perm: 'API-09-059' },
      { title: '账号处置与设备', uiCode: 'UI-09-04', path: '/org/accounts', perm: 'API-09-063' },
      { title: '角色与限时授权', uiCode: 'UI-09-14', path: '/org/roles', perm: 'API-09-067' },
      { title: '权限矩阵与核验', uiCode: 'UI-09-15', path: '/org/permissions', anyPerms: ['API-09-069', 'API-09-022'] },
      { title: '调岗离职交接', uiCode: 'UI-09-16', path: '/org/handovers', staffOnly: true },
    ],
  },
  {
    title: '空间与身份',
    items: [
      { title: '切换企业与站点', uiCode: 'UI-09-12', path: '/portal/contexts' },
    ],
  },
  {
    title: '系统设置',
    items: [
      { title: '企业与签约主体', uiCode: 'UI-15-01', path: '/settings/company', perm: 'API-15-068' },
      { title: '参数版本与预览', uiCode: 'UI-15-04', path: '/settings/parameters', perm: 'API-15-072' },
      { title: '工作日历与例外', uiCode: 'UI-15-05', path: '/settings/calendars', perm: 'API-15-073' },
      { title: '字典管理', uiCode: 'UI-15-07', path: '/settings/dictionaries', perm: 'API-15-077' },
    ],
  },
  {
    title: '工作台与消息中心',
    items: [
      { title: '我的工作台（CRM 待办）', uiCode: 'UI-13-01', path: '/desk/workbench', perm: 'API-13-003', staffOnly: true },
      { title: '个人与团队待办', uiCode: 'UI-13-03', path: '/desk/todos', perm: 'API-13-003', staffOnly: true },
    ],
  },
  {
    title: '官网管理',
    items: [
      ...MODULE1_PAGES.filter((p) => p.realmKind === 'staff').map((p) => ({
        title: p.name,
        uiCode: p.uiCode,
        path: p.path,
        perm: p.anyPerms?.length ? undefined : p.perm,
        anyPerms: p.anyPerms,
        staffOnly: true,
      })),
      { title: '正式 27+13 页面清单', uiCode: 'UI-01', path: '/cms/page-inventory', perm: 'API-01-083', staffOnly: true },
    ],
  },
  {
    title: 'CRM 客户管理',
    items: MODULE2_PAGES.map((p) => ({
      title: p.uiCode === 'UI-02-13' ? '客户确认报价只读视图' : p.name,
      uiCode: p.uiCode,
      path: p.path,
      perm: p.uiCode === 'UI-02-13' ? undefined : p.anyPerms?.length ? undefined : p.perm,
      anyPerms: p.uiCode === 'UI-02-13' ? ['API-02-105', 'API-02-136'] : p.anyPerms,
      staffOnly: p.uiCode !== 'UI-02-13',
    })),
  },
  {
    title: '合同管理',
    items: MODULE3_PAGES.map((p) => ({
      title: p.name,
      uiCode: p.uiCode,
      path: p.path,
      perm: p.perm,
      staffOnly: true,
    })),
  },
  {
    title: '项目交付',
    items: MODULE4_PAGES.map((p) => ({
      title: p.name,
      uiCode: p.uiCode,
      path: p.path,
      perm: p.perm,
      staffOnly: true,
    })),
  },
  {
    title: '工单管理',
    items: TICKET_STAFF_PAGES.map((p) => ({
      title: p.title,
      uiCode: p.uiCode,
      path: p.path,
      perm: p.permission,
      anyPerms: p.anyPermissions,
      staffOnly: true,
    })),
  },
  {
    title: '财务管理',
    items: [...MODULE6_PAGES, ...MODULE6_S2_PAGES, ...MODULE6_S3_PAGES].map((p) => ({
      title: p.title,
      uiCode: p.uiCode,
      path: p.path,
      perm: p.permission,
      anyPerms: p.anyPermissions && p.anyPermissions.length ? p.anyPermissions : undefined,
      staffOnly: true,
    })),
  },
  {
    title: '企业知识库',
    items: MODULE11_PAGES.map((p) => ({ title: p.title, uiCode: p.uiCode, path: p.path, anyPerms: p.anyPermissions, staffOnly: p.staffOnly })),
  },
  {
    title: '审批中心',
    items: MODULE10_PAGES.map((p) => ({
      title: p.title,
      uiCode: p.uiCode,
      path: p.path,
      anyPerms: p.anyPermissions,
      staffOnly: true,
    })),
  },
  {
    title: '客户中心',
    items: MODULE1_PAGES.filter((p) => p.domain === '模块 01 官网管理' && p.realmKind === 'customer').map((p) => ({
      title: p.name,
      uiCode: p.uiCode,
      path: p.path,
      anyPerms: ['API-09-087', 'API-01-083'],
    })),
  },
  {
    title: 'AI 智能体',
    items: AI_ADMIN_PAGES.map((p) => ({
      title: p.shortTitle,
      uiCode: p.uiCode,
      path: p.path,
      anyPerms: [...p.anyPermissions],
      staffOnly: true,
    })),
  },
]

const route = useRoute()
const router = useRouter()
const session = useSessionStore()

const collapsed = ref(false)
const mobileOpen = ref(false)
const isNarrow = ref(false)
const sessionsOpen = ref(false)
const loggingOut = ref(false)

const viewKey = computed(() => `${route.fullPath}#${session.contextEpoch}`)
const activePath = computed(() => route.path)

const visibleGroups = computed(() =>
  MENU_GROUPS.map((group) => ({
    ...group,
    items: group.items.filter((item) => {
      if (item.staffOnly && session.me?.realm !== 'staff') return false
      if (item.perm && !session.can(item.perm)) return false
      if (item.anyPerms && !item.anyPerms.some((p) => session.can(p))) return false
      return true
    }),
  })).filter((group) => group.items.length > 0),
)

function updateViewport() {
  const w = window.innerWidth
  isNarrow.value = w < 992
  collapsed.value = w >= 992 && w < 1200
  if (!isNarrow.value) mobileOpen.value = false
}

onMounted(() => {
  updateViewport()
  window.addEventListener('resize', updateViewport)
})

onBeforeUnmount(() => {
  window.removeEventListener('resize', updateViewport)
})

function toggleNav() {
  if (isNarrow.value) {
    mobileOpen.value = !mobileOpen.value
  } else {
    collapsed.value = !collapsed.value
  }
}

function navigate(path: string) {
  mobileOpen.value = false
  void router.push(path)
}

async function recoverAndNotify() {
  const token = await session.recoverCsrf(true)
  if (token) {
    ElMessage.success('已通过 GET /auth/csrf 恢复当前会话防伪令牌')
  } else {
    ElMessage.warning('自动恢复未成功，请使用重新口令验证')
  }
}

async function onLogout() {
  loggingOut.value = true
  try {
    const res = await session.logout()
    if (res.serverRevoked) {
      ElMessage.success('已安全退出，服务端会话已注销')
      void router.replace('/login')
    } else {
      ElMessage({
        type: 'warning',
        duration: 8000,
        message:
          '已清除本机界面数据，但服务端会话注销未确认（可能缺少 CSRF 防伪令牌）。请重新登录后立即退出，确保旧会话被服务端撤销。',
      })
      void router.replace({ path: '/login', query: { reason: 'logout-unconfirmed' } })
    }
  } finally {
    loggingOut.value = false
  }
}
</script>

<template>
  <div class="admin-shell" :class="{ 'nav-collapsed': collapsed && !isNarrow }">
    <div v-if="isNarrow && mobileOpen" class="nav-backdrop" @click="mobileOpen = false" />
    <aside class="admin-aside" :class="{ open: mobileOpen, collapsed: collapsed && !isNarrow }" aria-label="主导航">
      <div class="brand-block">
        <div class="brand-mark" aria-hidden="true">H</div>
        <div v-if="!(collapsed && !isNarrow)" class="brand-text">
          <div class="brand-name">经营管理平台</div>
          <div class="brand-sub">{{ session.me?.realm === 'customer' ? '客户服务中心' : '企业经营管理平台' }}</div>
        </div>
      </div>
      <el-scrollbar class="menu-scroll">
        <nav aria-label="业务模块">
          <div v-for="group in visibleGroups" :key="group.title" class="menu-group">
            <div v-if="!(collapsed && !isNarrow)" class="menu-group-title">{{ group.title }}</div>
            <a
              v-for="item in group.items"
              :key="item.path"
              href="#"
              class="menu-item"
              :class="{ active: activePath === item.path }"
              :title="`${item.title}（${item.uiCode}）`"
              @click.prevent="navigate(item.path)"
            >
              <span class="menu-indicator" aria-hidden="true" />
              <span v-if="!(collapsed && !isNarrow)" class="menu-label">{{ item.title }}</span>
              <span v-else class="menu-short">{{ item.title.slice(0, 1) }}</span>
            </a>
          </div>
        </nav>
      </el-scrollbar>
    </aside>

    <div class="admin-body">
      <header class="admin-topbar">
        <div class="topbar-left">
          <el-button text aria-label="折叠或展开导航" :icon="collapsed || isNarrow ? Expand : Fold" @click="toggleNav" />
          <el-tag size="small" :type="session.me?.realm === 'customer' ? 'warning' : 'primary'" effect="light">
            {{ session.me?.realm === 'customer' ? '客户身份域' : '员工身份域' }}
          </el-tag>
          <el-button text class="space-trigger" :icon="Switch" @click="navigate('/portal/contexts')">
            <span>当前空间</span>
            <span class="mono" v-if="session.me?.site_id">站点 {{ session.me.site_id.slice(0, 8) }}…</span>
            <span v-else>未绑定特定站点</span>
            <span v-if="session.me?.customer_id" class="mono">企业 {{ session.me.customer_id.slice(0, 8) }}…</span>
          </el-button>
        </div>
        <div class="topbar-right">
          <el-button v-if="!session.csrfReady" size="small" type="warning" plain @click="session.openReauth('当前缺少内存中的防伪令牌，重新验证后可继续写入。')">
            写入需重新验证
          </el-button>
          <el-dropdown trigger="click">
            <span class="user-entry" tabindex="0">
              {{ session.me?.display_name || '当前用户' }}
              <el-icon style="margin-left: 4px"><ArrowDown /></el-icon>
            </span>
            <template #dropdown>
              <el-dropdown-menu>
                <div class="user-menu-meta">
                  <div class="mono">账号 {{ session.me?.account_id.slice(0, 8) }}…</div>
                  <div>会话到期：{{ formatDateTime(session.sessionExpiresAt) }}</div>
                </div>
                <el-dropdown-item divided @click="sessionsOpen = true">我的在线设备</el-dropdown-item>
                <el-dropdown-item @click="session.openReauth('主动刷新会话与防伪令牌')">重新验证会话</el-dropdown-item>
                <el-dropdown-item divided :disabled="loggingOut" @click="onLogout">安全退出</el-dropdown-item>
              </el-dropdown-menu>
            </template>
          </el-dropdown>
        </div>
      </header>

      <div class="csrf-banner-wrap" v-if="session.me && !session.csrfReady && (!session.csrfNoticeDismissed || session.csrfAlertMessage)">
        <el-alert
          type="warning"
          show-icon
          :closable="!session.csrfAlertMessage"
          @close="session.csrfNoticeDismissed = true"
        >
          <template #title>当前会话防伪令牌尚未就绪</template>
          <div>
            {{ session.csrfAlertMessage || '可尝试从当前 Cookie 会话（GET /auth/csrf）重新获取防伪令牌；若会话已失效请重新口令验证。防伪值只存内存，不落本地存储。' }}
          </div>
          <div style="margin-top: 6px" class="actions-row">
            <el-button size="small" type="primary" plain @click="recoverAndNotify">尝试自动恢复防伪令牌</el-button>
            <el-button size="small" plain @click="session.openReauth('重新口令验证以刷新会话与防伪令牌')">重新口令验证</el-button>
          </div>
        </el-alert>
      </div>

      <main id="main-content" class="admin-main" tabindex="-1">
        <router-view :key="viewKey" />
      </main>
    </div>

    <ReauthDialog />
    <MySessionsDrawer v-model="sessionsOpen" />
  </div>
</template>

<style scoped>
.admin-shell {
  min-height: 100vh;
}

.admin-aside {
  position: fixed;
  left: 0;
  top: 0;
  bottom: 0;
  width: var(--sidebar-width);
  background: #08162F;
  color: #B6C8E2;
  z-index: 30;
  display: flex;
  flex-direction: column;
  transition: width 160ms ease;
}

.admin-aside.collapsed {
  width: var(--sidebar-collapsed);
}

.brand-block {
  height: var(--topbar-height);
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 0 16px;
  border-bottom: 1px solid rgba(182, 200, 226, 0.16);
  flex-shrink: 0;
}

.brand-mark {
  width: 32px;
  height: 32px;
  border-radius: 8px;
  background: #54E3ED;
  color: #08162F;
  font-weight: 700;
  display: flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
}

.brand-name {
  color: #F5FAFF;
  font-weight: 600;
  font-size: 15px;
}

.brand-sub {
  color: #B6C8E2;
  font-size: 11px;
}

.menu-scroll {
  flex: 1;
}

.menu-group {
  padding: 10px 8px 4px;
}

.menu-group-title {
  padding: 6px 10px;
  font-size: 12px;
  color: #8DA3C4;
}

.menu-item {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 40px;
  padding: 8px 12px;
  margin: 2px 0;
  border-radius: 6px;
  color: #DCE7F7;
  text-decoration: none !important;
  font-size: 14px;
}

.menu-item:hover {
  background: rgba(84, 227, 237, 0.1);
}

.menu-item.active {
  background: rgba(84, 227, 237, 0.16);
  color: #F5FAFF;
  font-weight: 600;
}

.menu-item.active .menu-indicator {
  background: #54E3ED;
}

.menu-indicator {
  width: 4px;
  height: 16px;
  border-radius: 2px;
  background: transparent;
  flex-shrink: 0;
}

.menu-short {
  width: 100%;
  text-align: center;
  color: #F5FAFF;
}

.menu-label {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.admin-body {
  min-width: 0;
  margin-left: var(--sidebar-width);
  min-height: 100vh;
  display: flex;
  flex-direction: column;
  transition: margin-left 160ms ease;
}

.nav-collapsed .admin-body {
  margin-left: var(--sidebar-collapsed);
}

.admin-topbar {
  position: sticky;
  top: 0;
  z-index: 20;
  height: var(--topbar-height);
  background: #FFFFFF;
  border-bottom: 1px solid var(--color-border);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 0 var(--page-padding);
}

.topbar-left,
.topbar-right {
  display: flex;
  align-items: center;
  gap: 12px;
  flex-wrap: wrap;
}

.space-trigger {
  color: var(--color-text);
}

.user-entry {
  cursor: pointer;
  color: var(--color-primary);
  font-weight: 500;
  display: inline-flex;
  align-items: center;
  padding: 6px 0;
}

.user-menu-meta {
  padding: 6px 16px;
  font-size: 12px;
  color: var(--color-text-secondary);
  line-height: 18px;
}

.csrf-banner-wrap {
  padding: 12px var(--page-padding) 0;
}

.admin-main {
  flex: 1;
  padding: 20px var(--page-padding) 32px;
  max-width: 1920px;
  width: 100%;
  margin: 0 auto;
}

.nav-backdrop {
  position: fixed;
  inset: 0;
  background: rgba(8, 22, 47, 0.36);
  z-index: 25;
}

@media (max-width: 991px) {
  .admin-aside {
    transform: translateX(-100%);
    width: var(--sidebar-width);
  }
  .admin-aside.open {
    transform: translateX(0);
  }
  .admin-body,
  .nav-collapsed .admin-body {
    margin-left: 0;
  }
  .space-trigger span:first-child {
    display: none;
  }
}

@media (max-width: 767px) {
  .admin-topbar {
    height: auto;
    min-height: 64px;
    padding: 8px 12px;
  }
  .topbar-left .mono {
    display: none;
  }
  .topbar-left {
    flex: 1 1 100%;
    min-width: 0;
  }
  .space-trigger {
    min-width: 0;
    max-width: 100%;
  }
  .space-trigger span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .user-entry {
    max-width: 120px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
}
</style>
