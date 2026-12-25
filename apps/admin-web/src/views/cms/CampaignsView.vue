<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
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
import { computeCampaignWindow, promptTransitionActions, validateCostAmount } from '@/lib/b2Logic'
import { formatMoney } from '@/lib/decimal'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { formatDateTime, localInputToRfc3339, toLocalInputValue } from '@/lib/time'

const ctx = provideB2Context()
const campaigns = ref<Row[]>([])
const costs = ref<Row[]>([])
const prompts = ref<Row[]>([])
const sites = ref<Row[]>([])
const pages = ref<Row[]>([])
const domains = ref<Row[]>([])
const loading = ref(true)
const error = ref<unknown>(null)

const siteId = ref('')
const windowFilter = ref('')
const costChannelFilter = ref('')

// 服务端新建回执 url（键 campaign_id）
const serverUrls = reactive<Record<string, string>>({})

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

function verifiedHostForSite(sid: string): string {
  const ds = domains.value.filter((d) => str(d, 'site_id') === sid && str(d, 'verify_state') === 'verified' && !d.released_at)
  const pick = ds.find((d) => Boolean(d.primary_flag)) || ds[0]
  return pick ? str(pick, 'host') : ''
}

/** 真实跟踪链接：优先使用创建回执 url（补已核验主域 scheme），否则按本站 verified 域名 + path + utm 参数拼接，绝不使用 .example.invalid 假域名。 */
function trackingUrlOf(c: Row): string {
  const sid = str(c, 'site_id')
  const host = verifiedHostForSite(sid)
  if (serverUrls[str(c, 'id')]) {
    return host ? `https://${host}${serverUrls[str(c, 'id')]}` : serverUrls[str(c, 'id')]
  }
  const p = pages.value.find((x) => str(x, 'id') === str(c, 'page_id'))
  const path = p ? str(p, 'path') : '/'
  const params = new URLSearchParams()
  params.set('utm_source', str(c, 'channel') || 'channel')
  params.set('utm_campaign', str(c, 'code'))
  return `${host ? `https://${host}` : ''}${path}?${params.toString()}`
}

async function copyText(text: string) {
  if (navigator.clipboard?.writeText) {
    await navigator.clipboard.writeText(text).then(() => ElMessage.success('跟踪链接已复制')).catch(() => ElMessage.info(text))
  } else {
    ElMessage.info(text)
  }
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
      ctx.guardedLoad('cms-domain', () => listRecords('cms-domain'), (r) => (domains.value = r)),
    ])
  } finally {
    loading.value = false
  }
}
onMounted(loadAll)

// ---------------- 活动创建（API-01-019） ----------------
const campOpen = ref(false)
const campSaving = ref(false)
const campError = ref('')
const campLastReceipt = ref('')
const campForm = reactive({ site_id: '', channel: 'sem_baidu', plan: '', page_id: '', startsLocal: '', endsLocal: '' })

function openCampCreate() {
  const now = new Date()
  campForm.site_id = siteId.value || str(sites.value[0], 'id')
  campForm.channel = 'sem_baidu'
  campForm.plan = ''
  campForm.page_id = ''
  campForm.startsLocal = toLocalInputValue(now)
  campForm.endsLocal = toLocalInputValue(new Date(now.getTime() + 7 * 86_400_000))
  campError.value = ''
  campLastReceipt.value = ''
  campOpen.value = true
}

async function submitCampCreate() {
  campError.value = ''
  const starts = localInputToRfc3339(campForm.startsLocal)
  const ends = campForm.endsLocal ? localInputToRfc3339(campForm.endsLocal) : ''
  if (!campForm.site_id || !campForm.page_id) {
    campError.value = '请选择目标站点与同属该站点的落地页 page_id'
    return
  }
  if (!campForm.channel.trim() || !campForm.plan.trim()) {
    campError.value = '投放渠道 channel（≤48 字）与计划说明 plan（≤120 字）均必填'
    return
  }
  if (!starts || (ends && Date.parse(ends) <= Date.parse(starts))) {
    campError.value = '结束时间必须晚于开始时间（否则服务端返回 422 01_019_CAMPAIGN）'
    return
  }
  campSaving.value = true
  try {
    await ctx.runAction('campaign.create', () =>
      cmsB2Api.createCampaign(campForm.site_id, {
        channel: campForm.channel.trim(),
        plan: campForm.plan.trim(),
        page_id: campForm.page_id,
        starts_at: starts,
        ...(ends ? { ends_at: ends } : {}),
      }), {
        throwOnError: true,
        onSuccess: async (res) => {
          const cid = str(res, 'campaign_id') || str(res, 'id')
          if (cid && typeof res.url === 'string') serverUrls[cid] = res.url
          campLastReceipt.value = `已创建活动 campaign_id=${cid}，服务端返回跟踪路径 url=${str(res, 'url')}`
          ElMessage.success('推广活动已创建')
          await loadAll()
        },
      })
  } catch (err) {
    campError.value = err instanceof Error ? err.message : String(err)
  } finally {
    campSaving.value = false
  }
}

// ---------------- 渠道费用登记（API-01-020） ----------------
const costOpen = ref(false)
const costSaving = ref(false)
const costError = ref('')
const costForm = reactive({ campaign_id: '', cost_no: '', start_on: '', end_on: '', amount: '' })

function openCostCreate() {
  costForm.campaign_id = str(filteredCampaigns.value[0], 'id') || str(campaigns.value[0], 'id')
  costForm.cost_no = `COST-${Date.now().toString(36).toUpperCase()}`
  const today = toLocalInputValue(new Date()).slice(0, 10)
  costForm.start_on = today
  costForm.end_on = today
  costForm.amount = ''
  costError.value = ''
  costOpen.value = true
}

async function submitCostCreate() {
  costError.value = ''
  const amt = validateCostAmount(costForm.amount)
  if (!costForm.campaign_id || !costForm.cost_no.trim()) {
    costError.value = '所属活动与费用编号 cost_no 必填'
    return
  }
  if (!costForm.start_on || !costForm.end_on || costForm.end_on < costForm.start_on) {
    costError.value = '归属起止日期必填且结束日期不得早于开始日期'
    return
  }
  if (!amt.ok) {
    costError.value = amt.error || '金额格式非法'
    return
  }
  costSaving.value = true
  try {
    await ctx.runAction('campaign.cost', () =>
      cmsB2Api.createCampaignCost(costForm.campaign_id, {
        cost_no: costForm.cost_no.trim(),
        start_on: costForm.start_on,
        end_on: costForm.end_on,
        amount: amt.value,
      }), {
        throwOnError: true,
        onSuccess: async () => {
          costOpen.value = false
          ElMessage.success('渠道费用已登记（十进制 NUMERIC 入库，cost_no 全局去重）')
          await loadAll()
        },
      })
  } catch (err) {
    costError.value = err instanceof Error ? err.message : String(err)
  } finally {
    costSaving.value = false
  }
}

// ---------------- 弹窗启停（SM0118-1） ----------------
const promptActOpen = ref(false)
const promptActTarget = ref<{ row: Row; act: string; ruleId: string; label: string; reasonDefault: string } | null>(null)
const promptActReason = ref('')

function startPromptTransition(row: Row) {
  const opt = promptTransitionActions(row)[0]
  promptActTarget.value = { row, act: opt.act, ruleId: opt.ruleId, label: opt.label, reasonDefault: opt.reasonDefault }
  promptActReason.value = opt.reasonDefault
  promptActOpen.value = true
}

async function submitPromptTransition() {
  if (!promptActTarget.value || !promptActReason.value.trim()) return
  const { row, act, ruleId, label } = promptActTarget.value
  await ctx.runTransition(ruleId, {
  resource: 'cms-prompt',
  id: str(row, 'id'),
  row: row,
  send: (v: number) => cmsB2Api.promptAction(str(row, 'id'), act, promptActReason.value.trim(), v),
  onSuccess: async () => {
      promptActOpen.value = false
      await loadAll()
    },
})
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="渠道推广与费用" ui-code="UI-01-21" description="活动创建与窗口 SM0117-1 派生、渠道费用精确十进制登记、营销弹窗启停均已接真实接口；B6 获客成本统计保持未开放说明" >
      <template #breadcrumb>员工 PC 后台 / 官网管理 / 渠道推广与费用</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新台账</el-button>
        <ActionButton rule-id="campaign.cost" label="登记渠道费用" plain test-id="open-cost-create-btn" @click="openCostCreate" />
        <ActionButton rule-id="campaign.create" label="配置推广活动" type="primary" test-id="open-campaign-create-btn" @click="openCampCreate" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G07', 'B2-FE-G09']" />

    <div class="panel">
      <div class="panel-title">
        <span>推广活动台账（{{ filteredCampaigns.length }}）</span>
        <ActionButton rule-id="campaign.create" label="配置推广活动" type="primary" size="small" test-id="campaign-create-inline-btn" @click="openCampCreate" />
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
      <el-table v-if="filteredCampaigns.length || loading" :data="filteredCampaigns" v-loading="loading" row-key="id" data-test="campaigns-table">
        <el-table-column label="活动编码 / 计划" min-width="180"><template #default="{ row }"><div style="font-weight: 600">{{ row.code }}</div><div class="muted">{{ row.plan }}</div></template></el-table-column>
        <el-table-column prop="channel" label="渠道" width="120" />
        <el-table-column label="落地页（同站有效前置）" min-width="200"><template #default="{ row }">{{ pageTitleOf(row.page_id) }}</template></el-table-column>
        <el-table-column label="起止时间" min-width="210"><template #default="{ row }">{{ formatDateTime(str(row, 'starts_at')) }} ~ {{ formatDateTime(str(row, 'ends_at')) }}</template></el-table-column>
        <el-table-column label="派生窗口" width="130">
          <template #default="{ row }">
            <StatusPill :value="computeCampaignWindow(row.starts_at, row.ends_at, Date.now()).code" :label="computeCampaignWindow(row.starts_at, row.ends_at, Date.now()).label" />
          </template>
        </el-table-column>
        <el-table-column label="跟踪链接（按本站 verified 域名与活动参数）" min-width="280">
          <template #default="{ row }">
            <div class="mono" style="font-size: 12px; word-break: break-all">{{ trackingUrlOf(row) }}</div>
            <el-button size="small" link type="primary" @click="copyText(trackingUrlOf(row))">复制链接</el-button>
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock v-else description="暂无渠道推广活动记录（可点击右上角「配置推广活动」创建真实活动）" />
    </div>

    <div class="panel">
      <div class="panel-title">
        <span>渠道费用明细（cms_campaign_cost）</span>
        <ActionButton rule-id="campaign.cost" label="登记渠道费用" type="primary" size="small" test-id="cost-create-inline-btn" @click="openCostCreate" />
      </div>
      <div class="query-bar">
        <el-select v-model="costChannelFilter" clearable placeholder="按活动渠道筛选" class="small" style="width: 200px">
          <el-option v-for="ch in channels" :key="ch" :label="ch" :value="ch" />
        </el-select>
      </div>
      <el-table :data="filteredCosts" size="small" row-key="id" data-test="costs-table">
        <el-table-column prop="cost_no" label="费用编号（幂等业务号）" min-width="150" />
        <el-table-column label="所属活动" min-width="160"><template #default="{ row }">{{ str(campaigns.find((c) => str(c, 'id') === str(row, 'campaign_id')) || {}, 'code') || row.campaign_id }}</template></el-table-column>
        <el-table-column label="归属期间" min-width="170"><template #default="{ row }">{{ row.start_on }} ~ {{ row.end_on }}</template></el-table-column>
        <el-table-column label="投入金额（十进制 NUMERIC）" width="170"><template #default="{ row }">{{ formatMoney(row.amount) }}</template></el-table-column>
        <el-table-column label="登记时间" width="170"><template #default="{ row }">{{ formatDateTime(str(row, 'created_at')) }}</template></el-table-column>
      </el-table>
      <EmptyBlock v-if="!filteredCosts.length" description="暂无渠道费用记录（点击「登记渠道费用」录入，cost_no 重复服务端 409 01_020_COST 拒绝）" />
    </div>

    <div class="panel">
      <div class="panel-title">
        <span>营销弹窗配置台账（cms_prompt，SM0118-1 启停已开放）</span>
        <el-tooltip content="cms_prompt 新建 POST 路由未在 B2 提供（仅启停动作可用，见 B2-FE-G07）" placement="top"><span><el-button size="small" disabled>新建弹窗（未开放）</el-button></span></el-tooltip>
      </div>
      <el-table :data="prompts" size="small" row-key="id" data-test="prompts-table">
        <el-table-column prop="name" label="弹窗名称" min-width="160" />
        <el-table-column label="关联表单" min-width="150"><template #default="{ row }">{{ row.form_id || '—' }}</template></el-table-column>
        <el-table-column label="每日上限 / 冷却" width="170"><template #default="{ row }">{{ row.daily_limit }} 次 / 冷却 {{ row.cooldown_minutes }} 分钟</template></el-table-column>
        <el-table-column label="启停状态" width="110"><template #default="{ row }"><StatusPill :value="row.enabled ? 'active' : 'disabled'" :label="row.enabled ? '启用' : '停用'" /></template></el-table-column>
        <el-table-column label="操作" width="140">
          <template #default="{ row }">
            <template v-for="opt in promptTransitionActions(row)" :key="opt.act">
              <ActionButton :rule-id="opt.ruleId" :label="opt.label" size="small" :danger="row.enabled" plain :test-id="`prompt-act-${opt.act}-${row.id}`" @click="startPromptTransition(row)" />
            </template>
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock v-if="!prompts.length" description="暂无营销弹窗配置记录（后端未提供弹窗新建接口；已有弹窗可在上方表格直接启停）" />
    </div>

    <!-- 统计趋势：不伪造 -->
    <div class="panel">
      <div class="panel-title">流量与获客成本趋势（跨模块依赖 B6）</div>
      <el-empty description="统计服务未开放 / 暂无统计批次（模块 14 报表 API-14-003 属 B6；0 线索时不计算获客单价，显示「—」而非 0 元）" :image-size="80" />
      <p class="muted" style="font-size: 13px">获客成本公式（正式口径备查）：对应渠道投入 ÷ 归属新增成交客户数，仅对非零分母精确计算；投放词与搜索实际关键词分开列示，未取得的关键词显示「未知」。</p>
    </div>

    <!-- 活动创建弹窗 -->
    <el-dialog v-model="campOpen" title="配置推广活动（API-01-019）" width="600px" data-test="campaign-create-dialog">
      <div v-if="campError" class="field-error-msg" role="alert" data-test="campaign-create-error">{{ campError }}</div>
      <el-alert v-if="campLastReceipt" type="success" :closable="false" show-icon :title="campLastReceipt" style="margin-bottom: 12px" data-test="campaign-create-receipt" />
      <el-form label-position="top" @submit.prevent="submitCampCreate">
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="所属站点（落地页须同站）" required>
            <el-select v-model="campForm.site_id" style="width: 100%" data-test="campaign-site-select">
              <el-option v-for="s in sites" :key="str(s, 'id')" :value="str(s, 'id')" :label="`${str(s, 'name')}（${str(s, 'code')}）`" />
            </el-select>
          </el-form-item>
          <el-form-item label="投放渠道 channel（≤48）" required><el-input v-model="campForm.channel" maxlength="48" data-test="campaign-channel-input" /></el-form-item>
        </div>
        <el-form-item label="推广计划说明 plan（≤120）" required><el-input v-model="campForm.plan" maxlength="120" data-test="campaign-plan-input" /></el-form-item>
        <el-form-item label="落地页 page_id（须属于所选站点）" required>
          <el-select v-model="campForm.page_id" filterable style="width: 100%" data-test="campaign-page-select">
            <el-option v-for="p in pages.filter((x) => !campForm.site_id || str(x, 'site_id') === campForm.site_id)" :key="str(p, 'id')" :value="str(p, 'id')" :label="`${str(p, 'title')}（${str(p, 'path')} · ${enumLabel(p.status)}）`" />
          </el-select>
        </el-form-item>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="开始时间 starts_at（业务时区 +08:00）" required><el-date-picker v-model="campForm.startsLocal" type="datetime" value-format="YYYY-MM-DDTHH:mm" style="width: 100%" data-test="campaign-start-input" /></el-form-item>
          <el-form-item label="结束时间 ends_at（可选，须晚于开始）"><el-date-picker v-model="campForm.endsLocal" type="datetime" value-format="YYYY-MM-DDTHH:mm" style="width: 100%" data-test="campaign-end-input" /></el-form-item>
        </div>
      </el-form>
      <template #footer>
        <el-button @click="campOpen = false">关闭</el-button>
        <ActionButton rule-id="campaign.create" label="创建推广活动" :loading="campSaving" test-id="submit-campaign-create" @click="submitCampCreate" />
      </template>
    </el-dialog>

    <!-- 费用登记弹窗 -->
    <el-dialog v-model="costOpen" title="登记渠道费用（API-01-020）" width="540px" data-test="cost-create-dialog">
      <div v-if="costError" class="field-error-msg" role="alert" data-test="cost-create-error">{{ costError }}</div>
      <el-form label-position="top" @submit.prevent="submitCostCreate">
        <el-form-item label="所属推广活动" required>
          <el-select v-model="costForm.campaign_id" filterable style="width: 100%" data-test="cost-campaign-select">
            <el-option v-for="c in campaigns" :key="str(c, 'id')" :value="str(c, 'id')" :label="`${str(c, 'code')} · ${str(c, 'plan')}`" />
          </el-select>
        </el-form-item>
        <el-form-item label="费用编号 cost_no（全局唯一去重）" required><el-input v-model="costForm.cost_no" maxlength="64" class="mono" data-test="cost-no-input" /></el-form-item>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="开始日期 start_on" required><el-date-picker v-model="costForm.start_on" type="date" value-format="YYYY-MM-DD" style="width: 100%" data-test="cost-start-input" /></el-form-item>
          <el-form-item label="结束日期 end_on" required><el-date-picker v-model="costForm.end_on" type="date" value-format="YYYY-MM-DD" style="width: 100%" data-test="cost-end-input" /></el-form-item>
        </div>
        <el-form-item label="投入金额 amount（十进制字符串，最多两位小数）" required><el-input v-model="costForm.amount" placeholder="如 3200.00" class="mono" data-test="cost-amount-input" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="costOpen = false">取消</el-button>
        <ActionButton rule-id="campaign.cost" label="提交费用登记" :loading="costSaving" test-id="submit-cost-create" @click="submitCostCreate" />
      </template>
    </el-dialog>

    <!-- 弹窗启停确认 -->
    <el-dialog v-model="promptActOpen" :title="`营销弹窗${promptActTarget?.label || ''}`" width="480px">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <el-input v-model="promptActReason" type="textarea" :rows="3" maxlength="500" data-test="prompt-act-reason" />
      <template #footer>
        <el-button @click="promptActOpen = false">取消</el-button>
        <el-button type="primary" :disabled="!promptActReason.trim()" data-test="submit-prompt-act" @click="submitPromptTransition">确认提交</el-button>
      </template>
    </el-dialog>
  </div>
</template>
