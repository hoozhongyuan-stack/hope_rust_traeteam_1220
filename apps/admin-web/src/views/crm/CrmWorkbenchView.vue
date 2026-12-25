<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import TodoCardsGrid from '@/components/b2/TodoCardsGrid.vue'
import { listRecords } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { filterByDue, sumVisibleDecimals, leadTimers } from '@/lib/b2Logic'
import { formatMoney } from '@/lib/decimal'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { formatDateTime, parseServerTime, todayInBusinessTz } from '@/lib/time'

const router = useRouter()
const ctx = provideB2Context()

const scopeMode = ref<'me' | 'team'>('me')
const loading = ref(true)
const leads = ref<Row[] | null>(null)
const plans = ref<Row[] | null>(null)
const opps = ref<Row[] | null>(null)
const quotes = ref<Row[] | null>(null)
const demos = ref<Row[] | null>(null)

const today = todayInBusinessTz(new Date())

const leadStats = computed(() => {
  if (!leads.value) return { total: '—', dueSoon: '—' }
  let dueSoon = 0
  for (const l of leads.value) {
    if (!['converted', 'invalid'].includes(str(l, 'status')) && !l.first_attempt_at && str(l, 'assignment') === 'assigned') {
      const assigned = parseServerTime(str(l, 'assigned_at'))?.getTime()
      if (assigned && Date.now() - assigned < 24 * 86_400_000) dueSoon += 1
    }
  }
  return { total: String(leads.value.length), dueSoon: String(dueSoon) }
})

const oppCount = computed(() => (opps.value === null ? '—' : String(opps.value.filter((o) => str(o, 'state') === 'open').length)))

const activeQuoteStats = computed(() => {
  if (!quotes.value) return { count: '—', sum: '—', note: '无报价读取权限或未开放' }
  const act = quotes.value.filter((q) => str(q, 'status') === 'active' && q.current_flag === true)
  const s = sumVisibleDecimals(act, 'total')
  return {
    count: String(act.length),
    sum: formatMoney(s.sum),
    note: s.maskedCount ? `（含 ${s.maskedCount} 个掩码报价未计入金额）` : '仅统计当前有效 active 版本，历史版本不重复累加',
  }
})

const demoTodayCount = computed(() => {
  if (!demos.value) return '—'
  return String(demos.value.filter((d) => {
    const dt = parseServerTime(str(d, 'begin_at'))
    return dt && todayInBusinessTz(dt) === today && ['pending', 'booked', 'running'].includes(str(d, 'state'))
  }).length)
})

const todayPlans = computed(() => {
  if (!plans.value) return []
  return filterByDue(plans.value.filter((p) => str(p, 'state') === 'open'), 'today', Date.now()).slice(0, 10)
})

async function loadMetrics() {
  loading.value = true
  leads.value = null
  plans.value = null
  opps.value = null
  quotes.value = null
  demos.value = null
  await Promise.all([
    ctx.guardedLoad('ui0201-leads', () => listRecords('crm-lead'), (r) => (leads.value = r), () => (leads.value = null)),
    ctx.guardedLoad('ui0201-plans', () => listRecords('crm-follow-plan'), (r) => (plans.value = r), () => (plans.value = null)),
    ctx.guardedLoad('ui0201-opps', () => listRecords('crm-opportunity'), (r) => (opps.value = r), () => (opps.value = null)),
    ctx.guardedLoad('ui0201-quotes', () => listRecords('crm-quote'), (r) => (quotes.value = r), () => (quotes.value = null)),
    ctx.guardedLoad('ui0201-demos', () => listRecords('crm-demo'), (r) => (demos.value = r), () => (demos.value = null)),
  ])
  loading.value = false
}

onMounted(loadMetrics)
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="销售工作台" ui-code="UI-02-01" description="业务指标与 CRM 待办卡片联动；跨模块目标/签约/回款/提成未开放一律显示「—」与开放批次，绝不拿 0 冒充统计成功">
      <template #breadcrumb>员工 PC 后台 / CRM 客户管理 / 销售工作台</template>
      <template #actions>
        <el-radio-group v-model="scopeMode" size="small" data-test="sales-scope-switch">
          <el-radio-button value="me">个人视图</el-radio-button>
          <el-radio-button value="team">团队视图（服务端数据范围校验）</el-radio-button>
        </el-radio-group>
        <el-button :loading="loading" @click="loadMetrics">刷新指标</el-button>
      </template>
    </PageHeader>

    <!-- 跨模块未开放指标：显示 — -->
    <div class="metric-grid">
      <div class="m-card" data-test="metric-target">
        <div class="m-label">考核目标完成率（{{ scopeMode === 'me' ? '个人' : '团队' }}）</div>
        <div class="m-value">—</div>
        <div class="m-note">目标主档 perf_target（模块 08）未接入，不伪造目标完成率</div>
      </div>
      <div class="m-card">
        <div class="m-label">预计提成 / 已结算提成</div>
        <div class="m-value">— / —</div>
        <div class="m-note">模块 08 提成（B4）未交付，两者分开展示且不显示假金额</div>
      </div>
      <div class="m-card">
        <div class="m-label">生效合同签约金额</div>
        <div class="m-value">—</div>
        <div class="m-note">合同生效与 CT-03 签约口径属模块 03（B3）</div>
      </div>
      <div class="m-card">
        <div class="m-label">实际回款金额</div>
        <div class="m-value">—</div>
        <div class="m-note">按实际核销口径由模块 06（B4）驱动，未接入前不以手填金额冒充</div>
      </div>
    </div>

    <!-- 本模块真实可核算指标 -->
    <div class="metric-grid real">
      <div class="m-card clickable" @click="router.push('/crm/leads')">
        <div class="m-label">可见线索数（当前数据范围）</div>
        <div class="m-value">{{ leadStats.total }}</div>
        <div class="m-note">24h 首跟窗口内待首次尝试：{{ leadStats.dueSoon }} 条</div>
      </div>
      <div class="m-card clickable" @click="router.push('/crm/opportunities')">
        <div class="m-label">进行中商机数</div>
        <div class="m-value">{{ oppCount }}</div>
        <div class="m-note">state=open（win/lost 单独口径不计）</div>
      </div>
      <div class="m-card clickable" @click="router.push('/crm/quotes?due=expiring')">
        <div class="m-label">当前有效报价数 / 金额</div>
        <div class="m-value">{{ activeQuoteStats.count }}</div>
        <div class="m-note">{{ activeQuoteStats.sum }} · {{ activeQuoteStats.note }}</div>
      </div>
      <div class="m-card clickable" @click="router.push('/crm/demos?due=today')">
        <div class="m-label">今日演示安排</div>
        <div class="m-value">{{ demoTodayCount }}</div>
        <div class="m-note">仅 completed 计完成次数；今日计划口径含 pending/booked/running</div>
      </div>
    </div>

    <div class="panel">
      <div class="panel-title">
        <span>CRM 待办卡片子集（与 UI-13-01 同源，点击钻取原单并保留过滤）</span>
        <el-button size="small" link @click="router.push('/desk/todos')">进入个人与团队待办 →</el-button>
      </div>
      <TodoCardsGrid :scope-mode="scopeMode" />
    </div>

    <div class="panel">
      <div class="panel-title">
        <span>今日及逾期跟进计划（当前可见）</span>
        <el-button size="small" link type="primary" @click="router.push('/crm/follows')">前往跟进记录与计划 →</el-button>
      </div>
      <el-table v-if="todayPlans.length" :data="todayPlans" size="small">
        <el-table-column prop="subject" label="计划事项" min-width="200" />
        <el-table-column label="截止时间" width="175"><template #default="{ row }">{{ formatDateTime(str(row, 'due_at')) }}</template></el-table-column>
        <el-table-column label="状态" width="100"><template #default="{ row }"><StatusPill :value="row.state" :label="enumLabel(row.state)" /></template></el-table-column>
      </el-table>
      <div v-else class="muted" style="font-size: 13px">{{ plans === null ? '—（当前账号无跟进计划列表读取权限）' : '今日暂无到期或逾期待办跟进计划' }}</div>
    </div>
  </div>
</template>

<style scoped>
.metric-grid {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  gap: 12px;
}
@media (max-width: 1100px) {
  .metric-grid {
    grid-template-columns: repeat(2, 1fr);
  }
}
.m-card {
  background: #fff;
  border: 1px solid var(--color-border);
  border-radius: 10px;
  padding: 14px 16px;
}
.m-card.clickable {
  cursor: pointer;
}
.m-card.clickable:hover {
  border-color: #1553c7;
}
.m-label {
  font-size: 13px;
  color: #475569;
}
.m-value {
  font-size: 28px;
  font-weight: 700;
  color: #17253d;
  margin: 6px 0;
}
.metric-grid.real .m-value {
  color: #1553c7;
}
.m-note {
  font-size: 12px;
  color: #64748b;
  line-height: 18px;
}
</style>
