<script setup lang="ts">
// UI-01-04 / REQ-01-1.5：行业方案与案例库（URL 同步筛选、公开授权与匿名保护）
import { computed } from 'vue'
import { sanitizePublicCases, type PublicCaseCard } from '#shared/utils/content'

type CleanCase = PublicCaseCard

const props = withDefaults(
  defineProps<{
    items: Array<Record<string, unknown>>
    industry?: string
    scenario?: string
    page?: number
    pageSize?: number
    basePath?: string
  }>(),
  {
    industry: '',
    scenario: '',
    page: 1,
    pageSize: 20,
    basePath: '/cases',
  },
)

const cleanCases = computed<CleanCase[]>(() => sanitizePublicCases(props.items))

const industries = computed(() => {
  const s = new Set<string>()
  for (const c of cleanCases.value) if (c.industry) s.add(c.industry)
  return [...s]
})

const scenarios = computed(() => {
  const s = new Set<string>()
  for (const c of cleanCases.value) {
    if (props.industry && c.industry !== props.industry) continue
    if (c.scenario) s.add(c.scenario)
  }
  return [...s]
})

function buildHref(industry: string, scenario: string, page: number): string {
  const q = new URLSearchParams()
  if (industry) q.set('industry', industry)
  if (scenario) q.set('scenario', scenario)
  if (page > 1) q.set('page', String(page))
  const qs = q.toString()
  return qs ? `${props.basePath}?${qs}` : props.basePath
}

const filtered = computed(() =>
  cleanCases.value.filter(
    (c) => (!props.industry || c.industry === props.industry) && (!props.scenario || c.scenario === props.scenario),
  ),
)

const totalPages = computed(() => Math.max(1, Math.ceil(filtered.value.length / props.pageSize)))
const safePage = computed(() => Math.min(Math.max(1, props.page || 1), totalPages.value))
const paged = computed(() => filtered.value.slice((safePage.value - 1) * props.pageSize, safePage.value * props.pageSize))
</script>

<template>
  <div class="case-library">
    <div class="filter-panel" aria-label="案例筛选">
      <div class="filter-row">
        <span class="filter-label">行业</span>
        <div class="chip-row is-scrollable" role="list">
          <a :href="buildHref('', scenario, 1)" class="chip" :class="{ 'is-active': !industry }" :aria-current="!industry ? 'true' : undefined">全部行业</a>
          <a
            v-for="i in industries"
            :key="i"
            :href="buildHref(i, scenario, 1)"
            class="chip"
            :class="{ 'is-active': industry === i }"
            :aria-current="industry === i ? 'true' : undefined"
          >{{ i }}</a>
        </div>
      </div>
      <div class="filter-row">
        <span class="filter-label">业务场景</span>
        <div class="chip-row is-scrollable">
          <a :href="buildHref(industry, '', 1)" class="chip" :class="{ 'is-active': !scenario }" :aria-current="!scenario ? 'true' : undefined">全部场景</a>
          <a
            v-for="s in scenarios"
            :key="s"
            :href="buildHref(industry, s, 1)"
            class="chip"
            :class="{ 'is-active': scenario === s }"
            :aria-current="scenario === s ? 'true' : undefined"
          >{{ s }}</a>
        </div>
      </div>
      <p class="req-note" style="margin-top: 12px">当前筛选条件已同步至地址栏，可直接分享或返回恢复；案例默认匿名脱敏展示。</p>
    </div>

    <div v-if="paged.length" class="card-grid" style="margin-top: 24px">
      <article v-for="c in paged" :key="c.key" class="card case-card">
        <div class="card-cover">
          <img v-if="c.cover" :src="c.cover" :alt="c.title + ' 案例封面'" loading="lazy" />
          <span v-else>{{ c.industry }}</span>
          <span class="cover-badge tag">{{ c.industry }}</span>
        </div>
        <h3>
          <a v-if="c.href" :href="c.href" style="color: inherit">{{ c.title }}</a>
          <template v-else>{{ c.title }}</template>
        </h3>
        <p v-if="c.scenario" style="font-size: 13px; color: #1553c7">业务场景：{{ c.scenario }}</p>
        <p v-if="c.summary" style="line-height: 24px">{{ c.summary }}</p>
        <div class="client-line">
          <img v-if="c.logo" :src="c.logo" :alt="c.clientDisplay + ' 标志'" style="height: 24px; width: auto" />
          <span class="status-pill" :class="c.anonymized ? 'status-neutral' : 'status-success'">
            {{ c.anonymized ? '匿名客户' : '已授权公开' }}
          </span>
          <span style="color: #17253d">{{ c.clientDisplay }}</span>
        </div>
        <div class="card-actions">
          <a v-if="c.href" :href="c.href" class="btn btn-outline btn-sm">查看方案详情</a>
          <a href="/contact" class="btn btn-primary btn-sm">咨询同类方案</a>
        </div>
      </article>
    </div>

    <div v-else class="empty-state" style="margin-top: 24px" data-testid="case-empty">
      <h3 style="color: #17253d">{{ cleanCases.length ? '当前筛选条件下暂无公开案例' : '暂未发布公开案例' }}</h3>
      <p>{{ cleanCases.length ? '您可以调整行业或业务场景条件，或清空筛选查看全部已发布案例。' : '相关客户案例整理后将及时发布，您也可以直接联系我们了解行业方案。' }}</p>
      <div style="display: flex; justify-content: center; gap: 12px; flex-wrap: wrap; margin-top: 16px">
        <a v-if="cleanCases.length" :href="basePath" class="btn btn-primary">重置筛选</a>
        <a href="/contact" class="btn btn-outline">咨询行业方案</a>
      </div>
    </div>

    <nav v-if="totalPages > 1" class="pagination" aria-label="案例分页">
      <a v-if="safePage > 1" :href="buildHref(industry, scenario, safePage - 1)" rel="prev">上一页</a>
      <template v-for="n in totalPages" :key="n">
        <span v-if="n === safePage" class="page-current" aria-current="page">{{ n }}</span>
        <a v-else :href="buildHref(industry, scenario, n)">{{ n }}</a>
      </template>
      <a v-if="safePage < totalPages" :href="buildHref(industry, scenario, safePage + 1)" rel="next">下一页</a>
    </nav>
  </div>
</template>

<style scoped>
.filter-panel {
  background: #ffffff;
  border: 1px solid #dce3ed;
  border-radius: 12px;
  padding: 20px;
}
.filter-row {
  display: flex;
  align-items: center;
  gap: 16px;
  margin-bottom: 12px;
}
.filter-label {
  flex: none;
  width: 64px;
  font-weight: 600;
  color: #17253d;
}
.client-line {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  font-size: 14px;
}
@media (max-width: 767px) {
  .filter-panel {
    padding: 16px;
  }
  .filter-row {
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
  }
  .filter-label {
    width: auto;
  }
}
</style>
