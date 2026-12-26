<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { ApiClientError } from '@/lib/http'
import { IdempotencySession, isUuid, toIsoDateTime } from '@/lib/financeRules'
import { formatMoney } from '@/lib/decimal'
import {
  buildPaymentDialogModel,
  finS2StatusLabel,
  findMissingPaymentElements,
  isUnknownLockConflict,
  mapPayment422Fields,
  unknownLockConflictText,
  validatePaymentDraft,
} from '@/lib/financeS2Rules'
import { buildRefundPaymentBody, listS2Lookup, registerRefundPayment } from '@/lib/apiFinanceS2'
import FinErrorAlert from '@/components/finance/FinErrorAlert.vue'
import S2StatusTag from './S2StatusTag.vue'

const props = defineProps<{
  modelValue: boolean
  refund: Record<string, unknown> | null
  payments: Array<Record<string, unknown>>
}>()

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  done: []
}>()

const visible = computed({
  get: () => props.modelValue,
  set: (v: boolean) => emit('update:modelValue', v),
})

const idem = new IdempotencySession()
const submitting = ref(false)
const serverError = ref<unknown | null>(null)
const serverFieldErrors = ref<Record<string, string>>({})
const attemptUnlocked = ref(false)
const form = reactive({
  attempt: '1',
  account_id: '',
  result: 'success',
  amount: '',
  reference: '',
  paid_at: '',
  proof_id: '',
  period_id: '',
})

const accounts = ref<Array<Record<string, unknown>>>([])
const openPeriods = ref<Array<Record<string, unknown>>>([])
const accountSelectVal = ref('')
const periodSelectVal = ref('')

const model = computed(() =>
  buildPaymentDialogModel(String(props.refund?.status ?? ''), props.payments),
)
const refundAmount = computed(() => String(props.refund?.amount ?? '0.00'))
const rowVersion = computed(() => Number(props.refund?.row_version ?? 1))

const attemptLocked = computed(() => model.value.lockAttempt && !attemptUnlocked.value)

const missingChecks = computed(() =>
  findMissingPaymentElements({
    result: form.result,
    account_id: form.account_id,
    paid_at: form.paid_at,
    proof_id: form.proof_id,
    period_id: form.period_id,
    reference: form.reference,
  }),
)

const missingByField = computed(() => {
  const map: Record<string, string> = {}
  for (const m of missingChecks.value) map[m.field] = m.message
  return map
})

const draftCheck = computed(() =>
  validatePaymentDraft({ attempt: form.attempt, result: form.result, amount: form.amount }, refundAmount.value),
)

function fieldErr(field: string): string {
  return serverFieldErrors.value[field] || draftCheck.value.fieldErrors[field] || ''
}

const paidAtPreview = computed(() => {
  const iso = toIsoDateTime(form.paid_at)
  return iso ? `服务端时间：${iso}` : form.paid_at.trim() ? '时间格式须为 YYYY-MM-DD HH:mm:ss 或 RFC3339' : ''
})

watch(
  () => props.modelValue,
  (open) => {
    if (!open || !props.refund) return
    idem.rotate()
    serverError.value = null
    serverFieldErrors.value = {}
    attemptUnlocked.value = false
    form.attempt = String(model.value.attempt)
    form.result = model.value.resultOptions[0] || 'success'
    form.amount = refundAmount.value
    form.account_id = String(model.value.activePayment?.account_id ?? '')
    form.reference = String(model.value.activePayment?.reference ?? '')
    form.paid_at = ''
    form.proof_id = ''
    form.period_id = ''
    accountSelectVal.value = form.account_id
    periodSelectVal.value = ''
    void loadLookups()
  },
)

watch(accountSelectVal, (v) => {
  if (v) form.account_id = v
})

watch(periodSelectVal, (v) => {
  if (v) form.period_id = v
})

async function loadLookups() {
  try {
    accounts.value = await listS2Lookup('fin-bank-account', { active: 'true' })
  } catch {
    accounts.value = []
  }
  try {
    openPeriods.value = await listS2Lookup('fin-period', { status: 'open' })
  } catch {
    openPeriods.value = []
  }
}

function fillNow() {
  // 展示北京时间字符串，提交时由 toIsoDateTime 转为带偏移的绝对时间
  const d = new Date()
  const beijing = new Date(d.getTime() + (8 * 60 + d.getTimezoneOffset()) * 60 * 1000)
  const bpad = (n: number) => String(n).padStart(2, '0')
  form.paid_at = `${beijing.getFullYear()}-${bpad(beijing.getMonth() + 1)}-${bpad(beijing.getDate())} ${bpad(beijing.getHours())}:${bpad(beijing.getMinutes())}:${bpad(beijing.getSeconds())}`
}

function matchOpenPeriod() {
  const iso = toIsoDateTime(form.paid_at)
  if (!iso) {
    ElMessage.warning('请先填写有效的支付时间后再匹配开放期间')
    return
  }
  const bj = new Date(new Date(iso).getTime() + 8 * 3600 * 1000)
  const dateStr = bj.toISOString().slice(0, 10)
  const found = openPeriods.value.find(
    (p) => String(p.starts_on).slice(0, 10) <= dateStr && dateStr <= String(p.ends_on).slice(0, 10),
  )
  if (!found) {
    ElMessage.warning('未在可选开放期间中找到覆盖支付日的期间，可手工填写期间 UUID（服务端复核）')
    return
  }
  form.period_id = String(found.id)
  periodSelectVal.value = String(found.id)
  ElMessage.success('已匹配开放期间（提交时服务端复核主体一致性）')
}

function resetToOriginalAttempt() {
  attemptUnlocked.value = false
  form.attempt = String(model.value.attempt)
  serverError.value = null
  serverFieldErrors.value = {}
}

async function submit() {
  if (!props.refund || submitting.value) return
  if (draftCheck.value.hasBlockingError) {
    ElMessage.warning('请先修正表单中格式错误的字段（已标红）')
    return
  }
  if (!isUuid(form.account_id.trim())) {
    ElMessage.warning('付款账户 account_id 须为合法 UUID')
    return
  }
  const paidAtIso = form.paid_at.trim() ? toIsoDateTime(form.paid_at) : null
  if (form.paid_at.trim() && !paidAtIso) {
    ElMessage.warning('支付时间格式不正确，请使用 YYYY-MM-DD HH:mm:ss 或 RFC3339')
    return
  }
  submitting.value = true
  serverError.value = null
  serverFieldErrors.value = {}
  try {
    await registerRefundPayment(
      String(props.refund.id),
      buildRefundPaymentBody({
        attempt: Number(form.attempt),
        account_id: form.account_id,
        result: form.result,
        amount: form.amount,
        ...(form.reference.trim() ? { reference: form.reference } : {}),
        ...(paidAtIso ? { paid_at: paidAtIso } : {}),
        ...(form.proof_id.trim() ? { proof_id: form.proof_id } : {}),
        ...(form.period_id.trim() ? { period_id: form.period_id } : {}),
      }),
      rowVersion.value,
      idem.key,
    )
    idem.noteOutcome()
    visible.value = false
    emit('done')
  } catch (err) {
    idem.noteOutcome(err)
    serverError.value = err
    if (err instanceof ApiClientError) {
      const mapped = mapPayment422Fields(
        err.code,
        err.message,
        (err.issues || []).map((i) => ({ field: i.field, message: i.message })),
      )
      for (const m of missingChecks.value) {
        if (!mapped[m.field]) mapped[m.field] = m.message
      }
      serverFieldErrors.value = mapped
    }
  } finally {
    submitting.value = false
  }
}

const showUnknownLockBanner = computed(
  () =>
    serverError.value instanceof ApiClientError &&
    isUnknownLockConflict(serverError.value.code, serverError.value.status) &&
    Number(form.attempt) !== model.value.attempt,
)
</script>

<template>
  <el-dialog v-model="visible" :title="model.mode === 'verify' ? '核实付款结果（防重付锁定）' : '登记付款结果'" width="760px" destroy-on-close data-testid="refund-payment-dialog">
    <template v-if="refund">
      <div class="refund-brief">
        <span>退款单号：<strong>{{ refund.refund_no || refund.id }}</strong></span>
        <S2StatusTag kind="refund" :value="refund.status" />
        <span>退款金额：<strong>{{ formatMoney(refundAmount) }}</strong></span>
        <span>当前版本：row_version={{ rowVersion }}</span>
      </div>

      <el-alert
        v-if="model.mode === 'blocked'"
        type="warning"
        :closable="false"
        show-icon
        :title="model.blockReason"
        data-testid="payment-blocked-reason"
      />

      <template v-else>
        <el-alert
          v-if="model.mode === 'verify'"
          :type="model.lockAttempt && !attemptUnlocked ? 'warning' : 'error'"
          :closable="false"
          show-icon
          :title="model.notice"
          class="block-gap"
          data-testid="payment-verify-notice"
        />
        <p v-else class="mode-hint" data-testid="payment-create-hint">{{ model.notice }}</p>

        <el-alert
          v-if="showUnknownLockBanner && serverError instanceof ApiClientError"
          type="error"
          :closable="false"
          show-icon
          class="block-gap"
          data-testid="unknown-lock-409-banner"
          title="异 attempt 重付已被服务端拒绝（HTTP 409）"
          :description="unknownLockConflictText(serverError.message, form.attempt)"
        >
          <el-button size="small" type="danger" plain class="block-gap" data-testid="restore-attempt-btn" @click="resetToOriginalAttempt">
            恢复原流水 attempt={{ model.attempt }} 并核实
          </el-button>
        </el-alert>

        <el-form label-position="top">
          <el-row :gutter="12">
            <el-col :xs="24" :sm="12">
              <el-form-item label="尝试流水号（attempt）" :error="fieldErr('attempt')" required>
                <div class="inline-row">
                  <el-input v-model="form.attempt" :readonly="attemptLocked" :class="{ locked: attemptLocked }" data-testid="payment-attempt-input" />
                  <el-button
                    v-if="model.lockAttempt"
                    size="small"
                    :type="attemptUnlocked ? 'warning' : 'default'"
                    plain
                    data-testid="toggle-attempt-lock-btn"
                    @click="attemptUnlocked = !attemptUnlocked"
                  >
                    {{ attemptUnlocked ? '恢复锁定' : '解锁改号' }}
                  </el-button>
                </div>
                <div class="tip" :class="{ warn: model.lockAttempt }">
                  {{ model.lockAttempt ? (attemptUnlocked ? '已解锁：改用新 attempt 提交将触发服务端 409 防重付拒绝。' : `已锁定为未决尝试原流水号 ${model.attempt}。`) : `本次新尝试序号 ${form.attempt}` }}
                </div>
              </el-form-item>
            </el-col>
            <el-col :xs="24" :sm="12">
              <el-form-item label="核查结果（result）" :error="fieldErr('result')" required>
                <el-select v-model="form.result" data-testid="payment-result-select">
                  <el-option
                    v-for="opt in model.resultOptions"
                    :key="opt"
                    :label="finS2StatusLabel('payment_result', opt)"
                    :value="opt"
                  />
                </el-select>
                <div class="tip">提交值须为契约枚举 success / unknown / failed。</div>
              </el-form-item>
            </el-col>
          </el-row>

          <el-row :gutter="12">
            <el-col :xs="24" :sm="12">
              <el-form-item label="退款金额（amount）" :error="fieldErr('amount')" required>
                <el-input v-model="form.amount" data-testid="payment-amount-input" />
              </el-form-item>
            </el-col>
            <el-col :xs="24" :sm="12">
              <el-form-item label="付款账户（account_id）" :error="fieldErr('account_id') || (form.account_id && !isUuid(form.account_id.trim()) ? missingByField.account_id : '')" required>
                <div class="inline-row">
                  <el-input v-model="form.account_id" placeholder="银行账户 UUID" data-testid="payment-account-input" />
                  <el-select v-if="accounts.length" v-model="accountSelectVal" filterable placeholder="选择账户" style="width: 170px" data-testid="payment-account-select">
                    <el-option
                      v-for="a in accounts"
                      :key="String(a.id)"
                      :label="`${a.code || ''} ${a.institution || ''}`.trim()"
                      :value="String(a.id)"
                    />
                  </el-select>
                </div>
                <div class="tip">须与退款认领主体一致且在启用状态（服务端 422 复核）。</div>
              </el-form-item>
            </el-col>
          </el-row>

          <el-form-item label="付款流水标识（reference，确认未付时可替代凭据）" :error="fieldErr('reference')">
            <el-input v-model="form.reference" placeholder="银行回单流水号 / 交易参考号" data-testid="payment-reference-input" />
          </el-form-item>

          <template v-if="form.result === 'success'">
            <el-row :gutter="12">
              <el-col :xs="24" :sm="12">
                <el-form-item label="实际支付时间（paid_at）" :error="fieldErr('paid_at') || missingByField.paid_at" required>
                  <div class="inline-row">
                    <el-input v-model="form.paid_at" placeholder="如 2026-12-26 14:30:00" data-testid="payment-paid-at-input" />
                    <el-button size="small" data-testid="payment-fill-now-btn" @click="fillNow">当前时间</el-button>
                  </div>
                  <div class="tip">{{ paidAtPreview || '留空提交服务端将返回 422 06_011_PAYMENT_PROOF（请补齐后再提交）' }}</div>
                </el-form-item>
              </el-col>
              <el-col :xs="24" :sm="12">
                <el-form-item label="付款凭据（proof_id）" :error="fieldErr('proof_id') || missingByField.proof_id" required>
                  <el-input v-model="form.proof_id" placeholder="本人已就绪凭据 UUID（无附件上传入口）" data-testid="payment-proof-input" />
                </el-form-item>
              </el-col>
            </el-row>
            <el-form-item label="开放记账期间（period_id）" :error="fieldErr('period_id') || missingByField.period_id" required>
              <div class="inline-row">
                <el-input v-model="form.period_id" placeholder="开放期间 UUID" data-testid="payment-period-input" />
                <el-select v-if="openPeriods.length" v-model="periodSelectVal" filterable placeholder="选择开放期间" style="width: 260px" data-testid="payment-period-select">
                  <el-option
                    v-for="p in openPeriods"
                    :key="String(p.id)"
                    :label="`${String(p.starts_on).slice(0, 10)} ~ ${String(p.ends_on).slice(0, 10)}（主体 ${String(p.entity_id || '').slice(0, 8)}）`"
                    :value="String(p.id)"
                  />
                </el-select>
                <el-button size="small" data-testid="payment-match-period-btn" @click="matchOpenPeriod">按支付日匹配</el-button>
              </div>
            </el-form-item>
          </template>

          <el-alert
            v-if="missingChecks.length"
            type="warning"
            :closable="false"
            show-icon
            class="block-gap"
            title="缺少要素提示（以下字段未填齐；点击提交将交由真实 API 校验并返回 422 字段级错误）"
            data-testid="payment-missing-hints"
          >
            <ul class="missing-list">
              <li v-for="m in missingChecks" :key="m.field">{{ m.field }}：{{ m.message }}</li>
            </ul>
          </el-alert>
        </el-form>
      </template>

      <FinErrorAlert
        :error="serverError"
        title="付款登记返回"
        @clear="serverError = null"
        @refresh="emit('done')"
      />
    </template>

    <template #footer>
      <el-button @click="visible = false">关闭</el-button>
      <el-button
        v-if="model.mode !== 'blocked'"
        type="primary"
        :loading="submitting"
        :disabled="model.mode === 'verify' && attemptLocked ? false : draftCheck.hasBlockingError"
        data-testid="payment-submit-btn"
        @click="submit"
      >
        {{ model.mode === 'verify' ? '提交同流水核实结果' : '登记本次付款结果' }}
      </el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.refund-brief {
  display: flex;
  flex-wrap: wrap;
  gap: 14px;
  align-items: center;
  padding: 10px 12px;
  background: #f5f7fa;
  border-radius: 4px;
  margin-bottom: 12px;
  font-size: 13px;
}
.mode-hint {
  font-size: 13px;
  color: #606266;
}
.block-gap {
  margin: 10px 0;
}
.inline-row {
  display: flex;
  width: 100%;
  gap: 8px;
  align-items: center;
}
.tip {
  font-size: 12px;
  color: #909399;
  line-height: 1.5;
  margin-top: 4px;
}
.tip.warn {
  color: #b45309;
}
.locked :deep(input) {
  background: #fdf6ec;
  color: #b45309;
  font-weight: 600;
}
.missing-list {
  margin: 4px 0 0;
  padding-left: 18px;
  font-size: 12px;
}
</style>
