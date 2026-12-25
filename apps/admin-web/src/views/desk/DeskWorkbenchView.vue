<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import PageHeader from '@/components/PageHeader.vue'
import TodoCardsGrid from '@/components/b2/TodoCardsGrid.vue'
import { listRecords } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { useSessionStore } from '@/stores/session'
import { filterByDue } from '@/lib/b2Logic'
import { str, type Row } from '@/lib/b2Types'
import { formatDateTime, todayInBusinessTz } from '@/lib/time'

const router = useRouter()
const session = useSessionStore()
const ctx = provideB2Context()

const scopeMode = ref<'me' | 'team'>('me')
const lastUpdated = ref('')
const loadingExtra = ref(false)
const subReviews = ref<number | null>(null)
const formIssues = ref<number | null>(null)
const openPlans = ref<Row[] | null>(null)
const todoGridRef = ref<InstanceType<typeof TodoCardsGrid> | null>(null)

const today = todayInBusinessTz(new Date())

async function refreshAll() {
  lastUpdated.value = formatDateTime(new Date().toISOString())
  await todoGridRef.value?.refresh()
  loadingExtra.value = true
  subReviews.value = null
  formIssues.value = null
  openPlans.value = null

  await Promise.all([
    ctx.guardedLoad('wb-review', () => listRecords('crm-review'), (r) => (subReviews.value = r.filter((x) => str(x, 'state') === 'pending').length), () => (subReviews.value = null)),
    ctx.guardedLoad('wb-sub', () => listRecords('cms-submission'), (r) => (formIssues.value = r.filter((x) => ['pending', 'failed'].includes(str(x, 'process_state'))).length), () => (formIssues.value = null)),
    ctx.guardedLoad('wb-plan', () => listRecords('crm-follow-plan'), (r) => (openPlans.value = filterByDue(r.filter((x) => str(x, 'state') === 'open'), 'today', Date.now()).slice(0, 6)), () => (openPlans.value = null)),
  ])
  loadingExtra.value = false
}

onMounted(refreshAll)
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="我的工作台" ui-code="UI-13-01" description="B2 仅交付 CRM 待办相关卡片与钻取联动；完整布局编辑、通用日程、公告、站内消息中心及 SSE 推送明确留 B6">
      <template #breadcrumb>员工 PC 后台 / 工作台与消息中心 / 我的工作台（CRM 待办卡片）</template>
      <template #actions>
        <el-button :loading="loadingExtra" data-test="wb-refresh-btn" @click="refreshAll">刷新工作台</el-button>
        <el-button size="small" plain @click="router.push('/desk/todos')">查看全部待办 →</el-button>
      </template>
    </PageHeader>

    <!-- 身份、管理范围、业务日期与最近更新时间 -->
    <div class="panel identity-strip" data-test="wb-identity-strip">
      <div><span class="muted">当前身份</span><strong style="font-size: 16px; margin-left: 8px">{{ session.me?.display_name || '当前员工' }}</strong></div>
      <div><span class="muted">视图范围</span>
        <el-select v-model="scopeMode" size="small" style="width: 190px; margin-left: 8px" data-test="wb-scope-select">
          <el-option label="个人工作视图（me）" value="me" />
          <el-option label="团队视图（按数据范围裁剪）" value="team" />
        </el-select>
      </div>
      <div><span class="muted">管理范围</span>由服务端 iam_rule 逐对象与字段策略裁剪（前端不放大权限）</div>
      <div><span class="muted">业务日期</span><strong class="mono">{{ today }}</strong></div>
      <div><span class="muted">最近更新</span><span class="mono" data-test="wb-last-updated">{{ lastUpdated || '—' }}</span></div>
    </div>

    <!-- CRM 待办卡片区（固定默认布局，必办卡不可隐藏） -->
    <div class="panel">
      <div class="panel-title">
        <span>CRM 待办卡片区（默认固定 12 列响应式网格，紧急/必办卡片不可隐藏）</span>
        <el-tag size="small" type="warning" effect="plain">无布局拖拽编辑（UI-13-02 留 B6）</el-tag>
      </div>
      <TodoCardsGrid ref="todoGridRef" :scope-mode="scopeMode" />
      <p class="muted" style="font-size: 12px; margin: 12px 0 0">
        钻取联动：点击卡片跳转 UI-13-03 对应过滤条件或 UI-02-* 原单列表；打开待办仅跳原单，不在工作台或列表直接办结；SSE 消息流属 B6，页面采用进入加载 + 手动刷新 + 返回重挂载刷新。
      </p>
    </div>

    <!-- 其他 CRM 子集卡片 -->
    <div class="extra-grid">
      <div class="panel mini-panel" data-test="wb-review-card" style="cursor: pointer" @click="router.push('/crm/ownership?state=pending')">
        <div class="muted">待裁定归属 / 查重复核</div>
        <div class="big-num">{{ subReviews === null ? '—' : subReviews }}</div>
        <div class="muted" style="font-size: 12px">{{ subReviews === null ? '无 crm-review 读取权限或接口未开放（不显示 0 冒充）' : '当前可见 pending 复核单数（主管裁定）' }}</div>
      </div>
      <div class="panel mini-panel" data-test="wb-form-card" style="cursor: pointer" @click="router.push('/cms/forms?tab=submissions')">
        <div class="muted">待处理表单 / 交接失败线索</div>
        <div class="big-num">{{ formIssues === null ? '—' : formIssues }}</div>
        <div class="muted" style="font-size: 12px">{{ formIssues === null ? '无 cms-submission 权限或未开放' : '当前可见 pending/failed 原始提交数（运营处理）' }}</div>
      </div>
      <div class="panel mini-panel">
        <div class="panel-title" style="font-size: 14px; margin-bottom: 8px">今日及逾期跟进计划（前 6 条）</div>
        <div v-if="openPlans === null" class="muted" style="font-size: 12px">—（无跟进计划读取权限或未开放）</div>
        <template v-else-if="openPlans.length">
          <div v-for="p in openPlans" :key="str(p, 'id')" style="font-size: 12px; padding: 5px 0; border-bottom: 1px solid #eee; cursor: pointer" @click="router.push({ path: '/crm/follows', query: { focus: str(p, 'id') } })">
            <strong>{{ p.subject }}</strong> <span class="muted">· {{ formatDateTime(str(p, 'due_at')) }}</span>
          </div>
        </template>
        <div v-else class="muted" style="font-size: 12px">今日暂无逾期或当日到期跟进计划</div>
      </div>
    </div>

    <div class="panel non-crm-zone" data-test="wb-non-crm-note">
      <div class="muted" style="font-size: 13px">通用日程与消息中心区域：日程与邀请、公告签收、站内/客户消息中心、提醒偏好与投递异常均属 B6 收口，B2 不展示假日程或伪造未读消息数字。</div>
    </div>
  </div>
</template>

<style scoped>
.identity-strip {
  display: flex;
  flex-wrap: wrap;
  gap: 18px 28px;
  align-items: center;
  font-size: 13px;
  background: #08162f;
  color: #f5faff;
}
.identity-strip .muted {
  color: #b6c8e2;
}
.extra-grid {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 14px;
}
@media (max-width: 1100px) {
  .extra-grid {
    grid-template-columns: 1fr;
  }
}
.mini-panel {
  min-height: 120px;
}
.big-num {
  font-size: 28px;
  font-weight: 700;
  color: #1553c7;
  margin: 6px 0;
}
</style>
