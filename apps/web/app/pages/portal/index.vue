<script setup lang="ts">
// 客户中心首页占位（UI-01-13 不在本任务范围）：已启用客户会话守卫与 no-store 禁共享缓存
definePageMeta({ middleware: 'portal-guard', name: 'portal-placeholder-home' })
useHead({ title: '客户中心入口（路由占位）', meta: [{ name: 'robots', content: 'noindex, nofollow, noarchive' }] })

const reqFetch = useRequestFetch()
const sessionRes = await reqFetch('/api/portal/session', { cache: 'no-store' }).catch(() => null) as Record<string, unknown> | null
const sessionData = ((sessionRes?.data || {}) as Record<string, unknown>) || {}
</script>

<template>
  <div>
    <header class="site-header dark-zone">
      <div class="container header-inner">
        <a href="/" class="brand">客户服务中心</a>
        <a href="/" class="btn btn-outline-light btn-sm">返回官网首页</a>
      </div>
    </header>
    <main id="main-content" class="container portal-placeholder-wrap">
      <div class="form-card">
        <span class="status-pill status-processing">客户会话守卫已通过</span>
        <h1 style="margin-top: 16px; font-size: 28px">客户中心路由占位页</h1>
        <div class="alert alert-info" style="margin-top: 16px">
          本任务仅交付官网公开端，客户中心业务页面（UI-01-13、UI-01-25～27 等）不在实现范围内。此占位页用于验证：<strong>客户域会话守卫、realm=customer 校验、会话级隔离与 Cache-Control: no-store 禁共享缓存</strong>。
        </div>
        <dl style="display: grid; grid-template-columns: 120px 1fr; gap: 10px; font-size: 14px; margin: 20px 0">
          <dt style="color: #52617a">会话身份域</dt>
          <dd style="margin: 0">{{ sessionData.realm || 'customer' }}</dd>
          <dt style="color: #52617a">客户企业 ID</dt>
          <dd style="margin: 0; font-family: monospace">{{ sessionData.customer_id || '—' }}</dd>
          <dt style="color: #52617a">缓存策略</dt>
          <dd style="margin: 0">Cache-Control: no-store, private</dd>
        </dl>
        <p class="req-note">正式菜单开放规则为「服务端 portal_policy 开放配置 ∩ 当前成员权限 ∩ 模块已交付」（PRODUCT.md DIFF-D-02），在后续客户中心任务中接入。</p>
        <div style="display: flex; gap: 10px; flex-wrap: wrap; margin-top: 14px">
          <a href="/portal/projects" class="btn btn-primary btn-sm" data-test="portal-home-projects-link">我的项目（UI-04-09）</a>
          <a href="/portal/contracts" class="btn btn-outline btn-sm" data-test="portal-home-contracts-link">我的合同（UI-03-07）</a>
          <a href="/portal/tickets" class="btn btn-primary btn-sm" data-test="portal-home-tickets-link">我的工单（UI-05-01）</a>
          <a href="/portal/tickets/new" class="btn btn-outline btn-sm" data-test="portal-home-ticket-new-link">提交报障（UI-05-02）</a>
          <a href="/portal/invoices" class="btn btn-outline btn-sm" data-test="portal-home-invoices-link">我的发票（UI-06-11）</a>
          <a href="/portal/ai-assistant" class="btn btn-primary btn-sm" data-test="portal-home-ai-link">智能服务（AI）</a>
        </div>
      </div>
    </main>
  </div>
</template>
