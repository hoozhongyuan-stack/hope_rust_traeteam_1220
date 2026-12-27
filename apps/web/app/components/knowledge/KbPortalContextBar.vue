<script setup lang="ts">
// UI-11-07 企业标识与上下文栏：常显当前企业与站点，提供切换企业入口、弹窗与切换遮罩
import { computed } from 'vue'
import type { KbContextOption } from '#shared/utils/knowledge'

const props = withDefaults(
  defineProps<{
    company?: string | null
    siteLabel?: string | null
    customerId?: string | null
    memberId?: string | null
    switching?: boolean
    contexts?: KbContextOption[]
    open?: boolean
    error?: string | null
  }>(),
  {
    company: null,
    siteLabel: null,
    customerId: null,
    memberId: null,
    switching: false,
    contexts: () => [],
    open: false,
    error: null,
  },
)

const emit = defineEmits<{
  openSwitcher: []
  closeSwitcher: []
  switch: [memberId: string]
  retryContexts: []
}>()

const activeContext = computed(() =>
  props.contexts.find((c) => (props.memberId ? c.member_id === props.memberId : c.current)),
)

// 后端 API-09-087 contexts.company 取自 cms_site.company（站点所属公司），不是 crm_customer.name；
// 客户门户尚无返回 crm_customer.name 的 GET 接口，因此客户企业身份如实按 customer_id / member_id 展示，绝不拿站点公司冒充。
const currentTitle = computed(() => {
  const cid = props.customerId || activeContext.value?.customer_id
  return cid || '当前企业上下文加载中…'
})

const siteCompany = computed(() => {
  const raw = (activeContext.value?.company || props.company || '').trim()
  return raw
})

const currentSiteText = computed(() => {
  const siteCode = props.siteLabel || activeContext.value?.host || ''
  const sid = activeContext.value?.site_id || ''
  if (!siteCode && !sid) return '当前站点确认中…'
  return `当前站点：${siteCode || sid}${siteCode && sid && siteCode !== sid ? `（${sid}）` : ''}`
})

function pick(c: KbContextOption) {
  const isCurrent = props.memberId ? c.member_id === props.memberId : c.current
  if (isCurrent || props.switching) return
  emit('switch', c.member_id)
}
</script>

<template>
  <div class="kb-context-wrap" data-test="kb-context-bar">
    <section class="kb-context-bar" aria-label="当前企业上下文">
      <div class="kb-context-info">
        <p class="kb-context-label">当前客户企业（customer_id）</p>
        <p
          class="kb-context-company"
          data-test="kb-current-company"
          :data-customer-id="customerId || activeContext?.customer_id || ''"
          :data-member-id="memberId || activeContext?.member_id || ''"
        >{{ currentTitle }}</p>
        <p v-if="memberId || activeContext?.member_id" class="kb-context-site" data-test="kb-current-member">
          成员标识：{{ memberId || activeContext?.member_id }}
        </p>
        <p v-if="siteCompany" class="kb-context-site" data-test="kb-site-company">站点所属公司：{{ siteCompany }}</p>
        <p class="kb-context-site" data-test="kb-current-site">{{ currentSiteText }}</p>
      </div>
      <div class="kb-context-actions">
        <a href="/portal" class="kb-portal-home">返回客户中心</a>
        <button
          type="button"
          class="kb-btn kb-btn-outline"
          :disabled="switching"
          data-test="kb-open-switcher"
          @click="emit('openSwitcher')"
        >
          切换企业
        </button>
      </div>
    </section>

    <p v-if="error" class="kb-context-error" role="alert" data-test="kb-context-error">
      {{ error }}
      <button type="button" class="kb-inline-btn" @click="emit('retryContexts')">重新加载企业列表</button>
    </p>

    <div v-if="open" class="kb-dialog-mask" data-test="kb-switcher-backdrop" @click.self="emit('closeSwitcher')">
      <div class="kb-dialog" role="dialog" aria-modal="true" aria-labelledby="kb-switcher-title" data-test="kb-switcher-dialog">
        <div class="kb-dialog-head">
          <h2 id="kb-switcher-title">切换企业上下文</h2>
          <button type="button" class="kb-btn kb-btn-ghost" :disabled="switching" aria-label="关闭" data-test="kb-close-switcher" @click="emit('closeSwitcher')">关闭</button>
        </div>
        <p class="kb-dialog-desc">切换后将立即清空当前企业的检索结果、正文、附件与反馈草稿，不在新企业下重放旧资料链接。</p>
        <p class="kb-dialog-desc">
          门户上下文接口未返回客户企业全称（company 字段为站点所属公司），以下按服务端返回的客户标识（customer_id）与成员标识如实区分。
        </p>
        <ul v-if="contexts.length" class="kb-context-list">
          <li v-for="c in contexts" :key="c.member_id">
            <button
              type="button"
              class="kb-context-option"
              :class="{ active: memberId ? c.member_id === memberId : c.current }"
              :disabled="switching || (memberId ? c.member_id === memberId : c.current)"
              :data-member-id="c.member_id"
              :data-customer-id="c.customer_id"
              data-test="kb-context-option"
              @click="pick(c)"
            >
              <span class="kb-option-company">客户标识：{{ c.customer_id }}</span>
              <span class="kb-option-meta">成员标识：{{ c.member_id }}</span>
              <span class="kb-option-meta">
                站点：{{ c.host || c.site_id }}<template v-if="c.company"> · 站点所属公司：{{ c.company }}</template>
              </span>
              <span v-if="memberId ? c.member_id === memberId : c.current" class="kb-current-badge">当前</span>
            </button>
          </li>
        </ul>
        <p v-else class="kb-context-empty">暂无可切换的企业成员上下文</p>
      </div>
    </div>

    <div v-if="switching" class="kb-switching-mask" role="status" aria-live="assertive" data-test="kb-context-mask">
      <div class="kb-switching-box">
        <strong>正在切换企业上下文…</strong>
        <p>正在清空原企业视图并核验新企业权限，请稍候。</p>
      </div>
    </div>
  </div>
</template>

<style scoped>
.kb-context-bar {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 16px;
  flex-wrap: wrap;
  background: #eef4ff;
  border: 1px solid #c9dbfb;
  border-radius: var(--radius-panel, 12px);
  padding: 14px 18px;
  margin-bottom: 18px;
}
.kb-context-label {
  margin: 0;
  font-size: 12px;
  color: var(--ink-muted, #52617a);
}
.kb-context-company {
  margin: 2px 0;
  font-size: 18px;
  font-weight: 600;
  color: var(--ink-dark, #17253d);
  overflow-wrap: anywhere;
}
.kb-context-site {
  margin: 0;
  font-size: 13px;
  color: var(--ink-muted, #52617a);
  overflow-wrap: anywhere;
}
.kb-context-actions {
  display: flex;
  align-items: center;
  gap: 14px;
  flex-wrap: wrap;
}
.kb-portal-home {
  color: var(--brand-blue, #1553c7);
  display: inline-flex;
  align-items: center;
  min-height: 44px;
}
.kb-btn {
  min-height: 44px;
  padding: 8px 16px;
  border-radius: var(--radius-control, 6px);
  font-size: 15px;
  cursor: pointer;
  border: 1px solid transparent;
}
.kb-btn:disabled {
  opacity: 0.6;
  cursor: not-allowed;
}
.kb-btn-outline {
  background: #fff;
  color: var(--brand-blue, #1553c7);
  border-color: var(--brand-blue, #1553c7);
}
.kb-btn-ghost {
  background: transparent;
  color: var(--ink-muted, #52617a);
}
.kb-context-error {
  margin: -8px 0 14px;
  color: var(--state-danger-fg, #a32032);
  font-size: 13px;
}
.kb-inline-btn {
  margin-left: 8px;
  min-height: 32px;
  border: none;
  background: transparent;
  color: var(--brand-blue, #1553c7);
  text-decoration: underline;
  cursor: pointer;
}
.kb-dialog-mask {
  position: fixed;
  inset: 0;
  z-index: 1000;
  background: rgba(8, 22, 47, 0.45);
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 16px;
}
.kb-dialog {
  background: #fff;
  border-radius: var(--radius-panel, 12px);
  max-width: 560px;
  width: 100%;
  max-height: 85vh;
  overflow: auto;
  padding: 20px;
  box-shadow: var(--shadow-panel, 0 8px 28px rgba(8, 22, 47, 0.12));
}
.kb-dialog-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 12px;
}
.kb-dialog-head h2 {
  font-size: 18px;
  margin: 0;
}
.kb-dialog-desc {
  font-size: 13px;
  color: var(--ink-muted, #52617a);
}
.kb-context-list {
  list-style: none;
  padding: 0;
  margin: 0;
  display: grid;
  gap: 10px;
}
.kb-context-option {
  width: 100%;
  text-align: left;
  min-height: 56px;
  padding: 12px 14px;
  border: 1px solid var(--line, #dce3ed);
  border-radius: var(--radius-control, 6px);
  background: #fff;
  display: grid;
  gap: 4px;
  cursor: pointer;
}
.kb-context-option.active {
  border-color: var(--brand-blue, #1553c7);
  background: #f3f7ff;
}
.kb-option-company {
  font-weight: 600;
  font-size: 15px;
}
.kb-option-meta {
  font-size: 12px;
  color: var(--ink-muted, #52617a);
}
.kb-current-badge {
  font-size: 12px;
  color: var(--brand-blue, #1553c7);
}
.kb-switching-mask {
  position: fixed;
  inset: 0;
  z-index: 1200;
  background: rgba(8, 22, 47, 0.72);
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 24px;
}
.kb-switching-box {
  background: #fff;
  padding: 28px 32px;
  border-radius: var(--radius-panel, 12px);
  max-width: 420px;
  text-align: center;
}
</style>
