<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useSessionStore } from '@/stores/session'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import { listRecords, crmB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { demoTransitionActions, canRescheduleDemo } from '@/lib/b2Logic'
import type { TransitionOption } from '@/lib/b2Logic'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { formatDateTime, localInputToRfc3339, parseServerTime, toLocalInputValue, todayInBusinessTz } from '@/lib/time'

const session = useSessionStore()
const ctx = provideB2Context()
const demos = ref<Row[]>([])
const participants = ref<Row[]>([])
const products = ref<Row[]>([])
const opportunities = ref<Row[]>([])
const employees = ref<Row[]>([])
const customerContacts = ref<Row[]>([])
const contacts = ref<Row[]>([])
const loading = ref(true)
const viewMode = ref<'day' | 'week' | 'month'>('week')
const stateFilter = ref('')
const onlyToday = ref(typeof window !== 'undefined' && new URLSearchParams(window.location.search).get('due') === 'today')

const now = new Date()
const todayStr = todayInBusinessTz(now)
const rangeLabel = computed(() => {
  if (onlyToday.value) return `仅看今日（${todayStr}，业务时区 Asia/Shanghai）`
  if (viewMode.value === 'day') return `今日视图（${todayStr}）`
  if (viewMode.value === 'week') return '本周及近期视图（全部可见日程）'
  return '月视图汇总（全部可见日程，按日期排序）'
})

const filtered = computed(() => {
  const base = demos.value
    .filter((d) => !stateFilter.value || str(d, 'state') === stateFilter.value)
    .slice()
    .sort((a, b) => str(a, 'begin_at').localeCompare(str(b, 'begin_at')))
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
    ctx.guardedLoad('crm-opportunity', () => listRecords('crm-opportunity'), (r) => (opportunities.value = r)),
    ctx.guardedLoad('org-employee', () => listRecords('org-employee'), (r) => (employees.value = r)),
    ctx.guardedLoad('crm-customer-contact', () => listRecords('crm-customer-contact'), (r) => (customerContacts.value = r)),
    ctx.guardedLoad('crm-contact', () => listRecords('crm-contact'), (r) => (contacts.value = r)),
  ])
  loading.value = false
}
onMounted(loadAll)

// ---------------- 预约演示（API-02-017） ----------------

const createOpen = ref(false)
const createSaving = ref(false)
const createError = ref('')
const createForm = reactive({
  opportunity_id: '',
  product_id: '',
  presenter_id: '',
  beginLocal: '',
  endLocal: '',
  attendees: [] as string[],
})

const attendeeOptions = computed(() => {
  const opp = opportunities.value.find((o) => str(o, 'id') === createForm.opportunity_id)
  if (!opp) return []
  const custId = str(opp, 'customer_id')
  const ids = Array.from(new Set(customerContacts.value.filter((r) => str(r, 'customer_id') === custId).map((r) => str(r, 'contact_id')).filter(Boolean)))
  return ids.map((cid) => ({
    id: cid,
    label: str(contacts.value.find((c) => str(c, 'id') === cid) || {}, 'name') || cid,
  }))
})

function openCreateDemo() {
  const base = new Date(Date.now() + 2 * 3600_000)
  base.setMinutes(0, 0, 0)
  Object.assign(createForm, {
    opportunity_id: str(opportunities.value[0], 'id'),
    product_id: str(products.value[0], 'id'),
    presenter_id: str(session.me, 'employee_id') || str(employees.value[0], 'id'),
    beginLocal: toLocalInputValue(base),
    endLocal: toLocalInputValue(new Date(base.getTime() + 3600_000)),
    attendees: [],
  })
  createError.value = ''
  createOpen.value = true
}

async function submitCreateDemo() {
  createError.value = ''
  const begin = localInputToRfc3339(createForm.beginLocal)
  const end = localInputToRfc3339(createForm.endLocal)
  if (!createForm.opportunity_id || !createForm.product_id || !createForm.presenter_id) {
    createError.value = '商机、演示产品与演示人均为必选'
    return
  }
  if (!begin || !end || Date.parse(end) <= Date.parse(begin)) {
    createError.value = '结束时间 end_at 必须晚于开始时间 begin_at'
    return
  }
  createSaving.value = true
  try {
    await ctx.runAction('demo.create', () =>
      crmB2Api.createDemo({
        opportunity_id: createForm.opportunity_id,
        product_id: createForm.product_id,
        presenter_id: createForm.presenter_id,
        begin_at: begin,
        end_at: end,
        attendees: createForm.attendees,
      }), {
        throwOnError: true,
        onSuccess: async (res) => {
          createOpen.value = false
          ElMessage.success(`演示预约已创建（demo_id=${str(res, 'demo_id')}，初态 pending 待确认；预约成功 ≠ 已确认场次或开通试用）`)
          await loadAll()
        },
      })
  } catch (err) {
    createError.value = err instanceof Error ? err.message : String(err)
  } finally {
    createSaving.value = false
  }
}

// ---------------- 改期（API-02-024）与状态动作（SM0227-1） ----------------

const rsOpen = ref(false)
const rsRow = ref<Row | null>(null)
const rsSaving = ref(false)
const rsError = ref('')
const rsForm = reactive({ beginsLocal: '', endsLocal: '', reason: '' })

function openReschedule(row: Row) {
  const b = parseServerTime(str(row, 'begin_at')) || new Date()
  rsRow.value = row
  Object.assign(rsForm, {
    beginsLocal: toLocalInputValue(new Date(b.getTime() + 86_400_000)),
    endsLocal: toLocalInputValue(new Date(b.getTime() + 86_400_000 + 3600_000)),
    reason: '客户时间调整，改期至次日同一时段（原场次置 moved 并建立 prior_id 链新场次）',
  })
  rsError.value = ''
  rsOpen.value = true
}

async function submitReschedule() {
  rsError.value = ''
  const row = rsRow.value
  if (!row) return
  const begins = localInputToRfc3339(rsForm.beginsLocal)
  const ends = localInputToRfc3339(rsForm.endsLocal)
  if (!begins || !ends || Date.parse(ends) <= Date.parse(begins)) {
    rsError.value = '新结束时间必须晚于新开始时间'
    return
  }
  if (!rsForm.reason.trim() || rsForm.reason.trim().length > 300) {
    rsError.value = '改期原因必填且不超过 300 字'
    return
  }
  const id = str(row, 'id')
  rsSaving.value = true
  try {
    await ctx.runAction('demo.reschedule', async () => {
      const freshRows = await listRecords('crm-demo')
      const fresh = freshRows.find((x) => str(x, 'id') === id)
      return crmB2Api.rescheduleDemo(id, { begins_at: begins, ends_at: ends, reason: rsForm.reason.trim() }, Number(fresh?.row_version || row.row_version || 1))
    }, {
      throwOnError: true,
      onSuccess: async (res) => {
        rsOpen.value = false
        ElMessage.success(`改期成功：原场次已置 moved，新场次 demo_id=${str(res, 'demo_id')}（state=pending，prior_id 指向原场次）`)
        await loadAll()
      },
    })
  } catch (err) {
    rsError.value = err instanceof Error ? err.message : String(err)
  } finally {
    rsSaving.value = false
  }
}

const actOpen = ref(false)
const actTarget = ref<{ row: Row; opt: TransitionOption } | null>(null)
const actReason = ref('')
const actConclusion = ref('')
const actSaving = ref(false)

function startDemoAction(row: Row, opt: TransitionOption) {
  actTarget.value = { row, opt }
  actReason.value = opt.reasonDefault
  actConclusion.value = ''
  actOpen.value = true
}

async function submitDemoAction() {
  if (!actTarget.value || !actReason.value.trim()) return
  const { row, opt } = actTarget.value
  actSaving.value = true
  try {
    await ctx.runAction(opt.ruleId, () => crmB2Api.demoAction(str(row, 'id'), opt.act, actReason.value.trim(), Number(row.row_version || 1), actConclusion.value.trim() || undefined), {
      successText: `${opt.label}成功`,
      onSuccess: async () => {
        actOpen.value = false
        await loadAll()
      },
    })
  } finally {
    actSaving.value = false
  }
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="产品演示日程" ui-code="UI-02-11" description="预约（API-02-017）、改期链（API-02-024）与 SM0227-1 确认/开始/完成/缺席/取消已接真实接口；预约成功 ≠ 已确认场次或开通试用" >
      <template #breadcrumb>员工 PC 后台 / CRM 客户管理 / 产品演示日程</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新日程</el-button>
        <ActionButton rule-id="demo.create" label="预约演示" type="primary" test-id="open-demo-create-btn" @click="openCreateDemo" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G09']" />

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
        title="真实排期与冲突/口径说明"
        description="服务端校验演示人时间冲突（重叠且非 cancelled/absent/moved 场次返回 409 02_017_CONFLICT）与参与联系人须属于该客户（02_017_ATTENDEE）。改期将原场次置 moved 并新建 prior_id 指向原场次的 pending 新场次、复制参与人。完成演示（running→completed）将在同一事务自动生成一条有效跟进 crm_follow（method=demo、以 demo_id 唯一去重，conclusion 写入正文与反馈），确认/改期/缺席/取消不生成跟进。"
        style="margin-bottom: 12px"
      />

      <el-table v-if="filtered.length || loading" :data="filtered" v-loading="loading" row-key="id" border data-test="demos-table">
        <el-table-column label="开始时间" width="160"><template #default="{ row }">{{ formatDateTime(str(row, 'begin_at')) }}</template></el-table-column>
        <el-table-column label="结束时间" width="160"><template #default="{ row }">{{ formatDateTime(str(row, 'end_at')) }}</template></el-table-column>
        <el-table-column label="状态（7 态）" width="110"><template #default="{ row }"><StatusPill :value="row.state" :label="enumLabel(row.state)" /></template></el-table-column>
        <el-table-column label="演示产品" min-width="130"><template #default="{ row }">{{ productLabel(row.product_id) }}</template></el-table-column>
        <el-table-column label="改期链 prior_id / 场次号" min-width="175">
          <template #default="{ row }">
            <div class="mono muted" style="font-size: 11px">{{ str(row, 'id').slice(0, 8) }}…</div>
            <el-tag v-if="row.prior_id" size="small" type="warning">由场次 {{ str(row, 'prior_id').slice(0, 8) }}… 改期重建</el-tag>
            <span v-else class="muted">原始场次</span>
          </template>
        </el-table-column>
        <el-table-column label="参与人 / 反馈" min-width="200">
          <template #default="{ row }">
            <div>参与人数：{{ participants.filter((p) => str(p, 'demo_id') === str(row, 'id')).length }} 人</div>
            <div class="muted" style="font-size: 12px">{{ row.feedback ? `反馈：${row.feedback}` : '未记录反馈' }}</div>
          </template>
        </el-table-column>
        <el-table-column label="操作（SM0227-1 / 改期）" min-width="380" fixed="right">
          <template #default="{ row }">
            <div class="actions-row" style="gap: 4px" :data-test="`demo-row-ops-${row.id}`">
              <template v-for="opt in demoTransitionActions(row)" :key="opt.act">
                <ActionButton :rule-id="opt.ruleId" :label="opt.label" size="small" :danger="opt.danger" plain :test-id="`demo-act-${opt.act}-${row.id}`" @click="startDemoAction(row, opt)" />
              </template>
              <ActionButton
                rule-id="demo.reschedule"
                label="改期"
                size="small"
                link
                :disabled-reason="!canRescheduleDemo(row) ? `当前状态 ${str(row, 'state')} 不可改期（仅 pending/booked 可改期）` : ''"
                :test-id="`demo-reschedule-${row.id}`"
                @click="openReschedule(row)"
              />
            </div>
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock v-else description="当前日期/筛选下暂无演示安排（今日无演示显示「今日暂无演示安排」，可点击右上角「预约演示」新建）" />
    </div>

    <div class="panel">
      <div class="panel-title">状态机与待办联动口径说明（SM0227-1 / 模块 13）</div>
      <ul style="font-size: 13px; line-height: 1.9; color: #33425E; margin: 0; padding-left: 20px">
        <li><strong>pending → booked（A01）</strong>：销售确认日程可用并发送提醒；pending 状态仅代表已提交预约。</li>
        <li><strong>booked → running（A02）→ completed（A03）</strong>：演示员开始与完成；服务端在事务内将 conclusion 写入 feedback 并置 completed，同时自动生成一条有效跟进 crm_follow（method=demo、demo_id 唯一去重，响应回传 follow_id），仅完成计入有效跟进。</li>
        <li><strong>改期（moved）</strong>：仅 pending/booked 可改期；原场次进入 moved 并新建 id 不同、state=pending、prior_id 指向原场次的下一场；旧场次不可再点开始/取消。</li>
        <li><strong>取消（a05/a06）/ 缺席（a04）/ 改期（moved）</strong>均不计入完成演示次数。</li>
      </ul>
    </div>

    <!-- 预约演示弹窗 -->
    <el-dialog v-model="createOpen" title="预约产品演示（API-02-017，POST /staff/demos）" width="660px" style="max-width: calc(100vw - 32px)" data-test="demo-create-dialog">
      <div v-if="createError" class="field-error-msg" role="alert" data-test="demo-create-error">{{ createError }}</div>
      <el-form label-position="top" @submit.prevent="submitCreateDemo">
        <el-form-item label="关联商机 opportunity_id" required>
          <el-select v-model="createForm.opportunity_id" filterable style="width: 100%" data-test="demo-opp-select">
            <el-option v-for="o in opportunities.filter((x) => str(x, 'state') !== 'lost')" :key="str(o, 'id')" :value="str(o, 'id')" :label="`${str(o, 'name') || str(o, 'code')}（${str(o, 'id').slice(0, 8)}…）`" />
          </el-select>
        </el-form-item>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="演示产品 product_id（active 产品）" required>
            <el-select v-model="createForm.product_id" filterable style="width: 100%" data-test="demo-product-select">
              <el-option v-for="p in products.filter((x) => x.active !== false)" :key="str(p, 'id')" :value="str(p, 'id')" :label="str(p, 'name')" />
            </el-select>
          </el-form-item>
          <el-form-item label="演示人 presenter_id（在职员工）" required>
            <el-select v-model="createForm.presenter_id" filterable style="width: 100%" data-test="demo-presenter-select">
              <el-option v-for="e in employees.filter((x) => ['active', 'leave'].includes(str(x, 'state')))" :key="str(e, 'id')" :value="str(e, 'id')" :label="`${str(e, 'name')}（${str(e, 'staff_no')}）`" />
            </el-select>
          </el-form-item>
        </div>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="开始时间 begin_at" required><el-date-picker v-model="createForm.beginLocal" type="datetime" value-format="YYYY-MM-DDTHH:mm" style="width: 100%" data-test="demo-begin-input" /></el-form-item>
          <el-form-item label="结束时间 end_at" required><el-date-picker v-model="createForm.endLocal" type="datetime" value-format="YYYY-MM-DDTHH:mm" style="width: 100%" data-test="demo-end-input" /></el-form-item>
        </div>
        <el-form-item label="客户方参与联系人 attendees（须属于所选商机的客户，可多选）">
          <el-select v-model="createForm.attendees" multiple filterable style="width: 100%" placeholder="选择该客户下已登记的联系人（可空数组）" data-test="demo-attendees-select">
            <el-option v-for="a in attendeeOptions" :key="a.id" :value="a.id" :label="a.label" />
          </el-select>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="createOpen = false">取消</el-button>
        <ActionButton rule-id="demo.create" label="提交演示预约" :loading="createSaving" test-id="submit-demo-create" @click="submitCreateDemo" />
      </template>
    </el-dialog>

    <!-- 改期弹窗 -->
    <el-dialog v-model="rsOpen" title="演示改期（API-02-024，原场次置 moved）" width="540px" data-test="demo-reschedule-dialog">
      <div v-if="rsError" class="field-error-msg" role="alert" data-test="demo-reschedule-error">{{ rsError }}</div>
      <el-form label-position="top" @submit.prevent="submitReschedule">
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="新开始时间 begins_at" required><el-date-picker v-model="rsForm.beginsLocal" type="datetime" value-format="YYYY-MM-DDTHH:mm" style="width: 100%" data-test="demo-rs-begin" /></el-form-item>
          <el-form-item label="新结束时间 ends_at" required><el-date-picker v-model="rsForm.endsLocal" type="datetime" value-format="YYYY-MM-DDTHH:mm" style="width: 100%" data-test="demo-rs-end" /></el-form-item>
        </div>
        <el-form-item label="改期原因 reason（≤300 字）" required><el-input v-model="rsForm.reason" type="textarea" :rows="3" maxlength="300" data-test="demo-rs-reason" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="rsOpen = false">取消</el-button>
        <ActionButton rule-id="demo.reschedule" label="确认改期并生成新场次" :loading="rsSaving" test-id="submit-demo-reschedule" @click="submitReschedule" />
      </template>
    </el-dialog>

    <!-- 演示动作弹窗 -->
    <el-dialog v-model="actOpen" :title="`演示${actTarget?.opt.label || ''}（${actTarget?.opt.act || ''}）`" width="520px" data-test="demo-action-dialog">
      <el-form label-position="top" @submit.prevent="submitDemoAction">
        <el-form-item label="操作原因 reason（1~500 字）" required><el-input v-model="actReason" type="textarea" :rows="2" maxlength="500" data-test="demo-act-reason" /></el-form-item>
        <el-form-item label="演示反馈 conclusion（写入 feedback，并在完成时作为自动生成的有效跟进正文，建议填写）">
          <el-input v-model="actConclusion" type="textarea" :rows="3" placeholder="如：客户确认 CRM 核心流程满足需求，后续推进商务条款（不自动写合同/回款）" data-test="demo-conclusion-input" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="actOpen = false">取消</el-button>
        <el-button type="primary" :loading="actSaving" :disabled="!actReason.trim()" data-test="submit-demo-act" @click="submitDemoAction">确认提交</el-button>
      </template>
    </el-dialog>
  </div>
</template>
