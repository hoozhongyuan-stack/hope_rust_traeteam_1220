<script setup lang="ts">
// UI-01-10 / REQ-01-1.7：按发布版字段渲染与校验、幂等提交、UTM 归因、防重与版本升级处理
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, useId, watch } from 'vue'
import type { FieldErrorItem, FormFieldDef, PublicFormDefinition, PublicSubmitResult, Terminal } from '#shared/types/cms'
import {
  buildAttribution,
  buildPayload,
  labelForField,
  mergePreservedValues,
  nextIdempotencyKey,
  normalizeFormFields,
  validateFormValues,
  type IdemState,
} from '#shared/utils/form'
import { safeHref } from '#shared/utils/html'
import { str } from '#shared/utils/snapshot'

interface ContactsLike {
  phones?: string[]
  emails?: string[]
}

type HttpClient = (url: string, init?: RequestInit) => Promise<Response>

const props = withDefaults(
  defineProps<{
    formId: string
    initialDefinition?: PublicFormDefinition | null
    title?: string
    kind?: string
    consentText?: string
    fieldLabels?: Record<string, string>
    pagePath?: string
    entrySource?: string
    campaignId?: string
    channel?: string
    productHint?: string
    contacts?: ContactsLike
    terminal?: Terminal
    httpClient?: HttpClient
    attributionQuery?: Record<string, unknown>
    attributionReferrer?: string
  }>(),
  {
    initialDefinition: null,
    title: '',
    kind: '',
    consentText: '',
    fieldLabels: undefined,
    pagePath: '',
    entrySource: 'page',
    campaignId: '',
    channel: '',
    productHint: '',
    contacts: undefined,
    terminal: 'pc',
    httpClient: undefined,
    attributionQuery: undefined,
    attributionReferrer: undefined,
  },
)

// 使用 Vue 内置确定性 useId，保证 SSR 与客户端 hydration DOM id 完全一致（聚焦定位与无障碍关联依赖此）
const uid = useId().replace(/[^a-zA-Z0-9_-]/g, '')

function requestFetch(url: string, init?: RequestInit): Promise<Response> {
  if (props.httpClient) return props.httpClient(url, init)
  return fetch(url, { credentials: 'same-origin', cache: 'no-store', ...init })
}

function uuid(): string {
  if (typeof crypto !== 'undefined' && crypto.randomUUID) return crypto.randomUUID()
  return `b2-${Date.now()}-${Math.random().toString(16).slice(2)}`
}

const definitionUrl = computed(() => `/api/public/forms/${encodeURIComponent(props.formId)}`)
const submitEndpoint = computed(() => `/api/public/forms/${encodeURIComponent(props.formId)}/submissions`)

const loading = ref(!props.initialDefinition)
const defError = ref<{ code: string; message: string } | null>(null)
const definition = ref<PublicFormDefinition | null>(props.initialDefinition)
const fields = computed<FormFieldDef[]>(() => normalizeFormFields(definition.value?.fields || []))
const formFieldsGrid = computed(() => fields.value.filter((f) => f.type !== 'consent'))
const consentField = computed(() => fields.value.find((f) => f.type === 'consent'))
const hasRequiredFileField = computed(() => fields.value.some((f) => f.type === 'file' && f.required))

const values = reactive<Record<string, unknown>>({})
const consent = ref(false)
const challenge = ref('')
const challengeRequired = ref(false)
const fieldErrors = ref<Record<string, string>>({})
const banner = ref<{ type: 'error' | 'warn' | 'info'; text: string } | null>(null)
const revisionBanner = ref('')
const formClosed = ref(false)
const submitting = ref(false)
const receipt = ref<PublicSubmitResult | null>(null)
const retrySeconds = ref(0)

const receiptHeading = ref<HTMLElement | null>(null)
const revisionAlertEl = ref<HTMLElement | null>(null)
let idemState: IdemState | null = null
let retryTimer: ReturnType<typeof setInterval> | null = null

function resetValuesFromDefaults(prefillHint = props.productHint) {
  for (const key of Object.keys(values)) delete values[key]
  for (const f of fields.value) {
    if (f.type === 'checkbox' && f.options.length > 0) values[f.key] = []
    else if (f.type === 'consent') values[f.key] = false
    else values[f.key] = ''
  }
  if (prefillHint) applyProductPrefill(prefillHint)
}

function applyProductPrefill(hint: string) {
  const clean = hint.trim().slice(0, 100)
  if (!clean) return
  const candidate = fields.value.find(
    (f) =>
      ['product', 'intent_product', 'product_name', 'product_ids'].includes(f.key) ||
      f.options.some((o) => o.label === clean || o.value === clean || o.label.includes(clean)),
  )
  if (!candidate || candidate.type === 'consent') return
  if (candidate.options.length > 0) {
    const opt = candidate.options.find((o) => o.label.includes(clean) || clean.includes(o.label) || o.value === clean)
    if (opt) {
      values[candidate.key] = candidate.type === 'checkbox' ? [opt.value] : opt.value
      return
    }
  }
  if (candidate.type !== 'select' && candidate.type !== 'radio') values[candidate.key] = clean
}

resetValuesFromDefaults()

watch(
  () => [props.formId, props.initialDefinition] as const,
  ([, initDef]) => {
    if (initDef) {
      definition.value = initDef
      resetValuesFromDefaults()
      void loadDefinition(false)
    } else {
      void loadDefinition(true)
    }
  },
)

onMounted(() => {
  if (!definition.value) void loadDefinition(true)
})

const formTitle = computed(() => props.title || '在线咨询与需求提交')
const effectiveConsentText = computed(() => {
  const fromDef = definition.value?.consent
  return (
    props.consentText ||
    (typeof fromDef === 'string' && fromDef ? fromDef : '') ||
    '我已阅读并同意隐私政策与个人信息处理授权，同意工作人员就本次咨询与我联系。'
  )
})

const receiptNote = computed(() => {
  const k = (props.kind || '').toLowerCase()
  if (k.includes('trial') || k.includes('试用')) return '提示：试用申请提交成功不代表已获得试用权限，顾问将与您确认后再行开通。'
  if (k.includes('demo') || k.includes('预约') || props.entrySource === 'landing') return '提示：预约申请当前处于待确认流程，顾问确认时间后将与您联系，本回执不代表已开通任何产品权限。'
  return '您的原始咨询已独立保存；本回执仅表示提交已受理，不代表合同、试用或服务权益已开通。'
})

function fieldDomId(key: string): string {
  return `lf-${uid}-${key}`
}

function isConsentChecked(v: unknown): boolean {
  return v === true || v === 'true' || v === '1'
}

watch(consent, (v) => {
  const cf = consentField.value
  if (cf) values[cf.key] = v
  if (v) {
    const next = { ...fieldErrors.value }
    delete next.consent
    if (cf) delete next[cf.key]
    fieldErrors.value = next
  }
})

function onMasterConsentChange(v: boolean) {
  consent.value = v
  if (consentField.value) values[consentField.value.key] = v
}

function setTextValue(key: string, raw: unknown) {
  values[key] = raw == null ? '' : String(raw)
  clearFieldError(key)
}

function toggleCheckboxValue(key: string, optValue: string, checked: boolean) {
  const cur = Array.isArray(values[key]) ? [...(values[key] as unknown[])].map(String) : []
  const idx = cur.indexOf(optValue)
  if (checked && idx < 0) cur.push(optValue)
  if (!checked && idx >= 0) cur.splice(idx, 1)
  values[key] = cur
  clearFieldError(key)
}

function clearFieldError(key: string) {
  if (fieldErrors.value[key]) {
    const next = { ...fieldErrors.value }
    delete next[key]
    fieldErrors.value = next
  }
}

async function focusById(id: string) {
  await nextTick()
  const el = typeof document !== 'undefined' ? document.getElementById(id) : null
  if (el instanceof HTMLElement) {
    el.focus({ preventScroll: false })
    el.scrollIntoView?.({ block: 'center' })
  }
}

function focusFirstError(errs: Record<string, string>) {
  const order = fields.value.map((f) => f.key)
  order.push('consent')
  if (!order.includes('challenge')) order.push('challenge')
  const first = order.find((k) => errs[k]) || Object.keys(errs)[0]
  if (!first) return
  if (first === 'consent') void focusById(fieldDomId('__consent'))
  else if (first === 'challenge') void focusById(fieldDomId('__challenge'))
  else void focusById(fieldDomId(first))
}

async function loadDefinition(showSkeleton = true) {
  if (showSkeleton) loading.value = true
  try {
    const qp = encodeURIComponent(props.pagePath || currentPath())
    const res = await requestFetch(`${definitionUrl.value}?page_path=${qp}&terminal=${props.terminal}`, { method: 'GET' })
    const json = (await res.json().catch(() => null)) as Record<string, unknown> | null
    if (res.status === 200 && json && json.data && typeof json.data === 'object') {
      const d = json.data as Record<string, unknown>
      definition.value = {
        revision: Number(d.revision) || 1,
        fields: normalizeFormFields(d.fields),
        consent: typeof d.consent === 'string' ? d.consent : undefined,
      }
      defError.value = null
      formClosed.value = false
      return true
    }
    const code = json && typeof json.code === 'string' ? json.code : 'UPSTREAM_ERROR'
    const message = json && typeof json.message === 'string' ? json.message : '表单加载失败'
    if (res.status === 409 && code === '01_003_FORM') formClosed.value = true
    else defError.value = { code, message }
    return false
  } catch {
    defError.value = { code: 'NETWORK_ERROR', message: '网络连接异常，暂时无法读取表单' }
    return false
  } finally {
    loading.value = false
  }
}

function currentPath(): string {
  if (props.pagePath) return props.pagePath
  if (typeof window !== 'undefined' && window.location) return window.location.pathname || '/'
  return '/'
}

function currentHost(): string {
  if (typeof window !== 'undefined' && window.location) return window.location.hostname
  return 'localhost'
}

function currentQuery(): Record<string, unknown> {
  if (props.attributionQuery) return props.attributionQuery
  if (typeof window !== 'undefined' && window.location) {
    const out: Record<string, unknown> = {}
    new URLSearchParams(window.location.search).forEach((v, k) => {
      out[k] = v
    })
    return out
  }
  return {}
}

const FIRST_TOUCH_PREFIX = 'hope_b2_first_touch_v1:'

function getFirstTouch(host: string, path: string, query: Record<string, unknown>): Record<string, string> | null {
  const fallback = {
    utm_source: typeof query.utm_source === 'string' ? query.utm_source : '',
    channel: typeof query.channel === 'string' ? query.channel : '',
    landing_page: path,
  }
  if (typeof window === 'undefined') return fallback
  const storeKey = FIRST_TOUCH_PREFIX + host
  try {
    const existing = window.sessionStorage.getItem(storeKey)
    if (existing) {
      const parsed = JSON.parse(existing)
      if (parsed && typeof parsed === 'object') return parsed as Record<string, string>
    }
    window.sessionStorage.setItem(storeKey, JSON.stringify(fallback))
    return fallback
  } catch {
    return fallback
  }
}

function computeAttribution() {
  const host = currentHost()
  const path = currentPath()
  const query = currentQuery()
  const firstTouch = getFirstTouch(host, path, query)
  const referrer = props.attributionReferrer ?? (typeof document !== 'undefined' ? document.referrer : '')
  return buildAttribution({
    query,
    host,
    path,
    referrer,
    device: props.terminal,
    entrySource: props.entrySource,
    firstTouch,
    campaignId: props.campaignId,
    channel: props.channel,
    productHint: props.productHint,
  })
}

function startRetryCountdown(seconds: number) {
  retrySeconds.value = Math.max(1, Math.min(600, Math.ceil(seconds)))
  if (retryTimer) clearInterval(retryTimer)
  retryTimer = setInterval(() => {
    retrySeconds.value = Math.max(0, retrySeconds.value - 1)
    if (retrySeconds.value <= 0 && retryTimer) {
      clearInterval(retryTimer)
      retryTimer = null
    }
  }, 1000)
}

function parseRetryAfter(header: string | null, fallback = 30): number {
  if (!header) return fallback
  const n = Number(header.trim())
  if (Number.isFinite(n) && n > 0) return n
  const ms = Date.parse(header) - Date.now()
  if (Number.isFinite(ms) && ms > 0) return ms / 1000
  return fallback
}

async function onSubmit() {
  if (submitting.value || retrySeconds.value > 0 || receipt.value || formClosed.value || hasRequiredFileField.value) return

  const errs = validateFormValues(fields.value, values, consent.value, {
    challenge: challenge.value,
    challengeRequired: challengeRequired.value,
  })
  fieldErrors.value = errs
  if (Object.keys(errs).length > 0) {
    banner.value = { type: 'error', text: `有 ${Object.keys(errs).length} 项内容需要核对，请查看下方标红字段。` }
    focusFirstError(errs)
    return
  }

  const payload = buildPayload(fields.value, values)
  const attribution = computeAttribution()
  const challengeText = challenge.value.trim()
  const fpInput = {
    formId: props.formId,
    revision: definition.value?.revision || 1,
    payload,
    attribution,
    consent: true,
    challenge: challengeText || undefined,
  }
  idemState = nextIdempotencyKey(fpInput, idemState, uuid)
  const idemKey = idemState.key
  const rev = definition.value?.revision || 1

  submitting.value = true
  banner.value = null
  try {
    const body: Record<string, unknown> = {
      revision: rev,
      payload,
      attribution,
      consent: true,
      page_path: currentPath(),
    }
    if (challengeText) body.challenge = challengeText

    const res = await requestFetch(submitEndpoint.value, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        'Idempotency-Key': idemKey,
        'If-Match': `"${rev}"`,
      },
      body: JSON.stringify(body),
    })
    const json = (await res.json().catch(() => ({}))) as Record<string, unknown>
    const code = typeof json.code === 'string' ? json.code : ''

    if (res.status === 200 && json.data && typeof json.data === 'object' && typeof (json.data as Record<string, unknown>).receipt === 'string') {
      const d = json.data as Record<string, unknown>
      // 仅展示公开受理回执 receipt 与 message，绝不展示任何匹配客户/负责人/线索信息
      receipt.value = { receipt: String(d.receipt), message: str(d.message, 200) || '提交成功' }
      idemState = null
      fieldErrors.value = {}
      await nextTick()
      receiptHeading.value?.focus()
      return
    }

    if (res.status === 409 && code === '01_004_REVISION') {
      const oldValues = { ...values }
      const ok = await loadDefinition(false)
      if (ok) {
        const merged = mergePreservedValues(oldValues, fields.value)
        resetValuesFromDefaults('')
        Object.assign(values, merged)
      }
      idemState = null // revision 变化属于业务内容变化，下次提交使用新键
      revisionBanner.value = `表单已升级至最新版本${definition.value ? `（v${definition.value.revision}）` : ''}，已为您保留已填写内容。请核对后点击重新提交（系统不会自动重发）。`
      await nextTick()
      revisionAlertEl.value?.focus()
      return
    }

    if (res.status === 409 && code === '01_003_FORM') {
      formClosed.value = true
      revisionBanner.value = ''
      return
    }

    if (res.status === 409 && (code === 'KEY_CONFLICT' || code === '01_004_DUPLICATE')) {
      idemState = null // 同键内容冲突：需新动作键，但不自动重发，由用户点击重试
      banner.value = { type: 'warn', text: '检测到重复或冲突的提交标识，您的填写内容已保留。请核对后点击「重新提交」以新标识发送。' }
      return
    }

    if (res.status === 412 || res.status === 428) {
      await loadDefinition(false)
      idemState = null
      revisionBanner.value = '表单版本已失效，已为您重新读取最新表单并保留已填内容，请核对后再提交。'
      await nextTick()
      revisionAlertEl.value?.focus()
      return
    }

    if (res.status === 422) {
      const nextErrs: Record<string, string> = {}
      if (Array.isArray(json.errors)) {
        for (const raw of json.errors as FieldErrorItem[]) {
          if (!raw || typeof raw.field !== 'string') continue
          const key = raw.field.includes('.') ? raw.field.split('.').pop()! : raw.field
          if (key === 'consent') nextErrs.consent = raw.message || '需同意授权'
          else if (fields.value.some((f) => f.key === key)) nextErrs[key] = raw.message || '字段格式不正确'
          else banner.value = { type: 'error', text: raw.message || '提交内容未通过校验' }
        }
      }
      if (code === '01_004_CHALLENGE') {
        challengeRequired.value = true
        nextErrs.challenge = '需输入有效安全验证票据后重试'
      }
      if (Object.keys(nextErrs).length) {
        fieldErrors.value = nextErrs
        banner.value = { type: 'error', text: '部分填写内容未通过服务端校验，请核对标红字段后重试。' }
        focusFirstError(nextErrs)
      } else if (!banner.value) {
        banner.value = { type: 'error', text: str(json.message, 200) || '提交内容未通过校验，请核对后重试。' }
      }
      return
    }

    if (res.status === 429 || res.status >= 500) {
      const secs = parseRetryAfter(res.headers.get('retry-after'), res.status === 429 ? 30 : 15)
      startRetryCountdown(secs)
      banner.value = {
        type: 'warn',
        text: res.status === 429 ? `提交过于频繁，请约 ${retrySeconds.value} 秒后手动重试（已保留您的输入与提交标识）。` : `服务暂不可用，已保留您的输入。请稍后重试（倒计时 ${retrySeconds.value} 秒）。`,
      }
      return
    }

    banner.value = { type: 'error', text: str(json.message, 200) || '提交失败，请稍后重试' }
  } catch {
    banner.value = { type: 'error', text: '网络异常，结果未知。请直接点击重试，系统将沿用同一提交标识防重复建档。' }
  } finally {
    submitting.value = false
  }
}

function reloadPage() {
  if (typeof window !== 'undefined') window.location.reload()
}

function resetForAnother() {
  receipt.value = null
  revisionBanner.value = ''
  banner.value = null
  fieldErrors.value = {}
  idemState = null
  consent.value = false
  challenge.value = ''
  resetValuesFromDefaults()
}

onBeforeUnmount(() => {
  if (retryTimer) clearInterval(retryTimer)
})

const publicPhones = computed(() => props.contacts?.phones?.filter(Boolean).slice(0, 3) || [])
const publicEmails = computed(() => props.contacts?.emails?.filter(Boolean).slice(0, 3) || [])
const telHref = (p: string) => 'tel:' + p.replace(/[^0-9+]/g, '')
const mailHref = (e: string) => safeHref('mailto:' + e) || ''
const formLinkHref = (f: FormFieldDef, suffix?: string) => (suffix ? `${suffix}#${fieldDomId(f.key)}` : `#${fieldDomId(f.key)}`)
</script>

<template>
  <section class="lead-form-block" :data-form-id="formId" aria-live="polite">
    <div v-if="loading && !fields.length" class="form-card" aria-busy="true">
      <h2 class="section-title" style="font-size: 24px; line-height: 34px">{{ formTitle }}</h2>
      <p>正在读取已发布表单版本…</p>
    </div>

    <div v-else-if="defError && !fields.length" class="alert alert-warn" role="status">
      <span class="icon" aria-hidden="true">⚠</span>
      <div>
        <strong>表单暂时无法打开</strong>
        <p style="margin: 4px 0 8px">{{ defError.message }}（{{ defError.code }}）</p>
        <button type="button" class="btn btn-outline btn-sm" @click="loadDefinition()">重新加载表单</button>
      </div>
    </div>

    <div v-else-if="formClosed" class="form-card" data-testid="form-closed">
      <span class="status-pill status-neutral">已停止受理</span>
      <h2 style="margin-top: 12px">该表单当前未开放</h2>
      <p>表单已停用或不在启用有效期内，当前无法提交。您可以通过以下公开联系方式联系我们：</p>
      <ul v-if="publicPhones.length || publicEmails.length" class="contact-list">
        <li v-for="p in publicPhones" :key="p">电话：<a :href="telHref(p)">{{ p }}</a></li>
        <li v-for="e in publicEmails" :key="e">邮箱：<a :href="mailHref(e)">{{ e }}</a></li>
      </ul>
      <p v-else>暂时无法获取公开电话，请稍后再访问本站首页查看最新公告。</p>
      <div style="margin-top: 12px">
        <button type="button" class="btn btn-outline btn-sm" @click="reloadPage">刷新页面重试</button>
      </div>
    </div>

    <div v-else-if="receipt" class="receipt-card" data-testid="form-receipt">
      <span class="status-pill status-success">✓ 已受理</span>
      <h2 ref="receiptHeading" tabindex="-1" style="margin: 12px 0; font-size: 24px">{{ receipt.message }}</h2>
      <p>受理编号（请妥善保存，便于后续核对）：</p>
      <div class="receipt-code" data-testid="receipt-code">{{ receipt.receipt }}</div>
      <p style="margin-top: 16px; color: #52617a">{{ receiptNote }}</p>
      <div class="form-submit-row">
        <button type="button" class="btn btn-outline" @click="resetForAnother">再提交一份咨询</button>
      </div>
    </div>

    <form v-else class="form-card" novalidate @submit.prevent="onSubmit">
      <div class="section-head" style="margin-bottom: 20px">
        <h2 style="font-size: 26px; line-height: 36px; margin-bottom: 6px">{{ formTitle }}</h2>
        <p class="req-note">带 <span class="required-star">*</span> 为必填项；提交内容经服务端校验后独立留档。</p>
      </div>

      <div
        v-if="revisionBanner"
        ref="revisionAlertEl"
        class="alert alert-warn"
        tabindex="-1"
        role="status"
        data-testid="revision-banner"
      >
        <div>{{ revisionBanner }}</div>
      </div>

      <div v-if="banner" class="alert" :class="`alert-${banner.type === 'error' ? 'error' : banner.type}`" role="alert" data-testid="form-banner">
        <div>{{ banner.text }}</div>
      </div>

      <div v-if="hasRequiredFileField" class="alert alert-warn" data-testid="required-file-blocked">
        当前表单含必传附件字段，但访客附件核验接口（API-01-026～028）尚未在后端开放。为避免提交未核验附件，暂不可提交。
      </div>

      <div v-if="Object.keys(fieldErrors).length > 1" class="alert alert-error" aria-label="错误汇总">
        <ul style="margin: 0; padding-left: 18px">
          <li v-for="f in formFieldsGrid.filter((x) => fieldErrors[x.key])" :key="f.key">
            <a :href="formLinkHref(f)" @click.prevent="focusById(fieldDomId(f.key))">{{ labelForField(f, fieldLabels) }}：{{ fieldErrors[f.key] }}</a>
          </li>
          <li v-if="fieldErrors.consent">{{ fieldErrors.consent }}</li>
        </ul>
      </div>

      <div class="form-grid">
        <template v-for="f in formFieldsGrid" :key="f.key">
          <div class="form-field" :class="{ 'full-width': f.type === 'textarea' || f.type === 'radio' || (f.type === 'checkbox' && f.options.length > 0) || f.type === 'file' }">
            <label v-if="!['radio', 'checkbox'].includes(f.type)" class="form-label" :for="fieldDomId(f.key)">
              {{ labelForField(f, fieldLabels) }}<span v-if="f.required" class="required-star" aria-label="必填">*</span>
            </label>
            <span v-else class="form-label" :id="fieldDomId(f.key) + '-label'">
              {{ labelForField(f, fieldLabels) }}<span v-if="f.required" class="required-star" aria-label="必填">*</span>
            </span>

            <input
              v-if="['text', 'mobile', 'phone', 'email'].includes(f.type) || (!['textarea', 'select', 'radio', 'checkbox', 'date', 'file', 'consent'].includes(f.type))"
              :id="fieldDomId(f.key)"
              :type="f.type === 'email' ? 'email' : f.type === 'mobile' || f.type === 'phone' ? 'tel' : 'text'"
              :inputmode="f.type === 'mobile' || f.type === 'phone' || f.type === 'number' ? 'tel' : undefined"
              :autocomplete="f.type === 'email' ? 'email' : f.type === 'mobile' || f.type === 'phone' ? 'tel' : f.key === 'name' || f.key === 'person' ? 'name' : f.key.includes('company') ? 'organization' : undefined"
              class="form-input"
              :value="typeof values[f.key] === 'string' ? values[f.key] as string : ''"
              :required="f.required"
              :aria-required="f.required || undefined"
              :aria-invalid="fieldErrors[f.key] ? 'true' : undefined"
              :aria-describedby="fieldErrors[f.key] ? fieldDomId(f.key) + '-err' : undefined"
              maxlength="2000"
              @input="setTextValue(f.key, ($event.target as HTMLInputElement).value)"
            />

            <textarea
              v-else-if="f.type === 'textarea'"
              :id="fieldDomId(f.key)"
              class="form-textarea"
              :value="typeof values[f.key] === 'string' ? values[f.key] as string : ''"
              :required="f.required"
              :aria-required="f.required || undefined"
              :aria-invalid="fieldErrors[f.key] ? 'true' : undefined"
              :aria-describedby="fieldErrors[f.key] ? fieldDomId(f.key) + '-err' : undefined"
              rows="4"
              maxlength="2000"
              @input="setTextValue(f.key, ($event.target as HTMLTextAreaElement).value)"
            />

            <select
              v-else-if="f.type === 'select'"
              :id="fieldDomId(f.key)"
              class="form-select"
              :value="typeof values[f.key] === 'string' ? values[f.key] as string : ''"
              :aria-invalid="fieldErrors[f.key] ? 'true' : undefined"
              :aria-describedby="fieldErrors[f.key] ? fieldDomId(f.key) + '-err' : undefined"
              @change="setTextValue(f.key, ($event.target as HTMLSelectElement).value)"
            >
              <option value="">请选择{{ labelForField(f, fieldLabels) }}</option>
              <option v-for="opt in f.options" :key="opt.value" :value="opt.value">{{ opt.label }}</option>
            </select>

            <input
              v-else-if="f.type === 'date'"
              :id="fieldDomId(f.key)"
              type="date"
              class="form-input"
              :value="typeof values[f.key] === 'string' ? values[f.key] as string : ''"
              @input="setTextValue(f.key, ($event.target as HTMLInputElement).value)"
            />

            <div
              v-else-if="f.type === 'radio'"
              class="radio-group"
              role="radiogroup"
              :aria-labelledby="fieldDomId(f.key) + '-label'"
            >
              <label v-for="opt in f.options" :key="opt.value" class="check-label">
                <input
                  type="radio"
                  :name="fieldDomId(f.key)"
                  :value="opt.value"
                  :checked="values[f.key] === opt.value"
                  @change="setTextValue(f.key, opt.value)"
                />
                <span>{{ opt.label }}</span>
              </label>
            </div>

            <div
              v-else-if="f.type === 'checkbox' && f.options.length > 0"
              class="checkbox-group"
              role="group"
              :aria-labelledby="fieldDomId(f.key) + '-label'"
            >
              <label v-for="opt in f.options" :key="opt.value" class="check-label">
                <input
                  type="checkbox"
                  :value="opt.value"
                  :checked="Array.isArray(values[f.key]) && (values[f.key] as unknown[]).map(String).includes(opt.value)"
                  @change="toggleCheckboxValue(f.key, opt.value, ($event.target as HTMLInputElement).checked)"
                />
                <span>{{ opt.label }}</span>
              </label>
            </div>

            <div v-else-if="f.type === 'checkbox' && f.options.length === 0" class="checkbox-group">
              <label class="check-label">
                <input
                  type="checkbox"
                  :checked="values[f.key] === true || values[f.key] === 'true'"
                  @change="values[f.key] = ($event.target as HTMLInputElement).checked"
                />
                <span>确认{{ labelForField(f, fieldLabels) }}</span>
              </label>
            </div>

            <div v-else-if="f.type === 'file'">
              <input :id="fieldDomId(f.key)" type="file" class="form-input" disabled />
              <p class="req-note" style="margin: 4px 0 0">
                附件上传接口（API-01-026～028）当前未在后端开放，暂不接收未核验文件。
              </p>
            </div>

            <p v-if="fieldErrors[f.key]" :id="fieldDomId(f.key) + '-err'" class="field-error" role="alert">
              <span aria-hidden="true">!</span>{{ fieldErrors[f.key] }}
            </p>
          </div>
        </template>
      </div>

      <div v-if="challengeRequired || fields.some((f) => f.type === 'captcha')" class="form-field" style="margin-top: 16px">
        <label class="form-label" :for="fieldDomId('__challenge')">安全验证票据<span class="required-star">*</span></label>
        <input
          :id="fieldDomId('__challenge')"
          v-model="challenge"
          type="text"
          class="form-input"
          maxlength="256"
          placeholder="请输入运营方提供的安全验证票据"
          :aria-invalid="fieldErrors.challenge ? 'true' : undefined"
          :aria-describedby="fieldErrors.challenge ? fieldDomId('__challenge') + '-err' : undefined"
          @input="clearFieldError('challenge')"
        />
        <p v-if="fieldErrors.challenge" :id="fieldDomId('__challenge') + '-err'" class="field-error">{{ fieldErrors.challenge }}</p>
      </div>

      <div class="consent-box" :class="{ 'has-error': fieldErrors.consent }">
        <label class="check-label" style="align-items: flex-start; text-align: left">
          <input
            :id="fieldDomId('__consent')"
            type="checkbox"
            style="margin-top: 3px"
            :checked="consent || isConsentChecked(consentField ? values[consentField.key] : false)"
            :aria-invalid="fieldErrors.consent ? 'true' : undefined"
            :aria-describedby="fieldErrors.consent ? fieldDomId('__consent') + '-err' : undefined"
            @change="onMasterConsentChange(($event.target as HTMLInputElement).checked)"
          />
          <span>{{ effectiveConsentText }}<span class="required-star" aria-label="必填">*</span></span>
        </label>
        <p v-if="fieldErrors.consent" :id="fieldDomId('__consent') + '-err'" class="field-error">{{ fieldErrors.consent }}</p>
      </div>

      <div class="form-submit-row">
        <button
          type="submit"
          class="btn btn-primary"
          :disabled="submitting || retrySeconds > 0 || hasRequiredFileField"
          :aria-busy="submitting || undefined"
          data-testid="form-submit"
        >
          {{ submitting ? '提交中，请勿重复点击…' : retrySeconds > 0 ? `请 ${retrySeconds} 秒后重试` : '提交预约与咨询' }}
        </button>
        <span class="req-note" role="status">
          {{ submitting ? '正在提交，请稍候' : '重复点击不会重复提交；网络重试自动沿用原提交标识。' }}
        </span>
      </div>
    </form>
  </section>
</template>
