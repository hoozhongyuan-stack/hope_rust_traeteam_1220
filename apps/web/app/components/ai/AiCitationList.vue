<script setup lang="ts">
// UI-12-05 / UI-12-06 引用卡（按消息展开；失效引用仅显示「引用已失效」，DOM 不出现原标题/locator/revision_id/链接）
import { ref } from 'vue'
import { INVALID_CITATION_TEXT, type AiCitationView } from '#shared/utils/ai'

const props = withDefaults(defineProps<{
  citations: AiCitationView[]
  messageId?: string
  defaultOpen?: boolean
}>(), {
  messageId: '',
  defaultOpen: false,
})

const emit = defineEmits<{
  select: [citation: AiCitationView]
}>()

const open = ref(props.defaultOpen)
</script>

<template>
  <div v-if="citations.length" class="ai-cite" :data-message-id="messageId || undefined">
    <button
      type="button"
      class="ai-cite__toggle"
      :aria-expanded="open ? 'true' : 'false'"
      :data-test="messageId ? `ai-citation-toggle-${messageId}` : 'ai-citation-toggle'"
      @click="open = !open"
    >{{ open ? '收起出处' : '查看出处' }}（{{ citations.length }}）</button>

    <ul v-if="open" class="ai-cite__list" data-test="ai-citation-list">
      <li
        v-for="(c, idx) in citations"
        :key="c.key || idx"
        class="ai-cite__item"
        :class="{ 'ai-cite__item--invalid': c.invalid || !c.sourceAvailable }"
      >
        <template v-if="!c.invalid && c.sourceAvailable">
          <button
            v-if="c.revisionId"
            type="button"
            class="ai-cite__open-btn"
            :data-test="`ai-citation-item-${idx}`"
            @click="emit('select', c)"
          >
            <span class="ai-cite__label">{{ c.label }}</span>
            <span v-if="c.locator" class="ai-cite__locator">{{ c.locator }}</span>
          </button>
          <div v-else class="ai-cite__static" :data-test="`ai-citation-item-${idx}`">
            <span class="ai-cite__label">{{ c.label }}</span>
            <span v-if="c.locator" class="ai-cite__locator">{{ c.locator }}</span>
          </div>
        </template>
        <template v-else>
          <span class="ai-cite__invalid-text" :data-test="`ai-citation-invalid-${idx}`">{{ INVALID_CITATION_TEXT }}</span>
        </template>
      </li>
    </ul>
  </div>
</template>

<style scoped>
.ai-cite {
  margin-top: 8px;
}
.ai-cite__toggle {
  min-height: 32px;
  padding: 4px 10px;
  border-radius: 6px;
  border: 1px solid #d4deee;
  background: #f5f8fd;
  color: #164db1;
  font-size: 12px;
  cursor: pointer;
}
.ai-cite__list {
  list-style: none;
  padding: 0;
  margin: 8px 0 0;
  display: grid;
  gap: 6px;
}
.ai-cite__item {
  border: 1px solid #dfe7f3;
  border-radius: 8px;
  background: #fbfcff;
  font-size: 12px;
}
.ai-cite__item--invalid {
  background: #edf1f6;
  border-color: #e1e7f0;
  padding: 8px 10px;
}
.ai-cite__invalid-text {
  color: #45536a;
  font-size: 12px;
}
.ai-cite__open-btn,
.ai-cite__static {
  width: 100%;
  text-align: left;
  background: transparent;
  border: 0;
  padding: 8px 10px;
  display: flex;
  flex-direction: column;
  gap: 3px;
  cursor: pointer;
}
.ai-cite__static {
  cursor: default;
}
.ai-cite__label {
  color: #17253d;
  font-weight: 600;
}
.ai-cite__locator {
  color: #52617a;
}
</style>
