<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { confirmDiscardIfDirty } from '@/lib/dialogs'
import { finApi, type FinRow } from '@/lib/apiFinance'
import { IdempotencySession, isPositiveMoney, nowLocalPickerText, strOrEmpty, toIsoDateTime } from '@/lib/financeRules'
import { isUuid } from '@/lib/financeRules'
import FinErrorAlert from './FinErrorAlert.vue'
import FinFileField from './FinFileField.vue'

const props = defineProps<{
  modelValue: boolean
  accounts: FinRow[]
  openPeriods: FinRow[]
  defaultAccountId?: string
}>()

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  done: []
}>()

const open = computed({ get: () => props.modelValue, set: (v) => emit('update:modelValue', v) })
const form = reactive({
  account_id: '',
  trade_no: '',
  payer: '',
  received_at: nowLocalPickerText(),
  amount: '',
  currency: '',
  purpose: '',
  proof_id: '',
})

const idem = new IdempotencySession()
const errObj = ref<unknown | null>(null)
const formError = ref('')
const submitting = ref(false)
const confirmChecked = ref(false)

const activeAccounts = computed(() => props.accounts.filter((a) => a.active === true || a.active === 'true'))
const selectedAccount = computed(() => activeAccounts.value.find((a) => strOrEmpty(a.id) === form.account_id) || null)

/** received_at 北京日 YYYY-MM-DD */
const receivedBeijingDate = computed(() => {
  const iso = toIsoDateTime(form.received_at)
  if (!iso) return ''
  const parts = new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Shanghai', year: 'numeric', month: '2-digit', day: '2-digit' }).formatToParts(new Date(iso))
  const g = (t: string) => parts.find((p) => p.type === t)?.value || ''
  return `${g('year')}-${g('month')}-${g('day')}`
})

const matchedPeriod = computed(() => {
  const d = receivedBeijingDate.value
  if (!d) return null
  return props.openPeriods.find((p) => strOrEmpty(p.starts_on) <= d && strOrEmpty(p.ends_on) >= d) || null
})

watch(
  () => props.modelValue,
  (v) => {
    if (!v) return
    idem.rotate()
    errObj.value = null
    formError.value = ''
    confirmChecked.value = false
    form.account_id = props.defaultAccountId || strOrEmpty(activeAccounts.value[0]?.id)
    form.trade_no = ''
    form.payer = ''
    form.received_at = nowLocalPickerText()
    form.amount = ''
    form.purpose = ''
    form.proof_id = ''
    syncCurrency()
  },
  { immediate: true },
)

function syncCurrency() {
  form.currency = strOrEmpty(selectedAccount.value?.currency) || form.currency || 'CNY'
}

watch(() => form.account_id, syncCurrency)

const localErrors = computed(() => {
  const e: string[] = []
  if (!isUuid(form.account_id)) e.push('账户不能为空')
  if (form.trade_no.trim().length > 120) e.push('银行交易号长度不能超过 120')
  if (!form.payer.trim() || form.payer.trim().length > 200) e.push('付款人必填且不超过 200 字')
  if (!toIsoDateTime(form.received_at)) e.push('到账时间非法')
  if (!isPositiveMoney(form.amount)) e.push('到账金额须为大于 0 的正数（最多 2 位小数）')
  if (!form.currency || form.currency.length > 3) e.push('币种须为 3 位字母')
  if (selectedAccount.value && form.currency !== strOrEmpty(selectedAccount.value.currency)) {
    e.push('账户币种不一致禁止登记（防跨币种混账）')
  }
  if (form.purpose.length > 500) e.push('用途长度不能超过 500')
  if (form.proof_id && !isUuid(form.proof_id)) e.push('回单证明 proof_id 格式非法')
  if (!matchedPeriod.value) e.push(`到账北京日 ${receivedBeijingDate.value || '—'} 不在任何开放财务期间内，无法登记（请先在账期页建立开放期）`)
  return e
})

async function submit() {
  formError.value = ''
  errObj.value = null
  if (localErrors.value.length > 0) {
    formError.value = localErrors.value[0]
    return
  }
  const iso = toIsoDateTime(form.received_at)
  if (!iso || !matchedPeriod.value) return
  submitting.value = true
  try {
    await finApi.createReceipt(
      {
        account_id: form.account_id,
        ...(form.trade_no.trim() ? { trade_no: form.trade_no.trim() } : {}),
        payer: form.payer.trim(),
        received_at: iso,
        amount: form.amount.trim(),
        currency: form.currency.trim().toUpperCase(),
        period_id: strOrEmpty(matchedPeriod.value.id),
        ...(form.proof_id ? { proof_id: form.proof_id } : {}),
        ...(form.purpose.trim() ? { purpose: form.purpose.trim() } : {}),
      },
      idem.key,
    )
    ElMessage.success('到账已登记并进入未认领池（不计销售回款；核销分配后才计入净核销）')
    open.value = false
    emit('done')
  } catch (err) {
    errObj.value = err
    idem.noteOutcome(err)
  } finally {
    submitting.value = false
  }
}

async function requestClose() {
  if (submitting.value) return
  if (await confirmDiscardIfDirty(Boolean(form.payer || form.amount || form.trade_no || form.proof_id))) open.value = false
}

async function handleBeforeClose(done: () => void) {
  if (submitting.value) return
  if (await confirmDiscardIfDirty(Boolean(form.payer || form.amount || form.trade_no || form.proof_id))) done()
}
</script>

<template>
  <el-dialog v-model="open" title="手工登记到账（API-06-006）" width="720px" :close-on-click-modal="false" :before-close="handleBeforeClose" data-testid="receipt-create-dialog">
    <el-alert type="info" :closable="false" show-icon title="到账登记与认领不计销售回款；完成核销分配后才计入净核销" class="mb10" />
    <el-form label-position="top" @submit.prevent>
      <el-row :gutter="12">
        <el-col :span="12">
          <el-form-item label="本方银行账户（仅启用账户）" required>
            <el-select v-model="form.account_id" placeholder="选择账户" style="width: 100%" @change="syncCurrency">
              <el-option v-for="a in activeAccounts" :key="strOrEmpty(a.id)" :label="`${strOrEmpty(a.code)} · ${strOrEmpty(a.institution)}（${strOrEmpty(a.currency)}）`" :value="strOrEmpty(a.id)" />
            </el-select>
          </el-form-item>
        </el-col>
        <el-col :span="12">
          <el-form-item label="锁定开放期（按到账北京日自动匹配）">
            <el-input
              :model-value="matchedPeriod ? `${strOrEmpty(matchedPeriod.starts_on)} ～ ${strOrEmpty(matchedPeriod.ends_on)}` : '无匹配开放期（不可提交）'"
              disabled
            />
          </el-form-item>
        </el-col>
      </el-row>
      <el-row :gutter="12">
        <el-col :span="12">
          <el-form-item label="到账时间（received_at）" required>
            <el-date-picker v-model="form.received_at" type="datetime" value-format="YYYY-MM-DD HH:mm:ss" style="width: 100%" />
          </el-form-item>
        </el-col>
        <el-col :span="12">
          <el-form-item label="银行交易流水号（trade_no，选填）">
            <el-input v-model="form.trade_no" maxlength="120" placeholder="填写后同账户不可重复；无交易号请留空，勿编造" />
          </el-form-item>
        </el-col>
      </el-row>
      <el-row :gutter="12">
        <el-col :span="10">
          <el-form-item label="付款人（payer，必填 ≤200）" required>
            <el-input v-model="form.payer" maxlength="200" placeholder="银行流水付款方全称" />
          </el-form-item>
        </el-col>
        <el-col :span="8">
          <el-form-item label="金额（amount，正数 ≤2 位小数）" required>
            <el-input v-model="form.amount" placeholder="如 12000.00" />
          </el-form-item>
        </el-col>
        <el-col :span="6">
          <el-form-item label="币种（与账户一致锁定）">
            <el-input v-model="form.currency" disabled />
          </el-form-item>
        </el-col>
      </el-row>
      <el-form-item label="用途（purpose，选填 ≤500）">
        <el-input v-model="form.purpose" maxlength="500" placeholder="银行附言 / 合同款用途说明" />
      </el-form-item>
      <FinFileField v-model="form.proof_id" label="银行回单（proof_id，选填）" purpose="fin_receipt_proof" />

      <el-card shadow="never" class="pv">
        <template #header>提交确认预览</template>
        <p class="pv-text">账户：{{ strOrEmpty(selectedAccount?.code) }} · 到账北京日：{{ receivedBeijingDate || '—' }} · 金额：<strong class="mono">{{ form.amount || '0.00' }} {{ form.currency }}</strong> · 付款人：{{ form.payer || '—' }}</p>
      </el-card>

      <el-alert v-for="e in localErrors" :key="e" type="warning" :title="e" :closable="false" show-icon class="mb6" />
      <FinErrorAlert :error="errObj" title="登记到账" @retry="submit" @clear="errObj = null" />
      <el-alert v-if="formError" type="error" :title="formError" :closable="false" show-icon class="mb6" />
    </el-form>
    <template #footer>
      <el-button @click="requestClose">取消</el-button>
      <el-button type="primary" :loading="submitting" :disabled="localErrors.length > 0" data-testid="receipt-create-submit" @click="submit">确认登记到账</el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.mb10 {
  margin-bottom: 10px;
}
.mb6 {
  margin-bottom: 6px;
}
.pv {
  margin: 6px 0 10px;
}
.pv-text {
  margin: 0;
  font-size: 13px;
}
.mono {
  font-family: var(--hope-font-mono, monospace);
}
</style>
