<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import SiteSelect from '@/components/b2/SiteSelect.vue'
import { listRecords, cmsB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { seoIssueTransitionActions, seoRuleTransitionActions, parseJsonObjectText } from '@/lib/b2Logic'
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

onMounted(() => {
  void loadAll().then(() => {
    if (!siteId.value && sites.value.length) siteId.value = str(sites.value[0], 'id')
  })
})

// ---------------- SEO 规则新建（API-01-033）与启停（sm0121-1） ----------------

const SEO_KIND_OPTIONS = [
  { value: 'redirect', label: '跳转规则 redirect（仅 301/302）' },
  { value: 'keyword', label: '关键词 keyword' },
  { value: 'sitemap', label: 'Sitemap 配置 sitemap' },
  { value: 'robots', label: '爬虫协议 robots' },
  { value: 'crawler', label: '收录抓取 crawler' },
  { value: 'canonical', label: '规范链接 canonical' },
  { value: 'friendlink', label: '友情链接 friendlink' },
]

const ruleOpen = ref(false)
const ruleSaving = ref(false)
const ruleError = ref('')
const ruleForm = reactive({ site_id: '', kind: 'redirect', rule_key: '', target: '', http_code: 301, settingsText: '{}' })

function openRuleCreate() {
  Object.assign(ruleForm, {
    site_id: siteId.value || str(sites.value[0], 'id'),
    kind: 'redirect',
    rule_key: `/old-${Date.now().toString(36).slice(-4)}`,
    target: '/',
    http_code: 301,
    settingsText: '{}',
  })
  ruleError.value = ''
  ruleOpen.value = true
}

async function submitRuleCreate() {
  ruleError.value = ''
  const st = parseJsonObjectText(ruleForm.settingsText, 'settings')
  if (!st.ok) {
    ruleError.value = st.error || 'settings JSON 非法'
    return
  }
  if (!ruleForm.site_id || !ruleForm.rule_key.trim()) {
    ruleError.value = '站点与规则键 rule_key 必填'
    return
  }
  if (ruleForm.kind === 'redirect') {
    if (![301, 302].includes(Number(ruleForm.http_code))) {
      ruleError.value = '跳转规则 http_code 仅允许 301 或 302（01_033_CONSTRAINT）'
      return
    }
    if (!ruleForm.target.trim() || ruleForm.target.trim() === ruleForm.rule_key.trim()) {
      ruleError.value = '跳转目标 target 不能为空且不能与源路径 rule_key 相同（防自循环）'
      return
    }
  }
  ruleSaving.value = true
  try {
    await ctx.runAction('seoRule.create', () =>
      cmsB2Api.createSeoRule({
        site_id: ruleForm.site_id,
        kind: ruleForm.kind,
        rule_key: ruleForm.rule_key.trim(),
        ...(ruleForm.target.trim() ? { target: ruleForm.target.trim() } : {}),
        ...(ruleForm.kind === 'redirect' ? { http_code: Number(ruleForm.http_code) } : {}),
        settings: st.value,
      }), {
        throwOnError: true,
        onSuccess: async () => {
          ruleOpen.value = false
          ElMessage.success('SEO 规则已创建（初态 enabled=false 停用，请在行内点击「启用规则」生效）')
          await loadAll()
        },
      })
  } catch (err) {
    ruleError.value = err instanceof Error ? err.message : String(err)
  } finally {
    ruleSaving.value = false
  }
}

const actionDlg = reactive({ open: false, kind: 'rule' as 'rule' | 'issue', row: null as Row | null, act: '', label: '', ruleId: '', reason: '', saving: false })

function openStateAction(kind: 'rule' | 'issue', row: Row, act: string, label: string, ruleId: string, reasonDefault: string) {
  Object.assign(actionDlg, { open: true, kind, row, act, label, ruleId, reason: reasonDefault, saving: false })
}

async function submitStateAction() {
  if (!actionDlg.row || !actionDlg.reason.trim()) return
  actionDlg.saving = true
  try {
    const row = actionDlg.row
    const task = actionDlg.kind === 'rule'
      ? () => cmsB2Api.seoRuleAction(str(row, 'id'), actionDlg.act, actionDlg.reason.trim(), Number(row.row_version || 1))
      : () => cmsB2Api.seoIssueAction(str(row, 'id'), actionDlg.act, actionDlg.reason.trim(), Number(row.row_version || 1))
    await ctx.runTransition(actionDlg.ruleId, {
  resource: (actionDlg.kind === 'rule' ? 'cms-seo-rule' : 'cms-seo-issue'),
  id: str(row, 'id'),
  row: row,
  send: (v: number) => actionDlg.kind === 'rule' ? cmsB2Api.seoRuleAction(str(row, 'id'), actionDlg.act, actionDlg.reason.trim(), v) : cmsB2Api.seoIssueAction(str(row, 'id'), actionDlg.act, actionDlg.reason.trim(), v),
  onSuccess: async () => {
        actionDlg.open = false
        await loadAll()
      },
})
  } finally {
    actionDlg.saving = false
  }
}

// ---------------- SEO 巡检（API-01-021，202 受理 + jobs/{job_id}/progress 轮询） ----------------

const scanOpen = ref(false)
const scanSubmitting = ref(false)
const scanError = ref('')
const scanPathsText = ref('')
const scanJob = ref<Row | null>(null)
const scanPollCount = ref(0)
const scanPolling = ref(false)
const scanFinishedNote = ref('')
const scanLogs = ref<Array<{ time: string; state: string; percent: number; scanned: number; issues: number }>>([])

let pollTimer: ReturnType<typeof setTimeout> | null = null

function clearPollTimer() {
  if (pollTimer !== null) {
    clearTimeout(pollTimer)
    pollTimer = null
  }
}

onBeforeUnmount(clearPollTimer)

function openScanDialog() {
  scanPathsText.value = ''
  scanError.value = ''
  if (!siteId.value && sites.value.length) scanPathsText.value = ''
  scanOpen.value = true
}

function pollJobProgress(jobId: string) {
  clearPollTimer()
  scanPolling.value = true
  const tick = async (attempt: number) => {
    try {
      const prog = await cmsB2Api.jobProgress(jobId)
      scanJob.value = prog
      scanPollCount.value = attempt + 1
      scanLogs.value = [
        {
          time: formatDateTime(new Date().toISOString()),
          state: str(prog, 'state'),
          percent: Number(prog.percent || 0),
          scanned: Number(prog.scanned || 0),
          issues: Number(prog.issues || 0),
        },
        ...scanLogs.value.slice(0, 19),
      ]
      if (str(prog, 'state') !== 'running') {
        scanPolling.value = false
        scanFinishedNote.value = `任务 ${jobId.slice(0, 8)}… 已结束（state=${str(prog, 'state')}）：扫描 ${Number(prog.scanned || 0)} 项，命中问题 ${Number(prog.issues || 0)} 个；进度经 GET /staff/jobs/{job_id}/progress 轮询回读。`
        await loadAll()
        return
      }
      if (attempt >= 24) {
        scanPolling.value = false
        scanFinishedNote.value = '进度轮询已达最大次数上限（任务仍为 running），可点击「继续轮询进度」再次查询。'
        return
      }
      pollTimer = setTimeout(() => void tick(attempt + 1), 800)
    } catch (err) {
      scanPolling.value = false
      scanError.value = err instanceof Error ? `进度查询失败：${err.message}` : String(err)
    }
  }
  void tick(0)
}

async function submitScan() {
  scanError.value = ''
  scanFinishedNote.value = ''
  const sid = siteId.value || str(sites.value[0], 'id')
  if (!sid) {
    scanError.value = '请先选择巡检目标站点'
    return
  }
  const paths = Array.from(new Set(scanPathsText.value.split(/[\n,，\s]+/).map((s) => s.trim()).filter(Boolean)))
  for (const p of paths) {
    if (!p.startsWith('/') || p.startsWith('//') || p.length > 512) {
      scanError.value = `巡检路径「${p}」不合法：须为以单个 / 开头的站内路径且 ≤512 字符`
      return
    }
  }
  scanSubmitting.value = true
  try {
    await ctx.runAction('seoScan.create', () => cmsB2Api.createSeoScan(sid, paths), {
      throwOnError: true,
      onSuccess: async (res) => {
        scanOpen.value = false
        const jobId = str(res, 'job_id') || str(res, 'id')
        scanJob.value = { ...res, job_id: jobId }
        scanLogs.value = []
        scanPollCount.value = 0
        // 无论首响应 202 的 state 是什么，统一走 GET /staff/jobs/{job_id}/progress 轮询确认真实进度
        pollJobProgress(jobId)
      },
    })
  } catch (err) {
    scanError.value = err instanceof Error ? err.message : String(err)
  } finally {
    scanSubmitting.value = false
  }
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="SEO规则与巡检" ui-code="UI-01-22" description="SEO/跳转规则新建与启停、巡检发起（202 受理 + 任务进度轮询）与问题忽略/重开均已接真实接口；A01 系统复检关闭边不开放人工代点" >
      <template #breadcrumb>员工 PC 后台 / 官网管理 / SEO规则与巡检</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <ActionButton rule-id="seoScan.create" label="发起整站/指定路径巡检" type="primary" test-id="open-seo-scan-btn" @click="openScanDialog" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G09', 'B2-FE-G10']" />

    <!-- 巡检任务进度卡片（真实 GET /staff/jobs/{job_id}/progress 轮询） -->
    <div v-if="scanJob" class="panel" data-test="seo-scan-progress-panel">
      <div class="panel-title">
        <span>巡检任务进度（jobs/progress 轮询）</span>
        <div class="actions-row">
          <el-tag size="small" type="info" data-test="seo-scan-job-id">job_id: {{ scanJob.job_id }}</el-tag>
          <StatusPill :value="str(scanJob, 'state')" :label="str(scanJob, 'state') === 'succeeded' ? '已完成 succeeded' : str(scanJob, 'state')" />
          <el-button v-if="!scanPolling" size="small" @click="pollJobProgress(str(scanJob, 'job_id'))">重新查询进度</el-button>
        </div>
      </div>
      <el-progress :percentage="Number(scanJob.percent || 0)" :status="str(scanJob, 'state') === 'succeeded' ? 'success' : undefined" data-test="seo-scan-progress-bar" />
      <div class="actions-row" style="margin-top: 8px; font-size: 13px" data-test="seo-scan-stats">
        <span>状态：<strong>{{ str(scanJob, 'state') }}</strong></span>
        <span>已扫描页面：<strong>{{ Number(scanJob.scanned || 0) }}</strong></span>
        <span>命中问题数：<strong>{{ Number(scanJob.issues || 0) }}</strong></span>
        <span class="muted">进度接口轮询次数：{{ scanPollCount }}{{ scanPolling ? '（轮询中…）' : '' }}</span>
      </div>
      <el-alert v-if="scanFinishedNote" type="success" :closable="false" show-icon :title="scanFinishedNote" style="margin-top: 10px" data-test="seo-scan-finished" />
      <ErrorBanner v-if="scanError && !scanOpen" :error="new Error(scanError)" title="进度查询失败" @close="scanError = ''" />
    </div>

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
        <span>SEO 与跳转规则（cms_seo_rule）</span>
        <ActionButton rule-id="seoRule.create" label="新建跳转 / SEO 规则" size="small" type="primary" test-id="open-seo-rule-create" @click="openRuleCreate" />
      </div>
      <div class="query-bar">
        <SiteSelect v-model="siteId" :sites="sites" placeholder="全部站点" />
      </div>
      <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />
      <el-table :data="filteredRules" size="small" row-key="id" data-test="seo-rules-table">
        <el-table-column label="类型 kind" width="115"><template #default="{ row }">{{ row.kind }}</template></el-table-column>
        <el-table-column prop="rule_key" label="规则键 / 源路径" min-width="170" />
        <el-table-column prop="target" label="目标" min-width="160"><template #default="{ row }">{{ row.target || '—' }}</template></el-table-column>
        <el-table-column label="HTTP 状态码" width="130">
          <template #default="{ row }">
            <el-tag size="small" :type="row.http_code === 301 || row.http_code === 302 ? 'success' : 'info'">{{ row.http_code || '—' }}</el-tag>
          </template>
        </el-table-column>
        <el-table-column label="启停" width="100"><template #default="{ row }"><StatusPill :value="row.enabled ? 'active' : 'disabled'" :label="row.enabled ? '启用' : '停用'" /></template></el-table-column>
        <el-table-column label="操作" width="150" fixed="right">
          <template #default="{ row }">
            <template v-for="opt in seoRuleTransitionActions(row)" :key="opt.act">
              <ActionButton :rule-id="opt.ruleId" :label="opt.label" size="small" plain :test-id="`seo-rule-act-${opt.act}-${row.id}`" @click="openStateAction('rule', row, opt.act, opt.label, opt.ruleId, opt.reasonDefault)" />
            </template>
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock v-if="!filteredRules.length" description="暂无 SEO 规则记录（点击右上角「新建跳转 / SEO 规则」创建，创建后初态停用，需手动启用）" />
    </div>

    <div class="panel">
      <div class="panel-title">
        <span>巡检问题明细（cms_seo_issue，SM0122-1）</span>
        <div class="actions-row">
          <el-select v-model="issueStateFilter" clearable size="small" placeholder="全部问题状态" style="width: 170px">
            <el-option label="open 待处理" value="open" />
            <el-option label="fixed 已修复" value="fixed" />
            <el-option label="ignored 已忽略" value="ignored" />
          </el-select>
          <el-tooltip content="SM0122-1-A01 执行主体为「系统复检」：问题消失由巡检自动置 fixed；后端已返回 422 01_078_STATE 拒绝人工 A01，前端按钮保持禁用" placement="top">
            <span><el-button size="small" type="success" plain disabled>人工标已修复 A01（系统复检边禁用）</el-button></span>
          </el-tooltip>
        </div>
      </div>
      <el-alert type="info" :closable="false" show-icon title="巡检与问题状态口径说明" description="巡检检查当前发布快照的标题、描述与图片 ALT：命中问题新增或累计 hits 并将 fixed/ignored 复发项重开；本次巡检范围内未再命中的 open 问题由系统自动置为 fixed（关闭告警），ignored 保持忽略不自动关闭。运营手工仅可忽略（a02）与重开（a03 fixed / a04 ignored）；人工 a01 已被服务端 422 拒绝并保持禁用。" style="margin-bottom: 12px" />
      <el-table :data="filteredIssues" size="small" row-key="id" data-test="seo-issues-table">
        <el-table-column prop="path" label="问题页面" min-width="130" />
        <el-table-column prop="kind" label="问题类型" width="150" />
        <el-table-column prop="detail" label="具体说明" min-width="200" show-overflow-tooltip />
        <el-table-column label="修复入口" width="170">
          <template #default="{ row }">
            <el-button size="small" link type="primary" @click="router.push({ path: '/cms/pages', query: { site: str(row, 'site_id') } })">去页面/装修管理</el-button>
          </template>
        </el-table-column>
        <el-table-column label="状态" width="100"><template #default="{ row }"><StatusPill :value="row.state" :label="enumLabel(row.state)" /></template></el-table-column>
        <el-table-column label="最近发现" width="165"><template #default="{ row }">{{ formatDateTime(str(row, 'last_seen')) }}</template></el-table-column>
        <el-table-column label="操作" width="150" fixed="right">
          <template #default="{ row }">
            <template v-for="opt in seoIssueTransitionActions(row)" :key="opt.act">
              <ActionButton :rule-id="opt.ruleId" :label="opt.label" size="small" plain :test-id="`seo-issue-act-${opt.act}-${row.id}`" @click="openStateAction('issue', row, opt.act, opt.label, opt.ruleId, opt.reasonDefault)" />
            </template>
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock v-if="!filteredIssues.length" description="当前范围内暂无 SEO 巡检问题记录（可点击右上角发起真实巡检生成）" />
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

    <!-- 新建 SEO 规则 -->
    <el-dialog v-model="ruleOpen" title="新建 SEO / 跳转规则（API-01-033）" width="580px" data-test="seo-rule-create-dialog">
      <div v-if="ruleError" class="field-error-msg" role="alert" data-test="seo-rule-create-error">{{ ruleError }}</div>
      <el-form label-position="top" @submit.prevent="submitRuleCreate">
        <el-form-item label="目标站点 site_id" required>
          <el-select v-model="ruleForm.site_id" style="width: 100%" data-test="seo-rule-site-select">
            <el-option v-for="s in sites" :key="str(s, 'id')" :value="str(s, 'id')" :label="`${str(s, 'name')}（${str(s, 'code')}）`" />
          </el-select>
        </el-form-item>
        <div style="display: grid; grid-template-columns: 1.2fr 1fr; gap: 12px">
          <el-form-item label="规则类型 kind" required>
            <el-select v-model="ruleForm.kind" style="width: 100%" data-test="seo-rule-kind-select">
              <el-option v-for="k in SEO_KIND_OPTIONS" :key="k.value" :label="k.label" :value="k.value" />
            </el-select>
          </el-form-item>
          <el-form-item v-if="ruleForm.kind === 'redirect'" label="跳转状态码 http_code（仅 301/302）" required>
            <el-select v-model="ruleForm.http_code" style="width: 100%" data-test="seo-rule-code-select">
              <el-option label="301 永久重定向" :value="301" />
              <el-option label="302 临时重定向" :value="302" />
            </el-select>
          </el-form-item>
        </div>
        <el-form-item label="规则键 rule_key（redirect 为源路径，同站同 kind 唯一）" required><el-input v-model="ruleForm.rule_key" maxlength="512" class="mono" data-test="seo-rule-key-input" /></el-form-item>
        <el-form-item v-if="ruleForm.kind === 'redirect' || ruleForm.kind === 'canonical'" label="目标地址 target（不得自指或形成循环）" :required="ruleForm.kind === 'redirect'"><el-input v-model="ruleForm.target" maxlength="512" class="mono" placeholder="如 /new-page" data-test="seo-rule-target-input" /></el-form-item>
        <el-form-item label="扩展 settings（JSON 对象，path/target 字段长度 ≤512）"><el-input v-model="ruleForm.settingsText" type="textarea" :rows="2" class="mono" data-test="seo-rule-settings-input" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="ruleOpen = false">取消</el-button>
        <ActionButton rule-id="seoRule.create" label="创建规则" :loading="ruleSaving" test-id="submit-seo-rule-create" @click="submitRuleCreate" />
      </template>
    </el-dialog>

    <!-- 发起巡检 -->
    <el-dialog v-model="scanOpen" title="发起 SEO 巡检（API-01-021，202 受理）" width="560px" data-test="seo-scan-dialog">
      <div v-if="scanError" class="field-error-msg" role="alert" data-test="seo-scan-error">{{ scanError }}</div>
      <el-alert type="info" :closable="false" show-icon title="巡检范围说明" description="巡检对象为站点当前生效发布快照（cms_release_item）中的页面：检查标题 title、SEO description 与图片区块 alt；paths 留空表示全部已发布路由。提交返回 202 后前端立即轮询 GET /staff/jobs/{job_id}/progress。" style="margin-bottom: 12px" />
      <p style="font-size: 13px">目标站点：<strong>{{ str(sites.find((s) => str(s, 'id') === (siteId || str(sites[0], 'id'))) || {}, 'name') }}</strong></p>
      <el-form label-position="top" @submit.prevent="submitScan">
        <el-form-item label="指定巡检路径 paths（可选；每行或逗号分隔，以 / 开头；留空巡检全部已发布快照）">
          <el-input v-model="scanPathsText" type="textarea" :rows="4" placeholder="/&#10;/products" class="mono" data-test="seo-scan-paths-input" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="scanSubmitting" @click="scanOpen = false">取消</el-button>
        <ActionButton rule-id="seoScan.create" label="提交巡检并跟踪进度" :loading="scanSubmitting" test-id="submit-seo-scan" @click="submitScan" />
      </template>
    </el-dialog>

    <!-- 通用启停/忽略/重开原因弹窗 -->
    <el-dialog v-model="actionDlg.open" :title="`${actionDlg.label}（${actionDlg.act}）`" width="480px" data-test="seo-action-dialog">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <el-form label-position="top" @submit.prevent="submitStateAction">
        <el-form-item label="操作原因（1~500 字）" required>
          <el-input v-model="actionDlg.reason" type="textarea" :rows="3" maxlength="500" data-test="seo-action-reason" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="actionDlg.open = false">取消</el-button>
        <el-button type="primary" :loading="actionDlg.saving" :disabled="!actionDlg.reason.trim()" data-test="submit-seo-action" @click="submitStateAction">确认提交</el-button>
      </template>
    </el-dialog>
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
