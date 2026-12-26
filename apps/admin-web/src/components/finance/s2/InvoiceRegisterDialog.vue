<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { ApiClientError } from '@/lib/http'
import { IdempotencySession, isUuid, parseMinor, minorToMoney } from '@/lib/financeRules'
import { formatMoney } from '@/lib/decimal'
import {
  buildOriginalComparison,
  checkInvoiceLines,
  finInvoiceKindLabel,
  findRedExcessWarnings,
  mapInvoiceErrorFields,
  percentInputToRatio,
  ratioInputToPercent,
  splitTax,
  sumLineTotals,
  toNegativeMoney,
  type InvoiceLineForm,
  type OriginalComparisonRow,
} from '@/lib/financeS2Rules'
import { listS2Lookup, registerInvoice, type InvoiceLineBody, type InvoiceRegisterBody } from '@/lib/apiFinanceS2'
import FinErrorAlert from '@/components/finance/FinErrorAlert.vue'
import S2StatusTag from './S2StatusTag.vue'

const props = defineProps<{
  modelValue: boolean
  mode: 'positive' | 'red'
  request: Record<string, unknown> | null
  items: Array<Record<string, unknown>>
  originalInvoice?: Record<string, unknown> | null
  originalLines?: Array<Record<string, unknown>>
  effectiveRedLines?: Array<Record<string, unknown>>
}>()

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  done: []
}>()

const visible = computed({
  get: () => props.modelValue,
  set: (v: boolean) => emit('update:modelValue', v),
})

const isRed = computed(() => props.mode === 'red')
const idem = new IdempotencySession()
const submitting = ref(false)
const serverError = ref<unknown | null>(null)
const serverTopErrors = ref<string[]>([])
const serverFieldErrors = ref<Record<string, string>>({})
const serverRowIndices = ref<number[]>([])
const topServerMessages = ref<string[]>([])

const invoiceNo = ref('')
const issuedOn = ref('')
const fileId = ref('')
const top = reactive({ net: '', tax: '', gross: '' })
const lines = ref<InvoiceLineForm[]>([])
const splitBase = ref<'gross' | 'net'>('gross')
const selectedItemToAdd = ref('')

const openPeriods = ref<Array<Record<string, unknown>>>([])
const comparison = computed<OriginalComparisonRow[]>(() =>
  isRed.value
    ? buildOriginalComparison(
        (props.originalLines || []).map((l) => ({
          item_id: String(l.item_id),
          description: String(l.description || ''),
          net: String(l.net ?? '0'),
          tax: String(l.tax ?? '0'),
          gross: String(l.gross ?? '0'),
        })),
        (props.effectiveRedLines || []).map((l) => ({
          item_id: String(l.item_id),
          net: String(l.net ?? '0'),
          tax: String(l.tax ?? '0'),
          gross: String(l.gross ?? '0'),
        })),
      )
    : [],
)

const redExcessWarnings = computed(() => (isRed.value ? findRedExcessWarnings(lines.value, comparison.value) : []))

const check = computed(() =>
  checkInvoiceLines(
    lines.value,
    { net: top.net, tax: top.tax, gross: top.gross },
    {
      isRed: isRed.value,
      items: props.items.map((it) => ({
        id: String(it.id),
        amount: String(it.amount ?? '0'),
        reserved: String(it.reserved ?? '0'),
        line_id: String(it.line_id ?? ''),
      })),
    },
  ),
)

const rowVersion = computed(() => Number(props.request?.row_version ?? 1))

watch(
  () => props.modelValue,
  (open) => {
    if (!open || !props.request) return
    idem.rotate()
    serverError.value = null
    clearServerMarks()
    invoiceNo.value = `FP${Date.now().toString().slice(-10)}`
    issuedOn.value = defaultIssuedOn()
    fileId.value = ''
    top.net = ''
    top.tax = ''
    top.gross = ''
    lines.value = []
    selectedItemToAdd.value = props.items[0] ? String(props.items[0].id) : ''
    void loadPeriods()
    if (isRed.value) {
      fillFullRedFromRemaining()
    } else {
      addSelectedItem(true)
      syncTopFromLines()
    }
  },
)

function defaultIssuedOn(): string {
  const today = new Date()
  const bj = new Date(today.getTime() + (8 * 60 + today.getTimezoneOffset()) * 60 * 1000)
  return bj.toISOString().slice(0, 10)
}

async function loadPeriods() {
  if (!props.request?.entity_id) return
  try {
    openPeriods.value = await listS2Lookup('fin-period', {
      entity_id: String(props.request.entity_id),
      status: 'open',
    })
    const d = issuedOn.value
    const matched = openPeriods.value.find((p) => String(p.starts_on).slice(0, 10) <= d && d <= String(p.ends_on).slice(0, 10))
    if (!matched && openPeriods.value.length) {
      issuedOn.value = String(openPeriods.value[0].starts_on).slice(0, 10)
      ElMessage.info(`当前日期不在已知开放期内，已预填开放期起始日 ${issuedOn.value}（可修改以验证 422 校验）`)
    }
  } catch {
    openPeriods.value = []
  }
}

function clearServerMarks() {
  serverTopErrors.value = []
  serverFieldErrors.value = {}
  serverRowIndices.value = []
  topServerMessages.value = []
}

function defaultTaxPercentForItem(item: Record<string, unknown> | undefined): string {
  const r = item?.tax_rate !== undefined && item?.tax_rate !== null && String(item.tax_rate).trim() !== '' ? String(item.tax_rate) : '0.13'
  const pct = ratioInputToPercent(r)
  return pct || '13'
}

function itemDefaultGross(item: Record<string, unknown>): string {
  const a = parseMinor(String(item.amount ?? '0')) ?? 0n
  const r = parseMinor(String(item.reserved ?? '0')) ?? 0n
  const amt = a > 0n ? a : r
  const pick = isRed.value ? amt : r > 0n && r < amt ? r : amt
  return minorToMoney(pick > 0n ? pick : a > 0n ? a : 0n)
}

function makeRowForItem(itemId: string, preset?: Partial<InvoiceLineForm>): InvoiceLineForm {
  const item = props.items.find((it) => String(it.id) === itemId)
  const taxRatePercent = preset?.taxRatePercent ?? defaultTaxPercentForItem(item)
  const gross = preset?.gross ?? itemDefaultGross(item ?? {})
  const sp = splitTax({ base: 'gross', amount: toUnsigned(gross), taxRatePercent })
  const row: InvoiceLineForm = {
    item_id: itemId,
    description: preset?.description ?? `软件及技术服务（标的 ${String(item?.line_id || itemId).slice(0, 8)}）`,
    taxRatePercent,
    net: sp ? toUnsigned(sp.net) : '',
    tax: sp ? toUnsigned(sp.tax) : '',
    gross: sp ? toUnsigned(sp.gross) : gross,
  }
  return isRed.value ? negateRow(row) : row
}

function toUnsigned(v: string): string {
  const m = parseMinor(v)
  if (m === null) return v
  return minorToMoney(m < 0n ? -m : m)
}

function negateRow(r: InvoiceLineForm): InvoiceLineForm {
  return {
    ...r,
    net: toNegativeMoney(toUnsigned(r.net)),
    tax: toNegativeMoney(toUnsigned(r.tax)),
    gross: toNegativeMoney(toUnsigned(r.gross)),
  }
}

function addSelectedItem(silent = false) {
  const itemId = selectedItemToAdd.value.trim()
  if (!itemId) return
  if (lines.value.some((l) => l.item_id === itemId)) {
    if (!silent) ElMessage.warning('该申请明细已在列表中（同一发票内 item_id 不得重复）')
    return
  }
  lines.value.push(makeRowForItem(itemId))
  const next = props.items.find((it) => !lines.value.some((l) => l.item_id === String(it.id)))
  selectedItemToAdd.value = next ? String(next.id) : ''
}

function removeLine(idx: number) {
  lines.value.splice(idx, 1)
}

function recalcRow(idx: number) {
  const r = lines.value[idx]
  if (!r) return
  const baseAmount = splitBase.value === 'gross' ? r.gross : r.net
  const sp = splitTax({ base: splitBase.value, amount: toUnsigned(baseAmount), taxRatePercent: r.taxRatePercent })
  if (!sp) {
    ElMessage.warning(`第 ${idx + 1} 行金额或税率无法计算，请检查税率（0～100）与金额格式`)
    return
  }
  if (isRed.value) {
    lines.value[idx] = negateRow({ ...r, net: sp.net, tax: sp.tax, gross: sp.gross })
  } else {
    r.net = sp.net
    r.tax = sp.tax
    r.gross = sp.gross
  }
}

function syncTopFromLines() {
  const s = sumLineTotals(lines.value)
  if (!s.validMoney) {
    ElMessage.warning('存在非法金额，无法回填票面合计')
    return
  }
  top.net = s.net
  top.tax = s.tax
  top.gross = s.gross
}

function makeAllNegative() {
  lines.value = lines.value.map((r) => negateRow(r))
  const s = sumLineTotals(lines.value)
  if (s.validMoney) {
    top.net = s.net
    top.tax = s.tax
    top.gross = s.gross
  }
}

function fillFullRedFromRemaining() {
  if (!comparison.value.length) return
  lines.value = comparison.value
    .filter((c) => (parseMinor(c.remainGross) ?? 0n) > 0n)
    .map((c) => {
      const origLine = (props.originalLines || []).find((l) => String(l.item_id) === c.item_id)
      const item = props.items.find((it) => String(it.id) === c.item_id)
      const taxRatePercent = origLine?.tax_rate
        ? ratioInputToPercent(String(origLine.tax_rate)) || defaultTaxPercentForItem(item)
        : defaultTaxPercentForItem(item)
      return negateRow({
        item_id: c.item_id,
        description: String(origLine?.description || `红字冲销（标的 ${String(c.line_id || c.item_id).slice(0, 8)}）`),
        taxRatePercent,
        net: c.remainNet,
        tax: c.remainTax,
        gross: c.remainGross,
      })
    })
  syncTopFromLines()
}

function rowErrorText(idx: number): string {
  const parts: string[] = []
  if (check.value.rowErrors[idx]?.length) parts.push(...check.value.rowErrors[idx])
  if (serverRowIndices.value.includes(idx)) parts.push(...topServerMessages.value.slice(0, 2))
  const itemId = lines.value[idx]?.item_id?.trim().toLowerCase()
  if (itemId && serverFieldErrors.value[`item:${itemId}`]) parts.push(serverFieldErrors.value[`item:${itemId}`])
  return [...new Set(parts)].join('；')
}

async function submit() {
  if (!props.request || submitting.value) return
  clearServerMarks()
  serverError.value = null
  if (!invoiceNo.value.trim() || !isUuid(fileId.value.trim()) || !/^\d{4}-\d{2}-\d{2}$/.test(issuedOn.value)) {
    ElMessage.warning('请先填写发票号码、有效开票日期（YYYY-MM-DD）与票据文件 UUID（服务端将复核其可用性）')
    return
  }
  const ratioByIdx = lines.value.map((l) => percentInputToRatio(l.taxRatePercent) || l.taxRatePercent.trim())
  const body: InvoiceRegisterBody = {
    invoice_no: invoiceNo.value.trim(),
    ...(isRed.value ? { original_id: String(props.originalInvoice?.id || '') } : {}),
    issued_on: issuedOn.value,
    net: top.net.trim(),
    tax: top.tax.trim(),
    gross: top.gross.trim(),
    file_id: fileId.value.trim(),
    lines: lines.value.map(
      (l, i): InvoiceLineBody => ({
        item_id: l.item_id.trim(),
        description: l.description.trim(),
        tax_rate: ratioByIdx[i],
        net: l.net.trim(),
        tax: l.tax.trim(),
        gross: l.gross.trim(),
      }),
    ),
  }
  submitting.value = true
  try {
    await registerInvoice(String(props.request.id), body, rowVersion.value, idem.key)
    idem.noteOutcome()
    visible.value = false
    emit('done')
  } catch (err) {
    idem.noteOutcome(err)
    serverError.value = err
    if (err instanceof ApiClientError) {
      const mapped = mapInvoiceErrorFields(
        err.code,
        err.message,
        (err.issues || []).map((i) => ({ field: i.field, message: i.message })),
      )
      serverTopErrors.value = mapped.topErrors
      serverFieldErrors.value = mapped.fieldErrors
      serverRowIndices.value = mapped.rowIndices
      topServerMessages.value = mapped.errorMessages
    }
  } finally {
    submitting.value = false
  }
}
</script>

<template>
  <el-dialog
    v-model="visible"
    :title="isRed ? '红冲登记（开红字发票冲销原票）' : '正票登记（登记开具蓝字发票）'"
    width="1120px"
    top="4vh"
    destroy-on-close
    data-testid="invoice-register-dialog"
  >
    <template v-if="request">
      <div class="req-bar">
        <span>申请单号：<strong>{{ request.request_no || request.id }}</strong></span>
        <S2StatusTag kind="bill_request" :value="request.status" />
        <span>申请总额：<strong>{{ formatMoney(request.amount) }}</strong></span>
        <span>票种：{{ finInvoiceKindLabel(request.invoice_kind) }}</span>
        <span>If-Match：row_version={{ rowVersion }}（取申请单版本）</span>
      </div>

      <el-alert
        v-if="isRed"
        type="warning"
        :closable="false"
        show-icon
        class="block-gap"
        title="红冲规则（PRODUCT §11.2.3 / §11.4.3 SM0619-1）"
        description="红票通过 API-06-013 携带 original_id 登记，net/tax/gross 均须为负数；红冲累计与原票状态同事务联动。对红票的作废（sm0619-1-a08）将恢复原票占用与状态。注意：红冲只冲减票据金额，不退还原申请已开票额度。"
      />

      <el-row v-if="isRed && originalInvoice" :gutter="12" class="block-gap">
        <el-col :span="24">
          <el-card shadow="never" data-testid="original-compare-card">
            <template #header>
              <div class="compare-head">
                <span>
                  原票对照：发票号码 <strong>{{ originalInvoice.invoice_no }}</strong>
                  <S2StatusTag kind="invoice" :value="originalInvoice.status" />
                </span>
                <el-button size="small" type="warning" plain data-testid="fill-full-red-btn" @click="fillFullRedFromRemaining">
                  按原票剩余可冲额度一键填入红票
                </el-button>
              </div>
            </template>
            <div class="orig-meta">
              原票 ID：<code>{{ originalInvoice.id }}</code> · 原票面 net={{ originalInvoice.net }} / tax={{ originalInvoice.tax }} / gross={{ originalInvoice.gross }} ·
              对照口径：按原票明细 item_id 汇总非作废红票已冲绝对值（单位：元）
            </div>
            <el-table :data="comparison" size="small" border max-height="240" data-testid="original-compare-table">
              <el-table-column label="明细 item_id" width="140">
                <template #default="{ row }">
                  <code :title="row.item_id">{{ row.item_id.slice(0, 8) }}…</code>
                </template>
              </el-table-column>
              <el-table-column prop="origNet" label="原票 net" width="110" align="right" />
              <el-table-column prop="origTax" label="原票 tax" width="100" align="right" />
              <el-table-column prop="origGross" label="原票 gross" width="115" align="right" />
              <el-table-column prop="redUsedGross" label="已红冲 gross（累计）" width="160" align="right" />
              <el-table-column label="剩余可红冲（net / tax / gross）" min-width="250">
                <template #default="{ row }">
                  <strong>{{ row.remainNet }} / {{ row.remainTax }} / {{ row.remainGross }}</strong>
                </template>
              </el-table-column>
            </el-table>
          </el-card>
        </el-col>
      </el-row>

      <el-form label-position="top" class="block-gap">
        <el-row :gutter="12">
          <el-col :xs="24" :sm="8">
            <el-form-item label="发票号码（invoice_no）" :error="serverFieldErrors.invoice_no || ''" required>
              <el-input v-model="invoiceNo" data-testid="invoice-no-input" />
            </el-form-item>
          </el-col>
          <el-col :xs="24" :sm="8">
            <el-form-item label="开票日期（issued_on，须属于开放财务期间）" :error="serverFieldErrors.issued_on || ''" required>
              <el-input v-model="issuedOn" placeholder="YYYY-MM-DD" data-testid="invoice-issued-on-input" />
            </el-form-item>
          </el-col>
          <el-col :xs="24" :sm="8">
            <el-form-item label="票据文件（file_id，已就绪文件 UUID）" :error="serverFieldErrors.file_id || ''" required>
              <el-input v-model="fileId" placeholder="本人已就绪文件 UUID（无附件上传入口）" data-testid="invoice-file-id-input" />
            </el-form-item>
          </el-col>
        </el-row>
      </el-form>

      <div class="lines-toolbar block-gap">
        <span class="toolbar-title">发票明细（item_id = 开票申请明细 ID）</span>
        <el-select v-model="selectedItemToAdd" filterable placeholder="选择申请明细" style="width: 320px" data-testid="add-line-item-select">
          <el-option
            v-for="it in items"
            :key="String(it.id)"
            :label="`明细 ${String(it.id).slice(0, 8)}… | 申请 ${it.amount} | 占用余 ${it.reserved} | 税率 ${it.tax_rate}`"
            :value="String(it.id)"
          />
        </el-select>
        <el-button size="small" data-testid="add-line-btn" @click="addSelectedItem()">添加明细行</el-button>
        <el-radio-group v-model="splitBase" size="small">
          <el-radio-button value="gross">按价税合计反算</el-radio-button>
          <el-radio-button value="net">按不含税额加成</el-radio-button>
        </el-radio-group>
        <el-button v-if="isRed" size="small" type="warning" plain data-testid="make-negative-btn" @click="makeAllNegative">全部转为负数</el-button>
      </div>

      <div v-for="(row, idx) in lines" :key="idx" class="line-card" :data-testid="`invoice-line-card-${idx}`">
        <div class="line-head">
          <span>第 {{ idx + 1 }} 行</span>
          <el-button link type="danger" size="small" :data-testid="`remove-line-btn-${idx}`" @click="removeLine(idx)">移除本行</el-button>
        </div>
        <el-row :gutter="10">
          <el-col :xs="24" :sm="8">
            <el-form-item label="申请明细（item_id）" required>
              <el-select v-model="row.item_id" filterable data-testid="line-item-select">
                <el-option v-for="it in items" :key="String(it.id)" :label="`明细 ${String(it.id).slice(0, 8)}…（申请 ${it.amount}）`" :value="String(it.id)" />
              </el-select>
            </el-form-item>
          </el-col>
          <el-col :xs="24" :sm="7">
            <el-form-item label="货物或应税劳务名称（description）" required>
              <el-input v-model="row.description" maxlength="180" data-testid="line-description-input" />
            </el-form-item>
          </el-col>
          <el-col :xs="24" :sm="4">
            <el-form-item label="税率（%）" required>
              <el-input v-model="row.taxRatePercent" placeholder="13" data-testid="line-tax-rate-input" />
            </el-form-item>
          </el-col>
          <el-col :xs="24" :sm="5" class="recalc-col">
            <el-button size="small" class="recalc-btn" :data-testid="`recalc-line-btn-${idx}`" @click="recalcRow(idx)">重算价税</el-button>
          </el-col>
        </el-row>
        <el-row :gutter="10">
          <el-col :xs="24" :sm="8">
            <el-form-item label="不含税金额（net）" required>
              <el-input v-model="row.net" data-testid="line-net-input" />
            </el-form-item>
          </el-col>
          <el-col :xs="24" :sm="8">
            <el-form-item label="税额（tax）" required>
              <el-input v-model="row.tax" data-testid="line-tax-input" />
            </el-form-item>
          </el-col>
          <el-col :xs="24" :sm="8">
            <el-form-item label="价税合计（gross）" required>
              <el-input v-model="row.gross" data-testid="line-gross-input" />
            </el-form-item>
          </el-col>
        </el-row>
        <div v-if="rowErrorText(idx)" class="row-err" :data-testid="`line-error-${idx}`">{{ rowErrorText(idx) }}</div>
      </div>

      <el-card shadow="never" class="top-card block-gap" data-testid="invoice-top-card">
        <template #header>
          <div class="compare-head">
            <span>票面汇总（与明细合计须一致）</span>
            <el-button size="small" type="primary" plain data-testid="sync-top-from-lines-btn" @click="syncTopFromLines">以明细合计回填票面</el-button>
          </div>
        </template>
        <el-row :gutter="12">
          <el-col :xs="24" :sm="8">
            <el-form-item label="票面 net（不含税合计）">
              <el-input v-model="top.net" data-testid="top-net-input" />
            </el-form-item>
          </el-col>
          <el-col :xs="24" :sm="8">
            <el-form-item label="票面 tax（税额合计）">
              <el-input v-model="top.tax" data-testid="top-tax-input" />
            </el-form-item>
          </el-col>
          <el-col :xs="24" :sm="8">
            <el-form-item label="票面 gross（价税合计）">
              <el-input v-model="top.gross" data-testid="top-gross-input" />
            </el-form-item>
          </el-col>
        </el-row>
        <div class="sum-preview">
          本地 BigInt 预检：明细合计 net={{ check.totals.net || '—' }} / tax={{ check.totals.tax || '—' }} / gross={{ check.totals.gross || '—' }}；
          差额（明细−票面）net={{ check.diff.net }} / tax={{ check.diff.tax }} / gross={{ check.diff.gross }}
        </div>
        <ul v-if="check.topErrors.length || serverTopErrors.length" class="err-list" data-testid="invoice-precheck-errors">
          <li v-for="(e, i) in [...new Set([...check.topErrors, ...serverTopErrors])]" :key="i">{{ e }}</li>
        </ul>
        <ul v-if="check.warnings.length || redExcessWarnings.length" class="warn-list" data-testid="invoice-quota-warnings">
          <li v-for="(w, i) in [...check.warnings, ...redExcessWarnings]" :key="i">{{ w }}</li>
        </ul>
      </el-card>

      <FinErrorAlert :error="serverError" title="登记票据返回" @clear="serverError = null" />
      <div v-if="topServerMessages.length" class="server-issues" data-testid="invoice-server-issues">
        <div v-for="(t, i) in topServerMessages" :key="i" class="mono">{{ t }}</div>
      </div>
    </template>

    <template #footer>
      <el-button @click="visible = false">关闭</el-button>
      <el-button type="primary" :loading="submitting" data-testid="invoice-register-submit-btn" @click="submit">
        提交{{ isRed ? '红票' : '正票' }}登记
      </el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.req-bar {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
  align-items: center;
  font-size: 13px;
  background: #f5f7fa;
  padding: 10px 12px;
  border-radius: 4px;
}
.block-gap {
  margin-top: 10px;
  margin-bottom: 10px;
}
.compare-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 12px;
  flex-wrap: wrap;
}
.orig-meta {
  font-size: 12px;
  color: #606266;
  margin-bottom: 8px;
  word-break: break-all;
}
.lines-toolbar {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}
.toolbar-title {
  font-weight: 600;
  font-size: 13px;
}
.line-card {
  border: 1px solid #e4e7ed;
  border-radius: 6px;
  padding: 10px 12px 2px;
  margin-bottom: 10px;
  background: #fff;
}
.line-head {
  display: flex;
  justify-content: space-between;
  font-size: 12px;
  font-weight: 600;
  color: #606266;
  margin-bottom: 4px;
}
.recalc-col {
  display: flex;
  align-items: flex-end;
  padding-bottom: 18px;
}
.recalc-btn {
  width: 100%;
}
.row-err {
  color: #f56c6c;
  font-size: 12px;
  margin: 0 0 8px;
  line-height: 1.5;
}
.sum-preview {
  font-size: 12px;
  color: #606266;
  margin-top: 4px;
}
.err-list {
  color: #f56c6c;
  font-size: 12px;
  padding-left: 18px;
  margin: 6px 0 0;
}
.warn-list {
  color: #b45309;
  font-size: 12px;
  padding-left: 18px;
  margin: 6px 0 0;
}
.server-issues {
  font-size: 12px;
  background: #fef0f0;
  padding: 8px 10px;
  border-radius: 4px;
  margin-top: 6px;
}
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
}
</style>
