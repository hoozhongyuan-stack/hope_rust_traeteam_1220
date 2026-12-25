<script setup lang="ts">
import { computed } from 'vue'
import MaskedText from '@/components/MaskedText.vue'
import { formatFieldText, isSecretKey, maskSensitiveByDefault } from '@/lib/b2Types'
import { isMaskedValue } from '@/lib/mask'

const props = withDefaults(
  defineProps<{
    value: unknown
    field?: string
    sensitiveChannel?: boolean
  }>(),
  { sensitiveChannel: false },
)

const safeValue = computed(() => maskSensitiveByDefault(props.field || '', props.value, props.sensitiveChannel))
const text = computed(() => formatFieldText(props.field || '', safeValue.value))
const isSecret = computed(() => Boolean(props.field && isSecretKey(props.field)))
</script>

<template>
  <span v-if="isSecret" class="muted" title="凭据摘要/令牌类字段不在界面展示">[已隐藏凭据字段]</span>
  <MaskedText v-else-if="safeValue === undefined || isMaskedValue(safeValue)" :value="safeValue" :label="field || '字段'" />
  <span v-else class="record-field-text">{{ text }}</span>
</template>
