<script setup lang="ts">
// UI-11-06 / UI-11-07 检索结果列表：真实 <a href> 内链、snippet 纯文本拆分 <mark> 高亮（禁止 v-html）、游标加载更多
import { computed } from 'vue'
import {
  buildKbPortalDetailPath,
  buildKbPublicDetailPath,
  splitSnippetHighlight,
  type KbSearchItem,
} from '#shared/utils/knowledge'

const props = withDefaults(
  defineProps<{
    items?: KbSearchItem[]
    query?: string
    portal?: boolean
    mode?: 'idle' | 'results' | 'empty' | 'error'
    loading?: boolean
    loadingMore?: boolean
    hasMore?: boolean
    nextCursor?: string | null
    nextPageHref?: string
    errorTitle?: string
    errorHint?: string
    contextNotice?: string
  }>(),
  {
    items: () => [],
    query: '',
    portal: false,
    mode: 'idle',
    loading: false,
    loadingMore: false,
    hasMore: false,
    nextCursor: null,
    nextPageHref: '',
    errorTitle: '搜索暂时不可用',
    errorHint: '请稍后重试',
    contextNotice: '',
  },
)

const emit = defineEmits<{
  loadMore: []
  retry: []
  reset: []
  open: [item: KbSearchItem]
}>()

function detailHref(item: KbSearchItem): string {
  return props.portal ? buildKbPortalDetailPath(item.revision_id) : buildKbPublicDetailPath(item.revision_id)
}

const segmentsMap = computed(() => {
  const map: Record<string, ReturnType<typeof splitSnippetHighlight>> = {}
  const titles: Record<string, ReturnType<typeof splitSnippetHighlight>> = {}
  for (const item of props.items) {
    map[item.revision_id] = splitSnippetHighlight(item.snippet, props.query)
    titles[item.revision_id] = splitSnippetHighlight(item.title, props.query)
  }
  return { snippets: map, titles }
})

function segmentsFor(item: KbSearchItem) {
  return segmentsMap.value.snippets[item.revision_id] || [{ text: item.snippet, hit: false }]
}

function titleSegmentsFor(item: KbSearchItem) {
  return segmentsMap.value.titles[item.revision_id] || [{ text: item.title, hit: false }]
}

function onItemClick(item: KbSearchItem) {
  emit('open', item)
}

const canLoadMore = computed(() => props.hasMore && Boolean(props.nextCursor) && !props.loadingMore && !props.loading)
</script>

<template>
  <section class="kb-results" aria-label="检索结果" data-test="kb-results" :aria-busy="loading || loadingMore">
    <p v-if="contextNotice" class="kb-context-banner" role="status" data-test="kb-context-notice">{{ contextNotice }}</p>

    <div v-if="mode === 'error'" class="kb-alert kb-alert-error" role="alert" data-test="kb-search-banner-error">
      <strong>{{ errorTitle }}</strong>
      <p>{{ errorHint }}</p>
      <button type="button" class="kb-btn kb-btn-outline" data-test="kb-search-retry" @click="emit('retry')">重试检索</button>
    </div>

    <p v-else-if="loading" class="kb-state-text" role="status" data-test="kb-results-loading">正在检索，请稍候…</p>

    <template v-else>
      <div v-if="mode === 'idle'" class="kb-state-card" data-test="kb-results-idle">
        <h2>{{ portal ? '检索当前企业可见资料' : '帮助中心检索' }}</h2>
        <p v-if="portal">请输入关键词查找当前企业有权查看的帮助文档。若不确定关键词，可联系服务顾问或提交工单获取人工协助。</p>
        <p v-else>输入产品名称或问题关键词开始检索。公开帮助文档经发布审核后对外提供，未公开资料不会出现在检索结果中。</p>
      </div>

      <div v-else-if="mode === 'empty'" class="kb-state-card" data-test="kb-results-empty">
        <h2>{{ portal ? '在当前企业可查看范围内未找到匹配资料' : '在公开帮助文档中未找到匹配内容' }}</h2>
        <p v-if="portal">可尝试更换关键词或重置筛选；当前结果仅包含您所在企业可查看的范围。</p>
        <p v-else>可尝试缩短关键词、更换同义词或重置产品筛选。</p>
        <div class="kb-empty-actions">
          <button type="button" class="kb-btn kb-btn-outline" data-test="kb-empty-reset" @click="emit('reset')">重置关键词/筛选</button>
          <a :href="portal ? '/portal/tickets/new' : '/contact'" class="kb-text-link" data-test="kb-empty-consult-link">
            {{ portal ? '提交工单咨询人工' : '联系官网客服咨询' }}
          </a>
        </div>
      </div>

      <template v-else>
        <p class="kb-count-hint" data-test="kb-loaded-count">当前已加载 {{ items.length }} 条结果</p>
        <ul class="kb-result-list">
          <li v-for="item in items" :key="item.revision_id" class="kb-result-item" :data-revision-id="item.revision_id">
            <h3 class="kb-result-title">
              <a :href="detailHref(item)" :data-revision-id="item.revision_id" data-test="kb-result-link" @click="onItemClick(item)">
                <template v-for="(seg, idx) in titleSegmentsFor(item)" :key="idx">
                  <mark v-if="seg.hit" class="kb-title-mark">{{ seg.text }}</mark>
                  <span v-else>{{ seg.text }}</span>
                </template>
              </a>
            </h3>
            <p class="kb-snippet" data-test="kb-result-snippet">
              <template v-for="(seg, idx) in segmentsFor(item)" :key="idx">
                <mark v-if="seg.hit">{{ seg.text }}</mark>
                <span v-else>{{ seg.text }}</span>
              </template>
            </p>
          </li>
        </ul>
      </template>
    </template>

    <div v-if="mode === 'results' && items.length" class="kb-pager" data-test="kb-pager">
      <button
        v-if="hasMore"
        type="button"
        class="kb-btn kb-btn-primary kb-load-more"
        :disabled="!canLoadMore"
        data-test="kb-load-more"
        @click="emit('loadMore')"
      >
        {{ loadingMore ? '正在加载…' : '加载更多' }}
      </button>
      <p v-else class="kb-end-hint" data-test="kb-end-hint">已显示全部匹配结果</p>
      <a v-if="hasMore && nextCursor && nextPageHref" :href="nextPageHref" class="kb-next-link" data-test="kb-next-page-link">下一页 ›</a>
    </div>
  </section>
</template>

<style scoped>
.kb-results {
  max-width: 100%;
  overflow-wrap: anywhere;
}
.kb-result-list {
  list-style: none;
  padding: 0;
  margin: 0;
  display: grid;
  gap: 14px;
}
.kb-result-item {
  background: var(--surface, #fff);
  border: 1px solid var(--line, #dce3ed);
  border-radius: var(--radius-panel, 12px);
  padding: 18px 20px;
}
.kb-result-title {
  margin: 0 0 8px;
  font-size: 18px;
  line-height: 1.4;
}
.kb-result-title a {
  color: var(--brand-blue, #1553c7);
  text-decoration: none;
}
.kb-title-mark {
  background: #fff1a8;
  color: inherit;
  padding: 0 2px;
  border-radius: 2px;
}
.kb-result-title a:hover {
  text-decoration: underline;
}
.kb-snippet {
  margin: 0;
  color: var(--ink-body, #2c3a52);
  color: var(--ink-dark, #17253d);
  line-height: 1.7;
  font-size: 14px;
}
.kb-snippet mark {
  background: #fff1a8;
  color: inherit;
  padding: 0 2px;
  border-radius: 2px;
}
.kb-count-hint,
.kb-end-hint {
  color: var(--ink-muted, #52617a);
  font-size: 13px;
  margin: 0 0 12px;
}
.kb-state-card,
.kb-alert {
  background: var(--surface, #fff);
  border: 1px solid var(--line, #dce3ed);
  border-radius: var(--radius-panel, 12px);
  padding: 24px 20px;
  margin-bottom: 16px;
}
.kb-state-card h2 {
  font-size: 18px;
  margin-bottom: 8px;
}
.kb-alert-error {
  border-color: #f0b4bc;
  background: var(--state-danger-bg, #ffecef);
  color: var(--state-danger-fg, #a32032);
}
.kb-context-banner {
  padding: 12px 16px;
  border-radius: var(--radius-control, 6px);
  background: var(--state-processing-bg, #eaf1ff);
  color: var(--state-processing-fg, #164db1);
  margin: 0 0 14px;
}
.kb-empty-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 16px;
  margin-top: 14px;
}
.kb-btn {
  min-height: 44px;
  padding: 10px 18px;
  border-radius: var(--radius-control, 6px);
  font-size: 15px;
  cursor: pointer;
  border: 1px solid transparent;
}
.kb-btn:disabled {
  opacity: 0.6;
  cursor: not-allowed;
}
.kb-btn-primary {
  background: var(--brand-blue, #1553c7);
  color: #fff;
}
.kb-btn-outline {
  background: #fff;
  color: var(--brand-blue, #1553c7);
  border-color: var(--brand-blue, #1553c7);
}
.kb-text-link {
  color: var(--brand-blue, #1553c7);
  display: inline-flex;
  align-items: center;
  min-height: 44px;
}
.kb-pager {
  margin-top: 18px;
  display: flex;
  align-items: center;
  gap: 16px;
  flex-wrap: wrap;
}
.kb-next-link {
  display: inline-flex;
  align-items: center;
  min-height: 44px;
  color: var(--brand-blue, #1553c7);
}
.kb-state-text {
  padding: 20px;
  color: var(--ink-muted, #52617a);
}
@media (max-width: 640px) {
  .kb-result-item {
    padding: 16px;
  }
  .kb-load-more {
    width: 100%;
    min-height: 48px;
  }
}
</style>
