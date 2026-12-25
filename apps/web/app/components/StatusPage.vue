<script setup lang="ts">
// UI-01-12 / REQ-01-1.2/1.3：维护、停用、下架、404 与域名不可用状态页（绝不渲染提交按钮）
import { computed } from 'vue'

const props = withDefaults(
  defineProps<{
    variant: 'site_unavailable' | 'page_unavailable' | 'upstream_error'
    host: string
    path?: string
    brandName?: string
    contacts?: { phones?: string[]; emails?: string[]; addresses?: string[] } | null
    httpStatus?: number
    code?: string
    showHomeLink?: boolean
  }>(),
  {
    path: '/',
    brandName: '',
    contacts: null,
    httpStatus: 404,
    code: '',
    showHomeLink: false,
  },
)

const statusTitle = computed(() => {
  if (props.variant === 'page_unavailable') return '页面不存在或已下架'
  if (props.variant === 'upstream_error') return '服务暂时不可用'
  return '站点暂未开放访问'
})

const statusDesc = computed(() => {
  if (props.variant === 'page_unavailable') {
    return '您访问的页面可能已被下架、调整路径或尚未公开发布。您可以返回首页浏览最新公开内容，或通过下方联系方式与我们联系。'
  }
  if (props.variant === 'upstream_error') {
    return '内容服务正在恢复中，请稍后刷新重试。您的浏览器不会加载到过期的草稿或已撤权内容。'
  }
  return '当前访问域名对应的站点处于维护、停用、尚未发布或域名未开放状态，暂时无法展示公开页面。本站不会展示其他站点的品牌或内容。'
})

const badgeText = computed(() => {
  if (props.variant === 'page_unavailable') return `HTTP 404 · ${props.code || '01_001_PAGE'}`
  return `HTTP ${props.httpStatus || 409} · ${props.code || 'SITE_UNAVAILABLE'}`
})

const showBrandHeader = computed(() => props.variant === 'page_unavailable' && Boolean(props.brandName))
const phones = computed(() => (props.variant === 'site_unavailable' ? [] : props.contacts?.phones || []))
const emails = computed(() => (props.variant === 'site_unavailable' ? [] : props.contacts?.emails || []))
const addresses = computed(() => (props.variant === 'site_unavailable' ? [] : props.contacts?.addresses || []))

function reloadPage() {
  if (typeof window !== 'undefined') window.location.reload()
}
</script>

<template>
  <div class="status-page" data-ui-code="UI-01-12" :data-status-kind="variant">
    <div class="container">
      <div class="status-card">
        <!-- 品牌头（仅在本站公开首页可读时展示本站品牌，绝不跨站借用） -->
        <div v-if="showBrandHeader" style="display: flex; align-items: center; gap: 10px; margin-bottom: 24px">
          <span class="brand-mark" aria-hidden="true">{{ (brandName || '站').slice(0, 1) }}</span>
          <strong style="font-size: 20px; color: #17253d">{{ brandName }}</strong>
        </div>

        <span class="status-code-badge">{{ badgeText }}</span>
        <h1>{{ statusTitle }}</h1>
        <p style="font-size: 16px; line-height: 26px; color: #52617a; margin-top: 12px">{{ statusDesc }}</p>

        <p v-if="variant === 'site_unavailable' && host" class="req-note" style="margin-top: 12px">
          当前请求域名：<code style="font-size: 13px">{{ host }}</code>
        </p>

        <ul v-if="phones.length || emails.length || addresses.length" class="contact-list" aria-label="公开联系方式">
          <li v-for="p in phones" :key="'p' + p">
            <span aria-hidden="true">☎</span><span>咨询热线：</span><a :href="'tel:' + p.replace(/[^0-9+]/g, '')">{{ p }}</a>
          </li>
          <li v-for="e in emails" :key="'e' + e">
            <span aria-hidden="true">@</span><span>电子邮箱：</span><a :href="'mailto:' + e">{{ e }}</a>
          </li>
          <li v-if="addresses.length"><span aria-hidden="true">⌂</span><span>办公地址：{{ addresses[0] }}</span></li>
        </ul>
        <p v-else-if="variant === 'site_unavailable'" class="req-note" style="margin-top: 16px">
          公开联系渠道将在站点恢复开放后重新展示；当前状态页已关闭所有表单提交与预约写入。
        </p>

        <div style="display: flex; flex-wrap: wrap; gap: 12px; margin-top: 24px">
          <a v-if="variant === 'page_unavailable' && showHomeLink" href="/" class="btn btn-primary">返回首页</a>
          <a v-if="variant === 'page_unavailable'" href="/contact" class="btn btn-outline">联系与预约入口</a>
          <a v-if="variant === 'page_unavailable'" href="/products" class="btn btn-secondary">浏览产品中心</a>
          <button v-if="variant === 'upstream_error'" type="button" class="btn btn-primary" @click="reloadPage">刷新重试</button>
        </div>
      </div>
    </div>
  </div>
</template>
