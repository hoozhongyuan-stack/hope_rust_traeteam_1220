<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import B3ActionDialog, { type B3ActionPayload } from '@/components/b3/B3ActionDialog.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import { useSessionStore } from '@/stores/session'
import { useB3Context } from '@/composables/b3Context'
import { ctApi } from '@/lib/apiB3'
import { asRows, str, type Row } from '@/lib/b2Types'
import {
  A4_PAYMENT_NOTE,
  B4_NOT_CONNECTED,
  DEFERRED_FEATURES,
  TBD_40_CONFIRM_NOTE,
  b3Tone,
  buildActionBody,
  buildVersionBody,
  describeB3Error,
  errText,
  lockedVersionCreateReason,
  lockedVersionOf,
  moneyOrMasked,
  paymentTermFacts,
  textOrMasked,
  versionActions,
  versionLabel,
  type B3ActionOption,
  type VersionFormInput,
} from '@/lib/b3Logic'

const session = useSessionStore()
const ctx = useB3Context()
const route = useRoute()

const filters = reactive({ contractId: '', priorId: '', state: '' })
const items = ref<Row[]>([])
const hasMore = ref(false)
const nextCursor = ref<string | null>(null)
const loading = ref(false)
const loadedOnce = ref(false)
const listError = ref<unknown>(null)
const denied = ref(false)

const selectedId = ref('')
const detail = ref<Row | null>(null)
const detailError = ref('')
const detailForbidden = ref('')
const detailLoading = ref(false)
const lines = ref<Row[]>([])
const quoteUses = ref<Row[]>([])
const contract = ref<Row | null>(null)

const actionDialog = reactive({ visible: false, option: null as B3ActionOption | null })

const createVisible = ref(false)
const formError = ref('')
const saving = ref(false)

function emptyLine() {
  return {
    stableKey: '',
    quoteLineId: '',
    title: '标准版软件授权',
    pricing: '固定',
    unit: '套',
    qty: '1',
    unitPrice: '100000.00',
    taxRate: '0.06',
    workScopeText: '{"scope":"标准版授权"}',
  }
}

const form = reactive({
  contractId: '',
  parties: { seller: '本方签约主体', buyer: '客户签约主体', signersText: '甲方法定代表人,乙方法定代表人' },
  lines: [emptyLine()],
  effectiveRule: { mode: 'all', eventsText: 'signed', firstAmount: '', effectiveOn: '' },
  paymentTerms: [
    { installment: 1, amount: '50000.00', trigger: '生效', termDays: 0 },
    { installment: 2, amount: '30000.00', trigger: '上线', termDays: 0 },
    { installment: 3, amount: '15000.00', trigger: '验收', termDays: 0 },
    { installment: 4, amount: '5000.00', trigger: '质保结束', termDays: 0 },
  ],
  serviceTerms: { startEvent: 'acceptance', months: 12, exceptionsText: '' },
})

const lockedVersion = ref<Row | null>(null)
const guardContractId = ref('')
const lockedCreateReason = computed(() => lockedVersionCreateReason(lockedVersion.value))

const canCreate = () => ctx.canDo('ct.version.create')

/** 检测合同是否存在锁定送签版本：存在则不可编制新版本（409 03_003_GUARD），提示走换版/废止审批，不提供自动作废入口。 */
async function refreshLockedGuard(cidOverride?: string) {
  const cid = (cidOverride ?? form.contractId ?? filters.contractId ?? '').trim()
  if (!cid) {
    lockedVersion.value = null
    guardContractId.value = ''
    return
  }
  try {
    const res = await ctApi.listVersions({ contract_id: cid, limit: 50 })
    lockedVersion.value = lockedVersionOf(res.items)
    guardContractId.value = cid
  } catch {
    lockedVersion.value = null
    guardContractId.value = ''
  }
}

const actions = computed<B3ActionOption[]>(() => (detail.value ? versionActions(detail.value) : []))
const facts = computed(() => paymentTermFacts(detail.value, contract.value))
const canReadDetail = () => session.can('API-03-049')

function queryOf(cursor?: string | null): Record<string, string | number> {
  const q: Record<string, string | number> = { limit: 20 }
  if (filters.contractId.trim()) q.contract_id = filters.contractId.trim()
  if (filters.priorId.trim()) q.prior_id = filters.priorId.trim()
  if (filters.state) q.state = filters.state
  if (cursor) q.cursor = cursor
  return q
}

async function load(reset = true) {
  if (!session.can('API-03-037')) {
    denied.value = true
    items.value = []
    return
  }
  denied.value = false
  loading.value = true
  listError.value = null
  try {
    const res = await ctApi.listVersions(queryOf(reset ? null : nextCursor.value))
    items.value = reset ? res.items : [...items.value, ...res.items]
    hasMore.value = res.hasMore
    nextCursor.value = res.nextCursor
    loadedOnce.value = true
  } catch (err) {
    listError.value = err
    if (reset) items.value = []
  } finally {
    loading.value = false
  }
}

async function loadMore() {
  if (!hasMore.value || loading.value) return
  await load(false)
}

function resetFilters() {
  filters.contractId = ''
  filters.priorId = ''
  filters.state = ''
  void load(true)
}

async function openDetail(id: string) {
  detailError.value = ''
  detailForbidden.value = ''
  if (!canReadDetail()) {
    detailForbidden.value = '当前账号缺少 API-03-049（版本详情读取），不发起详情请求。'
    detail.value = null
    return
  }
  selectedId.value = id
  detailLoading.value = true
  try {
    const v = await ctApi.getVersion(id)
    detail.value = v
    const [lRes, cRes] = await Promise.all([
      ctApi.listLines({ version_id: id, limit: 100 }).catch(() => ({ items: [] as Row[] })),
      ctApi.getContract(str(v, 'contract_id')).catch(() => ({}) as Row),
    ])
    lines.value = lRes.items
    contract.value = Object.keys(cRes).length ? cRes : null
    const uses: Row[] = []
    for (const l of lines.value) {
      const r = await ctApi.listQuoteUses({ line_id: str(l, 'id'), limit: 10 }).catch(() => ({ items: [] as Row[] }))
      uses.push(...r.items)
    }
    quoteUses.value = uses
  } catch (err) {
    detail.value = null
    detailError.value = describeB3Error(err as { status?: number; code?: string; message?: string })
  } finally {
    detailLoading.value = false
  }
}

async function refreshDetail() {
  if (selectedId.value) await openDetail(selectedId.value)
}

async function openCreate() {
  if (!canCreate()) {
    ElMessage.warning('当前账号缺少 API-03-003（编制合同版本）权限点。')
    return
  }
  await refreshLockedGuard(filters.contractId)
  if (lockedVersion.value) {
    ElMessage.warning(lockedCreateReason.value)
    return
  }
  formError.value = ''
  form.contractId = filters.contractId.trim()
  form.parties = { seller: '本方签约主体', buyer: '客户签约主体', signersText: '甲方法定代表人,乙方法定代表人' }
  form.lines = [emptyLine()]
  form.effectiveRule = { mode: 'all', eventsText: 'signed', firstAmount: '', effectiveOn: '' }
  form.paymentTerms = [
    { installment: 1, amount: '50000.00', trigger: '生效', termDays: 0 },
    { installment: 2, amount: '30000.00', trigger: '上线', termDays: 0 },
    { installment: 3, amount: '15000.00', trigger: '验收', termDays: 0 },
    { installment: 4, amount: '5000.00', trigger: '质保结束', termDays: 0 },
  ]
  form.serviceTerms = { startEvent: 'acceptance', months: 12, exceptionsText: '' }
  createVisible.value = true
}

function addLine() {
  form.lines.push({
    stableKey: '',
    quoteLineId: '',
    title: '',
    pricing: '固定',
    unit: '套',
    qty: '1',
    unitPrice: '0.00',
    taxRate: '0.06',
    workScopeText: '{}',
  })
}

function removeLine(idx: number) {
  if (form.lines.length <= 1) return
  form.lines.splice(idx, 1)
}

function addTerm() {
  const next = form.paymentTerms.reduce((m, t) => Math.max(m, Number(t.installment) || 0), 0) + 1
  form.paymentTerms.push({ installment: next, amount: '0.00', trigger: '生效', termDays: 0 })
}

function removeTerm(idx: number) {
  if (form.paymentTerms.length <= 1) return
  form.paymentTerms.splice(idx, 1)
}

async function submitCreate() {
  formError.value = ''
  const contractId = form.contractId.trim()
  if (lockedVersion.value && contractId === guardContractId.value) {
    formError.value = lockedCreateReason.value
    return
  }
  const input: VersionFormInput = {
    parties: form.parties,
    lines: form.lines,
    effectiveRule: form.effectiveRule,
    paymentTerms: form.paymentTerms,
    serviceTerms: form.serviceTerms,
  }
  const built = buildVersionBody(input)
  if (!built.ok) {
    formError.value = built.error || '表单校验未通过'
    return
  }
  saving.value = true
  try {
    const c = contract.value && str(contract.value, 'id') === contractId ? contract.value : await ctApi.getContract(contractId)
    const res = await ctx.runWrite<Row>({
      ruleId: 'ct.version.create',
      resource: 'ct-contract',
      id: contractId,
      row: c,
      localBody: { contract_id: contractId },
      labels: { contract_id: '合同 contract_id' },
      send: (version) => ctApi.createVersion(contractId, built.body, version),
      successText: '合同版本已编制（状态 draft；报价占用已预留，提交送审后进入审批）',
      throwOnError: true,
      onSuccess: async () => {
        contract.value = { ...c, row_version: (Number(c.row_version) || 1) + 1 }
      },
    })
    createVisible.value = false
    await load(true)
    const newId = res ? str(res, 'version_id') : ''
    if (newId) await openDetail(newId)
  } catch (err) {
    formError.value = describeB3Error(err as { status?: number; code?: string; message?: string })
  } finally {
    saving.value = false
  }
}

function openAction(option: B3ActionOption) {
  if (!detail.value) return
  if (!ctx.canDo(option.ruleId)) {
    ElMessage.warning(ctx.decisionOf(option.ruleId).reason)
    return
  }
  actionDialog.option = option
  actionDialog.visible = true
}

async function submitAction(payload: B3ActionPayload) {
  const option = actionDialog.option
  const v = detail.value
  if (!option || !v) return
  const built = buildActionBody({
    reason: payload.reason,
    evidenceText: payload.evidence_ids.join(','),
    approvalId: payload.approval_id || '',
    until: payload.until || '',
    conclusion: payload.conclusion || '',
  })
  if (!built.ok) throw new Error(built.error || '表单校验未通过')
  const id = str(v, 'id')
  const done = await ctx.runWrite({
    ruleId: option.ruleId,
    resource: 'ct-version',
    id,
    row: v,
    localBody: { state: v.state, revision: v.revision },
    labels: { state: '版本状态 state', revision: '修订 revision' },
    send: (version) => ctApi.transition('ct-version', id, option.act, built.body, version),
    successText: `${option.label}成功（${option.act}）`,
    throwOnError: true,
    onSuccess: async () => {
      await refreshDetail()
      await load(true)
    },
  })
  if (done === undefined) throw new Error('__B3_VERSION_HANDLED__')
}

onMounted(async () => {
  if (typeof route.query.contract_id === 'string') filters.contractId = route.query.contract_id
  await refreshLockedGuard(filters.contractId)
  if (typeof route.query.version_id === 'string') {
    await load(true)
    await openDetail(route.query.version_id)
    return
  }
  await load(true)
})
</script>

<template>
  <div class="b3-page">
    <PageHeader
      title="合同版本与标的"
      ui-code="UI-03-03"
      description="左侧版本、正文和标的行、右侧收款及服务条款；编制版本、送审与废止"
      extra-meta="REQ-03-1.1/1.2 / API-03-003/027/028/037/038/039/049"
    >
      <template #actions>
        <el-button type="primary" data-test="ver-create" :disabled="!canCreate() || Boolean(lockedVersion)" @click="openCreate">编制合同版本</el-button>
        <span v-if="lockedVersion" class="b3-inline-reason" data-test="ver-locked-guard-reason">{{ lockedCreateReason }}</span>
      </template>
    </PageHeader>

    <el-alert v-if="denied" type="error" :closable="false" show-icon data-test="ver-denied" title="当前账号无合同版本访问权限（API-03-037），未发起任何业务请求。" />

    <el-card shadow="never" style="margin-bottom: 12px">
      <div class="b3-filters">
        <el-input v-model="filters.contractId" placeholder="合同 contract_id" class="mono" data-test="ver-filter-contract" style="width: 260px" />
        <el-input v-model="filters.priorId" placeholder="前一版本 prior_id" class="mono" data-test="ver-filter-prior" style="width: 260px" />
        <el-select v-model="filters.state" placeholder="版本状态" clearable data-test="ver-filter-state" style="width: 150px">
          <el-option v-for="s in ['draft', 'review', 'locked', 'active', 'replaced', 'void']" :key="s" :label="versionLabel(s)" :value="s" />
        </el-select>
        <el-button type="primary" data-test="ver-search" @click="load(true)">查询</el-button>
        <el-button data-test="ver-reset" @click="resetFilters">重置筛选</el-button>
      </div>
    </el-card>

    <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

    <el-alert v-if="listError" type="error" :closable="false" show-icon :title="errText(listError)" style="margin-bottom: 12px" data-test="ver-list-error" />

    <el-card shadow="never" style="margin-bottom: 12px">
      <el-table v-loading="loading" :data="items" size="small" border data-test="ver-table">
        <el-table-column prop="revision" label="版本号" width="80" />
        <el-table-column label="状态" width="130">
          <template #default="{ row }"><el-tag size="small" :type="b3Tone(row.state)" :data-test="`ver-row-state-${row.revision}`">{{ versionLabel(row.state) }}</el-tag></template>
        </el-table-column>
        <el-table-column label="合同" min-width="160"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ row.contract_id }}</span></template></el-table-column>
        <el-table-column label="之前版本" min-width="140"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ row.prior_id ? String(row.prior_id).slice(0, 8) + '…' : '—' }}</span></template></el-table-column>
        <el-table-column prop="row_version" label="row_version" width="110" />
        <el-table-column prop="updated_at" label="更新时间" min-width="170" />
        <el-table-column label="操作" width="120">
          <template #default="{ row }">
            <el-button v-if="canReadDetail()" size="small" link type="primary" :data-test="`ver-open-${row.revision}`" @click="openDetail(row.id)">查看版本</el-button>
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock
        v-if="loadedOnce && !items.length && !loading"
        :filter-empty="Boolean(filters.contractId || filters.priorId || filters.state)"
        description="暂无合同版本"
        :can-create="canCreate()"
        create-label="编制合同版本"
        @clear="resetFilters"
        @create="openCreate"
      />
      <div v-if="hasMore" style="margin-top: 10px; text-align: center">
        <el-button :loading="loading" data-test="ver-load-more" @click="loadMore">加载更多</el-button>
      </div>
    </el-card>

    <el-alert v-if="detailForbidden" type="warning" :closable="false" show-icon :title="detailForbidden" data-test="ver-detail-forbidden" style="margin-bottom: 12px" />

    <el-card v-if="detail || detailError" v-loading="detailLoading" shadow="never" data-test="ver-detail-card">
      <template #header>
        <div class="actions-row" style="justify-content: space-between">
          <strong>版本详情与标的（API-03-049 / 038 / 039）</strong>
          <el-button size="small" text @click="detail = null">关闭详情</el-button>
        </div>
      </template>
      <el-alert v-if="detailError" type="error" :closable="false" show-icon :title="detailError" data-test="ver-detail-error" />
      <template v-else-if="detail">
        <div class="b3-status-band">
          <div class="b3-status-cell">
            <span class="muted" style="font-size: 12px">版本状态 state</span>
            <el-tag :type="b3Tone(detail.state)" data-test="ver-detail-state">{{ versionLabel(detail.state) }}</el-tag>
          </div>
          <el-tag type="info">修订 v{{ detail.revision }}</el-tag>
          <el-tag type="info">row_version v{{ detail.row_version }}</el-tag>
          <el-tag v-if="contract" :type="b3Tone(contract.legal_state)">合同法律状态：{{ contract.legal_state }}</el-tag>
        </div>

        <el-alert
          v-if="detail.state === 'locked'"
          type="warning"
          :closable="false"
          show-icon
          title="锁定送签版本不可直接编制新版本（服务端 409 03_003_GUARD）；请由主管走换版（SM0302-1-A03/A04）或废止（SM0303-1-A06/A07 审批+处置依据）后再编制，本页不提供自动作废入口。"
          style="margin-bottom: 10px"
          data-test="ver-locked-note"
        />
        <div class="actions-row" style="margin-bottom: 12px" data-test="ver-actions">
          <div v-for="opt in actions" :key="opt.act" class="b3-action-item">
            <el-button
              v-if="ctx.canDo(opt.ruleId)"
              size="small"
              :type="opt.danger ? 'danger' : 'primary'"
              plain
              :disabled="Boolean(opt.disabledReason)"
              :data-test="`ver-action-${opt.act}`"
              @click="openAction(opt)"
            >
              {{ opt.label }}
            </el-button>
            <span v-if="opt.needsApproval === 'optional'" class="b3-inline-reason" :data-test="`ver-suspend-hint-${opt.act}`">
              未携带已通过审批单时进入评审（review）挂起，待审批中心（B5）处理；不伪造通过。
            </span>
            <span v-else-if="opt.needsApproval === 'required'" class="b3-inline-reason" :data-test="`ver-approval-hint-${opt.act}`">
              需已通过审批单（审批中心 B5）；无审批凭据暂不能办理，不伪造通过。
            </span>
            <span v-if="opt.disabledReason" class="b3-inline-reason">{{ opt.disabledReason }}</span>
          </div>
          <span v-if="!actions.length" class="muted">当前版本状态无可用人工动作；审批人通过/驳回与系统生效/替代无模块 03 路由（TBD-43/54）。</span>
        </div>

        <el-alert
          v-if="detail.state === 'review'"
          type="warning"
          :closable="false"
          show-icon
          style="margin-bottom: 12px"
          data-test="ver-review-pending"
          title="版本评审中（挂起）：审批决定由审批中心（B5）处理，本页无通过/驳回路由（TBD-43）；不会伪造审批通过。"
        />

        <el-row :gutter="12">
          <el-col :xs="24" :lg="16">
            <h3 class="b3-h3">版本正文与金额</h3>
            <el-descriptions :column="2" size="small" border>
              <el-descriptions-item label="固定含税金额 fixed_amount"><span class="mono" data-test="ver-fixed">{{ moneyOrMasked(detail.fixed_amount) }}</span></el-descriptions-item>
              <el-descriptions-item label="浮动预计额 estimated_amount（不计固定额）"><span class="mono" data-test="ver-estimated">{{ moneyOrMasked(detail.estimated_amount) }}</span></el-descriptions-item>
              <el-descriptions-item label="未税金额 net_amount"><span class="mono">{{ moneyOrMasked(detail.net_amount) }}</span></el-descriptions-item>
              <el-descriptions-item label="税额 tax"><span class="mono">{{ moneyOrMasked(detail.tax) }}</span></el-descriptions-item>
              <el-descriptions-item label="折扣 discount"><span class="mono">{{ moneyOrMasked(detail.discount) }}</span></el-descriptions-item>
              <el-descriptions-item label="生效时间 effective_at">{{ textOrMasked(detail.effective_at) }}</el-descriptions-item>
              <el-descriptions-item label="审批单 approval_id"><span class="mono">{{ detail.approval_id || '—（无审批凭据/未消费）' }}</span></el-descriptions-item>
              <el-descriptions-item label="模板 template_id"><span class="mono">{{ detail.template_id || '—' }}</span></el-descriptions-item>
              <el-descriptions-item label="签约双方 parties" :span="2">
                <span class="mono" data-test="ver-parties">{{ textOrMasked(detail.parties) }}</span>
              </el-descriptions-item>
              <el-descriptions-item label="生效条件 effective_rule" :span="2">
                <span class="mono" data-test="ver-effective-rule">{{ textOrMasked(detail.effective_rule) }}</span>
              </el-descriptions-item>
              <el-descriptions-item label="服务条款 service_terms" :span="2">
                <span class="mono" data-test="ver-service-terms">{{ textOrMasked(detail.service_terms) }}</span>
              </el-descriptions-item>
              <el-descriptions-item label="签署件 signed_file_id" :span="2"><span class="mono">{{ detail.signed_file_id || '—' }}</span></el-descriptions-item>
              <el-descriptions-item label="创建/更新时间" :span="2">{{ detail.created_at }} / {{ detail.updated_at }}</el-descriptions-item>
            </el-descriptions>
            <p class="muted" style="font-size: 12px; margin-top: 6px">
              生效版本不可覆盖，同一合同同一时点仅一个当前生效版；discount/含税标识/valid_from/valid_until/requirements 等字段 API-03-003 未收入（TBD-46），仅只读展示已有值。比例分期、整单优惠、履约起止输入禁用并说明（TBD-46）。
            </p>

            <h3 class="b3-h3">标的明细（ct_line，API-03-038/050）</h3>
            <el-table :data="lines" size="small" border data-test="ver-lines">
              <el-table-column prop="line_no" label="行号" width="70" />
              <el-table-column prop="title" label="名称" min-width="160" />
              <el-table-column prop="pricing" label="计价" width="90" />
              <el-table-column prop="unit" label="单位" width="70" />
              <el-table-column label="数量" min-width="90"><template #default="{ row }"><span class="mono">{{ textOrMasked(row.qty) }}</span></template></el-table-column>
              <el-table-column label="单价" min-width="110"><template #default="{ row }"><span class="mono">{{ moneyOrMasked(row.unit_price) }}</span></template></el-table-column>
              <el-table-column label="税率" width="90"><template #default="{ row }"><span class="mono">{{ textOrMasked(row.tax_rate) }}</span></template></el-table-column>
              <el-table-column label="金额" min-width="110"><template #default="{ row }"><span class="mono" data-test="ver-line-amount">{{ moneyOrMasked(row.amount) }}</span></template></el-table-column>
              <el-table-column label="赠送" width="70"><template #default="{ row }">{{ row.gift ? '是' : '否' }}</template></el-table-column>
              <el-table-column label="报价行 quote_line_id" min-width="150"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ row.quote_line_id || '—' }}</span></template></el-table-column>
            </el-table>
            <p v-if="!lines.length" class="muted" style="font-size: 12px">暂无标的明细</p>

            <h3 class="b3-h3">报价占用（ct_quote_use，SM0305-1 只读）</h3>
            <el-table :data="quoteUses" size="small" border data-test="ver-quote-uses">
              <el-table-column label="报价行" min-width="170"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ row.quote_line_id }}</span></template></el-table-column>
              <el-table-column prop="state" label="状态（预留/生效/释放）" width="150" />
              <el-table-column label="金额" min-width="110"><template #default="{ row }"><span class="mono">{{ moneyOrMasked(row.amount) }}</span></template></el-table-column>
              <el-table-column prop="released_at" label="释放时间" min-width="150" />
            </el-table>
            <p v-if="!quoteUses.length" class="muted" style="font-size: 12px">暂无报价占用</p>
            <p class="muted" style="font-size: 12px">
              报价来源只读：仅展示来源报价行编号（报价版本 API-02-105 属销售团队读权，本页不修改报价）；过期/作废/非当前报价不可转合同；手选报价行与余额拦截由服务端校验（409 03_003_QUOTE_BALANCE）。
            </p>
          </el-col>

          <el-col :xs="24" :lg="8">
            <h3 class="b3-h3">收款及服务条款（只读约定，A4）</h3>
            <el-alert type="info" :closable="false" show-icon :title="A4_PAYMENT_NOTE" style="margin-bottom: 8px" data-test="ver-a4-note" />
            <el-table :data="facts" size="small" border data-test="ver-payment-terms">
              <el-table-column label="期次" width="60"><template #default="{ row }">{{ row.installment }}</template></el-table-column>
              <el-table-column label="金额" min-width="100"><template #default="{ row }"><span class="mono">{{ row.amount }}</span></template></el-table-column>
              <el-table-column prop="trigger" label="触发" width="90" />
              <el-table-column label="账期" width="70"><template #default="{ row }">{{ row.termDays }} 天</template></el-table-column>
            </el-table>
            <p v-if="!facts.length" class="muted" style="font-size: 12px">暂无收款节点约定</p>
            <el-descriptions :column="1" size="small" border style="margin-top: 8px">
              <el-descriptions-item label="收款派生状态 SM0302-4">
                <span data-test="ver-derived-payment">{{ B4_NOT_CONNECTED }}</span>
              </el-descriptions-item>
              <el-descriptions-item label="开票派生状态 SM0302-5">
                <span data-test="ver-derived-invoice">{{ B4_NOT_CONNECTED }}</span>
              </el-descriptions-item>
              <el-descriptions-item label="服务起算/质保/例外">
                <span class="mono">{{ textOrMasked(detail.service_terms) }}</span>
              </el-descriptions-item>
            </el-descriptions>
            <div class="actions-row" style="margin-top: 10px">
              <el-button size="small" disabled data-test="ver-deferred-export">导出 / 打印（未开放，TBD-48）</el-button>
              <el-button size="small" disabled data-test="ver-deferred-ratio">比例分期 / 整单优惠（TBD-46）</el-button>
            </div>
            <el-alert type="info" :closable="false" show-icon :title="TBD_40_CONFIRM_NOTE" style="margin-top: 8px" data-test="ver-tbd40-note" />
          </el-col>
        </el-row>
      </template>
    </el-card>

    <el-card shadow="never" style="margin-top: 12px">
      <template #header><strong>顺延与禁用能力说明（不冒充已实现）</strong></template>
      <div class="b3-deferred-list">
        <div v-for="f in DEFERRED_FEATURES" :key="f.key" class="b3-deferred-item">
          <el-button size="small" disabled :data-test="`ver-deferred-${f.key}`">{{ f.label }}（未开放）</el-button>
          <span class="muted">{{ f.reason }}</span>
        </div>
      </div>
    </el-card>

    <el-dialog v-model="createVisible" title="编制合同版本（API-03-003）" width="860px" style="max-width: calc(100vw - 32px); max-height: 88vh">
      <el-alert v-if="formError" type="error" :closable="false" show-icon :title="formError" style="margin-bottom: 12px" data-test="ver-form-error" />
      <el-alert
        v-if="lockedVersion"
        type="warning"
        :closable="false"
        show-icon
        :title="lockedCreateReason"
        style="margin-bottom: 12px"
        data-test="ver-locked-guard-dialog"
      />
      <el-form label-position="top">
        <el-form-item label="合同 contract_id（必填，If-Match 取合同 row_version）" required>
          <el-input v-model="form.contractId" class="mono" data-test="ver-form-contract" @blur="refreshLockedGuard()" />
        </el-form-item>
        <div class="b3-grid-3">
          <el-form-item label="甲方 seller" required><el-input v-model="form.parties.seller" data-test="ver-form-seller" /></el-form-item>
          <el-form-item label="乙方 buyer" required><el-input v-model="form.parties.buyer" data-test="ver-form-buyer" /></el-form-item>
          <el-form-item label="签署人（逗号分隔）"><el-input v-model="form.parties.signersText" data-test="ver-form-signers" /></el-form-item>
        </div>

        <h3 class="b3-h3">标的明细 lines（赠送行单价 0，金额为 0 且不产生应收节点）</h3>
        <div v-for="(l, idx) in form.lines" :key="idx" class="b3-line-card">
          <div class="b3-grid-3">
            <el-form-item label="名称" required><el-input v-model="l.title" :data-test="`ver-line-title-${idx}`" /></el-form-item>
            <el-form-item label="计价 pricing" required>
              <el-select v-model="l.pricing" :data-test="`ver-line-pricing-${idx}`">
                <el-option label="固定" value="固定" />
                <el-option label="按次" value="按次" />
                <el-option label="按人天" value="按人天" />
              </el-select>
            </el-form-item>
            <el-form-item label="单位 unit" required><el-input v-model="l.unit" :data-test="`ver-line-unit-${idx}`" /></el-form-item>
            <el-form-item label="数量 qty（>0）" required><el-input v-model="l.qty" :data-test="`ver-line-qty-${idx}`" class="mono" /></el-form-item>
            <el-form-item label="含税单价 unit_price" required><el-input v-model="l.unitPrice" :data-test="`ver-line-price-${idx}`" class="mono" /></el-form-item>
            <el-form-item label="税率 tax_rate（0~1）" required><el-input v-model="l.taxRate" :data-test="`ver-line-tax-${idx}`" class="mono" /></el-form-item>
            <el-form-item label="报价行 quote_line_id（可选）"><el-input v-model="l.quoteLineId" :data-test="`ver-line-quote-${idx}`" class="mono" /></el-form-item>
            <el-form-item label="稳定键 stable_key（留空自动生成）"><el-input v-model="l.stableKey" :data-test="`ver-line-key-${idx}`" class="mono" /></el-form-item>
            <el-form-item label="工作范围 work_scope（JSON）">
              <el-input v-model="l.workScopeText" :data-test="`ver-line-scope-${idx}`" class="mono" />
            </el-form-item>
          </div>
          <el-button size="small" :disabled="form.lines.length <= 1" :data-test="`ver-line-remove-${idx}`" @click="removeLine(idx)">删除标的行</el-button>
        </div>
        <el-button size="small" plain data-test="ver-add-line" @click="addLine">新增标的行</el-button>

        <h3 class="b3-h3">生效条件 effective_rule</h3>
        <div class="b3-grid-3">
          <el-form-item label="组合方式 mode">
            <el-select v-model="form.effectiveRule.mode" data-test="ver-rule-mode">
              <el-option label="all（全部满足）" value="all" />
              <el-option label="any（任一满足）" value="any" />
            </el-select>
          </el-form-item>
          <el-form-item label="条件 events（逗号分隔，如 signed/date/first_payment）">
            <el-input v-model="form.effectiveRule.eventsText" data-test="ver-rule-events" />
          </el-form-item>
          <el-form-item label="指定日期 effective_on（YYYY-MM-DD）">
            <el-input v-model="form.effectiveRule.effectiveOn" data-test="ver-rule-date" placeholder="2026-02-01" />
          </el-form-item>
          <el-form-item label="首款金额 first_amount（可选；无已认领预收时核验会失败）">
            <el-input v-model="form.effectiveRule.firstAmount" data-test="ver-rule-first" class="mono" />
          </el-form-item>
        </div>

        <h3 class="b3-h3">收款节点 payment_terms（固定价分期合计须等于含税合同额，否则 422 03_003_PLAN）</h3>
        <div v-for="(t, idx) in form.paymentTerms" :key="`t-${idx}`" class="b3-term-row">
          <el-input v-model.number="t.installment" type="number" :data-test="`ver-term-no-${idx}`" style="width: 80px" placeholder="期次" />
          <el-input v-model="t.amount" :data-test="`ver-term-amount-${idx}`" class="mono" style="width: 150px" placeholder="金额" />
          <el-select v-model="t.trigger" :data-test="`ver-term-trigger-${idx}`" style="width: 140px">
            <el-option label="生效" value="生效" />
            <el-option label="上线" value="上线" />
            <el-option label="验收" value="验收" />
            <el-option label="质保结束" value="质保结束" />
          </el-select>
          <el-input v-model.number="t.termDays" type="number" :data-test="`ver-term-days-${idx}`" style="width: 100px" placeholder="账期天" />
          <el-button size="small" :disabled="form.paymentTerms.length <= 1" :data-test="`ver-term-remove-${idx}`" @click="removeTerm(idx)">删除</el-button>
        </div>
        <el-button size="small" plain data-test="ver-add-term" @click="addTerm">新增收款节点</el-button>

        <h3 class="b3-h3">服务条款 service_terms</h3>
        <div class="b3-grid-3">
          <el-form-item label="服务起算 start_event" required><el-input v-model="form.serviceTerms.startEvent" data-test="ver-service-start" /></el-form-item>
          <el-form-item label="服务期限 months（可选）"><el-input v-model.number="form.serviceTerms.months" type="number" data-test="ver-service-months" /></el-form-item>
          <el-form-item label="例外 exceptions（逗号分隔）"><el-input v-model="form.serviceTerms.exceptionsText" data-test="ver-service-exceptions" /></el-form-item>
        </div>
        <p class="muted" style="font-size: 12px">
          提交后版本为 draft；浮动计价行（按次/按人天）计入 estimated_amount 不计固定签约额；版本变更需重走审批；模板若引用须启用且同主体。
        </p>
      </el-form>
      <template #footer>
        <el-button :disabled="saving" @click="createVisible = false">取消编辑</el-button>
        <el-button type="primary" :loading="saving" :disabled="saving || Boolean(lockedVersion)" data-test="ver-submit" @click="submitCreate">保存版本</el-button>
        <div v-if="lockedVersion" class="b3-inline-reason" data-test="ver-submit-locked-reason">{{ lockedCreateReason }}</div>
      </template>
    </el-dialog>

    <B3ActionDialog
      v-if="actionDialog.option"
      v-model="actionDialog.visible"
      :title="`${actionDialog.option.label}（合同版本）`"
      :action-label="actionDialog.option.label"
      :target-summary="detail ? `版本 第 ${detail.revision} 版 · ${versionLabel(detail.state)}` : ''"
      :impact-text="actionDialog.option.danger ? '危险动作：版本状态将变更并写审计与状态凭据；已锁定送签版废止须审批与处置依据。' : '将按当前版本状态执行精确动作码；成功后以服务端回读为准。'"
      :danger="actionDialog.option.danger"
      :reason-default="actionDialog.option.reasonDefault"
      :needs-evidence="Boolean(actionDialog.option.needsEvidence)"
      :evidence-hint="actionDialog.option.evidenceHint || ''"
      :needs-approval="actionDialog.option.needsApproval || 'none'"
      :approval-hint="actionDialog.option.approvalHint || ''"
      :submit="submitAction"
    />
  </div>
</template>
