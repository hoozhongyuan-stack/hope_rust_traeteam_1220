<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import SiteSelect from '@/components/b2/SiteSelect.vue'
import { listRecords } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { formatDateTime } from '@/lib/time'

const router = useRouter()
const ctx = provideB2Context()
const rules = ref<Row[]>([])
const issues = ref<Row[]>([])
const sites = ref<Row[]>([])
const pages = ref<Row[]>([])
const loading = ref(true)
const error = ref<unknown>(null)
const siteId = ref('')
const issueStateFilter = ref('')

const seoVars = reactive({
  product: 'CRM 标准版',
  category: '企业管理软件',
  industry: '软件与技术服务',
  article: '如何选择私有化经营管理平台',
  directory: '行业洞察',
  caseName: '某制造企业数字化实践',
  company: '云枢数智科技有限公司',
})

const templatePreview = computed(() => {
  const pattern = '{行业} · {产品} 选型指南 | {企业}'
  return pattern
    .replace('{行业}', seoVars.industry)
    .replace('{产品}', seoVars.product)
    .replace('{企业}', seoVars.company)
})

const sitePages = computed(() => pages.value.filter((p) => !siteId.value || str(p, 'site_id') === siteId.value))
const filteredRules = computed(() => rules.value.filter((r) => !siteId.value || str(r, 'site_id') === siteId.value))
const filteredIssues = computed(() =>
  issues.value.filter((i) => {
    if (siteId.value && str(i, 'site_id') !== siteId.value) return false
    if (issueStateFilter.value && str(i, 'state') !== issueStateFilter.value) return false
    return true
  }),
)

/** Sitemap 纳入预览：仅 live 且公开、未回收页面；排除 draft/offline/recycled 与客户中心/预览私密页 */
const sitemapPreview = computed(() => {
  return sitePages.value.map((p) => {
    const audience = str(p, 'audience') || 'public'
    const path = str(p, 'path')
    const isPortal = audience !== 'public' || path.startsWith('/portal') || path.includes('preview') || str(p, 'kind') === 'portal_page'
    const included = str(p, 'status') === 'live' && !isPortal
    const reason = included
      ? '纳入公开 Sitemap 候选（仍需服务端规则确认）'
      : str(p, 'status') !== 'live'
        ? `排除：页面状态为 ${str(p, 'status')}（非 live）`
        : '排除：登录后/指定客户/客户中心/预览页属私密范围'
    return { path, status: str(p, 'status'), included, reason }
  })
})

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    await Promise.all([
      ctx.guardedLoad('cms-seo-rule', () => listRecords('cms-seo-rule'), (r) => (rules.value = r), (e) => (error.value = e)),
      ctx.guardedLoad('cms-seo-issue', () => listRecords('cms-seo-issue'), (r) => (issues.value = r)),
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
    <PageHeader title="SEO规则与巡检" ui-code="UI-01-22" description="SEO 优先级：内容独立 SEO ＞ 栏目模板 ＞ 站点默认；问题关闭只能由系统复检驱动（SM0122-1），绝不提供手工假修复按钮">
      <template #breadcrumb>员工 PC 后台 / 官网管理 / SEO规则与巡检</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <el-tooltip content="巡检发起 API-01-021 未挂载（B2-FE-G07），不会生成假 job_id" placement="top"><span><el-button type="primary" disabled>发起整站/指定路径巡检</el-button></span></el-tooltip>
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G07']" />

    <!-- 优先级与变量预览 -->
    <div class="panel">
      <div class="panel-title">三级优先级与模板变量预览（本地规则演算，不写库）</div>
      <div class="priority-cards">
        <div class="prio-card p1"><strong>1. 内容独立 SEO（最高）</strong><p>内容/页面版本独立填写 title、description 时优先采用。</p></div>
        <div class="prio-card p2"><strong>2. 栏目模板</strong><p>栏目未独立设置时按模板变量替换；缺失变量回退默认文案。</p></div>
        <div class="prio-card p3"><strong>3. 站点默认 SEO</strong><p>兜底读取站点 seo.title / description / indexable。</p></div>
      </div>
      <div class="query-bar" style="margin-top: 14px">
        <el-input v-model="seoVars.industry" placeholder="变量：行业" style="width: 180px" />
        <el-input v-model="seoVars.product" placeholder="变量：产品名" style="width: 180px" />
        <el-input v-model="seoVars.company" placeholder="变量：企业名" style="width: 220px" />
        <el-tag type="primary" effect="plain">模板预览结果：{{ templatePreview }}</el-tag>
      </div>
    </div>

    <div class="panel">
      <div class="panel-title">
        <span>SEO 与跳转规则（cms_seo_rule 只读）</span>
        <div class="actions-row">
          <el-tooltip content="规则新建 API-01-033 未挂载（B2-FE-G07）" placement="top"><span><el-button size="small" type="primary" disabled>新建跳转 / TDK 规则</el-button></span></el-tooltip>
          <el-tooltip content="规则启停 API-01-076/077 未挂载（B2-FE-G07）" placement="top"><span><el-button size="small" disabled>启停规则</el-button></span></el-tooltip>
        </div>
      </div>
      <div class="query-bar">
        <SiteSelect v-model="siteId" :sites="sites" placeholder="全部站点" />
      </div>
      <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />
      <el-table :data="filteredRules" size="small" row-key="id">
        <el-table-column label="类型 kind" width="120"><template #default="{ row }">{{ row.kind }}</template></el-table-column>
        <el-table-column prop="rule_key" label="规则键 / 源路径" min-width="180" />
        <el-table-column prop="target" label="目标" min-width="180" />
        <el-table-column label="HTTP 状态码" width="120">
          <template #default="{ row }">
            <el-tag size="small" :type="row.http_code === 301 || row.http_code === 302 ? 'success' : 'info'">{{ row.http_code || '—' }}（仅允许 301/302 跳转）</el-tag>
          </template>
        </el-table-column>
        <el-table-column label="启停" width="100"><template #default="{ row }"><StatusPill :value="row.enabled ? 'active' : 'disabled'" :label="row.enabled ? '启用' : '停用'" /></template></el-table-column>
        <el-table-column label="更新时间" min-width="165"><template #default="{ row }">{{ formatDateTime(str(row, 'updated_at')) }}</template></el-table-column>
      </el-table>
      <EmptyBlock v-if="!filteredRules.length" description="暂无 SEO 规则记录（新建接口未挂载）" />
    </div>

    <div class="panel">
      <div class="panel-title">
        <span>巡检问题明细（cms_seo_issue，SM0122-1）</span>
        <div class="actions-row">
          <el-select v-model="issueStateFilter" clearable size="small" placeholder="全部问题状态" style="width: 160px">
            <el-option label="open 待处理" value="open" />
            <el-option label="fixed 已修复（系统复检）" value="fixed" />
            <el-option label="ignored 已忽略" value="ignored" />
          </el-select>
          <el-tooltip content="忽略/重开 API-01-078/079 未挂载（B2-FE-G07）" placement="top"><span><el-button size="small" disabled>忽略 / 重开问题</el-button></span></el-tooltip>
          <el-tooltip content="正式状态机无 open→fixed 手工边（A01 仅由复检驱动），明确不提供假关闭按钮" placement="top"><span><el-button size="small" type="success" plain disabled>手工标为已修复（禁用）</el-button></span></el-tooltip>
        </div>
      </div>
      <el-table :data="filteredIssues" size="small" row-key="id">
        <el-table-column prop="path" label="问题页面" min-width="140" />
        <el-table-column prop="kind" label="问题类型" width="140" />
        <el-table-column prop="detail" label="具体说明" min-width="220" show-overflow-tooltip />
        <el-table-column label="优化方向 / 修复入口" min-width="200">
          <template #default="{ row }">
            <span class="muted" style="font-size: 12px">核对 TDK、H1、图片 ALT、链接可达性或内部跳转闭环后等待复检</span>
            <el-button size="small" link type="primary" @click="router.push({ path: '/cms/pages', query: { site: str(row, 'site_id') } })">去页面管理</el-button>
          </template>
        </el-table-column>
        <el-table-column label="状态" width="110"><template #default="{ row }"><StatusPill :value="row.state" :label="enumLabel(row.state)" /></template></el-table-column>
        <el-table-column label="最近发现" min-width="165"><template #default="{ row }">{{ formatDateTime(str(row, 'last_seen')) }}</template></el-table-column>
      </el-table>
      <EmptyBlock v-if="!filteredIssues.length" description="当前范围内暂无 SEO 巡检问题记录" />
    </div>

    <div class="panel">
      <div class="panel-title">公开 Sitemap 纳入排除核对预览（本地按公开页边界计算）</div>
      <p class="muted" style="font-size: 13px">规则：排除草稿（draft）、下架/回收、登录后/指定对象内容、客户中心页与预览页；robots 与 sitemap 不替代服务端逐对象鉴权。</p>
      <el-table :data="sitemapPreview" size="small" max-height="320">
        <el-table-column prop="path" label="路径" min-width="180" />
        <el-table-column label="纳入预览" width="100"><template #default="{ row }"><el-tag size="small" :type="row.included ? 'success' : 'info'">{{ row.included ? '纳入' : '排除' }}</el-tag></template></el-table-column>
        <el-table-column prop="reason" label="原因" min-width="280" />
      </el-table>
    </div>
  </div>
</template>

<style scoped>
.priority-cards {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 12px;
}
@media (max-width: 900px) {
  .priority-cards {
    grid-template-columns: 1fr;
  }
}
.prio-card {
  border: 1px solid var(--color-border);
  border-radius: 8px;
  padding: 12px;
  background: #f8faff;
}
.prio-card p {
  margin: 6px 0 0;
  font-size: 13px;
  color: #475569;
}
.prio-card.p1 {
  border-color: #1553c7;
  background: #eef4ff;
}
</style>
