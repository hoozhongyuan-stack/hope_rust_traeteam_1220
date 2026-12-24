<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import { listRecords } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { formatDateTime, parseServerTime, todayInBusinessTz } from '@/lib/time'

const ctx = provideB2Context()
const demos = ref<Row[]>([])
const participants = ref<Row[]>([])
const products = ref<Row[]>([])
const loading = ref(true)
const viewMode = ref<'day' | 'week' | 'month'>('week')
const stateFilter = ref('')
const onlyToday = ref(typeof window !== 'undefined' && new URLSearchParams(window.location.search).get('due') === 'today')

const now = new Date()
const todayStr = todayInBusinessTz(now)
const rangeLabel = computed(() => {
  if (onlyToday.value) return `仅看今日（${todayStr}，业务时区 Asia/Shanghai）`
  if (viewMode.value === 'day') return `今日视图（${todayStr}）`
  if (viewMode.value === 'week') return `本周及近期视图（未来 14 天及本周排期）`
  return '月视图汇总（按业务日期分组）'
})

const filtered = computed(() => {
  const base = demos.value.filter((d) => !stateFilter.value || str(d, 'state') === stateFilter.value)
  if (onlyToday.value || viewMode.value === 'day') {
    return base.filter((d) => {
      const dt = parseServerTime(str(d, 'begin_at'))
      return dt ? todayInBusinessTz(dt) === todayStr : false
    })
  }
  return base
})

function productLabel(id: unknown): string {
  const p = products.value.find((x) => str(x, 'id') === String(id || ''))
  return p ? str(p, 'name') : String(id || '—').slice(0, 12) + '…'
}

async function loadAll() {
  loading.value = true
  await Promise.all([
    ctx.guardedLoad('crm-demo', () => listRecords('crm-demo'), (r) => (demos.value = r)),
    ctx.guardedLoad('crm-demo-participant', () => listRecords('crm-demo-participant'), (r) => (participants.value = r)),
    ctx.guardedLoad('pr-product', () => listRecords('pr-product'), (r) => (products.value = r)),
  ])
  loading.value = false
}
onMounted(loadAll)
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="产品演示日程" ui-code="UI-02-11" description="预约成功 ≠ 已确认场次或开通试用；只有 completed 计入完成演示次数并自动生成有效跟进（crm_follow.demo_id 防重）">
      <template #breadcrumb>员工 PC 后台 / CRM 客户管理 / 产品演示日程</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新日程</el-button>
        <el-tooltip content="演示业务写接口按 TECH §12.7 顺延未挂载（B2-FE-G15）" placement="top"><span><el-button type="primary" disabled>预约演示</el-button></span></el-tooltip>
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G15']" />

    <div class="panel">
      <div class="panel-title">
        <span>演示日程台账 · {{ rangeLabel }}（{{ filtered.length }} 场）</span>
        <div class="actions-row">
          <el-checkbox v-model="onlyToday" data-test="demo-only-today">只看今日演示</el-checkbox>
          <el-radio-group v-model="viewMode" size="small" :disabled="onlyToday">
            <el-radio-button value="day">日</el-radio-button>
            <el-radio-button value="week">周</el-radio-button>
            <el-radio-button value="month">月</el-radio-button>
          </el-radio-group>
          <el-select v-model="stateFilter" clearable size="small" placeholder="全部演示状态" style="width: 160px">
            <el-option v-for="s in ['pending', 'booked', 'running', 'completed', 'cancelled', 'moved', 'absent']" :key="s" :label="enumLabel(s)" :value="s" />
          </el-select>
        </div>
      </div>

      <el-alert
        type="info"
        :closable="false"
        show-icon
        title="B2 真实可读数据说明"
        description="crm_demo 表已建且支持通用 records 逐对象鉴权读取，但预约/确认/开始/完成/缺席/取消/改期等业务写接口按已批准后端批次顺延未挂载（TECH §12.7）。下方展示真实日程行与改期 prior_id 链条，不伪造预约成功或改期记录。"
        style="margin-bottom: 12px"
      />

      <el-table v-if="filtered.length || loading" :data="filtered" v-loading="loading" row-key="id" border>
        <el-table-column label="开始时间" width="165"><template #default="{ row }">{{ formatDateTime(str(row, 'begin_at')) }}</template></el-table-column>
        <el-table-column label="结束时间" width="165"><template #default="{ row }">{{ formatDateTime(str(row, 'end_at')) }}</template></el-table-column>
        <el-table-column label="状态（7 态）" width="120"><template #default="{ row }"><StatusPill :value="row.state" :label="enumLabel(row.state)" /></template></el-table-column>
        <el-table-column label="演示产品" min-width="150"><template #default="{ row }">{{ productLabel(row.product_id) }}</template></el-table-column>
        <el-table-column label="改期链 prior_id" min-width="170">
          <template #default="{ row }">
            <el-tag v-if="row.prior_id" size="small" type="warning">由场次 {{ str(row, 'prior_id').slice(0, 8) }}… 改期重建</el-tag>
            <span v-else class="muted">原始场次</span>
          </template>
        </el-table-column>
        <el-table-column label="参与人 / 反馈" min-width="200">
          <template #default="{ row }">
            <div>参与人数：{{ participants.filter((p) => str(p, 'demo_id') === str(row, 'id')).length }} 人</div>
            <div class="muted" style="font-size: 12px">{{ row.feedback ? `反馈：${row.feedback}` : '未记录反馈（completed 时强制齐备）' }}</div>
          </template>
        </el-table-column>
        <el-table-column label="写操作（顺延未挂载）" width="250" fixed="right">
          <template #default>
            <div class="actions-row" style="gap: 4px">
              <el-button size="small" disabled>确认/开始/完成</el-button>
              <el-button size="small" disabled>改期 / 取消</el-button>
            </div>
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock v-else description="当前日期/筛选下暂无演示安排（今日无演示显示「今日暂无演示安排」）" />
    </div>

    <div class="panel">
      <div class="panel-title">状态机与待办联动口径说明（SM0227-1 / 模块 13）</div>
      <ul style="font-size: 13px; line-height: 1.9; color: #33425E; margin: 0; padding-left: 20px">
        <li><strong>pending → booked（A01）</strong>：销售确认日程可用并发送提醒；pending 状态仅代表已提交预约。</li>
        <li><strong>booked → running（A02）→ completed（A03）</strong>：演示员开始与完成；完成时客户反馈、问题/功能匹配、需定制内容与后续安排齐备，服务端自动生成一条有效跟进（不按计划时间自动标完成）。</li>
        <li><strong>改期（moved）</strong>：原场次进入 moved 终态并撤旧提醒，按新时间新建 id 不同、state=pending、prior_id 指向原场次的下一场；旧场次卡片不可再点开始/取消。</li>
        <li><strong>取消 / 缺席 / 改期均不计入</strong>完成演示次数；对应提醒待办由原单服务关闭或撤销（done / void），工作台卡片同步。</li>
      </ul>
    </div>
  </div>
</template>
