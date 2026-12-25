<script setup lang="ts">
// REQ-01-1.4 装修快照渲染器：白名单组件、双端覆盖、防 XSS、减少动态效果可读
import { computed } from 'vue'
import type { PublicFormDefinition, Terminal } from '#shared/types/cms'
import { safeHref, sanitizeRichHtml } from '#shared/utils/html'
import { blockAnchorId, isChromeBlock, normalizeBlocks, str } from '#shared/utils/snapshot'
import { sanitizePublicArticles, sanitizePublicCases, sanitizePublicProducts } from '#shared/utils/content'
import LeadForm from './LeadForm.vue'

const props = withDefaults(
  defineProps<{
    blocks: unknown
    terminal?: Terminal
    skipChrome?: boolean
    heroAsH1?: boolean
    pagePath?: string
    contacts?: { phones?: string[]; emails?: string[] }
    serverTime?: string
    campaignId?: string
    channel?: string
    productHint?: string
    leadFormInitial?: Record<string, PublicFormDefinition | null>
    compactLists?: boolean
  }>(),
  {
    terminal: 'pc',
    skipChrome: true,
    heroAsH1: false,
    pagePath: '/',
    contacts: undefined,
    serverTime: undefined,
    campaignId: '',
    channel: '',
    productHint: '',
    leadFormInitial: undefined,
    compactLists: true,
  },
)

const normalized = computed(() =>
  normalizeBlocks(props.blocks, props.terminal).filter((b) => (props.skipChrome ? !isChromeBlock(b.component) : true)),
)

const firstHeroIndex = computed(() => normalized.value.findIndex((b) => b.component.toLowerCase() === 'hero'))

function isFirstHero(index: number): boolean {
  return props.heroAsH1 && index === firstHeroIndex.value
}

function listItems(p: Record<string, unknown>, keys: string[]): Array<Record<string, unknown>> {
  for (const k of keys) {
    const v = p[k]
    if (Array.isArray(v)) return v.filter((x): x is Record<string, unknown> => Boolean(x) && typeof x === 'object')
  }
  return []
}

function itemTitle(it: Record<string, unknown>): string {
  return str(it.title, 160) || str(it.name, 160) || str(it.heading, 160)
}

function itemText(it: Record<string, unknown>): string {
  return str(it.text, 500) || str(it.description, 500) || str(it.summary, 500) || str(it.desc, 500)
}

function faqItems(p: Record<string, unknown>) {
  return listItems(p, ['items', 'faqs', 'list']).map((it, i) => ({
    key: `faq-${i}`,
    q: str(it.question, 200) || str(it.q, 200) || itemTitle(it),
    a: str(it.answer, 2000) || str(it.a, 2000) || itemText(it),
  })).filter((x) => x.q)
}

function richHtml(p: Record<string, unknown>): string {
  const rawHtml = str(p.html, 60000) || str(p.rich_text, 60000)
  if (rawHtml) return sanitizeRichHtml(rawHtml)
  const content = str(p.content, 60000)
  if (content) return sanitizeRichHtml(content)
  const text = str(p.text, 20000)
  if (text) return text.split(/\n+/).filter(Boolean).map((line) => `<p>${line.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')}</p>`).join('')
  return ''
}

const headingAnchorId = blockAnchorId

const sectionAnchors = computed(() => {
  const out: Array<{ id: string; label: string }> = []
  const anchorComponents = new Set([
    'rich', 'rich_text', 'features', 'feature_grid', 'advantages', 'product_list', 'case_list',
    'news_list', 'article_list', 'faq', 'faq_list', 'metrics', 'stats', 'numbers',
  ])
  normalized.value.forEach((b, i) => {
    const p = b.props
    const c = b.component.toLowerCase()
    const t = str(p.title, 80)
    if (!t || !anchorComponents.has(c)) return
    if ((c === 'rich' || c === 'rich_text') && p.show_heading === false) return
    out.push({ id: headingAnchorId(t, i), label: t })
  })
  return out
})

defineExpose({ sectionAnchors })

const themeIsDark = (p: Record<string, unknown>, fallback = false) => {
  const t = str(p.theme, 30).toLowerCase()
  if (t === 'dark' || t === '深蓝科技') return true
  if (t === 'light' || t === '白色') return false
  return fallback
}
</script>

<template>
  <div class="snapshot-blocks">
    <template v-for="(b, i) in normalized" :key="i">
      <!-- Hero 品牌首屏：正文立即可见，右侧仅一组视觉图形 -->
      <section
        v-if="b.component.toLowerCase() === 'hero'"
        class="hero-section dark-zone"
        :id="'blk-' + i"
      >
        <div class="container hero-grid">
          <div class="hero-copy">
            <span v-if="b.props.eyebrow || b.props.tagline || b.props.badge" class="hero-eyebrow">
              {{ str(b.props.eyebrow, 60) || str(b.props.tagline, 60) || str(b.props.badge, 60) }}
            </span>
            <h1 v-if="isFirstHero(i)" class="hero-title">{{ str(b.props.title, 200) || str(b.props.heading, 200) || str(b.props.text, 200) }}</h1>
            <h2 v-else class="hero-title" style="font-size: 44px; line-height: 56px">{{ str(b.props.title, 200) || str(b.props.heading, 200) || str(b.props.text, 200) }}</h2>
            <p v-if="str(b.props.description, 600) || str(b.props.subtitle, 600) || str(b.props.intro, 600) || (b.props.title && b.props.text)" class="hero-desc">
              {{ str(b.props.description, 600) || str(b.props.subtitle, 600) || str(b.props.intro, 600) || (b.props.title ? str(b.props.text, 600) : '') }}
            </p>
            <div class="hero-actions">
              <a
                :href="safeHref(b.props.primary_href || b.props.cta_href || b.props.primary_url) || '/contact?intent=demo'"
                class="btn btn-cta"
              >{{ str(b.props.primary_text, 30) || str(b.props.cta_text, 30) || '预约演示' }}</a>
              <a
                :href="safeHref(b.props.secondary_href || b.props.secondary_url) || '/products'"
                class="btn btn-outline-light"
                style="height: 48px; min-height: 48px; font-size: 16px"
              >{{ str(b.props.secondary_text, 30) || '了解产品' }}</a>
            </div>
          </div>
          <div class="hero-visual" :class="{ 'hero-fade-in': b.props.animate !== false && terminal === 'pc' }">
            <div class="hero-visual-card">
              <img
                v-if="safeHref(b.props.image || b.props.cover || b.props.image_url, { allowHash: false, allowMailTel: false })"
                :src="safeHref(b.props.image || b.props.cover || b.props.image_url, { allowHash: false, allowMailTel: false })"
                :alt="str(b.props.image_alt, 120) || str(b.props.title, 120) || '产品主视觉'"
                class="hero-cover-img"
                style="border-radius: 12px; max-height: 280px; object-fit: contain"
              />
              <template v-else>
                <!-- 一组等距线框/节点立体主视觉（纯内联 SVG，无外部字体或图片请求） -->
                <svg viewBox="0 0 480 300" role="img" :aria-label="(str(b.props.title, 80) || '软件平台') + ' 架构示意图'">
                  <defs>
                    <linearGradient id="heroCubeGrad" x1="0" y1="0" x2="1" y2="1">
                      <stop offset="0%" stop-color="#54e3ed" stop-opacity="0.45" />
                      <stop offset="100%" stop-color="#1553c7" stop-opacity="0.15" />
                    </linearGradient>
                    <radialGradient id="heroGlow" cx="50%" cy="50%" r="50%">
                      <stop offset="0%" stop-color="#54e3ed" stop-opacity="0.35" />
                      <stop offset="100%" stop-color="#54e3ed" stop-opacity="0" />
                    </radialGradient>
                  </defs>
                  <ellipse cx="240" cy="160" rx="210" ry="130" fill="url(#heroGlow)" />
                  <!-- 透视网格 -->
                  <g stroke="#54e3ed" stroke-opacity="0.14" stroke-width="1">
                    <path d="M40 250 L240 160 L440 250 M80 270 L240 200 L400 270 M20 225 L240 125 L460 225 M90 280 L420 180 M390 280 L60 180" fill="none" />
                  </g>
                  <!-- 立体产品截面立方体 -->
                  <g stroke="#54e3ed" stroke-width="1.75" fill="url(#heroCubeGrad)">
                    <polygon points="240,52 340,104 240,156 140,104" />
                    <polygon points="140,104 240,156 240,250 140,198" fill-opacity="0.75" />
                    <polygon points="240,156 340,104 340,198 240,250" fill-opacity="0.9" />
                  </g>
                  <g stroke="#86f2f8" stroke-opacity="0.55" stroke-width="1">
                    <path d="M240 82 L310 118 M240 106 L310 142 M240 130 L310 166" fill="none" />
                    <path d="M165 126 L218 156 M165 150 L218 180 M262 162 L315 130 M262 186 L315 154" fill="none" />
                  </g>
                  <!-- 外围业务节点连线 -->
                  <g stroke="#54e3ed" stroke-opacity="0.5" stroke-dasharray="4 4" fill="none">
                    <path d="M140 104 L78 70 M340 104 L402 70 M140 198 L78 232 M340 198 L402 232 M240 52 L240 18" />
                  </g>
                  <g fill="#08162f" stroke="#54e3ed" stroke-width="2">
                    <circle cx="74" cy="68" r="12" />
                    <circle cx="406" cy="68" r="12" />
                    <circle cx="74" cy="234" r="12" />
                    <circle cx="406" cy="234" r="12" />
                    <circle cx="240" cy="18" r="9" />
                  </g>
                  <g fill="#86f2f8" font-size="12" font-family="sans-serif" text-anchor="middle">
                    <text x="74" y="50">获客</text>
                    <text x="406" y="50">CRM</text>
                    <text x="74" y="266">交付</text>
                    <text x="406" y="266">服务</text>
                    <text x="240" y="278" fill="#54e3ed">统一经营平台</text>
                  </g>
                </svg>
              </template>
            </div>
          </div>
        </div>
      </section>

      <!-- 富文本区块（服务端 + 渲染端双重清洗 XSS） -->
      <section
        v-else-if="['rich', 'rich_text'].includes(b.component.toLowerCase())"
        class="section"
        :class="{ 'section-dark': themeIsDark(b.props) }"
        :id="headingAnchorId(str(b.props.title, 80), i) || 'blk-' + i"
      >
        <div class="container">
          <h2 v-if="b.props.title && b.props.show_heading !== false" class="section-title">{{ str(b.props.title, 120) }}</h2>
          <div
            class="article-body"
            :style="themeIsDark(b.props) ? 'color: #e6efff; max-width: 900px' : ''"
            v-html="richHtml(b.props)"
          />
        </div>
      </section>

      <!-- 核心优势/特性栅格 -->
      <section
        v-else-if="['features', 'feature_grid', 'advantages'].includes(b.component.toLowerCase())"
        class="section section-alt"
        :id="headingAnchorId(str(b.props.title, 80), i) || 'blk-' + i"
      >
        <div class="container">
          <div class="section-head">
            <h2 v-if="b.props.title" class="section-title">{{ str(b.props.title, 120) }}</h2>
            <p v-if="b.props.subtitle || b.props.description || b.props.summary" class="section-summary">
              {{ str(b.props.subtitle, 300) || str(b.props.description, 300) || str(b.props.summary, 300) }}
            </p>
          </div>
          <div class="card-grid">
            <article v-for="(it, idx) in listItems(b.props, ['items', 'features']).slice(0, 12)" :key="idx" class="card">
              <span class="feature-icon" aria-hidden="true">
                <svg class="icon" viewBox="0 0 24 24"><path d="M12 3l8 4.5v9L12 21l-8-4.5v-9L12 3z" /><path d="M12 12l8-4.5M12 12v9M12 12L4 7.5" /></svg>
              </span>
              <h3>{{ itemTitle(it) }}</h3>
              <p style="line-height: 24px">{{ itemText(it) }}</p>
            </article>
          </div>
        </div>
      </section>

      <!-- 产品列表紧凑模式（完整目录页由 ProductLibrary 渲染） -->
      <section
        v-else-if="b.component.toLowerCase() === 'product_list'"
        class="section"
        :id="headingAnchorId(str(b.props.title, 80), i) || 'blk-' + i"
      >
        <div class="container">
          <div class="section-head" style="display: flex; justify-content: space-between; align-items: flex-end; flex-wrap: wrap; gap: 16px">
            <div>
              <h2 v-if="b.props.title" class="section-title">{{ str(b.props.title, 120) }}</h2>
              <p v-if="b.props.subtitle || b.props.summary" class="section-summary">{{ str(b.props.subtitle, 300) || str(b.props.summary, 300) }}</p>
            </div>
            <a v-if="b.props.more_href !== false" :href="safeHref(b.props.more_href) || '/products'" class="btn btn-outline">全部产品与对比 ›</a>
          </div>
          <div v-if="sanitizePublicProducts(b.props.items || b.props.products, 12).length" class="card-grid">
            <article v-for="p in sanitizePublicProducts(b.props.items || b.props.products, 12)" :key="p.key" class="card">
              <div class="card-cover">
                <img v-if="p.cover" :src="p.cover" :alt="p.name + ' 封面'" loading="lazy" />
                <span v-else>{{ p.name }}</span>
                <span class="cover-badge tag">{{ p.category }}</span>
              </div>
              <h3>{{ p.name }}</h3>
              <p v-if="p.summary" style="line-height: 24px">{{ p.summary }}</p>
              <div style="margin-top: auto; display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px">
                <span v-if="p.priceKind === 'price'" style="font-weight: 600; color: #0c398e">{{ p.priceText }}</span>
                <a v-else :href="'/contact?product=' + encodeURIComponent(p.name)" style="font-weight: 500">咨询获取方案 ›</a>
                <a v-if="p.href" :href="p.href" class="btn btn-outline btn-sm">了解详情</a>
              </div>
            </article>
          </div>
          <p v-else class="req-note">本站产品资料正在整理中，欢迎 <a href="/contact">在线咨询</a>。</p>
        </div>
      </section>

      <!-- 案例列表紧凑模式 -->
      <section
        v-else-if="b.component.toLowerCase() === 'case_list'"
        class="section section-alt"
        :id="headingAnchorId(str(b.props.title, 80), i) || 'blk-' + i"
      >
        <div class="container">
          <div class="section-head" style="display: flex; justify-content: space-between; align-items: flex-end; flex-wrap: wrap; gap: 16px">
            <h2 v-if="b.props.title" class="section-title" style="margin: 0">{{ str(b.props.title, 120) }}</h2>
            <a v-if="b.props.more_href !== false" :href="safeHref(b.props.more_href) || '/cases'" class="btn btn-outline">查看全部案例 ›</a>
          </div>
          <div v-if="sanitizePublicCases(b.props.items || b.props.cases, 12).length" class="card-grid">
            <article v-for="c in sanitizePublicCases(b.props.items || b.props.cases, 12)" :key="c.key" class="card">
              <div class="card-cover">
                <img v-if="c.cover" :src="c.cover" :alt="c.title + ' 封面'" loading="lazy" />
                <span v-else>{{ c.industry }}</span>
                <span class="cover-badge tag">{{ c.industry }}</span>
              </div>
              <h3><a v-if="c.href" :href="c.href" style="color: inherit">{{ c.title }}</a><template v-else>{{ c.title }}</template></h3>
              <p v-if="c.summary" style="line-height: 24px">{{ c.summary }}</p>
              <div style="margin-top: auto; display: flex; align-items: center; gap: 8px; font-size: 13px; color: #52617a">
                <span class="status-pill status-neutral">{{ c.anonymized ? '匿名案例' : '已授权公开' }}</span>
                <span>{{ c.clientDisplay }}</span>
              </div>
            </article>
          </div>
          <p v-else class="req-note">暂无已授权公开的案例，<a href="/contact">联系我们</a> 获取行业方案介绍。</p>
        </div>
      </section>

      <!-- 新闻/资讯紧凑列表 -->
      <section
        v-else-if="['news_list', 'article_list'].includes(b.component.toLowerCase())"
        class="section"
        :id="headingAnchorId(str(b.props.title, 80), i) || 'blk-' + i"
      >
        <div class="container">
          <div class="section-head" style="display: flex; justify-content: space-between; align-items: flex-end; flex-wrap: wrap; gap: 16px">
            <h2 v-if="b.props.title" class="section-title" style="margin: 0">{{ str(b.props.title, 120) }}</h2>
            <a v-if="b.props.more_href !== false" :href="safeHref(b.props.more_href) || '/news'" class="btn btn-outline">更多资讯 ›</a>
          </div>
          <div v-if="sanitizePublicArticles(b.props.items || b.props.articles || b.props.list, 12, serverTime).length" class="card-grid">
            <article v-for="n in sanitizePublicArticles(b.props.items || b.props.articles || b.props.list, 12, serverTime).slice(0, 6)" :key="n.key" class="card">
              <span class="tag" style="align-self: flex-start">{{ n.category }}</span>
              <h3><a v-if="n.path" :href="n.path" style="color: inherit">{{ n.title }}</a><template v-else>{{ n.title }}</template></h3>
              <p v-if="n.summary" style="line-height: 24px">{{ n.summary }}</p>
              <p v-if="n.publishedAt" class="req-note" style="margin-top: auto">发布日期：{{ n.publishedAt.slice(0, 10) }}（北京时间）</p>
            </article>
          </div>
          <p v-else class="req-note">近期资讯正在整理中。</p>
        </div>
      </section>

      <!-- 常见问答（原生 details，键盘与无脚本可用） -->
      <section
        v-else-if="['faq', 'faq_list'].includes(b.component.toLowerCase()) && faqItems(b.props).length"
        class="section section-alt"
        :id="headingAnchorId(str(b.props.title, 80), i) || 'blk-' + i"
      >
        <div class="container" style="max-width: 960px">
          <h2 v-if="b.props.title" class="section-title">{{ str(b.props.title, 120) }}</h2>
          <details v-for="f in faqItems(b.props)" :key="f.key" class="faq-item">
            <summary>{{ f.q }}</summary>
            <p style="padding: 0 16px 16px; margin: 0; line-height: 26px; color: #45536a">{{ f.a }}</p>
          </details>
        </div>
      </section>

      <!-- 指标数字 -->
      <section
        v-else-if="['metrics', 'stats', 'numbers'].includes(b.component.toLowerCase()) && listItems(b.props, ['items', 'metrics', 'stats']).length"
        class="section"
        :class="{ 'section-dark': themeIsDark(b.props, true) }"
        :id="headingAnchorId(str(b.props.title, 80), i) || 'blk-' + i"
      >
        <div class="container">
          <h2 v-if="b.props.title" class="section-title" style="text-align: center">{{ str(b.props.title, 120) }}</h2>
          <div class="metrics-row">
            <div v-for="(it, idx) in listItems(b.props, ['items', 'metrics', 'stats']).slice(0, 8)" :key="idx" class="metric-item">
              <div class="metric-value">{{ str(it.value, 40) }}</div>
              <div :style="themeIsDark(b.props, true) ? 'color: #b6c8e2; margin-top: 6px' : 'color: #52617a; margin-top: 6px'">{{ str(it.label, 60) || str(it.title, 60) }}</div>
            </div>
          </div>
        </div>
      </section>

      <!-- 获客表单区块（嵌入发布版表单） -->
      <section
        v-else-if="['form_block', 'form', 'lead_form', 'booking_form', 'consult_form'].includes(b.component.toLowerCase())"
        class="section section-alt"
        :id="'lead-form-' + (str(b.props.form_id || b.props.formId, 40) || String(i))"
      >
        <div class="container" style="max-width: 960px">
          <LeadForm
            v-if="str(b.props.form_id || b.props.formId, 40)"
            :form-id="str(b.props.form_id || b.props.formId, 40)"
            :initial-definition="leadFormInitial?.[str(b.props.form_id || b.props.formId, 40).toLowerCase()] || leadFormInitial?.[str(b.props.form_id || b.props.formId, 40)] || null"
            :title="str(b.props.form_title, 80) || str(b.props.title, 80) || '在线咨询与预约'"
            :kind="str(b.props.form_kind || b.props.kind, 30)"
            :consent-text="str(b.props.consent_text, 500)"
            :field-labels="b.props.field_labels && typeof b.props.field_labels === 'object' ? (b.props.field_labels as Record<string, string>) : undefined"
            :page-path="pagePath"
            entry-source="form_block"
            :campaign-id="campaignId || str(b.props.campaign_id, 40)"
            :channel="channel || str(b.props.channel, 64)"
            :product-hint="productHint || str(b.props.product_hint, 100)"
            :contacts="contacts"
            :terminal="terminal"
          />
        </div>
      </section>

      <!-- 行动号召横幅 -->
      <section
        v-else-if="['cta', 'banner', 'banner_cta'].includes(b.component.toLowerCase())"
        class="hero-section dark-zone"
        style="padding: 48px 0"
        :id="'blk-' + i"
      >
        <div class="container" style="text-align: center">
          <h2 style="font-size: 32px; line-height: 44px; color: #f5faff">{{ str(b.props.title, 120) || '准备好开启数字化升级了吗？' }}</h2>
          <p v-if="b.props.text || b.props.description" style="color: #b6c8e2; font-size: 17px; line-height: 28px; max-width: 680px; margin: 0 auto 24px">
            {{ str(b.props.text, 300) || str(b.props.description, 300) }}
          </p>
          <a :href="safeHref(b.props.primary_href || b.props.cta_href) || '/contact'" class="btn btn-cta">{{ str(b.props.primary_text || b.props.cta_text, 30) || '预约演示' }}</a>
        </div>
      </section>

      <!-- 联系方式区块 -->
      <section
        v-else-if="['contact', 'contact_info'].includes(b.component.toLowerCase())"
        class="section"
        :id="'blk-' + i"
      >
        <div class="container" style="max-width: 880px">
          <h2 v-if="b.props.title" class="section-title">{{ str(b.props.title, 120) }}</h2>
          <p v-if="b.props.text || b.props.description" class="section-summary" style="margin-bottom: 24px">{{ str(b.props.text, 300) || str(b.props.description, 300) }}</p>
          <ul class="contact-list">
            <li v-for="p in contacts?.phones || []" :key="'tel-' + p">咨询热线：<a :href="'tel:' + p.replace(/[^0-9+]/g, '')">{{ p }}</a></li>
            <li v-for="e in contacts?.emails || []" :key="'mail-' + e">电子邮箱：<a :href="'mailto:' + e">{{ e }}</a></li>
          </ul>
          <a href="/contact" class="btn btn-primary">在线留言与预约演示</a>
        </div>
      </section>

      <!-- 通用表格区块 -->
      <section
        v-else-if="b.component.toLowerCase() === 'table' && Array.isArray(b.props.rows) && b.props.rows.length"
        class="section"
        :id="'blk-' + i"
      >
        <div class="container">
          <h2 v-if="b.props.title" class="section-title">{{ str(b.props.title, 120) }}</h2>
          <div class="compare-scroll">
            <table class="data-table">
              <thead v-if="Array.isArray(b.props.headers) && b.props.headers.length">
                <tr><th v-for="(h, hi) in (b.props.headers as unknown[]).slice(0, 12)" :key="hi" scope="col">{{ str(h, 60) }}</th></tr>
              </thead>
              <tbody>
                <tr v-for="(row, ri) in (b.props.rows as unknown[]).slice(0, 50)" :key="ri">
                  <td v-for="(cell, ci) in (Array.isArray(row) ? row : []).slice(0, 12)" :key="ci">{{ str(cell, 200) }}</td>
                </tr>
              </tbody>
            </table>
          </div>
        </div>
      </section>

      <!-- 未知组件安全降级：只输出纯文本，绝不执行未知脚本或 HTML -->
      <section v-else-if="str(b.props.title, 120) || str(b.props.text, 500)" class="section" :id="'blk-' + i" :data-unknown-component="b.component">
        <div class="container">
          <h2 v-if="str(b.props.title, 120)">{{ str(b.props.title, 120) }}</h2>
          <p v-if="str(b.props.text, 500)" class="section-summary">{{ str(b.props.text, 500) }}</p>
        </div>
      </section>
    </template>
  </div>
</template>

<style scoped>
.faq-item {
  background: #ffffff;
  border: 1px solid #dce3ed;
  border-radius: 8px;
  margin-bottom: 12px;
}
.faq-item summary {
  cursor: pointer;
  padding: 16px;
  font-weight: 600;
  font-size: 16px;
  color: #17253d;
  min-height: 44px;
  line-height: 24px;
}
.article-body :deep(a) {
  color: #1553c7;
}
.article-body :deep(a:hover) {
  text-decoration: underline;
}
.article-body :deep(h2) {
  font-size: 28px;
  line-height: 38px;
  margin-top: 32px;
  margin-bottom: 16px;
  scroll-margin-top: 100px;
}
.article-body :deep(h3) {
  font-size: 22px;
  line-height: 32px;
  margin-top: 24px;
  margin-bottom: 12px;
}
</style>
