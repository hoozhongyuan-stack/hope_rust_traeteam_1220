<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { ApiClientError } from '@/lib/http'
import { confirmDiscardIfDirty } from '@/lib/dialogs'
import { finApi, getFinRecord, type FinRow } from '@/lib/apiFinance'
import { IdempotencySession, nowLocalPickerText, strOrEmpty, validateDunningDraft } from '@/lib/financeRules'
import { cmpDecimal } from '@/lib/decimal'
import FinErrorAlert from './FinErrorAlert.vue'
import FinConflictCard from './FinConflictCard.vue'

const props = defineProps<{
  modelValue: boolean
  ar: FinRow | null
}>()

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  done: []
}>()

const open = computed({ get: () => props.modelValue, set: (v) => emit('update:modelValue', v) })
const form = reactive({
  contacted_at: '',
  note: '',
  promised_amount: '',
  promised_on: '',
  next_at: '',
})

const rowVersion = ref(1)
const errObj = ref<unknown | null>(null)
const formError = ref('')
const submitting = ref(false)
const idem = new IdempotencySession()
const conflictVisible = ref(false)
const conflictLoading = ref(false)
const conflictRows = ref<{ local: Array<{ label: string; value: string }>; server: Array<{ label: string; value: string }> }>({ local: [], server: [] })

const promiseExceedWarn = computed(() => {
  if (!form.promised_amount.trim() || !props.ar?.outstanding) return false
  const p = form.promised_amount.trim()
  if (!/^\d+(\.\d{1,2})?$/.test(p)) return false
  return cmpDecimal(p, strOrEmpty(props.ar.outstanding) || '0') > 0
})

watch(
  () => props.modelValue,
  async (v) => {
    if (!v || !props.ar) return
    idem.rotate()
    errObj.value = null
    formError.value = ''
    conflictVisible.value = false
    form.contacted_at = nowLocalPickerText()
    form.note = ''
    form.promised_amount = strOrEmpty(props.ar.outstanding)
    form.promised_on = ''
    form.next_at = ''
    rowVersion.value = Number(props.ar.row_version) || 1
    await refreshBaseline()
  },
)

async function refreshBaseline() {
  if (!props.ar?.id) return
  try {
    const fresh = await getFinRecord('fin_receivable', String(props.ar.id))
    rowVersion.value = Number(fresh.row_version) || rowVersion.value
  } catch {
    // 保留现有版本，提交由后端把关
  }
}

async function showConflict() {
  if (!props.ar?.id) return
  conflictVisible.value = true
  conflictLoading.value = true
  conflictRows.value = {
    local: [
      { label: '本地 If-Match 版本', value: String(rowVersion.value) },
      { label: '承诺金额', value: form.promised_amount || '—' },
      { label: '承诺付款日', value: form.promised_on || '—' },
      { label: '跟进纪要', value: form.note || '—' },
    ],
    server: [],
  }
  try {
    const fresh = await getFinRecord('fin_receivable', String(props.ar.id))
    conflictRows.value.server = [
      { label: '最新 row_version', value: String(fresh.row_version) },
      { label: '最新状态 status', value: strOrEmpty(fresh.status) },
      { label: '最新未收 outstanding', value: strOrEmpty(fresh.outstanding) },
      { label: '最新到期日 due_on', value: strOrEmpty(fresh.due_on) },
    ]
  } finally {
    conflictLoading.value = false
  }
}

async function reloadDiscard() {
  await refreshBaseline()
  if (props.ar) form.promised_amount = strOrEmpty(props.ar.outstanding)
  conflictVisible.value = false
}

async function keepAndRebase() {
  await refreshBaseline()
  conflictVisible.value = false
  ElMessage.info('已刷新 If-Match 至最新应收版本，请核对最新未收金额后手动再次提交')
}

async function submit() {
  formError.value = ''
  errObj.value = null
  const v = validateDunningDraft(form)
  if (!v.ok || !v.body) {
    formError.value = Object.values(v.errors)[0] || '表单校验未通过'
    return
  }
  if (!props.ar?.id) return
  submitting.value = true
  try {
    // 严格五字段：绝不传 channel/method/contact_id
    await finApi.createDunning(String(props.ar.id), v.body, rowVersion.value, idem.key)
    ElMessage.success('催收跟进已记录，下次跟进提醒已生成')
    open.value = false
    emit('done')
  } catch (err) {
    errObj.value = err
    idem.noteOutcome(err)
    if (err instanceof ApiClientError && err.status === 412) await showConflict()
  } finally {
    submitting.value = false
  }
}

async function requestClose() {
  if (submitting.value) return
  if (await confirmDiscardIfDirty(Boolean(form.note || form.promised_on))) open.value = false
}
async function handleBeforeClose(done: () => void) {
  if (submitting.value) return
  if (await confirmDiscardIfDirty(Boolean(form.note || form.promised_on))) done()
}
</script>

<template>
  <el-dialog v-model="open" title="登记催收承诺（API-06-004）" width="640px" :close-on-click-modal="false" :before-close="handleBeforeClose" data-testid="dunning-dialog">
    <el-alert
      type="info"
      :closable="false"
      show-icon
      title="承诺日期仅用于跟进提醒，不改变原合同/应收到期日与逾期计算"
      description="催收承诺和跟进只产生内部记录与内部提醒，不自动向客户发送短信/邮件/企微消息。"
      class="mb10"
    />
    <div v-if="ar" class="ar-line">应收单号 <strong class="mono">{{ strOrEmpty(ar.ar_no) }}</strong> · 未收 <strong class="mono">{{ strOrEmpty(ar.outstanding) }}</strong> · 当前到期日 <strong>{{ strOrEmpty(ar.due_on) }}</strong> · If-Match 版本 <strong>{{ rowVersion }}</strong></div>
    <el-form label-position="top" @submit.prevent>
      <el-form-item label="联系时间（contacted_at，必填）" required>
        <el-date-picker v-model="form.contacted_at" type="datetime" value-format="YYYY-MM-DD HH:mm:ss" style="width: 100%" placeholder="选择联系时间" />
      </el-form-item>
      <el-form-item label="跟进纪要（note，必填 1～2000 字）" required>
        <el-input v-model="form.note" type="textarea" :rows="3" maxlength="2000" show-word-limit placeholder="记录沟通情况与承诺要点" />
      </el-form-item>
      <el-row :gutter="12">
        <el-col :span="8">
          <el-form-item label="承诺金额（选填，正数）">
            <el-input v-model="form.promised_amount" placeholder="如 5000.00" />
          </el-form-item>
        </el-col>
        <el-col :span="8">
          <el-form-item label="承诺付款日（选填 YYYY-MM-DD）">
            <el-date-picker v-model="form.promised_on" type="date" value-format="YYYY-MM-DD" style="width: 100%" />
          </el-form-item>
        </el-col>
        <el-col :span="8">
          <el-form-item label="下次跟进（选填）">
            <el-date-picker v-model="form.next_at" type="datetime" value-format="YYYY-MM-DD HH:mm:ss" style="width: 100%" />
          </el-form-item>
        </el-col>
      </el-row>
      <p v-if="promiseExceedWarn" class="warn">提示：承诺金额高于当前未收余额（{{ strOrEmpty(ar?.outstanding) }}），请确认是否包含其他费用。</p>

      <FinErrorAlert :error="errObj" title="登记催收" @refresh="showConflict" @retry="submit" @clear="errObj = null" />
      <el-alert v-if="formError" type="error" :title="formError" :closable="false" show-icon class="mt8" />
      <FinConflictCard :visible="conflictVisible" :local-rows="conflictRows.local" :server-rows="conflictRows.server" :loading="conflictLoading" @reload="reloadDiscard" @keep-local="keepAndRebase" />
    </el-form>
    <template #footer>
      <el-button @click="requestClose">取消</el-button>
      <el-button type="primary" :loading="submitting" data-testid="dunning-submit" @click="submit">保存催收记录</el-button>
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
.ar-line {
  font-size: 12px;
  margin-bottom: 10px;
  color: var(--el-text-color-regular);
}
.mono {
  font-family: var(--hope-font-mono, monospace);
}
.warn {
  color: var(--el-color-warning-dark-2);
  font-size: 12px;
}
</style>
