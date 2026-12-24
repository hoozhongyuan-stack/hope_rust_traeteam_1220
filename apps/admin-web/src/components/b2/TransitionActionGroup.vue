<script setup lang="ts">
import { computed } from 'vue'
import ActionButton from './ActionButton.vue'
import { transitionsForRow, type TransitionOption } from '@/lib/b2Logic'
import type { Row } from '@/lib/b2Types'

const props = withDefaults(
  defineProps<{
    kind: string
    row: Row
    testPrefix?: string
  }>(),
  { testPrefix: 'trans' },
)

const emit = defineEmits<{ trigger: [opt: TransitionOption] }>()
const options = computed(() => transitionsForRow(props.kind, props.row))
</script>

<template>
  <div class="actions-row" style="gap: 4px">
    <template v-for="(opt, idx) in options" :key="`${opt.act}-${idx}`">
      <el-tooltip v-if="opt.disabledReason" :content="opt.disabledReason" placement="top" effect="dark">
        <span><el-button size="small" disabled>{{ opt.label }}</el-button></span>
      </el-tooltip>
      <ActionButton
        v-else
        :rule-id="opt.ruleId"
        :label="opt.label"
        :danger="opt.danger"
        :type="opt.danger ? 'danger' : 'primary'"
        plain
        :test-id="`${props.testPrefix}-${opt.act}`"
        @click="emit('trigger', opt)"
      />
    </template>
  </div>
</template>
