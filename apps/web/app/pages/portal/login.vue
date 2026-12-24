<script setup lang="ts">
// 客户登录页路由占位（UI-09-05 不在本任务范围）：承接守卫跳转并校验 return_path 防开放重定向
definePageMeta({ name: 'portal-placeholder-login' })
useHead({ title: '客户登录入口（路由占位）', meta: [{ name: 'robots', content: 'noindex, nofollow, noarchive' }] })

const route = useRoute()
const rawReturn = typeof route.query.return_path === 'string' ? route.query.return_path : '/portal'
const safeReturn = rawReturn.startsWith('/') && !rawReturn.startsWith('//') && !rawReturn.includes('\\') ? rawReturn : '/portal'
const isRegisterMode = route.query.mode === 'register'
</script>

<template>
  <div>
    <header class="site-header dark-zone">
      <div class="container header-inner">
        <a href="/" class="brand">客户账号入口</a>
        <a href="/" class="btn btn-outline-light btn-sm">返回官网首页</a>
      </div>
    </header>
    <main id="main-content" class="container portal-placeholder-wrap">
      <div class="login-card">
        <span class="status-pill status-neutral">{{ isRegisterMode ? '客户注册占位' : '客户登录占位' }}</span>
        <h1 style="font-size: 26px; margin-top: 14px">{{ isRegisterMode ? '客户注册暂未在本批次开放' : '客户登录入口（占位说明）' }}</h1>
        <div v-if="isRegisterMode" class="alert alert-warn" style="margin-top: 16px">
          客户自助注册与后台审核关联流程属模块 09（PRODUCT.md TBD-05 顺延范围），不在本次官网公开端任务内实现。
        </div>
        <p v-else style="color: #52617a; line-height: 24px">
          正式客户登录页（UI-09-05）不属于本次 Nuxt 官网公开端任务范围。当前页面用于承接 <code>/portal</code> 受保护路由守卫的安全跳转，并验证登录区禁止共享缓存。
        </p>
        <dl style="font-size: 13px; background: #f3f6fb; padding: 12px; border-radius: 6px; margin: 16px 0">
          <dt style="color: #52617a">安全回跳地址（已过滤外部跳转）</dt>
          <dd style="margin: 4px 0 0; font-family: monospace; word-break: break-all">{{ safeReturn }}</dd>
        </dl>
        <div style="display: flex; flex-wrap: wrap; gap: 12px">
          <a :href="safeReturn" class="btn btn-outline">测试受保护目标跳转</a>
          <a href="/" class="btn btn-primary">返回官网首页</a>
        </div>
      </div>
    </main>
  </div>
</template>
