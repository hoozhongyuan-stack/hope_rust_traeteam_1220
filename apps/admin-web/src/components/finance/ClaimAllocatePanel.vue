<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { ApiClientError } from '@/lib/http'
import { finApi, findManyFinRecords, getFinRecord, type FinRow } from '@/lib/apiFinance'
import { addDecimal, cmpDecimal, subDecimal, sumDecimals } from '@/lib/decimal'
import {
  IdempotencySession,
  claimAvailableText,
  computeCrossContract,
  computeDueFirstAllocations,
  isUuid,
  normalizeMoney,
  parseMinor,
  strOrEmpty,
  uiCrossContract,
  validateAllocationDraft,
} from '@/lib/financeRules'
import FinErrorAlert from './FinErrorAlert.vue'
import FinConflictCard from './FinConflictCard.vue'
import FinApprovalField from './FinApprovalField.vue'

interface CandidateAr {
  id: string
  ar_no: string
  contract_id: string
  entity_id: string
  currency: string
  due_on: string
  outstanding: string
  status: string
  amount: string
  rowVersion: number
}

const props = defineProps<{
  claimId: string
  preselectArId?: string
}>()

const emit = defineEmits<{
  submitted: []
}>()

const idem = new IdempotencySession()
const loading = ref(false)
const loadError = ref<unknown | null>(null)
const errObj = ref<unknown | null>(null)
const formError = ref('')
const submitting = ref(false)
const confirmVisible = ref(false)

const claim = ref<FinRow | null>(null)
const receipt = ref<FinRow | null>(null)
const accountEntityId = ref('')
const claimCurrency = ref('')
const openPeriods = ref<FinRow[]>([])
const periodId = ref('')
const candidates = ref<CandidateAr[]>([])
const loadNote = ref('')
const preselectWarning = ref('')

const mode = ref<'auto' | 'manual'>('auto')
const totalAmount = ref('')
const manualAmounts = ref<Record<string, string>>({})
const manualEnabled = ref<Record<string, boolean>>({})
const approvalId = ref('')
const ackCustomerAdvanceCross = ref(false)
const lastSuccessIds = ref<string[]>([])
const submittedTotal = ref('')
const remainingAfterAlloc = ref('')

const conflictVisible = ref(false)
const conflictRows = ref<{ local: Array<{ label: string; value: string }>; server: Array<{ label: string; value: string }> }>({ local: [], server: [] })

const claimAvailable = computed(() => (claim.value ? claimAvailableText(claim.value) : '0'))
const sumMatchedOutstanding = computed(() =>
  candidates.value.reduce((acc, c) => addDecimal(acc, c.outstanding), '0.00'),
)

let loadSeq = 0

watch(
  () => props.claimId,
  () => {
    idem.rotate()
    void loadContext()
  },
  { immediate: true },
)

watch(
  () => props.preselectArId,
  () => {
    if (props.claimId) void loadContext()
  },
)

async function getPlanCached(planId: string, cache: Map<string, FinRow>): Promise<FinRow | null> {
  if (cache.has(planId)) return cache.get(planId) || null
  try {
    const p = await getFinRecord('fin_plan', planId)
    cache.set(planId, p)
    return p
  } catch {
    cache.set(planId, {})
    return null
  }
}

function enrichAr(row: FinRow, plan: FinRow | null): CandidateAr {
  return {
    id: strOrEmpty(row.id),
    ar_no: strOrEmpty(row.ar_no) || strOrEmpty(row.id).slice(0, 8),
    contract_id: strOrEmpty(plan?.contract_id),
    entity_id: strOrEmpty(plan?.entity_id),
    currency: strOrEmpty(plan?.currency) || claimCurrency.value,
    due_on: strOrEmpty(row.due_on),
    outstanding: strOrEmpty(row.outstanding) || '0',
    status: strOrEmpty(row.status),
    amount: strOrEmpty(row.original_amount) || strOrEmpty(row.amount) || '0',
    rowVersion: Number(row.row_version) || 1,
  }
}

function entityMatches(c: CandidateAr, entityId: string): boolean {
  return !entityId || !c.entity_id || c.entity_id === entityId
}

function currencyMatches(c: CandidateAr, currency: string): boolean {
  return !currency || !c.currency || c.currency.toUpperCase() === currency.toUpperCase()
}

const currentPlanCustomerMap = ref<Map<string, string>>(new Map())

async function loadContext(options: { preserveSuccess?: boolean } = {}) {
  const cid = props.claimId
  if (!cid || !isUuid(cid)) return
  const mySeq = ++loadSeq
  loading.value = true
  loadError.value = null
  errObj.value = null
  formError.value = ''
  confirmVisible.value = false
  conflictVisible.value = false
  if (!options.preserveSuccess) lastSuccessIds.value = []
  preselectWarning.value = ''
  try {
    const c = await getFinRecord('fin_claim', cid)
    if (mySeq !== loadSeq) return
    claim.value = c
    let r: FinRow | null = null
    try {
      r = await getFinRecord('fin_receipt', strOrEmpty(c.receipt_id))
    } catch {
      r = null
    }
    if (mySeq !== loadSeq) return
    receipt.value = r
    claimCurrency.value = strOrEmpty(r?.currency)
    if (r?.account_id) {
      try {
        const acc = await getFinRecord('fin_bank_account', strOrEmpty(r.account_id))
        accountEntityId.value = strOrEmpty(acc.entity_id)
      } catch {
        accountEntityId.value = ''
      }
    }

    // fin_period 列表投影（list_cols）不含 starts_on/ends_on，需取详情（065）展示期间起止
    const periods = await findManyFinRecords('fin_period', { status: 'open' }, { maxItems: 100, hydrateDetails: true })
    if (mySeq !== loadSeq) return
    openPeriods.value = periods.items
    if (!periodId.value || !periods.items.some((p) => strOrEmpty(p.id) === periodId.value)) {
      periodId.value = periods.items.length > 0 ? strOrEmpty(periods.items[0].id) : ''
    }

    // 服务端 044 支持 status / plan_id / period_id 过滤；客户/主体/币种匹配在已加载授权数据上执行并显式说明范围。
    const [unpaid, partial] = await Promise.all([
      findManyFinRecords('fin_receivable', { status: 'unpaid' }, { maxItems: 100, hydrateDetails: true }),
      findManyFinRecords('fin_receivable', { status: 'partial' }, { maxItems: 100, hydrateDetails: true }),
    ])
    if (mySeq !== loadSeq) return
    const rawArs = [...unpaid.items, ...partial.items]
    const planCache = new Map<string, FinRow>()
    const customerByAr = new Map<string, string>()
    const enriched: CandidateAr[] = []
    for (const row of rawArs) {
      const planId = strOrEmpty(row.plan_id)
      const plan = planId ? await getPlanCached(planId, planCache) : null
      if (mySeq !== loadSeq) return
      const c = enrichAr(row, plan)
      const cidCustomer = strOrEmpty(plan?.customer_id)
      if (cidCustomer) customerByAr.set(c.id, cidCustomer)
      enriched.push(c)
    }
    currentPlanCustomerMap.value = customerByAr

    const customerId = strOrEmpty(c.customer_id)
    const filtered = enriched
      .filter(
        (item) =>
          item.status !== 'reversed' &&
          item.status !== 'settled' &&
          cmpDecimal(item.outstanding, '0') > 0 &&
          customerByAr.get(item.id) === customerId &&
          entityMatches(item, accountEntityId.value) &&
          currencyMatches(item, claimCurrency.value),
      )
      .sort((a, b) => (a.due_on !== b.due_on ? a.due_on.localeCompare(b.due_on) : a.ar_no.localeCompare(b.ar_no)))

    // URL ar_id 预选处理：若指定应收不在候选内，尝试读取并严格校验范围，不通过则明确提示不预选。
    if (props.preselectArId && isUuid(props.preselectArId) && !filtered.some((f) => f.id === props.preselectArId)) {
      try {
        const extraRow = await getFinRecord('fin_receivable', props.preselectArId)
        const plan = extraRow.plan_id ? await getPlanCached(strOrEmpty(extraRow.plan_id), planCache) : null
        const extra = enrichAr(extraRow, plan)
        const extraCustomer = strOrEmpty(plan?.customer_id)
        if (
          extraCustomer === customerId &&
          entityMatches(extra, accountEntityId.value) &&
          currencyMatches(extra, claimCurrency.value) &&
          extra.status !== 'reversed' &&
          cmpDecimal(extra.outstanding, '0') > 0
        ) {
          filtered.push(extra)
          customerByAr.set(extra.id, extraCustomer)
          filtered.sort((a, b) => a.due_on.localeCompare(b.due_on))
        } else {
          preselectWarning.value = `URL 指定应收 ${props.preselectArId.slice(0, 8)}… 不满足同客户/同主体/同币种且未收>0 的候选条件，未纳入分摊列表（服务端亦会拒绝越界核销）`
        }
      } catch (err) {
        preselectWarning.value = `无法读取 URL 指定的应收 ${props.preselectArId}：${err instanceof Error ? err.message : String(err)}`
      }
    }

    candidates.value = filtered
    const truncatedNote =
      unpaid.truncated || partial.truncated
        ? '（服务端列表已达本次加载上限 100+100 条，仍有未加载页；请加 plan_id/period_id 筛选或翻页）'
        : ''
    loadNote.value = `已加载授权未收/部分收应收 ${rawArs.length} 条，匹配本认领客户/主体/币种且未收>0 的候选 ${filtered.length} 条${truncatedNote}。服务端 044 仅支持 plan_id/period_id/status 过滤，客户/币种匹配在当前已加载数据上执行。`

    manualEnabled.value = {}
    manualAmounts.value = {}
    // 默认金额 = min(可用认领余额, 服务端 Auto 模式可覆盖的候选未收合计)
    const availText = claimAvailableText(c)
    const autoCap = sumDecimals(autoEligibleCandidates.value.map((x) => x.outstanding))
    const defaultTotal = cmpDecimal(availText, autoCap) < 0 ? availText : autoCap
    totalAmount.value = cmpDecimal(defaultTotal, '0') > 0 ? normalizeMoney(defaultTotal) : ''
    applyDueFirstFill(totalAmount.value)
    if (props.preselectArId) {
      // 参数预选时先清空其他手工金额，只保留预选应收，由用户确认金额
      const target = filtered.find((f) => f.id === props.preselectArId)
      if (target) {
        mode.value = 'manual'
        for (const f of filtered) manualEnabled.value[f.id] = f.id === target.id
        manualAmounts.value[target.id] = cmpDecimal(target.outstanding, totalAmount.value || target.outstanding) < 0 ? target.outstanding : totalAmount.value
      }
    }
  } catch (err) {
    loadError.value = err
  } finally {
    if (mySeq === loadSeq) loading.value = false
  }
}

/** 服务端 Auto（未传 items）在 claim.contract_id 非空时仅在同合同应收内按 due_on 分配（ops.rs:1472）。 */
const autoEligibleCandidates = computed(() => {
  const cc = strOrEmpty(claim.value?.contract_id)
  if (!cc) return candidates.value
  return candidates.value.filter((c) => c.contract_id === cc)
})

function computeDueFirstPreview(rows: CandidateAr[], totalText: string): Record<string, string> {
  return computeDueFirstAllocations(rows, totalText)
}

function applyDueFirstFill(value: string) {
  const preview = computeDueFirstPreview(autoEligibleCandidates.value, value)
  for (const c of candidates.value) {
    manualAmounts.value[c.id] = preview[c.id] || '0.00'
    manualEnabled.value[c.id] = cmpDecimal(manualAmounts.value[c.id], '0') > 0
  }
}

const previewMap = computed(() => {
  if (mode.value === 'manual') return manualAmounts.value
  return computeDueFirstPreview(autoEligibleCandidates.value, totalAmount.value)
})

const manualItems = computed(() =>
  candidates.value
    .filter((c) => manualEnabled.value[c.id] && cmpDecimal(strOrEmpty(manualAmounts.value[c.id]) || '0', '0') > 0)
    .map((c) => {
      const amt = strOrEmpty(manualAmounts.value[c.id]) || '0'
      return {
        ar_id: c.id,
        amount: parseMinor(amt) !== null ? normalizeMoney(amt) : amt,
        contract_id: c.contract_id,
        currency: c.currency,
        outstanding: c.outstanding,
      }
    }),
)

const currentTotalText = computed(() => (mode.value === 'manual' ? normalizeMoney(totalAmount.value || '0') : normalizeMoney(totalAmount.value || '0')))

const manualSum = computed(() =>
  manualItems.value.length ? sumDecimals(manualItems.value.map((i) => i.amount)) : '0.00',
)

const involvedArs = computed(() => {
  if (mode.value === 'auto') {
    const out: Array<{ id: string; ar_no: string; amount: string; contract_id: string }> = []
    for (const c of autoEligibleCandidates.value) {
      const amt = previewMap.value[c.id] || '0'
      if (cmpDecimal(amt, '0') > 0) out.push({ id: c.id, ar_no: c.ar_no, amount: normalizeMoney(amt), contract_id: c.contract_id })
    }
    return out
  }
  return manualItems.value.map((i) => ({
    id: i.ar_id,
    ar_no: candidates.value.find((c) => c.id === i.ar_id)?.ar_no || i.ar_id.slice(0, 8),
    amount: i.amount,
    contract_id: i.contract_id || '',
  }))
})

const effectiveTotal = computed(() => {
  if (mode.value === 'auto') return currentTotalText.value
  return currentTotalText.value
})

const remainingUnallocated = computed(() => subDecimal(claimAvailable.value || '0', effectiveTotal.value || '0'))
const arOutstandingAfterAll = computed(() => subDecimal(sumMatchedOutstanding.value || '0', effectiveTotal.value || '0'))

const uiCross = computed(() => uiCrossContract(claim.value?.contract_id ? strOrEmpty(claim.value.contract_id) : null, involvedArs.value.map((x) => x.contract_id)))
const serverCrossInfo = computed(() =>
  computeCrossContract(
    props.claimId,
    Number(claim.value?.row_version) || 1,
    claim.value?.contract_id ? strOrEmpty(claim.value.contract_id) : null,
    mode.value === 'manual'
      ? manualItems.value.map((i) => i.contract_id)
      : [claim.value?.contract_id ? strOrEmpty(claim.value.contract_id) : null].filter(Boolean),
  ),
)

const binding = computed(
  () =>
    serverCrossInfo.value.binding || {
      resource: 'fin_allocation',
      action: 'cross_contract',
      object_id: props.claimId,
      source_version: Number(claim.value?.row_version) || 1,
    },
)

const previewBlockers = computed(() => {
  const list: string[] = []
  const availMinor = parseMinor(claimAvailable.value)
  const totMinor = parseMinor(totalAmount.value)
  if (!claim.value) list.push('未加载认领详情')
  if (strOrEmpty(claim.value?.status) !== 'approved') list.push('仅已核实（approved）认领可执行核销')
  if (totMinor === null || totMinor <= 0n) list.push('本次核销总额须为大于 0 的金额')
  if (availMinor !== null && totMinor !== null && totMinor > availMinor) list.push('本次核销总额超过认领可用余额（06_008_AR_EXCESS）')
  const autoScopeOutstanding = sumDecimals(autoEligibleCandidates.value.map((x) => x.outstanding))
  if (mode.value === 'auto' && totMinor !== null && totMinor > (parseMinor(autoScopeOutstanding) || 0n)) {
    list.push(`本次核销总额超过当前可自动分摊范围未收合计（${autoScopeOutstanding}${claim.value?.contract_id ? '，同合同候选' : ''}）`)
  }
  if (!periodId.value) list.push('请选择当前入账开放期间（period_id）')
  if (claim.value && cmpDecimal(claimAvailable.value, '0') <= 0) list.push('该认领可用余额已为零或小于零，不可再核销')
  if (mode.value === 'manual') {
    if (involvedArs.value.length === 0) list.push('请至少勾选一条应收并填写大于 0 的本期分配金额')
    if (cmpDecimal(manualSum.value, effectiveTotal.value || '0') !== 0) {
      list.push(`手工明细合计（${manualSum.value}）与本次核销总额（${effectiveTotal.value}）不相等`)
    }
  }
  return list
})

// 子行展开预览缓存
const arLinesCache = ref<Record<string, FinRow[]>>({})
async function loadExpandLines(row: CandidateAr) {
  if (arLinesCache.value[row.id]) return
  try {
    const res = await findManyFinRecords('fin_ar_line', { ar_id: row.id }, { maxItems: 50, hydrateDetails: true })
    arLinesCache.value = { ...arLinesCache.value, [row.id]: res.items }
  } catch {
    arLinesCache.value = { ...arLinesCache.value, [row.id]: [] }
  }
}

function openConfirm() {
  formError.value = ''
  if (previewBlockers.value.length > 0) {
    formError.value = previewBlockers.value[0]
    return
  }
  if (serverCrossInfo.value.cross && !isUuid(approvalId.value.trim())) {
    formError.value = '跨合同抵扣须填写合法 UUID 格式的授权审批单号（approval_id）'
    return
  }
  if (!serverCrossInfo.value.cross && uiCross.value && !isUuid(approvalId.value.trim()) && !ackCustomerAdvanceCross.value) {
    formError.value = '本次属于客户预收跨合同抵扣：请填写授权审批单号，或勾选“已核对授权依据并确认办理”后再确认'
    return
  }
  confirmVisible.value = true
}

async function submitAllocation() {
  if (submitting.value) return
  formError.value = ''
  errObj.value = null
  if (!claim.value) return
  // 组装 Body：服务端仅对 cross=true 消费 approval_id；cross=false 留空不传
  const bodyItems =
    mode.value === 'manual'
      ? involvedArs.value.map((x) => ({ ar_id: x.id, amount: x.amount }))
      : undefined
  const wantApproval = approvalId.value.trim()
  const body: { period_id: string; amount: string; items?: Array<{ ar_id: string; amount: string }>; approval_id?: string } = {
    period_id: periodId.value,
    amount: normalizeMoney(totalAmount.value),
    ...(bodyItems && bodyItems.length ? { items: bodyItems } : {}),
    ...(wantApproval && isUuid(wantApproval) ? { approval_id: wantApproval } : {}),
  }
  if (!serverCrossInfo.value.cross && !wantApproval) {
    // cross=false 且未填审批：不传 approval_id
  }

  const validation = validateAllocationDraft({
    mode: mode.value,
    claimId: props.claimId,
    claimRowVersion: Number(claim.value?.row_version) || 1,
    claimContractId: claim.value?.contract_id ? strOrEmpty(claim.value.contract_id) : null,
    claimCurrency: claimCurrency.value,
    claimAvailable: claimAvailable.value,
    amount: totalAmount.value,
    period_id: periodId.value,
    items: mode.value === 'manual' ? manualItems.value : [],
    approval_id: serverCrossInfo.value.cross ? wantApproval : '',
  })
  if (serverCrossInfo.value.cross && (!validation.ok || !validation.body)) {
    formError.value = validation.errors.approval_id || Object.values(validation.errors)[0] || '分摊参数校验未通过'
    confirmVisible.value = false
    return
  }

  submitting.value = true
  try {
    const res = await finApi.allocateClaim(props.claimId, body, Number(claim.value.row_version) || 1, idem.key)
    const ids = Array.isArray(res.data?.allocation_ids) ? (res.data.allocation_ids as unknown[]).map(String) : []
    lastSuccessIds.value = ids
    submittedTotal.value = body.amount
    remainingAfterAlloc.value = strOrEmpty(res.data?.remaining)
    ElMessage.success(`核销完成：生成 ${ids.length} 张核销单（核销单号见下方台账）`)
    confirmVisible.value = false
    idem.rotate()
    emit('submitted')
    await loadContext({ preserveSuccess: true })
  } catch (err) {
    errObj.value = err
    idem.noteOutcome(err)
    if (err instanceof ApiClientError && err.status === 412) {
      await showConflict()
    }
  } finally {
    submitting.value = false
  }
}

async function showConflict() {
  conflictVisible.value = true
  const rowsLocal = [
    { label: '本地认领 If-Match 版本', value: String(claim.value?.row_version ?? '—') },
    { label: '本次核销金额', value: totalAmount.value || '—' },
    { label: '涉及应收笔数', value: String(involvedArs.value.length) },
    { label: '手工明细合计', value: manualSum.value },
  ]
  conflictRows.value = { local: rowsLocal, server: [] }
  try {
    const fresh = await getFinRecord('fin_claim', props.claimId)
    conflictRows.value.server = [
      { label: '服务端最新 row_version', value: String(fresh.row_version) },
      { label: '最新状态', value: strOrEmpty(fresh.status) },
      { label: '最新已核销 allocated', value: strOrEmpty(fresh.allocated) },
      { label: '最新认领金额 amount', value: strOrEmpty(fresh.amount) },
    ]
  } catch (err) {
    conflictRows.value.server = [{ label: '读取最新认领失败', value: err instanceof Error ? err.message : String(err) }]
  }
}

async function discardConflictReload() {
  confirmVisible.value = false
  await loadContext()
}

async function keepLocalRebase() {
  try {
    const fresh = await getFinRecord('fin_claim', props.claimId)
    claim.value = fresh
    conflictVisible.value = false
    ElMessage.info('已更新认领 If-Match 基线至最新版本，分配金额草稿已保留，请核对最新余额后再次手动确认（不会自动提交）')
  } catch (err) {
    errObj.value = err
  }
}

defineExpose({ reload: loadContext })
</script>

<template>
  <div class="alloc-panel" data-testid="allocation-panel" v-loading="loading">
    <div v-if="loadError" class="mb10">
      <el-alert type="error" :title="`加载认领或候选应收失败：${loadError instanceof Error ? loadError.message : String(loadError)}`" :closable="false" show-icon />
      <el-button size="small" class="mt6" @click="loadContext">重新加载</el-button>
    </div>

    <template v-if="claim">
      <el-descriptions :column="3" border size="small" class="mb10" data-testid="claim-balance-bar">
        <el-descriptions-item label="认领编号"><span class="mono">{{ strOrEmpty(claim.id).slice(0, 13) }}…</span></el-descriptions-item>
        <el-descriptions-item label="合同">{{ claim.contract_id ? strOrEmpty(claim.contract_id).slice(0, 8) + '…' : '客户预收（未指定合同）' }}</el-descriptions-item>
        <el-descriptions-item label="币种">{{ claimCurrency || '—' }}</el-descriptions-item>
        <el-descriptions-item label="认领金额">{{ strOrEmpty(claim.amount) }}</el-descriptions-item>
        <el-descriptions-item label="已核销 / 冻结 / 已退">{{ strOrEmpty(claim.allocated) }} / {{ strOrEmpty(claim.frozen) }} / {{ strOrEmpty(claim.refunded) }}</el-descriptions-item>
        <el-descriptions-item label="可用未冻结金额">
          <strong class="mono highlight">{{ claimAvailable }}</strong>
        </el-descriptions-item>
      </el-descriptions>

      <p class="scope-note">{{ loadNote }}</p>
      <el-alert v-if="preselectWarning" type="warning" :title="preselectWarning" :closable="false" show-icon class="mb10" />
      <el-alert v-if="claimCurrency === ''" type="info" :closable="false" title="未获取到账币种（按授权加载），提交时币种一致性由服务端终检" class="mb10" />

      <el-card v-if="lastSuccessIds.length" shadow="never" class="success-box mb10" data-testid="allocation-success-box">
        <template #header>最近一次核销成功结果（已写入台账，allocation_no 请核对下方核销台账）</template>
        <p>本次核销金额合计：<strong class="mono">{{ submittedTotal }}</strong><span v-if="remainingAfterAlloc">；剩余可用认领额：<strong class="mono">{{ remainingAfterAlloc }}</strong></span></p>
        <div class="ids"><code v-for="id in lastSuccessIds" :key="id" class="mono id-chip">{{ id }}</code></div>
      </el-card>

      <div class="mode-bar mb10">
        <el-radio-group v-model="mode" size="small">
          <el-radio-button value="auto">最早到期自动分摊（服务端 due_first）</el-radio-button>
          <el-radio-button value="manual">手工指定分摊明细（传 items）</el-radio-button>
        </el-radio-group>
        <el-button size="small" link type="primary" :disabled="loading" @click="loadContext">刷新候选与余额</el-button>
      </div>

      <el-form label-position="top" @submit.prevent>
        <el-row :gutter="12">
          <el-col :span="8">
            <el-form-item label="本次核销总额 amount（可编辑）" required>
              <el-input v-model="totalAmount" placeholder="如 5000.00" @input="(v: string) => mode === 'auto' && applyDueFirstFill(v)" data-testid="alloc-total-input" />
            </el-form-item>
          </el-col>
          <el-col :span="16">
            <el-form-item label="入账开放期间 period_id（必选当前开放期）" required>
              <el-select v-model="periodId" filterable placeholder="选择开放期间" style="width: 100%">
                <el-option v-for="p in openPeriods" :key="strOrEmpty(p.id)" :label="p.starts_on && p.ends_on ? `${strOrEmpty(p.starts_on)} ～ ${strOrEmpty(p.ends_on)}（${strOrEmpty(p.id).slice(0, 8)}）` : `开放期间 ${strOrEmpty(p.id).slice(0, 8)}…`" :value="strOrEmpty(p.id)" />
              </el-select>
            </el-form-item>
          </el-col>
        </el-row>

        <el-table :data="candidates" size="small" border max-height="320" class="mb10" @expand-change="(row: CandidateAr, expanded: CandidateAr[]) => expanded.some((r) => r.id === row.id) && loadExpandLines(row)" data-testid="alloc-ar-table">
          <el-table-column type="expand">
            <template #default="{ row }">
              <div class="expand-box">
                <p>合同分摊子行预分摊预览（按各 fin_ar_line 当前未收比例拆分，尾差末行调平，由服务端落库）：</p>
                <el-table :data="arLinesCache[row.id] || []" size="small" max-height="150">
                  <el-table-column label="fin_ar_line.id" min-width="120">
                    <template #default="{ row: l }">{{ strOrEmpty(l.id).slice(0, 8) }}…</template>
                  </el-table-column>
                  <el-table-column label="合同项 line_id" min-width="120">
                    <template #default="{ row: l }">{{ strOrEmpty(l.line_id).slice(0, 8) }}…</template>
                  </el-table-column>
                  <el-table-column label="分摊原额" prop="amount" width="100" />
                  <el-table-column label="已分摊核销" prop="allocated" width="100" />
                </el-table>
                <p v-if="!(arLinesCache[row.id] || []).length" class="muted">展开加载子行（需 API-06-045 权限）…</p>
              </div>
            </template>
          </el-table-column>
          <el-table-column v-if="mode === 'manual'" width="52">
            <template #default="{ row }">
              <el-checkbox v-model="manualEnabled[row.id]" :aria-label="`选择应收 ${row.ar_no}`" />
            </template>
          </el-table-column>
          <el-table-column label="应收单号 ar_no" min-width="130" prop="ar_no" show-overflow-tooltip />
          <el-table-column label="合同" min-width="110">
            <template #default="{ row }">
              <span class="mono">{{ row.contract_id ? row.contract_id.slice(0, 8) + '…' : '—' }}</span>
              <el-tag v-if="uiCrossContract(claim.contract_id ? strOrEmpty(claim.contract_id) : null, [row.contract_id])" size="small" type="warning" class="ml4">跨合同</el-tag>
            </template>
          </el-table-column>
          <el-table-column label="到期日" prop="due_on" width="105" />
          <el-table-column label="剩余未收" prop="outstanding" width="105" />
          <el-table-column :label="mode === 'auto' ? '本次分配（预览）' : '本次核销金额（可编辑 ≥0）'" min-width="150">
            <template #default="{ row }">
              <span v-if="mode === 'auto'" class="mono">{{ previewMap[row.id] || '0.00' }}</span>
              <el-input v-else v-model="manualAmounts[row.id]" size="small" placeholder="0.00" @input="(v: string) => { manualEnabled[row.id] = true; void v }" />
            </template>
          </el-table-column>
        </el-table>
        <div v-if="mode === 'manual'" class="manual-bar mb10">
          <span>明细合计（仅 amount>0 计入 items）：<strong class="mono">{{ manualSum }}</strong> / 本次核销总额：<strong class="mono">{{ totalAmount || '0' }}</strong></span>
          <el-space>
            <el-button size="small" plain @click="applyDueFirstFill(totalAmount)">按最早到期重新填入</el-button>
            <el-button size="small" plain @click="() => { for (const c of candidates) { manualAmounts[c.id] = '0.00'; manualEnabled[c.id] = false } }">清空手工金额</el-button>
          </el-space>
        </div>

        <el-card shadow="never" class="diff-card mb10" data-testid="alloc-diff-preview">
          <div class="diff-grid">
            <div><span>认领可用额</span><strong class="mono">{{ claimAvailable }}</strong></div>
            <div><span>本次核销合计</span><strong class="mono">{{ totalAmount || '0.00' }}</strong></div>
            <div>
              <span>剩余未分配额（留在预收）</span>
              <strong class="mono" :class="{ danger: parseMinor(remainingUnallocated) !== null && (parseMinor(remainingUnallocated) as bigint) < 0n }">{{ remainingUnallocated }}</strong>
            </div>
            <div><span>本次覆盖后预计剩余未收合计（已加载候选）</span><strong class="mono">{{ arOutstandingAfterAll }}</strong></div>
          </div>
        </el-card>

        <el-alert v-if="uiCross" type="warning" :closable="false" show-icon title="本次属于跨合同抵扣，须填写授权审批单号" class="mb10" description="客户预收抵合同或认领合同与目标应收合同不同均属跨合同提示范围。服务端对 claim.contract_id 非空且跨合同的分配强制校验 action=cross_contract 审批。" />

        <FinApprovalField
          v-if="uiCross || serverCrossInfo.cross || approvalId"
          v-model="approvalId"
          :required="serverCrossInfo.cross"
          :binding="binding"
          extra-tip="同合同正常核销 approval_id 选填（留空不传）；跨合同抵扣按上方提示填写。"
        />
        <el-form-item v-if="uiCross && !serverCrossInfo.cross">
          <el-checkbox v-model="ackCustomerAdvanceCross">客户预收跨合同场景：已核对线下/受控授权依据，确认办理（服务端当前未强制消费该审批字段）</el-checkbox>
        </el-form-item>

        <ul v-if="previewBlockers.length" class="block-list">
          <li v-for="(b, i) in previewBlockers" :key="i">{{ b }}</li>
        </ul>
        <el-alert v-if="formError" type="error" :title="formError" :closable="false" show-icon class="mb10" data-testid="alloc-form-error" />

        <FinErrorAlert :error="errObj" title="核销分配" @retry="submitAllocation" @refresh="showConflict" @clear="errObj = null" />
        <FinConflictCard :visible="conflictVisible" :local-rows="conflictRows.local" :server-rows="conflictRows.server" @reload="discardConflictReload" @keep-local="keepLocalRebase" />

        <el-card v-if="confirmVisible" shadow="never" class="confirm-card mb10" data-testid="alloc-confirm-card">
          <template #header>确认核销影响对象（未提交前不会落库）</template>
          <ul>
            <li>认领编号：<code class="mono">{{ claim.id }}</code>（当前可用 {{ claimAvailable }}，本次核销 {{ totalAmount }}）</li>
            <li>入账开放期：<code class="mono">{{ periodId }}</code></li>
            <li>是否跨合同：{{ uiCross ? '是（跨合同抵扣）' : '否（同合同）' }}；将更新认领状态为：{{ cmpDecimal(normalizeMoney(totalAmount || '0'), claimAvailable) >= 0 ? '已全额核销' : '部分核销' }}</li>
            <li>涉及应收单与金额：</li>
          </ul>
          <el-table :data="involvedArs" size="small" max-height="180">
            <el-table-column prop="ar_no" label="应收单号" />
            <el-table-column prop="amount" label="本次核销金额" width="140" />
          </el-table>
          <div class="mt10">
            <el-button type="primary" :loading="submitting" data-testid="alloc-confirm-submit" @click="submitAllocation">确认提交核销（If-Match={{ claim.row_version }}）</el-button>
            <el-button :disabled="submitting" @click="confirmVisible = false">返回修改</el-button>
          </div>
        </el-card>
      </el-form>

      <div class="action-row">
        <el-button type="primary" :disabled="previewBlockers.length > 0 || loading" data-testid="alloc-open-confirm" @click="openConfirm">分配核销资金（API-06-008）</el-button>
        <el-button plain size="small" title="生成新的幂等键用于明确的新一笔业务" @click="() => { idem.rotate(); ElMessage.info('已生成本次会话新的幂等键') }">更换幂等键</el-button>
      </div>
    </template>
  </div>
</template>

<style scoped>
.mb10 {
  margin-bottom: 10px;
}
.mt6 {
  margin-top: 6px;
}
.mt10 {
  margin-top: 10px;
}
.mono {
  font-family: var(--hope-font-mono, monospace);
}
.highlight {
  color: var(--el-color-primary);
  font-size: 15px;
}
.scope-note {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin: 0 0 8px;
}
.mode-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 8px;
}
.diff-grid {
  display: grid;
  grid-template-columns: repeat(2, 1fr);
  gap: 8px 14px;
}
.diff-grid span {
  display: block;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.diff-grid strong {
  font-size: 16px;
}
.danger {
  color: var(--el-color-danger) !important;
}
.block-list {
  margin: 0 0 10px;
  padding-left: 18px;
  color: var(--el-color-danger);
  font-size: 12px;
}
.manual-bar {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  font-size: 13px;
}
.action-row {
  display: flex;
  gap: 8px;
  align-items: center;
  margin-top: 8px;
}
.success-box {
  border-color: var(--el-color-success-light-5);
}
.id-chip {
  display: inline-block;
  background: var(--el-fill-color-light);
  padding: 2px 6px;
  border-radius: 3px;
  margin: 2px 6px 2px 0;
  font-size: 12px;
}
.expand-box {
  padding: 4px 16px;
}
.muted {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.ml4 {
  margin-left: 4px;
}
</style>
