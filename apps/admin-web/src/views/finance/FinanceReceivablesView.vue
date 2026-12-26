<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import FinStatusPill from '@/components/finance/FinStatusPill.vue'
import FinErrorAlert from '@/components/finance/FinErrorAlert.vue'
import AdjustReceivableDialog from '@/components/finance/AdjustReceivableDialog.vue'
import DunningDialog from '@/components/finance/DunningDialog.vue'
import { findManyFinRecords, getFinRecord, listFinPage, type FinRow } from '@/lib/apiFinance'
import { addDecimal, subDecimal, sumDecimals } from '@/lib/decimal'
import { beijingToday, daysSinceDate, finStatusMeta, formatBeijingTime, strOrEmpty, isUuid } from '@/lib/financeRules'
import { useSessionStore } from '@/stores/session'
import { useCursorList } from '@/composables/useCursorList'

const route = useRoute()
const router = useRouter()
const session = useSessionStore()

const canList = computed(() => session.can('API-06-044') || session.canResource('fin_receivable', 'list'))
const canLineList = computed(() => session.can('API-06-045') || session.canResource('fin_ar_line', 'list'))
const canAdjList = computed(() => session.can('API-06-046') || session.canResource('fin_adjustment', 'list'))
const canDunList = computed(() => session.can('API-06-047') || session.canResource('fin_dunning', 'list'))
const canAdjust = computed(() => session.can('API-06-003') || session.canResource('fin_adjustment', 'create'))
const canDun = computed(() => session.can('API-06-004') || session.canResource('fin_dunning', 'create'))

const arList = useCursorList('fin_receivable', 20, true)
const filters = reactive({
  plan_id: typeof route.query.plan_id === 'string' ? route.query.plan_id : '',
  period_id: '',
  status: '',
})

// 本地当前页筛选（明确标注“仅当前页”）
const localDueFrom = ref('')
const localDueTo = ref('')
const onlyBadDebt = ref(false)
const badDebtArIds = ref<Set<string>>(new Set())
const badDebtNote = ref('')

const todayBj = computed(() => beijingToday())

function overdueDays(row: FinRow): number {
  if (!row.due_on || strOrEmpty(row.outstanding) === '0') return 0
  if (strOrEmpty(row.outstanding) === '') return 0
  const out = strOrEmpty(row.outstanding)
  if (out.startsWith('-')) return 0
  const days = daysSinceDate(strOrEmpty(row.due_on), todayBj.value)
  return days > 0 ? days : 0
}

const displayedRows = computed(() =>
  arList.rows.value.filter((row) => {
    if (onlyBadDebt.value && !badDebtArIds.value.has(strOrEmpty(row.id))) return false
    if (localDueFrom.value && strOrEmpty(row.due_on) < localDueFrom.value) return false
    if (localDueTo.value && strOrEmpty(row.due_on) > localDueTo.value) return false
    return true
  }),
)

/** 汇总条严格标“当前页已加载数据合计”（列表接口无全量聚合，绝不冒充全筛选集总额）。 */
const pageSummary = computed(() => {
  const rows = displayedRows.value
  const outstanding = rows.length ? sumDecimals(rows.map((r) => strOrEmpty(r.outstanding) || '0')) : '0.00'
  const allocated = rows.length ? sumDecimals(rows.map((r) => strOrEmpty(r.allocated) || '0')) : '0.00'
  const disputed = rows.length ? sumDecimals(rows.map((r) => strOrEmpty(r.disputed) || '0')) : '0.00'
  const lateRows = rows.filter((r) => overdueDays(r) > 0)
  const overdueAmount = lateRows.length ? sumDecimals(lateRows.map((r) => strOrEmpty(r.outstanding) || '0')) : '0.00'
  return { outstanding, allocated, disputed, overdueAmount, lateCount: lateRows.length, count: rows.length }
})

async function computeBadDebtIds() {
  if (!canAdjList.value || !canLineList.value) {
    badDebtNote.value = '需 API-06-046 与 API-06-045 权限读取调整与分摊明细以标注坏账角标'
    return
  }
  try {
    // fin-adjustment 支持 ar_line_id / period_id 服务端过滤；此处拉取当前授权前 100 条调整识别 kind='bad_debt'
    const page = await listFinPage('fin_adjustment', { limit: 100, hydrateDetails: true })
    const badLineIds = new Set(
      page.items.filter((a) => strOrEmpty(a.kind) === 'bad_debt').map((a) => strOrEmpty(a.ar_line_id)),
    )
    const arIds = new Set<string>()
    for (const row of arList.rows.value) {
      const arId = strOrEmpty(row.id)
      const lines = await findManyFinRecords('fin_ar_line', { ar_id: arId }, { maxItems: 50, hydrateDetails: false })
      if (lines.items.some((l) => badLineIds.has(strOrEmpty(l.id)))) arIds.add(arId)
    }
    badDebtArIds.value = arIds
    badDebtNote.value = page.page.has_more ? '坏账标记基于最近 100 条调整记录识别，超出部分以详情与筛选为准' : '已按有效坏账调整记录匹配当前页应收'
  } catch {
    badDebtNote.value = '坏账标记读取失败，不影响列表主数据'
  }
}

function buildFilters(): Record<string, string> {
  const f: Record<string, string> = {}
  if (filters.plan_id.trim()) f.plan_id = filters.plan_id.trim()
  if (filters.period_id.trim()) f.period_id = filters.period_id.trim()
  if (filters.status) f.status = filters.status
  return f
}

async function loadList(reset = true) {
  for (const [k, v] of Object.entries(buildFilters())) {
    if (k.endsWith('_id') && !isUuid(v)) {
      ElMessage.warning(`${k} 须为合法 UUID`)
      return
    }
  }
  await arList.reload(buildFilters(), reset)
  void computeBadDebtIds()
}

// 选中应收工作区
const selectedAr = ref<FinRow | null>(null)
const detail069 = ref<FinRow | null>(null)
const workspaceLoading = ref(false)
const workspaceError = ref<unknown | null>(null)
const arLines = ref<FinRow[]>([])
const adjustments = ref<FinRow[]>([])
const dunnings = ref<FinRow[]>([])
const rightTab = ref<'adjustments' | 'dunnings'>('adjustments')
const lineDetailCache = ref<Record<string, FinRow>>({})

async function selectAr(row: FinRow) {
  selectedAr.value = row
  workspaceLoading.value = true
  workspaceError.value = null
  try {
    const id = strOrEmpty(row.id)
    detail069.value = await getFinRecord('fin_receivable', id)
    const tasks: Array<Promise<void>> = []
    if (canLineList.value) {
      tasks.push(
        (async () => {
          const ls = await findManyFinRecords('fin_ar_line', { ar_id: id }, { maxItems: 100, hydrateDetails: true })
          arLines.value = ls.items
          if (canAdjList.value) {
            const groups = await Promise.all(
              ls.items.map((l) => findManyFinRecords('fin_adjustment', { ar_line_id: strOrEmpty(l.id) }, { maxItems: 100, hydrateDetails: true }).catch(() => ({ items: [] as FinRow[] }))),
            )
            adjustments.value = groups
              .flatMap((g) => g.items)
              .sort((a, b) => strOrEmpty(b.applied_at || b.created_at).localeCompare(strOrEmpty(a.applied_at || a.created_at)))
          } else {
            adjustments.value = []
          }
        })(),
      )
    } else {
      arLines.value = []
      adjustments.value = []
    }
    if (canDunList.value) {
      tasks.push(
        (async () => {
          const ds = await findManyFinRecords('fin_dunning', { ar_id: id }, { maxItems: 100, hydrateDetails: true })
          dunnings.value = [...ds.items].sort((a, b) => strOrEmpty(b.contacted_at).localeCompare(strOrEmpty(a.contacted_at)))
        })(),
      )
    } else {
      dunnings.value = []
    }
    await Promise.all(tasks)
  } catch (err) {
    workspaceError.value = err
  } finally {
    workspaceLoading.value = false
  }
}

function lineOutstanding(l: FinRow): string {
  return subDecimal(addDecimal(strOrEmpty(l.amount) || '0', strOrEmpty(l.adjustment) || '0'), strOrEmpty(l.allocated) || '0')
}

async function loadLineDetail(l: FinRow) {
  const id = strOrEmpty(l.id)
  try {
    const d = await getFinRecord('fin_ar_line', id)
    lineDetailCache.value = { ...lineDetailCache.value, [id]: d }
  } catch {
    // 忽略展开失败
  }
}

// 完整详情抽屉与关联查询详情
const fullDrawer = ref(false)
const subDetailDrawer = ref(false)
const subDetailTitle = ref('')
const subDetailRow = ref<FinRow | null>(null)
const subDetailError = ref<unknown | null>(null)

async function openSubDetail(resource: 'fin_ar_line' | 'fin_adjustment' | 'fin_dunning', row: FinRow) {
  subDetailTitle.value = resource === 'fin_ar_line' ? '分摊明细（API-06-070）' : resource === 'fin_adjustment' ? '调整记录详情（API-06-071）' : '催收记录详情（API-06-072）'
  subDetailDrawer.value = true
  subDetailRow.value = row
  subDetailError.value = null
  try {
    subDetailRow.value = await getFinRecord(resource, strOrEmpty(row.id))
  } catch (err) {
    subDetailError.value = err
  }
}

function copyId(id: unknown) {
  if (!id) return
  void navigator.clipboard?.writeText(String(id))
  ElMessage.success('已复制审批单号')
}

// 调整与催收弹窗
const adjustVisible = ref(false)
const adjustLineId = ref('')
const dunningVisible = ref(false)

function adjustDisabledReason(): string {
  if (!selectedAr.value) return ''
  if (strOrEmpty(selectedAr.value.status) === 'reversed') return '本应收已冲销（reversed），不可调整'
  return ''
}

function dunningDisabledReason(): string {
  if (!selectedAr.value) return ''
  const st = strOrEmpty(selectedAr.value.status)
  const out = strOrEmpty(selectedAr.value.outstanding) || '0'
  if (st === 'settled' || st === 'reversed' || out === '0' || out.startsWith('-')) return '当前未收余额为 0 或已结清/已冲销，不可登记催收（06_004_AR_SETTLED）'
  return ''
}

function openAdjust(lineId?: string) {
  if (adjustDisabledReason()) {
    ElMessage.warning(adjustDisabledReason())
    return
  }
  adjustLineId.value = lineId || ''
  adjustVisible.value = true
}

function openDunning() {
  if (dunningDisabledReason()) {
    ElMessage.warning(dunningDisabledReason())
    return
  }
  dunningVisible.value = true
}

async function onMutated() {
  await arList.reload(buildFilters(), false)
  if (selectedAr.value) await selectAr(selectedAr.value)
}

watch(
  () => session.contextEpoch,
  () => {
    selectedAr.value = null
    detail069.value = null
    void loadList(true)
  },
)

watch(
  () => route.query.plan_id,
  (v) => {
    if (typeof v === 'string') {
      filters.plan_id = v
      void loadList(true)
    }
  },
)

onMounted(() => {
  if (canList.value) void loadList(true)
})
</script>

<template>
  <div class="fin-page" data-testid="page-UI-06-02">
    <PageHeader title="应收及催收" ui-code="UI-06-02" description="余额与争议并列、分摊明细、调整记录与催收时间轴（REQ-06）" />

    <el-alert type="info" :closable="false" show-icon class="mb12" title="调整与催收边界" description="调整（API-06-003）须选中 fin_ar_line 分摊行并指定开放期间与已批准审批单，金额落为负将触发 06_003_REVERSE_FIRST 引导先反核销；催收承诺（API-06-004）只产生内部跟进记录与提醒，不修改原到期日，也不向客户自动发送消息。" />

    <!-- 顶部五张汇总卡（余额与争议并列） -->
    <el-row :gutter="12" class="mb8" data-testid="ar-summary-cards">
      <el-col :xs="12" :sm="8" :md="4">
        <el-card shadow="never" class="sum-card">
          <div class="k">未收余额合计</div>
          <div class="v mono" data-testid="sum-outstanding">{{ pageSummary.outstanding }}</div>
          <div class="s">当前页展示行汇总</div>
        </el-card>
      </el-col>
      <el-col :xs="12" :sm="8" :md="4">
        <el-card shadow="never" class="sum-card">
          <div class="k">净核销合计</div>
          <div class="v mono">{{ pageSummary.allocated }}</div>
          <div class="s">当前页展示行汇总</div>
        </el-card>
      </el-col>
      <el-col :xs="12" :sm="8" :md="4">
        <el-card shadow="never" class="sum-card">
          <div class="k">逾期金额（按北京日派生）</div>
          <div class="v mono warn-text">{{ pageSummary.overdueAmount }}</div>
          <div class="s">{{ pageSummary.lateCount }} 笔 · 当前页派生</div>
        </el-card>
      </el-col>
      <el-col :xs="24" :sm="12" :md="7">
        <el-card shadow="never" class="sum-card dispute-card" data-testid="sum-disputed-card">
          <div class="k">争议金额（disputed 独立并列）</div>
          <div class="v mono">{{ pageSummary.disputed }}</div>
          <div class="s">争议不扣减未收余额，不影响非争议部分收款</div>
        </el-card>
      </el-col>
      <el-col :xs="24" :sm="12" :md="5">
        <el-card shadow="never" class="sum-card">
          <div class="k">坏账标记应收</div>
          <el-button size="small" :type="onlyBadDebt ? 'warning' : 'default'" plain class="mt4" data-testid="btn-bad-debt-filter" @click="() => { onlyBadDebt = !onlyBadDebt; if (onlyBadDebt) computeBadDebtIds() }">
            {{ onlyBadDebt ? '取消坏账筛选' : '坏账单列筛选' }}
          </el-button>
          <div class="s">当前页标记过滤，不与正常账龄混排</div>
        </el-card>
      </el-col>
    </el-row>
    <p class="scope-note mb12">汇总口径：当前页已加载数据合计（当前显示 {{ pageSummary.count }} 笔；通用列表接口不返回聚合合计，绝不以当前页合计冒充全筛选集总额）。{{ badDebtNote }}</p>

    <el-card shadow="never" class="mb12">
      <el-form inline label-position="top" @submit.prevent>
        <el-form-item label="状态（服务端 044 支持）">
          <el-select v-model="filters.status" clearable placeholder="全部" style="width: 140px">
            <el-option label="未收（unpaid）" value="unpaid" />
            <el-option label="部分收款（partial）" value="partial" />
            <el-option label="已结清（settled）" value="settled" />
            <el-option label="已冲销（reversed）" value="reversed" />
          </el-select>
        </el-form-item>
        <el-form-item label="计划 ID（plan_id）">
          <el-input v-model="filters.plan_id" clearable placeholder="UUID" style="width: 245px" />
        </el-form-item>
        <el-form-item label="期间 ID（period_id）">
          <el-input v-model="filters.period_id" clearable placeholder="UUID" style="width: 245px" />
        </el-form-item>
        <el-form-item label="到期日区间（仅当前页）">
          <div class="inline-dates">
            <el-date-picker v-model="localDueFrom" type="date" value-format="YYYY-MM-DD" placeholder="起" style="width: 130px" />
            <span>～</span>
            <el-date-picker v-model="localDueTo" type="date" value-format="YYYY-MM-DD" placeholder="止" style="width: 130px" />
          </div>
        </el-form-item>
        <el-form-item>
          <el-button type="primary" :loading="arList.loading.value" @click="loadList(true)" data-testid="ar-filter-submit">查询</el-button>
          <el-button @click="() => { filters.plan_id = ''; filters.period_id = ''; filters.status = ''; localDueFrom = ''; localDueTo = ''; onlyBadDebt = false; loadList(true) }">重置</el-button>
        </el-form-item>
      </el-form>

      <ErrorBanner :error="arList.error.value" :retryable="true" @retry="loadList(false)" />
      <FinErrorAlert :error="workspaceError" title="加载应收子表" @clear="workspaceError = null" />

      <el-table
        :data="displayedRows"
        v-loading="arList.loading.value"
        highlight-current-row
        stripe
        border
        data-testid="receivables-table"
        @row-click="selectAr"
      >
        <el-table-column label="应收单号" min-width="150">
          <template #default="{ row }">
            <span class="mono">{{ strOrEmpty(row.ar_no || row.id.slice(0, 8)) }}</span>
            <el-tag v-if="badDebtArIds.has(strOrEmpty(row.id))" type="danger" size="small" effect="plain" class="ml4">坏账</el-tag>
          </template>
        </el-table-column>
        <el-table-column label="原额" width="110">
          <template #default="{ row }"><span class="mono">{{ strOrEmpty(row.original_amount || '—') }}</span></template>
        </el-table-column>
        <el-table-column label="净核销" width="105">
          <template #default="{ row }"><span class="mono">{{ strOrEmpty(row.allocated || '—') }}</span></template>
        </el-table-column>
        <el-table-column label="累计调整" width="105">
          <template #default="{ row }"><span class="mono">{{ strOrEmpty(row.adjustment || '0') }}</span></template>
        </el-table-column>
        <el-table-column label="剩余未收" width="115">
          <template #default="{ row }"><strong class="mono">{{ strOrEmpty(row.outstanding || '—') }}</strong></template>
        </el-table-column>
        <el-table-column label="到期日" width="150">
          <template #default="{ row }">
            <div>{{ strOrEmpty(row.due_on) }}</div>
            <div v-if="row.original_due && row.original_due !== row.due_on" class="sub">原到期 {{ strOrEmpty(row.original_due) }}</div>
          </template>
        </el-table-column>
        <el-table-column label="逾期标签" width="105">
          <template #default="{ row }">
            <el-tag v-if="overdueDays(row) > 0" type="danger" size="small">逾期 {{ overdueDays(row) }} 天</el-tag>
            <span v-else class="muted">—</span>
          </template>
        </el-table-column>
        <el-table-column label="争议金额" width="105">
          <template #default="{ row }"><span class="mono">{{ strOrEmpty(row.disputed || '0') }}</span></template>
        </el-table-column>
        <el-table-column label="状态" width="105">
          <template #default="{ row }"><FinStatusPill kind="receivable" :value="row.status" /></template>
        </el-table-column>
        <el-table-column label="操作" width="150" fixed="right">
          <template #default="{ row }">
            <el-button link size="small" type="primary" @click.stop="selectAr(row)">查看分摊/记录</el-button>
          </template>
        </el-table-column>
      </el-table>

      <div class="pager mt8">
        <span class="muted">第 {{ arList.pageIndex.value }} 页 · 本页 {{ displayedRows.length }} 条 · {{ arList.hasMore.value ? '还有下一页' : '已到末页' }}</span>
        <el-space>
          <el-button size="small" :disabled="arList.pageIndex.value <= 1" @click="arList.prev(buildFilters())">上一页</el-button>
          <el-button size="small" :disabled="!arList.hasMore.value" @click="arList.next(buildFilters())">下一页</el-button>
        </el-space>
      </div>
    </el-card>

    <!-- 选中应收详情工作区：左（详情+分摊表），右（调整记录 / 催收时间轴） -->
    <el-row v-if="selectedAr" :gutter="12" class="workspace" v-loading="workspaceLoading" data-testid="ar-workspace">
      <el-col :xs="24" :lg="14">
        <el-card shadow="never" class="mb12">
          <template #header>
            <div class="flex-between">
              <span>应收详情（API-06-069）· {{ strOrEmpty(detail069?.ar_no || selectedAr.ar_no) }}</span>
              <el-space>
                <el-button size="small" plain @click="fullDrawer = true">全字段详情</el-button>
                <el-button size="small" type="primary" plain @click="router.push({ path: '/finance/allocations', query: { ar_id: strOrEmpty(selectedAr?.id) } })">去核销分配</el-button>
              </el-space>
            </div>
          </template>
          <el-descriptions :column="3" border size="small">
            <el-descriptions-item label="状态"><FinStatusPill kind="receivable" :value="detail069?.status || selectedAr.status" /></el-descriptions-item>
            <el-descriptions-item label="原额">{{ strOrEmpty(detail069?.original_amount) }}</el-descriptions-item>
            <el-descriptions-item label="累计调整">{{ strOrEmpty(detail069?.adjustment) }}</el-descriptions-item>
            <el-descriptions-item label="净核销">{{ strOrEmpty(detail069?.allocated) }}</el-descriptions-item>
            <el-descriptions-item label="未收">{{ strOrEmpty(detail069?.outstanding) }}</el-descriptions-item>
            <el-descriptions-item label="争议">{{ strOrEmpty(detail069?.disputed) }}</el-descriptions-item>
            <el-descriptions-item label="到期日">{{ strOrEmpty(detail069?.due_on) }}</el-descriptions-item>
            <el-descriptions-item label="原到期">{{ strOrEmpty(detail069?.original_due) }}</el-descriptions-item>
            <el-descriptions-item label="row_version">{{ strOrEmpty(detail069?.row_version) }}</el-descriptions-item>
          </el-descriptions>

          <div class="mt10 flex-between">
            <h4 class="m0">应收合同分摊表（fin-ar-line，API-06-045）</h4>
            <el-space>
              <el-tooltip :disabled="!adjustDisabledReason()" :content="adjustDisabledReason()">
                <span>
                  <el-button v-if="canAdjust" size="small" type="primary" plain :disabled="Boolean(adjustDisabledReason()) || arLines.length === 0" data-testid="btn-open-adjust" @click="openAdjust()">调整应收或延期</el-button>
                </span>
              </el-tooltip>
              <el-tooltip :disabled="!dunningDisabledReason()" :content="dunningDisabledReason()">
                <span>
                  <el-button v-if="canDun" size="small" type="warning" plain :disabled="Boolean(dunningDisabledReason())" data-testid="btn-open-dunning" @click="openDunning">登记催收承诺</el-button>
                </span>
              </el-tooltip>
            </el-space>
          </div>
          <p v-if="adjustDisabledReason()" class="muted">调整入口已禁用：{{ adjustDisabledReason() }}</p>
          <p v-if="dunningDisabledReason()" class="muted">催收入口已禁用：{{ dunningDisabledReason() }}</p>
          <p v-if="!canLineList" class="muted">当前角色无 fin-ar-line 列表权限（API-06-045），无法展示分摊行。</p>

          <el-table v-if="canLineList" :data="arLines" size="small" border class="mt8" row-key="id" @expand-change="(row: FinRow, exp: FinRow[]) => exp.some((e) => e.id === row.id) && loadLineDetail(row)">
            <el-table-column type="expand">
              <template #default="{ row }">
                <div class="line-expand">
                  <template v-if="lineDetailCache[strOrEmpty(row.id)]">
                    <span v-for="(v, k) in lineDetailCache[strOrEmpty(row.id)]" :key="String(k)" class="kv-chip">
                      <b>{{ String(k) }}</b>: {{ strOrEmpty(v) }}
                    </span>
                  </template>
                  <span v-else>加载明细中…</span>
                </div>
              </template>
            </el-table-column>
            <el-table-column label="合同项 line_id" min-width="120">
              <template #default="{ row }">
                <span class="mono" :title="strOrEmpty(row.line_id)">{{ strOrEmpty(row.line_id).slice(0, 8) }}…</span>
              </template>
            </el-table-column>
            <el-table-column label="分摊原额" prop="amount" width="105" />
            <el-table-column label="调整" width="90">
              <template #default="{ row }">{{ strOrEmpty(row.adjustment || '0') }}</template>
            </el-table-column>
            <el-table-column label="已分摊核销" width="110">
              <template #default="{ row }">{{ strOrEmpty(row.allocated || '0') }}</template>
            </el-table-column>
            <el-table-column label="未收余额" width="105">
              <template #default="{ row }"><strong class="mono">{{ lineOutstanding(row) }}</strong></template>
            </el-table-column>
            <el-table-column v-if="canAdjust" label="操作" width="85">
              <template #default="{ row }">
                <el-button link type="primary" size="small" :disabled="Boolean(adjustDisabledReason())" @click="openAdjust(strOrEmpty(row.id))">调整</el-button>
              </template>
            </el-table-column>
          </el-table>
        </el-card>
      </el-col>

      <el-col :xs="24" :lg="10">
        <el-card shadow="never" class="mb12">
          <el-tabs v-model="rightTab">
            <el-tab-pane label="调整记录" name="adjustments">
              <p v-if="!canAdjList" class="muted">当前角色无 fin-adjustment 读取权限（API-06-046）。</p>
              <el-table v-else :data="adjustments" size="small" border max-height="480" data-testid="adjustments-table" @row-click="(r: FinRow) => openSubDetail('fin_adjustment', r)">
                <el-table-column label="调整单号 / 类型" min-width="130">
                  <template #default="{ row }">
                    <div class="mono">{{ strOrEmpty(row.ref_no || strOrEmpty(row.id).slice(0, 8)) }}</div>
                    <el-tag size="small" :type="row.kind === 'bad_debt' ? 'danger' : 'info'">{{ finStatusMeta('adjustment', row.kind).label }}</el-tag>
                    <div v-if="row.kind === 'bad_debt'" class="bad-tip">坏账标记，单列管理</div>
                  </template>
                </el-table-column>
                <el-table-column label="差额" width="90">
                  <template #default="{ row }">{{ strOrEmpty(row.delta).startsWith('-') ? row.delta : '+' + strOrEmpty(row.delta) }}</template>
                </el-table-column>
                <el-table-column label="到期变化" width="145">
                  <template #default="{ row }">{{ strOrEmpty(row.old_due || '—') }} → {{ strOrEmpty(row.new_due || '—') }}</template>
                </el-table-column>
                <el-table-column label="原因 / 期间" min-width="130">
                  <template #default="{ row }">
                    <div class="ellipsis">{{ strOrEmpty(row.cause) }}</div>
                    <div class="sub mono">{{ strOrEmpty(row.period_id).slice(0, 8) }}…</div>
                  </template>
                </el-table-column>
                <el-table-column label="审批单号" width="115">
                  <template #default="{ row }">
                    <el-button link size="small" class="mono" @click.stop="copyId(row.approval_id)">{{ strOrEmpty(row.approval_id).slice(0, 8) }}…</el-button>
                  </template>
                </el-table-column>
                <el-table-column label="生效时间" width="150">
                  <template #default="{ row }">{{ formatBeijingTime(row.applied_at) }}</template>
                </el-table-column>
              </el-table>
              <el-empty v-if="canAdjList && adjustments.length === 0" description="暂无调整记录" :image-size="60" />
            </el-tab-pane>

            <el-tab-pane label="催收时间轴" name="dunnings">
              <p v-if="!canDunList" class="muted">当前角色无 fin-dunning 读取权限（API-06-047）。</p>
              <el-timeline v-else class="dun-timeline" data-testid="dunning-timeline">
                <el-timeline-item
                  v-for="d in dunnings"
                  :key="strOrEmpty(d.id)"
                  :timestamp="`${formatBeijingTime(d.contacted_at)} · 登记人 ${strOrEmpty(d.operator_id).slice(0, 8)}…`"
                  placement="top"
                  type="warning"
                >
                  <el-card shadow="never" size="small" class="dun-card" @click="openSubDetail('fin_dunning', d)">
                    <p class="dun-note">{{ strOrEmpty(d.note) }}</p>
                    <div class="sub">联系人：{{ strOrEmpty(d.contact_id) || '—' }}（004 无 contact_id 入参） · 承诺金额：{{ strOrEmpty(d.promised_amount || '—') }} · 承诺付款日：{{ strOrEmpty(d.promised_on || '—') }} · 下次跟进：{{ formatBeijingTime(d.next_at) }} · 登记于 {{ formatBeijingTime(d.created_at) }}</div>
                  </el-card>
                </el-timeline-item>
              </el-timeline>
              <el-empty v-if="canDunList && dunnings.length === 0" description="暂无催收跟进记录" :image-size="60" />
            </el-tab-pane>
          </el-tabs>
        </el-card>
      </el-col>
    </el-row>

    <!-- 全字段详情抽屉 -->
    <el-drawer v-model="fullDrawer" title="应收全字段详情（069）" size="520px">
      <el-descriptions v-if="detail069" :column="1" border size="small">
        <el-descriptions-item v-for="(v, k) in detail069" :key="String(k)" :label="String(k)">{{ strOrEmpty(v) }}</el-descriptions-item>
      </el-descriptions>
    </el-drawer>

    <el-drawer v-model="subDetailDrawer" :title="subDetailTitle" size="480px">
      <FinErrorAlert :error="subDetailError" title="详情读取" @clear="subDetailError = null" />
      <el-descriptions v-if="subDetailRow" :column="1" border size="small">
        <el-descriptions-item v-for="(v, k) in subDetailRow" :key="String(k)" :label="String(k)">{{ strOrEmpty(v) }}</el-descriptions-item>
      </el-descriptions>
    </el-drawer>

    <AdjustReceivableDialog v-model="adjustVisible" :ar="detail069 || selectedAr" :line-id="adjustLineId" :lines="arLines" @done="onMutated" />
    <DunningDialog v-model="dunningVisible" :ar="detail069 || selectedAr" @done="onMutated" />
  </div>
</template>

<style scoped>
.fin-page {
  padding: 4px 0 24px;
}
.mb12 {
  margin-bottom: 12px;
}
.mb8 {
  margin-bottom: 8px;
}
.mt8 {
  margin-top: 8px;
}
.mt4 {
  margin-top: 4px;
}
.mt10 {
  margin-top: 10px;
}
.m0 {
  margin: 0;
}
.ml4 {
  margin-left: 4px;
}
.mono {
  font-family: var(--hope-font-mono, monospace);
}
.sum-card {
  margin-bottom: 6px;
}
.sum-card .k {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.sum-card .v {
  font-size: 20px;
  font-weight: 700;
  margin: 6px 0;
}
.sum-card .s {
  font-size: 11px;
  color: var(--el-text-color-secondary);
  line-height: 1.35;
}
.dispute-card {
  border-color: var(--el-color-warning-light-5);
}
.warn-text {
  color: var(--el-color-warning-dark-2);
}
.scope-note {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin-top: 0;
}
.inline-dates {
  display: flex;
  align-items: center;
  gap: 4px;
}
.pager {
  display: flex;
  justify-content: space-between;
  align-items: center;
}
.muted {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.sub {
  font-size: 11px;
  color: var(--el-text-color-secondary);
}
.flex-between {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}
.line-expand {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  padding: 6px 12px;
  font-size: 12px;
}
.kv-chip {
  background: var(--el-fill-color-light);
  padding: 2px 6px;
  border-radius: 3px;
}
.ellipsis {
  max-width: 130px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.bad-tip {
  font-size: 11px;
  color: var(--el-color-danger);
}
.dun-timeline {
  padding-left: 6px;
}
.dun-card {
  cursor: pointer;
}
.dun-note {
  margin: 0 0 4px;
  font-size: 13px;
}
</style>
