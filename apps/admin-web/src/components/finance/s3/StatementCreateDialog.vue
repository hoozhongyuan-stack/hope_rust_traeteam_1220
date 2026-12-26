<script setup lang="ts">
import { reactive, ref, watch } from 'vue'
import { createStatement, listS3Lookup } from '@/lib/apiFinanceS3'
import { validateCreateStatement, type CreateStatementInput } from '@/lib/financeS3Rules'
import { IdempotencySession, strOrEmpty } from '@/lib/financeRules'
import FinErrorAlert from '../FinErrorAlert.vue'

interface LookupOption {
  label: string
  value: string
}

const props = defineProps<{
  modelValue: boolean
}>()

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  created: [statementId: string]
}>()

const open = ref(props.modelValue)
watch(
  () => props.modelValue,
  (v) => {
    open.value = v
    if (v) resetForm()
  },
)
watch(open, (v) => emit('update:modelValue', v))

const form = reactive<CreateStatementInput>({
  entity_id: '',
  customer_id: '',
  currency: 'CNY',
  starts_on: '',
  ends_on: '',
  contract_id: '',
})

const fieldErrors = reactive<Record<string, string>>({})
const submitting = ref(false)
const error = ref<unknown>(undefined)
const idem = new IdempotencySession()

const entityOptions = ref<LookupOption[]>([])
const customerOptions = ref<LookupOption[]>([])
const contractOptions = ref<LookupOption[]>([])
const lookupNote = ref('')

async function loadLookups() {
  lookupNote.value = ''
  const notes: string[] = []
  try {
    const items = await listS3Lookup('sys-entity', { limit: 100 })
    entityOptions.value = items
      .map((it) => ({ value: strOrEmpty(it.id), label: `${strOrEmpty(it.name) || strOrEmpty(it.short_name) || '未命名主体'}（${strOrEmpty(it.id).slice(0, 8)}…）` }))
      .filter((x) => Boolean(x.value))
  } catch {
    entityOptions.value = []
    notes.push('主体名录不可用（可能无 sys_entity 读取权限），请直接填写主体 UUID')
  }
  try {
    const items = await listS3Lookup('crm-customer', { limit: 100 })
    customerOptions.value = items
      .map((it) => ({ value: strOrEmpty(it.id), label: `${strOrEmpty(it.name) || '未命名客户'}（${strOrEmpty(it.id).slice(0, 8)}…）` }))
      .filter((x) => Boolean(x.value))
  } catch {
    customerOptions.value = []
    notes.push('客户名录不可用（可能无 crm_customer 读取权限），请直接填写客户法人 UUID')
  }
  try {
    const items = await listS3Lookup('ct-contract', { limit: 100 })
    contractOptions.value = items
      .map((it) => ({ value: strOrEmpty(it.id), label: `${strOrEmpty(it.contract_no) || strOrEmpty(it.name) || '合同'}（${strOrEmpty(it.id).slice(0, 8)}…）` }))
      .filter((x) => Boolean(x.value))
  } catch {
    contractOptions.value = []
    notes.push('合同名录不可用，可留空（跨合同汇总）或直接填写合同 UUID')
  }
  lookupNote.value = notes.join('；')
}

function resetForm() {
  form.entity_id = ''
  form.customer_id = ''
  form.currency = 'CNY'
  form.starts_on = ''
  form.ends_on = ''
  form.contract_id = ''
  for (const k of Object.keys(fieldErrors)) delete fieldErrors[k]
  error.value = undefined
  lookupNote.value = ''
  idem.rotate()
  void loadLookups()
}

async function submit() {
  if (submitting.value) return
  for (const k of Object.keys(fieldErrors)) delete fieldErrors[k]
  const v = validateCreateStatement(form)
  if (!v.ok || !v.body) {
    Object.assign(fieldErrors, v.errors)
    return
  }
  submitting.value = true
  error.value = undefined
  try {
    const res = await createStatement(v.body, idem.key)
    idem.noteOutcome()
    const sid = strOrEmpty(res.data?.statement_id)
    open.value = false
    emit('created', sid)
  } catch (err) {
    idem.noteOutcome(err)
    error.value = err
  } finally {
    submitting.value = false
  }
}
</script>

<template>
  <el-dialog
    v-model="open"
    title="生成对账单（API-06-014）"
    width="560px"
    :close-on-click-modal="false"
    data-testid="statement-create-dialog"
  >
    <el-alert
      type="info"
      :closable="false"
      show-icon
      title="单期多合同汇总；每次新建生成新的 statement_no（V1）。普通新建 previous_id 留空；替代已发布账单请使用左栏「替代」向导。"
      style="margin-bottom: 12px"
    />
    <el-form label-position="top" @submit.prevent>
      <div class="grid-2">
        <el-form-item label="签约主体 entity_id（必填）" :error="fieldErrors.entity_id" required>
          <el-select
            v-model="form.entity_id"
            filterable
            allow-create
            default-first-option
            clearable
            placeholder="选择主体或输入主体 UUID"
            data-testid="create-entity"
          >
            <el-option v-for="o in entityOptions" :key="o.value" :label="o.label" :value="o.value" />
          </el-select>
        </el-form-item>
        <el-form-item label="客户法人 customer_id（必填）" :error="fieldErrors.customer_id" required>
          <el-select
            v-model="form.customer_id"
            filterable
            allow-create
            default-first-option
            clearable
            placeholder="选择客户或输入客户 UUID"
            data-testid="create-customer"
          >
            <el-option v-for="o in customerOptions" :key="o.value" :label="o.label" :value="o.value" />
          </el-select>
        </el-form-item>
        <el-form-item label="币种 currency（3 位字母）" :error="fieldErrors.currency" required>
          <el-input v-model="form.currency" maxlength="3" placeholder="CNY" data-testid="create-currency" />
        </el-form-item>
        <el-form-item label="关联合同 contract_id（选填）" :error="fieldErrors.contract_id">
          <el-select
            v-model="form.contract_id"
            filterable
            allow-create
            default-first-option
            clearable
            placeholder="留空表示按主体+客户跨合同汇总"
            data-testid="create-contract"
          >
            <el-option v-for="o in contractOptions" :key="o.value" :label="o.label" :value="o.value" />
          </el-select>
        </el-form-item>
        <el-form-item label="对账起始日 starts_on（含）" :error="fieldErrors.starts_on" required>
          <div data-testid="create-starts-on" style="width: 100%">
            <el-date-picker
              v-model="form.starts_on"
              type="date"
              value-format="YYYY-MM-DD"
              placeholder="YYYY-MM-DD"
              style="width: 100%"
            />
          </div>
        </el-form-item>
        <el-form-item label="对账截止日 ends_on（含）" :error="fieldErrors.ends_on" required>
          <div data-testid="create-ends-on" style="width: 100%">
            <el-date-picker
              v-model="form.ends_on"
              type="date"
              value-format="YYYY-MM-DD"
              placeholder="YYYY-MM-DD"
              style="width: 100%"
            />
          </div>
        </el-form-item>
      </div>
      <el-form-item label="previous_id（普通新建固定留空）">
        <el-input model-value="" disabled placeholder="普通新建留空；替代流程由替代向导带入" />
      </el-form-item>
    </el-form>

    <p v-if="lookupNote" class="muted-note">{{ lookupNote }}</p>

    <FinErrorAlert :error="error" title="生成对账单失败" @clear="error = undefined" @retry="submit" @refresh="error = undefined" />
    <el-alert
      v-if="(error as any)?.code === '06_014_GUARD'"
      type="warning"
      :closable="false"
      show-icon
      title="存在重叠活动版本：已保留表单"
      description="若为更正已发布账单，请勿换主体或拆期绕过，请关闭本弹窗后在左栏选中旧版点击「替代」按「先发布新版再替代旧版」处理。网络或 5xx 重试将沿用原幂等键。"
      style="margin-top: 8px"
    />

    <template #footer>
      <el-button data-testid="create-cancel" @click="open = false">取消</el-button>
      <el-button type="primary" :loading="submitting" :disabled="submitting" data-testid="create-submit" @click="submit">
        {{ (error as any)?.status === 0 || (error as any)?.status >= 500 ? '重试提交（沿用原幂等键）' : '生成草稿' }}
      </el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.grid-2 {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 0 12px;
}
.muted-note {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin: 0 0 8px;
}
</style>
