<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import { crmB2Api, getRecord } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { ApiClientError } from '@/lib/http'
import { filterByDue, filterTodosForCard, todoSourceLabel, urgencyView, overdueText, DUE_FILTER_LABELS, resolveTodoTargetNavigation, type DueFilter } from '@/lib/b2Logic'
import { paginate } from '@/lib/collection'
import { str, type Row } from '@/lib/b2Types'
import { formatDateTime } from '@/lib/time'

const route = useRoute()
const router = useRouter()
const ctx = provideB2Context()

const allItems = ref<Row[]>([])
const loading = ref(true)
const loadedOnce = ref(false)
const loadError = ref<unknown>(null)

const scope = ref<'me'>('me')
const due = ref<DueFilter>((['today', 'late', 'week'] as const).includes(route.query.due as never) ? (route.query.due as DueFilter) : 'all')
const cardKey = ref(typeof route.query.card === 'string' ? route.query.card : '')
const includeHistory = ref(false)
const cursor = ref<string | null>(null) // 契约游标占位：筛选变化必须清空游标（B2-FE-G11 服务端游标未落地，客户端分页 page=1）
const page = ref(1)
const pageSize = ref(20)

const selectedTodo = ref<Row | null>(null)
const summary = ref<Row | null>(null)
const summaryForbidden = ref(false)
const summaryLoading = ref(false)
const summaryNote = ref('')
const targetCheckingId = ref('')
const actionError = ref('')

// 可选团队 Tab 参数：即使 URL 传 scope=team 也绝不发送给后端（避免后端忽略参数返回本人数据冒充团队）
onMounted(() => {
  if (route.query.scope === 'team') {
    ElMessage.warning('团队待办接口未支持 scope=team（后端当前固定返回本人数据），已安全保持本人视图，不展示冒充的团队列表。')
    router.replace({ query: { ...route.query, scope: undefined } })
  }
  void loadTodos(true).then(() => {
    const first = filteredItems.value[0]
    if (first) void selectSummary(first)
  })
})

const filteredItems = computed(() => {
  let list = includeHistory.value ? [...allItems.value] : allItems.value.filter((i) => str(i, 'status') === 'open')
  if (cardKey.value) list = filterTodosForCard(list, cardKey.value, Date.now())
  list = filterByDue(list, due.value, Date.now())
  return list
})

const paged = computed(() => paginate(filteredItems.value, page.value, pageSize.value))

const hasWeekOrOther = computed(() => due.value !== 'all' || cardKey.value !== '')

watch(includeHistory, () => {
  // 含历史开关切换时重新从服务端拉取（不带 status 返回本人全部状态行，否则本地只有 open 缓存）
  void loadTodos(true)
})

watch([due, cardKey], () => {
  // 筛选变化清空游标并回第一页（公共交互红线）
  cursor.value = null
  page.value = 1
  if (selectedTodo.value && !filteredItems.value.some((x) => str(x, 'id') === str(selectedTodo.value, 'id'))) {
    selectedTodo.value = null
    summary.value = null
    summaryForbidden.value = false
  }
})

watch(() => route.query, (q) => {
  const d = q.due as DueFilter
  due.value = ['today', 'late', 'week'].includes(d) ? d : due.value
  cardKey.value = typeof q.card === 'string' ? q.card : cardKey.value
})

async function loadTodos(resetPage = false) {
  loading.value = true
  loadError.value = null
  if (resetPage) {
    cursor.value = null
    page.value = 1
  }
  const status = includeHistory.value ? undefined : 'open'
  await ctx.guardedLoad(
    `desk-todos:${status || 'all'}`,
    () => crmB2Api.listTodos(status, 100),
    (rows) => {
      allItems.value = rows
    },
    (err) => {
      loadError.value = err
      allItems.value = []
    },
  )
  loading.value = false
  loadedOnce.value = true
}

async function selectSummary(row: Row) {
  // 先清空旧摘要缓存，防失权来源保留预览（PRODUCT §8.2.1）
  summary.value = null
  summaryForbidden.value = false
  summaryNote.value = ''
  selectedTodo.value = row
  const objType = str(row, 'object_type')
  const objId = str(row, 'object_id')
  if (!objId) {
    summaryForbidden.value = true
    summaryNote.value = '待办未关联有效原单标识'
    return
  }

  const slugMap: Record<string, string> = {
    crm_lead: 'crm-lead',
    crm_customer: 'crm-customer',
    crm_follow_plan: 'crm-follow-plan',
    crm_follow: 'crm-follow',
    crm_opportunity: 'crm-opportunity',
    crm_quote: 'crm-quote',
    crm_demo: 'crm-demo',
    crm_review: 'crm-review',
    cms_submission: 'cms-submission',
  }
  const slug = slugMap[objType]
  if (!slug) {
    summaryForbidden.value = true
    summaryNote.value = `暂未配置该原单类型（${objType}）的详情摘要读取器`
    return
  }
  summaryLoading.value = true
  const cacheKey = `todo-origin:${slug}:${objId}`
  if (ctx.forbiddenResources.has(cacheKey)) {
    summaryForbidden.value = true
    summaryNote.value = '您当前无权查看该原单详情（403 已锁定，不再重复发送请求），请联系主管。'
    summaryLoading.value = false
    return
  }
  try {
    summary.value = await getRecord(slug, objId)
  } catch (err) {
    summary.value = null
    summaryForbidden.value = true
    if (err instanceof ApiClientError && (err.status === 403 || err.status === 404)) {
      ctx.forbiddenResources.add(cacheKey)
      summaryNote.value = '您当前无权查看该原单详情（对象不存在或已移出数据范围），请联系主管。'
    } else {
      summaryNote.value = '原单摘要读取失败，请稍后重试。'
    }
  } finally {
    summaryLoading.value = false
  }
}

/** 去办理：调 API-13-004 核对目标 -> 白名单站内路由跳转；不在此处办结。 */
async function goHandle(row: Row) {
  actionError.value = ''
  if (str(row, 'status') !== 'open') {
    ElMessage.info('该待办已办结或失效（非 open），不能继续办理')
    return
  }
  if (summaryForbidden.value && selectedTodo.value && str(selectedTodo.value, 'id') === str(row, 'id')) {
    ElMessage.warning('您已无权访问该原单详情，「去办理」已禁用，请联系主管')
    return
  }
  targetCheckingId.value = str(row, 'id')
  try {
    await ctx.runAction('todo.readTarget', () => crmB2Api.todoTarget(str(row, 'id')), {
      silent: true,
      throwOnError: true,
      onSuccess: (targetData) => {
        const nav = resolveTodoTargetNavigation(targetData, row)
        if (!nav.ok || !nav.route) {
          ElMessage.warning(nav.reason || '目标地址不可用')
          return
        }
        // 跳转不修改待办状态；进入原单页按当前权限继续办理
        void router.push(nav.route)
      },
    })
  } catch (err) {
    if (err instanceof ApiClientError && (err.status === 409 || err.status === 404 || err.status === 403)) {
      // 已转派/撤销/失权：移除该行并清空右侧旧摘要缓存
      allItems.value = allItems.value.filter((x) => str(x, 'id') !== str(row, 'id'))
      if (selectedTodo.value && str(selectedTodo.value, 'id') === str(row, 'id')) {
        selectedTodo.value = null
        summary.value = null
        summaryForbidden.value = false
      }
      actionError.value = '该事项已转派、失效或当前账号已非处理人（409/404/403），已移除旧入口并为您刷新待办列表。'
      await loadTodos()
    } else {
      actionError.value = err instanceof Error ? err.message : String(err)
    }
  } finally {
    targetCheckingId.value = ''
  }
}

function dueLabel(s: string) {
  return DUE_FILTER_LABELS[s as DueFilter] || s
}

function todoRowClass({ row }: { row: Row }): string {
  return str(row, 'id') === str(selectedTodo.value, 'id') ? 'selected-todo-row' : ''
}

function enumLabelTodo(s: unknown): string {
  if (s === 'open') return '待办中'
  if (s === 'done') return '已办结'
  if (s === 'void') return '已失效'
  return String(s || '—')
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="个人与团队待办" ui-code="UI-13-03" description="只展示当前仍可办理的本人 CRM 原单待办；已读/打开不等于办结，办结只能由原单服务执行（SM1302-1）">
      <template #breadcrumb>员工 PC 后台 / 工作台与消息中心 / 个人与团队待办</template>
      <template #actions>
        <el-button :loading="loading" @click="loadTodos(true)">刷新待办</el-button>
        <el-button size="small" link @click="router.push('/desk/workbench')">返回工作台卡片视图</el-button>
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G11']" />

    <div class="todos-layout">
      <div class="panel">
        <div class="todo-filter-bar">
          <div class="actions-row">
            <el-radio-group model-value="me" size="small" data-test="todo-scope-group">
              <el-radio-button value="me">本人待办（me）</el-radio-button>
            </el-radio-group>
            <el-tooltip content="后端 API-13-003 未实现 scope=team（传 team 会返回本人数据），为避免冒充团队数据本 Tab 禁用（B2-FE-G11）" placement="top">
              <span><el-button size="small" disabled data-test="team-todo-tab">团队（team，接口未支持）</el-button></span>
            </el-tooltip>
          </div>

          <div class="actions-row" style="margin-top: 10px">
            <span style="font-size: 13px">到期分组：</span>
            <el-radio-group v-model="due" size="small" data-test="todo-due-group">
              <el-radio-button v-for="d in (['all', 'today', 'late', 'week'] as DueFilter[])" :key="d" :value="d">{{ dueLabel(d) }}</el-radio-button>
            </el-radio-group>
            <el-checkbox v-model="includeHistory" size="small" data-test="todo-history-check">显示历史 done/void 只读行</el-checkbox>
          </div>
          <div v-if="cardKey" class="actions-row" style="margin-top: 8px">
            <el-tag type="primary" closable @close="cardKey = ''">工作台卡片钻取筛选：{{ cardKey }}</el-tag>
          </div>
          <div class="muted" style="font-size: 12px; margin-top: 6px">
            分页与筛选说明：服务端 API-13-003 当前只解析 status/limit（无 cursor/due 参数），到期分组基于已返回本人待办的 due_at 在前端精确计算；每次切换筛选清空游标并重置第 1 页。
          </div>
        </div>

        <ErrorBanner :error="loadError" title="待办读取失败" @close="loadError = null" @retry="loadTodos(true)" />
        <el-alert v-if="actionError" type="warning" :closable="true" :title="actionError" style="margin-bottom: 12px" data-test="todo-stale-notice" @close="actionError = ''" />

        <!-- 首次骨架加载不闪 0 条 -->
        <div v-if="loading && !loadedOnce" class="skeleton-list" data-test="todos-skeleton">
          <el-skeleton :rows="6" animated />
        </div>

        <el-table
          v-else
          :data="paged.items"
          v-loading="loading"
          row-key="id"
          highlight-current-row
          :row-class-name="todoRowClass"
          @row-click="(row: Row) => selectSummary(row)"
        >
          <el-table-column label="紧急度" width="135">
            <template #default="{ row }"><StatusPill :value="row.urgency" :label="urgencyView(row.urgency).label" :tone="urgencyView(row.urgency).tone" /></template>
          </el-table-column>
          <el-table-column label="标题（服务端生成）" min-width="210" show-overflow-tooltip>
            <template #default="{ row }">
              <strong>{{ row.title }}</strong>
              <div class="mono muted" style="font-size: 11px">{{ row.node_key }}</div>
            </template>
          </el-table-column>
          <el-table-column label="截止时间（Asia/Shanghai）" min-width="200">
            <template #default="{ row }">
              <div>{{ formatDateTime(str(row, 'due_at')) }}</div>
              <div v-if="overdueText(row.due_at, Date.now()) && str(row, 'status') === 'open'" class="text-danger" style="font-size: 12px; font-weight: 600">▲ {{ overdueText(row.due_at, Date.now()) }}</div>
              <div v-else class="muted" style="font-size: 11px">轮次：第 {{ row.round_no || 1 }} 轮</div>
            </template>
          </el-table-column>
          <el-table-column label="来源模块" min-width="150"><template #default="{ row }"><el-tag size="small" effect="plain">{{ todoSourceLabel(row) }}</el-tag></template></el-table-column>
          <el-table-column label="状态" width="90"><template #default="{ row }"><StatusPill :value="row.status" :label="enumLabelTodo(row.status)" /></template></el-table-column>
          <el-table-column label="操作" width="190" fixed="right">
            <template #default="{ row }">
              <div class="actions-row" style="gap: 4px">
                <ActionButton
                  rule-id="todo.readTarget"
                  label="去办理"
                  :loading="targetCheckingId === str(row, 'id')"
                  :disabled-reason="str(row, 'status') !== 'open' ? '该待办非 open 状态，不可继续办理' : (selectedTodo && str(selectedTodo, 'id') === str(row, 'id') && summaryForbidden ? '当前无权查看原单，已禁用' : '')"
                  :test-id="`todo-go-${row.id}`"
                  @click.stop="goHandle(row)"
                />
              </div>
            </template>
          </el-table-column>
        </el-table>

        <template v-if="loadedOnce && !loading && !filteredItems.length && !loadError">
          <div class="empty-todo-box" data-test="todos-empty">
            <template v-if="due === 'late'">
              <h3>暂无逾期事项</h3>
              <p class="muted">当前到期筛选「逾期」下没有需要紧急处理的事项。</p>
              <el-button size="small" @click="due = 'all'">清除到期筛选</el-button>
            </template>
            <template v-else-if="hasWeekOrOther">
              <h3>当前筛选条件下暂无待办事项</h3>
              <el-button size="small" @click="due = 'all'; cardKey = ''">清除筛选查看全部</el-button>
            </template>
            <template v-else>
              <h3>太棒了，当前没有待办理的 CRM 事项</h3>
              <p class="muted">已完成或尚未触发的业务事项不会出现在这里。</p>
              <el-button size="small" type="primary" plain @click="due = 'week'">查看未来七天安排</el-button>
            </template>
          </div>
        </template>

        <div v-if="filteredItems.length" class="pager-bar">
          <el-pagination v-model:current-page="page" v-model:page-size="pageSize" :total="filteredItems.length" :page-sizes="[20, 50, 100]" layout="total, sizes, prev, pager, next" @size-change="page = 1" />
        </div>
      </div>

      <!-- 右侧原单实时摘要 -->
      <div class="panel summary-panel" data-test="todo-summary-panel">
        <div class="panel-title" style="font-size: 15px">原单实时摘要（按当前权限鉴权）</div>
        <template v-if="selectedTodo">
          <div class="muted" style="font-size: 12px; margin-bottom: 10px">选中待办：{{ selectedTodo.title }}</div>
          <div v-if="summaryLoading" class="muted">正在实时读取原单详情…</div>
          <div v-else-if="summaryForbidden" class="forbidden-summary" data-test="todo-summary-forbidden">
            <el-alert type="warning" :closable="false" show-icon title="失权来源不保留预览" :description="summaryNote" />
          </div>
          <template v-else-if="summary">
            <el-descriptions :column="1" size="small" border>
              <el-descriptions-item label="原单类型">{{ str(selectedTodo, 'object_type') }}</el-descriptions-item>
              <el-descriptions-item label="标题 / 名称">{{ summary.title || summary.name || summary.subject || summary.code }}</el-descriptions-item>
              <el-descriptions-item label="当前状态">{{ summary.status || summary.state }}</el-descriptions-item>
              <el-descriptions-item v-if="summary.owner_id !== undefined" label="当前负责人"><span class="mono">{{ summary.owner_id || '公海未分配' }}</span></el-descriptions-item>
              <el-descriptions-item v-if="summary.due_at !== undefined" label="业务截止">{{ formatDateTime(str(summary, 'due_at')) }}</el-descriptions-item>
              <el-descriptions-item label="原单版本">v{{ summary.row_version }}</el-descriptions-item>
            </el-descriptions>
            <p class="muted" style="font-size: 12px; margin-top: 10px">摘要直接调原单详情接口实时鉴权拉取，不在 desk_todo 上缓存永不过期的敏感信息。</p>
            <ActionButton
              rule-id="todo.readTarget"
              label="去原单办理（不在此处办结）"
              test-id="summary-go-btn"
              :disabled-reason="str(selectedTodo, 'status') !== 'open' ? '已非可办状态' : ''"
              @click="goHandle(selectedTodo)"
            />
          </template>
        </template>
        <EmptyBlock v-else description="点击左侧任意一行查看原单实时摘要（只读查看不会办结待办）" />
      </div>
    </div>
  </div>
</template>

<style scoped>
.todos-layout {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 340px;
  gap: 16px;
  align-items: start;
}
@media (max-width: 1150px) {
  .todos-layout {
    grid-template-columns: 1fr;
  }
}
.todo-filter-bar {
  margin-bottom: 14px;
}
.empty-todo-box {
  text-align: center;
  padding: 34px 20px;
  background: #f8faff;
  border-radius: 8px;
  border: 1px dashed #d5dfef;
}
:deep(.selected-todo-row td) {
  background: #eef4ff !important;
}
</style>
