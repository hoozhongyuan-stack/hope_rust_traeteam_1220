<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import FinStatusPill from '@/components/finance/FinStatusPill.vue'
import FinErrorAlert from '@/components/finance/FinErrorAlert.vue'
import CreateReceiptDialog from '@/components/finance/CreateReceiptDialog.vue'
import FinActionDialog, { type FinActionTarget } from '@/components/finance/FinActionDialog.vue'
import {
  finApi,
  findManyFinRecords,
  getFinRecord,
  downloadFinanceFile,
  saveBlobDownload,
  uploadFinanceFile,
  validateUploadFile,
  type FinRow,
} from '@/lib/apiFinance'
import {
  IdempotencySession,
  formatBeijingTime,
  isUuid,
  parseCsvLine,
  precheckBankCsvClient,
  strOrEmpty,
  type CsvClientPrecheck,
} from '@/lib/financeRules'
import { useSessionStore } from '@/stores/session'
import { useCursorList } from '@/composables/useCursorList'

const router = useRouter()
const session = useSessionStore()

const canReceiptList = computed(() => session.can('API-06-050') || session.canResource('fin_receipt', 'list'))
const canReceiptRead = computed(() => session.can('API-06-075') || session.canResource('fin_receipt', 'read'))
const canCreateReceipt = computed(() => session.can('API-06-006') || session.canResource('fin_receipt', 'create'))
const canImportList = computed(() => session.can('API-06-049') || session.canResource('fin_import', 'list'))
const canPrecheck = computed(() => session.can('API-06-005') || session.canResource('fin_import', 'precheck'))
const canRunImport = computed(() => session.can('API-06-027') || session.canResource('fin_import', 'sm0610-1-a01'))
const canClaimList = computed(() => session.can('API-06-051') || session.canResource('fin_claim', 'list'))

const activeTab = ref<'receipts' | 'imports'>('receipts')

const accounts = ref<FinRow[]>([])
const accountsError = ref<unknown | null>(null)
const openPeriods = ref<FinRow[]>([])
const selectedAccountFilter = ref('') // '' 表示全部账户（含停用历史）

const activeAccounts = computed(() => accounts.value.filter((a) => a.active === true || a.active === 'true'))

const contextAccount = computed(() => {
  if (selectedAccountFilter.value) return accounts.value.find((a) => strOrEmpty(a.id) === selectedAccountFilter.value) || null
  return activeAccounts.value[0] || accounts.value[0] || null
})

const contextOpenPeriods = computed(() => {
  const eid = strOrEmpty(contextAccount.value?.entity_id)
  if (!eid) return openPeriods.value
  return openPeriods.value.filter((p) => !p.entity_id || strOrEmpty(p.entity_id) === eid)
})

const hasOpenPeriodForContext = computed(() => contextOpenPeriods.value.length > 0)

async function loadAccountsAndPeriods() {
  try {
    const accs = await findManyFinRecords('fin_bank_account', {}, { maxItems: 100, hydrateDetails: true })
    accounts.value = accs.items
  } catch (err) {
    accountsError.value = err
  }
  try {
    const ps = await findManyFinRecords('fin_period', { status: 'open' }, { maxItems: 100, hydrateDetails: true })
    openPeriods.value = ps.items
  } catch {
    openPeriods.value = []
  }
}

// 到账列表
const receiptsList = useCursorList('fin_receipt', 20, true)
const receiptFilters = reactive({ status: '', import_id: '', tradeNoLocal: '' })
const receiptClaimStats = ref<Record<string, { approved: string; pending: string; remain: string }>>({})

function receiptServerFilters(): Record<string, string> {
  const f: Record<string, string> = {}
  if (selectedAccountFilter.value) f.account_id = selectedAccountFilter.value
  if (receiptFilters.status) f.status = receiptFilters.status
  if (receiptFilters.import_id.trim()) f.import_id = receiptFilters.import_id.trim()
  return f
}

const displayedReceipts = computed(() =>
  receiptsList.rows.value.filter((r) => !receiptFilters.tradeNoLocal.trim() || strOrEmpty(r.trade_no).includes(receiptFilters.tradeNoLocal.trim())),
)

async function loadReceipts(reset = true) {
  if (receiptFilters.import_id.trim() && !isUuid(receiptFilters.import_id.trim())) {
    ElMessage.warning('import_id 须为合法 UUID')
    return
  }
  await receiptsList.reload(receiptServerFilters(), reset)
  if (canClaimList.value) await computeClaimStats()
}

async function computeClaimStats() {
  const stats: Record<string, { approved: string; pending: string; remain: string }> = {}
  const rows = receiptsList.rows.value
  await Promise.all(
    rows.map(async (r) => {
      const rid = strOrEmpty(r.id)
      try {
        const cs = await findManyFinRecords('fin_claim', { receipt_id: rid }, { maxItems: 50, hydrateDetails: false })
        let approvedSum = 0n
        let pendingSum = 0n
        for (const c of cs.items) {
          const m = /^\d+(\.\d{1,2})?$/.test(strOrEmpty(c.amount)) ? parseCents(strOrEmpty(c.amount)) : 0n
          if (c.status === 'approved') approvedSum += m
          else if (c.status === 'pending') pendingSum += m
        }
        const total = parseCents(strOrEmpty(r.amount) || '0')
        const remain = total - approvedSum - pendingSum
        stats[rid] = {
          approved: centsToText(approvedSum),
          pending: centsToText(pendingSum),
          remain: centsToText(remain > 0n ? remain : 0n),
        }
      } catch {
        // 单条读取失败则留空
      }
    }),
  )
  receiptClaimStats.value = stats
}

function parseCents(s: string): bigint {
  const neg = s.startsWith('-')
  const u = neg ? s.slice(1) : s
  const [i, f = ''] = u.split('.')
  const v = BigInt(i || '0') * 100n + BigInt((f + '00').slice(0, 2))
  return neg ? -v : v
}

function centsToText(v: bigint): string {
  const neg = v < 0n
  const abs = (neg ? -v : v).toString().padStart(3, '0')
  return `${neg ? '-' : ''}${abs.slice(0, -2)}.${abs.slice(-2)}`
}

// 到账详情抽屉
const receiptDrawer = ref(false)
const receiptDetail = ref<FinRow | null>(null)
const receiptDetailError = ref<unknown | null>(null)
const receiptDetailClaims = ref<FinRow[]>([])

async function openReceiptDetail(row: FinRow) {
  receiptDrawer.value = true
  receiptDetail.value = row
  receiptDetailError.value = null
  receiptDetailClaims.value = []
  try {
    receiptDetail.value = await getFinRecord('fin_receipt', strOrEmpty(row.id))
  } catch (err) {
    receiptDetailError.value = err
  }
  if (canClaimList.value) {
    try {
      const cs = await findManyFinRecords('fin_claim', { receipt_id: strOrEmpty(row.id) }, { maxItems: 50, hydrateDetails: true })
      receiptDetailClaims.value = cs.items
    } catch {
      receiptDetailClaims.value = []
    }
  }
}

const receiptDetailFundBar = computed(() => {
  if (!receiptDetail.value) return null
  let approved = 0n
  let pending = 0n
  for (const c of receiptDetailClaims.value) {
    const m = parseCents(strOrEmpty(c.amount) || '0')
    if (c.status === 'approved') approved += m
    else if (c.status === 'pending') pending += m
  }
  const total = parseCents(strOrEmpty(receiptDetail.value.amount) || '0')
  const remain = total - approved - pending
  return { total: centsToText(total), approved: centsToText(approved), pending: centsToText(pending), remain: centsToText(remain > 0n ? remain : 0n) }
})

const fileError = ref<unknown | null>(null)

async function downloadFile(fileId: string) {
  if (!isUuid(fileId)) return
  fileError.value = null
  try {
    const { blob, filename } = await downloadFinanceFile(fileId)
    saveBlobDownload(blob, filename)
  } catch (err) {
    fileError.value = err
  }
}

// 登记到账
const createReceiptVisible = ref(false)
function openCreateReceipt() {
  if (!hasOpenPeriodForContext.value) {
    ElMessage.warning('当前主体无开放财务期间，无法登记/确认到账，请先在账期页建立期间')
    return
  }
  createReceiptVisible.value = true
}

// 导入预检向导（两步）
const importsList = useCursorList('fin_import', 20, true)
const importFilters = reactive({ status: '' })
const precheckForm = reactive({ account_id: '' })
const csvFile = ref<{ name: string; type?: string; size: number; file: File } | null>(null)
const localCsvPreview = ref<CsvClientPrecheck | null>(null)
const uploadedImportFileId = ref('')
const precheckUploading = ref(false)
const precheckRunning = ref(false)
const precheckErrObj = ref<unknown | null>(null)
const precheckIdem = new IdempotencySession()
const precheckResult = ref<FinRow | null>(null)
const precheckStats = ref<{ total: number; accepted: number; rejected: number; dupCount: number; formatCount: number } | null>(null)

interface DiffRow {
  lineNo: string
  tradeNo: string
  payer: string
  amount: string
  reason: string
  guide: string
}

const selectedImportDetail = ref<FinRow | null>(null)
const diffRows = ref<DiffRow[]>([])
const diffLoading = ref(false)
const diffError = ref('')
const diffRawText = ref('')

function guideForReason(reason: string): string {
  if (reason.includes('重复') || reason.includes('已存在') || reason.toLowerCase().includes('dup')) {
    return '重复行已自动忽略不重复入账'
  }
  return '列不符请修正原文件后新建预检批次'
}

async function parseErrorReport(fileId: string): Promise<{ rows: DiffRow[]; raw: string }> {
  const { blob } = await downloadFinanceFile(fileId)
  const raw = await blob.text()
  const lines = raw.split(/\r?\n/).filter((l) => l.trim().length > 0)
  const rows: DiffRow[] = []
  for (const line of lines) {
    const cols = parseCsvLine(line)
    if (cols[0] === '行号' || cols[0].toLowerCase() === 'line') continue
    const reason = cols.slice(4).join(' ') || strOrEmpty(cols[4])
    rows.push({
      lineNo: strOrEmpty(cols[0]),
      tradeNo: strOrEmpty(cols[1]),
      payer: strOrEmpty(cols[2]),
      amount: strOrEmpty(cols[3]),
      reason,
      guide: guideForReason(reason),
    })
  }
  return { rows, raw }
}

function onCsvFileSelected(e: Event) {
  const input = e.target as HTMLInputElement
  const file = input.files?.[0]
  if (!file) return
  localCsvPreview.value = null
  uploadedImportFileId.value = ''
  precheckResult.value = null
  precheckStats.value = null
  precheckErrObj.value = null
  if (file.size > 0 && file.size <= 512 * 1024) {
    void file.text().then((t) => {
      const currency = strOrEmpty(accounts.value.find((a) => strOrEmpty(a.id) === precheckForm.account_id)?.currency)
      localCsvPreview.value = precheckBankCsvClient(t, currency)
    })
  }
  csvFile.value = { name: file.name, type: file.type, size: file.size, file }
}

async function runPrecheck() {
  precheckErrObj.value = null
  if (!isUuid(precheckForm.account_id)) {
    ElMessage.warning('请先选择本方银行账户')
    return
  }
  if (!csvFile.value) {
    ElMessage.warning('请先选择银行流水 CSV 文件')
    return
  }
  const problem = validateUploadFile(csvFile.value)
  if (problem) {
    ElMessage.warning(problem)
    return
  }
  precheckUploading.value = true
  try {
    if (!uploadedImportFileId.value) {
      const up = await uploadFinanceFile(csvFile.value.file, 'bank_statement_import')
      uploadedImportFileId.value = up.fileId
    }
    precheckUploading.value = false
    precheckRunning.value = true
    const res = await finApi.precheckImport({ account_id: precheckForm.account_id, file_id: uploadedImportFileId.value }, precheckIdem.key)
    precheckResult.value = { ...res.data, id: res.data.import_id }
    if (canImportList.value) {
      if (activeTab.value !== 'imports') activeTab.value = 'imports'
      await loadImports(true)
    }
    await selectImportBatch({ id: res.data.import_id })
    await computePrecheckSummary()
    ElMessage.success('预检完成（预检只生成预检批次，不直接记到账）')
  } catch (err) {
    precheckErrObj.value = err
    precheckIdem.noteOutcome(err)
  } finally {
    precheckUploading.value = false
    precheckRunning.value = false
  }
}

async function computePrecheckSummary() {
  precheckStats.value = null
  const p = precheckResult.value
  if (!p) return
  const accepted = Number(p.accepted ?? 0)
  const rejected = Number(p.rejected ?? 0)
  let dupCount = 0
  let formatCount = 0
  if (p.errors_id) {
    try {
      const { rows } = await parseErrorReport(strOrEmpty(p.errors_id))
      for (const r of rows) {
        if (r.reason.includes('重复') || r.reason.includes('已存在')) dupCount += 1
        else formatCount += 1
      }
    } catch {
      // 错误文件不可读时保留汇总
    }
  }
  precheckStats.value = { total: accepted + rejected, accepted, rejected, dupCount, formatCount }
}

function downloadStandardTemplate() {
  const content = '交易日期,交易号,付款方,金额,币种,用途\n2026-12-01,TX-DEMO-001,示例客户有限公司,10000.00,CNY,合同首付款\n'
  saveBlobDownload(new Blob([content], { type: 'text/csv;charset=utf-8' }), '银行流水标准模板.csv')
}

async function loadImports(reset = true) {
  const f: Record<string, string> = {}
  if (selectedAccountFilter.value) f.account_id = selectedAccountFilter.value
  if (importFilters.status) f.status = importFilters.status
  await importsList.reload(f, reset)
}

async function selectImportBatch(row: FinRow) {
  diffLoading.value = true
  diffError.value = ''
  diffRows.value = []
  diffRawText.value = ''
  try {
    const full = await getFinRecord('fin_import', strOrEmpty(row.id))
    selectedImportDetail.value = full
    if (full.errors_id) {
      const { rows, raw } = await parseErrorReport(strOrEmpty(full.errors_id))
      diffRows.value = rows
      diffRawText.value = raw
    }
  } catch (err) {
    diffError.value = err instanceof Error ? err.message : String(err)
  } finally {
    diffLoading.value = false
  }
}

const importActionVisible = ref(false)
const importActionTargets = ref<FinActionTarget[]>([])
const pollingNote = ref('')

function openImportAction(row: FinRow) {
  if (row.status === 'running') {
    ElMessage.warning('批次处理中（running），导入按钮已禁用防止重复触发')
    return
  }
  if (row.status !== 'pending' && row.status !== 'failed') {
    ElMessage.warning('仅 pending 或 failed 批次可执行导入/补导')
    return
  }
  importActionTargets.value = [
    {
      id: strOrEmpty(row.id),
      label: strOrEmpty(row.id).slice(0, 13) + '…',
      rowVersion: Number(row.row_version) || 1,
      subtitle: `accepted=${strOrEmpty(row.accepted)} rejected=${strOrEmpty(row.rejected)} · ${strOrEmpty(row.status)}`,
      meta: row,
    },
  ]
  importActionVisible.value = true
}

/** 导入后轮询保护：若批次仍停留在 running，做最多 5 次有界轮询并允许手动刷新（不无限轮询）。 */
async function onImportDone(summary: { succeeded: number; failed: number }) {
  await loadImports(false)
  await loadReceipts(true)
  if (importActionTargets.value.length > 0) {
    const id = importActionTargets.value[0].id
    let latest = await getFinRecord('fin_import', id).catch(() => null)
    let tries = 0
    while (latest && latest.status === 'running' && tries < 5) {
      pollingNote.value = `批次仍在 running，有界状态确认第 ${tries + 1}/5 次…`
      await new Promise((resolve) => setTimeout(resolve, 2000))
      latest = await getFinRecord('fin_import', id).catch(() => latest)
      tries += 1
    }
    pollingNote.value = ''
    if (latest) {
      selectedImportDetail.value = latest
      await selectImportBatch(latest)
    }
  }
  void summary
}

watch(activeTab, (t) => {
  if (t === 'imports' && canImportList.value && importsList.rows.value.length === 0) void loadImports(true)
  if (t === 'receipts' && canReceiptList.value && receiptsList.rows.value.length === 0) void loadReceipts(true)
})

watch(
  () => session.contextEpoch,
  () => {
    receiptsList.clear()
    importsList.clear()
    receiptDetail.value = null
    selectedImportDetail.value = null
    diffRows.value = []
    void loadAccountsAndPeriods().then(() => {
      if (canReceiptList.value) void loadReceipts(true)
    })
  },
)

onMounted(async () => {
  await loadAccountsAndPeriods()
  if (!precheckForm.account_id && activeAccounts.value.length > 0) precheckForm.account_id = strOrEmpty(activeAccounts.value[0].id)
  if (canReceiptList.value) await loadReceipts(true)
  if (canImportList.value) await loadImports(true)
})
</script>

<template>
  <div class="fin-page" data-testid="page-UI-06-04">
    <PageHeader title="到账与银行流水导入" ui-code="UI-06-04" description="账户与开放期核验、手工登记到账、银行流水预检与导入（REQ-06）" />

    <!-- 上方账户选择条 -->
    <el-card shadow="never" class="mb12" data-testid="receipt-account-bar">
      <div class="bar-row">
        <el-form inline label-position="top" @submit.prevent>
          <el-form-item label="账户筛选（默认全部/含停用；新建仅启用账户）">
            <el-select v-model="selectedAccountFilter" clearable filterable placeholder="全部账户（含停用历史）" style="width: 340px" @change="() => { loadReceipts(true); loadImports(true) }">
              <el-option v-for="a in accounts" :key="strOrEmpty(a.id)" :label="`${strOrEmpty(a.code)} · ${strOrEmpty(a.institution)}${a.active ? '' : '（已停用）'} · ${strOrEmpty(a.currency)}`" :value="strOrEmpty(a.id)" />
            </el-select>
          </el-form-item>
        </el-form>
        <div v-if="contextAccount" class="cur-info">
          <span>当前参考账户币种：<strong>{{ strOrEmpty(contextAccount.currency) }}</strong></span>
          <span class="ml12">开放期提示：</span>
          <template v-if="contextOpenPeriods.length">
            <el-tag v-for="p in contextOpenPeriods.slice(0, 2)" :key="strOrEmpty(p.id)" size="small" type="success" class="mr4">
              开放 {{ strOrEmpty(p.starts_on) }} ～ {{ strOrEmpty(p.ends_on) }}
            </el-tag>
          </template>
          <el-tag v-else size="small" type="danger">无开放期</el-tag>
        </div>
      </div>
      <el-alert
        v-if="!hasOpenPeriodForContext"
        type="warning"
        :closable="false"
        show-icon
        title="当前主体无开放财务期间，无法登记/确认到账，请先在账期页建立期间"
        class="mt8"
        data-testid="no-open-period-warning"
      />
      <FinErrorAlert :error="accountsError" title="加载银行账户" @clear="accountsError = null" />
      <div class="perm-note">常驻提示：<strong>到账登记与认领不计销售回款；完成核销分配后才计入净核销</strong></div>
    </el-card>

    <el-tabs v-model="activeTab">
      <el-tab-pane v-if="canReceiptList" label="手工登记与到账列表" name="receipts">
        <el-card shadow="never" class="mb12">
          <div class="flex-between mb10">
            <el-form inline @submit.prevent>
              <el-form-item label="认领状态">
                <el-select v-model="receiptFilters.status" clearable placeholder="全部状态" style="width: 145px">
                  <el-option label="未认领（unclaimed）" value="unclaimed" />
                  <el-option label="部分认领（partial）" value="partial" />
                  <el-option label="已认领（claimed）" value="claimed" />
                </el-select>
              </el-form-item>
              <el-form-item label="导入批次 import_id">
                <el-input v-model="receiptFilters.import_id" clearable placeholder="UUID（服务端过滤）" style="width: 230px" />
              </el-form-item>
              <el-form-item label="交易号（仅当前页）">
                <el-input v-model="receiptFilters.tradeNoLocal" clearable placeholder="本地筛选当前页" style="width: 160px" />
              </el-form-item>
              <el-button type="primary" plain :loading="receiptsList.loading.value" @click="loadReceipts(true)">查询</el-button>
            </el-form>
            <el-tooltip :disabled="hasOpenPeriodForContext" content="当前主体无开放财务期间，无法登记到账">
              <span>
                <el-button v-if="canCreateReceipt" type="primary" :disabled="!hasOpenPeriodForContext" data-testid="btn-create-receipt" @click="openCreateReceipt">登记到账</el-button>
              </span>
            </el-tooltip>
          </div>
          <ErrorBanner :error="receiptsList.error.value" :retryable="true" @retry="loadReceipts(false)" />

          <el-table :data="displayedReceipts" v-loading="receiptsList.loading.value" stripe border row-key="id" data-testid="receipts-table">
            <el-table-column label="到账单号" min-width="145">
              <template #default="{ row }"><span class="mono">{{ strOrEmpty(row.receipt_no) }}</span></template>
            </el-table-column>
            <el-table-column label="银行交易号" min-width="130">
              <template #default="{ row }">{{ strOrEmpty(row.trade_no) || '—' }}</template>
            </el-table-column>
            <el-table-column label="付款人" min-width="150">
              <template #default="{ row }">{{ strOrEmpty(row.payer) }}</template>
            </el-table-column>
            <el-table-column label="到账时间（北京）" width="155">
              <template #default="{ row }">{{ formatBeijingTime(row.received_at) }}</template>
            </el-table-column>
            <el-table-column label="币种 / 金额" width="135">
              <template #default="{ row }"><span class="mono">{{ strOrEmpty(row.currency) }} {{ strOrEmpty(row.amount) }}</span></template>
            </el-table-column>
            <el-table-column label="用途" width="100">
              <template #default="{ row }">{{ row.purpose ? strOrEmpty(row.purpose) : '—（接口未返回）' }}</template>
            </el-table-column>
            <el-table-column label="已确认认领 / 剩余可认领*" width="165">
              <template #default="{ row }">
                <span v-if="receiptClaimStats[strOrEmpty(row.id)]" class="mono">
                  {{ receiptClaimStats[strOrEmpty(row.id)].approved }} / {{ receiptClaimStats[strOrEmpty(row.id)].remain }}
                </span>
                <span v-else>—</span>
              </template>
            </el-table-column>
            <el-table-column label="状态" width="105">
              <template #default="{ row }"><FinStatusPill kind="receipt" :value="row.status" /></template>
            </el-table-column>
            <el-table-column label="关联导入批次" width="120">
              <template #default="{ row }"><span class="mono">{{ row.import_id ? strOrEmpty(row.import_id).slice(0, 8) + '…' : '手工登记' }}</span></template>
            </el-table-column>
            <el-table-column label="凭据 / 详情" width="155" fixed="right">
              <template #default="{ row }">
                <el-space size="small">
                  <el-button link size="small" type="primary" @click="openReceiptDetail(row)">详情</el-button>
                  <el-button v-if="row.proof_id" link size="small" @click="downloadFile(strOrEmpty(row.proof_id))">凭据</el-button>
                </el-space>
              </template>
            </el-table-column>
          </el-table>
          <p class="muted-sm mt6">* 已确认认领 = 关联 approved 认领合计（按当前已加载关联申请汇总）；剩余可认领 = 到账总额 − 已核实 − 待核实占用（精确口径见下方详情资金条）。</p>

          <div class="pager mt10">
            <span class="muted-sm">第 {{ receiptsList.pageIndex.value }} 页 · 本页 {{ displayedReceipts.length }} 条 · {{ receiptsList.hasMore.value ? '还有下一页' : '已到末页' }}</span>
            <el-space>
              <el-button size="small" :disabled="receiptsList.pageIndex.value <= 1" @click="receiptsList.prev(receiptServerFilters())">上一页</el-button>
              <el-button size="small" :disabled="!receiptsList.hasMore.value" @click="receiptsList.next(receiptServerFilters())">下一页</el-button>
            </el-space>
          </div>
        </el-card>
      </el-tab-pane>

      <el-tab-pane v-if="canImportList || canPrecheck" label="银行流水导入预检" name="imports">
        <!-- 两步向导 Step 1 -->
        <el-card shadow="never" class="mb12" data-testid="import-step1-card">
          <template #header>
            <div class="flex-between">
              <span>第 1 步：上传银行流水并预检（API-06-005，只预检不直接记到账）</span>
              <el-button size="small" plain @click="downloadStandardTemplate">下载标准模板 CSV</el-button>
            </div>
          </template>
          <el-form inline label-position="top" @submit.prevent>
            <el-form-item label="本方账户 account_id（启用账户）" required>
              <el-select v-model="precheckForm.account_id" placeholder="选择账户" style="width: 280px" @change="() => { uploadedImportFileId = ''; localCsvPreview = null }">
                <el-option v-for="a in activeAccounts" :key="strOrEmpty(a.id)" :label="`${strOrEmpty(a.code)} · ${strOrEmpty(a.institution)}（${strOrEmpty(a.currency)}）`" :value="strOrEmpty(a.id)" />
              </el-select>
            </el-form-item>
            <el-form-item label="银行流水 CSV 文件" required>
              <label class="file-pick">
                <el-button plain>选择 CSV 文件</el-button>
                <input type="file" accept=".csv,text/csv" class="hidden-file" @change="onCsvFileSelected" />
              </label>
              <span v-if="csvFile" class="ml8 fname">{{ csvFile.name }}（{{ csvFile.size }} B）{{ uploadedImportFileId ? '· 已上传就绪' : '' }}</span>
            </el-form-item>
            <el-form-item label=" ">
              <el-button v-if="canPrecheck" type="primary" :loading="precheckUploading || precheckRunning" data-testid="btn-run-precheck" @click="runPrecheck">
                银行流水预检
              </el-button>
            </el-form-item>
          </el-form>

          <div v-if="localCsvPreview" class="local-preview" data-testid="csv-local-preview">
            <p>
              本地预检预览：共 {{ localCsvPreview.totalRows }} 行，本地格式初判可过 {{ localCsvPreview.acceptedGuess }} 行、疑似异常 {{ localCsvPreview.rejectedGuess }} 行。
              <span class="muted-sm">{{ localCsvPreview.message }}</span>
            </p>
          </div>

          <FinErrorAlert :error="precheckErrObj" title="银行流水预检" @retry="runPrecheck" @clear="precheckErrObj = null" />

          <el-alert v-if="precheckResult && precheckStats" type="success" :closable="false" show-icon class="mt10" data-testid="precheck-summary-card">
            <template #title>
              预检批次已生成（status=pending，import_id=<code class="mono">{{ strOrEmpty(precheckResult.import_id || precheckResult.id) }}</code>）
            </template>
            <div class="pre-grid">
              <div>总行数：<strong>{{ precheckStats.total }}</strong></div>
              <div>可导入行数：<strong class="ok">{{ precheckStats.accepted }}</strong></div>
              <div>疑似重复行数：<strong>{{ precheckStats.dupCount }}</strong></div>
              <div>格式/账户/币种不符失败行数：<strong class="warn-text">{{ precheckStats.formatCount }}</strong>（总拒绝 {{ precheckStats.rejected }}）</div>
            </div>
            <p class="muted-sm">预检成功仅创建 pending 批次，未记到账；请点击下方对应批次「导入」正式入账。</p>
          </el-alert>
        </el-card>

        <!-- 两步向导 Step 2：预检批次列表 -->
        <el-card shadow="never" class="mb12" data-testid="import-step2-card">
          <template #header>
            <div class="flex-between">
              <span>第 2 步：预检批次执行导入 / 补导（API-06-049 批次列表）</span>
              <el-form inline class="m0" @submit.prevent>
                <el-select v-model="importFilters.status" clearable placeholder="全部批次状态" style="width: 150px" @change="() => loadImports(true)">
                  <el-option label="待导入（pending）" value="pending" />
                  <el-option label="处理中（running）" value="running" />
                  <el-option label="存在差异/失败（failed）" value="failed" />
                  <el-option label="已完成（done）" value="done" />
                </el-select>
                <el-button size="small" class="ml8" @click="loadImports(false)">刷新状态</el-button>
              </el-form>
            </div>
          </template>
          <p v-if="pollingNote" class="warn-text">{{ pollingNote }}</p>
          <ErrorBanner :error="importsList.error.value" :retryable="true" @retry="loadImports(false)" />
          <el-table :data="importsList.rows.value" v-loading="importsList.loading.value" stripe border highlight-current-row row-key="id" data-testid="imports-table" @row-click="selectImportBatch">
            <el-table-column label="批次 ID" min-width="130">
              <template #default="{ row }"><span class="mono">{{ strOrEmpty(row.id).slice(0, 13) }}…</span></template>
            </el-table-column>
            <el-table-column label="账户" min-width="110">
              <template #default="{ row }"><span class="mono">{{ strOrEmpty(row.account_id).slice(0, 8) }}…</span></template>
            </el-table-column>
            <el-table-column label="accepted / rejected" width="140">
              <template #default="{ row }">{{ strOrEmpty(row.accepted) }} / {{ strOrEmpty(row.rejected) }}</template>
            </el-table-column>
            <el-table-column label="状态" width="130">
              <template #default="{ row }"><FinStatusPill kind="import" :value="row.status" /></template>
            </el-table-column>
            <el-table-column label="row_version" width="95">
              <template #default="{ row }">{{ strOrEmpty(row.row_version) }}</template>
            </el-table-column>
            <el-table-column label="操作" width="240" fixed="right">
              <template #default="{ row }">
                <el-space size="small">
                  <el-button link size="small" type="primary" @click.stop="selectImportBatch(row)">差异详情</el-button>
                  <template v-if="canRunImport">
                    <el-button
                      v-if="row.status === 'pending' || row.status === 'failed'"
                      size="small"
                      :type="row.status === 'failed' ? 'warning' : 'success'"
                      data-testid="import-run-btn"
                      @click.stop="openImportAction(row)"
                    >
                      {{ row.status === 'failed' ? '补导（a02）' : '导入（a01）' }}
                    </el-button>
                    <el-button v-else-if="row.status === 'running'" size="small" disabled data-testid="import-running-disabled">导入（处理中禁用）</el-button>
                  </template>
                </el-space>
              </template>
            </el-table-column>
          </el-table>
        </el-card>

        <!-- 底部差异清单 -->
        <el-card shadow="never" v-loading="diffLoading" data-testid="import-diff-card">
          <template #header>
            <div class="flex-between">
              <span>底部差异清单{{ selectedImportDetail ? `（批次 ${strOrEmpty(selectedImportDetail.id).slice(0, 8)}… · 状态 ${strOrEmpty(selectedImportDetail.status)}）` : '' }}</span>
              <el-button v-if="selectedImportDetail?.errors_id" size="small" plain @click="downloadFile(strOrEmpty(selectedImportDetail.errors_id))">下载错误报告 CSV</el-button>
            </div>
          </template>
          <el-alert v-if="diffError" type="warning" :title="diffError" :closable="false" show-icon class="mb8" />
          <template v-if="selectedImportDetail">
            <p v-if="!selectedImportDetail.errors_id" class="muted-sm">
              该行差异以详情快照为准（无 errors_id 错误文件）：accepted={{ strOrEmpty(selectedImportDetail.accepted) }}，rejected={{ strOrEmpty(selectedImportDetail.rejected) }}。
            </p>
            <el-table v-else :data="diffRows" size="small" border max-height="320" data-testid="diff-rows-table">
              <el-table-column label="行号" prop="lineNo" width="80" />
              <el-table-column label="交易号" prop="tradeNo" min-width="130" />
              <el-table-column label="付款人" prop="payer" min-width="160" />
              <el-table-column label="金额" prop="amount" width="120" />
              <el-table-column label="差异原因" prop="reason" min-width="180" />
              <el-table-column label="处理指引" prop="guide" min-width="210" />
            </el-table>
            <el-empty v-if="selectedImportDetail.errors_id && diffRows.length === 0" description="错误报告为空（无失败行）" :image-size="50" />
          </template>
          <p v-else class="muted-sm">点击上方任一导入批次查看其失败 / 跳过 / 重复差异行（示例处理指引：重复行已自动忽略不重复入账；列不符请修正原文件后新建预检批次）。</p>
        </el-card>
      </el-tab-pane>
    </el-tabs>

    <!-- 到账详情抽屉 -->
    <el-drawer v-model="receiptDrawer" title="到账详情（API-06-075）" size="560px">
      <FinErrorAlert :error="receiptDetailError" title="读取详情" @clear="receiptDetailError = null" />
      <template v-if="receiptDetail">
        <el-descriptions :column="1" border size="small">
          <el-descriptions-item v-for="(v, k) in receiptDetail" :key="String(k)" :label="String(k)">{{ strOrEmpty(v) }}</el-descriptions-item>
        </el-descriptions>
        <el-card v-if="receiptDetailFundBar" shadow="never" class="mt12" data-testid="receipt-fund-bar">
          <template #header>到账认领资金条（按关联申请汇总）</template>
          <div class="fund-grid">
            <div>到账总额：<strong>{{ receiptDetailFundBar.total }}</strong></div>
            <div>已核实认领额（approved）：<strong>{{ receiptDetailFundBar.approved }}</strong></div>
            <div>待核实申请占用（pending）：<strong>{{ receiptDetailFundBar.pending }}</strong></div>
            <div>剩余可申请额：<strong class="mono">{{ receiptDetailFundBar.remain }}</strong></div>
          </div>
        </el-card>
        <div class="mt12 flex-between">
          <span>关联认领记录（{{ receiptDetailClaims.length }}）</span>
          <el-button size="small" type="primary" plain @click="() => { receiptDrawer = false; router.push({ path: '/finance/claims', query: { receipt_id: String(receiptDetail?.id) } }) }">前往款项认领（UI-06-05）</el-button>
        </div>
        <el-table :data="receiptDetailClaims" size="small" class="mt8">
          <el-table-column label="认领 ID" min-width="110">
            <template #default="{ row }">{{ strOrEmpty(row.id).slice(0, 8) }}…</template>
          </el-table-column>
          <el-table-column label="金额" prop="amount" width="100" />
          <el-table-column label="状态" width="90">
            <template #default="{ row }">{{ strOrEmpty(row.status) }}</template>
          </el-table-column>
        </el-table>
        <div v-if="receiptDetail.proof_id" class="mt12">
          <el-button size="small" plain @click="downloadFile(strOrEmpty(receiptDetail.proof_id))">下载银行回单（受控）</el-button>
        </div>
      </template>
    </el-drawer>

    <FinErrorAlert :error="fileError" title="文件下载" @clear="fileError = null" />
    <CreateReceiptDialog v-model="createReceiptVisible" :accounts="accounts" :open-periods="contextOpenPeriods" :default-account-id="selectedAccountFilter" @done="loadReceipts(true)" />
    <FinActionDialog
      v-model="importActionVisible"
      kind="import-run"
      title="确认执行导入 / 补导"
      :items="importActionTargets"
      resource="fin_import"
      @done="onImportDone"
    />
  </div>
</template>

<style scoped>
.fin-page {
  padding: 4px 0 24px;
}
.mb12 {
  margin-bottom: 12px;
}
.mb8 {
  margin-bottom: 8px;
}
.mt8 {
  margin-top: 8px;
}
.mt10 {
  margin-top: 10px;
}
.mt12 {
  margin-top: 12px;
}
.mt6 {
  margin-top: 6px;
}
.ml8 {
  margin-left: 8px;
}
.ml12 {
  margin-left: 12px;
}
.mr4 {
  margin-right: 4px;
}
.m0 {
  margin: 0;
}
.bar-row {
  display: flex;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 12px;
  align-items: center;
}
.cur-info {
  font-size: 13px;
}
.perm-note {
  margin-top: 8px;
  font-size: 13px;
  color: var(--el-color-primary);
}
.flex-between {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}
.file-pick {
  display: inline-flex;
}
.hidden-file {
  display: none;
}
.fname {
  font-size: 12px;
}
.local-preview {
  font-size: 13px;
  background: var(--el-fill-color-light);
  padding: 8px 12px;
  border-radius: 4px;
}
.pre-grid {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  gap: 10px;
  margin: 8px 0;
  font-size: 13px;
}
.ok {
  color: var(--el-color-success);
}
.warn-text {
  color: var(--el-color-warning-dark-2);
}
.muted-sm {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.pager {
  display: flex;
  justify-content: space-between;
  align-items: center;
}
.mono {
  font-family: var(--hope-font-mono, monospace);
}
.fund-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 8px;
  font-size: 13px;
}
</style>
