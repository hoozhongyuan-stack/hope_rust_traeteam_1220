<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useSessionStore } from '@/stores/session'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import RecordField from '@/components/b2/RecordField.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import ExportCsvDialog from '@/components/b2/ExportCsvDialog.vue'
import { listRecords, crmB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { deriveTermState, buildPatchBody, customerDimensionActions, buildCustomerActionBody } from '@/lib/b2Logic'
import type { TransitionOption } from '@/lib/b2Logic'
import { paginate } from '@/lib/collection'
import { CUSTOMER_KINDS } from '@/lib/b2Catalog'
import { asRow, enumLabel, str, type Row } from '@/lib/b2Types'
import { formatMoney } from '@/lib/decimal'
import { formatDateTime, localInputToRfc3339, toLocalInputValue } from '@/lib/time'

const route = useRoute()
const router = useRouter()
const session = useSessionStore()
const ctx = provideB2Context()

// G14（API-12-087）：带客户档案字段码与 row_version 进入员工智能工作区，由用户在工作区确认渠道与字段后再提交（不自动扣额度）
function openCustomerG14() {
  const c = detailCustomer.value
  if (!c) return
  void router.push({
    path: '/ai/workspace',
    query: {
      resource: 'crm_customer',
      object_id: str(c, 'id'),
      source_version: String(c.row_version || 1),
      field_keys: 'name,lifecycle,industry,region',
    },
  })
}

const customers = ref<Row[]>([])
const loading = ref(true)
const error = ref<unknown>(null)

const lifecycleFilter = ref('')
const ownershipFilter = ref('')
const riskFilter = ref('')
const keyword = ref('')
const showRecycled = ref(false)
const page = ref(1)
const pageSize = ref(20)
const exportOpen = ref(false)

// 新建
const createOpen = ref(false)
const createSaving = ref(false)
const createError = ref<unknown>(null)
const createPrecheck = ref('')
const createForm = reactive({ name: '', kind: 'enterprise', source: '销售开拓', credit_code: '', parent_id: '' })

// 详情抽屉与懒加载 Tab
const detailOpen = ref(false)
const detailCustomer = ref<Row | null>(null)
const activeTab = ref('overview')
const overview = ref<Row | null>(null)
const overviewLoading = ref(false)
const overviewForbidden = ref(false)
const loadedTabs = new Set<string>()
const subData = reactive<Record<string, Row[]>>({})
const subForbidden = reactive<Record<string, boolean>>({})

// 编辑资料
const editOpen = ref(false)
const editForm = reactive({ name: '', short_name: '', industry: '', scale: '', region: '' })
const editError = ref('')
const editSaving = ref(false)

// 保护申请
const protectOpen = ref(false)
const protectReason = ref('')
const protectStart = ref('')
const protectEnd = ref('')
const protectError = ref('')

// 删除申请
const deleteOpen = ref(false)
const deleteReason = ref('')

const filtered = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return customers.value.filter((c) => {
    const deleted = Boolean(c.deleted_at)
    if (showRecycled.value ? !deleted : deleted) return false
    if (lifecycleFilter.value && str(c, 'lifecycle') !== lifecycleFilter.value) return false
    if (ownershipFilter.value && str(c, 'ownership') !== ownershipFilter.value) return false
    if (riskFilter.value && str(c, 'risk') !== riskFilter.value) return false
    if (kw && !`${str(c, 'code')} ${str(c, 'name')} ${str(c, 'short_name')}${str(c, 'credit_code')}`.toLowerCase().includes(kw)) return false
    return true
  })
})
const paged = computed(() => paginate(filtered.value, page.value, pageSize.value))

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    await ctx.guardedLoad('crm-customer', () => listRecords('crm-customer'), (r) => (customers.value = r), (e) => (error.value = e))
  } finally {
    loading.value = false
  }
}

onMounted(() => {
  void loadAll().then(() => {
    if (route.query.create === '1' && ctx.canDo('customer.create')) openCreate()
    const focus = typeof route.query.focus === 'string' ? route.query.focus : ''
    if (focus) {
      const found = customers.value.find((c) => str(c, 'id') === focus)
      if (found) openDetail(found)
    }
  })
})

watch(activeTab, (t) => {
  if (detailCustomer.value) void loadTabData(t)
})

function openCreate() {
  Object.assign(createForm, { name: '', kind: 'enterprise', source: '销售开拓', credit_code: '', parent_id: '' })
  createError.value = null
  createPrecheck.value = ''
  createOpen.value = true
}

async function submitCreate() {
  createError.value = null
  createPrecheck.value = ''
  if (!createForm.name.trim()) {
    createPrecheck.value = '客户名称 name 必填（≤180 字符）'
    return
  }
  if (!createForm.source.trim()) {
    createPrecheck.value = '客户来源 source 必填'
    return
  }
  createSaving.value = true
  try {
    const body: Row = {
      name: createForm.name.trim(),
      kind: createForm.kind,
      source: createForm.source.trim(),
      ...(createForm.credit_code.trim() ? { credit_code: createForm.credit_code.trim() } : {}),
      ...(createForm.parent_id ? { parent_id: createForm.parent_id } : {}),
    }
    await ctx.runAction('customer.create', () => crmB2Api.createCustomer(body), {
      throwOnError: true,
      onSuccess: async (res) => {
        createOpen.value = false
        ElMessage.success('客户已登记为私海潜在客户（lifecycle=prospect / ownership=private），负责人为当前建档员工')
        await loadAll()
        const cid = str(res, 'customer_id') || str(res, 'id')
        const found = customers.value.find((c) => str(c, 'id') === cid)
        if (found) openDetail(found)
      },
    })
  } catch (err) {
    createError.value = err
  } finally {
    createSaving.value = false
  }
}

async function openDetail(row: Row) {
  detailCustomer.value = row
  activeTab.value = 'overview'
  detailOpen.value = true
  overview.value = null
  overviewForbidden.value = false
  loadedTabs.clear()
  for (const k of Object.keys(subData)) delete subData[k]
  await loadOverview()
  await loadTabData('overview')
}

async function loadOverview() {
  if (!detailCustomer.value || overviewLoading.value || ctx.forbiddenResources.has('crm-customer-overview')) return
  overviewLoading.value = true
  overviewForbidden.value = false
  try {
    overview.value = await crmB2Api.customerOverview(str(detailCustomer.value, 'id'))
  } catch {
    overviewForbidden.value = true
    overview.value = null
    ctx.forbiddenResources.add('crm-customer-overview')
  } finally {
    overviewLoading.value = false
  }
}

async function loadTabData(tab: string) {
  const c = detailCustomer.value
  if (!c || loadedTabs.has(tab)) return
  loadedTabs.add(tab)
  const cid = str(c, 'id')
  const loadList = async (key: string, resource: string, pred: (r: Row) => boolean) => {
    const ok = await ctx.guardedLoad(key, () => listRecords(resource), (r) => (subData[key] = r.filter(pred)), () => {
      subForbidden[key] = true
      subData[key] = []
    })
    if (!ok) subForbidden[key] = true
  }
  switch (tab) {
    case 'overview':
      await Promise.all([
        loadList('relations', 'crm-customer-contact', (r) => str(r, 'customer_id') === cid),
        loadList('contacts', 'crm-contact', () => true),
      ])
      break
    case 'opps':
      await loadList('opps', 'crm-opportunity', (r) => str(r, 'customer_id') === cid)
      break
    case 'quotes':
      await loadList('quotes', 'crm-quote', (r) => str(r, 'customer_id') === cid)
      break
    case 'follows':
      await loadList('follows', 'crm-follow', (r) => str(r, 'customer_id') === cid)
      break
    case 'protections':
      await loadList('protections', 'crm-protection', (r) => str(r, 'customer_id') === cid)
      break
    case 'collabs':
      await loadList('collabs', 'crm-collaborator', (r) => str(r, 'customer_id') === cid)
      break
    case 'tags':
      await Promise.all([
        loadList('customerTags', 'crm-customer-tag', (r) => str(r, 'customer_id') === cid),
        loadList('tags', 'crm-tag', () => true),
      ])
      break
    default:
      break
  }
}

function openEdit() {
  const c = detailCustomer.value
  if (!c) return
  Object.assign(editForm, {
    name: str(c, 'name'),
    short_name: str(c, 'short_name'),
    industry: str(c, 'industry'),
    scale: str(c, 'scale'),
    region: str(c, 'region'),
  })
  editError.value = ''
  editOpen.value = true
}

async function submitEdit() {
  const c = detailCustomer.value
  if (!c) return
  editError.value = ''
  const patch = buildPatchBody(editForm, c, ['name', 'short_name', 'industry', 'scale', 'region'])
  if (!patch.ok) {
    editError.value = patch.error || '无变更'
    return
  }
  editSaving.value = true
  try {
    const res = await ctx.runAction('customer.update', () => crmB2Api.patchCustomer(str(c, 'id'), patch.body, Number(c.row_version || 1)), {
      localBody: patch.body,
      latestLoader: () => listRecords('crm-customer').then((rs) => rs.find((x) => str(x, 'id') === str(c, 'id')) || {}),
      retryTask: (nv) => crmB2Api.patchCustomer(str(c, 'id'), patch.body, nv),
      fieldLabels: { name: '客户全称', short_name: '简称', industry: '行业', scale: '规模', region: '地区' },
      onSuccess: async () => {
        editOpen.value = false
        await loadAll()
        const fresh = customers.value.find((x) => str(x, 'id') === str(c, 'id'))
        if (fresh) detailCustomer.value = fresh
      },
    })
    void res
  } finally {
    editSaving.value = false
  }
}

function openProtect() {
  const now = new Date()
  protectReason.value = ''
  protectStart.value = toLocalInputValue(now)
  protectEnd.value = toLocalInputValue(new Date(now.getTime() + 14 * 86_400_000))
  protectError.value = ''
  protectOpen.value = true
}

async function submitProtect() {
  const c = detailCustomer.value
  if (!c) return
  protectError.value = ''
  const s = localInputToRfc3339(protectStart.value)
  const e = localInputToRfc3339(protectEnd.value)
  if (!s || !e || Date.parse(e) <= Date.parse(s)) {
    protectError.value = '保护截止时间必须晚于开始时间'
    return
  }
  if (!protectReason.value.trim()) {
    protectError.value = '保护原因必填'
    return
  }
  await ctx.runAction('customer.protect', () => crmB2Api.createProtection(str(c, 'id'), { reason: protectReason.value.trim(), starts_at: s, ends_at: e }, Number(c.row_version || 1)), {
    throwOnError: true,
    onSuccess: async () => {
      protectOpen.value = false
      ElMessage.success('保护申请/保护期已创建（SM0215-1 按起止时间派生状态；到期后重核默认保护因子，不直接自动回收）')
      loadedTabs.delete('protections')
      await loadTabData('protections')
    },
  })
}

async function submitDeleteRequest() {
  const c = detailCustomer.value
  if (!c || !deleteReason.value.trim()) return
  await ctx.runAction('customer.deleteRequest', () => crmB2Api.customerDeleteRequest(str(c, 'id'), deleteReason.value.trim()), {
    successText: '删除申请已进入 crm_review 待主管裁定（通过后仅写 deleted_at 进回收站，不物理删除）',
    onSuccess: () => {
      deleteOpen.value = false
      deleteReason.value = ''
    },
  })
}

// ---------------- 客户五维流转（SM0202-1/2/3/4） ----------------

const custTransOpen = ref(false)
const custTransOpt = ref<TransitionOption | null>(null)
const custTransReason = ref('')
const custTransEvidence = ref('')
const custTransReceiver = ref('')
const custTransSaving = ref(false)
const custTransError = ref('')
const employees = ref<Row[]>([])
const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

const custDimOptions = computed(() => (detailCustomer.value ? customerDimensionActions(detailCustomer.value) : []))
const canAnyCustomerTransition = computed(() =>
  ['customer.lifecycle', 'customer.ownership', 'customer.cooperation', 'customer.risk'].some((r) => ctx.canDo(r)),
)

function groupedCustOpts(dim: string): TransitionOption[] {
  return custDimOptions.value.filter((o) => o.dim === dim)
}

async function openCustTransitions() {
  custTransOpt.value = null
  custTransReason.value = ''
  custTransEvidence.value = ''
  custTransReceiver.value = ''
  custTransError.value = ''
  custTransOpen.value = true
  if (!employees.value.length) {
    const ok = await ctx.guardedLoad('org-employee', () => listRecords('org-employee'), (r) => (employees.value = r))
    void ok
  }
}

function pickCustOpt(opt: TransitionOption) {
  custTransOpt.value = opt
  custTransReason.value = opt.reasonDefault
  custTransEvidence.value = ''
  custTransReceiver.value = ''
  custTransError.value = ''
}

async function submitCustTransition() {
  const c = detailCustomer.value
  const opt = custTransOpt.value
  if (!c || !opt) return
  custTransError.value = ''
  const evList = custTransEvidence.value.split(/[\s,，]+/).map((s) => s.trim()).filter(Boolean)
  for (const ev of evList) {
    if (!UUID_RE.test(ev)) {
      custTransError.value = `事实依据 evidence_id「${ev}」不是合法 UUID`
      return
    }
  }
  if (opt.needsEvidence && !evList.length) {
    custTransError.value = '恢复为成交客户（sm0202-1-a07）必须填写至少一个事实依据文件 evidence_ids（UUID）'
    return
  }
  if (custTransReceiver.value.trim() && !UUID_RE.test(custTransReceiver.value.trim())) {
    custTransError.value = '指定负责人 receiver_id 必须为合法员工 UUID'
    return
  }
  const built = buildCustomerActionBody({
    reason: custTransReason.value,
    evidenceIds: evList,
    receiverId: custTransReceiver.value.trim(),
  })
  if (!built.ok) {
    custTransError.value = built.error || '请求参数非法'
    return
  }
  const cid = str(c, 'id')
  custTransSaving.value = true
  try {
    await ctx.runTransition(opt.ruleId, {
  resource: 'crm-customer',
  id: cid,
  row: c,
  send: (v: number) => crmB2Api.customerAction(cid, opt.act, built.body as { reason: string; evidence_ids?: string[]; receiver_id?: string; until?: string }, v),
  onSuccess: async (res) => {
        custTransOpen.value = false
        ElMessage.success(`${opt.label}已完成：${str(res, 'dim') || opt.dim}=${str(res, 'state')}（审计 history_id=${str(res, 'history_id').slice(0, 8)}…）`)
        await loadAll()
        const freshRow = customers.value.find((x) => str(x, 'id') === cid)
        if (freshRow) {
          detailCustomer.value = freshRow
          await loadOverview()
          loadedTabs.delete('protections')
          await loadTabData('overview')
        }
      },
  throwOnError: true,
})
  } catch (err) {
    custTransError.value = err instanceof Error ? err.message : String(err)
  } finally {
    custTransSaving.value = false
  }
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="客户档案及全景"
      ui-code="UI-02-05"
      description="五维状态独立徽标（生命周期/归属/合作/风险/服务汇总）绝不合并为单一下拉；汇总金额只读，子区块逐 Tab 独立鉴权"
    >
      <template #breadcrumb>员工 PC 后台 / CRM 客户管理 / 客户档案及全景</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <ActionButton rule-id="file.export" label="受控导出" plain @click="exportOpen = true" />
        <ActionButton rule-id="customer.create" label="登记客户" test-id="create-customer-btn" @click="openCreate" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G09', 'B2-FE-G12', 'B2-FE-G13']" />

    <div class="panel">
      <div class="query-bar">
        <el-select v-model="lifecycleFilter" clearable placeholder="生命周期" class="small" style="width: 130px" @change="page = 1">
          <el-option v-for="s in ['prospect', 'intention', 'won', 'lost', 'dormant']" :key="s" :label="enumLabel(s)" :value="s" />
        </el-select>
        <el-select v-model="ownershipFilter" clearable placeholder="归属（私海/公海）" class="small" style="width: 130px" @change="page = 1">
          <el-option label="私海 private" value="private" />
          <el-option label="公海 pool" value="pool" />
        </el-select>
        <el-select v-model="riskFilter" clearable placeholder="风险状态" class="small" style="width: 130px" @change="page = 1">
          <el-option v-for="s in ['normal', 'watch', 'limited', 'blocked']" :key="s" :label="enumLabel(s)" :value="s" />
        </el-select>
        <el-input v-model="keyword" clearable placeholder="搜索客户编码 / 名称 / 简称" @input="page = 1" />
        <el-checkbox v-model="showRecycled" data-test="recycle-bin-toggle">{{ showRecycled ? '正在查看回收站（只读）' : '查看回收站（deleted_at）' }}</el-checkbox>
      </div>

      <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

      <el-table v-if="paged.items.length || loading" :data="paged.items" v-loading="loading" row-key="id">
        <el-table-column label="客户名称 / 编码" min-width="210" fixed="left">
          <template #default="{ row }">
            <el-button link type="primary" style="font-weight: 600" :data-test="`customer-name-${row.id}`" @click="openDetail(row)">{{ row.name }}</el-button>
            <div class="mono muted" style="font-size: 11px">{{ row.code }} · {{ enumLabel(row.kind) }}</div>
            <el-tag v-if="row.merged_to" size="small" type="info">已合并</el-tag>
          </template>
        </el-table-column>
        <el-table-column label="生命周期 / 归属" width="175">
          <template #default="{ row }">
            <StatusPill :value="row.lifecycle" :label="enumLabel(row.lifecycle)" />
            <StatusPill :value="row.ownership" :label="enumLabel(row.ownership)" style="margin-left: 4px" />
          </template>
        </el-table-column>
        <el-table-column label="合作 / 风险" width="170">
          <template #default="{ row }">
            <StatusPill :value="row.cooperation || 'normal'" :label="enumLabel(row.cooperation || 'normal')" />
            <StatusPill :value="row.risk || 'normal'" :label="enumLabel(row.risk || 'normal')" style="margin-left: 4px" />
          </template>
        </el-table-column>
        <el-table-column label="负责人" min-width="130"><template #default="{ row }"><span class="mono">{{ str(row, 'owner_id').slice(0, 8) || '公海无负责人' }}</span></template></el-table-column>
        <el-table-column label="下次跟进 / 回收" min-width="165"><template #default="{ row }">{{ formatDateTime(str(row, 'next_due_at')) }}</template></el-table-column>
        <el-table-column label="操作" width="210" fixed="right">
          <template #default="{ row }">
            <div class="actions-row">
              <el-button size="small" type="primary" link @click="openDetail(row)">客户全景</el-button>
              <el-button size="small" link @click="router.push({ path: '/crm/follows', query: { customer: str(row, 'id') } })">写跟进</el-button>
            </div>
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock
        v-else
        :filter-empty="Boolean(lifecycleFilter || ownershipFilter || riskFilter || keyword) || showRecycled"
        :description="showRecycled ? '回收站暂无已回收客户' : '暂无可见客户档案（受销售数据范围 self_and_collab 或协作范围约束）'"
        :can-create="ctx.canDo('customer.create') && !showRecycled"
        create-label="登记客户"
        @clear="lifecycleFilter = ''; ownershipFilter = ''; riskFilter = ''; keyword = ''; showRecycled = false"
        @create="openCreate"
      />
      <div v-if="filtered.length" class="pager-bar">
        <el-pagination v-model:current-page="page" v-model:page-size="pageSize" :total="filtered.length" :page-sizes="[20, 40, 50]" layout="total, sizes, prev, pager, next" @size-change="page = 1" />
      </div>
    </div>

    <!-- 新建客户 -->
    <el-dialog v-model="createOpen" title="登记企业/个人客户（API-02-007）" width="600px" style="max-width: calc(100vw - 32px)" data-test="create-customer-dialog">
      <ErrorBanner :error="createError" title="登记失败（保留非敏感输入）" @close="createError = null" />
      <div v-if="createPrecheck" class="field-error-msg" role="alert">{{ createPrecheck }}</div>
      <el-form label-position="top" style="margin-top: 8px" @submit.prevent="submitCreate">
        <div style="display: grid; grid-template-columns: 2fr 1fr; gap: 12px">
          <el-form-item label="客户全称 name（≤180）" required><el-input v-model="createForm.name" maxlength="180" data-test="customer-name-input" /></el-form-item>
          <el-form-item label="客户类型 kind" required><el-select v-model="createForm.kind" style="width: 100%"><el-option v-for="k in CUSTOMER_KINDS" :key="k.value" :label="k.label" :value="k.value" /></el-select></el-form-item>
        </div>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="客户来源 source（必填）"><el-input v-model="createForm.source" maxlength="64" data-test="customer-source-input" /></el-form-item>
          <el-form-item label="统一社会信用代码 credit_code（选填）"><el-input v-model="createForm.credit_code" maxlength="32" placeholder="重复将返回 409 02_007_CREDIT" data-test="customer-credit-input" /></el-form-item>
        </div>
        <el-form-item label="上级集团 parent_id（可选，须在当前可见客户范围内）">
          <el-select v-model="createForm.parent_id" clearable filterable style="width: 100%">
            <el-option v-for="c in customers.filter((x) => !x.deleted_at)" :key="str(c, 'id')" :value="str(c, 'id')" :label="`${str(c, 'code')} · ${str(c, 'name')}`" />
          </el-select>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="createSaving" @click="createOpen = false">取消</el-button>
        <ActionButton rule-id="customer.create" label="确认登记客户" :loading="createSaving" test-id="submit-customer-btn" @click="submitCreate" />
      </template>
    </el-dialog>

    <!-- 客户全景抽屉 -->
    <el-drawer v-model="detailOpen" :title="`客户全景 · ${str(detailCustomer, 'name')}`" size="900px" data-test="customer-detail-drawer">
      <template v-if="detailCustomer">
        <div class="cust-header">
          <div class="actions-row">
            <StatusPill :value="detailCustomer.lifecycle" :label="`生命周期：${enumLabel(detailCustomer.lifecycle)}`" />
            <StatusPill :value="detailCustomer.ownership" :label="`归属：${enumLabel(detailCustomer.ownership)}`" />
            <StatusPill :value="detailCustomer.cooperation || 'normal'" :label="`合作：${enumLabel(detailCustomer.cooperation || 'normal')}`" />
            <StatusPill :value="detailCustomer.risk || 'normal'" :label="`风险：${enumLabel(detailCustomer.risk || 'normal')}`" />
            <StatusPill :value="detailCustomer.service_state || 'none'" :label="`服务汇总（只读）：${enumLabel(detailCustomer.service_state || 'none')}`" />
            <el-tag v-if="detailCustomer.deleted_at" size="small" type="danger">回收站（deleted_at）</el-tag>
          </div>
          <div class="actions-row" style="margin-top: 10px">
            <ActionButton rule-id="customer.update" label="修改资料" plain @click="openEdit" />
            <el-button size="small" plain @click="router.push({ path: '/crm/follows', query: { customer: str(detailCustomer, 'id'), create: '1' } })">写跟进</el-button>
            <el-button size="small" plain @click="router.push({ path: '/crm/opportunities', query: { customer: str(detailCustomer, 'id'), create: '1' } })">建商机</el-button>
            <el-button size="small" plain @click="router.push({ path: '/crm/quotes', query: { customer: str(detailCustomer, 'id') } })">新报价</el-button>
            <el-button v-if="session.can('api.12.087')" size="small" type="primary" plain data-test="customer-g14-ai-btn" @click="openCustomerG14">从本记录问 AI</el-button>
            <el-button size="small" plain disabled title="合同起草属模块 03 B3，未开放">建合同（B3 未开放）</el-button>
            <ActionButton rule-id="customer.protect" label="申请保护" plain @click="openProtect" />
            <el-button v-if="canAnyCustomerTransition" size="small" type="warning" plain data-test="open-cust-trans-btn" @click="openCustTransitions">五维状态流转</el-button>
            <ActionButton rule-id="crmMerge.submit" label="提交合并申请" plain test-id="customer-merge-entry-btn" @click="router.push({ path: '/crm/ownership', query: { action: 'merge', customer: str(detailCustomer, 'id') } })" />
            <ActionButton rule-id="customer.deleteRequest" label="删除申请（进回收站）" danger plain @click="deleteOpen = true" />
          </div>
          <div class="muted" style="font-size: 12px; margin-top: 8px">row_version=v{{ detailCustomer.row_version }} · 负责人 {{ detailCustomer.owner_id || '无' }} · 五维状态请通过「五维状态流转」按 SM0202-1/2/3/4 精确尾码变更（服务维只读不可手工改）</div>
        </div>

        <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

        <el-tabs v-model="activeTab" style="margin-top: 12px">
          <el-tab-pane label="全景摘要与联系人" name="overview">
            <div v-if="overviewLoading" class="muted">正在读取客户全景接口（API-02-008）…</div>
            <el-alert v-else-if="overviewForbidden" type="warning" :closable="false" title="无权查看该客户全景（全景仅限负责人或获授权协作人；403 已停止重复请求）" style="margin-bottom: 12px" data-test="overview-forbidden" />
            <template v-else-if="overview">
              <el-descriptions :column="2" size="small" border style="margin-bottom: 12px">
                <el-descriptions-item label="全景接口企业名">{{ overview.name }}</el-descriptions-item>
                <el-descriptions-item label="全景生命周期">{{ enumLabel(overview.lifecycle) }}</el-descriptions-item>
                <el-descriptions-item label="合同列表（B3）">空（后端当前固定返回空数组，非财务已结清证明）</el-descriptions-item>
                <el-descriptions-item label="未收/欠款汇总">{{ overview.outstanding === null || overview.outstanding === undefined ? '—（模块 06 B4 未接入，显示无数据而非 0）' : formatMoney(overview.outstanding) }}</el-descriptions-item>
              </el-descriptions>
              <h4 style="margin-bottom: 8px">全景联系人（接口专用脱敏 masked 字段，绝不反查明文）</h4>
              <div class="ov-contacts">
                <div v-for="(c, i) in (Array.isArray(overview.contacts) ? overview.contacts : [])" :key="i" class="ov-contact-card">
                  <strong>{{ asRow(c).name }}</strong>
                  <div style="margin-top: 6px"><RecordField field="contact" :value="asRow(c).masked" /></div>
                </div>
              </div>
            </template>

            <el-divider content-position="left">客户-联系人关系（子区块独立鉴权）</el-divider>
            <el-alert v-if="subForbidden.relations" type="info" :closable="false" title="当前账号无客户关系列表查看权限（403）" />
            <el-table v-else :data="subData.relations || []" size="small" border>
              <el-table-column label="联系人" min-width="140"><template #default="{ row }">{{ str((subData.contacts || []).find((x) => str(x, 'id') === str(row, 'contact_id')) || {}, 'name') || row.contact_id }}</template></el-table-column>
              <el-table-column prop="roles" label="角色" min-width="150"><template #default="{ row }">{{ Array.isArray(row.roles) ? row.roles.map((r: unknown) => enumLabel(r)).join('、') : '—' }}</template></el-table-column>
              <el-table-column label="主联系人" width="100"><template #default="{ row }">{{ row.main_flag ? '是' : '否' }}</template></el-table-column>
              <el-table-column label="在职关系" width="110"><template #default="{ row }"><StatusPill :value="row.employment" :label="enumLabel(row.employment)" /></template></el-table-column>
            </el-table>
            <p class="muted" style="font-size: 12px; margin-top: 6px">联系人资料/渠道修改与在职离职流转请前往「联系人与企业关系」页操作；标签/回收站恢复未挂载说明见页面顶部边界台账。</p>

            <el-divider content-position="left">基础资料只读明细</el-divider>
            <el-descriptions :column="2" size="small" border>
              <el-descriptions-item label="行业">{{ detailCustomer.industry || '—' }}</el-descriptions-item>
              <el-descriptions-item label="规模">{{ detailCustomer.scale || '—' }}</el-descriptions-item>
              <el-descriptions-item label="地区">{{ detailCustomer.region || '—' }}</el-descriptions-item>
              <el-descriptions-item label="地址 address"><RecordField field="address" :value="detailCustomer.address" /></el-descriptions-item>
              <el-descriptions-item label="信用代码 credit_code"><RecordField field="credit_code" :value="detailCustomer.credit_code" /></el-descriptions-item>
              <el-descriptions-item label="首次来源">{{ detailCustomer.first_source }}</el-descriptions-item>
            </el-descriptions>
          </el-tab-pane>

          <el-tab-pane label="商机" name="opps">
            <el-alert v-if="subForbidden.opps" type="warning" :closable="false" title="无商机查看权限" />
            <el-table v-else :data="subData.opps || []" size="small" border>
              <el-table-column prop="code" label="编码" width="150" />
              <el-table-column prop="name" label="商机名称" min-width="160" />
              <el-table-column label="预计金额" width="130"><template #default="{ row }"><RecordField field="expected" :value="row.expected" /></template></el-table-column>
              <el-table-column label="状态" width="100"><template #default="{ row }"><StatusPill :value="row.state" :label="enumLabel(row.state)" /></template></el-table-column>
            </el-table>
          </el-tab-pane>

          <el-tab-pane label="报价" name="quotes">
            <el-alert v-if="subForbidden.quotes" type="warning" :closable="false" title="无报价查看权限" />
            <el-table v-else :data="subData.quotes || []" size="small" border>
              <el-table-column prop="code" label="报价编号" width="150" />
              <el-table-column label="版本" width="70"><template #default="{ row }">V{{ row.revision }}</template></el-table-column>
              <el-table-column label="总价" width="130"><template #default="{ row }">{{ formatMoney(row.total) }}</template></el-table-column>
              <el-table-column label="状态" width="110"><template #default="{ row }"><StatusPill :value="row.status" :label="enumLabel(row.status)" /></template></el-table-column>
              <el-table-column prop="valid_until" label="有效期" width="120" />
            </el-table>
          </el-tab-pane>

          <el-tab-pane label="跟进记录" name="follows">
            <div v-for="f in (subData.follows || [])" :key="str(f, 'id')" style="border-bottom: 1px solid #eef2f7; padding: 8px 0">
              <div class="actions-row" style="font-size: 12px"><strong>{{ enumLabel(f.method) }} · {{ f.outcome }}</strong><el-tag size="small" :type="f.is_valid ? 'success' : 'info'">{{ f.is_valid ? '有效沟通' : '非有效沟通' }}</el-tag></div>
              <div style="margin-top: 4px; font-size: 13px">{{ f.body }}</div>
              <div class="muted" style="font-size: 11px">{{ formatDateTime(str(f, 'happened_at')) }}</div>
            </div>
            <EmptyBlock v-if="!(subData.follows || []).length" description="暂无可见跟进记录" />
          </el-tab-pane>

          <el-tab-pane label="保护与协作" name="protections">
            <h4 style="margin-bottom: 8px">保护期（SM0215-1 派生状态按当前时间计算）</h4>
            <el-table :data="subData.protections || []" size="small" border>
              <el-table-column prop="reason" label="原因" min-width="180" />
              <el-table-column label="起止时间" min-width="210"><template #default="{ row }">{{ formatDateTime(str(row, 'starts_at')) }} ~ {{ formatDateTime(str(row, 'ends_at')) }}</template></el-table-column>
              <el-table-column label="派生状态" width="110"><template #default="{ row }"><StatusPill :value="deriveTermState(row.starts_at, row.ends_at, row.revoked_at, Date.now())" :label="enumLabel(deriveTermState(row.starts_at, row.ends_at, row.revoked_at, Date.now()))" /></template></el-table-column>
            </el-table>
            <el-button size="small" link @click="loadTabData('collabs')">加载协作列表</el-button>
            <h4 style="margin: 12px 0 8px">协作关系（协作不自动产生提成）</h4>
            <el-table :data="subData.collabs || []" size="small" border>
              <el-table-column label="协作员工" min-width="140"><template #default="{ row }"><span class="mono">{{ row.employee_id }}</span></template></el-table-column>
              <el-table-column prop="role" label="职责" width="120" />
              <el-table-column label="权限项" min-width="140"><template #default="{ row }">{{ Array.isArray(row.grants) ? row.grants.join(',') : '—' }}</template></el-table-column>
              <el-table-column label="有效期状态" width="110"><template #default="{ row }"><StatusPill :value="deriveTermState(row.starts_at, row.ends_at, row.revoked_at, Date.now())" :label="enumLabel(deriveTermState(row.starts_at, row.ends_at, row.revoked_at, Date.now()))" /></template></el-table-column>
            </el-table>
          </el-tab-pane>

          <el-tab-pane label="标签" name="tags">
            <el-alert type="info" :closable="false" title="G30 标签增删 API-02-140 未挂载（B2-FE-G13），仅只读展示已绑定标签" style="margin-bottom: 10px" />
            <div class="actions-row">
              <el-tag v-for="ct in (subData.customerTags || [])" :key="str(ct, 'id')" size="small">
                {{ str((subData.tags || []).find((t) => str(t, 'id') === str(ct, 'tag_id')) || {}, 'name') || str(ct, 'tag_id').slice(0, 8) }}
              </el-tag>
              <span v-if="!(subData.customerTags || []).length" class="muted">暂无标签</span>
            </div>
          </el-tab-pane>

          <el-tab-pane label="合同 / 财务 / 项目 / 工单 / 资产（未交付）" name="unbuilt">
            <el-empty description="所属模块未交付（合同 B3 / 财务与回款 B4 / 产品与软件资产 B4 / 工单 B3）——按权限与批次边界不显示 0 金额，也不伪造记录列表" />
          </el-tab-pane>
        </el-tabs>
      </template>
    </el-drawer>

    <!-- 修改资料 -->
    <el-drawer v-model="editOpen" title="修改客户基础资料（API-02-031）" size="560px">
      <div v-if="editError" class="field-error-msg" role="alert">{{ editError }}</div>
      <el-alert type="info" :closable="false" show-icon title="PATCH 字段边界" description="仅允许 name/short_name/industry/scale/region；状态、归属 owner_id、成交时间、汇总金额与 credit_code/license_id 不在 PatchCustomer DTO 中（B2-FE-G12）。" style="margin: 10px 0 14px" />
      <el-form label-position="top">
        <el-form-item label="客户名称 name"><el-input v-model="editForm.name" maxlength="180" data-test="edit-cust-name" /></el-form-item>
        <el-form-item label="简称 short_name"><el-input v-model="editForm.short_name" maxlength="100" /></el-form-item>
        <el-form-item label="行业 industry"><el-input v-model="editForm.industry" maxlength="100" /></el-form-item>
        <el-form-item label="规模 scale"><el-input v-model="editForm.scale" maxlength="100" /></el-form-item>
        <el-form-item label="地区 region"><el-input v-model="editForm.region" maxlength="100" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="editOpen = false">取消</el-button>
        <ActionButton rule-id="customer.update" label="保存变更" :loading="editSaving" test-id="submit-cust-edit" @click="submitEdit" />
      </template>
    </el-drawer>

    <!-- 申请保护 -->
    <el-dialog v-model="protectOpen" title="申请客户保护（API-02-012）" width="520px">
      <div v-if="protectError" class="field-error-msg" role="alert">{{ protectError }}</div>
      <el-form label-position="top" @submit.prevent="submitProtect">
        <el-form-item label="保护开始时间 starts_at"><el-date-picker v-model="protectStart" type="datetime" value-format="YYYY-MM-DDTHH:mm" style="width: 100%" /></el-form-item>
        <el-form-item label="保护截止时间 ends_at（须晚于开始）"><el-date-picker v-model="protectEnd" type="datetime" value-format="YYYY-MM-DDTHH:mm" style="width: 100%" /></el-form-item>
        <el-form-item label="保护原因（1~500 字）" required><el-input v-model="protectReason" type="textarea" :rows="3" maxlength="500" data-test="protect-reason" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="protectOpen = false">取消</el-button>
        <ActionButton rule-id="customer.protect" label="提交保护申请" test-id="submit-protect-btn" @click="submitProtect" />
      </template>
    </el-dialog>

    <!-- 删除申请 -->
    <el-dialog v-model="deleteOpen" title="申请客户删除（进回收站复核）" width="500px">
      <el-alert type="warning" :closable="false" show-icon title="非物理删除" description="提交后创建 crm_review(kind=delete, state=pending) 复核单；主管裁定通过后服务端仅写入 deleted_at 进入回收站，绝不物理删除。恢复接口当前未挂载（B2-FE-G13）。" style="margin-bottom: 12px" />
      <el-input v-model="deleteReason" type="textarea" :rows="3" maxlength="500" placeholder="填写申请删除的原因（1~500 字）" data-test="cust-delete-reason" />
      <template #footer>
        <el-button @click="deleteOpen = false">取消</el-button>
        <ActionButton rule-id="customer.deleteRequest" label="提交删除复核申请" :disabled-reason="!deleteReason.trim() ? '请填写原因' : ''" @click="submitDeleteRequest" />
      </template>
    </el-dialog>

    <ExportCsvDialog v-model="exportOpen" object-type="crm-customer" object-label="客户档案" />

    <!-- 客户五维流转弹窗 -->
    <el-dialog v-model="custTransOpen" :title="`客户五维状态流转 · ${str(detailCustomer, 'name')}`" width="820px" style="max-width: calc(100vw - 32px)" data-test="customer-transition-dialog">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />
      <div class="cust-dim-current actions-row" style="margin-bottom: 10px">
        <el-tag size="small">生命周期：{{ enumLabel(detailCustomer?.lifecycle) }}</el-tag>
        <el-tag size="small" type="info">归属：{{ enumLabel(detailCustomer?.ownership) }}</el-tag>
        <el-tag size="small" type="warning">合作：{{ enumLabel(detailCustomer?.cooperation || 'normal') }}</el-tag>
        <el-tag size="small" type="danger">风险：{{ enumLabel(detailCustomer?.risk || 'normal') }}</el-tag>
      </div>
      <div class="cust-dim-grid">
        <div v-for="grp in [
          { key: 'lifecycle', label: '生命周期 SM0202-1' },
          { key: 'ownership', label: '归属 SM0202-2' },
          { key: 'cooperation', label: '合作 SM0202-3' },
          { key: 'risk', label: '风险 SM0202-4' },
        ]" :key="grp.key" class="cust-dim-box">
          <div style="font-weight: 600; margin-bottom: 8px; font-size: 13px">{{ grp.label }}</div>
          <div class="actions-row" style="flex-direction: column; align-items: stretch; gap: 6px">
            <template v-for="opt in groupedCustOpts(grp.key)" :key="opt.act">
              <ActionButton
                :rule-id="opt.ruleId"
                :label="opt.label"
                size="small"
                :danger="opt.danger"
                :type="custTransOpt?.act === opt.act ? (opt.danger ? 'danger' : 'primary') : (opt.danger ? 'danger' : 'info')"
                :plain="custTransOpt?.act !== opt.act"
                :test-id="`cust-trans-opt-${opt.act}`"
                @click="pickCustOpt(opt)"
              />
            </template>
            <span v-if="!groupedCustOpts(grp.key).length" class="muted" style="font-size: 12px">当前状态无可执行流转边</span>
          </div>
        </div>
      </div>

      <el-divider content-position="left">提交参数（CustomerActionReq 白名单：reason / evidence_ids / receiver_id）</el-divider>
      <div v-if="custTransError" class="field-error-msg" role="alert" data-test="cust-trans-error">{{ custTransError }}</div>
      <template v-if="custTransOpt">
        <p style="font-size: 13px; margin: 0 0 8px">已选动作：<strong>{{ custTransOpt.label }}</strong>（<code class="mono">{{ custTransOpt.act }}</code>，维度 {{ custTransOpt.dimLabel }} → 目标状态见服务端返回）</p>
        <el-form label-position="top" @submit.prevent="submitCustTransition">
          <el-form-item label="操作原因 reason（必填，1~500 字）" required>
            <el-input v-model="custTransReason" type="textarea" :rows="2" maxlength="500" data-test="cust-trans-reason" />
          </el-form-item>
          <el-form-item :label="custTransOpt.needsEvidence ? '事实依据 evidence_ids（必填，多个 UUID 用逗号或空格分隔）' : '事实依据 evidence_ids（可选，多个 UUID 用逗号分隔）'">
            <el-input v-model="custTransEvidence" class="mono" placeholder="如已上传的凭证文件 UUID（仅真实证据 UUID，不伪造占位）" data-test="cust-trans-evidence" />
          </el-form-item>
          <el-form-item :label="custTransOpt.needsReceiver ? '指定责任人 receiver_id（员工 UUID，留空默认当前员工）' : '指定责任人 receiver_id（可选，仅归属流转生效）'">
            <el-select v-model="custTransReceiver" filterable allow-create clearable placeholder="默认当前登录员工（或选择在职员工）" style="width: 100%" data-test="cust-trans-receiver">
              <el-option v-for="e in employees" :key="str(e, 'id')" :value="str(e, 'id')" :label="`${str(e, 'name')}（${str(e, 'staff_no')}）`" />
            </el-select>
          </el-form-item>
        </el-form>
      </template>
      <p v-else class="muted" style="font-size: 13px">请在上方四个维度卡片中选择一项要执行的流转动作。</p>
      <template #footer>
        <el-button @click="custTransOpen = false">关闭</el-button>
        <el-button type="primary" :loading="custTransSaving" :disabled="!custTransOpt || !custTransReason.trim()" data-test="submit-cust-trans" @click="submitCustTransition">确认执行流转</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<style scoped>
.cust-header {
  background: #f8faff;
  border: 1px solid var(--color-border);
  border-radius: 8px;
  padding: 14px;
}
.ov-contacts {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
  gap: 10px;
}
.ov-contact-card {
  border: 1px solid #e2e8f0;
  border-radius: 8px;
  padding: 10px 12px;
  background: #fff;
}
.cust-dim-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
  gap: 10px;
}
.cust-dim-box {
  border: 1px solid var(--color-border);
  border-radius: 8px;
  padding: 10px;
  background: #fafcff;
}
</style>
