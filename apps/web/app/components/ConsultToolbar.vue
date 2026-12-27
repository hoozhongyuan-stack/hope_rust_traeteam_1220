<script setup lang="ts">
// REQ-01-1.8 / UI-01-01：悬浮工具栏与 H5 底部咨询栏（在线咨询、预约演示、电话、返回顶部）
import { nextTick, onBeforeUnmount, ref, watch } from 'vue'
import ConsultService from './ConsultService.vue'

const props = withDefaults(
  defineProps<{
    contacts?: { phones?: string[]; emails?: string[] }
    formId?: string
    consultEnabled?: boolean
    pagePath?: string
    aiAssistantHref?: string
  }>(),
  {
    contacts: undefined,
    formId: '',
    consultEnabled: true,
    pagePath: '/',
    aiAssistantHref: '/ai-assistant',
  },
)

const dialogOpen = ref(false)
const triggerBtn = ref<HTMLButtonElement | null>(null)
const dialogTitle = ref<HTMLElement | null>(null)
const dialogBox = ref<HTMLElement | null>(null)

function openDialog() {
  dialogOpen.value = true
}

function closeDialog() {
  dialogOpen.value = false
  triggerBtn.value?.focus()
}

function onDialogKeydown(e: KeyboardEvent) {
  if (e.key !== 'Tab' || !dialogBox.value) return
  const focusables = Array.from(
    dialogBox.value.querySelectorAll<HTMLElement>('a[href], button:not(:disabled), input:not(:disabled), textarea:not(:disabled), select:not(:disabled), [tabindex]:not([tabindex="-1"])'),
  ).filter((el) => el.offsetParent !== null || el === document.activeElement)
  if (!focusables.length) return
  const first = focusables[0]!
  const last = focusables[focusables.length - 1]!
  if (e.shiftKey && document.activeElement === first) {
    e.preventDefault()
    last.focus()
  } else if (!e.shiftKey && document.activeElement === last) {
    e.preventDefault()
    first.focus()
  }
}

// 在 document 层监听打开期间按键：即使 Esc 发生在 nextTick 聚焦完成之前也能关闭，不依赖冒泡路径
watch(dialogOpen, (open, _old, onCleanup) => {
  if (!open) return
  void nextTick(() => dialogTitle.value?.focus())
  const onKey = (e: KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault()
      closeDialog()
    }
  }
  document.addEventListener('keydown', onKey)
  onCleanup(() => document.removeEventListener('keydown', onKey))
})

function backToTop() {
  if (typeof window === 'undefined') return
  const reduce = typeof window.matchMedia === 'function' && window.matchMedia('(prefers-reduced-motion: reduce)').matches
  window.scrollTo({ top: 0, behavior: reduce ? 'auto' : 'smooth' })
}

onBeforeUnmount(() => {
  dialogOpen.value = false
})
</script>

<template>
  <template v-if="consultEnabled">
    <aside class="consult-fab dark-zone" aria-label="快捷咨询工具栏">
      <button ref="triggerBtn" type="button" aria-label="打开在线咨询" @click="openDialog">
        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M21 11.5a8.4 8.4 0 0 1-9 8.4 8.6 8.6 0 0 1-3.6-.8L3 20l1-4.9A8.5 8.5 0 1 1 21 11.5z" /></svg>
        <span>在线咨询</span>
      </button>
      <a :href="aiAssistantHref" aria-label="打开官网智能咨询（AI）" data-test="consult-ai-entry">
        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3l1.9 4.6L19 9l-4 3.4.9 5.1L12 15l-3.9 2.5.9-5.1L5 9l5.1-1.4z" /></svg>
        <span>智能咨询</span>
      </a>
      <a href="/contact?intent=demo" aria-label="预约演示">
        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><rect x="3" y="5" width="18" height="16" rx="2" /><path d="M8 3v4M16 3v4M3 10h18" /></svg>
        <span>预约演示</span>
      </a>
      <a v-if="contacts?.phones?.length" :href="'tel:' + contacts.phones[0].replace(/[^0-9+]/g, '')" aria-label="电话咨询">
        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M22 16.9v3a2 2 0 0 1-2.2 2 19.8 19.8 0 0 1-8.6-3.1 19.5 19.5 0 0 1-6-6A19.8 19.8 0 0 1 2.1 4.2 2 2 0 0 1 4.1 2h3a2 2 0 0 1 2 1.7c.1 1 .4 2 .7 2.9a2 2 0 0 1-.4 2.1L8.1 10a16 16 0 0 0 6 6l1.3-1.3a2 2 0 0 1 2.1-.4c.9.3 1.9.6 2.9.7A2 2 0 0 1 22 16.9z" /></svg>
        <span>电话</span>
      </a>
      <a href="/news?category=%E8%B5%84%E6%96%99" aria-label="资料下载与资讯">
        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3v12M7 10l5 5 5-5M5 21h14" /></svg>
        <span>资料下载</span>
      </a>
      <button type="button" aria-label="返回顶部" @click="backToTop">
        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 19V5M5 12l7-7 7 7" /></svg>
        <span>顶部</span>
      </button>
    </aside>

    <nav class="h5-bottom-bar" aria-label="移动端快捷操作栏">
      <a :href="aiAssistantHref" class="btn btn-outline" data-test="consult-h5-ai-entry">智能咨询</a>
      <button type="button" class="btn btn-outline" @click="openDialog">在线咨询</button>
      <a href="/contact?intent=demo" class="btn btn-primary">预约演示</a>
      <button type="button" class="btn btn-secondary" style="flex: 0.6 !important" aria-label="返回顶部" @click="backToTop">顶部</button>
    </nav>

    <div v-if="dialogOpen" class="modal-mask" @click.self="closeDialog">
      <section
        ref="dialogBox"
        class="consult-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="consult-dialog-title"
        tabindex="-1"
        @keydown="onDialogKeydown"
      >
        <div class="consult-dialog-header">
          <h2 id="consult-dialog-title" ref="dialogTitle" tabindex="-1" style="margin: 0; font-size: 18px; color: #f5faff">在线咨询与留言</h2>
          <button type="button" class="menu-toggle" style="display: inline-flex; color: #f5faff" aria-label="关闭咨询窗口" @click="closeDialog">✕</button>
        </div>
        <div class="consult-dialog-body">
          <ConsultService
            :form-id="formId"
            form-title="坐席留言与回访请求"
            :contacts="contacts"
            :page-path="pagePath"
          />
        </div>
      </section>
    </div>
  </template>
</template>
