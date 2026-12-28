<script setup lang="ts">
// UI-11-06 / UI-11-07 检索框：query 1~120 字本地校验；公开页原生 GET 表单支持无 JS SSR，客户页走客户端事件
import { ref, watch } from 'vue'
import { charCount, type KbProductOption } from '#shared/utils/knowledge'

const props = withDefaults(
  defineProps<{
    initialQuery?: string
    initialProductId?: string
    products?: KbProductOption[]
    action?: string
    loading?: boolean
    error?: string | null
    inputId?: string
    placeholder?: string
    submitLabel?: string
    portal?: boolean
  }>(),
  {
    initialQuery: '',
    initialProductId: '',
    products: () => [],
    action: '/help',
    loading: false,
    error: null,
    inputId: 'kb-search-input',
    placeholder: '请输入关键词（1~120 字）',
    submitLabel: '搜索',
    portal: false,
  },
)

const emit = defineEmits<{
  search: [payload: { query: string; product_id: string }]
  reset: []
}>()

const query = ref(props.initialQuery)
const productId = ref(props.initialProductId)
const localError = ref<string | null>(null)
const inputRef = ref<HTMLInputElement | null>(null)

watch(
  () => props.initialQuery,
  (v) => {
    query.value = v
  },
)
watch(
  () => props.initialProductId,
  (v) => {
    productId.value = v
  },
)

function focusInput() {
  inputRef.value?.focus()
}

function onSubmit(e: Event) {
  const trimmed = query.value.trim()
  if (!trimmed) {
    e.preventDefault()
    localError.value = '请输入检索关键词（1~120 字，不能全为空格）'
    focusInput()
    return
  }
  if (charCount(trimmed) > 120) {
    e.preventDefault()
    localError.value = '检索关键词不能超过 120 个字'
    focusInput()
    return
  }
  localError.value = null
  if (props.portal) e.preventDefault()
  emit('search', { query: trimmed, product_id: props.products.length ? productId.value : '' })
}

function onReset() {
  query.value = ''
  productId.value = ''
  localError.value = null
  emit('reset')
}

defineExpose({ focusInput })
</script>

<template>
  <div class="kb-search-box" data-test="kb-search-box">
    <form :method="portal ? 'post' : 'get'" :action="portal ? undefined : action" :novalidate="portal" @submit="onSubmit">
      <div class="kb-search-row">
        <label class="kb-sr-only" :for="inputId">检索关键词</label>
        <input
          :id="inputId"
          ref="inputRef"
          v-model="query"
          type="search"
          name="query"
          :maxlength="120"
          :placeholder="placeholder"
          autocomplete="off"
          :aria-invalid="Boolean(localError || error)"
          aria-describedby="kb-search-help kb-search-error-msg"
          data-test="kb-query-input"
        />
        <button type="submit" class="kb-btn kb-btn-primary" :disabled="loading" data-test="kb-search-submit">
          {{ loading ? '检索中…' : submitLabel }}
        </button>
      </div>
      <div v-if="products.length" class="kb-filter-row">
        <label :for="inputId + '-product'">产品筛选</label>
        <select :id="inputId + '-product'" v-model="productId" name="product_id" data-test="kb-product-select">
          <option value="">{{ portal ? '全部可查看产品' : '全部公开产品' }}</option>
          <option v-for="p in products" :key="p.id" :value="p.id">{{ p.name }}</option>
        </select>
      </div>
      <!-- 版本筛选下拉：模块 07 未建，按正式口径不展示、不伪造选项 -->
      <p id="kb-search-help" class="kb-field-help">
        支持 1~120 字关键词检索{{ portal ? '，结果按当前企业可见范围过滤' : '；支持公开产品筛选（版本筛选暂未开放）' }}
      </p>
      <p v-if="localError || error" id="kb-search-error-msg" class="kb-field-error" role="alert" data-test="kb-search-error">
        {{ localError || error }}
      </p>
      <div class="kb-filter-actions">
        <button type="button" class="kb-btn kb-btn-ghost" :disabled="loading" data-test="kb-search-reset" @click="onReset">
          重置筛选
        </button>
      </div>
    </form>
  </div>
</template>

<style scoped>
.kb-search-box {
  background: var(--surface, #fff);
  border: 1px solid var(--line, #dce3ed);
  border-radius: var(--radius-panel, 12px);
  padding: 20px;
  max-width: 100%;
}
.kb-search-row {
  display: flex;
  gap: 12px;
  align-items: stretch;
  flex-wrap: wrap;
}
.kb-search-row input {
  flex: 1 1 240px;
  min-width: 0;
  min-height: 44px;
  padding: 10px 14px;
  font-size: 16px;
  border: 1px solid var(--input-border, #7a879c);
  border-radius: var(--radius-control, 6px);
  color: var(--ink-dark, #17253d);
  background: #fff;
}
.kb-filter-row {
  display: flex;
  align-items: center;
  gap: 12px;
  margin-top: 14px;
  flex-wrap: wrap;
}
.kb-filter-row label {
  font-weight: 500;
}
.kb-filter-row select {
  flex: 1 1 200px;
  min-height: 44px;
  font-size: 16px;
  padding: 8px 12px;
  border: 1px solid var(--input-border, #7a879c);
  border-radius: var(--radius-control, 6px);
  background: #fff;
  max-width: 100%;
}
.kb-btn {
  min-height: 44px;
  min-width: 88px;
  padding: 10px 20px;
  font-size: 16px;
  border-radius: var(--radius-control, 6px);
  border: 1px solid transparent;
  cursor: pointer;
}
.kb-btn:disabled {
  opacity: 0.6;
  cursor: not-allowed;
}
.kb-btn-primary {
  background: var(--brand-blue, #1553c7);
  color: #fff;
}
.kb-btn-primary:hover:not(:disabled) {
  background: var(--brand-blue-hover, #1046ac);
}
.kb-btn-ghost {
  background: transparent;
  color: var(--ink-muted, #52617a);
  border-color: var(--line, #dce3ed);
}
.kb-field-help {
  margin: 10px 0 0;
  font-size: 13px;
  color: var(--ink-muted, #52617a);
}
.kb-field-error {
  margin: 10px 0 0;
  font-size: 14px;
  color: var(--state-danger-fg, #a32032);
  overflow-wrap: anywhere;
}
.kb-filter-actions {
  margin-top: 8px;
}
.kb-sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  padding: 0;
  margin: -1px;
  overflow: hidden;
  clip: rect(0, 0, 0, 0);
  white-space: nowrap;
  border: 0;
}
@media (max-width: 640px) {
  .kb-search-box {
    padding: 16px;
  }
  .kb-search-row .kb-btn {
    width: 100%;
    min-height: 48px;
  }
}
</style>
