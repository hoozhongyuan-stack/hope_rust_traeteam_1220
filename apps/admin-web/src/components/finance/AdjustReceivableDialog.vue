<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { ApiClientError } from '@/lib/http'
import { confirmDiscardIfDirty } from '@/lib/dialogs'
import { finApi, findManyFinRecords, getFinRecord, uploadFinanceFile, validateUploadFile, type FinRow } from '@/lib/apiFinance'
import {
  ADJUSTMENT_KINDS,
  IdempotencySession,
  beijingToday,
  parseEvidenceIdsInput,
  previewAdjustment,
  strOrEmpty,
  validateAdjustmentDraft,
  type AdjustmentKind,
} from '@/lib/financeRules'
import { addDecimal, cmpDecimal, subDecimal } from '@/lib/decimal'
import FinErrorAlert from './FinErrorAlert.vue'
import FinConflictCard from './FinConflictCard.vue'
import FinApprovalField from './FinApprovalField.vue'

function previewLineRemain(l: Record<string, unknown>): string {
  return subDecimal(addDecimal(String(l.amount ?? '0'), String(l.adjustment ?? '0')), String(l.allocated ?? '0'))
}

const props = defineProps<{
  modelValue: boolean
  /** 当前应收主档（069） */
  ar: FinRow | null
  /** 预选分摊行（fin_ar_line.id），未传则弹窗内选择 */
  lineId?: string
  lines: FinRow[]
}>()

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  done: []
}>()

const router = useRouter()
const open = computed({ get: () => props.modelValue, set: (v) => emit('update:modelValue', v) })

const form = reactive({
  lineId: '',
  kind: 'reduction' as AdjustmentKind,
  delta: '',
  new_due: '',
  cause: '',
  period_id: '',
  approval_id: '',
  evidenceText: '',
})

const openPeriods = ref<FinRow[]>([])
const periodsLoading = ref(false)
const periodsError = ref<unknown | null>(null)
const uploadingEvidence = ref(false)
const errObj = ref<unknown | null>(null)
const formError = ref('')
const submitting = ref(false)
const idem = new IdempotencySession()

const lineSnapshot = ref<FinRow | null>(null)
const liveLineRv = ref(0)
const conflictRows = ref<{ local: Array<{ label: string; value: string }>; server: Array<{ label: string; value: string }> }>({ local: [], server: [] })
const conflictVisible = ref(false)
const conflictLoading = ref(false)

const selectedLine = computed(() => props.lines.find((l) => strOrEmpty(l.id) === form.lineId) || null)
const todayBj = beijingToday()

watch(
  () => props.modelValue,
  async (v) => {
    if (!v || !props.ar) return
    idem.rotate()
    errObj.value = null
    formError.value = ''
    conflictVisible.value = false
    form.lineId = props.lineId && props.lines.some((l) => strOrEmpty(l.id) === props.lineId) ? props.lineId : strOrEmpty(props.lines[0]?.id)
    form.kind = 'reduction'
    form.delta = ''
    form.new_due = ''
    form.cause = ''
    form.period_id = ''
    form.approval_id = ''
    form.evidenceText = ''

    await loadOpenPeriods()
    await refreshLineBaseline()
  },
)

async function loadOpenPeriods() {
  periodsLoading.value = true
  periodsError.value = null
  try {
    const res = await findManyFinRecords('fin_period', { status: 'open' }, { maxItems: 100, hydrateDetails: true })
    openPeriods.value = res.items
  } catch (err) {
    openPeriods.value = []
    periodsError.value = err
  } finally {
    periodsLoading.value = false
  }
}

async function refreshLineBaseline() {
  if (!form.lineId) return
  try {
    const fresh = await getFinRecord('fin_ar_line', form.lineId)
    lineSnapshot.value = fresh
    liveLineRv.value = Number(fresh.row_version) || Number(selectedLine.value?.row_version) || 1
  } catch {
    lineSnapshot.value = selectedLine.value ? { ...selectedLine.value } : null
    liveLineRv.value = Number(selectedLine.value?.row_version) || 1
  }
}

watch(
  () => form.lineId,
  () => {
    if (props.modelValue) void refreshLineBaseline()
  },
)

const deltaEffective = computed(() => (form.kind === 'defer' || form.kind === 'bad_debt' ? '0.00' : form.delta || '0'))
const causeTooShort = computed(() => form.cause.trim().length < 10)

const preview = computed(() => {
  const ar = props.ar || {}
  const line = selectedLine.value || {}
  const previewAr = { ...ar, original_amount: ar.original_amount ?? '0', adjustment: ar.adjustment ?? '0', allocated: ar.allocated ?? '0' }
  const p = previewAdjustment(line, previewAr, deltaEffective.value)
  return {
    ...p,
    // 本单调整后总额（原额+累计调整+delta）与调整后剩余未收（未收+delta，延期/坏账为 0 变动）
    arAdjustedTotal: p.arAfter,
    outstandingAfter: p.outstandingAfter,
  }
})

const previewErrors = computed(() => {
  const list: string[] = []
  if (preview.value.belowAllocated) {
    list.push('调整后金额低于已核销额，请先在「核销分配与冲正」完成反核销释放已核销金额（06_003_REVERSE_FIRST）后再办理调整')
  }
  if (preview.value.outstandingAfter && cmpDecimal(preview.value.outstandingAfter, '0') < 0) {
    list.push(`调整后剩余未收将为负数（${preview.value.outstandingAfter}），请核对调减/减免幅度`)
  }
  if (form.kind === 'defer' && form.new_due && form.new_due < todayBj) {
    list.push(`新到期日不得早于当前北京日期（${todayBj}）`)
  }
  return list
})

const binding = computed(() => ({
  resource: 'fin_adjustment',
  action: 'create',
  object_id: form.lineId || '',
  source_version: liveLineRv.value || 1,
}))

async function onEvidenceFile(e: Event) {
  const input = e.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file) return
  const problem = validateUploadFile(file)
  if (problem) {
    formError.value = problem
    return
  }
  uploadingEvidence.value = true
  try {
    const { fileId } = await uploadFinanceFile(file, 'fin_adjust_evidence')
    const list = Array.from(new Set([...parseEvidenceIdsInput(form.evidenceText), fileId]))
    form.evidenceText = list.join(', ')
    ElMessage.success('调整凭据已上传并填入 evidence_ids')
  } catch (err) {
    errObj.value = err
  } finally {
    uploadingEvidence.value = false
  }
}

function buildLocalCompareRows() {
  return [
    { label: '分摊行 amount 原额', value: strOrEmpty(lineSnapshot.value?.amount) },
    { label: '分摊行 adjustment', value: strOrEmpty(lineSnapshot.value?.adjustment) },
    { label: '分摊行 allocated', value: strOrEmpty(lineSnapshot.value?.allocated) },
    { label: '本地 If-Match 版本', value: String(liveLineRv.value || '—') },
  ]
}

async function openConflictComparison() {
  conflictVisible.value = true
  conflictLoading.value = true
  conflictRows.value = { local: buildLocalCompareRows(), server: [] }
  try {
    const fresh = await getFinRecord('fin_ar_line', form.lineId)
    conflictRows.value.server = [
      { label: '服务端 amount 原额', value: strOrEmpty(fresh.amount) },
      { label: '服务端 adjustment', value: strOrEmpty(fresh.adjustment) },
      { label: '服务端 allocated', value: strOrEmpty(fresh.allocated) },
      { label: '服务端最新 row_version', value: String(fresh.row_version) },
    ]
  } finally {
    conflictLoading.value = false
  }
}

async function discardToServer() {
  await refreshLineBaseline()
  form.delta = ''
  form.cause = ''
  form.approval_id = ''
  conflictVisible.value = false
  errObj.value = null
  idem.rotate()
}

async function keepLocalOnServerBase() {
  await refreshLineBaseline()
  conflictVisible.value = false
  ElMessage.info('已更新 If-Match 基线至最新分摊行版本，请核对最新金额与版本后再次手动点击提交（不会自动提交）')
}

async function submit() {
  formError.value = ''
  errObj.value = null
  if (previewErrors.value.length > 0) {
    formError.value = previewErrors.value[0]
    return
  }
  if (!props.ar) {
    formError.value = '未选择应收单据'
    return
  }
  const v = validateAdjustmentDraft(
    {
      kind: form.kind,
      delta: form.kind === 'defer' || form.kind === 'bad_debt' ? '0.00' : form.delta,
      new_due: form.new_due,
      cause: form.cause,
      period_id: form.period_id,
      approval_id: form.approval_id,
      evidence_ids: parseEvidenceIdsInput(form.evidenceText),
    },
    { dueOn: strOrEmpty(props.ar.due_on) },
  )
  if (!v.ok || !v.body) {
    formError.value = Object.values(v.errors)[0] || '表单校验未通过'
    return
  }
  if (!liveLineRv.value) {
    formError.value = '缺少分摊行原版本 row_version，请点击刷新版本'
    return
  }
  submitting.value = true
  try {
    await finApi.adjustReceivable(form.lineId, v.body, liveLineRv.value, idem.key)
    ElMessage.success('应收调整已生效并写入调整记录（勾稽未收与状态已按服务端重算）')
    open.value = false
    emit('done')
  } catch (err) {
    errObj.value = err
    idem.noteOutcome(err)
    if (err instanceof ApiClientError && err.status === 412) {
      await openConflictComparison()
    }
  } finally {
    submitting.value = false
  }
}

async function requestClose() {
  if (submitting.value) return
  if (await confirmDiscardIfDirty(Boolean(form.cause || form.delta || form.approval_id || form.new_due))) {
    open.value = false
  }
}

function goAllocations() {
  const arId = strOrEmpty(props.ar?.id)
  open.value = false
  void router.push({ path: '/finance/allocations', query: arId ? { ar_id: arId } : {} })
}

async function handleBeforeClose(done: () => void) {
  if (submitting.value) return
  if (await confirmDiscardIfDirty(Boolean(form.cause || form.delta || form.approval_id || form.new_due))) done()
}
</script>

<template>
  <el-dialog v-model="open" title="调整应收或延期（API-06-003）" width="780px" :close-on-click-modal="false" :before-close="handleBeforeClose" data-testid="adjust-dialog">
    <el-form label-position="top" @submit.prevent>
      <el-form-item label="选择调整分摊行（路径 id = fin_ar_line.id，非应收头 ID）" required>
        <el-select v-model="form.lineId" placeholder="选择本应收下的合同分摊行" style="width: 100%">
          <el-option
            v-for="l in lines"
            :key="strOrEmpty(l.id)"
            :value="strOrEmpty(l.id)"
            :label="`行 ${strOrEmpty(l.id).slice(0, 8)}… · 合同项 ${strOrEmpty(l.line_id).slice(0, 8)}… · 原额 ${strOrEmpty(l.amount)} · 未收 ${previewLineRemain(l)}`"
          />
        </el-select>
      </el-form-item>
      <el-row :gutter="12">
        <el-col :span="8">
          <el-form-item label="调整类型（kind）" required>
            <el-select v-model="form.kind" style="width: 100%">
              <el-option v-for="k in ADJUSTMENT_KINDS" :key="k.value" :label="k.label" :value="k.value" />
            </el-select>
          </el-form-item>
        </el-col>
        <el-col :span="8">
          <el-form-item label="差额（delta，有符号金额）" required>
            <el-input v-model="form.delta" :disabled="form.kind === 'defer' || form.kind === 'bad_debt'" placeholder="如 -100.00 / 200.00" />
          </el-form-item>
        </el-col>
        <el-col :span="8">
          <el-form-item v-if="form.kind === 'defer'" label="新到期日（new_due，须晚于当前到期日与今天）" required>
            <el-date-picker v-model="form.new_due" type="date" value-format="YYYY-MM-DD" style="width: 100%" />
          </el-form-item>
          <el-form-item v-else label="当前到期日">
            <el-input :model-value="strOrEmpty(ar?.due_on)" disabled />
          </el-form-item>
        </el-col>
      </el-row>
      <p class="kind-hint">{{ ADJUSTMENT_KINDS.find((k) => k.value === form.kind)?.hint }}</p>
      <p v-if="form.kind === 'bad_debt'" class="bad-debt-note">
        坏账仅作标记并单列管理，不改原应收状态，后续收回或调整可关联冲回标记；如需将无收款应收全额冲销至已冲销，请使用经审批减免至零的处理。
      </p>

      <el-card shadow="never" class="preview-card" data-testid="adjust-preview">
        <div class="pv-grid">
          <div><span class="lbl">调整后本行金额</span><strong class="mono">{{ preview.lineAfter }}</strong></div>
          <div><span class="lbl">本单调整后总额</span><strong class="mono">{{ preview.arAdjustedTotal }}</strong></div>
          <div><span class="lbl">调整后剩余未收</span><strong class="mono">{{ preview.outstandingAfter }}</strong></div>
          <div><span class="lbl">当前已净核销</span><span class="mono">{{ strOrEmpty(ar?.allocated) || '0' }}</span></div>
        </div>
        <el-alert
          v-if="previewErrors.length"
          type="error"
          :closable="false"
          show-icon
          class="mt8"
          data-testid="adjust-block-alert"
        >
          <template #title>{{ previewErrors[0] }}</template>
          <el-button size="small" type="danger" plain class="mt4" @click="goAllocations">前往「核销分配与冲正」（UI-06-06）</el-button>
        </el-alert>
      </el-card>

      <el-form-item label="入账开放期间（period_id，仅列 status=open）" required>
        <el-select v-model="form.period_id" filterable placeholder="选择开放期间" :loading="periodsLoading" style="width: 100%">
          <el-option v-for="p in openPeriods" :key="strOrEmpty(p.id)" :label="`${strOrEmpty(p.starts_on)} ～ ${strOrEmpty(p.ends_on)}（${strOrEmpty(p.id).slice(0, 8)}）`" :value="strOrEmpty(p.id)" />
        </el-select>
        <div v-if="!periodsLoading && openPeriods.length === 0" class="warn-text">当前无可用开放期间，请先在「账期与资金账户」新建开放期间。</div>
      </el-form-item>

      <el-form-item label="原因 / 依据说明（cause，必填 1～500 字）" :required="true" :error="form.kind === 'bad_debt' && causeTooShort ? '坏账原因须包含催收历史说明（建议 ≥10 字并填写催收记录）' : undefined">
        <el-input v-model="form.cause" type="textarea" :rows="2" maxlength="500" show-word-limit placeholder="填写调整依据（合同变更单号、审批沟通记录等）" />
      </el-form-item>

      <FinApprovalField v-model="form.approval_id" :binding="binding" extra-tip="须为本调整分摊行当前版本的有效已批审批单（resource=fin_adjustment, action=create）" />

      <el-form-item label="调整凭据（evidence_ids，可选，上传后自动填入）">
        <el-input v-model="form.evidenceText" placeholder="可选：逗号分隔多个文件 UUID" />
        <label class="up-label">
          <el-button size="small" plain :loading="uploadingEvidence">上传凭据文件</el-button>
          <input type="file" class="hidden-file" accept=".csv,.txt,.pdf,.png,.jpg,.jpeg" @change="onEvidenceFile" />
        </label>
      </el-form-item>

      <FinErrorAlert :error="errObj" :title="'应收调整'" @refresh="openConflictComparison" @retry="submit" @clear="errObj = null" />
      <el-alert v-if="formError" type="error" :title="formError" :closable="false" show-icon class="mt8" />
      <FinConflictCard
        :visible="conflictVisible"
        :local-rows="conflictRows.local"
        :server-rows="conflictRows.server"
        :loading="conflictLoading"
        @reload="discardToServer"
        @keep-local="keepLocalOnServerBase"
      />
    </el-form>
    <template #footer>
      <el-button @click="requestClose">取消</el-button>
      <el-button :loading="false" link type="primary" @click="refreshLineBaseline">重新读取行版本</el-button>
      <el-button type="primary" :loading="submitting" :disabled="previewErrors.length > 0 || !selectedLine || !form.lineId" data-testid="adjust-submit" @click="submit">提交调整</el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.preview-card {
  margin: 8px 0 12px;
}
.pv-grid {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  gap: 8px;
}
.lbl {
  display: block;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.mono {
  font-family: var(--hope-font-mono, monospace);
  font-size: 16px;
}
.kind-hint {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin: 0 0 8px;
}
.bad-debt-note {
  font-size: 12px;
  color: var(--el-color-warning-dark-2);
  margin: 0 0 8px;
}
.mt4 {
  margin-top: 6px;
}
.mt8 {
  margin-top: 8px;
}
.warn-text {
  font-size: 12px;
  color: var(--el-color-warning);
}
.up-label {
  display: inline-flex;
  margin-top: 6px;
}
.hidden-file {
  display: none;
}
</style>
