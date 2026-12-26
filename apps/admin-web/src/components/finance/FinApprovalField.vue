<script setup lang="ts">
import { computed } from 'vue'
import { isUuid } from '@/lib/financeRules'
import { ElMessage } from 'element-plus'

const props = withDefaults(
  defineProps<{
    modelValue: string
    binding: { resource: string; action: string; object_id: string; source_version: number | string }
    required?: boolean
    label?: string
    error?: string
    extraTip?: string
  }>(),
  { required: true, label: '审批单号（approval_id）', extraTip: '' },
)

const emit = defineEmits<{
  'update:modelValue': [value: string]
}>()

const value = computed({
  get: () => props.modelValue,
  set: (v: string) => emit('update:modelValue', v),
})

const bindingText = computed(() =>
  JSON.stringify(
    {
      resource: props.binding.resource,
      action: props.binding.action,
      object_id: props.binding.object_id,
      source_version: Number(props.binding.source_version) || props.binding.source_version,
    },
    null,
    2,
  ),
)

async function copyBinding() {
  try {
    await navigator.clipboard?.writeText(bindingText.value)
    ElMessage.success('审批绑定要素 JSON 已复制')
  } catch {
    ElMessage.info('请手动复制下方绑定要素')
  }
}
</script>

<template>
  <el-form-item :label="label" :required="required" :error="error" data-testid="fin-approval-field">
    <el-input v-model="value" placeholder="填写 wf_instance.id（UUID）" clearable class="mono-input" />
    <div class="tips">
      <p v-if="required">须满足：已通过（approved）、未消费、申请人=当前操作人、复核人非本人；绑定要素如下：</p>
      <p v-else>可选。填写时同样须满足已通过、未消费、申请人=当前操作人且绑定要素匹配：</p>
      <pre class="binding">{{ bindingText }}</pre>
      <div class="row">
        <el-button size="small" link type="primary" @click="copyBinding">复制绑定要素 JSON</el-button>
        <span v-if="modelValue && !isUuid(modelValue)" class="err">UUID 格式不正确</span>
      </div>
      <p v-if="extraTip" class="extra">{{ extraTip }}</p>
      <p class="note">说明：审批中心页面属于后续顺延批次，可通过已有审批接口或受控夹具生成审批实例 ID 后在此填入；服务端会独立强校验。</p>
    </div>
  </el-form-item>
</template>

<style scoped>
.tips {
  width: 100%;
  font-size: 12px;
  color: var(--el-text-color-secondary);
  line-height: 1.5;
}
.tips p {
  margin: 4px 0;
}
.binding {
  margin: 4px 0;
  padding: 6px 8px;
  background: var(--el-fill-color-light);
  border-radius: 4px;
  font-size: 12px;
  overflow-x: auto;
}
.row {
  display: flex;
  justify-content: space-between;
  align-items: center;
}
.err {
  color: var(--el-color-danger);
}
.extra {
  color: var(--el-color-warning-dark-2);
}
.mono-input :deep(input) {
  font-family: var(--hope-font-mono, monospace);
}
</style>
