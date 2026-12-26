<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { confirmDiscardIfDirty } from '@/lib/dialogs'
import { subDecimal } from '@/lib/decimal'
import { finApi, fetchLookup, type FinRow } from '@/lib/apiFinance'
import { apiRequest } from '@/lib/http'
import {
  IdempotencySession,
  TRIGGER_TYPES,
  defaultRequiredKeysText,
  emptyInstallment,
  parseMinor,
  strOrEmpty,
  validateCreatePlan,
  type InstallmentDraft,
} from '@/lib/financeRules'
import FinErrorAlert from './FinErrorAlert.vue'

const props = defineProps<{
  modelValue: boolean
  initialVersionId?: string
  initialContractId?: string
  employees?: FinRow[]
  employeesForbidden?: boolean
}>()

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  done: []
}>()

const open = computed({ get: () => props.modelValue, set: (v) => emit('update:modelValue', v) })
const idem = new IdempotencySession()

const form = reactive({
  version_id: '',
  contract_id: '',
  owner_id: '',
})

const rows = ref<InstallmentDraft[]>([])
const errObj = ref<unknown | null>(null)
const formError = ref('')
const submitting = ref(false)

const versionDetail = ref<FinRow | null>(null)
const versionLoading = ref(false)
const versionError = ref('')
const fixedBase = ref<string | null>(null)
const baseSource = ref('')

watch(
  () => props.modelValue,
  async (v) => {
    if (!v) return
    idem.rotate()
    errObj.value = null
    formError.value = ''
    versionDetail.value = null
    versionError.value = ''
    fixedBase.value = null
    baseSource.value = ''
    form.version_id = props.initialVersionId || ''
    form.contract_id = props.initialContractId || ''
    form.owner_id = ''
    rows.value = [emptyInstallment(1), emptyInstallment(2)]
    if (form.version_id) await loadVersionContext()
  },
  { immediate: true },
)

async function loadVersionContext() {
  const vid = form.version_id.trim()
  versionError.value = ''
  versionDetail.value = null
  fixedBase.value = null
  if (!vid) return
  versionLoading.value = true
  try {
    const res = await apiRequest<FinRow>('GET', `/api/v1/staff/records/ct-version/${encodeURIComponent(vid)}`)
    versionDetail.value = res.data
    if (!form.contract_id && res.data.contract_id) form.contract_id = strOrEmpty(res.data.contract_id)
    // 非浮动合同项基数优先取 ct-line 明细 pricing 判定；取不到回退 ct_version.fixed_amount 参考
    const lines = await fetchLookup('ct-line', { version_id: vid })
    if (!lines.error && lines.items.length > 0) {
      let sumMinor = 0n
      let counted = 0
      for (const l of lines.items) {
        const lid = strOrEmpty(l.id)
        let full = l
        try {
          const dr = await apiRequest<FinRow>('GET', `/api/v1/staff/records/ct-line/${encodeURIComponent(lid)}`)
          full = dr.data
        } catch {
          full = l
        }
        const pricing = strOrEmpty(full.pricing)
        const isFloat = pricing.includes('按次') || pricing.includes('按人天') || ['metered', 'man_day', 'time'].includes(pricing.toLowerCase())
        if (!isFloat) {
          const amt = strOrEmpty(full.amount)
          const m = parseMinor(amt)
          if (m !== null) {
            sumMinor += m
            counted += 1
          }
        }
      }
      if (counted > 0) {
        const abs = (sumMinor < 0n ? -sumMinor : sumMinor).toString().padStart(3, '0')
        fixedBase.value = `${sumMinor < 0n ? '-' : ''}${abs.slice(0, -2)}.${abs.slice(-2)}`
        baseSource.value = `合同项非浮动行精确合计（共 ${counted} 项，已剔除浮动计价项）`
        return
      }
    }
    if (res.data.fixed_amount !== undefined && res.data.fixed_amount !== null) {
      fixedBase.value = strOrEmpty(res.data.fixed_amount)
      baseSource.value = '合同版本锁定/固定金额（未读到全部合同项明细，最终以服务端非浮动 ct_line.amount 合计为准）'
    } else {
      baseSource.value = '未读取到合同项金额（可能无合同项读权限），由服务端提交时校验非浮动合计'
    }
  } catch (err) {
    versionError.value = err instanceof Error ? err.message : String(err)
    baseSource.value = '无合同版本读取权限（或版本 ID 有误）：仍可直接填写分期提交，服务端独立校验版本有效性与金额基数'
  } finally {
    versionLoading.value = false
  }
}

const paymentTerms = computed<FinRow[]>(() => {
  const pt = versionDetail.value?.payment_terms
  if (Array.isArray(pt)) return pt as FinRow[]
  if (pt && typeof pt === 'object' && Array.isArray((pt as Record<string, unknown>).items)) {
    return (pt as Record<string, unknown>).items as FinRow[]
  }
  return []
})

function mapTriggerCode(raw: unknown): string {
  const t = String(raw ?? '').toLowerCase()
  if (t.includes('生效') || t.includes('effective')) return 'effective'
  if (t.includes('用量') || t.includes('usage') || t.includes('按量')) return 'usage'
  if (t.includes('节点') || t.includes('里程碑') || t.includes('验收') || t.includes('project') || t.includes('node')) return 'project_node'
  if (t.includes('周期') || t.includes('年') || t.includes('月') || t.includes('recurring')) return 'recurring_service'
  if (t.includes('固定') || t.includes('日期') || t.includes('date') || t.includes('fixed')) return 'fixed_date'
  return 'fixed_date'
}

function importFromPaymentTerms() {
  const pt = paymentTerms.value
  if (!pt.length) {
    ElMessage.warning('当前版本未读取到可用的 payment_terms 数组')
    return
  }
  rows.value = pt.map((p, i) => {
    const tType = mapTriggerCode(p.trigger ?? p.trigger_type)
    const inst = String(p.installment ?? i + 1)
    const base = emptyInstallment(Number(inst) > 0 ? Number(inst) : i + 1)
    return {
      ...base,
      installment: inst,
      amount: strOrEmpty(p.amount),
      trigger_type: tType,
      term_days: strOrEmpty(p.term_days ?? p.termDays ?? 0) || '0',
      required_keys: defaultRequiredKeysText(tType),
      fixed_on: strOrEmpty(p.fixed_on ?? ''),
    }
  })
  ElMessage.success(`已从 payment_terms 导入 ${pt.length} 期草稿，请核对触发方式、条件键与账期天数后提交`)
}

const planSum = computed(() => {
  const valid = rows.value.filter((r) => parseMinor(r.amount) !== null).map((r) => r.amount)
  if (valid.length === 0) return '0.00'
  let sum = 0n
  for (const v of valid) {
    const m = parseMinor(v)
    if (m !== null) sum += m
  }
  const neg = sum < 0n
  const abs = (neg ? -sum : sum).toString().padStart(3, '0')
  return `${neg ? '-' : ''}${abs.slice(0, -2)}.${abs.slice(-2)}`
})

const diffText = computed(() => (fixedBase.value !== null ? subDecimal(planSum.value, fixedBase.value) : '—'))

const addRow = () => {
  const maxNo = rows.value.reduce((m, r) => {
    const n = Number(r.installment)
    return Number.isInteger(n) && n > m ? n : m
  }, 0)
  rows.value.push(emptyInstallment(maxNo + 1))
}

const removeRow = (idx: number) => {
  if (rows.value.length <= 1) return
  rows.value.splice(idx, 1)
}

function onTriggerChange(r: InstallmentDraft) {
  r.required_keys = defaultRequiredKeysText(r.trigger_type, r.fixed_on)
}

async function submit() {
  formError.value = ''
  errObj.value = null
  const v = validateCreatePlan(
    { version_id: form.version_id, contract_id: form.contract_id, owner_id: form.owner_id, installments: rows.value },
    { fixedTotal: fixedBase.value },
  )
  if (!v.ok || !v.body) {
    formError.value = v.errors.installments || v.errors.version_id || v.errors.owner_id || (v.itemErrors.flatMap((ie) => Object.values(ie))[0] as string) || '表单校验未通过'
    return
  }
  submitting.value = true
  try {
    await finApi.createPlan(v.body, idem.key)
    ElMessage.success('分期收款计划已建立（初始状态 waiting，服务端已校验非浮动合计并落库）')
    open.value = false
    emit('done')
  } catch (err) {
    errObj.value = err
    idem.noteOutcome(err)
  } finally {
    submitting.value = false
  }
}

const isDirty = computed(() => Boolean(form.version_id || form.owner_id || rows.value.some((r) => r.amount)))

async function handleBeforeClose(done: () => void) {
  if (submitting.value) return
  if (await confirmDiscardIfDirty(isDirty.value)) done()
}
</script>

<template>
  <el-dialog v-model="open" title="建立分期收款计划（API-06-001）" width="1020px" :close-on-click-modal="false" :before-close="handleBeforeClose" data-testid="plan-create-dialog">
    <el-alert type="info" :closable="false" show-icon title="仅已锁定/生效版本可建立分期计划；Σ 各期金额须等于合同非浮动标的合计（不含浮动预估）" description="相同 (version_id, installment) 已存在有效计划时服务端拒绝（409 06_001_PLAN_CONFLICT）。若属合同变更替代旧计划，replaces_id 由服务端按版本链自动识别并联动旧 waiting 计划取消，前端不伪造 replaces_id 字段。" class="mb10" />

    <el-form label-position="top" @submit.prevent>
      <el-row :gutter="12">
        <el-col :span="9">
          <el-form-item label="合同版本 ID（version_id，已锁定版本）" required>
            <div class="inline-full">
              <el-input v-model="form.version_id" placeholder="填写 ct_version.id UUID" />
              <el-button size="small" :loading="versionLoading" @click="loadVersionContext">读取版本</el-button>
            </div>
          </el-form-item>
        </el-col>
        <el-col :span="9">
          <el-form-item label="合同 ID（contract_id，选填，由版本自动识别）">
            <el-input v-model="form.contract_id" placeholder="可选 UUID" />
          </el-form-item>
        </el-col>
        <el-col :span="6">
          <el-form-item label="负责人（owner_id，在职员工）" required>
            <el-select v-if="employees && employees.length" v-model="form.owner_id" filterable placeholder="选择在职员工" style="width: 100%">
              <el-option v-for="e in employees.filter((x) => x.state === 'active' || x.state === '在职' || !x.state)" :key="strOrEmpty(e.id)" :label="`${strOrEmpty(e.name || e.real_name || e.display_name || e.id)}（${strOrEmpty(e.staff_no || '')}）`" :value="strOrEmpty(e.id)" />
            </el-select>
            <el-input v-else v-model="form.owner_id" placeholder="员工 ID（org_employee.id UUID）" />
          </el-form-item>
        </el-col>
      </el-row>
      <p v-if="employeesForbidden" class="muted">未获取员工目录读取权限，请直接输入员工 ID（org_employee.id）。</p>
      <p v-if="versionError" class="muted">{{ versionError }}</p>
      <p v-if="versionDetail" class="version-line">
        版本 V{{ strOrEmpty(versionDetail.revision) }} · 状态 <strong>{{ strOrEmpty(versionDetail.state) }}</strong> · 币种 {{ strOrEmpty(versionDetail.currency) }} · 锁定金额 {{ strOrEmpty(versionDetail.fixed_amount) }}
        <el-button v-if="paymentTerms.length" size="small" type="primary" plain class="ml8" data-testid="import-terms-btn" @click="importFromPaymentTerms">从 payment_terms 一键导入期次草稿（{{ paymentTerms.length }} 期）</el-button>
      </p>

      <div class="editor-bar">
        <strong>分期行编辑器</strong>
        <el-button size="small" @click="addRow">+ 添加分期</el-button>
      </div>
      <el-table :data="rows" size="small" border data-testid="plan-installments-table">
        <el-table-column label="期次（正整数）" width="105">
          <template #default="{ row }">
            <el-input v-model="row.installment" size="small" />
          </template>
        </el-table-column>
        <el-table-column label="金额 amount" width="130">
          <template #default="{ row }">
            <el-input v-model="row.amount" size="small" placeholder="0.00" />
          </template>
        </el-table-column>
        <el-table-column label="触发方式 trigger_type" width="180">
          <template #default="{ row }">
            <el-select v-model="row.trigger_type" size="small" @change="() => onTriggerChange(row)">
              <el-option v-for="t in TRIGGER_TYPES" :key="t.value" :label="t.label" :value="t.value" />
            </el-select>
          </template>
        </el-table-column>
        <el-table-column label="条件键 required_keys（逗号分隔）" min-width="190">
          <template #default="{ row }">
            <el-input v-model="row.required_keys" size="small" :placeholder="defaultRequiredKeysText(row.trigger_type, row.fixed_on) || '必填条件键'" />
          </template>
        </el-table-column>
        <el-table-column label="条件参数（fixed_on / 周期区间）" min-width="230">
          <template #default="{ row }">
            <el-date-picker v-if="row.trigger_type === 'fixed_date'" v-model="row.fixed_on" type="date" value-format="YYYY-MM-DD" size="small" placeholder="固定日期 fixed_on" style="width: 100%" />
            <div v-else-if="row.trigger_type === 'recurring_service'" class="inline-full">
              <el-date-picker v-model="row.period_start" type="date" value-format="YYYY-MM-DD" size="small" placeholder="开始" style="width: 50%" />
              <el-date-picker v-model="row.period_end" type="date" value-format="YYYY-MM-DD" size="small" placeholder="结束" style="width: 50%" />
            </div>
            <span v-else class="muted">由触发记录确认（必填键见左列）</span>
          </template>
        </el-table-column>
        <el-table-column label="账期天数" width="105">
          <template #default="{ row }">
            <el-input v-model="row.term_days" size="small" />
          </template>
        </el-table-column>
        <el-table-column width="65">
          <template #default="{ $index }">
            <el-button link type="danger" size="small" :disabled="rows.length <= 1" @click="removeRow($index)">删</el-button>
          </template>
        </el-table-column>
      </el-table>

      <el-card shadow="never" class="sum-card" data-testid="plan-sum-card">
        <div class="sum-row">
          <div><span>计划合计（Σ 期次金额）</span><strong class="mono" data-testid="plan-sum-value">{{ planSum }}</strong></div>
          <div><span>非浮动基数 / 锁定参考额</span><strong class="mono">{{ fixedBase ?? '未获取' }}</strong></div>
          <div>
            <span>差额（计划 − 基数）</span>
            <strong class="mono" :class="{ danger: diffText !== '—' && diffText !== '0' && diffText !== '0.00' && diffText !== '0.0' }">{{ diffText }}</strong>
          </div>
        </div>
        <p class="muted">基数口径：{{ baseSource || '未读取合同版本基数' }}；服务端对非浮动 ct_line.amount 合计不一致返回 409 06_001_PLAN_SUM 并提示差额。</p>
      </el-card>

      <FinErrorAlert :error="errObj" title="建立分期计划" @retry="submit" @clear="errObj = null" />
      <el-alert v-if="formError" type="error" :title="formError" :closable="false" show-icon class="mt8" data-testid="plan-create-error" />
    </el-form>
    <template #footer>
      <el-button @click="() => handleBeforeClose(() => (open = false))">取消</el-button>
      <el-button type="primary" :loading="submitting" data-testid="plan-create-submit" @click="submit">提交建立计划</el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.mb10 {
  margin-bottom: 10px;
}
.mt8 {
  margin-top: 8px;
}
.ml8 {
  margin-left: 8px;
}
.inline-full {
  display: flex;
  gap: 6px;
  width: 100%;
}
.editor-bar {
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin: 8px 0;
}
.sum-card {
  margin: 12px 0;
}
.sum-row {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 12px;
}
.sum-row span {
  display: block;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.sum-row strong {
  font-size: 17px;
}
.mono {
  font-family: var(--hope-font-mono, monospace);
}
.danger {
  color: var(--el-color-danger) !important;
}
.muted {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin: 4px 0 0;
}
.version-line {
  font-size: 13px;
  margin: 4px 0 8px;
}
</style>
