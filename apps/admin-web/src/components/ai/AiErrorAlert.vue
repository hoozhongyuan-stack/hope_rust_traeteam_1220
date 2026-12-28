<script setup lang="ts">
import { computed } from 'vue'
import { describeAiError, type AiErrorView } from '@/lib/aiRules'

const props = withDefaults(defineProps<{
  error?: unknown | null
  showClose?: boolean
  showActions?: boolean
  canOpenQuota?: boolean
  compareRows?: Array<{ field: string; label: string; mine: string; theirs: string }> | null
}>(), {
  showClose: true,
  showActions: true,
  canOpenQuota: false,
})

const emit = defineEmits<{
  close: []
  refresh: []
  retry: []
  resetCursor: []
  openQuota: []
  manualHelp: []
}>()

const info = computed<AiErrorView | null>(() => (props.error ? describeAiError(props.error) : null))
const alertType = computed(() => {
  const t = info.value?.tone
  if (t === 'info') return 'info'
  if (t === 'warning') return 'warning'
  return 'error'
})
const fieldEntries = computed(() => Object.entries(info.value?.fieldErrors || {}))
const budgetText = computed(() => {
  const b = info.value?.budget
  if (!b) return ''
  const u = b.unit ? ` ${b.unit}` : ''
  if (!b.used && !b.cap) return ''
  return `已用 ${b.used ?? '—'}${u} / 上限 ${b.cap ?? '—'}${u}`
})
</script>

<template>
  <div
    v-if="info"
    class="ai-error-alert"
    :class="[`ai-error-alert--${info.kind}`, `ai-error-alert--tone-${info.tone}`]"
    data-test="ai-error-alert"
    :data-kind="info.kind"
    :data-code="info.code"
  >
    <el-alert
      :type="alertType"
      :closable="false"
      show-icon
      class="ai-error-alert__box"
    >
      <template #title>
        <span class="ai-error-alert__title" data-test="ai-error-title">{{ info.title }}</span>
        <el-tag
          size="small"
          :type="info.tone === 'info' ? 'info' : info.tone === 'warning' ? 'warning' : 'danger'"
          effect="plain"
          class="ai-error-alert__code"
        >
          {{ info.code === 'LOCAL_VALIDATION' ? '前端校验 · 未发送请求' : info.code }}
        </el-tag>
      </template>
      <div class="ai-error-alert__body">
        <p class="ai-error-alert__msg" data-test="ai-error-message">{{ info.message }}</p>
        <p v-if="budgetText" class="ai-error-alert__budget" data-test="ai-budget-inline">{{ budgetText }}</p>
        <slot name="budget" />
        <p v-if="info.kind === 'budget'" class="ai-error-alert__note">系统不会自动重试计费调用；请调整额度或转人工后由您主动重新发起。</p>
        <p v-if="info.keepInput && info.status !== 401" class="ai-error-alert__note">已保留当前输入内容。</p>
        <p v-if="info.showExternalBadge" class="ai-error-alert__badge-line">
          <el-tag size="small" type="info" effect="dark">默认禁止外发 · 页面不提供外发开关</el-tag>
          <el-tag size="small" type="success" effect="plain">模型费用：0（桩模式）/ 无外发计费</el-tag>
        </p>
        <ul v-if="fieldEntries.length" class="ai-error-alert__fields" data-test="ai-error-fields">
          <li v-for="[field, msg] in fieldEntries" :key="field">
            <code>{{ field }}</code>：{{ msg }}
          </li>
        </ul>
        <table v-if="compareRows && compareRows.length" class="ai-error-alert__compare" data-test="ai-compare-table">
          <thead>
            <tr><th>字段</th><th>您的提交</th><th>当前服务端</th></tr>
          </thead>
          <tbody>
            <tr v-for="row in compareRows" :key="row.field">
              <td>{{ row.label }}</td>
              <td class="mono">{{ row.mine }}</td>
              <td class="mono">{{ row.theirs }}</td>
            </tr>
          </tbody>
        </table>
        <p v-if="info.requestId" class="ai-error-alert__req mono">请求标识：{{ info.requestId }}</p>
        <div v-if="showActions" class="ai-error-alert__actions">
          <el-button
            v-if="info.canReloadVersion"
            size="small"
            type="primary"
            plain
            data-test="ai-error-refresh"
            @click="emit('refresh')"
          >
            刷新最新数据（保留输入）
          </el-button>
          <el-button
            v-if="info.showRetry"
            size="small"
            type="warning"
            plain
            data-test="ai-error-retry"
            @click="emit('retry')"
          >
            使用原幂等键安全重试
          </el-button>
          <el-button
            v-if="info.kind === 'cursor'"
            size="small"
            data-test="ai-error-reset-cursor"
            @click="emit('resetCursor')"
          >
            回到第一页重新加载
          </el-button>
          <el-button
            v-if="info.kind === 'budget' && canOpenQuota"
            size="small"
            type="primary"
            plain
            data-test="ai-error-open-quota"
            @click="emit('openQuota')"
          >
            查看额度与消耗（已用/上限）
          </el-button>
          <el-button
            v-if="info.showManualActions"
            size="small"
            plain
            data-test="ai-error-manual"
            @click="emit('manualHelp')"
          >
            {{ info.kind === 'provider_blocked' ? '查看帮助中心 / 转人工渠道' : '转人工 / 人工办理' }}
          </el-button>
          <el-button
            v-if="showClose"
            size="small"
            text
            data-test="ai-error-close"
            @click="emit('close')"
          >
            关闭提示
          </el-button>
        </div>
      </div>
    </el-alert>
  </div>
</template>

<style scoped>
.ai-error-alert {
  margin: 8px 0;
}
.ai-error-alert__title {
  font-weight: 600;
  margin-right: 8px;
}
.ai-error-alert__code {
  vertical-align: middle;
}
.ai-error-alert__body {
  font-size: 13px;
  line-height: 1.6;
}
.ai-error-alert__msg {
  margin: 4px 0;
  white-space: pre-wrap;
  word-break: break-word;
}
.ai-error-alert__budget {
  margin: 6px 0;
  font-weight: 700;
  font-size: 14px;
}
.ai-error-alert__note {
  margin: 3px 0;
  opacity: 0.88;
  font-size: 12px;
}
.ai-error-alert__badge-line {
  margin: 6px 0;
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}
.ai-error-alert__fields {
  margin: 6px 0;
  padding-left: 18px;
}
.ai-error-alert__compare {
  width: 100%;
  border-collapse: collapse;
  margin: 8px 0;
  font-size: 12px;
}
.ai-error-alert__compare th,
.ai-error-alert__compare td {
  border: 1px solid var(--el-border-color-lighter);
  padding: 4px 8px;
  text-align: left;
}
.ai-error-alert__req {
  margin: 4px 0 0;
  font-size: 12px;
  opacity: 0.8;
}
.ai-error-alert__actions {
  margin-top: 8px;
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}
</style>
