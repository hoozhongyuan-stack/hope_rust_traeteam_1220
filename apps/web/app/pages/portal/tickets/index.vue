<script setup lang="ts">
// UI-05-01 我的工单（客户门户入口：进度查看、状态筛选、游标加载更多、披露 scope 说明、提交报障入口；no-store）
import { computed, ref } from 'vue'
import {
  PORTAL_SLA_FACTS,
  formatPortalBeijing,
  normalizePortalTicketList,
  portalAutoCloseText,
  portalPageMeta,
  portalTicketBadgeClass,
  portalTicketStatusLabel,
  portalHttpErrorView,
  type PortalTicketListItem,
  type PortalTicketErrorView,
} from '#shared/utils/ticket-portal'
import { usePortalTicketClient } from '../../../composables/usePortalTicketClient'

definePageMeta({ middleware: 'portal-guard' })
useHead({
  title: '我的工单 · 客户中心',
  meta: [{ name: 'robots', content: 'noindex, nofollow' }],
})

const items = ref<PortalTicketListItem[]>([])
const hasMore = ref(false)
const nextCursor = ref<string | null>(null)
const loading = ref(false)
const loadingMore = ref(false)
const error = ref<PortalTicketErrorView | null>(null)
const statusFilter = ref('')

const { transport, initIdentityKey, checkIdentitySwitch } = usePortalTicketClient(async () => {
  items.value = []
  hasMore.value = false
  nextCursor.value = null
  error.value = null
  await loadList('reset')
})

const filteredItems = computed(() =>
  statusFilter.value ? items.value.filter((x) => x.status === statusFilter.value) : items.value,
)

async function loadList(mode: 'reset' | 'more' = 'reset') {
  if (mode === 'more') {
    if (loadingMore.value || !hasMore.value || !nextCursor.value) return
    loadingMore.value = true
  } else {
    loading.value = true
    nextCursor.value = null
    hasMore.value = false
  }
  error.value = null
  try {
    const q = new URLSearchParams({ limit: '10' })
    if (mode === 'more' && nextCursor.value) q.set('cursor', nextCursor.value)
    const res = await transport.read<{ items?: unknown[] }>(`/api/portal/tickets?${q.toString()}`)
    const pageItems = normalizePortalTicketList(res.data?.items)
    items.value = mode === 'more' ? [...items.value, ...pageItems] : pageItems
    const meta = portalPageMeta({ page: res.page, meta: res.meta })
    hasMore.value = meta.hasMore
    nextCursor.value = meta.nextCursor
  } catch (err) {
    error.value = portalHttpErrorView(err)
  } finally {
    loading.value = false
    loadingMore.value = false
  }
}

await initIdentityKey()
await loadList('reset')
</script>

<template>
  <main class="container portal-tickets-page" data-test="portal-tickets-page" data-ui-code="UI-05-01">
    <div class="page-top">
      <div>
        <p class="crumb"><NuxtLink to="/portal">客户中心</NuxtLink> / 工单服务</p>
        <h1>我的工单</h1>
        <p class="subtitle">查看服务受理与处理进度、补充资料、确认解决方案与评价。</p>
      </div>
      <div class="top-actions">
        <NuxtLink to="/portal/tickets/new" class="btn btn-primary" data-test="portal-go-new">提交报障</NuxtLink>
        <button type="button" class="btn btn-outline" :disabled="loading" data-test="portal-tickets-refresh" @click="loadList('reset')">刷新列表</button>
      </div>
    </div>

    <div class="policy-grid">
      <section class="info-card" data-test="portal-scope-policy">
        <h2>披露范围与隐私说明</h2>
        <p>仅展示按您当前企业成员身份、站点准入与服务端披露范围（scope）开放的工单。内部备注、内部分派意见与内部处理记录绝不向客户门户展示。</p>
      </section>
      <section class="info-card" data-test="portal-sla-policy">
        <h2>服务时限与自动关闭说明</h2>
        <p>
          工作日 {{ PORTAL_SLA_FACTS.workWindow }} 计时（合同日历优先）；达 {{ PORTAL_SLA_FACTS.warnPercent }}% 内部预警、超时升级主管。
          默认首响/解决：{{ PORTAL_SLA_FACTS.defaultTargets.map((t) => `${t.label} ${t.reply}/${t.resolve}`).join('；') }}。
        </p>
        <p>{{ portalAutoCloseText() }}关闭后 7 个自然日内同问题可申请重开（不重复扣次）。</p>
      </section>
    </div>

    <section class="list-card">
      <div class="filter-row">
        <label for="portal-status-filter">当前已加载工单状态筛选</label>
        <select id="portal-status-filter" v-model="statusFilter" data-test="portal-status-filter">
          <option value="">全部状态（当前已加载 {{ items.length }} 条）</option>
          <option value="new">待受理</option>
          <option value="queued">待接单</option>
          <option value="working">处理中</option>
          <option value="input">待补充信息</option>
          <option value="verify">待确认方案</option>
          <option value="closed">已关闭</option>
          <option value="cancelled">已取消</option>
        </select>
      </div>

      <div v-if="error" class="error-box" role="alert" data-test="portal-tickets-error" :data-error-kind="error.kind">
        <strong>{{ error.title }}</strong>
        <p>{{ error.detail }}</p>
        <div class="inline-actions">
          <button type="button" class="btn btn-outline btn-sm" data-test="portal-tickets-retry" @click="loadList('reset')">重新加载</button>
          <NuxtLink v-if="error.kind === 'forbidden'" to="/portal/login" class="btn btn-primary btn-sm">重新登录</NuxtLink>
        </div>
      </div>

      <div v-else-if="loading" class="loading-box" data-test="portal-tickets-loading">正在加载我的工单…</div>

      <template v-else>
        <div v-if="!filteredItems.length" class="empty-box" data-test="portal-tickets-empty">
          <p>{{ items.length ? '当前已加载列表中没有该状态的工单，可调整筛选或加载更多。' : '当前还没有可见的工单记录。' }}</p>
          <NuxtLink to="/portal/tickets/new" class="btn btn-primary">立即提交报障</NuxtLink>
        </div>

        <div v-else class="ticket-table-wrap" data-test="portal-ticket-table">
          <table class="ticket-table">
            <thead>
              <tr>
                <th scope="col">工单编号</th>
                <th scope="col">标题</th>
                <th scope="col">提交时间</th>
                <th scope="col">当前状态</th>
                <th scope="col">操作</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="t in filteredItems" :key="t.id" :data-test="`portal-ticket-row-${t.ticket_no}`">
                <td class="mono">{{ t.ticket_no }}</td>
                <td class="title-cell">{{ t.title }}</td>
                <td>{{ formatPortalBeijing(t.submitted_at) }}</td>
                <td><span class="status-pill" :class="portalTicketBadgeClass(t.status)">{{ portalTicketStatusLabel(t.status) }}</span></td>
                <td>
                  <NuxtLink :to="`/portal/tickets/${t.id}`" class="btn btn-outline btn-sm" :data-test="`portal-view-${t.ticket_no}`">查看进度</NuxtLink>
                </td>
              </tr>
            </tbody>
          </table>
        </div>

        <div class="list-footer">
          <span>已加载 {{ items.length }} 条</span>
          <button
            v-if="hasMore && nextCursor"
            type="button"
            class="btn btn-outline btn-sm"
            :disabled="loadingMore"
            data-test="portal-tickets-load-more"
            @click="loadList('more')"
          >{{ loadingMore ? '加载中…' : '加载更多' }}</button>
        </div>
      </template>
    </section>
  </main>
</template>

<style scoped>
.portal-tickets-page {
  padding-top: 24px;
  padding-bottom: 48px;
}
.page-top {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  flex-wrap: wrap;
  gap: 16px;
  margin-bottom: 20px;
}
.crumb {
  font-size: 13px;
  color: #5b6b7f;
  margin-bottom: 6px;
}
.crumb a {
  color: #1d64d8;
  text-decoration: none;
}
h1 {
  font-size: 26px;
  margin: 0 0 6px;
}
.subtitle {
  color: #5b6b7f;
  margin: 0;
}
.top-actions {
  display: flex;
  gap: 10px;
  flex-wrap: wrap;
}
.top-actions a,
.empty-box a {
  text-decoration: none;
}
.policy-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 14px;
  margin-bottom: 18px;
}
.info-card {
  background: #f6f9ff;
  border: 1px solid #dbe7ff;
  border-radius: 10px;
  padding: 14px 16px;
}
.info-card h2 {
  font-size: 15px;
  margin: 0 0 8px;
}
.info-card p {
  font-size: 13px;
  line-height: 1.7;
  color: #3f4f63;
  margin: 0 0 6px;
}
.list-card {
  background: #fff;
  border: 1px solid #e3e8ef;
  border-radius: 12px;
  padding: 18px;
}
.filter-row {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
  margin-bottom: 14px;
  font-size: 14px;
}
.filter-row select {
  padding: 7px 10px;
  border: 1px solid #cfd8e3;
  border-radius: 6px;
}
.ticket-table-wrap {
  overflow-x: auto;
}
.ticket-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 14px;
}
.ticket-table th,
.ticket-table td {
  text-align: left;
  padding: 12px 10px;
  border-bottom: 1px solid #edf0f5;
}
.ticket-table th {
  color: #55657a;
  font-weight: 600;
  background: #fafbfd;
}
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-size: 13px;
}
.title-cell {
  max-width: 360px;
}
.empty-box,
.loading-box,
.error-box {
  padding: 28px 16px;
  text-align: center;
  border-radius: 8px;
  background: #fafbfd;
  line-height: 1.7;
}
.error-box {
  background: #fff5f5;
  border: 1px solid #ffd1d1;
  color: #a13232;
}
.inline-actions {
  display: flex;
  gap: 10px;
  justify-content: center;
  margin-top: 10px;
}
.inline-actions a {
  text-decoration: none;
}
.list-footer {
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin-top: 14px;
  font-size: 13px;
  color: #6b7a90;
}
@media (max-width: 860px) {
  .policy-grid {
    grid-template-columns: 1fr;
  }
}
</style>
