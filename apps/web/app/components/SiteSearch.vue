<script setup lang="ts">
// UI-01-09 / API-01-002：站内搜索（直连后端公开检索，o:<offset> 真实游标分页，无降级提示，XSS 安全文本回显）
import { computed, ref } from 'vue'
import type { SearchResponse } from '#shared/types/cms'

const props = withDefaults(
  defineProps<{
    initialKeyword?: string
    initialKind?: string
    initialResult?: SearchResponse | null
    errorCode?: string
    errorMessage?: string
    basePath?: string
    cursor?: string
    limit?: string
  }>(),
  {
    initialKeyword: '',
    initialKind: '',
    initialResult: null,
    errorCode: '',
    errorMessage: '',
    basePath: '/search',
    cursor: '',
    limit: '',
  },
)

const keyword = ref(props.initialKeyword)
const inputError = ref('')

const kinds = [
  { value: '', label: '全部' },
  { value: 'product', label: '产品' },
  { value: 'case', label: '案例方案' },
  { value: 'news', label: '新闻资讯' },
  { value: 'page', label: '页面介绍' },
]

function buildHref(kw: string, kind: string, cursor?: string): string {
  const q = new URLSearchParams()
  if (kw.trim()) q.set('keyword', kw.trim())
  if (kind) q.set('kind', kind)
  if (cursor) q.set('cursor', cursor)
  if (props.limit) q.set('limit', props.limit)
  const qs = q.toString()
  return qs ? `${props.basePath}?${qs}` : props.basePath
}

function onSubmit(e: SubmitEvent) {
  const k = keyword.value.trim()
  if (!k || k.length > 100) {
    e.preventDefault()
    inputError.value = '请输入 1 至 100 个字符的检索词'
    const input = e.target instanceof HTMLFormElement ? e.target.querySelector('input[name="keyword"]') : null
    if (input instanceof HTMLElement) input.focus()
  }
}

const hasKeyword = computed(() => props.initialKeyword.trim().length > 0)
const errorText = computed(() => {
  if (props.errorMessage) return props.errorMessage
  if (props.errorCode === '01_002_KEYWORD') return '检索词无效（01_002_KEYWORD）：请输入 1 至 100 个字符的检索词，或检查分页游标。'
  return '检索服务暂不可用，请稍后重试。'
})
</script>

<template>
  <div class="site-search">
    <form :action="basePath" method="get" class="search-bar" role="search" @submit="onSubmit">
      <label for="site-search-keyword" class="sr-only">搜索关键词</label>
      <input
        id="site-search-keyword"
        v-model="keyword"
        name="keyword"
        type="search"
        class="form-input"
        maxlength="100"
        placeholder="输入产品、方案或文章关键词"
        :aria-invalid="inputError ? 'true' : undefined"
        aria-describedby="site-search-hint"
      />
      <input v-if="initialKind" type="hidden" name="kind" :value="initialKind" />
      <input v-if="limit" type="hidden" name="limit" :value="limit" />
      <button type="submit" class="btn btn-primary">搜索</button>
    </form>
    <p id="site-search-hint" class="req-note" style="margin-top: 8px">检索范围：当前域名站点生效发布批次中的公开内容（API-01-002），不包含草稿、客户中心与未授权资料。</p>
    <p v-if="inputError" class="field-error" role="alert" style="margin-top: 4px">{{ inputError }}</p>

    <nav class="chip-row" aria-label="内容类型筛选" style="margin-top: 20px; margin-bottom: 24px">
      <a
        v-for="k in kinds"
        :key="k.value"
        :href="buildHref(initialKeyword, k.value)"
        class="chip"
        :class="{ 'is-active': initialKind === k.value || (!initialKind && !k.value) }"
        :aria-current="initialKind === k.value || (!initialKind && !k.value) ? 'true' : undefined"
      >{{ k.label }}</a>
    </nav>

    <div v-if="errorMessage || errorCode" class="alert alert-warn" role="alert" data-testid="search-error">
      <span v-if="errorCode" class="status-code-badge" style="margin-right: 8px">{{ errorCode }}</span>
      {{ errorText }}
    </div>

    <div v-else-if="initialResult" class="search-results" data-testid="search-results">
      <template v-if="initialResult.items.length">
        <p style="color: #52617a; margin-bottom: 16px">
          找到与「<strong style="color: #17253d">{{ initialKeyword }}</strong>」相关的公开内容{{ initialResult.has_more ? '（当前分页如下）' : ` ${initialResult.items.length} 条` }}：
        </p>
        <div v-for="item in initialResult.items" :key="item.path + item.title" class="search-result-item">
          <span v-if="item.kind" class="tag" style="margin-bottom: 8px">{{ kinds.find((k) => k.value === item.kind)?.label || item.kind }}</span>
          <h3><a :href="item.path">{{ item.title }}</a></h3>
          <p style="color: #45536a; margin-bottom: 8px; line-height: 24px">{{ item.excerpt }}</p>
          <span class="req-note" style="font-family: ui-monospace, monospace">{{ item.path }}</span>
        </div>
      </template>

      <div v-else class="empty-state" data-testid="search-empty">
        <h3 style="color: #17253d">未找到与「{{ initialKeyword }}」匹配的公开内容</h3>
        <p>建议更换更短的关键词（如产品名、行业名），或查看下方热门产品与咨询入口。</p>
        <div style="display: flex; justify-content: center; gap: 12px; flex-wrap: wrap; margin-top: 16px">
          <a href="/products" class="btn btn-outline">查看产品中心</a>
          <a href="/contact" class="btn btn-primary">联系顾问咨询</a>
        </div>
      </div>

      <nav v-if="initialResult.has_more || cursor" class="pagination" aria-label="检索分页">
        <a v-if="cursor" :href="buildHref(initialKeyword, initialKind)" rel="prev">返回第一页</a>
        <a v-if="initialResult.has_more && initialResult.next_cursor" :href="buildHref(initialKeyword, initialKind, initialResult.next_cursor || undefined)" rel="next">下一页 ›</a>
      </nav>
    </div>

    <div v-else-if="!hasKeyword" class="empty-state" data-testid="search-guide">
      <h3 style="color: #17253d">输入关键词开始检索本站公开内容</h3>
      <p>热门入口：</p>
      <div style="display: flex; justify-content: center; gap: 12px; flex-wrap: wrap; margin-top: 12px">
        <a href="/products" class="btn btn-outline">产品中心</a>
        <a href="/cases" class="btn btn-outline">行业案例</a>
        <a href="/news" class="btn btn-outline">新闻资讯</a>
        <a href="/contact" class="btn btn-primary">联系我们</a>
      </div>
    </div>
  </div>
</template>
