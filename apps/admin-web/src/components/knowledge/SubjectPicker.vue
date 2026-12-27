<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { KB_DICT_SPECS } from '@/lib/knowledgeCatalog'
import { normalizeKbDictRows, type KbDictOption } from '@/lib/knowledgeRules'
import { listKbDictionary } from '@/lib/apiKnowledge'
import { useSessionStore } from '@/stores/session'

const props = withDefaults(defineProps<{
  modelValue: string
  kind: string
  placeholder?: string
}>(), {
  placeholder: undefined,
})

const emit = defineEmits<{
  'update:modelValue': [v: string]
  availability: [v: { available: boolean; reason: string }]
}>()

const session = useSessionStore()
const spec = computed(() => KB_DICT_SPECS[props.kind])
const hasPerm = computed(() => Boolean(spec.value) && session.can(spec.value.perm))

const loading = ref(false)
const loaded = ref(false)
const options = ref<KbDictOption[]>([])
const loadError = ref<unknown>(null)

const unavailableReason = computed(() => {
  if (!spec.value) return `未支持的主体类型 ${props.kind}，暂无可选主体`
  if (!hasPerm.value) return `当前账号无${spec.value.label}字典读取权限（${spec.value.perm}），暂无可选主体，无法提交策略`
  if (loadError.value) return `${spec.value.label}字典加载失败，暂无可选主体（请检查网络或服务端权限后重试）`
  if (loaded.value && !options.value.length) return `当前账号可访问范围内暂无可选的${spec.value.label}记录，无法提交策略`
  return ''
})

async function load() {
  loadError.value = null
  options.value = []
  if (!spec.value || !hasPerm.value) {
    loaded.value = false
    emit('availability', { available: false, reason: unavailableReason.value })
    return
  }
  loading.value = true
  try {
    const rows = await listKbDictionary(props.kind)
    options.value = normalizeKbDictRows(props.kind, rows)
  } catch (err) {
    loadError.value = err
    options.value = []
  } finally {
    loading.value = false
    loaded.value = true
  }
  emit('availability', { available: options.value.length > 0, reason: unavailableReason.value })
}

watch(() => props.kind, () => {
  emit('update:modelValue', '')
  void load()
})
onMounted(load)

defineExpose({ reload: load, options })
</script>

<template>
  <div class="subject-picker" data-test="subject-picker" :data-kind="kind">
    <el-select
      v-if="hasPerm"
      :model-value="modelValue"
      filterable
      clearable
      :loading="loading"
      :placeholder="placeholder || `从字典选择${spec?.label || '主体'}（不手输 UUID）`"
      style="width: 100%"
      data-test="subject-select"
      @update:model-value="(v: string | undefined) => emit('update:modelValue', v || '')"
    >
      <el-option v-for="o in options" :key="o.id" :label="o.label" :value="o.id" />
    </el-select>
    <p v-if="unavailableReason" style="margin: 4px 0 0; font-size: 12px; color: var(--el-color-warning-dark-2, #b88230)" data-test="subject-unavailable">
      {{ unavailableReason }}
    </p>
    <p style="margin: 4px 0 0; font-size: 12px; color: var(--el-text-color-secondary)">
      仅可从真实字典下拉选择（不向服务端传手输伪造 ID）；服务端仍逐对象校验主体存在与边界。
    </p>
  </div>
</template>
