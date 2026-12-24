<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import TransitionActionGroup from '@/components/b2/TransitionActionGroup.vue'
import RecordField from '@/components/b2/RecordField.vue'
import { listRecords, crmB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { ApiClientError } from '@/lib/http'
import { validatePoolInput, routeRuleTransitionActions, routeMemberTransitionActions, parseJsonObjectText } from '@/lib/b2Logic'
import { POOL_RULE_BASELINE } from '@/lib/b2Catalog'
import { enumLabel, str, type Row } from '@/lib/b2Types'

const ctx = provideB2Context()

const pools = ref<Row[]>([])
const rules = ref<Row[]>([])
const members = ref<Row[]>([])
const leads = ref<Row[]>([])
const customers = ref<Row[]>([])
const employees = ref<Row[]>([])
const loading = ref(true)
const error = ref<unknown>(null)

const poolKindFilter = ref('')
const claimTab = ref<'lead' | 'customer'>('lead')

const createOpen = ref(false)
const createSaving = ref(false)
const createError = ref('')
const createForm = reactive({
  code: '',
  kind: 'lead' as 'lead' | 'customer',
  first_hours: 24,
  lead_days: 7,
  customer_days: 30,
  staleEnabled: false,
  stale_days: 180,
  daily_limit: 20,
  holding_limit: 300,
  cooldown_days: 7,
  scopeText: '{}',
  reminderText: '{"ahead_days":[3,1],"first_follow_ahead_hours":2}',
})

const claimOpen = ref(false)
const claimTarget = ref<{ kind: 'lead' | 'customer'; row: Row } | null>(null)
const claimPoolId = ref('')
const claimLoading = ref(false)
const claimError = ref('')
const claimSuccessMsg = ref('')

const manualClaim = reactive({ kind: 'lead', object_id: '', object_version: 1, pool_id: '' })
const manualClaimMsg = ref('')
const manualClaimErr = ref('')

async function submitManualClaim() {
  manualClaimMsg.value = ''
  manualClaimErr.value = ''
  const oid = manualClaim.object_id.trim()
  const pid = manualClaim.pool_id.trim()
  if (!oid || !pid) {
    manualClaimErr.value = '请同时填写公海原单编号 object_id 与公海池编号 pool_id'
    return
  }
  try {
    await ctx.runAction('pool.claim', () =>
      crmB2Api.claimPool(pid, { kind: manualClaim.kind, object_id: oid, object_version: Number(manualClaim.object_version || 1) }, Number(manualClaim.object_version || 1)), {
        throwOnError: true,
      })
    manualClaimMsg.value = '按编号领取成功（服务端已核验公海状态、名额、冷却期并原子变更归属）！'
    manualClaim.object_id = ''
    await loadAll()
  } catch (err) {
    manualClaimErr.value = err instanceof Error ? err.message : String(err)
  }
}

const filteredPools = computed(() => pools.value.filter((p) => !poolKindFilter.value || str(p, 'kind') === poolKindFilter.value))
const sortedRules = computed(() => [...rules.value].sort((a, b) => Number(a.priority || 0) - Number(b.priority || 0)))

const poolCandidates = computed(() => {
  const rows = claimTab.value === 'lead'
    ? leads.value.filter((l) => str(l, 'assignment') === 'pool' && !l.merged_to && !['converted', 'invalid'].includes(str(l, 'status')))
    : customers.value.filter((c) => str(c, 'ownership') === 'pool' && !c.deleted_at && !c.merged_to)
  return rows
})

const poolsForClaimKind = computed(() => pools.value.filter((p) => str(p, 'kind') === claimTab.value && p.enabled !== false))
const poolIdHint = computed(() => (poolsForClaimKind.value[0] ? str(poolsForClaimKind.value[0], 'id') : '输入管理员告知的公海池 UUID'))

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    await Promise.all([
      ctx.guardedLoad('crm-pool', () => listRecords('crm-pool'), (r) => (pools.value = r)),
      ctx.guardedLoad('crm-route-rule', () => listRecords('crm-route-rule'), (r) => (rules.value = r)),
      ctx.guardedLoad('crm-route-member', () => listRecords('crm-route-member'), (r) => (members.value = r)),
      ctx.guardedLoad('crm-lead', () => listRecords('crm-lead'), (r) => (leads.value = r), (e) => (error.value = e)),
      ctx.guardedLoad('crm-customer', () => listRecords('crm-customer'), (r) => (customers.value = r)),
      ctx.guardedLoad('org-employee', () => listRecords('org-employee'), (r) => (employees.value = r)),
    ])
    if (!manualClaim.pool_id && poolsForClaimKind.value[0]) {
      manualClaim.pool_id = str(poolsForClaimKind.value[0], 'id')
    }
  } finally {
    loading.value = false
  }
}
onMounted(loadAll)

function onKindChange(kind: string) {
  createForm.daily_limit = kind === 'lead' ? 20 : 10
}

function openCreate() {
  Object.assign(createForm, {
    code: `pool_${Date.now().toString(36).slice(-5)}`,
    kind: 'lead',
    first_hours: 24,
    lead_days: 7,
    customer_days: 30,
    staleEnabled: false,
    stale_days: 180,
    daily_limit: 20,
    holding_limit: 300,
    cooldown_days: 7,
    scopeText: '{}',
    reminderText: '{"ahead_days":[3,1],"first_follow_ahead_hours":2}',
  })
  createError.value = ''
  createOpen.value = true
}

async function submitCreate() {
  createError.value = ''
  const check = validatePoolInput({
    ...createForm,
    stale_days: createForm.staleEnabled ? createForm.stale_days : null,
  })
  if (!check.ok) {
    createError.value = check.error || '参数非法'
    return
  }
  createSaving.value = true
  try {
    const body: Row = {
      code: createForm.code.trim(),
      kind: createForm.kind,
      scope: check.scope,
      first_hours: createForm.first_hours,
      lead_days: createForm.lead_days,
      customer_days: createForm.customer_days,
      stale_days: createForm.staleEnabled ? createForm.stale_days : null,
      daily_limit: createForm.daily_limit,
      holding_limit: createForm.holding_limit,
      cooldown_days: createForm.cooldown_days,
      reminder: check.reminder,
    }
    await ctx.runAction('pool.create', () => crmB2Api.createPool(body), {
      throwOnError: true,
      onSuccess: async () => {
        createOpen.value = false
        ElMessage.success('公海池已创建并默认启用（参数变更需新建配置版本或待修改接口开放，不直接改历史配置）')
        await loadAll()
      },
    })
  } catch (err) {
    createError.value = err instanceof Error ? err.message : String(err)
  } finally {
    createSaving.value = false
  }
}

function openClaim(kind: 'lead' | 'customer', row: Row) {
  claimTab.value = kind
  claimTarget.value = { kind, row }
  claimPoolId.value = poolsForClaimKind.value[0] ? str(poolsForClaimKind.value[0], 'id') : ''
  claimError.value = ''
  claimSuccessMsg.value = ''
  claimOpen.value = true
}

async function submitClaim() {
  if (!claimTarget.value || claimLoading.value) return
  claimError.value = ''
  claimSuccessMsg.value = ''
  const pid = claimPoolId.value.trim()
  if (!pid) {
    claimError.value = '请选择或输入公海池 pool_id（若池列表因数据范围未返回，可填入管理员告知的池 UUID）'
    return
  }
  const { kind, row } = claimTarget.value
  claimLoading.value = true
  try {
    await ctx.runAction('pool.claim', () =>
      crmB2Api.claimPool(pid, { kind, object_id: str(row, 'id'), object_version: Number(row.row_version || 1) }, Number(row.row_version || 1)),
      { throwOnError: true },
    )
    claimSuccessMsg.value = '领取成功！负责人已归属到当前员工，公海记录已移入私海（可前往线索/客户列表查看并写首跟）。'
    ElMessage.success('公海领取成功')
    await loadAll()
  } catch (err) {
    claimError.value = err instanceof Error ? err.message : String(err)
    if (err instanceof ApiClientError && err.status === 409) {
      // 并发被他人领取/冲突：立即从可领列表移除该行，绝不自动重试
      if (kind === 'lead') leads.value = leads.value.filter((l) => str(l, 'id') !== str(row, 'id'))
      else customers.value = customers.value.filter((c) => str(c, 'id') !== str(row, 'id'))
    }
  } finally {
    claimLoading.value = false
  }
}

async function poolAction(row: Row, opt: { act: string; ruleId: string; label: string; reasonDefault: string }) {
  await ctx.runTransition(opt.ruleId, {
  resource: 'crm-pool',
  id: str(row, 'id'),
  row: row,
  send: (v: number) => crmB2Api.poolAction(str(row, 'id'), opt.act, opt.reasonDefault, v),
})
}

// ---------------- 分配规则（API-02-004 / sm0212-1）与成员（API-02-027 / sm0213-1） ----------------

const ruleFormOpen = ref(false)
const ruleFormSaving = ref(false)
const ruleFormError = ref('')
const ruleForm = reactive({ code: '', priority: 10, method: 'weighted', criteriaText: '{}', employeeIds: [] as string[], extraIdsText: '', weight: 1 })

function openRuleCreate() {
  Object.assign(ruleForm, {
    code: `rr_${Date.now().toString(36).slice(-5)}`,
    priority: 10,
    method: 'weighted',
    criteriaText: '{}',
    employeeIds: [],
    extraIdsText: '',
    weight: 1,
  })
  ruleFormError.value = ''
  ruleFormOpen.value = true
}

async function submitRuleCreate() {
  ruleFormError.value = ''
  const cr = parseJsonObjectText(ruleForm.criteriaText, 'criteria 匹配条件')
  if (!cr.ok) {
    ruleFormError.value = cr.error || 'criteria 非法'
    return
  }
  if (!ruleForm.code.trim() || ruleForm.code.trim().length > 48) {
    ruleFormError.value = '规则编码 code 必填且不超过 48 字'
    return
  }
  if (!Number.isInteger(Number(ruleForm.priority))) {
    ruleFormError.value = '优先级 priority 必须为整数'
    return
  }
  const extraIds = ruleForm.extraIdsText.split(/[\s,，;]+/).map((s) => s.trim()).filter(Boolean)
  const mergedIds = Array.from(new Set([...ruleForm.employeeIds, ...extraIds]))
  for (const id of mergedIds) {
    if (!/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(id)) {
      ruleFormError.value = `成员 employee_id「${id}」不是合法 UUID`
      return
    }
  }
  if (!mergedIds.length) {
    ruleFormError.value = '至少选择或输入一名初始分配成员（服务端要求 members 非空）'
    return
  }
  if (!Number.isInteger(Number(ruleForm.weight)) || Number(ruleForm.weight) <= 0) {
    ruleFormError.value = '成员权重 weight 必须为正整数'
    return
  }
  ruleFormSaving.value = true
  try {
    await ctx.runAction('routeRule.create', () =>
      crmB2Api.createRoutingRule({
        code: ruleForm.code.trim(),
        priority: Number(ruleForm.priority),
        method: ruleForm.method,
        criteria: cr.value,
        members: mergedIds.map((id) => ({ employee_id: id, weight: Number(ruleForm.weight) })),
      }), {
        throwOnError: true,
        onSuccess: async (res) => {
          ruleFormOpen.value = false
          ElMessage.success(`分配规则已创建（rule_id=${str(res, 'rule_id')}，revision=${Number(res.revision || 1)}，初态停用，启用需点击「启用规则」）`)
          await loadAll()
        },
      })
  } catch (err) {
    ruleFormError.value = err instanceof Error ? err.message : String(err)
  } finally {
    ruleFormSaving.value = false
  }
}

const rmFormOpen = ref(false)
const rmFormSaving = ref(false)
const rmFormError = ref('')
const rmForm = reactive({ rule_id: '', employee_id: '', weight: 1, dailyCap: null as number | null, holdingCap: null as number | null })

function openMemberCreate() {
  rmForm.rule_id = str(sortedRules.value[0], 'id')
  rmForm.employee_id = ''
  rmForm.weight = 1
  rmForm.dailyCap = null
  rmForm.holdingCap = null
  rmFormError.value = ''
  rmFormOpen.value = true
}

async function submitMemberCreate() {
  rmFormError.value = ''
  if (!rmForm.rule_id || !rmForm.employee_id) {
    rmFormError.value = '请选择目标规则与员工'
    return
  }
  if (!Number.isInteger(Number(rmForm.weight)) || Number(rmForm.weight) <= 0) {
    rmFormError.value = '权重 weight 必须为正整数'
    return
  }
  if ((rmForm.dailyCap !== null && rmForm.dailyCap < 0) || (rmForm.holdingCap !== null && rmForm.holdingCap < 0)) {
    rmFormError.value = '上限配置不得为负数'
    return
  }
  rmFormSaving.value = true
  try {
    await ctx.runAction('routeMember.create', () =>
      crmB2Api.createRouteMember({
        rule_id: rmForm.rule_id,
        employee_id: rmForm.employee_id,
        weight: Number(rmForm.weight),
        ...(rmForm.dailyCap !== null ? { daily_cap: Number(rmForm.dailyCap) } : {}),
        ...(rmForm.holdingCap !== null ? { holding_cap: Number(rmForm.holdingCap) } : {}),
      }), {
        throwOnError: true,
        onSuccess: async () => {
          rmFormOpen.value = false
          ElMessage.success('分配成员已加入规则（初始 accepting=true；重复加入同一规则返回 409 02_027_DUPLICATE）')
          await loadAll()
        },
      })
  } catch (err) {
    rmFormError.value = err instanceof Error ? err.message : String(err)
  } finally {
    rmFormSaving.value = false
  }
}

const cfgActDlg = reactive({ open: false, kind: 'rule' as 'rule' | 'member', row: null as Row | null, act: '', ruleId: '', label: '', reason: '' })

function startCfgAction(kind: 'rule' | 'member', row: Row, opt: { act: string; ruleId: string; label: string; reasonDefault: string }) {
  Object.assign(cfgActDlg, { open: true, kind, row, act: opt.act, ruleId: opt.ruleId, label: opt.label, reason: opt.reasonDefault })
}

async function submitCfgAction() {
  if (!cfgActDlg.row || !cfgActDlg.reason.trim()) return
  const row = cfgActDlg.row
  const task = cfgActDlg.kind === 'rule'
    ? () => crmB2Api.routeRuleAction(str(row, 'id'), cfgActDlg.act, cfgActDlg.reason.trim(), Number(row.row_version || 1))
    : () => crmB2Api.routeMemberAction(str(row, 'id'), cfgActDlg.act, cfgActDlg.reason.trim(), Number(row.row_version || 1))
  await ctx.runTransition(cfgActDlg.ruleId, {
  resource: (cfgActDlg.kind === 'rule' ? 'crm-route-rule' : 'crm-route-member'),
  id: str(row, 'id'),
  row: row,
  send: (v: number) => cfgActDlg.kind === 'rule' ? crmB2Api.routeRuleAction(str(row, 'id'), cfgActDlg.act, cfgActDlg.reason.trim(), v) : crmB2Api.routeMemberAction(str(row, 'id'), cfgActDlg.act, cfgActDlg.reason.trim(), v),
  onSuccess: async () => {
      cfgActDlg.open = false
      await loadAll()
    },
})
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="公海及自动分配" ui-code="UI-02-03" description="公海池新建/启停与行锁领取、分配规则与成员新建/启停（配置写仅 all_authorized 主管/管理员可办）均已接真实接口">
      <template #breadcrumb>员工 PC 后台 / CRM 客户管理 / 公海及自动分配</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <ActionButton rule-id="pool.create" label="新建公海池" test-id="create-pool-btn" @click="openCreate" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G09']" />

    <!-- 公海池 -->
    <div class="panel">
      <div class="panel-title">
        <span>公海池配置（SM0211-1 enabled）</span>
        <el-select v-model="poolKindFilter" clearable size="small" placeholder="全部池类型" style="width: 150px">
          <el-option label="lead 线索池" value="lead" />
          <el-option label="customer 客户池" value="customer" />
        </el-select>
      </div>
      <el-table :data="filteredPools" size="small" row-key="id" v-loading="loading">
        <el-table-column label="池编码" min-width="130"><template #default="{ row }"><span class="mono">{{ row.code }}</span></template></el-table-column>
        <el-table-column label="类型" width="100"><template #default="{ row }">{{ row.kind === 'lead' ? '线索池' : '客户池' }}</template></el-table-column>
        <el-table-column label="启停" width="100"><template #default="{ row }"><StatusPill :value="row.enabled ? 'active' : 'disabled'" :label="row.enabled ? '启用' : '停用'" /></template></el-table-column>
        <el-table-column label="首跟 / 回收参数" min-width="240">
          <template #default="{ row }">
            首跟 {{ row.first_hours }}h · 线索 {{ row.lead_days }}d · 客户 {{ row.customer_days }}d · 长期未成交：{{ row.stale_days == null ? '未启用' : row.stale_days + 'd' }}
          </template>
        </el-table-column>
        <el-table-column label="日限 / 持有 / 冷却" min-width="190"><template #default="{ row }">日领 {{ row.daily_limit }} · 私海上限 {{ row.holding_limit ?? '—' }} · 冷却 {{ row.cooldown_days ?? 7 }}d</template></el-table-column>
        <el-table-column label="操作" width="200" fixed="right">
          <template #default="{ row }">
            <TransitionActionGroup kind="pool" :row="row" @trigger="(opt) => poolAction(row, opt)" />
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock v-if="!filteredPools.length && !loading" description="当前范围内暂无公海池档案（后端已将公海池标记 shared 开放读列表）；可点击「新建公海池」创建" :can-create="ctx.canDo('pool.create')" create-label="新建公海池" @create="openCreate" />
    </div>

    <!-- 公海领取 -->
    <div class="panel">
      <div class="panel-title"><span>公海可领记录（默认掩码联系方式，禁止未授权批量导出）</span><span class="muted" style="font-size: 12px">保护期中的记录由服务端保护规则拒绝回收/领取</span></div>
      <el-tabs v-model="claimTab">
        <el-tab-pane :label="`公海线索（${leads.filter((l) => str(l, 'assignment') === 'pool').length}）`" name="lead" />
        <el-tab-pane :label="`公海客户（${customers.filter((c) => str(c, 'ownership') === 'pool').length}）`" name="customer" />
      </el-tabs>
      <el-table :data="poolCandidates" size="small" row-key="id">
        <el-table-column label="名称 / 企业" min-width="170"><template #default="{ row }">{{ str(row, 'title') || str(row, 'name') || str(row, 'company') }}</template></el-table-column>
        <el-table-column label="手机/联系方式（掩码）" min-width="150"><template #default="{ row }"><RecordField field="mobile" :value="row.mobile || row.phone" /></template></el-table-column>
        <el-table-column label="业务状态" width="110"><template #default="{ row }"><StatusPill :value="row.status || row.lifecycle" :label="enumLabel(row.status || row.lifecycle)" /></template></el-table-column>
        <el-table-column label="入池时间/更新" min-width="165"><template #default="{ row }">{{ row.updated_at }}</template></el-table-column>
        <el-table-column label="领取操作" width="150" fixed="right">
          <template #default="{ row }">
            <ActionButton rule-id="pool.claim" label="立即领取" :test-id="`claim-item-${row.id}`" @click="openClaim(claimTab, row)" />
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock v-if="!poolCandidates.length" description="当前范围内暂无未领取的公海候选记录（已领取的记录进入私海不再出现在本列表）" />

      <el-collapse style="margin-top: 12px">
        <el-collapse-item title="按原单编号领取（按已知编号直接行锁领取 · 走真实领取接口）" name="manual">
          <div v-if="manualClaimErr" class="field-error-msg" role="alert" data-test="manual-claim-error">{{ manualClaimErr }}</div>
          <el-alert v-if="manualClaimMsg" type="success" :closable="false" :title="manualClaimMsg" style="margin-bottom: 8px" data-test="manual-claim-success" />
          <el-form label-position="top" @submit.prevent="submitManualClaim">
            <div style="display: grid; grid-template-columns: 110px 1.4fr 1fr 1.4fr; gap: 10px; align-items: end">
              <el-form-item label="类型"><el-select v-model="manualClaim.kind"><el-option label="线索" value="lead" /><el-option label="客户" value="customer" /></el-select></el-form-item>
              <el-form-item label="原单 object_id UUID"><el-input v-model="manualClaim.object_id" class="mono" data-test="manual-claim-object-id" /></el-form-item>
              <el-form-item label="当前版本号 object_version"><el-input-number v-model="manualClaim.object_version" :min="1" style="width: 100%" data-test="manual-claim-version" /></el-form-item>
              <el-form-item label="公海池 pool_id UUID"><el-input v-model="manualClaim.pool_id" class="mono" :placeholder="poolIdHint" data-test="manual-claim-pool-id" /></el-form-item>
            </div>
            <ActionButton rule-id="pool.claim" label="按编号领取（行锁校验）" test-id="manual-claim-btn" @click="submitManualClaim" />
          </el-form>
        </el-collapse-item>
      </el-collapse>
    </div>

    <!-- 默认规则参数基线 -->
    <div class="panel">
      <div class="panel-title">正式需求默认规则参数基线（§2.10 只读说明）</div>
      <div class="baseline-grid">
        <div v-for="b in POOL_RULE_BASELINE" :key="b.label" class="baseline-item"><div class="muted">{{ b.label }}</div><strong>{{ b.value }}</strong></div>
      </div>
    </div>

    <!-- 自动分配规则与成员（已放开真实写接口） -->
    <div class="panel">
      <div class="panel-title">
        <span>自动分配规则优先级（按 priority 升序展示；写操作需 all_authorized 主管/管理员）</span>
        <div class="actions-row">
          <ActionButton rule-id="routeRule.create" label="新建分配规则" size="small" type="primary" test-id="create-route-rule-btn" @click="openRuleCreate" />
        </div>
      </div>
      <el-alert type="info" :closable="false" show-icon title="匹配顺序与配置权限" description="先判已有客户与已有未转化线索归属，再按 priority 从小到大匹配首个有效启用规则；全部未命中或无人可接收 → 转 assignment=pending 待分配。普通销售（self_and_collab）可读规则列表，配置写仅 all_authorized 主管/管理员可见入口（服务端同样强校验）。" style="margin-bottom: 12px" />
      <el-table :data="sortedRules" size="small" row-key="id" data-test="route-rules-table">
        <el-table-column prop="code" label="规则编码" width="150" />
        <el-table-column label="版本" width="70"><template #default="{ row }">V{{ row.revision }}</template></el-table-column>
        <el-table-column prop="priority" label="优先级" width="90" />
        <el-table-column prop="method" label="分配方式 method" width="130" />
        <el-table-column label="条件 criteria" min-width="180"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ JSON.stringify(row.criteria) }}</span></template></el-table-column>
        <el-table-column label="启用状态" width="100"><template #default="{ row }"><StatusPill :value="row.enabled ? 'active' : 'disabled'" :label="row.enabled ? '启用' : '停用'" /></template></el-table-column>
        <el-table-column label="操作" width="140" fixed="right">
          <template #default="{ row }">
            <template v-for="opt in routeRuleTransitionActions(row)" :key="opt.act">
              <ActionButton :rule-id="opt.ruleId" :label="opt.label" size="small" plain :danger="Boolean(row.enabled)" :test-id="`route-rule-act-${opt.act}-${row.id}`" @click="startCfgAction('rule', row, opt)" />
            </template>
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock v-if="!rules.length" description="暂无自动分配规则记录（主管/管理员可点击「新建分配规则」创建）" />

      <el-divider content-position="left">分配成员负荷与接单状态（crm_route_member）</el-divider>
      <div class="actions-row" style="margin-bottom: 8px">
        <ActionButton rule-id="routeMember.create" label="配置 / 新增分配成员" size="small" type="primary" plain test-id="create-route-member-btn" @click="openMemberCreate" />
      </div>
      <el-table :data="members" size="small" row-key="id" data-test="route-members-table">
        <el-table-column label="员工 ID" min-width="170"><template #default="{ row }"><span class="mono">{{ row.employee_id }}</span></template></el-table-column>
        <el-table-column label="所属规则" min-width="130"><template #default="{ row }"><span class="mono">{{ str(rules.find((r) => str(r, 'id') === str(row, 'rule_id')) || {}, 'code') || str(row, 'rule_id').slice(0, 8) }}</span></template></el-table-column>
        <el-table-column prop="weight" label="权重 weight" width="100" />
        <el-table-column label="日上限 / 持有上限" width="160"><template #default="{ row }">{{ row.daily_cap ?? '—' }} / {{ row.holding_cap ?? '—' }}</template></el-table-column>
        <el-table-column label="接单状态" width="110"><template #default="{ row }"><StatusPill :value="row.accepting ? 'active' : 'paused'" :label="row.accepting ? '可接收' : '暂停接收'" /></template></el-table-column>
        <el-table-column label="操作" width="150" fixed="right">
          <template #default="{ row }">
            <template v-for="opt in routeMemberTransitionActions(row)" :key="opt.act">
              <ActionButton :rule-id="opt.ruleId" :label="opt.label" size="small" plain :test-id="`route-member-act-${opt.act}-${row.id}`" @click="startCfgAction('member', row, opt)" />
            </template>
          </template>
        </el-table-column>
      </el-table>
    </div>

    <!-- 新建池 -->
    <el-dialog v-model="createOpen" title="新建公海池（API-02-026）" width="680px" style="max-width: calc(100vw - 32px)">
      <div v-if="createError" class="field-error-msg" role="alert" data-test="pool-create-error">{{ createError }}</div>
      <el-form label-position="top" style="margin-top: 10px" @submit.prevent="submitCreate">
        <div style="display: grid; grid-template-columns: 1fr 1fr 1fr; gap: 12px">
          <el-form-item label="池编码 code（≤48，唯一）" required><el-input v-model="createForm.code" maxlength="48" data-test="pool-code-input" /></el-form-item>
          <el-form-item label="池类型 kind" required>
            <el-select v-model="createForm.kind" style="width: 100%" @change="onKindChange">
              <el-option label="lead 线索公海池" value="lead" />
              <el-option label="customer 客户公海池" value="customer" />
            </el-select>
          </el-form-item>
          <el-form-item label="每日领取上限 daily_limit" required><el-input-number v-model="createForm.daily_limit" :min="1" :max="10000" style="width: 100%" /></el-form-item>
        </div>
        <div style="display: grid; grid-template-columns: repeat(4, 1fr); gap: 10px">
          <el-form-item label="首跟 first_hours"><el-input-number v-model="createForm.first_hours" :min="1" style="width: 100%" /></el-form-item>
          <el-form-item label="线索 lead_days"><el-input-number v-model="createForm.lead_days" :min="1" style="width: 100%" /></el-form-item>
          <el-form-item label="客户 customer_days"><el-input-number v-model="createForm.customer_days" :min="1" style="width: 100%" /></el-form-item>
          <el-form-item label="冷却 cooldown_days"><el-input-number v-model="createForm.cooldown_days" :min="0" style="width: 100%" /></el-form-item>
        </div>
        <div class="actions-row" style="margin-bottom: 10px">
          <el-checkbox v-model="createForm.staleEnabled">启用长期未成交回收 stale_days</el-checkbox>
          <el-input-number v-if="createForm.staleEnabled" v-model="createForm.stale_days" :min="1" />
          <span v-else class="muted" style="font-size: 12px">stale_days=null 表示「未启用」（不显示为 0）</span>
          <el-input-number v-model="createForm.holding_limit" :min="1" style="margin-left: auto" />
          <span class="muted" style="font-size: 12px">holding_limit 私海持有上限</span>
        </div>
        <el-form-item label="可见范围 scope（JSON 对象，如 dept_ids）"><el-input v-model="createForm.scopeText" type="textarea" :rows="2" class="mono" /></el-form-item>
        <el-form-item label="预警策略 reminder（JSON 对象）"><el-input v-model="createForm.reminderText" type="textarea" :rows="2" class="mono" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="createSaving" @click="createOpen = false">取消</el-button>
        <ActionButton rule-id="pool.create" label="创建公海池" :loading="createSaving" test-id="submit-pool-btn" @click="submitCreate" />
      </template>
    </el-dialog>

    <!-- 领取确认 -->
    <el-dialog v-model="claimOpen" title="公海领取确认（API-02-005 并发原子锁）" width="540px" data-test="claim-dialog">
      <el-alert type="info" :closable="false" show-icon title="并发领取保护" description="服务端行锁 + 当日名额 + 私海持有上限 + 7 天冷却期核验；多人同时领取同一记录仅一人成功，败方返回 409 并从可领列表移除。" style="margin-bottom: 12px" />
      <p style="font-size: 13px">领取对象：<strong>{{ str(claimTarget?.row, 'title') || str(claimTarget?.row, 'name') }}</strong>（object_version=v{{ claimTarget?.row.row_version }}）</p>
      <div v-if="claimError" class="field-error-msg" role="alert" data-test="claim-error">{{ claimError }}</div>
      <el-alert v-if="claimSuccessMsg" type="success" :closable="false" :title="claimSuccessMsg" style="margin-top: 10px" data-test="claim-success" />

      <el-form label-position="top" style="margin-top: 10px" @submit.prevent="submitClaim">
        <el-form-item label="目标公海池 pool_id" required>
          <el-select v-if="poolsForClaimKind.length" v-model="claimPoolId" allow-create filterable style="width: 100%" data-test="claim-pool-select">
            <el-option v-for="p in poolsForClaimKind" :key="str(p, 'id')" :value="str(p, 'id')" :label="`${str(p, 'code')}（${str(p, 'id').slice(0, 8)}…）`" />
          </el-select>
          <el-input v-else v-model="claimPoolId" class="mono" placeholder="输入公海池 UUID（池列表为空时的兜底路径）" data-test="claim-pool-input" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="claimOpen = false">关闭</el-button>
        <ActionButton rule-id="pool.claim" label="确认领取（锁定防连点）" :loading="claimLoading" test-id="confirm-claim-btn" @click="submitClaim" />
      </template>
    </el-dialog>

    <!-- 新建分配规则（API-02-004） -->
    <el-dialog v-model="ruleFormOpen" title="新建自动分配规则（API-02-004）" width="640px" data-test="route-rule-create-dialog">
      <div v-if="ruleFormError" class="field-error-msg" role="alert" data-test="route-rule-create-error">{{ ruleFormError }}</div>
      <el-alert type="info" :closable="false" show-icon title="版本化配置说明" description="同一 code 重复创建自动生成新 revision（MAX(revision)+1），初态 enabled=false 且创建时批量写入初始成员（crm_route_member）；启用前须保证至少一名成员 accepting=true。" style="margin-bottom: 12px" />
      <el-form label-position="top" @submit.prevent="submitRuleCreate">
        <div style="display: grid; grid-template-columns: 1.4fr 1fr 1.2fr; gap: 12px">
          <el-form-item label="规则编码 code（≤48）" required><el-input v-model="ruleForm.code" maxlength="48" data-test="route-rule-code-input" /></el-form-item>
          <el-form-item label="优先级 priority（整数）" required><el-input-number v-model="ruleForm.priority" style="width: 100%" data-test="route-rule-priority-input" /></el-form-item>
          <el-form-item label="分配方式 method">
            <el-select v-model="ruleForm.method" style="width: 100%" data-test="route-rule-method-select">
              <el-option label="weighted 按权重" value="weighted" />
              <el-option label="round_robin 轮询" value="round_robin" />
              <el-option label="fixed 固定" value="fixed" />
              <el-option label="pool 公海池" value="pool" />
            </el-select>
          </el-form-item>
        </div>
        <el-form-item label="匹配条件 criteria（JSON 对象）"><el-input v-model="ruleForm.criteriaText" type="textarea" :rows="2" class="mono" data-test="route-rule-criteria-input" /></el-form-item>
        <el-form-item label="初始分配成员（下拉选择，或在下方输入员工 UUID）" required>
          <el-select v-model="ruleForm.employeeIds" multiple filterable placeholder="从可读取的员工目录选择（非组织角色目录接口可能 403 不可读）" style="width: 100%" data-test="route-rule-employees-select">
            <el-option v-for="e in employees" :key="str(e, 'id')" :value="str(e, 'id')" :label="`${str(e, 'name')}（${str(e, 'staff_no')}）`" />
          </el-select>
          <el-input
            v-model="ruleForm.extraIdsText"
            class="mono"
            style="margin-top: 8px"
            placeholder="补充或直接输入员工 employee_id UUID（多个用逗号或空格分隔）"
            data-test="route-extra-member-ids-input"
          />
        </el-form-item>
        <el-form-item label="初始成员统一权重 weight（正整数）"><el-input-number v-model="ruleForm.weight" :min="1" style="width: 180px" data-test="route-rule-weight-input" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="ruleFormOpen = false">取消</el-button>
        <ActionButton rule-id="routeRule.create" label="创建分配规则" :loading="ruleFormSaving" test-id="submit-route-rule" @click="submitRuleCreate" />
      </template>
    </el-dialog>

    <!-- 新增分配成员（API-02-027） -->
    <el-dialog v-model="rmFormOpen" title="新增分配成员（API-02-027）" width="540px" data-test="route-member-create-dialog">
      <div v-if="rmFormError" class="field-error-msg" role="alert" data-test="route-member-create-error">{{ rmFormError }}</div>
      <el-form label-position="top" @submit.prevent="submitMemberCreate">
        <el-form-item label="所属分配规则 rule_id" required>
          <el-select v-model="rmForm.rule_id" style="width: 100%" data-test="route-member-rule-select">
            <el-option v-for="r in rules" :key="str(r, 'id')" :value="str(r, 'id')" :label="`${str(r, 'code')} V${r.revision}`" />
          </el-select>
        </el-form-item>
        <el-form-item label="员工 employee_id（须在职且 accepts_lead=true）" required>
          <el-select v-if="employees.length" v-model="rmForm.employee_id" filterable placeholder="选择员工" style="width: 100%" data-test="route-member-employee-select">
            <el-option v-for="e in employees" :key="str(e, 'id')" :value="str(e, 'id')" :label="`${str(e, 'name')}（${str(e, 'staff_no')}）`" />
          </el-select>
          <el-input
            v-else
            v-model="rmForm.employee_id"
            class="mono"
            placeholder="员工目录列表对当前角色 403 不可读：请直接输入员工 employee_id UUID（服务端强校验在职与 accepts_lead）"
            data-test="route-member-employee-input"
          />
        </el-form-item>
        <div style="display: grid; grid-template-columns: 1fr 1fr 1fr; gap: 10px">
          <el-form-item label="权重 weight"><el-input-number v-model="rmForm.weight" :min="1" style="width: 100%" data-test="route-member-weight" /></el-form-item>
          <el-form-item label="日上限 daily_cap"><el-input-number v-model="rmForm.dailyCap" :min="0" placeholder="不限" style="width: 100%" /></el-form-item>
          <el-form-item label="持有上限 holding_cap"><el-input-number v-model="rmForm.holdingCap" :min="0" placeholder="不限" style="width: 100%" /></el-form-item>
        </div>
      </el-form>
      <template #footer>
        <el-button @click="rmFormOpen = false">取消</el-button>
        <ActionButton rule-id="routeMember.create" label="添加分配成员" :loading="rmFormSaving" test-id="submit-route-member" @click="submitMemberCreate" />
      </template>
    </el-dialog>

    <!-- 规则/成员启停原因弹窗 -->
    <el-dialog v-model="cfgActDlg.open" :title="`${cfgActDlg.label}（${cfgActDlg.act}）`" width="480px" data-test="cfg-action-dialog">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <el-input v-model="cfgActDlg.reason" type="textarea" :rows="3" maxlength="500" data-test="cfg-action-reason" />
      <template #footer>
        <el-button @click="cfgActDlg.open = false">取消</el-button>
        <el-button type="primary" :disabled="!cfgActDlg.reason.trim()" data-test="submit-cfg-action" @click="submitCfgAction">确认提交</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<style scoped>
.baseline-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(230px, 1fr));
  gap: 12px;
}
.baseline-item {
  border: 1px solid var(--color-border);
  background: #f8faff;
  border-radius: 8px;
  padding: 10px 12px;
  font-size: 13px;
}
</style>
