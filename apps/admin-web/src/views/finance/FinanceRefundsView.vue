<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { ApiClientError } from '@/lib/http'
import { formatMoney } from '@/lib/decimal'
import { formatDateTime } from '@/lib/time'
import { isUuid, strOrEmpty, minorToMoney, parseMinor, IdempotencySession } from '@/lib/financeRules'
import { useSessionStore } from '@/stores/session'
import { hasPermission, hasResourceAction } from '@/lib/permissions'
import {
  buildRefundApplyBody,
  buildPaymentDialogModel,
  claimAvailableMinor,
  finS2StatusLabel,
  refundFreezeSummary,
  refundHoldsClaimFrozen,
  refundActionsFor,
  type SmActionSpec,
} from '@/lib/financeS2Rules'
import PageHeader from '@/components/PageHeader.vue'
import FinErrorAlert from '@/components/finance/FinErrorAlert.vue'
import S2StatusTag from '@/components/finance/s2/S2StatusTag.vue'
import S2ActionDialog from '@/components/finance/s2/S2ActionDialog.vue'
import RefundPaymentDialog from '@/components/finance/s2/RefundPaymentDialog.vue'
import AuditTrailPanel from '@/components/finance/s2/AuditTrailPanel.vue'
import {
  actionRefund,
  createRefund,
  findS2Records,
  getS2Record,
  listS2Lookup,
  listS2Page,
  type SmActionBody,
} from '@/lib/apiFinanceS2'
import type { FinRow } from '@/lib/apiFinance'

const session = useSessionStore()
const can = (resource: string, action: string) => hasResourceAction(session.me, resource, action)

const statusFilter = ref('')
const claimIdFilter = ref('')
const contractIdFilter = ref('')
const localNoKeyword = ref('')

const rows = ref<FinRow[]>([])
const pageInfo = ref({ has_more: false, next_cursor: null as string | null, limit: 10 })
const cursorStack = ref<string[]>([])
const currentCursor = ref<string | null>(null)
const detailErrors = ref<Record<string, string>>({})
const loading = ref(false)
const listError = ref<unknown | null>(null)
const listNotice = ref('')

const canListRefund = computed(() => can('fin_refund', 'list') || hasPermission(session.me, 'API-06-054'))
const canListPayments = computed(() => can('fin_refund_payment', 'list') || hasPermission(session.me, 'API-06-055'))
const canCreateRefund = computed(() => can('fin_refund', 'create'))

const filteredRows = computed(() => {
  const kw = localNoKeyword.value.trim().toLowerCase()
  if (!kw) return rows.value
  return rows.value.filter((r) => strOrEmpty(r.refund_no).toLowerCase().includes(kw))
})

async function loadList() {
  if (!canListRefund.value) {
    listError.value = null
    return
  }
  loading.value = true
  listError.value = null
  try {
    const res = await listS2Page('fin_refund', {
      limit: pageInfo.value.limit,
      cursor: currentCursor.value,
      hydrateDetails: true,
      filters: {
        ...(statusFilter.value ? { status: statusFilter.value } : {}),
        ...(claimIdFilter.value.trim() ? { claim_id: claimIdFilter.value.trim() } : {}),
        ...(contractIdFilter.value.trim() ? { contract_id: contractIdFilter.value.trim() } : {}),
      },
    })
    rows.value = res.items
    pageInfo.value = res.page
    detailErrors.value = res.detailErrors
    listNotice.value = ''
  } catch (err) {
    rows.value = []
    if (err instanceof ApiClientError && err.status === 400) {
      currentCursor.value = null
      cursorStack.value = []
      listNotice.value = `分页游标已失效（${err.code}），已自动重置到第一页。`
      try {
        await loadList()
        return
      } finally {
        loading.value = false
      }
    }
    listError.value = err
  } finally {
    loading.value = false
  }
}

function applyFilters() {
  cursorStack.value = []
  currentCursor.value = null
  void loadList()
}

function resetFilters() {
  statusFilter.value = ''
  claimIdFilter.value = ''
  contractIdFilter.value = ''
  localNoKeyword.value = ''
  applyFilters()
}

function nextPage() {
  if (!pageInfo.value.has_more || !pageInfo.value.next_cursor) return
  cursorStack.value.push(currentCursor.value || '')
  currentCursor.value = pageInfo.value.next_cursor
  void loadList()
}

function prevPage() {
  if (!cursorStack.value.length) return
  const prev = cursorStack.value.pop() || ''
  currentCursor.value = prev || null
  void loadList()
}

// ---- 申请退款 ----

const applyOpen = ref(false)
const applySubmitting = ref(false)
const applyError = ref<unknown | null>(null)
const applyIdem = new IdempotencySession()
const applyForm = reactive({
  claim_id: '',
  amount: '',
  payee: '',
  account_ref: '',
  reason: '',
  proof_id: '',
})
const claimOptions = ref<FinRow[]>([])
const selectedClaim = ref<FinRow | null>(null)
const claimLookupError = ref<unknown | null>(null)

const selectedClaimAvailable = computed(() => (selectedClaim.value ? claimAvailableMinor(selectedClaim.value) : null))
const applyAmountExceeds = computed(() => {
  const m = parseMinor(applyForm.amount)
  const avail = selectedClaimAvailable.value
  return m !== null && avail !== null && m > avail
})

async function openApply() {
  applyOpen.value = true
  applyIdem.rotate()
  applyError.value = null
  Object.assign(applyForm, { claim_id: '', amount: '', payee: '', account_ref: '', reason: '', proof_id: '' })
  selectedClaim.value = null
  try {
    const base = await listS2Lookup('fin-claim', { status: 'approved' })
    // 列表摘要不含 frozen/allocated/refunded 明细字段，逐条拉取详情保证可用余额与冻结展示真实准确
    const slice = base.slice(0, 30)
    const hydrated = await Promise.all(
      slice.map(async (c) => {
        try {
          return await getS2Record('fin_claim', strOrEmpty(c.id))
        } catch {
          return c
        }
      }),
    )
    claimOptions.value = hydrated
    claimLookupError.value = null
  } catch (err) {
    claimOptions.value = []
    claimLookupError.value = err
  }
}

async function onSelectClaim(id: string) {
  selectedClaim.value = claimOptions.value.find((c) => String(c.id) === id) || null
  if (!selectedClaim.value && isUuid(id)) {
    try {
      selectedClaim.value = await getS2Record('fin_claim', id)
    } catch {
      selectedClaim.value = null
    }
  }
  if (selectedClaim.value && !applyForm.amount) {
    const avail = claimAvailableMinor(selectedClaim.value)
    if (avail !== null && avail > 0n) {
      applyForm.amount = minorToMoney(avail)
    }
  }
}

async function submitApply() {
  if (applySubmitting.value) return
  const built = buildRefundApplyBody(applyForm)
  if (!built.body) {
    ElMessage.warning('请修正申请退款表单中的必填/格式项后再提交')
    return
  }
  applySubmitting.value = true
  applyError.value = null
  try {
    await createRefund(built.body, applyIdem.key)
    applyIdem.noteOutcome()
    applyOpen.value = false
    ElMessage.success('退款申请已提交，认领预收冻结已生效')
    await loadList()
  } catch (err) {
    applyIdem.noteOutcome(err)
    applyError.value = err
  } finally {
    applySubmitting.value = false
  }
}

// ---- 详情、付款尝试、审计 ----

const drawerOpen = ref(false)
const detailLoading = ref(false)
const detail = ref<FinRow | null>(null)
const detailFetchError = ref<unknown | null>(null)
const payments = ref<FinRow[]>([])
const paymentsError = ref<unknown | null>(null)
const claimDetail = ref<FinRow | null>(null)
const auditTick = ref(0)

const activePaymentModel = computed(() =>
  buildPaymentDialogModel(String(detail.value?.status ?? ''), payments.value),
)
const hasActivePayment = computed(() => Boolean(activePaymentModel.value.activePayment))

async function loadPaymentsFor(refundId: string) {
  payments.value = []
  paymentsError.value = null
  if (!canListPayments.value) return
  try {
    const res = await findS2Records('fin_refund_payment', { refund_id: refundId }, { hydrateDetails: true, maxItems: 100 })
    payments.value = res.items
  } catch (err) {
    paymentsError.value = err
  }
}

async function loadDetail(id: string) {
  detailLoading.value = true
  detailFetchError.value = null
  try {
    const [refundRes] = await Promise.all([
      getS2Record('fin_refund', id),
      loadPaymentsFor(id),
    ])
    detail.value = refundRes
    claimDetail.value = null
    if (refundRes.claim_id && can('fin_claim', 'read')) {
      try {
        claimDetail.value = await getS2Record('fin_claim', String(refundRes.claim_id))
      } catch {
        claimDetail.value = null
      }
    }
  } catch (err) {
    detail.value = null
    detailFetchError.value = err
  } finally {
    detailLoading.value = false
  }
}

async function openDetail(row: FinRow) {
  drawerOpen.value = true
  auditTick.value += 1
  await loadDetail(strOrEmpty(row.id))
}

async function refreshDetail() {
  if (detail.value?.id) {
    await loadDetail(String(detail.value.id))
    await loadList()
  }
}

const detailActions = computed(() => (detail.value ? refundActionsFor(String(detail.value.status), can) : []))

const embeddedTrail = computed(() => {
  const d = detail.value
  if (!d) return []
  return [
    { label: '当前状态', value: `${finS2StatusLabel('refund', d.status)}（${strOrEmpty(d.status)}）` },
    { label: '审批单号（approval_id）', value: strOrEmpty(d.approval_id) || '（尚无审批消费记录）' },
    { label: '申请人（applicant_id）', value: strOrEmpty(d.applicant_id) },
    { label: '异名/退款依据凭据（proof_id）', value: strOrEmpty(d.proof_id) || '（未附）' },
    { label: '当前乐观锁版本（row_version）', value: strOrEmpty(d.row_version) },
    { label: '创建时间', value: formatDateTime(d.created_at == null ? null : String(d.created_at)) },
    { label: '最近更新时间', value: formatDateTime(d.updated_at == null ? null : String(d.updated_at)) },
  ]
})

// ---- 动作弹窗 ----

const smDialogOpen = ref(false)
const currentSpec = ref<SmActionSpec | null>(null)

function openSmAction(spec: SmActionSpec) {
  currentSpec.value = spec
  smDialogOpen.value = true
}

function submitSm(body: SmActionBody, key: string) {
  if (!detail.value || !currentSpec.value) return Promise.reject(new Error('缺少目标单据'))
  return actionRefund(String(detail.value.id), currentSpec.value.code, body, Number(detail.value.row_version), key)
}

async function onSmDone() {
  auditTick.value += 1
  ElMessage.success('动作执行成功，已刷新单据与留痕')
  await refreshDetail()
}

// ---- 付款弹窗 ----

const payDialogOpen = ref(false)
const payTargetRefund = ref<FinRow | null>(null)
const payTargetPayments = ref<FinRow[]>([])

async function openPaymentFor(row: FinRow) {
  let refundRow = row
  try {
    refundRow = await getS2Record('fin_refund', strOrEmpty(row.id))
  } catch {
    // 详情不可读时使用列表行
  }
  let pays: FinRow[] = []
  if (canListPayments.value) {
    try {
      pays = (await findS2Records('fin_refund_payment', { refund_id: strOrEmpty(row.id) }, { hydrateDetails: true, maxItems: 100 })).items
    } catch {
      pays = []
    }
  }
  payTargetRefund.value = refundRow
  payTargetPayments.value = pays
  payDialogOpen.value = true
}

async function onPaymentDone() {
  ElMessage.success('付款结果已登记')
  if (drawerOpen.value && detail.value?.id === payTargetRefund.value?.id) {
    auditTick.value += 1
    await refreshDetail()
  } else {
    await loadList()
  }
}

onMounted(() => {
  void loadList()
})
</script>

<template>
  <div class="fin-page" data-testid="page-UI-06-07">
    <PageHeader
      title="退款管理"
      ui-code="UI-06-07"
      description="退款申请、审批、付款核查与 unknown 防重付锁定、冻结/解冻与审计留痕；金额按 BigInt 分定点核对（REQ-06，API-06-010/011/031）"
    />

    <el-alert
      v-if="!canListRefund"
      type="warning"
      :closable="false"
      show-icon
      title="当前账号无退款列表查询权限（fin_refund:list，API-06-054）"
      description="服务端逐对象鉴权不会放行列表查询；请联系管理员授予退款查询权限，本页不以空列表伪装无权限。"
      data-testid="refund-no-permission-alert"
    />

    <template v-else>
      <el-card shadow="never" class="mb12">
        <template #header>
          <div class="card-head">
            <strong>退款申请池与核查队列（API-06-054）</strong>
            <el-space>
              <el-button size="small" :loading="loading" data-testid="refund-refresh-list-btn" @click="loadList">刷新列表</el-button>
              <el-button v-if="canCreateRefund" size="small" type="primary" data-testid="open-refund-apply-btn" @click="openApply">
                申请退款（冻结预收）
              </el-button>
            </el-space>
          </div>
        </template>

        <el-form inline label-position="top" @submit.prevent>
          <el-form-item label="单据状态（status 白名单）">
            <el-select v-model="statusFilter" clearable placeholder="全部状态" style="width: 210px" data-testid="refund-status-filter" @change="applyFilters">
              <el-option v-for="s in ['pending', 'ready', 'checking', 'failed', 'success', 'cancelled']" :key="s" :label="finS2StatusLabel('refund', s)" :value="s" />
            </el-select>
          </el-form-item>
          <el-form-item label="认领单 ID（claim_id）">
            <el-input v-model="claimIdFilter" clearable placeholder="认领单 UUID" style="width: 290px" data-testid="refund-claim-filter" @keyup.enter="applyFilters" />
          </el-form-item>
          <el-form-item label="合同 ID（contract_id）">
            <el-input v-model="contractIdFilter" clearable placeholder="合同 UUID" style="width: 290px" data-testid="refund-contract-filter" @keyup.enter="applyFilters" />
          </el-form-item>
          <el-form-item label="退款单号（仅本页客户端过滤）">
            <el-input v-model="localNoKeyword" clearable placeholder="输入单号片段" style="width: 200px" data-testid="refund-no-filter" />
          </el-form-item>
          <el-form-item label=" ">
            <el-button type="primary" plain data-testid="refund-apply-filter-btn" @click="applyFilters">查询</el-button>
            <el-button data-testid="refund-reset-filter-btn" @click="resetFilters">重置</el-button>
          </el-form-item>
        </el-form>

        <FinErrorAlert :error="listError" title="退款列表加载失败" @clear="listError = null" @retry="loadList" />
        <el-alert v-if="listNotice" type="info" :closable="true" :title="listNotice" class="mb10" @close="listNotice = ''" />
        <div v-if="Object.keys(detailErrors).length" class="muted-sm mb8">
          注意：部分行详情列读取受限（{{ Object.keys(detailErrors).length }} 行），列表列仍正常展示，未以猜测值填充。
        </div>

        <el-table v-loading="loading" :data="filteredRows" border stripe size="small" data-testid="refund-list-table" row-key="id">
          <el-table-column label="退款单号" min-width="180" fixed="left">
            <template #default="{ row }">
              <el-button link type="primary" :data-testid="`open-refund-${row.id}`" @click="openDetail(row)">{{ row.refund_no || row.id }}</el-button>
            </template>
          </el-table-column>
          <el-table-column label="金额" width="130" align="right">
            <template #default="{ row }"><strong>{{ formatMoney(row.amount) }}</strong></template>
          </el-table-column>
          <el-table-column label="状态（含冻结）" width="180">
            <template #default="{ row }">
              <S2StatusTag kind="refund" :value="row.status" />
            </template>
          </el-table-column>
          <el-table-column label="收款人（脱敏规则服务端控制）" min-width="150" show-overflow-tooltip>
            <template #default="{ row }">{{ row.payee ?? '详情加载后展示' }}</template>
          </el-table-column>
          <el-table-column label="收款账户（服务端脱敏）" width="165" show-overflow-tooltip>
            <template #default="{ row }">
              <span class="mono">{{ row.account_ref ?? '—' }}</span>
            </template>
          </el-table-column>
          <el-table-column label="认领单 / 合同" min-width="190">
            <template #default="{ row }">
              <div class="mono small">认领 {{ String(row.claim_id || '').slice(0, 8) }}…</div>
              <div class="mono small muted">合同 {{ String(row.contract_id || '').slice(0, 8) }}…</div>
            </template>
          </el-table-column>
          <el-table-column label="版本" width="80" align="center">
            <template #default="{ row }">v{{ row.row_version }}</template>
          </el-table-column>
          <el-table-column label="更新时间" width="170">
            <template #default="{ row }">{{ formatDateTime(row.updated_at) }}</template>
          </el-table-column>
          <el-table-column label="操作" width="260" fixed="right">
            <template #default="{ row }">
              <el-button link type="primary" size="small" :data-testid="`detail-refund-btn-${row.id}`" @click="openDetail(row)">详情/审批/审计</el-button>
              <el-button
                v-if="can('fin_refund_payment', 'create')"
                link
                :type="row.status === 'checking' ? 'warning' : 'success'"
                size="small"
                :data-testid="`pay-refund-btn-${row.id}`"
                @click="openPaymentFor(row)"
              >
                {{ row.status === 'checking' ? '核实付款（锁定）' : '登记付款' }}
              </el-button>
            </template>
          </el-table-column>
          <template #empty>
            <el-empty description="当前筛选条件下暂无可见退款单（服务端按数据范围过滤）" :image-size="60" />
          </template>
        </el-table>

        <div class="pager-bar mt12">
          <span class="muted-sm">游标分页：每页 {{ pageInfo.limit }} 条；当前已缓存游标栈 {{ cursorStack.length }} 层</span>
          <el-space>
            <el-button size="small" :disabled="!cursorStack.length || loading" data-testid="refund-prev-page-btn" @click="prevPage">上一页</el-button>
            <el-button size="small" :disabled="!pageInfo.has_more || loading" data-testid="refund-next-page-btn" @click="nextPage">下一页</el-button>
          </el-space>
        </div>
      </el-card>
    </template>

    <!-- 退款详情抽屉 -->
    <el-drawer v-model="drawerOpen" size="78%" title="退款单详情、审批、付款核查与审计" destroy-on-close data-testid="refund-detail-drawer">
      <div v-loading="detailLoading">
        <FinErrorAlert v-if="detailFetchError" :error="detailFetchError" title="退款详情读取失败" />
        <template v-if="detail">
          <div class="detail-head mb12" data-testid="refund-detail-head">
            <div>
              <h3>{{ detail.refund_no || detail.id }}</h3>
              <el-space class="mt4">
                <S2StatusTag kind="refund" :value="detail.status" />
                <el-tag size="small" type="info">row_version={{ detail.row_version }}</el-tag>
              </el-space>
            </div>
            <el-space wrap>
              <el-button
                v-if="can('fin_refund_payment', 'create')"
                type="success"
                :disabled="false"
                data-testid="detail-pay-btn"
                @click="openPaymentFor(detail)"
              >
                {{ hasActivePayment ? '核实未决流水（防重付锁定）' : '登记付款结果' }}
              </el-button>
              <el-button
                v-for="spec in detailActions"
                :key="spec.code"
                :type="spec.danger ? 'danger' : spec.code === 'sm0615-1-a01' ? 'primary' : 'warning'"
                :plain="spec.danger"
                :data-testid="`refund-action-btn-${spec.code}`"
                @click="openSmAction(spec)"
              >
                {{ spec.label }}（{{ spec.code.slice(-3) }}）
              </el-button>
            </el-space>
          </div>

          <el-descriptions :column="2" border size="small" class="mb12">
            <el-descriptions-item label="退款金额">{{ formatMoney(detail.amount) }}</el-descriptions-item>
            <el-descriptions-item label="单据 ID"><span class="mono small">{{ detail.id }}</span></el-descriptions-item>
            <el-descriptions-item label="收款人（payee）">{{ detail.payee || '—' }}</el-descriptions-item>
            <el-descriptions-item label="收款账号（account_ref，服务端脱敏）"><span class="mono">{{ detail.account_ref || '—' }}</span></el-descriptions-item>
            <el-descriptions-item label="认领单（claim_id）"><span class="mono small">{{ detail.claim_id }}</span></el-descriptions-item>
            <el-descriptions-item label="合同（contract_id）"><span class="mono small">{{ detail.contract_id || '—' }}</span></el-descriptions-item>
            <el-descriptions-item label="审批单（approval_id）"><span class="mono small">{{ detail.approval_id || '—' }}</span></el-descriptions-item>
            <el-descriptions-item label="申请人（applicant_id）"><span class="mono small">{{ detail.applicant_id || '—' }}</span></el-descriptions-item>
          </el-descriptions>

          <!-- 冻结 / 解冻勾稽展示 -->
          <el-card shadow="never" class="mb12 freeze-card" data-testid="refund-freeze-panel">
            <template #header>
              <strong>预收冻结与解冻勾稽（fin_claim.frozen / refunded）</strong>
            </template>
            <el-alert
              :type="detail.status === 'checking' ? 'warning' : detail.status === 'success' ? 'success' : detail.status === 'cancelled' ? 'info' : 'primary'"
              :closable="false"
              :title="refundFreezeSummary(String(detail.status))"
              class="mb10"
              data-testid="freeze-summary-alert"
            />
            <el-row :gutter="12">
              <el-col :xs="24" :sm="8">
                <div class="metric-label">本单当前占用认领冻结额（本单口径）</div>
                <div class="metric-value">{{ refundHoldsClaimFrozen(String(detail.status)) ? formatMoney(detail.amount) : formatMoney('0') }}</div>
              </el-col>
              <el-col :xs="24" :sm="16">
                <template v-if="claimDetail">
                  <div class="metric-label">
                    认领单当前：总额 {{ formatMoney(claimDetail.amount) }} · 已核销 {{ formatMoney(claimDetail.allocated) }} ·
                    已退 {{ formatMoney(claimDetail.refunded) }} · <strong>冻结中 {{ formatMoney(claimDetail.frozen) }}</strong> ·
                    剩余可用（BigInt 分精确计算） <strong data-testid="claim-available-amount">{{ claimAvailableMinor(claimDetail) !== null ? minorToMoney(claimAvailableMinor(claimDetail)!) : '—' }}</strong>
                  </div>
                  <div class="mono small mt4">
                    勾稽关系：剩余可用 = 认领总额 − 已核销 allocated − 已退 refunded − 冻结 frozen（单位：元）
                  </div>
                </template>
                <div v-else class="muted-sm">当前角色未加载认领详情（需 fin_claim:read 权限），仅展示本单冻结口径；解冻通过取消动作（a06/a07/a08）完成。</div>
              </el-col>
            </el-row>
          </el-card>

          <!-- unknown 防重付提示 -->
          <el-alert
            v-if="hasActivePayment"
            type="error"
            :closable="false"
            show-icon
            class="mb12"
            data-testid="refund-unknown-banner"
            :title="`存在未决付款尝试（attempt=${activePaymentModel.attempt}）：原流水核实完成前不能再次付款`"
            :description="activePaymentModel.notice"
          />

          <el-card shadow="never" class="mb12" data-testid="refund-payments-card">
            <template #header>
              <div class="card-head">
                <strong>付款尝试与核查记录（fin_refund_payment · API-06-055）</strong>
                <el-button
                  v-if="can('fin_refund_payment', 'create')"
                  size="small"
                  type="primary"
                  plain
                  data-testid="payments-card-register-btn"
                  @click="openPaymentFor(detail)"
                >
                  登记/核实付款
                </el-button>
              </div>
            </template>
            <el-alert
              v-if="!canListPayments"
              type="info"
              :closable="false"
              show-icon
              title="当前角色未开放付款尝试列表查询权限（API-06-055），故不拉取也不伪装为“无付款记录”。"
            />
            <FinErrorAlert v-else :error="paymentsError" title="付款尝试加载失败" @clear="paymentsError = null" @retry="() => loadPaymentsFor(String(detail!.id))" />
            <el-table v-if="canListPayments" :data="payments" size="small" border stripe data-testid="refund-payments-table">
              <el-table-column label="attempt" width="80" align="center">
                <template #default="{ row }"><strong>{{ row.attempt ?? '—' }}</strong></template>
              </el-table-column>
              <el-table-column label="尝试状态" width="175">
                <template #default="{ row }"><S2StatusTag kind="refund_payment" :value="row.status" /></template>
              </el-table-column>
              <el-table-column label="金额" width="120" align="right">
                <template #default="{ row }">{{ formatMoney(row.amount) }}</template>
              </el-table-column>
              <el-table-column label="流水标识（reference）" min-width="150" show-overflow-tooltip>
                <template #default="{ row }">{{ row.reference || '—' }}</template>
              </el-table-column>
              <el-table-column label="实际支付时间" width="165">
                <template #default="{ row }">{{ formatDateTime(row.paid_at) }}</template>
              </el-table-column>
              <el-table-column label="凭据 / 期间 / 版本" min-width="210">
                <template #default="{ row }">
                  <div class="mono small">proof: {{ String(row.proof_id || '—').slice(0, 8) }}</div>
                  <div class="mono small">period: {{ String(row.period_id || '—').slice(0, 8) }} · v{{ row.row_version }}</div>
                </template>
              </el-table-column>
            </el-table>
          </el-card>

          <AuditTrailPanel
            :key="`${detail.id}:${auditTick}`"
            object-type="fin_refund"
            :object-id="String(detail.id)"
            :embedded-trail="embeddedTrail"
          />
        </template>
      </div>
    </el-drawer>

    <!-- 申请退款弹窗 -->
    <el-dialog v-model="applyOpen" title="申请退款（API-06-010，冻结认领预收）" width="680px" destroy-on-close data-testid="refund-apply-dialog">
      <el-alert
        type="info"
        :closable="false"
        show-icon
        title="仅可对已核实认领（approved）申请退款；申请成功同事务增加认领冻结额 frozen。本页不提供导出、附件上传或线下回签入口。"
        class="mb12"
      />
      <el-form label-position="top">
        <el-form-item label="已核实认领单（claim_id）" required>
          <div class="inline-row">
            <el-input v-model="applyForm.claim_id" placeholder="认领单 UUID" data-testid="apply-claim-id-input" />
            <el-select v-if="claimOptions.length" placeholder="选择本人可见认领" filterable style="width: 260px" data-testid="apply-claim-select" @change="(v: string) => { applyForm.claim_id = v; onSelectClaim(v) }">
              <el-option
                v-for="c in claimOptions"
                :key="String(c.id)"
                :value="String(c.id)"
                :label="`认领 ${String(c.id).slice(0, 8)} 金额 ${minorToMoney(parseMinor(String(c.amount ?? '0')) ?? 0n)} 冻结 ${minorToMoney(parseMinor(String(c.frozen ?? '0')) ?? 0n)} 可用 ${minorToMoney(claimAvailableMinor(c) ?? 0n)}`"
              />
            </el-select>
          </div>
          <div v-if="selectedClaim" class="claim-brief">
            认领金额 {{ formatMoney(selectedClaim.amount) }} · 已核销 {{ formatMoney(selectedClaim.allocated) }} ·
            已退 {{ formatMoney(selectedClaim.refunded) }} · 冻结 {{ formatMoney(selectedClaim.frozen) }} ·
            <strong>可用余额（BigInt）：{{ claimAvailableMinor(selectedClaim) !== null ? minorToMoney(claimAvailableMinor(selectedClaim)!) : '—' }}</strong>
          </div>
        </el-form-item>
        <FinErrorAlert v-if="claimLookupError" :error="claimLookupError" title="认领下拉加载受限（可手工输入 UUID）" />

        <el-form-item label="退款金额（amount，元）" :error="applyAmountExceeds ? '申请金额超过该认领当前可用余额（可提交验证服务端 409 拒绝）' : ''" required>
          <el-input v-model="applyForm.amount" placeholder="如 1000.00" data-testid="apply-amount-input" />
        </el-form-item>
        <el-form-item label="收款人名称（payee）" required>
          <el-input v-model="applyForm.payee" placeholder="须与原付款方或客户名称一致（异名需附有效凭据）" data-testid="apply-payee-input" />
        </el-form-item>
        <el-form-item label="收款账号（account_ref）" required>
          <el-input v-model="applyForm.account_ref" placeholder="收款银行账号" data-testid="apply-account-ref-input" />
        </el-form-item>
        <el-form-item label="退款原因（reason）" required>
          <el-input v-model="applyForm.reason" type="textarea" :rows="2" maxlength="500" show-word-limit data-testid="apply-reason-input" />
        </el-form-item>
        <el-form-item label="异名收款/退款依据凭据 UUID（proof_id，可选）">
          <el-input v-model="applyForm.proof_id" placeholder="异名收款审批时须为 ready 状态凭据 UUID" data-testid="apply-proof-id-input" />
        </el-form-item>
      </el-form>
      <FinErrorAlert :error="applyError" title="申请退款返回" @clear="applyError = null" />
      <template #footer>
        <el-button @click="applyOpen = false">取消</el-button>
        <el-button type="primary" :loading="applySubmitting" data-testid="submit-refund-apply-btn" @click="submitApply">提交退款申请</el-button>
      </template>
    </el-dialog>

    <!-- 通用状态动作弹窗 -->
    <S2ActionDialog
      v-model="smDialogOpen"
      :title="currentSpec ? `${currentSpec.label}（${currentSpec.code}）` : '状态动作'"
      :spec="currentSpec"
      resource="fin_refund"
      :object-id="String(detail?.id || '')"
      :object-label="String(detail?.refund_no || detail?.id || '')"
      :row-version="Number(detail?.row_version || 1)"
      :prior-approval-id="detail?.approval_id ? String(detail.approval_id) : null"
      :unfreeze-amount="currentSpec && ['sm0615-1-a06', 'sm0615-1-a07', 'sm0615-1-a08'].includes(currentSpec.code) ? String(detail?.amount || '0') : null"
      :submit-action="submitSm"
      @done="onSmDone"
      @refresh="refreshDetail"
    />

    <!-- 付款核查弹窗（防重付） -->
    <RefundPaymentDialog
      v-model="payDialogOpen"
      :refund="payTargetRefund"
      :payments="payTargetPayments"
      @done="onPaymentDone"
    />
  </div>
</template>

<style scoped>
.fin-page {
  padding: 4px 2px;
}
.mb12 {
  margin-bottom: 12px;
}
.mb10 {
  margin-bottom: 10px;
}
.mb8 {
  margin-bottom: 8px;
}
.mt12 {
  margin-top: 12px;
}
.mt4 {
  margin-top: 4px;
}
.card-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 12px;
  flex-wrap: wrap;
}
.muted-sm {
  font-size: 12px;
  color: #909399;
}
.muted {
  color: #909399;
}
.small {
  font-size: 12px;
}
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
}
.pager-bar {
  display: flex;
  justify-content: space-between;
  align-items: center;
}
.detail-head {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 12px;
  flex-wrap: wrap;
}
.detail-head h3 {
  margin: 0;
}
.freeze-card {
  background: #fcfcfd;
}
.metric-label {
  font-size: 12px;
  color: #606266;
}
.metric-value {
  font-size: 20px;
  font-weight: 700;
  margin-top: 4px;
}
.inline-row {
  display: flex;
  width: 100%;
  gap: 8px;
}
.claim-brief {
  font-size: 12px;
  color: #606266;
  margin-top: 6px;
}
</style>
