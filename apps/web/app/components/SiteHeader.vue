<script setup lang="ts">
// UI-01-01~12 公共页头：多级导航、键盘/Esc 交互、H5 下钻抽屉、portal_policy 客户入口
import { onBeforeUnmount, onMounted, ref } from 'vue'
import type { NavItem, PortalPolicy } from '#shared/types/cms'

const props = withDefaults(
  defineProps<{
    brandName: string
    logoUrl?: string
    nav: NavItem[]
    sites?: Array<{ label: string; url: string }>
    portalPolicy: PortalPolicy
    activePath?: string
  }>(),
  {
    logoUrl: '',
    sites: () => [],
    activePath: '/',
  },
)

const openIndex = ref<number | null>(null)
const drawerOpen = ref(false)
const drawerStack = ref<NavItem[][]>([])
const drawerLabels = ref<string[]>([])
const toggleBtn = ref<HTMLButtonElement | null>(null)
const menuListRefs = ref<Array<HTMLUListElement | null>>([])
let closeTimer: ReturnType<typeof setTimeout> | null = null

function isActive(item: NavItem): boolean {
  if (!item.href || item.href.startsWith('http') || item.href.startsWith('#')) return false
  const hrefPath = item.href.split('?')[0] || '/'
  const cur = (props.activePath || '/').split('?')[0]
  if (hrefPath === '/') return cur === '/'
  return cur === hrefPath || cur.startsWith(hrefPath + '/')
}

function toggleMenu(index: number) {
  openIndex.value = openIndex.value === index ? null : index
}

function closeMenu(focusTrigger = false) {
  const prev = openIndex.value
  openIndex.value = null
  if (focusTrigger && prev !== null && typeof document !== 'undefined') {
    const btn = document.getElementById(`nav-trigger-${prev}`)
    btn?.focus()
  }
}

function onTriggerKeydown(e: KeyboardEvent, index: number) {
  if (e.key === 'ArrowDown') {
    e.preventDefault()
    openIndex.value = index
    setTimeout(() => {
      const firstLink = menuListRefs.value[index]?.querySelector('a')
      if (firstLink instanceof HTMLElement) firstLink.focus()
    }, 0)
  } else if (e.key === 'Escape') {
    e.preventDefault()
    closeMenu(true)
  }
}

function onMenuKeydown(e: KeyboardEvent, index: number) {
  const links = Array.from(menuListRefs.value[index]?.querySelectorAll('a') || [])
  const current = links.indexOf(document.activeElement as HTMLAnchorElement)
  if (e.key === 'ArrowDown') {
    e.preventDefault()
    const next = links[(current + 1) % links.length]
    if (next instanceof HTMLElement) next.focus()
  } else if (e.key === 'ArrowUp') {
    e.preventDefault()
    const prev = links[(current - 1 + links.length) % links.length]
    if (prev instanceof HTMLElement) prev.focus()
  } else if (e.key === 'Escape') {
    e.preventDefault()
    closeMenu(true)
  }
}

function onItemFocusout(e: FocusEvent, index: number) {
  const container = (e.currentTarget as HTMLElement | null) || null
  const next = e.relatedTarget as Node | null
  if (container && next && container.contains(next)) return
  if (openIndex.value === index) openIndex.value = null
}

function scheduleClose(index: number) {
  if (closeTimer) clearTimeout(closeTimer)
  closeTimer = setTimeout(() => {
    if (openIndex.value === index) openIndex.value = null
  }, 140)
}

function cancelScheduledClose() {
  if (closeTimer) {
    clearTimeout(closeTimer)
    closeTimer = null
  }
}

function openDrawer() {
  drawerOpen.value = true
  drawerStack.value = [props.nav]
  drawerLabels.value = ['导航菜单']
  if (typeof document !== 'undefined') document.body.style.overflow = 'hidden'
}

function closeDrawer() {
  drawerOpen.value = false
  if (typeof document !== 'undefined') document.body.style.overflow = ''
  toggleBtn.value?.focus()
}

function drillInto(item: NavItem) {
  if (item.children.length) {
    drawerStack.value = [...drawerStack.value, item.children]
    drawerLabels.value = [...drawerLabels.value, item.label]
  }
}

function drawerBack() {
  if (drawerStack.value.length > 1) {
    drawerStack.value = drawerStack.value.slice(0, -1)
    drawerLabels.value = drawerLabels.value.slice(0, -1)
  } else {
    closeDrawer()
  }
}

import { computed } from 'vue'
const currentDrawerItems = computed<NavItem[]>(() => (drawerStack.value.length ? drawerStack.value[drawerStack.value.length - 1] : []))

function onGlobalKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape') {
    if (drawerOpen.value) closeDrawer()
    else if (openIndex.value !== null) closeMenu(true)
  }
}

onMounted(() => {
  document.addEventListener('keydown', onGlobalKeydown)
})

onBeforeUnmount(() => {
  document.removeEventListener('keydown', onGlobalKeydown)
  if (closeTimer) clearTimeout(closeTimer)
  if (typeof document !== 'undefined') document.body.style.overflow = ''
})
</script>

<template>
  <a class="skip-link" href="#main-content">跳到主要内容</a>
  <header class="site-header dark-zone">
    <div class="container header-inner">
      <a href="/" class="brand" :aria-label="brandName + ' 首页'">
        <img v-if="logoUrl" :src="logoUrl" :alt="brandName" class="brand-logo" />
        <span v-else class="brand-mark" aria-hidden="true">{{ brandName.slice(0, 1) }}</span>
        <span>{{ brandName }}</span>
      </a>

      <nav class="desktop-nav" aria-label="主导航">
        <ul style="display: flex; align-items: center; gap: 4px; list-style: none; margin: 0; padding: 0">
          <li
            v-for="(item, i) in nav"
            :key="item.key || item.href + '-' + i"
            class="nav-item"
            :class="{ 'is-active': isActive(item) || item.children.some((c) => isActive(c)) }"
            @mouseenter="cancelScheduledClose"
            @mouseleave="scheduleClose(i)"
            @focusout="onItemFocusout($event, i)"
          >
            <template v-if="item.children.length">
              <button
                :id="'nav-trigger-' + i"
                type="button"
                class="nav-trigger"
                :aria-expanded="openIndex === i ? 'true' : 'false'"
                aria-haspopup="true"
                :aria-controls="'nav-dropdown-' + i"
                @click="toggleMenu(i)"
                @keydown="onTriggerKeydown($event, i)"
              >
                <span>{{ item.label }}</span>
                <span aria-hidden="true" style="font-size: 12px">▾</span>
              </button>
              <ul
                v-show="openIndex === i"
                :id="'nav-dropdown-' + i"
                :ref="(el) => { menuListRefs[i] = el as HTMLUListElement | null }"
                class="dropdown-menu"
                aria-label="子菜单"
                @keydown="onMenuKeydown($event, i)"
              >
                <li v-for="child in item.children" :key="child.href + child.label">
                  <a
                    :href="child.href"
                    :class="{ 'is-active': isActive(child) }"
                    :target="child.external ? '_blank' : undefined"
                    :rel="child.external ? 'noopener noreferrer' : undefined"
                  >{{ child.label }}</a>
                </li>
              </ul>
            </template>
            <a
              v-else
              :href="item.href"
              class="nav-link"
              :class="{ 'is-active': isActive(item) }"
              :aria-current="isActive(item) ? 'page' : undefined"
              :target="item.external ? '_blank' : undefined"
              :rel="item.external ? 'noopener noreferrer' : undefined"
            >{{ item.label }}</a>
          </li>
        </ul>
      </nav>

      <div class="header-actions">
        <details v-if="sites.length" class="site-switcher" aria-label="站点切换">
          <summary class="site-switcher-toggle">切换站点</summary>
          <ul class="dropdown-menu site-switcher-list">
            <li v-for="s in sites" :key="s.url + s.label">
              <a :href="s.url" data-testid="site-switch-link">{{ s.label }}</a>
            </li>
          </ul>
        </details>

        <a href="/search" class="header-search-link" aria-label="站内搜索" title="站内搜索">
          <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
            <circle cx="10.5" cy="10.5" r="6.5" />
            <path d="M15.5 15.5L21 21" />
          </svg>
        </a>

        <template v-if="portalPolicy.enabled">
          <a href="/portal" class="btn btn-outline-light btn-sm" style="min-height: 40px">客户登录</a>
          <a v-if="portalPolicy.registration" href="/portal/login?mode=register" class="btn btn-cta btn-sm" style="min-height: 40px">注册</a>
        </template>
        <span
          v-else
          class="status-pill status-neutral"
          aria-disabled="true"
          title="客户入口已按 portal_policy 关闭"
        >客户入口未开放</span>

        <button
          ref="toggleBtn"
          type="button"
          class="menu-toggle"
          aria-label="打开导航菜单"
          :aria-expanded="drawerOpen ? 'true' : 'false'"
          aria-controls="mobile-nav-drawer"
          @click="openDrawer"
        >
          <svg class="icon" viewBox="0 0 24 24" aria-hidden="true" style="width: 24px; height: 24px">
            <path d="M4 7h16M4 12h16M4 17h16" />
          </svg>
        </button>
      </div>
    </div>
  </header>

  <template v-if="drawerOpen">
    <div class="mobile-drawer-mask" aria-hidden="true" @click="closeDrawer" />
    <nav id="mobile-nav-drawer" class="mobile-drawer dark-zone" role="dialog" aria-modal="true" aria-label="移动端导航">
      <div style="display: flex; align-items: center; justify-content: space-between; margin-bottom: 12px">
        <strong style="font-size: 18px">{{ brandName }}</strong>
        <button type="button" class="menu-toggle" style="display: inline-flex" aria-label="关闭导航菜单" @click="closeDrawer">✕</button>
      </div>
      <button v-if="drawerStack.length > 1" type="button" class="drawer-item" style="color: var(--accent)" @click="drawerBack">
        <span>← 返回上级（{{ drawerLabels[drawerLabels.length - 2] }}）</span>
      </button>
      <p style="color: #b6c8e2; font-size: 13px; margin: 4px 0">{{ currentDrawerItems ? drawerLabels[drawerLabels.length - 1] : '' }}</p>
      <template v-for="item in currentDrawerItems" :key="item.key || item.href + item.label">
        <button v-if="item.children.length" type="button" class="drawer-item" @click="drillInto(item)">
          <span>{{ item.label }}</span>
          <span aria-hidden="true">›</span>
        </button>
        <a v-else :href="item.href" :target="item.external ? '_blank' : undefined" :rel="item.external ? 'noopener noreferrer' : undefined" @click="closeDrawer">
          <span>{{ item.label }}</span>
        </a>
      </template>
      <div style="margin-top: 20px; display: grid; gap: 10px">
        <a href="/contact" class="btn btn-cta" style="width: 100%" @click="closeDrawer">预约演示</a>
        <a v-for="s in sites" :key="'m-' + s.url" :href="s.url" class="btn btn-outline-light" style="width: 100%" @click="closeDrawer">切换：{{ s.label }}</a>
        <a v-if="portalPolicy.enabled" href="/portal" class="btn btn-outline-light" style="width: 100%" @click="closeDrawer">客户登录</a>
        <a v-if="portalPolicy.enabled && portalPolicy.registration" href="/portal/login?mode=register" class="btn btn-outline-light" style="width: 100%" @click="closeDrawer">客户注册</a>
        <span v-if="!portalPolicy.enabled" class="status-pill status-neutral" style="justify-content: center">客户入口未开放</span>
      </div>
    </nav>
  </template>
</template>
