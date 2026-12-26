<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { confirmDiscardIfDirty } from '@/lib/dialogs'
import { mulDecimal, roundDecimal } from '@/lib/decimal'
import { apiRequest } from '@/lib/http'
import { finApi, type FinRow } from '@/lib/apiFinance'
import { IdempotencySession, isFloatingPricing, nowLocalPickerText, strOrEmpty, validateUsageDraft } from '@/lib/financeRules'
import FinErrorAlert from './FinErrorAlert.vue'
import FinFileField from './FinFileField.vue'

const props = defineProps<{
  modelValue: boolean
  initialLineId?: string
}>()

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  done: []
}>()

const open = computed({ get: () => props.modelValue, set: (v) => emit('update:modelValue', v) })
const form = reactive({
  line_id: '',
  batch_no: '',
  quantity: '1',
  unit_price: '',
  confirmed_at: nowLocalPickerText(),
  proof_id: '',
})

const lineInfo = ref<FinRow | null>(null)
const lineError = ref('')
const lineLoading = ref(false)
const errObj = ref<unknown | null>(null)
const formError = ref('')
const submitting = ref(false)
const idem = new IdempotencySession()

watch(
  () => props.modelValue,
  (v) => {
    if (!v) return
    idem.rotate()
    errObj.value = null
    formError.value = ''
    form.line_id = props.initialLineId || ''
    form.batch_no = `usage-${new Date().toISOString().slice(0, 10).replace(/-/g, '')}`
    form.quantity = '1'
    form.unit_price = ''
    form.confirmed_at = nowLocalPickerText()
    form.proof_id = ''
    lineInfo.value = null
    if (form.line_id) void inspectLine()
  },
  { immediate: true },
)

async function inspectLine() {
  const lid = form.line_id.trim()
  lineError.value = ''
  lineInfo.value = null
  if (!lid) return
  lineLoading.value = true
  try {
    const res = await apiRequest<FinRow>('GET', `/api/v1/staff/records/ct-line/${encodeURIComponent(lid)}`)
    lineInfo.value = res.data
  } catch (err) {
    lineError.value = `未获取合同项明细（${err instanceof Error ? err.message : String(err)}），是否浮动计价由服务端终检`
  } finally {
    lineLoading.value = false
  }
}

const isFixedLine = computed(() => {
  if (!lineInfo.value) return false
  const pricing = strOrEmpty(lineInfo.value.pricing)
  return Boolean(pricing) && !isFloatingPricing(pricing)
})

const amountPreview = computed(() => {
  try {
    if (!form.quantity.trim() || !form.unit_price.trim()) return '0.00'
    return roundDecimal(mulDecimal(form.quantity.trim(), form.unit_price.trim()), 2)
  } catch {
    return '—'
  }
})

async function submit() {
  formError.value = ''
  errObj.value = null
  if (isFixedLine.value) {
    formError.value = '固定合同价已包含项目不得重复按量计费（当前合同项 pricing 非浮动计价）'
    return
  }
  const v = validateUsageDraft(form)
  if (!v.ok || !v.body) {
    formError.value = Object.values(v.errors)[0] || '表单校验未通过'
    return
  }
  submitting.value = true
  try {
    await finApi.createUsage(v.body, idem.key)
    ElMessage.success('浮动用量已登记（服务端已自动生成用量触发并按合同开放期尝试入账）')
    open.value = false
    emit('done')
  } catch (err) {
    errObj.value = err
    idem.noteOutcome(err)
    if (err instanceof Error && /上限|浮动|LIMIT|CAP/i.test(err.message)) {
      ElMessage.warning('超出合同浮动上限不自动放行，请先完成合同变更审批后再登记')
    }
  } finally {
    submitting.value = false
  }
}

async function handleBeforeClose(done: () => void) {
  if (submitting.value) return
  if (await confirmDiscardIfDirty(Boolean(form.unit_price || form.batch_no !== '' && form.batch_no !== `usage-${new Date().toISOString().slice(0, 10).replace(/-/g, '')}` || form.proof_id))) done()
}
</script>

<template>
  <el-dialog v-model="open" title="登记浮动用量（API-06-002）" width="680px" :close-on-click-modal="false" :before-close="handleBeforeClose" data-testid="usage-create-dialog">
    <el-form label-position="top" @submit.prevent>
      <el-form-item label="合同项 ID（line_id，须为按量/浮动计价项）" required>
        <div class="inline-full">
          <el-input v-model="form.line_id" placeholder="填写 ct_line.id（line_id 非 fin_ar_line.id）" />
          <el-button size="small" :loading="lineLoading" @click="inspectLine">校验计价</el-button>
        </div>
      </el-form-item>
      <div v-if="lineInfo" class="line-info">
        合同项：{{ strOrEmpty(lineInfo.item_name || lineInfo.name || lineInfo.title || lineInfo.id) }} · pricing：<strong>{{ strOrEmpty(lineInfo.pricing) || '—' }}</strong> · 含税单价参考 {{ strOrEmpty(lineInfo.unit_price || lineInfo.amount) }}
        <el-tag v-if="isFixedLine" type="danger" size="small" class="ml6">固定计价不可按量重复计费</el-tag>
        <el-tag v-else type="success" size="small" class="ml6">浮动/按量计价</el-tag>
      </div>
      <p v-if="lineError" class="warn">{{ lineError }}</p>

      <el-row :gutter="12">
        <el-col :span="12">
          <el-form-item label="用量批次号（batch_no，1～48 字符）" required>
            <el-input v-model="form.batch_no" maxlength="48" show-word-limit placeholder="建议：项目或月份-序号" />
          </el-form-item>
        </el-col>
        <el-col :span="12">
          <el-form-item label="实际确认时间（confirmed_at，RFC3339）" required>
            <el-date-picker v-model="form.confirmed_at" type="datetime" value-format="YYYY-MM-DD HH:mm:ss" style="width: 100%" />
          </el-form-item>
        </el-col>
      </el-row>
      <el-row :gutter="12">
        <el-col :span="8">
          <el-form-item label="数量 quantity（(20,6) >0）" required>
            <el-input v-model="form.quantity" placeholder="如 10" />
          </el-form-item>
        </el-col>
        <el-col :span="8">
          <el-form-item label="单价 unit_price（(20,6) >0）" required>
            <el-input v-model="form.unit_price" placeholder="如 1250.00" />
          </el-form-item>
        </el-col>
        <el-col :span="8">
          <el-form-item label="金额预览（四舍五入到分）">
            <el-input :model-value="amountPreview" disabled class="mono" data-testid="usage-amount-preview" />
          </el-form-item>
        </el-col>
      </el-row>

      <FinFileField v-model="form.proof_id" label="客户确认凭据（proof_id，正式接口必填）" :required="true" purpose="fin_usage_proof" />
      <p class="muted">提示：批次号落库校验上限为 48 字符（代码约束优先于文档 64 字符描述）；同 line_id + batch_no 重复返回 409 06_002_USAGE_DUP。</p>

      <FinErrorAlert :error="errObj" title="登记浮动用量" @retry="submit" @clear="errObj = null" />
      <el-alert v-if="formError" type="error" :title="formError" :closable="false" show-icon class="mt8" />
    </el-form>
    <template #footer>
      <el-button @click="() => handleBeforeClose(() => (open = false))">取消</el-button>
      <el-button type="primary" :loading="submitting" :disabled="isFixedLine" data-testid="usage-create-submit" @click="submit">提交用量登记</el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.inline-full {
  display: flex;
  gap: 6px;
  width: 100%;
}
.line-info {
  font-size: 12px;
  margin: -6px 0 10px;
}
.ml6 {
  margin-left: 6px;
}
.warn {
  font-size: 12px;
  color: var(--el-color-warning-dark-2);
}
.muted {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.mt8 {
  margin-top: 8px;
}
.mono {
  font-family: var(--hope-font-mono, monospace);
}
</style>
