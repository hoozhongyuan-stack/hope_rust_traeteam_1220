<script setup lang="ts">
// UI-01-06 / REQ-01-1.5：新闻动态与资料列表（栏目规范链接、真实可抓取分页、业务时区日期）
import { computed } from 'vue'
import { sanitizePublicArticles, type PublicArticleItem } from '#shared/utils/content'

type CleanArticle = PublicArticleItem

const props = withDefaults(
  defineProps<{
    items: Array<Record<string, unknown>>
    category?: string
    page?: number
    pageSize?: number
    basePath?: string
    serverTime?: string
    categories?: Array<string | { label: string; value: string }>
  }>(),
  {
    category: '',
    page: 1,
    pageSize: 20,
    basePath: '/news',
    serverTime: undefined,
    categories: () => [],
  },
)

const cleanItems = computed<CleanArticle[]>(() => sanitizePublicArticles(props.items, 500, props.serverTime))

const categoryItems = computed<Array<{ label: string; value: string }>>(() => {
  if (props.categories.length) {
    return props.categories
      .map((c) => (typeof c === 'string' ? { label: c, value: c } : { label: String(c.label || c.value), value: String(c.value || c.label) }))
      .filter((c) => c.value)
  }
  const set = new Set<string>()
  for (const it of cleanItems.value) if (it.category) set.add(it.category)
  return [...set].map((c) => ({ label: c, value: c }))
})

function buildHref(category: string, page: number): string {
  const q = new URLSearchParams()
  if (category) q.set('category', category)
  if (page > 1) q.set('page', String(page))
  const qs = q.toString()
  return qs ? `${props.basePath}?${qs}` : props.basePath
}

const filtered = computed(() =>
  props.category ? cleanItems.value.filter((i) => i.category === props.category) : cleanItems.value,
)

const totalPages = computed(() => Math.max(1, Math.ceil(filtered.value.length / props.pageSize)))
const safePage = computed(() => Math.min(Math.max(1, props.page || 1), totalPages.value))
const paged = computed(() => filtered.value.slice((safePage.value - 1) * props.pageSize, safePage.value * props.pageSize))

function itemHref(item: CleanArticle): string {
  if (item.kind === 'download' && item.formId) {
    return `/contact?form_id=${encodeURIComponent(item.formId)}&resource=${encodeURIComponent(item.title)}`
  }
  return item.path || '/news'
}
</script>

<template>
  <div class="news-list">
    <nav class="chip-row is-scrollable" aria-label="资讯栏目" style="margin-bottom: 24px">
      <a :href="buildHref('', 1)" class="chip" :class="{ 'is-active': !category }" :aria-current="!category ? 'true' : undefined">全部栏目</a>
      <a
        v-for="c in categoryItems"
        :key="c.value"
        :href="buildHref(c.value, 1)"
        class="chip"
        :class="{ 'is-active': category === c.value }"
        :aria-current="category === c.value ? 'true' : undefined"
      >{{ c.label }}</a>
    </nav>

    <div v-if="paged.length" class="article-list" data-testid="news-list">
      <article v-for="item in paged" :key="item.key" class="news-item">
        <a v-if="item.cover && item.kind !== 'download'" :href="itemHref(item)" class="news-thumb" tabindex="-1" aria-hidden="true">
          <img :src="item.cover" :alt="item.alt" loading="lazy" />
        </a>
        <div class="news-main">
          <div style="display: flex; flex-wrap: wrap; gap: 8px; margin-bottom: 8px">
            <span v-if="item.pinned" class="status-pill status-danger">置顶</span>
            <span v-if="item.recommended" class="status-pill status-processing">推荐</span>
            <span class="tag">{{ item.category }}</span>
            <span v-if="item.kind === 'download'" class="status-pill status-warn">资料下载</span>
          </div>
          <h3>
            <a :href="itemHref(item)">{{ item.title }}</a>
          </h3>
          <p v-if="item.summary" class="news-summary">{{ item.summary }}</p>
          <div class="meta-line" style="margin: 0">
            <span v-if="item.author">作者：{{ item.author }}</span>
            <span v-else-if="item.source">来源：{{ item.source }}</span>
            <time v-if="item.publishedAt" :datetime="item.publishedAt" :title="item.dateLabel || item.publishedAt">
              发布日期：{{ item.publishedAt.slice(0, 10) }}（北京时间）
            </time>
            <a :href="itemHref(item)" style="font-weight: 500">{{ item.kind === 'download' && item.formId ? '填写资料申请 ›' : '阅读全文 ›' }}</a>
          </div>
        </div>
      </article>
    </div>

    <div v-else class="empty-state" data-testid="news-empty">
      <h3 style="color: #17253d">{{ cleanItems.length ? '当前栏目暂无已发布内容' : '暂未发布新闻资讯或资料' }}</h3>
      <p>{{ cleanItems.length ? '可切换其他栏目查看，或返回全部栏目。' : '资讯内容发布后将在此展示。' }}</p>
      <a v-if="cleanItems.length" :href="basePath" class="btn btn-outline" style="margin-top: 12px">查看全部栏目</a>
    </div>

    <nav v-if="totalPages > 1" class="pagination" aria-label="资讯分页">
      <a v-if="safePage > 1" :href="buildHref(category, safePage - 1)" rel="prev">上一页</a>
      <template v-for="n in totalPages" :key="n">
        <span v-if="n === safePage" class="page-current" aria-current="page">{{ n }}</span>
        <a v-else :href="buildHref(category, n)">{{ n }}</a>
      </template>
      <a v-if="safePage < totalPages" :href="buildHref(category, safePage + 1)" rel="next">下一页</a>
    </nav>
  </div>
</template>

<style scoped>
.news-item {
  display: flex;
  gap: 24px;
  padding: 24px 0;
  border-bottom: 1px solid #dce3ed;
}
.news-thumb {
  flex: none;
  width: 220px;
  aspect-ratio: 16 / 9;
  border-radius: 10px;
  overflow: hidden;
  background: #08162f;
}
.news-thumb img {
  width: 100%;
  height: 100%;
  object-fit: cover;
}
.news-main {
  flex: 1;
  min-width: 0;
}
.news-main h3 {
  font-size: 20px;
  line-height: 30px;
}
.news-main h3 a {
  color: #17253d;
}
.news-main h3 a:hover {
  color: #1553c7;
}
.news-summary {
  color: #52617a;
  line-height: 24px;
  margin: 8px 0 12px;
}
@media (max-width: 767px) {
  .news-item {
    flex-direction: column;
    gap: 12px;
  }
  .news-thumb {
    width: 100%;
  }
}
</style>
