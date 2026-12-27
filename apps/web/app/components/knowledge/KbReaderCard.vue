<script setup lang="ts">
// UI-11-06 / UI-11-07 阅读卡片：正文二次白名单清洗、H2/H3 目录、附件区、底部反馈区
// 边界实现：
// - 加载中/失败/撤稿/切换文章时不渲染旧正文与旧反馈区，不残留 usage_id；
// - 公开下载 070：只用 file_id，不依赖 binding_id；0 字节不提示成功；404 静默核对 013；429 Retry-After 倒计时绝不自动重发；416 去 Range 重试；
// - 客户附件：binding_id 为 null 时禁用并提示「附件绑定标识未就绪」，15-010 未开放 404 / 403 15_010_REVOKED 如实处理，绝不伪造文件；
// - 014/017：usage_id 只读绑定（禁止手填），回执短号展示并锁定本次 usage_id；USAGE_SCOPE 刷新正文时保留 detail 与 helpful。
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import {
  charCount,
  formatByteSize,
  isKbUuid,
  parseContentDispositionFilename,
  prepareKbReaderBody,
  type KbAttachmentItem,
  type KbErrorView,
  type KbReaderData,
} from '#shared/utils/knowledge'

const props = withDefaults(
  defineProps<{
    mode?: 'public' | 'portal'
    revisionId?: string
    reader?: KbReaderData | null
    loading?: boolean
    errorView?: KbErrorView | null
    contextNotice?: string
    host?: string
    csrfToken?: string
    readerContextEpoch?: number
    contextEpoch?: number
    ensureCsrf?: (() => Promise<string>) | undefined
    reloadReader?: (() => Promise<KbReaderData | null>) | undefined
    fetchImpl?: typeof fetch | undefined
  }>(),
  {
    mode: 'public',
    revisionId: '',
    reader: null,
    loading: false,
    errorView: null,
    contextNotice: '',
    host: '',
    csrfToken: '',
    readerContextEpoch: 0,
    contextEpoch: 0,
    ensureCsrf: undefined,
    reloadReader: undefined,
    fetchImpl: undefined,
  },
)

const emit = defineEmits<{
  back: []
  refreshReader: []
  readerUpdated: [reader: KbReaderData]
  readerRevoked: []
  feedbackSubmitted: [payload: { feedback_id: string; usage_id: string }]
}>()

const localReader = ref<KbReaderData | null>(null)
const localRevoked = ref(false)

const helpful = ref<boolean | null>(null)
const detail = ref('')
const submitting = ref(false)
const feedbackError = ref<string | null>(null)
const usageScopeError = ref<string | null>(null)
const staleContextUsage = ref(false)
const receiptId = ref<string | null>(null)
const submittedUsageId = ref<string | null>(null)
const refreshingUsage = ref(false)

const downloadingFileId = ref<string | null>(null)
const fileErrors = ref<Record<string, string>>({})
const fileSuccess = ref<Record<string, string>>({})
const cooldownSecs = ref(0)
const portalDownloadServiceOpen = ref(true)
const portalRevokedFiles = ref<string[]>([])
const attachSectionNotice = ref<string>('')
let cooldownTimer: ReturnType<typeof setInterval> | null = null

function resetArticleLocalState() {
  helpful.value = null
  detail.value = ''
  submitting.value = false
  feedbackError.value = null
  usageScopeError.value = null
  staleContextUsage.value = false
  receiptId.value = null
  submittedUsageId.value = null
  refreshingUsage.value = false
  downloadingFileId.value = null
  fileErrors.value = {}
  fileSuccess.value = {}
  portalRevokedFiles.value = []
  portalDownloadServiceOpen.value = true
  attachSectionNotice.value = ''
  localRevoked.value = false
  clearCooldown()
}

watch(
  [() => props.revisionId, () => props.contextEpoch],
  () => {
    resetArticleLocalState()
  },
)

watch(
  () => props.reader,
  (v) => {
    localReader.value = v
      ? { ...v, attachments: Array.isArray(v.attachments) ? [...v.attachments] : [] }
      : null
  },
  { immediate: true },
)

watch(
  () => props.reader?.usage_id,
  (next, prev) => {
    if (next && prev && next !== prev) {
      // 同一篇正文刷新凭证：保留草稿，仅解锁旧 usage 绑定
      if (submittedUsageId.value === prev) submittedUsageId.value = null
    }
  },
)

function clearCooldown() {
  if (cooldownTimer) {
    clearInterval(cooldownTimer)
    cooldownTimer = null
  }
  cooldownSecs.value = 0
}

function startCooldown(secs: number) {
  clearCooldown()
  cooldownSecs.value = Math.max(1, Math.floor(secs))
  cooldownTimer = setInterval(() => {
    cooldownSecs.value -= 1
    if (cooldownSecs.value <= 0) {
      clearCooldown()
    }
  }, 1000)
}

onBeforeUnmount(() => {
  clearCooldown()
})

const effectiveReader = computed<KbReaderData | null>(() => {
  if (localRevoked.value) return null
  return localReader.value
})

const showReader = computed(() => {
  if (props.loading || props.errorView || props.contextNotice || localRevoked.value) return false
  const r = effectiveReader.value
  if (!r) return false
  if (props.revisionId && r.revision_id !== props.revisionId) return false
  return true
})

const showLoading = computed(() => {
  if (props.errorView || props.contextNotice || localRevoked.value) return false
  if (props.loading) return true
  const r = effectiveReader.value
  return Boolean(props.revisionId && r && r.revision_id !== props.revisionId)
})

const showUnavailable = computed(() => {
  return !showReader.value && !showLoading.value
})

const prepared = computed(() => prepareKbReaderBody(showReader.value ? effectiveReader.value?.body || '' : '', { host: props.host || undefined }))

const usageId = computed(() => (showReader.value ? effectiveReader.value?.usage_id || null : null))
const usageTail = computed(() => (usageId.value ? usageId.value.replace(/-/g, '').slice(-8) : ''))

const listPath = computed(() => (props.mode === 'portal' ? '/portal/help' : '/help'))
const listLabel = computed(() => (props.mode === 'portal' ? '返回帮助列表' : '返回帮助中心'))

const feedbackSubmitDisabled = computed(() => {
  if (!usageId.value || submitting.value || refreshingUsage.value) return true
  if (submittedUsageId.value === usageId.value || staleContextUsage.value) return true
  if (helpful.value === null) return true
  if (charCount(detail.value) > 1000) return true
  return false
})

function doFetch(input: string, init?: RequestInit): Promise<Response> {
  const f = props.fetchImpl || ((u: string, i?: RequestInit) => fetch(u, i))
  return f(input, init)
}

function goBack() {
  emit('back')
}

function scrollTop() {
  if (typeof window !== 'undefined' && typeof window.scrollTo === 'function') {
    window.scrollTo({ top: 0, behavior: 'smooth' })
  }
}

function saveBlob(buf: ArrayBuffer, contentDisposition: string | null, fallbackName: string, contentType?: string) {
  if (typeof URL === 'undefined' || typeof URL.createObjectURL !== 'function' || typeof document === 'undefined') return
  const blob = new Blob([buf], { type: contentType || 'application/octet-stream' })
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = parseContentDispositionFilename(contentDisposition, fallbackName)
  a.rel = 'noopener'
  document.body.appendChild(a)
  a.click()
  document.body.removeChild(a)
  if (typeof URL.revokeObjectURL === 'function') {
    setTimeout(() => URL.revokeObjectURL(url), 1000)
  }
}

async function readErrorMessage(res: Response, fallback: string): Promise<{ code: string; message: string }> {
  try {
    const j = (await res.json()) as Record<string, unknown>
    return {
      code: typeof j.code === 'string' ? j.code : '',
      message: typeof j.message === 'string' && j.message.trim() ? j.message : fallback,
    }
  } catch {
    return { code: '', message: fallback }
  }
}

function parseRetryAfterHeader(res: Response): number {
  const raw = res.headers.get('retry-after')
  if (raw && /^\d+$/.test(raw.trim())) {
    const n = Number(raw.trim())
    if (Number.isInteger(n) && n > 0) return Math.min(n, 3600)
  }
  return 60
}

async function verifyAfterPublicFileHidden(fileId: string) {
  if (!props.reloadReader) return
  try {
    const fresh = await props.reloadReader()
    if (fresh === null) {
      localRevoked.value = true
      localReader.value = null
      emit('readerRevoked')
      return
    }
    localReader.value = { ...fresh, attachments: [...fresh.attachments] }
    emit('readerUpdated', fresh)
  } catch {
    fileErrors.value = {
      ...fileErrors.value,
      [fileId]: '该附件当前不可下载（可能已更新或撤回）；暂时无法核对正文最新状态，请稍后刷新正文。',
    }
    attachSectionNotice.value = '该附件当前不可下载（可能已更新或撤回）；暂时无法核对正文最新状态。'
  }
}

async function handlePublicDownload(item: KbAttachmentItem) {
  if (props.mode !== 'public' || cooldownSecs.value > 0 || downloadingFileId.value) return
  if (!item.downloadable) {
    fileErrors.value = { ...fileErrors.value, [item.file_id]: '当前附件标记为不可下载' }
    return
  }
  downloadingFileId.value = item.file_id
  attachSectionNotice.value = ''
  fileErrors.value = { ...fileErrors.value, [item.file_id]: '' }
  fileSuccess.value = { ...fileSuccess.value, [item.file_id]: '' }
  const url = `/api/kb/public/revisions/${encodeURIComponent(props.revisionId || effectiveReader.value?.revision_id || '')}/attachment?file_id=${encodeURIComponent(item.file_id)}`
  try {
    let res = await doFetch(url, { method: 'GET', credentials: 'include', cache: 'no-store' })
    if (res.status === 416) {
      // 416：去掉 Range 头重新完整下载（首次未带 Range 时同样允许一次无缓存重取）
      res = await doFetch(url, { method: 'GET', credentials: 'include', cache: 'reload' })
    }
    if (res.ok) {
      const buf = await res.arrayBuffer()
      if (buf.byteLength === 0) {
        fileErrors.value = { ...fileErrors.value, [item.file_id]: '文件内容异常，请联系客服' }
        return
      }
      saveBlob(buf, res.headers.get('content-disposition'), item.name, res.headers.get('content-type') || undefined)
      fileSuccess.value = { ...fileSuccess.value, [item.file_id]: '已开始下载' }
      return
    }
    if (res.status === 404) {
      attachSectionNotice.value = '该附件当前不可下载（可能已更新或撤回）'
      fileErrors.value = { ...fileErrors.value, [item.file_id]: '该附件当前不可下载（可能已更新或撤回）' }
      await verifyAfterPublicFileHidden(item.file_id)
      return
    }
    if (res.status === 429) {
      const secs = parseRetryAfterHeader(res)
      startCooldown(secs)
      fileErrors.value = { ...fileErrors.value, [item.file_id]: `已达到下载频率限制，请 ${secs} 秒后再试` }
      return
    }
    const err = await readErrorMessage(res, '附件下载失败，请稍后重试')
    fileErrors.value = { ...fileErrors.value, [item.file_id]: err.message }
  } catch {
    fileErrors.value = { ...fileErrors.value, [item.file_id]: '网络异常，附件下载未完成，请稍后重试' }
  } finally {
    downloadingFileId.value = null
  }
}

function portalItemDisabled(item: KbAttachmentItem): boolean {
  if (props.mode !== 'portal') return true
  if (!item.binding_id || !isKbUuid(item.binding_id)) return true
  if (!portalDownloadServiceOpen.value || portalRevokedFiles.value.includes(item.file_id)) return true
  if (downloadingFileId.value === item.file_id || cooldownSecs.value > 0) return true
  return false
}

function portalItemHint(item: KbAttachmentItem): string {
  if (!item.binding_id || !isKbUuid(item.binding_id)) return '附件绑定标识未就绪，暂不可下载（受控附件基座待开放）'
  if (!portalDownloadServiceOpen.value) return '客户附件下载服务暂未开放'
  if (portalRevokedFiles.value.includes(item.file_id)) return '附件下载权限已收回或已过期'
  return ''
}

async function handlePortalDownload(item: KbAttachmentItem) {
  if (portalItemDisabled(item)) return
  downloadingFileId.value = item.file_id
  fileErrors.value = { ...fileErrors.value, [item.file_id]: '' }
  fileSuccess.value = { ...fileSuccess.value, [item.file_id]: '' }
  const url = `/api/kb/portal/files/${encodeURIComponent(item.file_id)}/content?binding_id=${encodeURIComponent(item.binding_id || '')}`
  try {
    let res = await doFetch(url, { method: 'GET', credentials: 'include', cache: 'no-store' })
    if (res.status === 416) {
      res = await doFetch(url, { method: 'GET', credentials: 'include', cache: 'reload' })
    }
    if (res.status === 403) {
      const err = await readErrorMessage(res, '附件下载权限已收回或已过期')
      if (err.code === '15_010_REVOKED' || res.status === 403) {
        portalRevokedFiles.value = [...portalRevokedFiles.value, item.file_id]
        fileErrors.value = { ...fileErrors.value, [item.file_id]: '附件下载权限已收回或已过期，下载已终止' }
        return
      }
    }
    if (res.status === 404) {
      portalDownloadServiceOpen.value = false
      fileErrors.value = { ...fileErrors.value, [item.file_id]: '客户附件下载服务暂未开放' }
      return
    }
    if (res.status === 429) {
      const secs = parseRetryAfterHeader(res)
      startCooldown(secs)
      fileErrors.value = { ...fileErrors.value, [item.file_id]: `下载请求过于频繁，请 ${secs} 秒后再试` }
      return
    }
    if (res.ok) {
      const buf = await res.arrayBuffer()
      if (buf.byteLength === 0) {
        fileErrors.value = { ...fileErrors.value, [item.file_id]: '文件内容异常，请联系客服' }
        return
      }
      saveBlob(buf, res.headers.get('content-disposition'), item.name, res.headers.get('content-type') || undefined)
      fileSuccess.value = { ...fileSuccess.value, [item.file_id]: '已开始下载' }
      return
    }
    const err = await readErrorMessage(res, '附件下载未完成，请稍后重试')
    fileErrors.value = { ...fileErrors.value, [item.file_id]: err.message }
  } catch {
    fileErrors.value = { ...fileErrors.value, [item.file_id]: '网络异常，附件下载已中止，未保存不完整文件' }
  } finally {
    downloadingFileId.value = null
  }
}

async function submitFeedback() {
  if (feedbackSubmitDisabled.value) return
  feedbackError.value = null
  usageScopeError.value = null
  submitting.value = true
  const currentUsage = usageId.value!
  try {
    let csrf = props.csrfToken
    if (props.mode === 'portal') {
      if (props.ensureCsrf) {
        csrf = (await props.ensureCsrf()) || csrf
      }
      if (!csrf) {
        feedbackError.value = '安全校验令牌未就绪，请稍后重试'
        return
      }
    }
    const rid = globalThis.crypto.randomUUID()
    const headers: Record<string, string> = {
      'Content-Type': 'application/json',
      'X-Request-ID': rid,
      'Idempotency-Key': `kbfb-${rid}`,
    }
    if (props.mode === 'portal') headers['X-CSRF-Token'] = csrf
    const body: Record<string, unknown> = { usage_id: currentUsage, helpful: helpful.value }
    if (detail.value.trim()) body.detail = detail.value.trim()
    const url = props.mode === 'portal' ? '/api/kb/portal/feedback' : '/api/kb/public/feedback'
    const res = await doFetch(url, {
      method: 'POST',
      credentials: 'include',
      headers,
      body: JSON.stringify(body),
    })
    if (res.ok) {
      const j = (await res.json()) as { data?: { feedback_id?: unknown } }
      const fid = typeof j.data?.feedback_id === 'string' ? j.data.feedback_id : ''
      receiptId.value = fid
      submittedUsageId.value = currentUsage
      emit('feedbackSubmitted', { feedback_id: fid, usage_id: currentUsage })
      return
    }
    const err = await readErrorMessage(res, '反馈提交未成功，您的草稿已保留，请稍后重试')
    if (err.code === '11_014_USAGE_SCOPE' || err.code === '11_017_USAGE_SCOPE') {
      if (props.mode === 'portal' && props.contextEpoch !== props.readerContextEpoch) {
        staleContextUsage.value = true
        usageScopeError.value = '已切换企业，请在新企业资料下重新阅读后反馈'
      } else {
        usageScopeError.value = props.mode === 'portal'
          ? '反馈凭证已失效或与当前阅读/站点不匹配'
          : '本次阅读的反馈凭证已失效，请刷新正文后重试'
      }
      return
    }
    if (res.status === 403 && err.code.includes('CSRF')) {
      feedbackError.value = '安全校验令牌已过期，请点击提交重试以获取新令牌'
      return
    }
    if (res.status === 401 && props.mode === 'portal') {
      feedbackError.value = '登录状态已失效，请重新登录客户中心后再反馈（草稿不会自动跨账号提交）'
      emit('readerRevoked')
      return
    }
    feedbackError.value = err.message
  } catch {
    feedbackError.value = '网络异常，反馈未确认送达，您的草稿已保留，请稍后重试'
  } finally {
    submitting.value = false
  }
}

async function refreshUsageForFeedback() {
  if (refreshingUsage.value) return
  refreshingUsage.value = true
  try {
    if (props.reloadReader) {
      const fresh = await props.reloadReader()
      if (fresh === null) {
        localRevoked.value = true
        localReader.value = null
        emit('readerRevoked')
        return
      }
      localReader.value = { ...fresh, attachments: [...fresh.attachments] }
      emit('readerUpdated', fresh)
    } else {
      emit('refreshReader')
    }
    usageScopeError.value = null
  } catch {
    feedbackError.value = '刷新正文未成功，请稍后重试；已输入的草稿仍为您保留'
  } finally {
    refreshingUsage.value = false
  }
}
</script>

<template>
  <article class="kb-reader-card" data-test="kb-reader-card">
    <div v-if="showLoading" class="kb-reader-state" role="status" data-test="kb-reader-loading">
      <h2>正在加载正文…</h2>
      <p>正在核验阅读权限并加载最新内容，请勿重复提交反馈。</p>
    </div>

    <div v-else-if="showUnavailable" class="kb-reader-unavailable" data-test="kb-reader-unavailable">
      <template v-if="contextNotice">
        <h1 data-test="kb-unavailable-title">企业上下文已切换</h1>
        <p>{{ contextNotice }}</p>
      </template>
      <template v-else>
        <h1 data-test="kb-unavailable-title">{{ errorView?.title || (mode === 'portal' ? '该资料当前不可查看' : '该内容已下架、替换或当前不可查看') }}</h1>
        <p>{{ errorView?.hint || (mode === 'portal' ? '该资料可能已超出当前企业服务范围或已更新下架。' : '该内容可能已下架、被新版本替换或当前不可查看。') }}</p>
      </template>
      <div class="kb-unavailable-actions">
        <a :href="listPath" class="kb-btn kb-btn-primary" data-test="kb-back-help-link">{{ contextNotice ? '前往新企业帮助中心搜索' : listLabel }}</a>
        <a :href="mode === 'portal' ? '/portal/tickets/new' : '/contact'" class="kb-btn kb-btn-outline">
          {{ mode === 'portal' ? '咨询人工' : '联系官网客服' }}
        </a>
      </div>
    </div>

    <template v-else-if="showReader && effectiveReader">
      <nav class="kb-breadcrumb" aria-label="面包屑" data-test="kb-breadcrumb">
        <template v-if="mode === 'public'">
          <a href="/">首页</a><span aria-hidden="true"> › </span>
          <a href="/help">帮助中心</a><span aria-hidden="true"> › </span>
        </template>
        <template v-else>
          <a href="/portal">客户中心</a><span aria-hidden="true"> › </span>
          <a href="/portal/help">帮助中心</a><span aria-hidden="true"> › </span>
        </template>
        <span aria-current="page">正文</span>
      </nav>

      <div class="kb-scope-hint" data-test="kb-scope-hint">
        {{ mode === 'portal' ? '按当前企业可见' : '当前站点公开发布资料' }}
      </div>

      <div class="kb-reader-top-actions">
        <button type="button" class="kb-btn kb-btn-ghost" data-test="kb-go-back" @click="goBack">返回上页</button>
        <button type="button" class="kb-btn kb-btn-ghost" data-test="kb-back-top" @click="scrollTop">返回顶部</button>
      </div>

      <h1 class="kb-reader-title" data-test="kb-reader-title">{{ effectiveReader.title }}</h1>

      <div class="kb-reader-layout">
        <nav v-if="prepared.toc.length" class="kb-toc" aria-label="本文目录" data-test="kb-toc">
          <p class="kb-toc-title">本文目录</p>
          <ul>
            <li v-for="t in prepared.toc" :key="t.id" :class="'kb-toc-lv' + t.level">
              <a :href="'#' + t.id">{{ t.text }}</a>
            </li>
          </ul>
        </nav>
        <!-- 仅此处使用 v-html，且输入经过服务端 sanitize_html + 前端 sanitizeKbBodyHtml 双重白名单清洗 -->
        <div class="kb-richtext" data-test="kb-reader-body" v-html="prepared.html"></div>
      </div>

      <section class="kb-attachments" aria-label="本文附件" data-test="kb-attachments">
        <h2>{{ mode === 'public' ? '公开附件' : '本文附件' }}</h2>
        <p
          v-if="mode === 'portal' && !portalDownloadServiceOpen"
          class="kb-inline-warn"
          role="status"
          data-test="kb-portal-download-closed"
        >
          客户附件下载服务暂未开放
        </p>
        <p v-if="cooldownSecs > 0" class="kb-inline-warn" data-test="kb-download-cooldown">
          下载频率受限，请 {{ cooldownSecs }} 秒后再试（不会自动重发）
        </p>

        <p v-if="attachSectionNotice" class="kb-inline-warn" role="status" data-test="kb-attachment-section-notice">{{ attachSectionNotice }}</p>

        <p v-if="!effectiveReader.attachments.length" class="kb-empty-attach" data-test="kb-no-attachments">
          {{ mode === 'public' ? '本文档无公开附件' : '本文无附件' }}
        </p>

        <ul v-else class="kb-attach-list">
          <li v-for="item in effectiveReader.attachments" :key="item.attachment_id || item.file_id" class="kb-attach-item" :data-file-id="item.file_id">
            <div class="kb-attach-info">
              <p class="kb-attach-name">{{ item.name }}</p>
              <p class="kb-attach-meta">
                大小：{{ formatByteSize(item.byte_size) }}
                <span v-if="item.media_type"> · {{ item.media_type }}</span>
              </p>
              <p class="kb-attach-binding" data-test="kb-binding-meta">
                binding_id: {{ item.binding_id === null ? 'null' : item.binding_id }} · downloadable: {{ String(item.downloadable) }}
              </p>
            </div>
            <div class="kb-attach-action">
              <button
                v-if="mode === 'public'"
                type="button"
                class="kb-btn kb-btn-outline"
                :disabled="!item.downloadable || cooldownSecs > 0 || Boolean(downloadingFileId)"
                :data-file-id="item.file_id"
                data-test="kb-public-download-btn"
                @click="handlePublicDownload(item)"
              >
                {{ downloadingFileId === item.file_id ? '下载中…' : cooldownSecs > 0 ? `请 ${cooldownSecs} 秒后再试` : '下载附件' }}
              </button>
              <template v-else>
                <button
                  type="button"
                  class="kb-btn kb-btn-outline"
                  :disabled="portalItemDisabled(item)"
                  :data-file-id="item.file_id"
                  data-test="kb-portal-download-btn"
                  @click="handlePortalDownload(item)"
                >
                  {{ downloadingFileId === item.file_id ? '下载中…' : '下载附件' }}
                </button>
                <p v-if="portalItemHint(item)" class="kb-attach-hint" data-test="kb-portal-download-hint">
                  {{ portalItemHint(item) }}
                </p>
              </template>
              <p v-if="fileErrors[item.file_id]" class="kb-attach-error" role="alert" data-test="kb-download-error">
                {{ fileErrors[item.file_id] }}
              </p>
              <p v-if="fileSuccess[item.file_id]" class="kb-attach-success" role="status" data-test="kb-download-success">
                {{ fileSuccess[item.file_id] }}
              </p>
            </div>
          </li>
        </ul>

        <p v-if="mode === 'portal'" class="kb-relate-note" data-test="kb-related-attachments-note">
          关联业务附件请在对应业务单据详情页查看（需明确授权来源对象，本页不以修订编号冒充 object_id）。
        </p>
      </section>

      <section class="kb-feedback" aria-label="阅读反馈" data-test="kb-feedback-section">
        <h2>这篇内容对您有帮助吗？</h2>
        <p class="kb-usage-hint" data-test="kb-usage-hint">
          本次阅读凭证已自动绑定（尾号 {{ usageTail }}），无需手动填写。
        </p>

        <div v-if="receiptId || submittedUsageId === usageId" class="kb-feedback-receipt" role="status" data-test="kb-feedback-receipt">
          <p><strong>感谢您的反馈！</strong></p>
          <p>反馈已提交<template v-if="receiptId">，受理编号：{{ receiptId.slice(0, 8) }}</template>。本次阅读已提交过反馈，如需补充可刷新页面后重新阅读。</p>
        </div>

        <template v-else>
          <div class="kb-radio-row" role="radiogroup" aria-label="是否有帮助">
            <label class="kb-radio-label">
              <input
                type="radio"
                name="kb-helpful"
                :checked="helpful === true"
                data-test="kb-feedback-helpful-yes"
                @change="helpful = true"
              />
              有帮助
            </label>
            <label class="kb-radio-label">
              <input
                type="radio"
                name="kb-helpful"
                :checked="helpful === false"
                data-test="kb-feedback-helpful-no"
                @change="helpful = false"
              />
              没帮助
            </label>
          </div>
          <p class="kb-field-tip">选择「没帮助」或填写纠错说明后提交，将进入维护人员处理队列。</p>

          <label class="kb-detail-label" for="kb-feedback-detail">纠错或补充说明（选填，最多 1000 字）</label>
          <textarea
            id="kb-feedback-detail"
            v-model="detail"
            rows="4"
            maxlength="1000"
            placeholder="请描述您遇到的问题或文档中需要修正的地方…"
            data-test="kb-feedback-detail"
          ></textarea>
          <p class="kb-char-count" data-test="kb-feedback-count">{{ charCount(detail) }}/1000</p>

          <div v-if="usageScopeError" class="kb-feedback-usage-error" role="alert" data-test="kb-feedback-usage-error">
            <p>{{ usageScopeError }}</p>
            <button
              v-if="!staleContextUsage"
              type="button"
              class="kb-btn kb-btn-outline"
              :disabled="refreshingUsage"
              data-test="kb-feedback-refresh-usage"
              @click="refreshUsageForFeedback"
            >
              {{ refreshingUsage ? '正在刷新正文…' : '刷新正文' }}
            </button>
          </div>

          <p v-if="feedbackError" class="kb-feedback-error" role="alert" data-test="kb-feedback-error">{{ feedbackError }}</p>

          <button
            type="button"
            class="kb-btn kb-btn-primary kb-feedback-submit"
            :disabled="feedbackSubmitDisabled"
            data-test="kb-feedback-submit"
            @click="submitFeedback"
          >
            {{ submitting ? '正在提交…' : '提交反馈' }}
          </button>
        </template>

        <div class="kb-human-help">
          <a :href="mode === 'portal' ? '/portal/tickets/new' : '/contact'" class="kb-text-link" data-test="kb-human-help-link">
            {{ mode === 'portal' ? '需要人工协助？提交工单联系人工' : '仍需帮助？联系官网客服' }}
          </a>
        </div>
      </section>
    </template>
  </article>
</template>

<style scoped>
.kb-reader-card {
  background: var(--surface, #fff);
  border: 1px solid var(--line, #dce3ed);
  border-radius: var(--radius-panel, 12px);
  padding: 28px;
  max-width: 100%;
  overflow-wrap: anywhere;
}
.kb-breadcrumb {
  font-size: 13px;
  color: var(--ink-muted, #52617a);
  margin-bottom: 12px;
}
.kb-breadcrumb a {
  color: var(--brand-blue, #1553c7);
  text-decoration: none;
}
.kb-scope-hint {
  display: inline-block;
  font-size: 12px;
  padding: 3px 10px;
  background: var(--state-processing-bg, #eaf1ff);
  color: var(--state-processing-fg, #164db1);
  border-radius: 4px;
  margin-bottom: 10px;
}
.kb-reader-top-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  flex-wrap: wrap;
}
.kb-reader-title {
  font-size: 28px;
  line-height: 1.35;
  margin: 8px 0 20px;
  color: var(--ink-dark, #17253d);
  overflow-wrap: anywhere;
}
.kb-reader-layout {
  display: block;
  max-width: 100%;
}
.kb-toc {
  background: #f7f9fd;
  border: 1px solid var(--line, #dce3ed);
  border-radius: 8px;
  padding: 14px 18px;
  margin-bottom: 22px;
}
.kb-toc-title {
  font-weight: 600;
  margin: 0 0 8px;
  font-size: 14px;
}
.kb-toc ul {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 6px;
}
.kb-toc-lv3 {
  padding-left: 16px;
}
.kb-toc a {
  color: var(--brand-blue, #1553c7);
  text-decoration: none;
  font-size: 14px;
}
.kb-richtext {
  font-size: 15px;
  line-height: 1.85;
  color: var(--ink-dark, #17253d);
  max-width: 100%;
  overflow-wrap: anywhere;
}
.kb-richtext :deep(img) {
  max-width: 100%;
  height: auto;
}
.kb-richtext :deep(pre) {
  overflow-x: auto;
  background: #f4f6fa;
  padding: 12px;
  border-radius: 6px;
}
.kb-richtext :deep(table) {
  border-collapse: collapse;
  display: block;
  max-width: 100%;
  overflow-x: auto;
}
.kb-richtext :deep(td),
.kb-richtext :deep(th) {
  border: 1px solid var(--line, #dce3ed);
  padding: 6px 10px;
}
.kb-richtext :deep(.kb-lead) {
  font-size: 17px;
  font-weight: 500;
}
.kb-attachments,
.kb-feedback {
  margin-top: 30px;
  padding-top: 22px;
  border-top: 1px solid var(--line, #dce3ed);
}
.kb-attachments h2,
.kb-feedback h2 {
  font-size: 18px;
  margin-bottom: 12px;
}
.kb-empty-attach {
  color: var(--ink-muted, #52617a);
  font-size: 14px;
}
.kb-attach-list {
  list-style: none;
  padding: 0;
  margin: 0;
  display: grid;
  gap: 12px;
}
.kb-attach-item {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 16px;
  flex-wrap: wrap;
  padding: 14px 16px;
  border: 1px solid var(--line, #dce3ed);
  border-radius: 8px;
}
.kb-attach-info {
  min-width: 0;
  flex: 1 1 260px;
}
.kb-attach-name {
  margin: 0 0 4px;
  font-weight: 600;
}
.kb-attach-meta,
.kb-attach-binding {
  margin: 0;
  font-size: 12px;
  color: var(--ink-muted, #52617a);
  word-break: break-all;
}
.kb-attach-action {
  display: grid;
  gap: 6px;
  justify-items: end;
}
.kb-attach-hint {
  margin: 0;
  font-size: 12px;
  color: var(--state-warn-fg, #824500);
  max-width: 280px;
  text-align: right;
}
.kb-attach-error {
  margin: 0;
  font-size: 12px;
  color: var(--state-danger-fg, #a32032);
  max-width: 320px;
  text-align: right;
}
.kb-attach-success {
  margin: 0;
  font-size: 12px;
  color: var(--state-success-fg, #116341);
}
.kb-inline-warn {
  padding: 10px 12px;
  border-radius: 6px;
  background: var(--state-warn-bg, #fff2d8);
  color: var(--state-warn-fg, #824500);
  font-size: 13px;
}
.kb-relate-note {
  margin: 12px 0 0;
  font-size: 12px;
  color: var(--ink-muted, #52617a);
}
.kb-usage-hint,
.kb-field-tip {
  font-size: 13px;
  color: var(--ink-muted, #52617a);
}
.kb-radio-row {
  display: flex;
  gap: 24px;
  flex-wrap: wrap;
  margin: 10px 0 4px;
}
.kb-radio-label {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  min-height: 44px;
  font-size: 15px;
  cursor: pointer;
}
.kb-radio-label input {
  width: 18px;
  height: 18px;
}
.kb-detail-label {
  display: block;
  margin: 10px 0 6px;
  font-weight: 500;
  font-size: 14px;
}
.kb-feedback textarea {
  width: 100%;
  max-width: 100%;
  font-size: 16px;
  line-height: 1.6;
  padding: 10px 12px;
  border: 1px solid var(--input-border, #7a879c);
  border-radius: var(--radius-control, 6px);
  font-family: inherit;
}
.kb-char-count {
  margin: 4px 0 10px;
  text-align: right;
  font-size: 12px;
  color: var(--ink-muted, #52617a);
}
.kb-btn {
  min-height: 44px;
  padding: 9px 18px;
  font-size: 15px;
  border-radius: var(--radius-control, 6px);
  border: 1px solid transparent;
  cursor: pointer;
}
.kb-btn:disabled {
  opacity: 0.55;
  cursor: not-allowed;
}
.kb-btn-primary {
  background: var(--brand-blue, #1553c7);
  color: #fff;
}
.kb-btn-outline {
  background: #fff;
  color: var(--brand-blue, #1553c7);
  border-color: var(--brand-blue, #1553c7);
}
.kb-btn-ghost {
  background: transparent;
  color: var(--ink-muted, #52617a);
  border-color: var(--line, #dce3ed);
}
.kb-reader-state,
.kb-reader-unavailable {
  padding: 20px 0;
}
.kb-reader-unavailable h1 {
  font-size: 24px;
}
.kb-unavailable-actions {
  display: flex;
  gap: 12px;
  flex-wrap: wrap;
  margin-top: 18px;
}
.kb-unavailable-actions a {
  display: inline-flex;
  align-items: center;
  text-decoration: none;
}
.kb-feedback-receipt {
  background: var(--state-success-bg, #e2f7ed);
  color: var(--state-success-fg, #116341);
  padding: 16px;
  border-radius: 8px;
}
.kb-feedback-receipt p {
  margin: 0 0 6px;
}
.kb-feedback-usage-error {
  background: var(--state-warn-bg, #fff2d8);
  color: var(--state-warn-fg, #824500);
  padding: 12px 14px;
  border-radius: 8px;
  margin-bottom: 12px;
}
.kb-feedback-usage-error p {
  margin: 0 0 8px;
}
.kb-feedback-error {
  color: var(--state-danger-fg, #a32032);
  font-size: 14px;
  margin: 8px 0;
}
.kb-human-help {
  margin-top: 16px;
}
.kb-text-link {
  color: var(--brand-blue, #1553c7);
  display: inline-flex;
  align-items: center;
  min-height: 44px;
  font-size: 14px;
}
@media (min-width: 1100px) {
  .kb-reader-layout {
    display: grid;
    grid-template-columns: 210px minmax(0, 1fr);
    gap: 28px;
  }
  .kb-toc {
    margin-bottom: 0;
    align-self: start;
    position: sticky;
    top: 90px;
  }
}
@media (max-width: 640px) {
  .kb-reader-card {
    padding: 18px 16px calc(24px + env(safe-area-inset-bottom, 0px));
  }
  .kb-reader-title {
    font-size: 22px;
  }
  .kb-feedback-submit {
    width: 100%;
    min-height: 48px;
    position: sticky;
    bottom: calc(8px + env(safe-area-inset-bottom, 0px));
  }
  .kb-attach-action {
    justify-items: start;
    width: 100%;
  }
  .kb-attach-hint,
  .kb-attach-error {
    text-align: left;
  }
}
</style>
