<script setup lang="ts">
import { clearError } from '#app'
defineProps<{ error: { statusCode?: number; message?: string } }>()
useHead({ title: '页面不可用', meta: [{ name: 'robots', content: 'noindex, nofollow' }] })
</script>

<template>
  <div class="status-page">
    <div class="container">
      <div class="status-card">
        <span class="status-code-badge">HTTP {{ error.statusCode || 500 }}</span>
        <h1>页面暂时无法显示</h1>
        <p style="color: #52617a">请稍后重试，或返回网站首页继续浏览。</p>
        <div style="margin-top: 24px; display: flex; gap: 12px">
          <button type="button" class="btn btn-primary" @click="clearError({ redirect: '/' })">返回首页</button>
          <button type="button" class="btn btn-outline" @click="clearError()">重试当前页</button>
        </div>
      </div>
    </div>
  </div>
</template>
