<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { ApiClientError } from '@/lib/http'
import { confirmDiscardIfDirty } from '@/lib/dialogs'
import { finApi, findManyFinRecords, getFinRecord, type FinRow } from '@/lib/apiFinance'
import { IdempotencySession, isOriginalPositiveAllocation, strOrEmpty, validateReverseDraft } from '@/lib/financeRules'
import { cmpDecimal, subDecimal, sumDecimals } from '@/lib/decimal'
import FinErrorAlert from './FinErrorAlert.vue'
import FinConflictCard from './FinConflictCard.vue'
import FinApprovalField from './FinApprovalField.vue'

const props = defineProps<{
  modelValue: boolean
  allocation: FinRow | null
}>()

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  done: []
}>()

const open = computed({ get: () => props.modelValue, set: (v) => emit('update:modelValue', v) })
const form = reactive({ amount: '', period_id: '', approval_id: '', reason: '' })

const openPeriods = ref<FinRow[]>([])
const origAmount = ref('0')
const alreadyReversed = ref('0')
const maxReversible = computed(() => subDecimal(origAmount.value, alreadyReversed.value))
const allocRowVersion = ref(1)
const detailLoading = ref(false)
const loadError = ref<unknown | null>(null)
const errObj = ref<unknown | null>(null)
const formError = ref('')
const submitting = ref(false)
const idem = new IdempotencySession()
const conflictVisible = ref(false)
const conflictRows = ref<{ local: Array<{ label: string; value: string }>; server: Array<{ label: string; value: string }> }>({ local: [], server: [] })

const canReverseRow = computed(() => (props.allocation ? isOriginalPositiveAllocation(props.allocation) : false))

watch(
  () => props.modelValue,
  async (v) => {
    if (!v || !props.allocation) return
    idem.rotate()
    errObj.value = null
    formError.value = ''
    conflictVisible.value = false
    form.amount = ''
    form.period_id = ''
    form.approval_id = ''
    form.reason = ''
    await loadContext()
  },
)

async function loadContext() {
  if (!props.allocation?.id) return
  detailLoading.value = true
  loadError.value = null
  try {
    const fresh = await getFinRecord('fin_allocation', strOrEmpty(props.allocation.id))
    origAmount.value = strOrEmpty(fresh.amount) || '0'
    allocRowVersion.value = Number(fresh.row_version) || 1
    const claimId = strOrEmpty(fresh.claim_id)
    const arId = strOrEmpty(fresh.ar_id)
    // fin_allocation 列表投影（query.rs list_cols）不含 original_id，须取详情（077）才能精确累计已冲回额
    const negRows = await findManyFinRecords('fin_allocation', { claim_id: claimId, ar_id: arId }, { maxItems: 200, hydrateDetails: true })
    const reversedAbs: string[] = []
    for (const r of negRows.items) {
      if (strOrEmpty(r.original_id) === strOrEmpty(fresh.id)) {
        const neg = strOrEmpty(r.amount)
        if (cmpDecimal(neg, '0') < 0) reversedAbs.push(subDecimal('0', neg))
      }
    }
    alreadyReversed.value = reversedAbs.length ? sumDecimals(reversedAbs) : '0.00'
    if (cmpDecimal(maxReversible.value, '0') > 0) form.amount = maxReversible.value
    // fin_period 列表投影不含 starts_on/ends_on，须取详情（065）展示起止日期
    const periods = await findManyFinRecords('fin_period', { status: 'open' }, { maxItems: 100, hydrateDetails: true })
    openPeriods.value = periods.items
    if (periods.items.length === 1) form.period_id = strOrEmpty(periods.items[0].id)
  } catch (err) {
    loadError.value = err
  } finally {
    detailLoading.value = false
  }
}

const binding = computed(() => ({
  resource: 'fin_allocation',
  action: 'reverse',
  object_id: strOrEmpty(props.allocation?.id),
  source_version: allocRowVersion.value,
}))

const blockReason = computed(() => {
  if (!canReverseRow.value) return '仅原正向核销单可发起反核销（反核销冲回单不可再次冲回）'
  if (cmpDecimal(maxReversible.value, '0') <= 0 && !detailLoading.value) return '该正向核销已全额冲回，无剩余可冲额度（累计冲回已达原核销金额）'
  return ''
})

watch(form, () => {
  if (formError.value) formError.value = ''
}, { deep: true })

async function submit() {
  formError.value = ''
  errObj.value = null
  if (blockReason.value) {
    formError.value = blockReason.value
    return
  }
  const v = validateReverseDraft(form, { origAmount: origAmount.value, alreadyReversed: alreadyReversed.value })
  if (!v.ok || !v.body) {
    formError.value = Object.values(v.errors)[0] || '表单校验未通过'
    return
  }
  if (!props.allocation?.id) return
  submitting.value = true
  try {
    await finApi.reverseAllocation(String(props.allocation.id), v.body, allocRowVersion.value, idem.key)
    ElMessage.success('已记录反核销财务事实，提成差额待业绩提成模块按原时序规则重算')
    open.value = false
    emit('done')
  } catch (err) {
    errObj.value = err
    idem.noteOutcome(err)
    if (err instanceof ApiClientError && err.status === 412) {
      conflictVisible.value = true
      conflictRows.value = {
        local: [
          { label: '原单 If-Match 版本', value: String(allocRowVersion.value) },
          { label: '本次拟冲回金额', value: form.amount || '—' },
          { label: '本地记录累计已冲回', value: alreadyReversed.value },
          { label: '本地计算最大可冲', value: maxReversible.value },
        ],
        server: [],
      }
      try {
        const fresh = await getFinRecord('fin_allocation', String(props.allocation.id))
        conflictRows.value.server = [
          { label: '服务端最新 row_version', value: String(fresh.row_version) },
          { label: '服务端原单金额', value: strOrEmpty(fresh.amount) },
        ]
      } catch {
        // 忽略
      }
    }
  } finally {
    submitting.value = false
  }
}

async function handleBeforeClose(done: () => void) {
  if (submitting.value) return
  if (await confirmDiscardIfDirty(Boolean(form.reason || form.approval_id))) done()
}

async function requestClose() {
  if (await confirmDiscardIfDirty(Boolean(form.reason || form.approval_id))) open.value = false
}
</script>

<template>
  <el-dialog v-model="open" title="反核销（API-06-009）" width="680px" :close-on-click-modal="false" :before-close="handleBeforeClose" data-testid="reverse-dialog">
    <el-alert type="info" :closable="false" show-icon title="本次操作是财务冲正，不代表发生银行退款，不生成实际退款记录" description="原应收未收将增加对应冲回额、恢复原认领可用资金；跨期反核销计入当前开放期，不改历史已关期间凭证。" class="mb10" />
    <el-alert v-if="loadError" type="error" title="加载原核销单或冲回记录失败" :description="String(loadError)" :closable="false" show-icon class="mb10" />

    <el-descriptions v-if="allocation" :column="2" border size="small" class="mb10">
      <el-descriptions-item label="原核销单号">{{ strOrEmpty(allocation.allocation_no) }}</el-descriptions-item>
      <el-descriptions-item label="原正向金额">{{ origAmount }} · 已反冲 {{ alreadyReversed }}</el-descriptions-item>
      <el-descriptions-item label="最大可冲金额"><strong class="mono">{{ maxReversible }}</strong></el-descriptions-item>
      <el-descriptions-item label="If-Match 版本">{{ allocRowVersion }}</el-descriptions-item>
    </el-descriptions>

    <el-alert v-if="blockReason" type="warning" :title="blockReason" :closable="false" show-icon class="mb10" />

    <el-form label-position="top" @submit.prevent>
      <el-form-item label="拟冲回正金额（amount，>0）" required>
        <el-input v-model="form.amount" :disabled="Boolean(blockReason)" placeholder="输入正金额文本，不超过最大可冲额" />
        <span class="tip">最大可冲额 = 原正向金额（{{ origAmount }}）− 已累计反冲绝对额（{{ alreadyReversed }}）= {{ maxReversible }}</span>
      </el-form-item>
      <el-form-item label="入账开放期间（period_id，跨期反核销入当期开放期）" required>
        <el-select v-model="form.period_id" filterable :disabled="Boolean(blockReason)" placeholder="选择当前开放期间（须同主体）" style="width: 100%">
          <el-option v-for="p in openPeriods" :key="strOrEmpty(p.id)" :label="p.starts_on && p.ends_on ? `${strOrEmpty(p.starts_on)} ～ ${strOrEmpty(p.ends_on)}` : `开放期间 ${strOrEmpty(p.id).slice(0, 8)}…`" :value="strOrEmpty(p.id)" />
        </el-select>
      </el-form-item>
      <FinApprovalField v-model="form.approval_id" :binding="binding" extra-tip="反核销审批单须已批准且复核人非本人" :error="formError.includes('审批') ? formError : undefined" />
      <el-form-item label="冲回原因（reason，必填 ≤500 字）" required>
        <el-input v-model="form.reason" type="textarea" :rows="2" maxlength="500" show-word-limit :disabled="Boolean(blockReason)" placeholder="填写冲回原因与依据" />
      </el-form-item>

      <el-alert type="info" :closable="false" title="影响预览" description="原应收未收将增加对应冲回额、恢复原认领可用资金；本次操作是财务冲正，不代表发生银行退款，不生成实际退款记录。" class="mb6" />
      <p class="grey-note">原提成方案差额将在业绩提成模块启用后按其原时序规则重算（本批不直接修改提成台账）</p>

      <FinErrorAlert :error="errObj" title="反核销" @retry="submit" @refresh="loadContext" @clear="errObj = null" />
      <el-alert v-if="formError" type="error" :title="formError" :closable="false" show-icon class="mt8" />
      <FinConflictCard
        :visible="conflictVisible"
        :local-rows="conflictRows.local"
        :server-rows="conflictRows.server"
        @reload="loadContext().then(() => (conflictVisible = false))"
        @keep-local="loadContext().then(() => { conflictVisible = false; ElMessage.info('已刷新基线版本，请核对后手动重试') })"
      />
    </el-form>
    <template #footer>
      <el-button @click="requestClose">取消</el-button>
      <el-button type="primary" :loading="submitting" :disabled="Boolean(blockReason) || detailLoading" data-testid="reverse-submit" @click="submit">确认反核销</el-button>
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
.mt8 {
  margin-top: 8px;
}
.tip {
  display: block;
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin-top: 4px;
}
.grey-note {
  color: var(--el-text-color-secondary);
  font-size: 12px;
}
.mono {
  font-family: var(--hope-font-mono, monospace);
}
</style>
