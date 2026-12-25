<script setup lang="ts">
import { computed } from 'vue'
import RecordField from './RecordField.vue'
import { asRow, scrubSecretFields } from '@/lib/b2Types'

const props = defineProps<{ value: unknown }>()
const entries = computed(() => Object.entries(scrubSecretFields(asRow(props.value)) as Record<string, unknown>))
</script>

<template>
  <el-descriptions v-if="entries.length" :column="1" size="small" border>
    <el-descriptions-item v-for="[k, v] in entries" :key="k" :label="k">
      <RecordField :field="k" :value="v" />
    </el-descriptions-item>
  </el-descriptions>
  <span v-else class="muted">—</span>
</template>
