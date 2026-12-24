<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import TransitionActionGroup from '@/components/b2/TransitionActionGroup.vue'
import RecordField from '@/components/b2/RecordField.vue'
import { listRecords, crmB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { ApiClientError } from '@/lib/http'
import { validatePoolInput } from '@/lib/b2Logic'
import { POOL_RULE_BASELINE } from '@/lib/b2Catalog'
import { enumLabel, str, type Row } from '@/lib/b2Types'

const ctx = provideB2Context()

const pools = ref<Row[]>([])
const rules = ref<Row[]>([])
const members = ref<Row[]>([])
const leads = ref<Row[]>([])
const customers = ref<Row[]>([])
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
  await ctx.runAction(opt.ruleId, () => crmB2Api.poolAction(str(row, 'id'), opt.act, opt.reasonDefault, Number(row.row_version || 1)), {
    successText: `${opt.label}成功`,
    onSuccess: loadAll,
  })
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="公海及自动分配" ui-code="UI-02-03" description="公海池支持真实新建/启停与领取（行锁 + 条件更新 + 版本复核，并发仅一人成功）；分配规则与成员参数当前只读（写接口未挂载）">
      <template #breadcrumb>员工 PC 后台 / CRM 客户管理 / 公海及自动分配</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <ActionButton rule-id="pool.create" label="新建公海池" test-id="create-pool-btn" @click="openCreate" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G13', 'B2-FE-G15', 'B2-FE-G20']" />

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
      <EmptyBlock v-if="!filteredPools.length && !loading" description="当前数据范围下未返回公海池档案（self_and_collab 池主档归属判定限制见 B2-FE-G13）；主管 all_authorized 可正常查看与管理" :can-create="ctx.canDo('pool.create')" create-label="新建公海池" @create="openCreate" />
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
      <EmptyBlock v-if="!poolCandidates.length" :description="claimTab === 'lead' ? '当前账号数据范围内未返回可领公海列表（self_and_collab 对 owner_id 为空的公海记录不返回，见 B2-FE-G20；可用下方按编号领取或联系主管分配）' : '当前账号数据范围内未返回可领公海客户列表（见 B2-FE-G20；可用下方按编号领取或联系主管分配）'" />

      <el-collapse style="margin-top: 12px">
        <el-collapse-item title="按原单编号领取（数据范围未返回公海列表时使用 · 仍走真实行锁领取接口）" name="manual">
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

    <!-- 自动分配规则与成员（只读） -->
    <div class="panel">
      <div class="panel-title">
        <span>自动分配规则优先级（本地只读排序展示，不代表已保存拖拽结果）</span>
        <div class="actions-row">
          <el-tooltip content="分配规则新建 API-02-004 未挂载（B2-FE-G15）" placement="top"><span><el-button size="small" type="primary" disabled>新建分配规则</el-button></span></el-tooltip>
          <el-tooltip content="规则启停 API-02-056/057 未挂载（B2-FE-G15）" placement="top"><span><el-button size="small" disabled>启停规则</el-button></span></el-tooltip>
        </div>
      </div>
      <el-alert type="info" :closable="false" show-icon title="匹配顺序规则" description="先判已有客户与已有未转化线索归属，再按 priority 从小到大匹配首个有效启用规则；全部未命中或无人可接收 → 转 assignment=pending 待分配并通知主管。" style="margin-bottom: 12px" />
      <el-table :data="sortedRules" size="small" row-key="id">
        <el-table-column prop="code" label="规则编码" width="150" />
        <el-table-column prop="priority" label="优先级（数字小优先）" width="150" />
        <el-table-column prop="method" label="分配方式 method" width="150" />
        <el-table-column label="条件 criteria" min-width="200"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ JSON.stringify(row.criteria) }}</span></template></el-table-column>
        <el-table-column label="启用状态" width="100"><template #default="{ row }"><StatusPill :value="row.enabled ? 'active' : 'disabled'" :label="row.enabled ? '启用' : '停用'" /></template></el-table-column>
      </el-table>
      <EmptyBlock v-if="!rules.length" description="暂无自动分配规则记录（写接口未挂载）" />

      <el-divider content-position="left">分配成员负荷与接单状态（crm_route_member 只读）</el-divider>
      <div class="actions-row" style="margin-bottom: 8px">
        <el-tooltip content="成员配置/启停 API-02-027/058/059 未挂载（B2-FE-G15）" placement="top"><span><el-button size="small" disabled>配置成员 / 暂停接单</el-button></span></el-tooltip>
      </div>
      <el-table :data="members" size="small" row-key="id">
        <el-table-column label="员工 ID" min-width="170"><template #default="{ row }"><span class="mono">{{ row.employee_id }}</span></template></el-table-column>
        <el-table-column prop="weight" label="权重 weight" width="110" />
        <el-table-column label="日上限 / 持有上限" width="170"><template #default="{ row }">{{ row.daily_cap ?? '—' }} / {{ row.holding_cap ?? '—' }}</template></el-table-column>
        <el-table-column label="接单状态" width="120"><template #default="{ row }"><StatusPill :value="row.accepting ? 'active' : 'paused'" :label="row.accepting ? '可接收' : '暂停接收'" /></template></el-table-column>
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
