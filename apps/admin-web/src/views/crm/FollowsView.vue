<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import TransitionActionGroup from '@/components/b2/TransitionActionGroup.vue'
import { listRecords, crmB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { ApiClientError } from '@/lib/http'
import { filterByDue, type DueFilter } from '@/lib/b2Logic'
import { FOLLOW_METHODS, FOLLOW_OUTCOMES } from '@/lib/b2Catalog'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { formatDateTime, localInputToRfc3339, toLocalInputValue } from '@/lib/time'

const route = useRoute()
const router = useRouter()
const ctx = provideB2Context()

const follows = ref<Row[]>([])
const plans = ref<Row[]>([])
const revisions = ref<Row[]>([])
const leads = ref<Row[]>([])
const customers = ref<Row[]>([])
const loading = ref(true)
const error = ref<unknown>(null)

const dueFilter = ref<DueFilter>('all')
const stateFilter = ref('open')
const focusLead = ref(typeof route.query.lead === 'string' ? route.query.lead : '')
const focusCustomer = ref(typeof route.query.customer === 'string' ? route.query.customer : '')

// 快速跟进录入
const followForm = reactive({
  targetKind: focusCustomer.value ? 'customer' : focusLead.value ? 'lead' : 'lead',
  targetId: focusCustomer.value || focusLead.value || '',
  method: 'phone',
  outcome: '有意向',
  // 按分钟向上取整到下一整分：后端允许 [lead.created_at, now+1min]，避免秒被截断后早于刚建线索的 created_at（02_013_FOLLOW）
  happenedLocal: toLocalInputValue(new Date(Math.ceil((Date.now() + 1000) / 60_000) * 60_000)),
  body: '',
})
const followPrecheck = ref('')
const followResult = ref<Row | null>(null)
const followSaving = ref(false)

// 创建计划
const planOpen = ref(false)
const planForm = reactive({ targetKind: 'lead', targetId: '', subject: '', dueLocal: '' })
const planError = ref('')
const planSaving = ref(false)

// 计划完成/取消弹窗
const planActOpen = ref(false)
const planActTarget = ref<{ row: Row; act: string; ruleId: string; label: string; bodyKind?: string } | null>(null)
const planActReason = ref('')
const planActFollowId = ref('')

// 更正跟进
const revOpen = ref(false)
const revTarget = ref<Row | null>(null)
const revForm = reactive({ body: '', reason: '' })
const revError = ref('')

const targetOptions = computed(() => {
  if (followForm.targetKind === 'customer') return customers.value.map((c) => ({ id: str(c, 'id'), label: `${str(c, 'code')} · ${str(c, 'name')}` }))
  return leads.value.map((l) => ({ id: str(l, 'id'), label: `${str(l, 'code')} · ${str(l, 'title')}（${enumLabel(l.status)}）` }))
})

const filteredPlans = computed(() =>
  filterByDue(
    plans.value.filter((p) => {
      if (stateFilter.value && str(p, 'state') !== stateFilter.value) return false
      if (focusLead.value && str(p, 'lead_id') !== focusLead.value) return false
      if (focusCustomer.value && str(p, 'customer_id') !== focusCustomer.value) return false
      return true
    }),
    dueFilter.value,
    Date.now(),
  ).sort((a, b) => str(a, 'due_at').localeCompare(str(b, 'due_at'))),
)

const filteredFollows = computed(() =>
  follows.value
    .filter((f) => {
      if (focusLead.value && str(f, 'lead_id') !== focusLead.value) return false
      if (focusCustomer.value && str(f, 'customer_id') !== focusCustomer.value) return false
      return true
    })
    .sort((a, b) => str(b, 'happened_at').localeCompare(str(a, 'happened_at'))),
)

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    await Promise.all([
      ctx.guardedLoad('crm-follow', () => listRecords('crm-follow'), (r) => (follows.value = r), (e) => (error.value = e)),
      ctx.guardedLoad('crm-follow-plan', () => listRecords('crm-follow-plan'), (r) => (plans.value = r)),
      ctx.guardedLoad('crm-follow-revision', () => listRecords('crm-follow-revision'), (r) => (revisions.value = r)),
      ctx.guardedLoad('crm-lead', () => listRecords('crm-lead'), (r) => (leads.value = r)),
      ctx.guardedLoad('crm-customer', () => listRecords('crm-customer'), (r) => (customers.value = r)),
    ])
    if (!followForm.targetId && targetOptions.value.length) followForm.targetId = targetOptions.value[0].id
  } finally {
    loading.value = false
  }
}
onMounted(() => {
  void loadAll().then(() => {
    if (route.query.create === '1') {
      // 定位右侧快速录入
      document.querySelector('[data-test="quick-follow-panel"]')?.scrollIntoView({ behavior: 'smooth' })
    }
  })
})

async function submitFollow() {
  followPrecheck.value = ''
  followResult.value = null
  if (!followForm.targetId) {
    followPrecheck.value = '跟进必须关联线索或客户（lead_id / customer_id 至少一个）'
    return
  }
  if (!followForm.body.trim() || followForm.body.trim().length > 4000) {
    followPrecheck.value = '沟通详情 body 必填且不超过 4000 字'
    return
  }
  const happened = localInputToRfc3339(followForm.happenedLocal)
  if (!happened || Number.isNaN(Date.parse(happened))) {
    followPrecheck.value = '请填写有效的实际发生时间 happened_at'
    return
  }
  followSaving.value = true
  try {
    const body: Row = {
      ...(followForm.targetKind === 'lead' ? { lead_id: followForm.targetId } : { customer_id: followForm.targetId }),
      method: followForm.method,
      happened_at: happened,
      body: followForm.body.trim(),
      outcome: followForm.outcome,
    }
    await ctx.runAction('follow.create', () => crmB2Api.createFollow(body), {
      throwOnError: true,
      onSuccess: async (res) => {
        followResult.value = res
        ElMessage.success('跟进已登记；下方为服务端判定的 actual_attempt / is_valid / 回收时点结果（不可手工勾选冒充）')
        await loadAll()
      },
    })
  } catch (err) {
    followPrecheck.value = err instanceof Error ? err.message : String(err)
    if (err instanceof ApiClientError && err.code === '02_002_MATCH') followPrecheck.value = err.message
  } finally {
    followSaving.value = false
  }
}

function openPlan() {
  Object.assign(planForm, {
    targetKind: followForm.targetKind,
    targetId: followForm.targetId || '',
    subject: '',
    dueLocal: toLocalInputValue(new Date(Date.now() + 86_400_000)),
  })
  planError.value = ''
  planOpen.value = true
}

async function submitPlan() {
  planError.value = ''
  const due = localInputToRfc3339(planForm.dueLocal)
  if (!planForm.subject.trim()) {
    planError.value = '计划事项 subject 不能为空'
    return
  }
  if (!due || Date.parse(due) <= Date.now()) {
    planError.value = '提醒时限无效（02_014_DUE）：服务端要求 due_at 必须晚于当前业务时刻'
    return
  }
  if (!planForm.targetId) {
    planError.value = '请选择关联线索或客户'
    return
  }
  planSaving.value = true
  try {
    await ctx.runAction('plan.create', () =>
      crmB2Api.createFollowPlan({
        ...(planForm.targetKind === 'lead' ? { lead_id: planForm.targetId } : { customer_id: planForm.targetId }),
        subject: planForm.subject.trim(),
        due_at: due,
      }),
      {
        throwOnError: true,
        onSuccess: async () => {
          planOpen.value = false
          ElMessage.success('跟进计划已创建（建计划本身不算实际跟进，不更新沟通时间；已生成关联待办）')
          await loadAll()
        },
      },
    )
  } catch (err) {
    planError.value = err instanceof Error ? err.message : String(err)
  } finally {
    planSaving.value = false
  }
}

function openPlanAction(row: Row, opt: { act: string; ruleId: string; label: string; bodyKind?: string }) {
  planActTarget.value = { row, ...opt }
  planActReason.value = ''
  const candidates = follows.value.filter((f) =>
    row.lead_id ? str(f, 'lead_id') === str(row, 'lead_id') : str(f, 'customer_id') === str(row, 'customer_id'),
  )
  planActFollowId.value = opt.bodyKind === 'planComplete' && candidates.length ? str(candidates[0], 'id') : ''
  planActOpen.value = true
}

async function submitPlanAction() {
  if (!planActTarget.value) return
  const { row, act, ruleId, label, bodyKind } = planActTarget.value
  if (bodyKind === 'planComplete' && !planActFollowId.value) {
    ElMessage.warning('完成计划必须关联一条同对象的真实跟进记录（服务端 409 02_063_GUARD）')
    return
  }
  if (!planActReason.value.trim()) {
    ElMessage.warning('请填写原因说明')
    return
  }
  const body: { reason?: string; follow_id?: string } = { reason: planActReason.value.trim() }
  if (bodyKind === 'planComplete') body.follow_id = planActFollowId.value
  await ctx.runTransition(ruleId, {
  resource: 'crm-follow-plan',
  id: str(row, 'id'),
  row: row,
  send: (v: number) => crmB2Api.planAction(str(row, 'id'), act, body, v),
  onSuccess: async () => {
      planActOpen.value = false
      await loadAll()
    },
})
}

function openRevise(row: Row) {
  revTarget.value = row
  revForm.body = str(row, 'body')
  revForm.reason = ''
  revError.value = ''
  revOpen.value = true
}

async function submitRevise() {
  const target = revTarget.value
  if (!target) return
  if (!revForm.body.trim() || !revForm.reason.trim()) {
    revError.value = '更正后的内容与更正原因均不能为空'
    return
  }
  revError.value = ''
  await ctx.runAction('follow.revise', () =>
    crmB2Api.reviseFollow(str(target, 'id'), { body: revForm.body.trim(), reason: revForm.reason.trim() }, Number(target.row_version || 1)),
    {
      throwOnError: true,
      onSuccess: async () => {
        revOpen.value = false
        ElMessage.success('更正已追加到 crm_follow_revision（原记录与原始发生时间保留，不覆盖原行）')
        await loadAll()
      },
    },
  ).catch((err) => {
    revError.value = err instanceof Error ? err.message : String(err)
  })
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="跟进记录与计划" ui-code="UI-02-08" description="首次真实拨号记 first_attempt_at（未接通也算尝试并触发 new→working，但不写 first_response_at、不顺延 7 天有效沟通期）；计划完成须关联同对象跟进">
      <template #breadcrumb>员工 PC 后台 / CRM 客户管理 / 跟进记录与计划</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <ActionButton rule-id="plan.create" label="创建跟进计划" plain test-id="open-plan-btn" @click="openPlan" />
        <el-button v-if="focusLead || focusCustomer" size="small" link @click="focusLead = ''; focusCustomer = ''">清除对象筛选</el-button>
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G11', 'B2-FE-G13']" />

    <div class="follow-grid">
      <!-- 左：跟进计划 -->
      <div class="panel">
        <div class="panel-title" style="font-size: 15px">跟进计划（SM0220-1）</div>
        <div class="query-bar" style="gap: 8px">
          <el-select v-model="stateFilter" size="small" placeholder="状态" style="width: 120px">
            <el-option label="open 待办" value="open" /><el-option label="done 已完成" value="done" /><el-option label="cancelled 已取消" value="cancelled" /><el-option label="全部" value="" />
          </el-select>
          <el-select v-model="dueFilter" size="small" placeholder="到期筛选" style="width: 130px">
            <el-option label="全部" value="all" /><el-option label="今日截止" value="today" /><el-option label="逾期" value="late" /><el-option label="未来七天" value="week" />
          </el-select>
        </div>

        <div class="plan-list">
          <div v-for="p in filteredPlans" :key="str(p, 'id')" class="plan-card" data-test="follow-plan-card">
            <div class="actions-row" style="justify-content: space-between">
              <strong style="font-size: 13px">{{ p.subject }}</strong>
              <StatusPill :value="p.state" :label="enumLabel(p.state)" />
            </div>
            <div class="muted" style="font-size: 12px; margin-top: 4px">截止：{{ formatDateTime(str(p, 'due_at')) }} · 责任人 {{ str(p, 'owner_id').slice(0, 8) }}…</div>
            <div v-if="p.result_id" class="muted" style="font-size: 11px">关联结果跟进 result_id：{{ str(p, 'result_id').slice(0, 12) }}…</div>
            <div class="actions-row" style="margin-top: 8px">
              <TransitionActionGroup kind="plan" :row="p" @trigger="openPlanAction(p, $event)" />
            </div>
          </div>
        </div>
        <EmptyBlock v-if="!filteredPlans.length" description="当前筛选下暂无跟进计划（建计划不算实际跟进）" />
      </div>

      <!-- 中：沟通时间线 -->
      <div class="panel">
        <div class="panel-title" style="font-size: 15px">沟通时间线（实际跟进 {{ filteredFollows.length }} 条）</div>
        <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />
        <div v-for="f in filteredFollows" :key="str(f, 'id')" class="timeline-item" data-test="follow-timeline-item">
          <div class="actions-row">
            <strong>{{ enumLabel(f.method) }} · {{ f.outcome }}</strong>
            <el-tag size="small" :type="f.actual_attempt ? 'primary' : 'info'" effect="plain">actual_attempt={{ String(Boolean(f.actual_attempt)) }}</el-tag>
            <el-tag size="small" :type="f.is_valid ? 'success' : 'warning'">is_valid={{ String(Boolean(f.is_valid)) }}</el-tag>
            <span v-if="f.demo_id" class="muted" style="font-size: 11px">演示自动生成</span>
          </div>
          <p style="margin: 6px 0; line-height: 1.65; white-space: pre-wrap">{{ f.body }}</p>
          <div class="muted" style="font-size: 11px">
            实际发生 happened_at：{{ formatDateTime(str(f, 'happened_at')) }} · 录入 created_at：{{ formatDateTime(str(f, 'created_at')) }}
            <span v-if="str(f, 'happened_at') && str(f, 'created_at') && Date.parse(str(f, 'happened_at')) < Date.parse(str(f, 'created_at')) - 60000" class="text-danger">（补录，不顺延保护期）</span>
          </div>
          <div class="actions-row" style="margin-top: 6px">
            <ActionButton rule-id="follow.revise" label="追加更正（留痕不改原行）" link size="small" @click="openRevise(f)" />
          </div>
          <div v-for="r in revisions.filter((x) => str(x, 'follow_id') === str(f, 'id'))" :key="str(r, 'id')" class="rev-box">
            更正修订记录（operator {{ str(r, 'operator_id').slice(0, 8) }}…）：{{ r.reason }}
          </div>
        </div>
        <EmptyBlock v-if="!filteredFollows.length" description="暂无跟进记录，可在右侧「快速录入」写第一条跟进" />
      </div>

      <!-- 右：快速录入 -->
      <div class="panel" data-test="quick-follow-panel">
        <div class="panel-title" style="font-size: 15px">快速录入实际跟进（API-02-013）</div>
        <div v-if="followPrecheck" class="field-error-msg" role="alert" data-test="follow-precheck-error">{{ followPrecheck }}</div>

        <el-alert v-if="followResult" type="success" :closable="true" title="服务端判定回执" style="margin-bottom: 12px" data-test="follow-server-result" @close="followResult = null">
          <div class="mono" style="font-size: 12px">follow_id：{{ followResult.follow_id }}</div>
          <div style="font-size: 13px; margin-top: 4px">actual_attempt = <strong>{{ String(followResult.actual_attempt) }}</strong> · is_valid = <strong>{{ String(followResult.is_valid) }}</strong></div>
          <div style="font-size: 12px">回收复核时点 reclaim_at：{{ followResult.reclaim_at ? formatDateTime(str(followResult, 'reclaim_at')) : '—（未延长保护时钟）' }}</div>
          <div class="muted" style="font-size: 12px; margin-top: 4px">注意：若对象存在 first_follow 待办，服务端在首次写入 first_response_at（有效双向响应）时才办结该待办。</div>
        </el-alert>

        <el-form label-position="top" @submit.prevent="submitFollow">
          <el-form-item label="关联对象类型（线索/客户）">
            <el-radio-group v-model="followForm.targetKind" @change="followForm.targetId = ''">
              <el-radio-button value="lead">线索</el-radio-button>
              <el-radio-button value="customer">客户</el-radio-button>
            </el-radio-group>
          </el-form-item>
          <el-form-item label="选择对象（lead_id / customer_id）" required>
            <el-select v-model="followForm.targetId" filterable style="width: 100%" data-test="follow-target-select">
              <el-option v-for="t in targetOptions" :key="t.id" :value="t.id" :label="t.label" />
            </el-select>
          </el-form-item>
          <el-form-item label="跟进方式 method" required>
            <el-select v-model="followForm.method" style="width: 100%" data-test="follow-method-select">
              <el-option v-for="m in FOLLOW_METHODS" :key="m.value" :label="m.label" :value="m.value" />
            </el-select>
          </el-form-item>
          <el-form-item label="沟通结果 outcome（服务端 classify_follow 判有效性）" required>
            <el-select v-model="followForm.outcome" filterable allow-create style="width: 100%" data-test="follow-outcome-select">
              <el-option v-for="o in FOLLOW_OUTCOMES" :key="o" :label="o" :value="o" />
            </el-select>
          </el-form-item>
          <el-form-item label="实际发生时间 happened_at（补录保留原发生时间）" required>
            <el-date-picker v-model="followForm.happenedLocal" type="datetime" value-format="YYYY-MM-DDTHH:mm" style="width: 100%" />
          </el-form-item>
          <el-form-item label="沟通详情 body（≤4000 字）" required>
            <el-input v-model="followForm.body" type="textarea" :rows="4" maxlength="4000" show-word-limit data-test="follow-body-input" placeholder="记录真实沟通结果；备注/提醒/未接通不会写入 first_response_at" />
          </el-form-item>
          <p class="muted" style="font-size: 12px">界面不提供「是否有效」勾选框：is_valid 与 actual_attempt 完全由服务端按方式与结果计算并返回。</p>
          <ActionButton rule-id="follow.create" label="提交实际跟进" :loading="followSaving" test-id="submit-follow-btn" @click="submitFollow" />
        </el-form>
      </div>
    </div>

    <!-- 创建计划弹窗 -->
    <el-dialog v-model="planOpen" title="创建跟进计划（API-02-014）" width="520px">
      <div v-if="planError" class="field-error-msg" role="alert" data-test="plan-error">{{ planError }}</div>
      <el-form label-position="top" @submit.prevent="submitPlan">
        <el-form-item label="关联类型"><el-radio-group v-model="planForm.targetKind" @change="planForm.targetId = ''"><el-radio-button value="lead">线索</el-radio-button><el-radio-button value="customer">客户</el-radio-button></el-radio-group></el-form-item>
        <el-form-item label="关联对象" required>
          <el-select v-model="planForm.targetId" filterable style="width: 100%">
            <el-option v-for="t in targetOptions" :key="t.id" :value="t.id" :label="t.label" />
          </el-select>
        </el-form-item>
        <el-form-item label="计划事项 subject" required><el-input v-model="planForm.subject" maxlength="200" data-test="plan-subject" /></el-form-item>
        <el-form-item label="提醒时间 due_at（须晚于当前时刻）" required><el-date-picker v-model="planForm.dueLocal" type="datetime" value-format="YYYY-MM-DDTHH:mm" style="width: 100%" data-test="plan-due" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="planOpen = false">取消</el-button>
        <ActionButton rule-id="plan.create" label="创建计划" :loading="planSaving" test-id="submit-plan-btn" @click="submitPlan" />
      </template>
    </el-dialog>

    <!-- 计划完成/取消 -->
    <el-dialog v-model="planActOpen" :title="`跟进计划 · ${planActTarget?.label || ''}`" width="520px">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <el-form label-position="top" @submit.prevent="submitPlanAction">
        <el-form-item v-if="planActTarget?.bodyKind === 'planComplete'" label="关联同对象跟进记录 result_id（必填）" required>
          <el-select v-model="planActFollowId" filterable style="width: 100%" placeholder="选择该计划对象的实际跟进记录" data-test="plan-follow-select">
            <el-option v-for="f in follows.filter((x) => (str(planActTarget?.row, 'lead_id') ? str(x, 'lead_id') === str(planActTarget?.row, 'lead_id') : str(x, 'customer_id') === str(planActTarget?.row, 'customer_id')))" :key="str(f, 'id')" :value="str(f, 'id')" :label="`${str(f, 'outcome')} · ${formatDateTime(str(f, 'happened_at'))} · ${str(f, 'body').slice(0, 20)}`" />
          </el-select>
          <div class="muted" style="font-size: 12px">若无匹配跟进记录，请先在右侧登记一条该对象的实际跟进，再回来完成计划。</div>
        </el-form-item>
        <el-form-item label="原因说明 reason" required><el-input v-model="planActReason" type="textarea" :rows="3" maxlength="500" data-test="plan-act-reason" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="planActOpen = false">取消</el-button>
        <el-button type="primary" data-test="submit-plan-act" @click="submitPlanAction">确认</el-button>
      </template>
    </el-dialog>

    <!-- 更正弹窗 -->
    <el-dialog v-model="revOpen" title="更正跟进记录（API-02-022 追加修订）" width="540px">
      <p class="muted" style="font-size: 13px">服务端锁定原行 row_version 并将修订快照写入 crm_follow_revision，不覆盖原跟进记录；若原记录已被业务锁定将返回 422 02_022_LOCKED。</p>
      <div v-if="revError" class="field-error-msg" role="alert">{{ revError }}</div>
      <el-form label-position="top">
        <el-form-item label="更正后的沟通详情 body" required><el-input v-model="revForm.body" type="textarea" :rows="4" maxlength="4000" /></el-form-item>
        <el-form-item label="更正原因 reason" required><el-input v-model="revForm.reason" type="textarea" :rows="2" maxlength="500" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="revOpen = false">取消</el-button>
        <ActionButton rule-id="follow.revise" label="提交追加更正" @click="submitRevise" />
      </template>
    </el-dialog>
  </div>
</template>

<style scoped>
.follow-grid {
  display: grid;
  grid-template-columns: 320px minmax(0, 1fr) 380px;
  gap: 14px;
  align-items: start;
}
@media (max-width: 1360px) {
  .follow-grid {
    grid-template-columns: 300px minmax(0, 1fr);
  }
}
@media (max-width: 960px) {
  .follow-grid {
    grid-template-columns: 1fr;
  }
}
.plan-list {
  max-height: 640px;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.plan-card {
  border: 1px solid var(--color-border);
  border-radius: 8px;
  padding: 10px 12px;
  background: #fbfcff;
}
.timeline-item {
  border-bottom: 1px solid #e8edf5;
  padding: 12px 0;
}
.rev-box {
  margin-top: 6px;
  padding: 6px 10px;
  background: #fff8e6;
  border-radius: 4px;
  font-size: 12px;
}
</style>
