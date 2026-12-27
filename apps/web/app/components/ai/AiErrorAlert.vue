<script setup lang="ts">
// UI-12-05 / UI-12-06 统一错误提示组件（沿用 KbErrorAlert / AiErrorAlert 可读错误码与保留输入模式）
import { computed } from 'vue'
import { budgetDisplayText, type AiErrorView } from '#shared/utils/ai'

const props = withDefaults(defineProps<{
  error: AiErrorView | null
  showManual?: boolean
}>(), {
  showManual: true,
})

const emit = defineEmits<{
  close: []
  reload: []
  manual: []
  help: []
}>()

const budgetText = computed(() => (props.error ? budgetDisplayText(props.error) : ''))
const isNoticeTone = computed(() => props.error?.kind === 'provider_blocked' || props.error?.kind === 'handoff_active')
</script>

<template>
  <section
    v-if="error"
    class="ai-web-alert"
    :class="isNoticeTone ? 'ai-web-alert--notice' : error.kind === 'budget_exhausted' || error.kind === 'constraint' || error.kind === 'confirm_required' ? 'ai-web-alert--warn' : 'ai-web-alert--error'"
    role="alert"
    data-test="ai-error-alert"
    :data-kind="error.kind"
    :data-code="error.code"
  >
    <div class="ai-web-alert__head">
      <strong class="ai-web-alert__title" data-test="ai-error-title">{{ error.title }}</strong>
      <code class="ai-web-alert__code">{{ error.code || `HTTP ${error.status}` }}</code>
      <button type="button" class="ai-web-alert__close" aria-label="关闭提示" data-test="ai-error-close" @click="emit('close')">✕</button>
    </div>
    <p class="ai-web-alert__hint" data-test="ai-error-hint">{{ error.hint }}</p>

    <div v-if="error.showBudget" class="ai-web-alert__budget" data-test="ai-budget-card">
      <span class="ai-web-alert__budget-label">额度用量（已用 / 上限）</span>
      <strong v-if="budgetText" class="ai-web-alert__budget-value" data-test="ai-budget-numbers">{{ budgetText }}</strong>
      <span v-else class="ai-web-alert__budget-value" data-test="ai-budget-numbers">本次未预占成功，未产生扣减（具体数值请询管理员）</span>
      <span class="ai-web-alert__budget-note">不自动重试 · 不重复扣减额度 · 输入已保留</span>
    </div>

    <div v-if="error.providerBlocked" class="ai-web-alert__badges" data-test="ai-provider-blocked-badges">
      <span class="ai-web-alert__badge">默认禁止外发 · 页面不提供外发开关</span>
      <span class="ai-web-alert__badge ai-web-alert__badge--ok">模型费用：0（桩模式）/ 无外发计费</span>
    </div>

    <p class="ai-web-alert__keep">已保留您当前填写的内容；系统不会自动重发请求。</p>

    <div class="ai-web-alert__actions">
      <button
        v-if="error.reloadConversation || error.refreshVersion"
        type="button"
        class="ai-web-btn ai-web-btn--ghost"
        data-test="ai-error-reload"
        @click="emit('reload')"
      >同步最新会话状态</button>
      <button
        v-if="showManual && error.kind !== 'login_required'"
        type="button"
        class="ai-web-btn ai-web-btn--primary"
        data-test="ai-error-manual"
        @click="emit('manual')"
      >{{ error.kind === 'budget_exhausted' || error.kind === 'provider_blocked' ? '转人工 / 人工协助' : '请求人工' }}</button>
      <button
        v-if="error.showBudget || error.providerBlocked"
        type="button"
        class="ai-web-btn ai-web-btn--outline"
        data-test="ai-error-help"
        @click="emit('help')"
      >浏览帮助中心</button>
    </div>
  </section>
</template>

<style scoped>
.ai-web-alert {
  border-radius: 10px;
  padding: 14px 16px;
  border: 1px solid #f0b4bc;
  background: #ffecef;
  color: #6d1420;
  font-size: 14px;
  line-height: 1.6;
}
.ai-web-alert--warn {
  background: #fff2d8;
  border-color: #ecc887;
  color: #5c3200;
}
.ai-web-alert--notice {
  background: #eaf1ff;
  border-color: #b8ccf5;
  color: #123a85;
}
.ai-web-alert__head {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}
.ai-web-alert__title {
  font-size: 15px;
}
.ai-web-alert__code {
  font-size: 12px;
  background: rgba(255, 255, 255, 0.7);
  padding: 2px 6px;
  border-radius: 4px;
}
.ai-web-alert__close {
  margin-left: auto;
  min-width: 32px;
  min-height: 32px;
  border: 0;
  background: transparent;
  cursor: pointer;
  color: inherit;
  font-size: 14px;
}
.ai-web-alert__hint {
  margin: 8px 0 0;
}
.ai-web-alert__keep {
  margin: 8px 0 0;
  font-size: 12px;
  opacity: 0.88;
}
.ai-web-alert__budget {
  margin-top: 10px;
  padding: 10px 12px;
  border-radius: 8px;
  background: #fff;
  border: 1px solid rgba(130, 69, 0, 0.22);
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 8px 16px;
}
.ai-web-alert__budget-label {
  font-size: 12px;
  color: #52617a;
}
.ai-web-alert__budget-value {
  font-size: 16px;
  color: #17253d;
  font-variant-numeric: tabular-nums;
}
.ai-web-alert__budget-note {
  font-size: 12px;
  color: #116341;
  width: 100%;
}
.ai-web-alert__badges {
  margin-top: 10px;
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}
.ai-web-alert__badge {
  font-size: 12px;
  padding: 3px 8px;
  border-radius: 999px;
  background: #45536a;
  color: #fff;
}
.ai-web-alert__badge--ok {
  background: #e2f7ed;
  color: #116341;
}
.ai-web-alert__actions {
  margin-top: 12px;
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}
.ai-web-btn {
  min-height: 36px;
  padding: 6px 12px;
  border-radius: 6px;
  font-size: 13px;
  cursor: pointer;
  border: 1px solid transparent;
}
.ai-web-btn--primary {
  background: #164db1;
  color: #fff;
}
.ai-web-btn--outline {
  background: #fff;
  border-color: #164db1;
  color: #164db1;
}
.ai-web-btn--ghost {
  background: rgba(255, 255, 255, 0.75);
  border-color: currentColor;
  color: inherit;
}
</style>
