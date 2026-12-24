<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import SiteSelect from '@/components/b2/SiteSelect.vue'
import { listRecords } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { computeCampaignWindow } from '@/lib/b2Logic'
import { formatMoney } from '@/lib/decimal'
import { str, type Row } from '@/lib/b2Types'
import { formatDateTime } from '@/lib/time'

const ctx = provideB2Context()
const campaigns = ref<Row[]>([])
const costs = ref<Row[]>([])
const prompts = ref<Row[]>([])
const sites = ref<Row[]>([])
const pages = ref<Row[]>([])
const loading = ref(true)
const error = ref<unknown>(null)

const siteId = ref('')
const windowFilter = ref('')
const costChannelFilter = ref('')

const filteredCampaigns = computed(() =>
  campaigns.value.filter((c) => {
    if (siteId.value && str(c, 'site_id') !== siteId.value) return false
    if (windowFilter.value && computeCampaignWindow(c.starts_at, c.ends_at, Date.now()).code !== windowFilter.value) return false
    return true
  }),
)

const filteredCosts = computed(() =>
  costs.value.filter((c) => {
    if (!costChannelFilter.value) return true
    const camp = campaigns.value.find((x) => str(x, 'id') === str(c, 'campaign_id'))
    return str(camp, 'channel') === costChannelFilter.value
  }),
)

const channels = computed(() => Array.from(new Set(campaigns.value.map((c) => str(c, 'channel')).filter(Boolean))))

function pageTitleOf(pageId: unknown): string {
  const p = pages.value.find((x) => str(x, 'id') === String(pageId || ''))
  return p ? `${str(p, 'title')}（${str(p, 'path')} · ${str(p, 'status')}）` : str({ v: pageId }, 'v') || '—'
}

function trackingUrlOf(c: Row): string {
  const site = sites.value.find((s) => str(s, 'id') === str(c, 'site_id'))
  const p = pages.value.find((x) => str(x, 'id') === str(c, 'page_id'))
  const host = site ? `${str(site, 'code')}.example.invalid` : '未绑定域名'
  const path = p ? str(p, 'path') : '/'
  const params = new URLSearchParams()
  params.set('utm_source', str(c, 'channel') || 'channel')
  params.set('campaign_id', str(c, 'id'))
  params.set('code', str(c, 'code'))
  return `https://${host}${path}?${params.toString()}`
}

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    await Promise.all([
      ctx.guardedLoad('cms-campaign', () => listRecords('cms-campaign'), (r) => (campaigns.value = r), (e) => (error.value = e)),
      ctx.guardedLoad('cms-campaign-cost', () => listRecords('cms-campaign-cost'), (r) => (costs.value = r)),
      ctx.guardedLoad('cms-prompt', () => listRecords('cms-prompt'), (r) => (prompts.value = r)),
      ctx.guardedLoad('cms-site', () => listRecords('cms-site'), (r) => (sites.value = r)),
      ctx.guardedLoad('cms-page', () => listRecords('cms-page'), (r) => (pages.value = r)),
    ])
  } finally {
    loading.value = false
  }
}
onMounted(loadAll)
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="渠道推广与费用" ui-code="UI-01-21" description="活动窗口 SM0117-1 由起止时间派生（planned/active/ended），不可手工改写；渠道费用与弹窗为真实台账只读核对">
      <template #breadcrumb>员工 PC 后台 / 官网管理 / 渠道推广与费用</template>
      <template #actions><el-button :loading="loading" @click="loadAll">刷新台账</el-button></template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G07']" />

    <div class="panel">
      <div class="panel-title">
        <span>推广活动台账（{{ filteredCampaigns.length }}）</span>
        <div class="actions-row">
          <el-tooltip content="活动配置接口 API-01-019 未挂载（B2-FE-G07）" placement="top"><span><el-button type="primary" size="small" disabled>配置推广活动</el-button></span></el-tooltip>
          <el-button size="small" disabled title="二维码生成依赖活动创建返回 url 与 qr_file_id，当前写接口未挂载">下载活动二维码</el-button>
        </div>
      </div>
      <div class="query-bar">
        <SiteSelect v-model="siteId" :sites="sites" placeholder="全部站点" />
        <el-select v-model="windowFilter" clearable placeholder="派生投放窗口" class="small" style="width: 180px">
          <el-option label="planned 未开始" value="planned" />
          <el-option label="active 投放期" value="active" />
          <el-option label="ended 已结束" value="ended" />
        </el-select>
      </div>
      <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />
      <el-table v-if="filteredCampaigns.length || loading" :data="filteredCampaigns" v-loading="loading" row-key="id">
        <el-table-column label="活动编码 / 计划" min-width="180"><template #default="{ row }"><div style="font-weight: 600">{{ row.code }}</div><div class="muted">{{ row.plan }}</div></template></el-table-column>
        <el-table-column prop="channel" label="渠道" width="130" />
        <el-table-column label="落地页（同站有效前置）" min-width="220"><template #default="{ row }">{{ pageTitleOf(row.page_id) }}</template></el-table-column>
        <el-table-column label="起止时间" min-width="210"><template #default="{ row }">{{ formatDateTime(str(row, 'starts_at')) }} ~ {{ formatDateTime(str(row, 'ends_at')) }}</template></el-table-column>
        <el-table-column label="派生窗口" width="140">
          <template #default="{ row }">
            <StatusPill :value="computeCampaignWindow(row.starts_at, row.ends_at, Date.now()).code" :label="computeCampaignWindow(row.starts_at, row.ends_at, Date.now()).label" />
          </template>
        </el-table-column>
        <el-table-column label="跟踪链接（派生预览，非服务端回执）" min-width="260">
          <template #default="{ row }">
            <span class="mono" style="font-size: 11px">{{ trackingUrlOf(row) }}</span>
            <div class="muted" style="font-size: 11px">提示：域名占位仅示意参数结构，正式 url 须由活动配置接口返回。</div>
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock v-else description="暂无渠道推广活动记录（活动配置写接口未挂载）" />
    </div>

    <div class="panel">
      <div class="panel-title">
        <span>渠道费用明细（cms_campaign_cost）</span>
        <el-tooltip content="费用登记 API-01-020 未挂载（B2-FE-G07），禁止用假编号冒充幂等落库" placement="top"><span><el-button size="small" type="primary" disabled>登记渠道费用</el-button></span></el-tooltip>
      </div>
      <div class="query-bar">
        <el-select v-model="costChannelFilter" clearable placeholder="按活动渠道筛选" class="small" style="width: 200px">
          <el-option v-for="ch in channels" :key="ch" :label="ch" :value="ch" />
        </el-select>
      </div>
      <el-table :data="filteredCosts" size="small" row-key="id">
        <el-table-column prop="cost_no" label="费用编号（幂等键）" min-width="150" />
        <el-table-column label="所属活动" min-width="160"><template #default="{ row }">{{ str(campaigns.find((c) => str(c, 'id') === str(row, 'campaign_id')) || {}, 'code') || row.campaign_id }}</template></el-table-column>
        <el-table-column label="归属期间" min-width="170"><template #default="{ row }">{{ row.start_on }} ~ {{ row.end_on }}</template></el-table-column>
        <el-table-column label="投入金额（含税口径按原单）" width="170"><template #default="{ row }">{{ formatMoney(row.amount) }}</template></el-table-column>
        <el-table-column label="归属日期" width="170"><template #default="{ row }">{{ formatDateTime(str(row, 'created_at')) }}</template></el-table-column>
      </el-table>
      <EmptyBlock v-if="!filteredCosts.length" description="暂无渠道费用记录" />
    </div>

    <div class="panel">
      <div class="panel-title"><span>营销弹窗配置台账（cms_prompt，SM0118-1）</span></div>
      <el-table :data="prompts" size="small" row-key="id">
        <el-table-column prop="name" label="弹窗名称" min-width="160" />
        <el-table-column label="关联表单" min-width="150"><template #default="{ row }">{{ row.form_id || '—' }}</template></el-table-column>
        <el-table-column label="每日上限 / 冷却" width="170"><template #default="{ row }">{{ row.daily_limit }} 次 / 冷却 {{ row.cooldown_minutes }} 分钟</template></el-table-column>
        <el-table-column label="启停状态" width="110"><template #default="{ row }"><StatusPill :value="row.enabled ? 'active' : 'disabled'" :label="row.enabled ? '启用' : '停用'" /></template></el-table-column>
      </el-table>
      <EmptyBlock v-if="!prompts.length" description="暂无营销弹窗配置（弹窗启停 API-01-072/073 未挂载）" />
    </div>

    <!-- 统计趋势：不伪造 -->
    <div class="panel">
      <div class="panel-title">流量与获客成本趋势（跨模块依赖）</div>
      <el-empty description="统计服务未开放 / 暂无统计批次（模块 14 报表 API-14-003 属 B6；0 线索时不计算获客单价，显示「—」而非 0 元）" :image-size="80" />
      <p class="muted" style="font-size: 13px">获客成本公式（正式口径备查）：对应渠道投入 ÷ 归属新增成交客户数，仅对非零分母精确计算；投放词与搜索实际关键词分开列示，未取得的关键词显示「未知」。</p>
    </div>
  </div>
</template>
