<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { listOrgEmployeesForPicker, type OrgEmployeeOption } from '@/lib/apiWorkflow'
import { isUuid } from '@/lib/workflowRules'

const props = withDefaults(defineProps<{
  modelValue: string
  excludeIds?: string[]
  placeholder?: string
  multiple?: boolean
}>(), {
  excludeIds: () => [],
  placeholder: '选择员工或直接输入员工 UUID（org_employee.id）',
  multiple: false,
})

const emit = defineEmits<{
  'update:modelValue': [val: string]
}>()

const loading = ref(false)
const directoryAvailable = ref(false)
const manualMode = ref(false)
const employees = ref<OrgEmployeeOption[]>([])
const manualText = ref(props.modelValue || '')

const filteredEmployees = computed(() => {
  const ex = new Set(props.excludeIds || [])
  return employees.value.filter((e) => !ex.has(e.id))
})

onMounted(async () => {
  loading.value = true
  try {
    employees.value = await listOrgEmployeesForPicker(100)
    directoryAvailable.value = employees.value.length > 0
  } catch {
    // 员工目录 api.09.059 未授权时静默降级为 UUID 输入，不弹错误横幅打断审批办理
    directoryAvailable.value = false
    manualMode.value = true
  } finally {
    loading.value = false
  }
  if (!manualMode.value && props.modelValue && !filteredEmployees.value.some((e) => e.id === props.modelValue)) {
    manualMode.value = true
    manualText.value = props.modelValue
  }
})

function onSelect(val: string) {
  emit('update:modelValue', val || '')
}

function onManualInput(val: string) {
  manualText.value = val.trim()
  emit('update:modelValue', manualText.value)
}

function toggleMode() {
  if (manualMode.value && directoryAvailable.value) {
    manualMode.value = false
    onSelect(manualText.value)
  } else {
    manualMode.value = true
    manualText.value = props.modelValue || ''
  }
}
</script>

<template>
  <div class="emp-select" data-test="employee-select">
    <template v-if="!manualMode && directoryAvailable">
      <el-select :model-value="modelValue" filterable clearable :loading="loading" :placeholder="placeholder" style="width: 100%" @update:model-value="onSelect">
        <el-option v-for="e in filteredEmployees" :key="e.id" :label="`${e.name}（${e.staffNo}）`" :value="e.id">
          <div class="emp-opt">
            <span>{{ e.name }} <small>{{ e.staffNo }}</small></span>
            <small class="uuid">{{ e.id.slice(0, 8) }}…</small>
          </div>
        </el-option>
      </el-select>
      <div class="emp-tip">
        <el-link type="primary" :underline="false" @click="toggleMode">改用手动输入员工 UUID</el-link>
        <span v-if="modelValue && !isUuid(modelValue)" class="err">UUID 格式不正确</span>
      </div>
    </template>
    <template v-else>
      <el-input :model-value="manualText" placeholder="请输入目标员工 UUID（org_employee.id）" clearable @update:model-value="onManualInput" />
      <div class="emp-tip">
        <el-link v-if="directoryAvailable" type="primary" :underline="false" @click="toggleMode">改用员工下拉选择</el-link>
        <span v-else>员工目录接口（api.09.059）当前未授权，支持直接输入员工 UUID；服务端仍会校验在职与回避关系</span>
        <span v-if="manualText && !isUuid(manualText)" class="err">UUID 格式不正确</span>
      </div>
    </template>
  </div>
</template>

<style scoped>
.emp-select { width: 100%; }
.emp-opt { display: flex; justify-content: space-between; align-items: center; gap: 12px; }
.emp-opt small { color: var(--el-text-color-secondary); }
.uuid { font-family: ui-monospace, monospace; }
.emp-tip { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; font-size: 12px; color: var(--el-text-color-secondary); margin-top: 4px; line-height: 1.4; }
.err { color: var(--el-color-danger); }
</style>
