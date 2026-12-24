<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage, ElMessageBox } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import RecordField from '@/components/b2/RecordField.vue'
import { listRecords, crmB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { ApiClientError, describeApiError } from '@/lib/http'
import { isMaskedValue } from '@/lib/mask'
import { isDecimalText } from '@/lib/decimal'
import { CUSTOMER_KINDS, OPP_KIND_OPTIONS, CONTACT_ROLES } from '@/lib/b2Catalog'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { formatDateTime } from '@/lib/time'

const route = useRoute()
const router = useRouter()
const ctx = provideB2Context()

const leads = ref<Row[]>([])
const customers = ref<Row[]>([])
const follows = ref<Row[]>([])
const products = ref<Row[]>([])
const stages = ref<Row[]>([])
const loading = ref(true)
const leadsForbidden = ref(false)

const leadId = ref(typeof route.query.lead === 'string' ? route.query.lead : '')
const mode = ref<'new' | 'existing'>('new')
const form = reactive({
  new_name: '',
  kind: 'enterprise',
  contact_id: '',
  add_contact: false,
  contact_name: '',
  phone: '',
  email: '',
  roles: ['decision_maker'] as string[],
  main_flag: true,
  create_opp: false,
  opp_name: '',
  opp_kind: 'new_purchase',
  source: '',
  stage_id: '',
  expected: '50000.00',
})
const formError = ref('')

interface StepState {
  key: 'convert' | 'contact' | 'opp'
  label: string
  status: 'wait' | 'running' | 'done' | 'skipped' | 'error'
  detail: string
}

const steps = ref<StepState[]>([
  { key: 'convert', label: '第 1 步：转化生成/关联客户', status: 'wait', detail: '尚未执行' },
  { key: 'contact', label: '第 2 步：补充联系人（可选）', status: 'wait', detail: '未启用' },
  { key: 'opp', label: '第 3 步：创建商机（可选）', status: 'wait', detail: '未启用' },
])

const running = ref(false)
const completedCustomerId = ref('')
const completedLeadStatus = ref('')
const convertScope = ref('')
let cachedConvertBody: Row | null = null
let cachedConvertVersion = 0

const selectedLead = computed(() => leads.value.find((l) => str(l, 'id') === leadId.value) || null)
const openStages = computed(() => stages.value.filter((s) => str(s, 'outcome') === 'open'))
const canConvertNow = computed(() => selectedLead.value && str(selectedLead.value, 'status') === 'valid' && !selectedLead.value.merged_to)
const hasPartialFailure = computed(() =>
  Boolean(completedCustomerId.value) && steps.value.some((s) => s.status === 'error') && steps.value[0].status === 'done',
)
const allFinished = computed(() => steps.value[0].status === 'done' && steps.value.every((s) => s.status === 'done' || s.status === 'skipped'))

const leadFollows = computed(() => follows.value.filter((f) => str(f, 'lead_id') === leadId.value))

watch(leadId, (id, old) => {
  if (old !== undefined && id !== old && completedCustomerId.value && !allFinished.value) {
    // 切换线索前由 chooseLead 显式确认，这里重置新会话状态
  }
  resetWizardForLead()
})

async function loadAll() {
  loading.value = true
  try {
    const ok = await ctx.guardedLoad('crm-lead', () => listRecords('crm-lead'), (r) => (leads.value = r))
    leadsForbidden.value = !ok
    await Promise.all([
      ctx.guardedLoad('crm-customer', () => listRecords('crm-customer'), (r) => (customers.value = r)),
      ctx.guardedLoad('crm-follow', () => listRecords('crm-follow'), (r) => (follows.value = r)),
      ctx.guardedLoad('pr-product', () => listRecords('pr-product'), (r) => (products.value = r)),
      ctx.guardedLoad('crm-stage', () => listRecords('crm-stage'), (r) => (stages.value = r)),
    ])
    if (!leadId.value) {
      const valid = leads.value.find((l) => str(l, 'status') === 'valid') || leads.value[0]
      if (valid) leadId.value = str(valid, 'id')
    }
  } finally {
    loading.value = false
  }
}

function resetWizardForLead() {
  const l = selectedLead.value
  form.new_name = l ? str(l, 'company') || str(l, 'title') : ''
  form.contact_name = l ? str(l, 'person') : ''
  form.phone = l && !isMaskedValue(l.mobile) && typeof l.mobile === 'string' ? l.mobile : ''
  form.email = l && !isMaskedValue(l.email) && typeof l.email === 'string' ? l.email : ''
  form.source = l ? str(l, 'first_source') || '线索转化' : '线索转化'
  form.opp_name = `${form.new_name || '客户'}软件采购`
  form.stage_id = openStages.value[0] ? str(openStages.value[0], 'id') : ''
  form.contact_id = ''
  completedCustomerId.value = ''
  completedLeadStatus.value = ''
  steps.value = [
    { key: 'convert', label: '第 1 步：转化生成/关联客户', status: 'wait', detail: '尚未执行' },
    { key: 'contact', label: '第 2 步：补充联系人（可选）', status: 'wait', detail: form.add_contact ? '待执行' : '未启用' },
    { key: 'opp', label: '第 3 步：创建商机（可选）', status: 'wait', detail: form.create_opp ? '待执行' : '未启用' },
  ]
  convertScope.value = `lead.convert:${leadId.value}:${crypto.randomUUID()}`
  cachedConvertBody = null
}

onMounted(async () => {
  await loadAll()
  resetWizardForLead()
})

async function trySelectOtherLead(nextId: string) {
  if (completedCustomerId.value && !allFinished.value) {
    try {
      await ElMessageBox.confirm(
        `客户已建立（customer_id=${completedCustomerId.value}），尚有未完成步骤。切换线索不会重复创建客户，可稍后从客户档案补建，确认切换？`,
        '部分完成确认',
        { type: 'warning' },
      )
      leadId.value = nextId
    } catch {
      // 保持当前选中线索：el-select 使用受控 :model-value 回调，不写回即恢复
    }
    return
  }
  leadId.value = nextId
}

function precheckWizard(): string {
  const l = selectedLead.value
  if (!l) return '请选择线索'
  if (str(l, 'status') !== 'valid' || l.merged_to) {
    return `需先在线索池完成需求核实（当前状态：${enumLabel(l.status)}），仅 status=valid 线索允许转化`
  }
  if (mode.value === 'new' && !form.new_name.trim()) return '新建客户名称不能为空'
  if (mode.value === 'existing' && !selectedCustomerValid()) return '请选择要关联的已有客户'
  if (form.add_contact) {
    if (!form.contact_name.trim()) return '已勾选补充联系人，姓名不能为空'
    const p = form.phone.trim()
    const e = form.email.trim()
    if (!p && !e) return '补充联系人至少填写一个非掩码手机或邮箱（若原联系方式已掩码，请输入明文或取消勾选）'
  }
  if (form.create_opp) {
    if (!form.opp_name.trim()) return '商机名称不能为空'
    if (!form.stage_id) return '当前无可用初始阶段（crm_stage outcome=open）——请先在数据库迁移种子或 SQL 夹具中准备启用流程阶段'
    if (!isDecimalText(form.expected) || Number(form.expected) < 0) return '预计金额 expected 须为非负十进制字符串'
  }
  return ''
}

function selectedCustomerValid(): boolean {
  return customers.value.some((c) => str(c, 'id') === form.contact_id) || Boolean(customExistingCustomerId.value.trim())
}

const customExistingCustomerId = ref('')
const effectiveCustomerIdInput = computed(() => form.contact_id || customExistingCustomerId.value.trim())

function buildStep1Body(): Row {
  if (mode.value === 'existing') {
    const body: Row = { customer_id: effectiveCustomerIdInput.value }
    return body
  }
  return { new_name: form.new_name.trim(), kind: form.kind }
}

async function runWizard(retryOnlyUnfinished = false) {
  formError.value = ''
  if (running.value) return
  const l = selectedLead.value
  if (!l) return

  if (!completedCustomerId.value) {
    const errMsg = precheckWizard()
    if (errMsg) {
      formError.value = errMsg
      return
    }
  }
  running.value = true
  try {
    // 第 1 步：转化（幂等键与原参数在网络未知结果重试时保持不变）
    if (steps.value[0].status !== 'done') {
      steps.value[0].status = 'running'
      steps.value[0].detail = '正在提交转化请求（锁定幂等键与 If-Match）…'
      if (!cachedConvertBody) {
        cachedConvertBody = buildStep1Body()
        cachedConvertVersion = Number(l.row_version || 1)
      }
      try {
        const res = await ctx.runAction(
          'lead.convert',
          () => crmB2Api.convertLead(str(l, 'id'), cachedConvertBody!, cachedConvertVersion, convertScope.value),
          { silent: true, throwOnError: true },
        )
        const cid = String(res?.customer_id || '')
        if (!cid) throw new Error('转化响应缺少 customer_id')
        completedCustomerId.value = cid
        steps.value[0].status = 'done'
        steps.value[0].detail = `成功，customer_id=${cid}`
      } catch (err) {
        if (err instanceof ApiClientError && err.status === 409 && (err.code === '02_006_CONVERSION' || err.message.includes('转化'))) {
          // 409 已转化：查 crm-conversion 定位原结果，绝不重复创建
          try {
            const convs = await listRecords('crm-conversion')
            const found = convs.find((c) => str(c, 'lead_id') === str(l, 'id'))
            if (found && found.customer_id) {
              completedCustomerId.value = str(found, 'customer_id')
              steps.value[0].status = 'done'
              steps.value[0].detail = `该线索已转化（409 02_006_CONVERSION），已定位原转化记录 customer_id=${completedCustomerId.value}`
            } else {
              throw err
            }
          } catch {
            steps.value[0].status = 'error'
            steps.value[0].detail = '服务端返回已转化/状态冲突，当前账号未能读取 crm-conversion 原记录。请点击「只读核实原单」查看线索 customer 归属，不要重复新建客户。'
            return
          }
        } else {
          steps.value[0].status = 'error'
          steps.value[0].detail = `结果未确认或失败：${describeApiError(err)}。若为网络/503，请点击「核实重试未完成步骤」——将沿用同一幂等键与原参数重放（不会重复建档）。`
          return
        }
      }
    }

    if (completedCustomerId.value) {
      // 第 2 步：可选补联系人（仅未完成的执行）
      if (steps.value[1].status !== 'done' && steps.value[1].status !== 'skipped') {
        if (!form.add_contact) {
          steps.value[1].status = 'skipped'
          steps.value[1].detail = '未勾选补建联系人，已跳过'
        } else {
          steps.value[1].status = 'running'
          try {
            const methods: Array<{ kind: string; value: string }> = []
            if (form.phone.trim() && !isMaskedValue(form.phone)) methods.push({ kind: 'mobile', value: form.phone.trim() })
            if (form.email.trim() && !isMaskedValue(form.email)) methods.push({ kind: 'email', value: form.email.trim() })
            const body: Row = {
              name: form.contact_name.trim(),
              methods,
              roles: form.roles.length ? form.roles : ['other'],
              main_flag: form.main_flag,
            }
            const res = await ctx.runAction('customer.addContact', () => crmB2Api.addContact(completedCustomerId.value, body, 1), {
              silent: true,
              throwOnError: true,
            })
            steps.value[1].status = 'done'
            steps.value[1].detail = `联系人已登记：contact_id=${String(res?.contact_id || '')}`
          } catch (err) {
            steps.value[1].status = 'error'
            steps.value[1].detail = `客户已转化成功，补充联系人失败：${describeApiError(err)}（可在客户详情稍后补建，切勿重跑转化）`
          }
        }
      }

      // 第 3 步：可选建商机
      if (steps.value[2].status !== 'done' && steps.value[2].status !== 'skipped') {
        if (!form.create_opp) {
          steps.value[2].status = 'skipped'
          steps.value[2].detail = '未勾选同时创建商机，已跳过'
        } else if (steps.value[1].status === 'done' || steps.value[1].status === 'skipped') {
          steps.value[2].status = 'running'
          try {
            const body: Row = {
              customer_id: completedCustomerId.value,
              name: form.opp_name.trim(),
              kind: form.opp_kind,
              source: form.source.trim() || '线索转化',
              stage_id: form.stage_id,
              expected: form.expected.trim(),
            }
            const res = await ctx.runAction('opp.create', () => crmB2Api.createOpportunity(body), { silent: true, throwOnError: true })
            steps.value[2].status = 'done'
            steps.value[2].detail = `商机已创建：opportunity_id=${String(res?.opportunity_id || '')}`
          } catch (err) {
            steps.value[2].status = 'error'
            steps.value[2].detail = `客户已转化成功，创建商机失败：${describeApiError(err)}（仅重试本步骤，不重复建客户）`
          }
        }
      }

      await loadAll().catch(() => undefined)
      const freshLead = leads.value.find((x) => str(x, 'id') === leadId.value)
      completedLeadStatus.value = freshLead ? str(freshLead, 'status') : 'converted'
    }
  } finally {
    running.value = false
  }
}

function stepTagType(s: StepState['status']) {
  if (s === 'done') return 'success'
  if (s === 'error') return 'danger'
  if (s === 'running') return 'warning'
  return 'info'
}
</script>

<template>
  <div class="page-wrap" v-loading="loading">
    <PageHeader title="线索转化向导" ui-code="UI-02-04" description="仅 status=valid 线索可一次转化；采用「转化 → 补联系人 → 按需建商机」分步幂等编排（P0-4 方案 A），部分失败只重试未完成步骤">
      <template #breadcrumb>员工 PC 后台 / CRM 客户管理 / 线索转化向导</template>
      <template #actions>
        <el-button @click="router.push('/crm/leads')">返回线索池</el-button>
        <el-button :loading="loading" @click="loadAll">刷新数据</el-button>
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G09', 'B2-FE-G12', 'B2-FE-G13', 'B2-FE-G21']" />

    <div class="conv-layout">
      <!-- 左：线索只读摘要 -->
      <div class="panel">
        <div class="panel-title" style="font-size: 16px">待转化线索（左侧摘要只读）</div>
        <el-select
          :model-value="leadId"
          filterable
          style="width: 100%; margin-bottom: 14px"
          placeholder="选择当前数据范围内可见线索"
          data-test="convert-lead-select"
          @change="(v: string) => trySelectOtherLead(v)"
        >
          <el-option v-for="l in leads" :key="str(l, 'id')" :value="str(l, 'id')" :label="`${str(l, 'code')} · ${str(l, 'title')}（${enumLabel(l.status)}）`" />
        </el-select>

        <template v-if="selectedLead">
          <div class="actions-row" style="margin-bottom: 10px">
            <StatusPill :value="selectedLead.status" :label="enumLabel(selectedLead.status)" />
            <StatusPill :value="selectedLead.assignment" :label="enumLabel(selectedLead.assignment)" />
          </div>
          <el-descriptions :column="1" size="small" border>
            <el-descriptions-item label="标题">{{ selectedLead.title }}</el-descriptions-item>
            <el-descriptions-item label="企业">{{ selectedLead.company || '—' }}</el-descriptions-item>
            <el-descriptions-item label="联系人">{{ selectedLead.person || '—' }}</el-descriptions-item>
            <el-descriptions-item label="手机"><RecordField field="mobile" :value="selectedLead.mobile" /></el-descriptions-item>
            <el-descriptions-item label="邮箱"><RecordField field="email" :value="selectedLead.email" /></el-descriptions-item>
            <el-descriptions-item label="首次来源">{{ selectedLead.first_source }}（永久保留）</el-descriptions-item>
            <el-descriptions-item label="负责人">{{ selectedLead.owner_id || '未分配' }}</el-descriptions-item>
          </el-descriptions>
          <p v-if="isMaskedValue(selectedLead.mobile)" class="muted" style="font-size: 12px; margin-top: 6px">注：原手机为字段权限掩码，右侧新联系人电话输入框不会把掩码回填提交。</p>

          <el-divider content-position="left">咨询与跟进历史（{{ leadFollows.length }}）</el-divider>
          <div style="max-height: 300px; overflow: auto">
            <div v-for="f in leadFollows" :key="str(f, 'id')" style="padding: 8px 0; border-bottom: 1px solid #eef2f7; font-size: 12px">
              <strong>{{ f.outcome }}</strong> · {{ formatDateTime(str(f, 'happened_at')) }}
              <div style="margin-top: 4px">{{ f.body }}</div>
            </div>
            <div v-if="!leadFollows.length" class="muted" style="font-size: 12px">暂无跟进记录</div>
          </div>
        </template>
      </div>

      <!-- 右：转化配置与分步执行 -->
      <div class="panel">
        <div class="panel-title">客户匹配与确认（新建 / 关联已有互斥）</div>

        <el-alert v-if="!canConvertNow" type="warning" :closable="false" show-icon title="当前线索不可转化" :description="`前置要求 status=valid（当前：${selectedLead ? enumLabel(selectedLead.status) : '未选择'}）。请先在「线索池及建档」完成首次跟进并核实为有效，转化按钮已禁用。`" style="margin-bottom: 14px" data-test="convert-not-valid-alert" />

        <el-form label-position="top" :disabled="running || Boolean(completedCustomerId)" @submit.prevent="runWizard(false)">
          <el-form-item label="转化目标方式">
            <el-radio-group v-model="mode" data-test="convert-mode">
              <el-radio-button value="new">新建客户档案</el-radio-button>
              <el-radio-button value="existing">关联已有客户</el-radio-button>
            </el-radio-group>
          </el-form-item>

          <template v-if="mode === 'new'">
            <div style="display: grid; grid-template-columns: 2fr 1fr; gap: 12px">
              <el-form-item label="新客户名称 new_name（必填）" required><el-input v-model="form.new_name" maxlength="180" data-test="convert-new-name" /></el-form-item>
              <el-form-item label="客户类型 kind" required>
                <el-select v-model="form.kind" style="width: 100%"><el-option v-for="k in CUSTOMER_KINDS" :key="k.value" :label="k.label" :value="k.value" /></el-select>
              </el-form-item>
            </div>
            <el-form-item label="统一社会信用代码 credit_code（契约缺口禁用展示）">
              <el-input disabled placeholder="ConvertLead 与 PatchCustomer DTO 均无 credit_code 入参（B2-FE-G12），已禁用不静默丢弃" />
            </el-form-item>
          </template>

          <template v-else>
            <el-alert type="info" :closable="false" show-icon title="关联已有客户保留原客户负责人" description="服务端不自动把客户负责人改为线索负责人；首跟/回收时钟按原归属规则处理。" style="margin-bottom: 12px" />
            <el-form-item label="选择可见已有客户（或输入客户 UUID）" required>
              <el-select v-model="form.contact_id" filterable clearable style="width: 100%" data-test="convert-existing-customer">
                <el-option v-for="c in customers" :key="str(c, 'id')" :value="str(c, 'id')" :label="`${str(c, 'code')} · ${str(c, 'name')}（${enumLabel(c.lifecycle)}）`" />
              </el-select>
            </el-form-item>
            <el-form-item label="已有客户 customer_id UUID（客户列表受范围限制时输入）">
              <el-input v-model="customExistingCustomerId" class="mono" placeholder="可选：直接填入已核实的 customer_id" />
            </el-form-item>
          </template>

          <el-divider content-position="left">可选第 2 步：补充企业联系人</el-divider>
          <el-checkbox v-model="form.add_contact" data-test="convert-add-contact">转化后登记/关联联系人（API-02-009，同事务切换主联系人）</el-checkbox>
          <div v-if="form.add_contact" style="display: grid; grid-template-columns: 1fr 1fr; gap: 10px; margin-top: 10px">
            <el-form-item label="姓名"><el-input v-model="form.contact_name" /></el-form-item>
            <el-form-item label="手机（明文非掩码）"><el-input v-model="form.phone" placeholder="原号码掩码时请手动输入新号码" /></el-form-item>
            <el-form-item label="邮箱"><el-input v-model="form.email" /></el-form-item>
            <el-form-item label="角色 roles"><el-select v-model="form.roles" multiple style="width: 100%"><el-option v-for="r in CONTACT_ROLES" :key="r.value" :label="r.label" :value="r.value" /></el-select></el-form-item>
          </div>

          <el-divider content-position="left">可选第 3 步：同时创建商机（API-02-015）</el-divider>
          <el-checkbox v-model="form.create_opp" data-test="convert-create-opp">转化完成后为该客户创建商机（独立幂等步骤，失败不重复建客户）</el-checkbox>
          <div v-if="form.create_opp" style="margin-top: 10px">
            <div style="display: grid; grid-template-columns: 2fr 1fr 1fr; gap: 10px">
              <el-form-item label="商机名称"><el-input v-model="form.opp_name" /></el-form-item>
              <el-form-item label="类型 kind"><el-select v-model="form.opp_kind" style="width: 100%"><el-option v-for="k in OPP_KIND_OPTIONS" :key="k.value" :label="k.label" :value="k.value" /></el-select></el-form-item>
              <el-form-item label="预计金额 expected（十进制字符串）"><el-input v-model="form.expected" class="mono" data-test="convert-expected" /></el-form-item>
            </div>
            <el-form-item label="初始销售阶段 stage_id（须 outcome=open 阶段）">
              <el-select v-if="openStages.length" v-model="form.stage_id" filterable style="width: 100%" placeholder="需已有启用阶段数据">
                <el-option v-for="s in openStages" :key="str(s, 'id')" :value="str(s, 'id')" :label="`${s.name}（概率 ${s.probability}）`" />
              </el-select>
              <template v-else>
                <el-input v-model="form.stage_id" class="mono" data-test="convert-stage-id-input" placeholder="阶段字典列表对当前数据范围未返回（B2-FE-G21），输入 stage_id UUID" />
                <div class="muted" style="font-size: 12px">缺口提示：crm_stage 对 self_and_collab 返回空列表；填入的 stage_id 将由服务端校验是否启用且 outcome=open。</div>
              </template>
            </el-form-item>
          </div>
        </el-form>

        <div v-if="formError" class="field-error-msg" style="font-weight: 600; margin: 10px 0" role="alert" data-test="convert-precheck-error">{{ formError }}</div>

        <!-- 分步进度面板 -->
        <div class="step-tracker" data-test="convert-step-tracker">
          <div v-for="(s, idx) in steps" :key="s.key" class="step-row" :data-step-status="s.status">
            <span class="step-index">{{ s.status === 'done' ? '✓' : s.status === 'error' ? '✗' : idx + 1 }}</span>
            <div style="flex: 1">
              <div class="actions-row" style="justify-content: space-between">
                <strong>{{ s.label }}</strong>
                <el-tag size="small" :type="stepTagType(s.status)">{{ s.status }}</el-tag>
              </div>
              <div class="muted" style="font-size: 12px; margin-top: 2px">{{ s.detail }}</div>
            </div>
          </div>
        </div>

        <!-- 结果与部分失败恢复 -->
        <el-alert v-if="hasPartialFailure" type="warning" :closable="false" show-icon title="转化已完成，后续事项待补" description="第 1 步客户转化已成功且 customer_id 已固定，关闭或重试绝不会重复创建客户。请仅重试下方标记失败的未完成步骤。" style="margin: 12px 0" data-test="convert-partial-warning" />
        <el-result v-if="allFinished && completedCustomerId" icon="success" title="线索转化完成" :sub-title="`客户 customer_id=${completedCustomerId}；回读原线索状态=${enumLabel(completedLeadStatus || 'converted')}。原线索、首次来源与全部历史跟进永久保留可追溯。`" data-test="convert-success-result">
          <template #extra>
            <el-button type="primary" @click="router.push({ path: '/crm/customers', query: { focus: completedCustomerId } })">查看客户全景</el-button>
            <el-button v-if="form.create_opp" @click="router.push('/crm/opportunities')">查看商机看板</el-button>
          </template>
        </el-result>

        <div class="actions-row" style="margin-top: 14px">
          <ActionButton
            rule-id="lead.convert"
            :label="completedCustomerId ? '只重试未完成步骤（不重复转化）' : steps[0].status === 'error' ? '核实重试转化（沿用同一幂等键与原参数）' : '确认执行转化'"
            :loading="running"
            :disabled-reason="!canConvertNow && !completedCustomerId ? `当前线索状态为 ${selectedLead ? enumLabel(selectedLead.status) : '未选'}，须先核实为 valid` : ''"
            test-id="run-convert-btn"
            @click="runWizard(Boolean(completedCustomerId))"
          />
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.conv-layout {
  display: grid;
  grid-template-columns: 360px minmax(0, 1fr);
  gap: 16px;
  align-items: start;
}
@media (max-width: 1100px) {
  .conv-layout {
    grid-template-columns: 1fr;
  }
}
.step-tracker {
  margin-top: 16px;
  border: 1px solid var(--color-border);
  border-radius: 8px;
  background: #fafcff;
  padding: 8px 14px;
}
.step-row {
  display: flex;
  gap: 12px;
  align-items: flex-start;
  padding: 10px 0;
  border-bottom: 1px dashed #e4e9f2;
}
.step-row:last-child {
  border-bottom: 0;
}
.step-index {
  width: 24px;
  height: 24px;
  border-radius: 50%;
  background: #e8eef8;
  color: #1553c7;
  font-weight: 700;
  text-align: center;
  line-height: 24px;
  font-size: 13px;
}
</style>
