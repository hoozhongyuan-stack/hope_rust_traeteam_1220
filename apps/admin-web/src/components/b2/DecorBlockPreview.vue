<script setup lang="ts">
import type { RowBlock } from '@/lib/b2Catalog'

defineProps<{
  block: RowBlock
  theme: { bg: string; title: string; text: string; accent: string; dark: boolean }
  compact?: boolean
}>()

function safeHref(link: string): string | null {
  const t = (link || '').trim()
  return t.startsWith('/') && !t.startsWith('//') && !t.toLowerCase().startsWith('javascript:') ? t : null
}
</script>

<template>
  <div class="decor-block" :class="{ h5: compact }" :style="{ background: theme.bg, color: theme.text }">
    <template v-if="block.component === 'hero'">
      <h2 :style="{ color: theme.title, fontSize: compact ? '24px' : '32px', lineHeight: 1.25, margin: '0 0 12px' }">{{ block.props.title || '主视觉标题' }}</h2>
      <p style="margin: 0 0 18px; line-height: 1.6">{{ block.props.subtitle || '' }}</p>
      <span
        v-if="safeHref(block.props.link || '/')"
        class="hero-btn"
        :style="{ background: theme.accent, color: theme.dark ? '#08162F' : '#FFFFFF' }"
      >{{ block.props.buttonText || '立即咨询' }}</span>
      <span v-else class="hero-btn" :style="{ background: theme.accent, color: theme.dark ? '#08162F' : '#FFFFFF' }">{{ block.props.buttonText || '立即咨询' }}</span>
    </template>

    <template v-else-if="block.component === 'rich'">
      <h3 v-if="block.props.title" :style="{ color: theme.title, margin: '0 0 8px', fontSize: '20px' }">{{ block.props.title }}</h3>
      <p style="margin: 0; line-height: 1.7; white-space: pre-wrap">{{ block.props.text }}</p>
    </template>

    <template v-else-if="block.component === 'product_list'">
      <h3 :style="{ color: theme.title, fontSize: '20px', margin: '0 0 12px' }">{{ block.props.title || '产品中心' }}</h3>
      <div class="mini-grid">
        <div v-for="i in 3" :key="i" class="mini-card" :style="{ borderColor: theme.dark ? 'rgba(255,255,255,0.16)' : '#E2E8F0' }">
          <strong :style="{ color: theme.title }">产品 / 方案 {{ i }}</strong>
          <div style="font-size: 12px; margin-top: 6px">{{ block.props.priceNote || '公开价 / 面议咨询' }}</div>
          <div style="font-size: 12px; margin-top: 6px; opacity: 0.8">仅展示对外价格模式，不含内部底价</div>
        </div>
      </div>
    </template>

    <template v-else-if="block.component === 'case_list'">
      <h3 :style="{ color: theme.title, fontSize: '20px', margin: '0 0 12px' }">{{ block.props.title || '客户案例' }}</h3>
      <div class="mini-grid">
        <div v-for="i in 3" :key="i" class="mini-card" :style="{ borderColor: theme.dark ? 'rgba(255,255,255,0.16)' : '#E2E8F0' }">
          <div class="cover-16-9" :style="{ background: theme.dark ? 'rgba(255,255,255,0.08)' : '#EDF2FA' }">16:9 案例封面</div>
          <div style="font-size: 12px; margin-top: 6px">{{ block.props.anonymousText || '案例摘要（按公开授权展示）' }}</div>
        </div>
      </div>
    </template>

    <template v-else-if="block.component === 'form_block'">
      <h3 :style="{ color: theme.title, fontSize: '20px', margin: '0 0 10px' }">{{ block.props.title || '预约咨询' }}</h3>
      <div class="form-placeholder">
        <div>姓名 / 企业 / 联系方式（由已启用表单字段定义驱动）</div>
        <div class="muted" style="margin-top: 6px; font-size: 12px">绑定表单 ID：{{ block.props.formId || '未指定（正式前台仅绑定已启用 active 表单）' }}</div>
      </div>
    </template>

    <template v-else-if="block.component === 'footer'">
      <div :style="{ color: theme.title, fontWeight: 600 }">{{ block.props.company || '公司名称' }}</div>
      <div style="font-size: 13px; margin-top: 4px">{{ block.props.phoneText || '' }}</div>
      <div style="font-size: 12px; margin-top: 6px; opacity: 0.8">{{ block.props.copyrightText || '' }}</div>
    </template>

    <template v-else>
      <strong :style="{ color: theme.title }">兼容保留组件：{{ block.component }}</strong>
      <pre class="mono" style="margin: 6px 0 0; font-size: 12px; white-space: pre-wrap">{{ JSON.stringify(block.props) }}</pre>
    </template>
  </div>
</template>

<style scoped>
.decor-block {
  padding: 24px;
  border-bottom: 1px solid rgba(120, 140, 170, 0.16);
  transition: background 160ms ease;
}
.decor-block.h5 {
  padding: 18px 16px;
}
.hero-btn {
  display: inline-block;
  padding: 8px 18px;
  border-radius: 6px;
  font-weight: 600;
  font-size: 14px;
}
.mini-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
  gap: 12px;
}
.mini-card {
  border: 1px solid;
  border-radius: 8px;
  padding: 12px;
}
.cover-16-9 {
  aspect-ratio: 16 / 9;
  border-radius: 6px;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 12px;
  color: #64748b;
}
.form-placeholder {
  background: rgba(255, 255, 255, 0.85);
  color: #33425e;
  padding: 14px;
  border-radius: 8px;
  font-size: 13px;
}
</style>
