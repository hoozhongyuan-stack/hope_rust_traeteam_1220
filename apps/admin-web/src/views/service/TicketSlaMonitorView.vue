<script setup lang="ts">
// UI-05-08 服务时限监控：首响与解决时钟（80% 预警、超时升级主管、首响不可暂停）、服务时限规则与暂停区段、
// 工作日 09:00–18:00 与合同日历优先、3 工作日自动关闭与 manual_confirm 说明
import { computed, onMounted, ref } from 'vue'
import type { Row } from '@/lib/b2Types'
import PageHeader from '@/components/PageHeader.vue'
import { createTicketContext, provideTicketContext } from '@/composables/ticketContext'
import TicketFeedback from '@/components/ticket/TicketFeedback.vue'
import { listSvc, getSvcDetails } from '@/lib/apiTicket'
import { clockViewModel, formatBeijing, type ClockViewModel } from '@/lib/ticketLogic'
import { SLA_DEFAULTS } from '@/lib/ticketCatalog'

const ctx = provideTicketContext(createTicketContext())

const clockType = ref<'' | 'reply' | 'resolve'>('')
const clockStatus = ref('')
const loading = ref(false)
const rawClocks = ref<Row[]>([])
const clockDetails = ref<Record<string, Row>>({})
const ticketMap = ref<Record<string, Row>>({})
const ruleDetails = ref<Row[]>([])
const rulesLoading = ref(false)
const pauseRows = ref<Row[]>([])
const pauseLoading = ref(false)
const selectedClockId = ref('')

const ruleLikes = computed(() => ruleDetails.value.map((r) => ({ priority: r.priority, reply_minutes: r.reply_minutes, resolve_minutes: r.resolve_minutes })))

const nowMs = ref(Date.now())

const views = computed<ClockViewModel[]>(() =>
  rawClocks.value
    .map((r) => {
      const full = { ...r, ...(clockDetails.value[String(r.id)] || {}) }
      const priority = String(ticketMap.value[String(full.ticket_id)]?.priority || 'P3')
      return clockViewModel(full, priority, nowMs.value, ruleLikes.value)
    }),
)

const stats = computed(() => ({
  total: views.value.length,
  warn: views.value.filter((v) => v.stage === 'warn').length,
  breach: views.value.filter((v) => v.stage === 'breach').length,
  running: views.value.filter((v) => v.activeTiming).length,
}))

async function loadRules() {
  rulesLoading.value = true
  ruleDetails.value = []
  try {
    if (ctx.canRead('API-05-052')) {
      const p = await listSvc('svc-sla-rule', { limit: 50 })
      if (ctx.canRead('API-05-071')) {
        const { byId } = await getSvcDetails('svc-sla-rule', p.items.map((r) => String(r.id)), 4)
        ruleDetails.value = p.items.map((r) => ({ ...r, ...(byId[String(r.id)] || {}) }))
      } else {
        ruleDetails.value = p.items
      }
    }
  } finally {
    rulesLoading.value = false
  }
}

async function loadClocks() {
  loading.value = true
  rawClocks.value = []
  clockDetails.value = {}
  ticketMap.value = {}
  const filters: Record<string, unknown> = {}
  if (clockType.value) filters.clock_type = clockType.value
  if (clockStatus.value) filters.status = clockStatus.value
  await ctx.guardedLoad('svc-clock', async () => {
    const page = await listSvc('svc-clock', filters, null, 30)
    rawClocks.value = page.items
    if (ctx.canRead('API-05-072')) {
      clockDetails.value = (await getSvcDetails('svc-clock', page.items.map((r) => String(r.id)), 6)).byId
    }
    if (ctx.canRead('API-05-064')) {
      const tids = Array.from(new Set(page.items.map((r) => String(r.ticket_id)).filter(Boolean)))
      ticketMap.value = (await getSvcDetails('svc-ticket', tids, 6)).byId
    }
  })
  nowMs.value = Date.now()
  loading.value = false
  await loadPauses()
}

async function loadPauses() {
  pauseLoading.value = true
  pauseRows.value = []
  try {
    if (ctx.canRead('API-05-054')) {
      const filters: Record<string, unknown> = selectedClockId.value ? { clock_id: selectedClockId.value } : {}
      const p = await listSvc('svc-pause', filters, null, 20)
      if (ctx.canRead('API-05-073')) {
        const { byId } = await getSvcDetails('svc-pause', p.items.map((r) => String(r.id)), 4)
        pauseRows.value = p.items.map((r) => ({ ...r, ...(byId[String(r.id)] || {}) }))
      } else {
        pauseRows.value = p.items
      }
    }
  } finally {
    pauseLoading.value = false
  }
}

function progressStatus(stage: ClockViewModel['stage']): 'success' | 'exception' | 'warning' | undefined {
  if (stage === 'breach') return 'exception'
  if (stage === 'warn') return 'warning'
  if (stage === 'stopped') return 'success'
  return undefined
}

function selectClock(row: Row) {
  selectedClockId.value = String(row.id)
  void loadPauses()
}

onMounted(async () => {
  await Promise.all([loadClocks(), loadRules()])
})
</script>

<template>
  <div class="page-wrap" data-test="ticket-sla-page" data-ui-code="UI-05-08">
    <PageHeader
      title="服务时限监控"
      ui-code="UI-05-08"
      description="首响与解决双进度、80% 预警、超时升级主管；工作日 09:00–18:00、合同日历优先、首响不可暂停"
      extra-meta="API-05-052/053/054/071/072/073"
    >
      <template #actions>
        <el-button :loading="loading" data-test="sla-refresh-btn" @click="loadClocks">刷新时钟</el-button>
      </template>
    </PageHeader>

    <TicketFeedback />

    <div class="sla-summary-cards">
      <el-card shadow="never" data-test="sla-stat-total">
        <div class="stat-num">{{ stats.total }}</div>
        <div class="muted">当前已加载时钟</div>
      </el-card>
      <el-card shadow="never" data-test="sla-stat-running">
        <div class="stat-num">{{ stats.running }}</div>
        <div class="muted">计时中</div>
      </el-card>
      <el-card shadow="never" data-test="sla-stat-warn">
        <div class="stat-num warn">{{ stats.warn }}</div>
        <div class="muted">80% 预警（提醒主办人）</div>
      </el-card>
      <el-card shadow="never" data-test="sla-stat-breach">
        <div class="stat-num breach">{{ stats.breach }}</div>
        <div class="muted">超时（升级主管）</div>
      </el-card>
    </div>

    <el-alert type="info" :closable="false" show-icon style="margin-bottom: 12px" data-test="sla-policy-note">
      <template #title>SLA 计时口径</template>
      <div style="font-size: 13px; line-height: 1.7">
        默认企业工作日 <b>09:00–18:00</b>（每天 9 个服务小时），节假日与调休按日历维护；<b>合同约定服务日历与时限优先</b>。
        默认首响/解决：P1 15 分钟 / 4 服务小时，P2 30 分钟 / 8 服务小时，P3 2 服务小时 / 18 服务小时，P4 4 服务小时 / 45 服务小时（本表目标时长优先取服务端 svc_sla_rule）。
        消耗达 <b>80%</b> 提醒主办人，超时立即通知主管并要求登记处置计划；P1 提交即通知值班与主管。
        统一时间账户：仅「计时中（running）」累计耗时；「已暂停（paused）」「暂止待确认（verifying）」停表并冻结已耗与到期（due_at 非活动倒计时，恢复/退回后按剩余服务时限顺延，停表时段单列排除且不触发超时升级）。
        提交解决方案后累计 <b>3 个工作日</b>未反馈可自动关闭（前 1 个工作日提醒）；P1、投诉、争议、未完成收费核对或合同约定
        <span class="mono">manual_confirm=true</span> 时不自动关闭。所有时间以北京时间展示。
      </div>
    </el-alert>

    <el-card shadow="never" style="margin-bottom: 12px">
      <div class="query-bar" style="display: flex; gap: 12px; flex-wrap: wrap; align-items: center">
        <el-select v-model="clockType" placeholder="时钟类型（全部）" clearable style="width: 170px" data-test="sla-type-filter" @change="loadClocks">
          <el-option label="首次响应（不可暂停）" value="reply" />
          <el-option label="解决时限" value="resolve" />
        </el-select>
        <el-select v-model="clockStatus" placeholder="时钟状态（全部）" clearable style="width: 170px" data-test="sla-status-filter" @change="loadClocks">
          <el-option label="计时中" value="running" />
          <el-option label="已暂停" value="paused" />
          <el-option label="暂止待确认" value="verifying" />
          <el-option label="已停止" value="stopped" />
        </el-select>
        <el-button type="primary" data-test="sla-apply-filter" @click="loadClocks">查询</el-button>
      </div>
      <el-alert v-if="ctx.resourceErrors['svc-clock']" type="error" :closable="false" show-icon style="margin-top: 10px"
        :title="ctx.resourceErrors['svc-clock'].title" :description="ctx.resourceErrors['svc-clock'].detail" data-test="sla-error" />

      <el-table :data="views" v-loading="loading" style="margin-top: 12px" data-test="sla-clock-table" @row-click="selectClock">
        <el-table-column label="时钟类型" width="120">
          <template #default="{ row }">
            <el-tag size="small" :type="row.kind === 'reply' ? 'warning' : 'primary'">{{ row.kindLabel }}</el-tag>
          </template>
        </el-table-column>
        <el-table-column prop="ticketId" label="工单 ID" width="130" show-overflow-tooltip>
          <template #default="{ row }">
            <span class="mono" style="font-size: 11px">{{ row.ticketId.slice(0, 8) }}…</span>
          </template>
        </el-table-column>
        <el-table-column label="优先级" width="85">
          <template #default="{ row }">{{ row.priority }}</template>
        </el-table-column>
        <el-table-column label="有效耗时进度" min-width="190">
          <template #default="{ row }">
            <el-progress :percentage="row.percent" :status="progressStatus(row.stage)" :stroke-width="10" />
          </template>
        </el-table-column>
        <el-table-column label="目标 / 已耗" width="150">
          <template #default="{ row }">
            <div style="font-size: 12px">目标 {{ row.targetMinutes }} 分钟</div>
            <div style="font-size: 12px" class="muted">已耗 {{ row.spentMinutesText }}</div>
          </template>
        </el-table-column>
        <el-table-column label="状态与阶段" min-width="150">
          <template #default="{ row }">
            <el-tag size="small" :type="row.stage === 'breach' ? 'danger' : row.stage === 'warn' ? 'warning' : row.stage === 'running' ? 'primary' : 'info'" :data-test="`sla-stage-${row.stage}`">
              {{ row.stageLabel }}
            </el-tag>
          </template>
        </el-table-column>
        <el-table-column label="80% 预警时刻（北京）" width="190">
          <template #default="{ row }">{{ row.warnAtBeijing }}</template>
        </el-table-column>
        <el-table-column label="截止时刻 due_at（北京）" width="250">
          <template #default="{ row }">
            <div>{{ row.dueAtBeijing }}</div>
            <div class="muted" style="font-size: 11px" :data-test="`sla-due-note-${row.id}`">{{ row.remainingText }}</div>
          </template>
        </el-table-column>
      </el-table>
      <p v-if="!views.length && !loading" class="muted" style="text-align: center; padding: 16px" data-test="sla-empty">当前筛选条件下没有时钟记录。</p>
      <div v-if="views.some((v) => v.stage === 'breach')" class="muted" style="font-size: 12px; margin-top: 8px">
        超时升级提示：{{ views.find((v) => v.stage === 'breach')?.breachText }}
      </div>
    </el-card>

    <el-row :gutter="12">
      <el-col :xs="24" :lg="12">
        <el-card shadow="never" v-loading="rulesLoading" data-test="sla-rules-card">
          <template #header><strong>服务时限规则（API-05-052 / 071）</strong></template>
          <el-table :data="ruleDetails" size="small" data-test="sla-rules-table">
            <el-table-column prop="priority" label="优先级" width="80" />
            <el-table-column prop="reply_minutes" label="首响(分)" width="90" />
            <el-table-column prop="resolve_minutes" label="解决(分)" width="90" />
            <el-table-column label="允许暂停解决钟" width="120">
              <template #default="{ row }">{{ row.allow_pause ? '允许' : '不允许' }}</template>
            </el-table-column>
            <el-table-column prop="warn_rate" label="预警比例" width="90" />
            <el-table-column prop="revision" label="版本" width="70" />
          </el-table>
          <p v-if="!ruleDetails.length" class="muted">暂无自定义规则记录或未授予 API-05-052 读取权限；上表已说明标准默认兜底值。</p>
        </el-card>
      </el-col>

      <el-col :xs="24" :lg="12">
        <el-card shadow="never" v-loading="pauseLoading" data-test="sla-pauses-card">
          <template #header>
            <div style="display: flex; justify-content: space-between; align-items: center">
              <strong>时钟暂停区段（{{ selectedClockId ? '已选时钟过滤' : '最近区段' }}）</strong>
              <el-button v-if="selectedClockId" size="small" link data-test="sla-clear-clock" @click="selectedClockId = ''; loadPauses()">清除时钟过滤</el-button>
            </div>
          </template>
          <el-table :data="pauseRows" size="small" data-test="sla-pauses-table">
            <el-table-column prop="kind" label="暂停类型" width="120" />
            <el-table-column label="开始（北京）" min-width="150">
              <template #default="{ row }">{{ formatBeijing(row.starts_at) }}</template>
            </el-table-column>
            <el-table-column label="结束（北京）" min-width="150">
              <template #default="{ row }">{{ row.ends_at ? formatBeijing(row.ends_at) : '进行中' }}</template>
            </el-table-column>
            <el-table-column label="扣除秒数" width="100">
              <template #default="{ row }">{{ row.excluded_seconds ?? '—' }}</template>
            </el-table-column>
          </el-table>
          <p v-if="!pauseRows.length" class="muted">无暂停区段。注意：首响计时在任何情况下均不可暂停，点击首响时钟亦不会生成有效暂停扣除。</p>
          <p class="muted" style="font-size: 12px">默认标准服务时间：每天 {{ SLA_DEFAULTS.workStartHour }}:00–18:00（{{ SLA_DEFAULTS.workMinutesPerDay }} 分钟），工作日以外不计时。</p>
        </el-card>
      </el-col>
    </el-row>
  </div>
</template>

<style scoped>
.sla-summary-cards {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
  gap: 12px;
  margin-bottom: 12px;
}
.stat-num {
  font-size: 26px;
  font-weight: 700;
}
.stat-num.warn {
  color: #e6a23c;
}
.stat-num.breach {
  color: #f56c6c;
}
</style>
