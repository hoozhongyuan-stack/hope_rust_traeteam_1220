<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { charLength } from '@/lib/knowledgeRules'
import KbErrorAlert from './KbErrorAlert.vue'

const props = withDefaults(defineProps<{
  modelValue: boolean
  error?: unknown
  title: string
  label?: string
  needReason?: boolean
  needConclusion?: boolean
  reasonMax?: number
  checkLabel?: string
  confirmLabel?: string
  danger?: boolean
  loading?: boolean
  impactNote?: string
  objectLabel?: string
}>(), {
  label: '操作原因（reason）',
  needReason: true,
  needConclusion: false,
  reasonMax: 500,
  checkLabel: undefined,
  confirmLabel: '确认提交',
  danger: false,
  loading: false,
  impactNote: undefined,
  objectLabel: undefined,
})

const emit = defineEmits<{
  'update:modelValue': [v: boolean]
  clearError: []
  confirm: [payload: { reason: string; conclusion: string }]
}>()

const reason = ref('')
const conclusion = ref('')
const checked = ref(false)
const attempted = ref(false)
const titleRef = ref<HTMLElement | null>(null)

watch(() => props.modelValue, async (open) => {
  if (!open) return
  reason.value = ''
  conclusion.value = ''
  checked.value = false
  attempted.value = false
  if (props.danger) {
    await nextTick()
    titleRef.value?.focus?.()
  }
})

const reasonLen = computed(() => charLength(reason.value.trim()))
const reasonInvalid = computed(() => {
  if (!props.needReason) return false
  return reasonLen.value < 1 || reasonLen.value > props.reasonMax
})
const conclusionInvalid = computed(() => props.needConclusion && (charLength(conclusion.value.trim()) < 1 || charLength(conclusion.value.trim()) > 1000))
const canSubmit = computed(() => !props.loading && !reasonInvalid.value && !conclusionInvalid.value && (!props.checkLabel || checked.value))

function close() {
  emit('update:modelValue', false)
}

function onConfirm() {
  attempted.value = true
  if (!canSubmit.value) return
  emit('confirm', { reason: reason.value.trim(), conclusion: conclusion.value.trim() })
}
</script>

<template>
  <el-dialog
    :model-value="modelValue"
    :title="title"
    width="520px"
    :teleported="false"
    :close-on-click-modal="false"
    class="kb-confirm-dialog"
    data-test="kb-confirm-dialog"
    :data-danger="danger ? 'true' : 'false'"
    @update:model-value="(v: boolean) => emit('update:modelValue', v)"
  >
    <div :ref="(el) => { titleRef = el as HTMLElement | null }" tabindex="-1" style="outline: none" data-test="kb-dialog-title-anchor">
      <p v-if="objectLabel" style="margin: 0 0 8px; font-size: 13px"><strong>操作对象：</strong>{{ objectLabel }}</p>
    </div>
    <el-alert
      v-if="impactNote"
      :type="danger ? 'warning' : 'info'"
      :closable="false"
      :title="impactNote"
      style="margin-bottom: 12px"
      data-test="kb-dialog-impact"
    />
    <div v-if="needReason !== false" style="margin-bottom: 12px">
      <div style="font-size: 13px; font-weight: 600; margin-bottom: 4px">{{ label }}（{{ reasonLen }}/{{ reasonMax }}）</div>
      <el-input
        v-model="reason"
        type="textarea"
        :rows="3"
        :maxlength="reasonMax + 50"
        :placeholder="`请填写${label}（1～${reasonMax} 字，必填）`"
        data-test="kb-reason-input"
      />
      <div v-if="attempted && reasonInvalid" style="color: var(--el-color-danger); font-size: 12px; margin-top: 4px" data-test="kb-reason-error">
        请填写 1～{{ reasonMax }} 字的原因，当前有效长度 {{ reasonLen }} 字。
      </div>
    </div>
    <div v-if="needConclusion" style="margin-bottom: 12px">
      <div style="font-size: 13px; font-weight: 600; margin-bottom: 4px">核实/复核结论 conclusion（{{ charLength(conclusion.trim()) }}/1000，必填）</div>
      <el-input
        v-model="conclusion"
        type="textarea"
        :rows="3"
        maxlength="1050"
        placeholder="请填写具体核实结论（1～1000 字），将写入后端 conclusion 字段"
        data-test="kb-conclusion-input"
      />
      <div v-if="attempted && conclusionInvalid" style="color: var(--el-color-danger); font-size: 12px; margin-top: 4px" data-test="kb-conclusion-error">
        请填写 1～1000 字的核实结论。
      </div>
    </div>
    <div v-if="checkLabel" style="margin-bottom: 8px">
      <el-checkbox v-model="checked" data-test="kb-check-impact">{{ checkLabel }}</el-checkbox>
    </div>
    <KbErrorAlert v-if="error" :error="error" style="margin-top: 8px" @close="emit('clearError')" @clear-hidden="close" />
    <template #footer>
      <el-button :disabled="loading" data-test="kb-confirm-cancel" @click="close">取消</el-button>
      <el-button
        :type="danger ? 'danger' : 'primary'"
        :disabled="!canSubmit"
        :loading="loading"
        data-test="kb-confirm-submit"
        @click="onConfirm"
      >{{ confirmLabel }}</el-button>
    </template>
  </el-dialog>
</template>
