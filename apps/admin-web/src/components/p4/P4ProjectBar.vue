<script setup lang="ts">
import { computed } from 'vue'
import { str, type Row } from '@/lib/b2Types'
import { pmTone, projectLabel, pmText } from '@/lib/projectLogic'

const props = withDefaults(
  defineProps<{
    projects: Row[]
    projectId: string
    project: Row | null
    loading?: boolean
    canList: boolean
    canRead: boolean
    projectError?: string
  }>(),
  { loading: false, projectError: '' },
)

const emit = defineEmits<{ 'update:projectId': [value: string]; refresh: [] }>()

const selectValue = computed({
  get: () => props.projectId,
  set: (v: string) => emit('update:projectId', v),
})

function optionLabel(p: Row): string {
  return `${str(p, 'project_no') || String(p.id).slice(0, 8)} · ${pmText(p.name)}（${projectLabel(p.status)}）`
}
</script>

<template>
  <el-card shadow="never" class="p4-project-bar" style="margin-bottom: 12px" data-test="p4-project-bar">
    <div class="p4-project-bar-row">
      <div class="p4-project-picker">
        <span class="muted" style="font-size: 12px">当前项目</span>
        <el-select
          v-if="canList"
          v-model="selectValue"
          filterable
          allow-create
          default-first-option
          placeholder="选择或输入项目 UUID"
          data-test="p4-project-select"
          style="width: 100%; min-width: 260px"
          :loading="loading"
        >
          <el-option v-for="p in projects" :key="String(p.id)" :label="optionLabel(p)" :value="String(p.id)" />
          <el-option v-if="projectId && !projects.some((p) => String(p.id) === projectId)" :label="`手动项目 ${projectId}`" :value="projectId" />
        </el-select>
        <el-input
          v-else
          v-model="selectValue"
          class="mono"
          placeholder="请输入项目 UUID（当前账号无项目列表权限 API-04-059）"
          data-test="p4-project-input"
        />
      </div>
      <el-button :loading="loading" data-test="p4-project-refresh" @click="emit('refresh')">刷新项目</el-button>
    </div>

    <el-alert
      v-if="projectError"
      type="warning"
      :closable="false"
      show-icon
      :title="projectError"
      style="margin-top: 10px"
      data-test="p4-project-error"
    />

    <div v-if="project" class="p4-project-summary" data-test="p4-project-summary">
      <div class="p4-project-title">
        <strong data-test="p4-project-no">{{ pmText(project.project_no) }}</strong>
        <span data-test="p4-project-name">{{ pmText(project.name) }}</span>
        <el-tag size="small" :type="pmTone(project.status)" data-test="p4-project-status">{{ projectLabel(project.status) }}</el-tag>
        <el-tag size="small" type="info" effect="plain" data-test="p4-project-rv">row_version v{{ pmText(project.row_version) }}</el-tag>
      </div>
      <div class="p4-project-meta">
        <span>计划：{{ pmText(project.plan_start) }} ~ {{ pmText(project.plan_end) }}</span>
        <span>主合同：<span class="mono" data-test="p4-project-contract">{{ pmText(project.contract_id) }}</span></span>
        <span>项目经理：<span class="mono">{{ pmText(project.manager_id) }}</span></span>
        <span v-if="project.early_approval_id">提前开工批准：<span class="mono" data-test="p4-project-early">{{ pmText(project.early_approval_id) }}</span></span>
        <span v-if="!canRead">（仅列表投影，详情读取需 API-04-077）</span>
      </div>
    </div>
    <div v-else class="muted" style="margin-top: 8px; font-size: 13px" data-test="p4-project-empty">
      尚未选择项目：请从项目列表选择，或在 URL 携带 <span class="mono">?project_id=&lt;UUID&gt;</span>。
    </div>
  </el-card>
</template>

<style scoped>
.p4-project-bar-row {
  display: flex;
  gap: 10px;
  align-items: flex-end;
  flex-wrap: wrap;
}
.p4-project-picker {
  flex: 1;
  min-width: 260px;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.p4-project-summary {
  margin-top: 10px;
  padding-top: 10px;
  border-top: 1px dashed var(--el-border-color);
}
.p4-project-title {
  display: flex;
  gap: 8px;
  align-items: center;
  flex-wrap: wrap;
}
.p4-project-meta {
  display: flex;
  gap: 14px;
  flex-wrap: wrap;
  margin-top: 6px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
</style>
