<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { cmsB2Api, listRecords } from '@/lib/apiB2'
import { ApiClientError } from '@/lib/http'
import { buildSubmissionPayload } from '@/lib/b2Logic'
import { str, type Row } from '@/lib/b2Types'
import ErrorBanner from '@/components/ErrorBanner.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'

const props = defineProps<{
  formId: string
  siteId?: string
  publicHost?: string
}>()

const loading = ref(false)
const submitting = ref(false)
const formMeta = ref<Row | null>(null)
const fields = ref<Array<{ key: string; type: string; required: boolean; options: string[] }>>([])
const values = reactive<Record<string, string>>({})
const challenge = ref('')
const needChallenge = ref(false)
const consent = ref(false)
const error = ref<unknown>(null)
const fieldError = ref('')
const receipt = ref<{ receipt: string; message: string } | null>(null)
let attemptScope = ''

const verifiedDomains = ref<Row[]>([])
const publicHostInput = ref('')
const effectiveHost = computed(() => publicHostInput.value.trim())

const hasForm = computed(() => Boolean(props.formId))

async function resolveDomainOptions() {
  if (props.publicHost?.trim()) {
    publicHostInput.value = props.publicHost.trim()
  }
  try {
    const rows = await listRecords('cms-domain')
    verifiedDomains.value = (rows || []).filter(
      (d) => str(d, 'verify_state') === 'verified' && !d.released_at && (!props.siteId || str(d, 'site_id') === props.siteId),
    )
    if (!publicHostInput.value && verifiedDomains.value.length) {
      const primary = verifiedDomains.value.find((d) => Boolean(d.primary_flag)) || verifiedDomains.value[0]
      publicHostInput.value = str(primary, 'host')
    }
  } catch {
    verifiedDomains.value = []
  }
}

onMounted(() => {
  void resolveDomainOptions()
})

async function loadForm() {
  receipt.value = null
  error.value = null
  fieldError.value = ''
  formMeta.value = null
  fields.value = []
  if (!props.formId) return
  loading.value = true
  try {
    const data = await cmsB2Api.publicForm(props.formId, effectiveHost.value || undefined)
    formMeta.value = data
    const list = Array.isArray(data.fields) ? data.fields : []
    fields.value = list.map((raw) => {
      const r = (raw || {}) as Row
      return {
        key: str(r, 'key'),
        type: str(r, 'type') || 'text',
        required: Boolean(r.required),
        options: Array.isArray(r.options) ? r.options.map((x) => String(x)) : [],
      }
    })
    for (const k of Object.keys(values)) delete values[k]
    for (const f of fields.value) values[f.key] = ''
    attemptScope = `public-submit:${props.formId}:${crypto.randomUUID()}`
  } catch (err) {
    error.value = err
  } finally {
    loading.value = false
  }
}

watch(() => [props.formId, props.siteId], () => {
  void resolveDomainOptions().then(() => loadForm())
}, { immediate: true })

async function submit() {
  if (submitting.value || !formMeta.value) return
  error.value = null
  fieldError.value = ''
  const built = buildSubmissionPayload(fields.value, values)
  if (!built.ok) {
    fieldError.value = built.error || '字段校验失败'
    return
  }
  if (!consent.value) {
    fieldError.value = '请勾选同意隐私政策与信息处理授权（consent 必须为 true）'
    return
  }
  if (needChallenge.value && !challenge.value.trim()) {
    fieldError.value = '当前表单开启了验证码防护，请填写有效挑战凭证'
    return
  }
  submitting.value = true
  try {
    const body: Parameters<typeof cmsB2Api.publicSubmit>[1] = {
      revision: Number(formMeta.value.revision || 1),
      payload: built.payload,
      consent: true,
      attribution: { source: 'admin-sandbox' },
    }
    if (challenge.value.trim()) body.challenge = challenge.value.trim()
    const res = await cmsB2Api.publicSubmit(props.formId, body, body.revision, attemptScope, effectiveHost.value || undefined)
    const receiptText = typeof res.receipt === 'string' ? res.receipt : String(res.submission_id || '')
    const message = typeof res.message === 'string' ? res.message : '提交成功'
    receipt.value = { receipt: receiptText, message }
    ElMessage.success('表单已受理')
    attemptScope = `public-submit:${props.formId}:${crypto.randomUUID()}`
  } catch (err) {
    if (err instanceof ApiClientError && err.code === '01_004_REVISION') {
      const savedValues = { ...values }
      await loadForm()
      for (const f of fields.value) {
        if (savedValues[f.key]) values[f.key] = savedValues[f.key]
      }
      error.value = null
      fieldError.value = '表单已升级（01_004_REVISION），已重新加载最新发布字段并保留您的非敏感输入，请核对后重新提交。'
    } else {
      error.value = err
      if (err instanceof ApiClientError && err.code === '01_004_CHALLENGE') needChallenge.value = true
    }
  } finally {
    submitting.value = false
  }
}
</script>

<template>
  <div class="sandbox-box" v-loading="loading" data-test="public-form-sandbox">
    <div class="muted" style="font-size: 12px; margin-bottom: 10px">
      真实公开接口链路：GET /public/forms/{{ formId.slice(0, 8) }}… → POST /public/forms/…/submissions（携带会话 CSRF、幂等键与 revision 对应 If-Match）。
      后端 §13.1 安全加固：Host 须命中本站 verified 绑定域名、写请求 Origin 同源且站点 active 且已发布；本地开发代理将下方所选已核验域名写入 Host/Origin 后转发后端。
    </div>

    <div class="host-bar" style="margin-bottom: 12px">
      <el-select
        v-model="publicHostInput"
        filterable
        allow-create
        placeholder="选择/输入本站已核验（verified）域名 host"
        style="width: 100%; max-width: 420px"
        data-test="sandbox-public-host"
        @change="loadForm"
      >
        <el-option v-for="d in verifiedDomains" :key="str(d, 'id')" :value="str(d, 'host')" :label="`${str(d, 'host')}${d.primary_flag ? '（主域）' : ''}`" />
      </el-select>
      <div v-if="!verifiedDomains.length" class="muted" style="font-size: 12px; margin-top: 4px" data-test="sandbox-no-verified-domain-hint">
        提示：本站未在列表中匹配到 verified 域名（若站点含 127.0.0.1 verified 域名亦可直接填写）；未核验或他站域名将被服务端 403 ORIGIN_FORBIDDEN 拒绝。
      </div>
    </div>

    <el-alert v-if="receipt" type="success" :closable="false" show-icon style="margin-bottom: 12px" data-test="sandbox-receipt">
      <template #title>公开受理回执（不泄露 CRM 匹配/负责人/报价信息）</template>
      <div>message：{{ receipt.message }}</div>
      <div class="mono">receipt：{{ receipt.receipt }}</div>
    </el-alert>

    <ErrorBanner v-if="error" :error="error" title="表单未受理（未核验域名/跨站来源/维护态或未发布将被服务端拒绝）" @close="error = null" />

    <el-form v-if="formMeta" label-position="top" @submit.prevent="submit">
      <div class="muted" style="font-size: 12px; margin-bottom: 10px">当前表单发布版本 revision = {{ formMeta.revision }}（提交时锁定并传入 If-Match）</div>
      <el-form-item
        v-for="f in fields"
        :key="f.key"
        :label="`${f.key}（${f.type}）${f.required ? ' *必填' : ''}`"
      >
        <el-select v-if="f.type === 'select' || f.type === 'radio'" v-model="values[f.key]" clearable style="width: 100%" :placeholder="f.options.length ? '请选择' : '输入选项值'">
          <el-option v-if="!f.options.length" :label="'自定义文本（未配置 options）'" :value="''" disabled />
          <el-option v-for="opt in f.options" :key="opt" :label="opt" :value="opt" />
        </el-select>
        <el-input v-else v-model="values[f.key]" :type="f.type === 'textarea' ? 'textarea' : 'text'" maxlength="2000" :data-test="`sandbox-field-${f.key}`" />
      </el-form-item>

      <el-form-item label="挑战验证凭证 challenge（仅开启 guard.challenge 时需要）">
        <el-input v-model="challenge" placeholder="未开启 challenge 可留空；后端要求时填写有效凭证" />
      </el-form-item>
      <el-form-item label="隐私授权 consent（必选）" required>
        <el-checkbox v-model="consent" data-test="sandbox-consent">我已阅读并同意隐私政策，授权基于本次咨询处理上述联系方式</el-checkbox>
      </el-form-item>
      <div v-if="fieldError" class="field-error-msg" role="alert" data-test="sandbox-field-error">{{ fieldError }}</div>
      <div style="margin-top: 14px" class="actions-row">
        <el-button type="primary" native-type="button" :loading="submitting" :disabled="submitting || loading" data-test="sandbox-submit-btn" @click="submit">
          {{ submitting ? '提交中（幂等锁定）…' : '提交预约 / 咨询' }}
        </el-button>
        <el-button :disabled="submitting" @click="loadForm">重新加载表单版本</el-button>
      </div>
    </el-form>

    <EmptyBlock
      v-else-if="!loading && !error"
      description="请选择或传入一个表单 ID（仅启用中、站点 active 已发布且使用本站 verified 域名访问时可公开读取与提交）"
    />
  </div>
</template>

<style scoped>
.sandbox-box {
  border: 1px solid var(--color-border);
  border-radius: 10px;
  padding: 16px 18px;
  background: #fff;
}
</style>
