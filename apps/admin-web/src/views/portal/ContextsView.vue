<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage, ElMessageBox } from 'element-plus'
import { portalApi, settingsApi, orgApi } from '@/lib/api'
import type { ContextOption, CmsSite, SysEntity, OrgDept } from '@/types/api'
import { useSessionStore } from '@/stores/session'
import { describeApiError } from '@/lib/http'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'

const router = useRouter()
const session = useSessionStore()

const contexts = ref<ContextOption[]>([])
const sites = ref<CmsSite[]>([])
const entities = ref<SysEntity[]>([])
const depts = ref<OrgDept[]>([])
const loading = ref(false)
const error = ref<unknown>(null)
const switching = ref<string | null>(null)
const lastSwitchResult = computed(() => session.lastSwitchNotice)

const currentItem = computed(() => contexts.value.find((c) => c.current) || null)

const currentSiteLabel = computed(() => {
  if (!session.me?.site_id) return '未绑定特定站点（按授权范围访问）'
  const byContext = currentItem.value?.site_id === session.me.site_id ? currentItem.value : contexts.value.find((c) => c.site_id === session.me?.site_id)
  const bySite = sites.value.find((s) => s.id === session.me?.site_id)
  return bySite ? `${bySite.name}（${bySite.code}）` : byContext ? `${byContext.company} · ${byContext.host}` : `站点 ${session.me.site_id}`
})

const primaryDept = computed(() => depts.value.find((d) => d.id === session.me?.primary_dept_id) || null)
const primaryEntityName = computed(() => {
  const eid = primaryDept.value?.entity_id
  if (!eid) return ''
  const ent = entities.value.find((e) => e.id === eid)
  return ent ? `${ent.name}（${ent.code}）` : `主体 ${eid}`
})

async function load() {
  loading.value = true
  error.value = null
  try {
    contexts.value = await portalApi.contexts()
    session.contexts = contexts.value
  } catch (err) {
    error.value = err
    contexts.value = []
  } finally {
    loading.value = false
  }
  // 名称展示辅助读取：无权限时静默回退到 ID 显示，不放宽服务端权限
  if (session.me?.realm === 'staff') {
    const [sRes, eRes, dRes] = await Promise.allSettled([
      settingsApi.sites(),
      settingsApi.entities(),
      orgApi.depts(),
    ])
    sites.value = sRes.status === 'fulfilled' ? sRes.value : []
    entities.value = eRes.status === 'fulfilled' ? eRes.value : []
    depts.value = dRes.status === 'fulfilled' ? dRes.value : []
  }
}

onMounted(() => {
  void load()
})

async function switchCustomer(item: ContextOption) {
  if (!item.member_id) return
  if (!session.csrfReady) {
    session.openReauth('空间切换会轮换会话 Cookie，需要当前会话防伪令牌。请先完成口令验证。')
    return
  }
  try {
    await ElMessageBox.confirm(
      `目标企业/站点：${item.company} / ${item.host}\n切换后旧会话立即失效、新会话令牌仅经 HttpOnly Cookie 下发，当前页面筛选与未保存内容将被清空。`,
      `确认切换空间`,
      {
        confirmButtonText: '确认切换并轮换会话',
        cancelButtonText: '取消',
        type: 'warning',
      },
    )
  } catch {
    return
  }
  switching.value = item.member_id
  error.value = null
  try {
    const res = await session.switchCustomerSpace(item.member_id)
    ElMessage.success('客户空间已切换，会话已轮换并清空旧视图数据')
  } catch (err) {
    error.value = err
  } finally {
    switching.value = null
  }
}

async function staffSwitchSite(item: ContextOption) {
  try {
    await ElMessageBox.confirm(
      `将退出当前会话，并前往登录页指定目标站点（${item.host}，${item.site_id}）重新进行口令与 MFA 验证。`,
      '员工跨站点登录切换',
      { confirmButtonText: '退出并前往目标站点登录', cancelButtonText: '取消', type: 'info' },
    )
  } catch {
    return
  }
  switching.value = item.site_id
  try {
    await session.logout()
    await router.push({ path: '/login', query: { site_id: item.site_id, reason: 'site-switch' } })
  } finally {
    switching.value = null
  }
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="切换企业与站点"
      ui-code="UI-09-12"
      description="G08 可选空间查询与上下文切换；会话令牌只经 Cookie 下发，不落地本地存储"
      :extra-meta="session.me?.realm === 'customer' ? '客户身份域' : '员工身份域'"
    >
      <template #breadcrumb>空间与身份 / 切换企业与站点</template>
      <template #actions>
        <el-button :loading="loading" data-test="refresh-contexts" @click="load">刷新可选空间</el-button>
      </template>
    </PageHeader>

    <ErrorBanner :error="error" @close="error = null" @retry="load" />

    <el-alert
      v-if="lastSwitchResult"
      type="warning"
      show-icon
      closable
      style="align-items: flex-start"
      @close="session.clearSwitchNotice()"
    >
      <template #title>空间切换成功：Cookie 已轮换，写入前需重新口令验证</template>
      <template #default>
        <div class="mono" style="margin-top: 4px">
          customer_id={{ lastSwitchResult.customer_id }}；site_id={{ lastSwitchResult.site_id }}
        </div>
        <div style="margin-top: 4px">
          接口按契约只返回上述两个字段，响应体不含任何会话令牌；新 Cookie 的 CSRF 防伪值需重新验证获取。
        </div>
        <el-button size="small" type="primary" style="margin-top: 8px" @click="session.openReauth('空间切换后刷新新会话的内存防伪令牌')">
          立即重新口令验证以恢复写入
        </el-button>
      </template>
    </el-alert>

    <div class="current-grid">
      <div class="panel">
        <div class="panel-title">当前身份与空间</div>
        <el-descriptions :column="1" border>
          <el-descriptions-item label="当前用户">{{ session.me?.display_name }}</el-descriptions-item>
          <el-descriptions-item label="身份域">{{ session.me?.realm === 'customer' ? '客户' : '员工' }}</el-descriptions-item>
          <el-descriptions-item label="当前站点">{{ currentSiteLabel }}</el-descriptions-item>
          <el-descriptions-item v-if="session.me?.realm === 'customer'" label="当前企业">
            {{ currentItem?.company || (session.me?.customer_id ? `客户 ${session.me.customer_id}` : '—') }}
          </el-descriptions-item>
          <el-descriptions-item v-if="session.me?.realm === 'staff'" label="主岗所属主体（参考）">
            {{ primaryEntityName || (primaryDept ? '部门未绑定主体' : '—（当前视图未返回主岗部门明细）') }}
          </el-descriptions-item>
          <el-descriptions-item v-if="session.me?.member_id" label="成员关系">
            <span class="mono">{{ session.me.member_id }}</span>
          </el-descriptions-item>
        </el-descriptions>
      </div>

      <div class="panel">
        <div class="panel-title">多主体与跨站边界说明</div>
        <ul class="boundary-list">
          <li v-if="session.me?.realm === 'customer'">
            客户可在本页选择本人的有效成员关系切换企业空间（API-09-018），切换事务在服务端撤销旧会话并签发新 Cookie。
          </li>
          <li v-else>
            员工后端接口 <span class="mono">POST /portal/context</span> 仅对客户服务（员工调用返回 409）。员工跨站切换采用「退出并指定 X-Site-ID 重新登录」。
          </li>
          <li>
            签约主体隔离：B1 主体归属由员工主岗任职/授权规则决定，后端未提供独立“切换主体”接口（已登记契约缺口清单），请勿手工伪造主体参数。
          </li>
          <li>
            跨站限制（B1-R15）：会话已绑定站点时，空间切换只能沿用原站点；跨站一次性码兑换接口（API-09-025）不在 B1 实现范围。
          </li>
        </ul>
      </div>
    </div>

    <div class="panel">
      <div class="panel-title">
        <span>列出可选空间（G08 / API-09-087）</span>
        <span class="muted" style="font-size: 12px; font-weight: 400">共 {{ contexts.length }} 个可进入空间</span>
      </div>

      <div v-loading="loading">
        <div v-if="contexts.length" class="space-cards">
          <div v-for="item in contexts" :key="`${item.member_id || 'staff'}-${item.site_id}`" class="space-card" :class="{ current: item.current }">
            <div style="display: flex; justify-content: space-between; align-items: flex-start; gap: 8px">
              <div style="font-weight: 600; font-size: 16px; line-height: 24px">{{ item.company || item.host }}</div>
              <StatusPill v-if="item.current" value="active" label="当前空间" />
            </div>
            <div class="muted" style="font-size: 12px; margin-top: 8px">
              {{ session.me?.realm === 'customer' ? '站点/域名标识' : '站点编码' }}：{{ item.host }}
            </div>
            <div v-if="item.customer_id" class="mono muted" style="margin-top: 4px">customer_id：{{ item.customer_id.slice(0, 18) }}…</div>
            <div class="mono muted" style="margin-top: 4px">site_id：{{ item.site_id }}</div>
            <div v-if="item.member_id" class="mono muted" style="margin-top: 2px">member_id：{{ item.member_id }}</div>

            <div style="margin-top: 16px" class="actions-row">
              <el-tooltip
                v-if="!item.current"
                :disabled="session.csrfReady || session.me?.realm !== 'customer'"
                content="切换空间需当前会话 CSRF 防伪令牌，请先重新口令验证"
                placement="top"
              >
                <span>
                  <el-button
                    v-if="session.me?.realm === 'customer'"
                    type="primary"
                    :loading="switching === item.member_id"
                    :disabled="!session.csrfReady"
                    :data-test="`switch-space-${item.site_id}`"
                    @click="item.member_id && switchCustomer(item)"
                  >
                    切换到此空间
                  </el-button>
                </span>
              </el-tooltip>
              <el-button
                v-if="!item.current && session.me?.realm === 'staff'"
                type="primary"
                plain
                :loading="switching === item.site_id"
                @click="staffSwitchSite(item)"
              >
                退出并去该站点登录
              </el-button>
              <span v-if="item.current" class="muted" style="font-size: 12px">正在使用的空间</span>
            </div>
          </div>
        </div>
        <el-empty v-else-if="!loading && !error" description="暂无已授权的可切换空间，请联系管理员配置成员关系或站点范围" />
      </div>
      <div class="muted" style="font-size: 12px; margin-top: 12px">
        排查提示：若已知站点存在但未列出，请检查会话绑定的站点（X-Site-ID）、站点状态及授权规则中的 site_ids / scope 范围。
      </div>
      <div v-if="error" class="muted" style="font-size: 12px">{{ describeApiError(error) }}</div>
    </div>
  </div>
</template>

<style scoped>
.current-grid {
  display: grid;
  grid-template-columns: minmax(0, 1.2fr) minmax(0, 1fr);
  gap: 16px;
}

.boundary-list {
  margin: 0;
  padding-left: 20px;
  color: var(--color-text-secondary);
  line-height: 24px;
}

.space-cards {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(320px, 1fr));
  gap: 16px;
}

.space-card {
  border: 1px solid var(--color-border);
  border-radius: var(--radius-panel);
  padding: 16px;
  background: #fff;
}

.space-card.current {
  border-color: var(--color-primary);
  box-shadow: 0 0 0 1px rgba(21, 83, 199, 0.15);
}

@media (max-width: 991px) {
  .current-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
