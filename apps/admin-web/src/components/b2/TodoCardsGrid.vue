<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { useB2Context } from '@/composables/b2Context'
import { listRecords, crmB2Api } from '@/lib/apiB2'
import { CRM_TODO_CARDS, filterTodosForCard, type TodoCardKey } from '@/lib/b2Logic'
import { str, type Row } from '@/lib/b2Types'
import { parseServerTime, todayInBusinessTz } from '@/lib/time'
import { isMaskedValue } from '@/lib/mask'
import { addDecimal } from '@/lib/decimal'
import { formatMoney } from '@/lib/decimal'

const props = withDefaults(
  defineProps<{
    scopeMode?: 'me' | 'team'
    compact?: boolean
  }>(),
  { scopeMode: 'me', compact: false },
)

const router = useRouter()
const ctx = useB2Context()
const loading = ref(false)
const todos = ref<Row[]>([])
const demoTodayCount = ref<number | null>(null)
const quoteExpiringCount = ref<number | null>(null)
const quoteExpiringSum = ref<string>('0.00')
const todoForbidden = ref(false)
const lastUpdated = ref<string>('')
const loadErrors = ref<Record<string, string>>({})

const cardViews = computed(() => {
  return CRM_TODO_CARDS.map((spec) => {
    let value: number | null = 0
    let source = '来源：本人 open 待办'
    let unavailableNote = ''

    if (props.scopeMode === 'team') {
      if (spec.key === 'demo' && demoTodayCount.value !== null) {
        value = demoTodayCount.value
        source = '来源：当前数据权限内可见的今日演示原单（非团队待办表汇总）'
      } else if (spec.key === 'quote' && quoteExpiringCount.value !== null) {
        value = quoteExpiringCount.value
        source = '来源：当前数据权限内可见的临期有效报价原单'
      } else {
        value = null
        unavailableNote = '团队待办汇总未开放（后端 API-13-003 只回本人数据，不以本人数冒充团队）'
      }
    } else {
      switch (spec.key) {
        case 'first_lead':
          value = filterTodosForCard(todos.value, 'first_lead', Date.now()).length
          break
        case 'today_follow':
          value = filterTodosForCard(todos.value, 'today_follow', Date.now()).length
          break
        case 'reclaim':
          value = filterTodosForCard(todos.value, 'reclaim', Date.now()).length
          break
        case 'demo':
          value = demoTodayCount.value !== null ? demoTodayCount.value : filterTodosForCard(todos.value, 'demo', Date.now()).length
          source = demoTodayCount.value !== null ? '来源：今日可见演示原单（仅统计有效安排）' : '来源：本人演示类 open 待办'
          break
        case 'quote':
          value = quoteExpiringCount.value !== null ? quoteExpiringCount.value : filterTodosForCard(todos.value, 'quote', Date.now()).length
          source = quoteExpiringCount.value !== null ? '来源：7 天内到期的当前有效报价原单' : '来源：本人报价类 open 待办'
          break
      }
      if (todoForbidden.value) {
        value = null
        unavailableNote = '无待办查询权限（服务端 403 / me.permissions 不含 desk_todo:list），不显示 0 冒充'
      }
    }
    return {
      ...spec,
      value,
      display: value === null ? '—' : String(value),
      source,
      unavailableNote,
    }
  })
})

function isExpiringSoon(dateStr: string): boolean {
  const today = todayInBusinessTz(new Date())
  const t = parseServerTime(dateStr)
  if (!t) return false
  const todayStart = parseServerTime(`${today}T00:00:00+08:00`)!.getTime()
  return t.getTime() >= todayStart && t.getTime() <= todayStart + 8 * 86_400_000
}

async function load() {
  loading.value = true
  todoForbidden.value = false
  loadErrors.value = {}
  demoTodayCount.value = null
  quoteExpiringCount.value = null
  try {
    if (ctx.canDo('todo.readTarget') || ctx.decisionOf('todo.readTarget').allowed || sessionCanTodoList()) {
      await ctx.guardedLoad(
        'todos-open',
        () => crmB2Api.listTodos('open', 100),
        (items) => {
          todos.value = items
        },
        (err) => {
          todoForbidden.value = true
          loadErrors.value.todo = err instanceof Error ? err.message : String(err)
        },
      )
    } else {
      todoForbidden.value = true
    }
  } finally {
    // 原单类卡片独立权限拉取：失败显示「—」，不以 0 冒充
    const today = todayInBusinessTz(new Date())
    await ctx.guardedLoad(
      'crm-demo',
      () => listRecords('crm-demo'),
      (rows) => {
        demoTodayCount.value = rows.filter((d) => {
          if (!['booked', 'running', 'pending'].includes(str(d, 'state'))) return false
          const dDay = (str(d, 'begin_at') ? todayInBusinessTz(parseServerTime(str(d, 'begin_at'))!) : '')
          return dDay === today
        }).length
      },
      () => {
        demoTodayCount.value = null
      },
    )
    await ctx.guardedLoad(
      'crm-quote',
      () => listRecords('crm-quote'),
      (rows) => {
        const exp = rows.filter((q) => str(q, 'status') === 'active' && q.current_flag === true && isExpiringSoon(str(q, 'valid_until')))
        quoteExpiringCount.value = exp.length
        let sum = '0'
        let hasMasked = false
        for (const q of exp) {
          if (typeof q.total !== 'string' || isMaskedValue(q.total)) hasMasked = true
          else sum = addDecimal(sum, q.total)
        }
        quoteExpiringSum.value = formatMoney(sum) + (hasMasked ? '（含掩码报价未计入）' : '')
      },
      () => {
        quoteExpiringCount.value = null
      },
    )
    lastUpdated.value = new Date().toLocaleTimeString('zh-CN', { hour12: false })
    loading.value = false
  }
}

function sessionCanTodoList(): boolean {
  return ctx.decisionOf('todo.readTarget').allowed || ctx.canDo('todo.readTarget')
}

function drill(spec: { drillPath: string }) {
  void router.push(spec.drillPath)
}

onMounted(load)
defineExpose({ refresh: load, lastUpdated })
</script>

<template>
  <div class="todo-cards-grid" data-test="crm-todo-cards-grid">
    <div v-for="card in cardViews" :key="card.key" class="todo-card" :class="{ required: card.required }" @click="drill(card)">
      <div class="tc-top">
        <span class="tc-title">{{ card.title }}</span>
        <el-tag v-if="card.required" size="small" type="danger" effect="plain">必办</el-tag>
      </div>
      <div v-if="loading" class="tc-value muted" style="font-size: 20px">加载中…</div>
      <div v-else class="tc-value" :data-test="`todo-card-${card.key}`">{{ card.display }}</div>
      <div class="tc-hint">{{ card.hint }}</div>
      <div v-if="card.key === 'quote' && quoteExpiringSum && scopeMode !== 'team'" class="muted" style="font-size: 12px; margin-top: 2px">
        临期金额 {{ quoteExpiringSum }}
      </div>
      <div class="tc-source">{{ card.unavailableNote || card.source }}</div>
      <div class="tc-link">查看并去办理 →</div>
    </div>
  </div>
</template>

<style scoped>
.todo-cards-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(230px, 1fr));
  gap: 14px;
}
.todo-card {
  border: 1px solid var(--color-border);
  border-radius: 10px;
  padding: 16px;
  background: #fff;
  cursor: pointer;
  transition: border-color 120ms ease, box-shadow 120ms ease;
}
.todo-card:hover {
  border-color: #1553c7;
  box-shadow: 0 4px 12px rgba(21, 83, 199, 0.08);
}
.todo-card.required {
  border-left: 4px solid #d93026;
}
.tc-top {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 8px;
}
.tc-title {
  font-weight: 600;
  color: #17253d;
}
.tc-value {
  font-size: 30px;
  font-weight: 700;
  line-height: 40px;
  margin: 10px 0 4px;
  color: #1553c7;
}
.tc-hint {
  font-size: 12px;
  color: #33425e;
}
.tc-source {
  font-size: 12px;
  color: #6b7a90;
  margin-top: 6px;
  line-height: 18px;
}
.tc-link {
  font-size: 12px;
  color: #1553c7;
  margin-top: 10px;
  font-weight: 500;
}
</style>
