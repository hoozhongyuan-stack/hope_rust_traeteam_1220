<script setup lang="ts">
import { PROJECT_DEFERRED_FEATURES, type DeferredFeature } from '@/lib/projectLogic'

withDefaults(
  defineProps<{
    features?: DeferredFeature[]
    title?: string
    testPrefix?: string
  }>(),
  { features: () => PROJECT_DEFERRED_FEATURES, title: '顺延与禁用能力说明（未挂载能力禁用并注明归属批次，不伪造入口）', testPrefix: 'p4-deferred' },
)
</script>

<template>
  <el-card shadow="never" style="margin-top: 12px" data-test="p4-deferred-card">
    <template #header><strong>{{ title }}</strong></template>
    <div class="b3-deferred-list">
      <div v-for="f in features" :key="f.key" class="b3-deferred-item" :data-test="`${testPrefix}-row-${f.key}`">
        <el-button size="small" disabled :data-test="`${testPrefix}-${f.key}`">{{ f.label }}（未挂载）</el-button>
        <span class="muted">{{ f.reason }}</span>
      </div>
    </div>
  </el-card>
</template>
