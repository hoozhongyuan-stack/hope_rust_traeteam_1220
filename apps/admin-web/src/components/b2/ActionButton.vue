<script setup lang="ts">
import { computed } from 'vue'
import { useSessionStore } from '@/stores/session'
import { useB2Context } from '@/composables/b2Context'
import { decideAction } from '@/lib/b2Permissions'

const props = withDefaults(
  defineProps<{
    ruleId: string
    label?: string
    type?: 'primary' | 'success' | 'warning' | 'danger' | 'info' | ''
    plain?: boolean
    size?: 'large' | 'default' | 'small'
    link?: boolean
    danger?: boolean
    loading?: boolean
    /** 业务前置状态不满足时禁用并展示原因（仍会按权限隐藏无权限按钮） */
    disabledReason?: string
    /** 契约未挂载等恒禁用场景 */
    contractReason?: string
    testId?: string
  }>(),
  {
    label: '',
    type: 'primary',
    plain: false,
    size: 'small',
    link: false,
    danger: false,
    loading: false,
    disabledReason: '',
    contractReason: '',
    testId: '',
  },
)

const emit = defineEmits<{ click: [MouseEvent] }>()
const session = useSessionStore()
const ctx = useB2Context()

const decision = computed(() => decideAction(session.me, props.ruleId, ctx.deniedRules))

// 无权限（no-permission/denied）隐藏；契约缺口/状态前置禁用但保留可见原因
const visible = computed(() => {
  if (!decision.value.allowed) {
    return decision.value.mode === 'contract-gap' || Boolean(props.contractReason)
  }
  return true
})

const disabled = computed(() =>
  Boolean(props.contractReason || props.disabledReason) || decision.value.mode === 'contract-gap' || !decision.value.allowed || props.loading,
)

const tip = computed(() => {
  if (props.contractReason) return props.contractReason
  if (props.disabledReason) return props.disabledReason
  if (decision.value.mode === 'contract-gap') return decision.value.reason
  if (!decision.value.allowed) return decision.value.reason
  if (decision.value.mode === 'proxy') return `${decision.value.reason}（目录缺口 ${decision.value.gapCode || ''}）`
  return decision.value.reason
})

function onClick(ev?: MouseEvent) {
  if (disabled.value) return
  emit('click', (ev || new MouseEvent('click')) as MouseEvent)
}
</script>

<template>
  <el-tooltip v-if="visible" :content="tip" placement="top" :disabled="!tip" effect="dark">
    <span style="display: inline-flex">
      <el-button
        :type="danger ? 'danger' : type || 'primary'"
        :plain="plain"
        :size="size"
        :link="link"
        :disabled="disabled"
        :loading="loading"
        :data-test="testId || `action-${ruleId}`"
        @click="onClick"
      >
        <slot>{{ label || '操作' }}</slot>
      </el-button>
    </span>
  </el-tooltip>
</template>
