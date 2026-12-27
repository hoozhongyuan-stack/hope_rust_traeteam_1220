<script setup lang="ts">
import { computed, ref } from 'vue'
import { SM_CATALOG } from '@/lib/workflowCatalog'

const props = withDefaults(defineProps<{
  smIds: string[]
  currentState?: unknown
  title?: string
}>(), {
  title: '状态机流转基线',
})

const activeNames = ref<string[]>(props.smIds.slice(0, 1))
const groups = computed(() => SM_CATALOG.filter((g) => props.smIds.includes(g.id)))
</script>

<template>
  <el-card shadow="never" class="sm-panel" data-test="sm-panel">
    <template #header>
      <div class="sm-head">
        <span>{{ title }}（8 组状态机共 40 条边基线 · 当前组仅展示关联子集）</span>
        <span v-if="currentState !== undefined && currentState !== null && currentState !== ''" class="cur">
          当前状态：<el-tag size="small" type="primary" effect="plain">{{ currentState === true ? 'true' : currentState === false ? 'false' : currentState }}</el-tag>
        </span>
      </div>
    </template>
    <el-collapse v-model="activeNames">
      <el-collapse-item v-for="g in groups" :key="g.id" :name="g.id" :title="`${g.id} ${g.title} · ${g.tableField}（${g.edges.length} 条边，${g.persistent ? '持久状态' : '含派生判定'}）`">
        <el-table :data="g.edges" size="small" border>
          <el-table-column prop="code" label="边编号" width="132" />
          <el-table-column prop="name" label="动作名称" width="110" />
          <el-table-column label="流转（从 → 到）" min-width="170">
            <template #default="{ row }">
              <code>{{ row.from }}</code> → <code>{{ row.to }}</code>
              <el-tag v-if="currentState !== undefined && String(currentState) === row.from" size="small" type="warning" effect="dark" class="ml6">当前可行</el-tag>
            </template>
          </el-table-column>
          <el-table-column label="HTTP / 驱动方" min-width="210">
            <template #default="{ row }">
              <span>{{ row.apiNos.length ? row.apiNos.map((n: number) => `API-10-${String(n).padStart(3, '0')}`).join(' / ') : '内部派生/级联（无直接 HTTP 按钮）' }}</span>
            </template>
          </el-table-column>
          <el-table-column prop="actorHint" label="执行资格" min-width="160" />
        </el-table>
      </el-collapse-item>
    </el-collapse>
  </el-card>
</template>

<style scoped>
.sm-panel { margin-top: 14px; }
.sm-head { display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px; font-size: 13px; }
.cur { display: flex; align-items: center; gap: 4px; }
.ml6 { margin-left: 6px; }
</style>
