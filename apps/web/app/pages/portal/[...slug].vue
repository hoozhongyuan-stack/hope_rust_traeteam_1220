<script setup lang="ts">
// 客户中心任意子路径受保护占位：统一走客户会话守卫，禁止共享缓存
definePageMeta({ middleware: 'portal-guard', name: 'portal-placeholder-subpath' })
useHead({ title: '客户中心子路径占位', meta: [{ name: 'robots', content: 'noindex, nofollow, noarchive' }] })

const route = useRoute()
</script>

<template>
  <div>
    <header class="site-header dark-zone">
      <div class="container header-inner">
        <a href="/" class="brand">客户服务中心</a>
        <a href="/portal" class="btn btn-outline-light btn-sm">客户中心入口占位</a>
      </div>
    </header>
    <main id="main-content" class="container portal-placeholder-wrap">
      <div class="form-card">
        <span class="status-pill status-processing">受保护路由已鉴权</span>
        <h1 style="margin-top: 16px; font-size: 26px">客户中心子路径占位</h1>
        <p style="color: #52617a">
          路径 <code>{{ route.path }}</code> 已由客户会话守卫保护（匿名访问会被重定向至 <code>/portal/login</code>）。具体业务页面不在本次任务范围内，未做实现。
        </p>
        <a href="/" class="btn btn-primary" style="margin-top: 16px">返回官网首页</a>
      </div>
    </main>
  </div>
</template>
