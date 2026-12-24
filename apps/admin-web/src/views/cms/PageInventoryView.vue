<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRouter } from 'vue-router'
import PageHeader from '@/components/PageHeader.vue'
import { MODULE1_PAGES, MODULE2_PAGES, MODULE13_PAGES, CONTRACT_GAPS, DEFERRED_SCOPE_ITEMS, RESOLVED_GAPS } from '@/lib/b2Catalog'
import { useSessionStore } from '@/stores/session'

const router = useRouter()
const session = useSessionStore()
const domainTab = ref<'all' | 'm1' | 'm2' | 'm13' | 'gaps'>('all')
const keyword = ref('')
const realmFilter = ref('')

const pages = computed(() => {
  let list = [...MODULE1_PAGES, ...MODULE2_PAGES, ...MODULE13_PAGES]
  if (domainTab.value === 'm1') list = MODULE1_PAGES
  else if (domainTab.value === 'm2') list = MODULE2_PAGES
  else if (domainTab.value === 'm13') list = MODULE13_PAGES
  const kw = keyword.value.trim().toLowerCase()
  return list.filter((p) => {
    if (realmFilter.value && p.realmKind !== realmFilter.value) return false
    if (kw && !`${p.uiCode} ${p.name} ${p.summary}`.toLowerCase().includes(kw)) return false
    return true
  })
})

function canEnter(perm?: string, anyPerms?: string[]): boolean {
  if (perm && session.can(perm)) return true
  if (anyPerms && anyPerms.some((p) => session.can(p))) return true
  return !perm && !(anyPerms && anyPerms.length)
}

function enter(path: string) {
  void router.push(path)
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="B2 正式页面清单与契约边界总览"
      ui-code="UI-01 / UI-02 / UI-13"
      description="模块 01 正式 27 页（访客 12 + 客户 4 + 员工 11）、模块 02 正式 13 页（员工 12 + 客户 1）、模块 13 CRM 待办子集（UI-13-01 卡片 + UI-13-03 整页）逐编号可追溯"
    >
      <template #breadcrumb>员工 PC 后台 / 官网管理 / B2 正式页面清单</template>
      <template #actions>
        <el-button @click="router.push('/crm/quotes/view')">报价客户确认只读视图</el-button>
        <el-button type="primary" plain @click="router.push('/desk/todos')">个人待办（UI-13-03）</el-button>
      </template>
    </PageHeader>

    <div class="stat-cards">
      <div class="stat-card"><div class="num">27</div><div>模块 01 正式页（员工 11 + 访客核对 12 + 客户 4）</div></div>
      <div class="stat-card"><div class="num">13</div><div>模块 02 正式页（员工 12 + 报价只读客户视图 1）</div></div>
      <div class="stat-card"><div class="num">2</div><div>模块 13 纳入页面（UI-13-01 卡片子集 + UI-13-03）</div></div>
      <div class="stat-card"><div class="num">{{ CONTRACT_GAPS.length }}</div><div>当前剩余顺延/差异/未开放子项（已解除项不再计入）</div></div>
    </div>

    <div class="panel">
      <div class="query-bar">
        <el-radio-group v-model="domainTab">
          <el-radio-button value="all">全部（{{ MODULE1_PAGES.length + MODULE2_PAGES.length + MODULE13_PAGES.length }}）</el-radio-button>
          <el-radio-button value="m1">模块 01（27）</el-radio-button>
          <el-radio-button value="m2">CRM（13）</el-radio-button>
          <el-radio-button value="m13">待办子集（2）</el-radio-button>
          <el-radio-button value="gaps">边界与顺延台账（{{ CONTRACT_GAPS.length }}）</el-radio-button>
        </el-radio-group>
        <template v-if="domainTab !== 'gaps'">
          <el-select v-model="realmFilter" clearable placeholder="全部页面端属性" class="small" style="width: 180px">
            <el-option label="员工 PC 后台业务页" value="staff" />
            <el-option label="访客页后台核对视图" value="visitor" />
            <el-option label="客户中心 / 对客视图" value="customer" />
          </el-select>
          <el-input v-model="keyword" clearable placeholder="搜索 UI 编号、名称或功能关键词" />
        </template>
      </div>

      <el-table v-if="domainTab !== 'gaps'" :data="pages" row-key="uiCode" border>
        <el-table-column prop="uiCode" label="页面编号" width="120" fixed="left">
          <template #default="{ row }"><span class="mono" style="font-weight: 700">{{ row.uiCode }}</span></template>
        </el-table-column>
        <el-table-column prop="name" label="正式页面名称" width="200" fixed="left">
          <template #default="{ row }"><strong>{{ row.name }}</strong></template>
        </el-table-column>
        <el-table-column prop="domain" label="所属域" width="170" />
        <el-table-column label="端属性" width="130">
          <template #default="{ row }">
            <el-tag size="small" :type="row.realmKind === 'staff' ? 'primary' : row.realmKind === 'visitor' ? 'info' : 'warning'">
              {{ row.realmKind === 'staff' ? '员工后台' : row.realmKind === 'visitor' ? '访客（核对视图）' : '客户中心 / 只读' }}
            </el-tag>
          </template>
        </el-table-column>
        <el-table-column prop="summary" label="本批覆盖内容与边界" min-width="420" show-overflow-tooltip />
        <el-table-column label="路由入口" width="230" fixed="right">
          <template #default="{ row }">
            <div class="actions-row">
              <el-button v-if="canEnter(row.perm, row.anyPerms)" size="small" type="primary" link :data-test="`open-page-${row.uiCode}`" @click="enter(row.path)">进入页面</el-button>
              <el-tag v-else size="small" type="info">当前账号无入口权限</el-tag>
              <span class="mono muted" style="font-size: 11px">{{ row.path }}</span>
            </div>
          </template>
        </el-table-column>
      </el-table>

      <template v-else>
        <div class="panel-title">当前有效边界、顺延项与文档差异（活动 {{ CONTRACT_GAPS.length }} 项，P2 已挂载接口均已放开）</div>
        <el-table :data="CONTRACT_GAPS" row-key="code" border>
          <el-table-column prop="code" label="编号" width="120" fixed="left">
            <template #default="{ row }"><strong class="mono">{{ row.code }}</strong></template>
          </el-table-column>
          <el-table-column label="性质" width="110"><template #default="{ row }"><el-tag size="small" :type="row.level === '契约缺口' ? 'warning' : row.level === '顺延项' ? 'info' : 'primary'">{{ row.level }}</el-tag></template></el-table-column>
          <el-table-column prop="title" label="主题" min-width="220" />
          <el-table-column prop="evidence" label="后端代码核对证据" min-width="360" show-overflow-tooltip />
          <el-table-column prop="handling" label="前端处理口径" min-width="380" show-overflow-tooltip />
        </el-table>

        <el-divider content-position="left">明确顺延禁用清单（前端保持禁用不伪造，TECH §14.5）</el-divider>
        <el-table :data="DEFERRED_SCOPE_ITEMS" size="small" row-key="key" border data-test="deferred-scope-table">
          <el-table-column prop="title" label="顺延项目" min-width="210" />
          <el-table-column prop="batch" label="顺延批次" width="180" />
          <el-table-column prop="uiHint" label="前端禁用与展示口径" min-width="320" />
          <el-table-column prop="reason" label="顺延原因" min-width="280" />
        </el-table>

        <el-divider content-position="left">已随后端 fe33f80 解除的历史缺口记录（{{ RESOLVED_GAPS.length }} 项，仅追溯展示、不计入活动阻断）</el-divider>
        <el-collapse data-test="resolved-gaps-collapse">
          <el-collapse-item title="展开查看已解除缺口与后端修复版本（均已在前端放开或改走真实契约）" name="resolved">
            <el-table :data="RESOLVED_GAPS" size="small" row-key="code" border>
              <el-table-column prop="code" label="原编号" width="120"><template #default="{ row }"><span class="mono">{{ row.code }}</span></template></el-table-column>
              <el-table-column prop="resolvedIn" label="解除版本/依据" width="210" />
              <el-table-column prop="title" label="原问题" min-width="220" />
              <el-table-column prop="handling" label="当前处理" min-width="340" />
            </el-table>
          </el-collapse-item>
        </el-collapse>
      </template>
    </div>
  </div>
</template>

<style scoped>
.stat-cards {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
  gap: 14px;
}
.stat-card {
  background: #fff;
  border: 1px solid var(--color-border);
  border-radius: 10px;
  padding: 16px 20px;
  font-size: 13px;
  color: #475569;
}
.stat-card .num {
  font-size: 28px;
  font-weight: 700;
  color: #1553c7;
  line-height: 34px;
  margin-bottom: 4px;
}
</style>
