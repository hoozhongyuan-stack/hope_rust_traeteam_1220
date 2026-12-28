<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import { previewWfApproval, submitWfApproval } from '@/lib/apiWorkflow'
import {
  APPROVAL_RESOURCE_SPECS,
  WF_INSTANCE_STATE_META,
  approvalSpecOf,
  metaOf,
  wfPerm,
} from '@/lib/workflowCatalog'
import {
  consumeRelaunchDraft,
  isSafeLocalReturnPath,
  isUuid,
  parseLaunchQuery,
} from '@/lib/workflowRules'
import WfErrorAlert from '@/components/workflow/WfErrorAlert.vue'
import WfTag from '@/components/workflow/WfTag.vue'

const route = useRoute()
const router = useRouter()
const session = useSessionStore()
const can = (code: string) => session.can(code)

const supportedSpecs = computed(() => APPROVAL_RESOURCE_SPECS.filter((s) => s.snapshotSupported))
const unsupportedSpecs = computed(() => APPROVAL_RESOURCE_SPECS.filter((s) => !s.snapshotSupported))

const form = reactive({
  resource: 'ct_version',
  action: 'sm0303-1-a03',
  object_id: '',
  source_version: 1,
  prior_id: '',
  formText: '{\n  "note": ""\n}',
})

const currentSpec = computed(() => approvalSpecOf(form.resource))
const allowedActions = computed(() => currentSpec.value?.allowedActions || [])

const previewLoading = ref(false)
const previewError = ref<unknown>(null)
const previewData = ref<Record<string, unknown> | null>(null)
const lastPreviewKey = ref('')

const submitDialogVisible = ref(false)
const submitConfirmed = ref(false)
const submitting = ref(false)
const submitError = ref<unknown>(null)
const submitResult = ref<Record<string, unknown> | null>(null)
const relaunchNotice = ref('')
const returnUrl = ref('')

const formParsed = computed<{ ok: boolean; value: Record<string, unknown>; error?: string }>(() => {
  try {
    const v = JSON.parse(form.formText || '{}') as unknown
    if (!v || typeof v !== 'object' || Array.isArray(v)) return { ok: false, value: {}, error: '补充表单 form 须为 JSON 对象（{}）' }
    return { ok: true, value: v as Record<string, unknown> }
  } catch (e) {
    return { ok: false, value: {}, error: `补充表单 JSON 语法错误：${(e as Error).message}` }
  }
})

const formValid = computed(() => isUuid(form.object_id) && Number.isSafeInteger(form.source_version) && form.source_version >= 1 && formParsed.value.ok && Boolean(form.resource) && Boolean(form.action))

const previewStale = computed(() => {
  if (!previewData.value) return false
  return lastPreviewKey.value !== previewKey()
})

function previewKey(): string {
  return JSON.stringify([form.resource, form.object_id.trim(), form.action, form.source_version])
}

function onResourceChange(r: string) {
  const spec = approvalSpecOf(r)
  form.action = spec ? spec.canonicalAction : ''
  previewData.value = null
}

function applyInitialQuery() {
  const parsed = parseLaunchQuery(route.query as Record<string, unknown>)
  if (parsed.resource) {
    form.resource = parsed.resource
    form.action = approvalSpecOf(parsed.resource)?.canonicalAction || ''
  }
  if (parsed.action) form.action = parsed.action
  if (parsed.object_id) form.object_id = parsed.object_id
  if (parsed.source_version) form.source_version = parsed.source_version
  if (parsed.prior_id) form.prior_id = parsed.prior_id
  if (parsed.return_url) returnUrl.value = parsed.return_url

  if (String(route.query.fromRelaunch || '') === '1' && session.me?.account_id) {
    const draft = consumeRelaunchDraft(sessionStorage, session.me.account_id)
    if (draft) {
      if (approvalSpecOf(draft.resource)) form.resource = draft.resource
      form.action = draft.action
      if (draft.object_id) form.object_id = draft.object_id
      if (draft.source_version) form.source_version = draft.source_version
      if (draft.prior_id) form.prior_id = draft.prior_id
      form.formText = JSON.stringify(draft.form || {}, null, 2)
      relaunchNotice.value = '已从「我的申请与补正」带入新表单草稿（读取后已清理本地暂存）。请核对原单最新 source_version 并重新预览后再提交；申请人身份与权限仍由服务端按当前会话确定。'
    }
  }
}

onMounted(applyInitialQuery)

async function runPreview() {
  previewError.value = null
  if (!isUuid(form.object_id.trim())) {
    previewError.value = Object.assign(new Error('object_id 须为业务原单的合法 UUID'), { code: 'INVALID_FIELD', status: 422 })
    return
  }
  previewLoading.value = true
  try {
    const res = await previewWfApproval(form.resource, form.object_id.trim(), form.action, form.source_version)
    previewData.value = res.data
    lastPreviewKey.value = previewKey()
  } catch (e) {
    previewError.value = e
  } finally {
    previewLoading.value = false
  }
}

const previewPath = computed(() => {
  const p = previewData.value?.path
  return Array.isArray(p) ? (p as Array<Record<string, unknown>>) : []
})
const previewWarnings = computed(() => {
  const w = previewData.value?.warnings
  return Array.isArray(w) ? w : []
})

function openSubmitConfirm() {
  submitError.value = null
  submitConfirmed.value = false
  if (!formValid.value) {
    submitError.value = Object.assign(new Error(!formParsed.value.ok ? formParsed.value.error : '请完整填写 resource、action、object_id（UUID）、source_version（正整数）'), { code: 'INVALID_FIELD', status: 422 })
    return
  }
  submitDialogVisible.value = true
}

let lastSubmitInput: { resource: string; object_id: string; action: string; source_version: number; form: Record<string, unknown>; prior_id?: string | null } | null = null

async function executeSubmit() {
  if (submitting.value || !lastSubmitInput) return
  submitting.value = true
  submitError.value = null
  try {
    const res = await submitWfApproval(lastSubmitInput)
    submitResult.value = res.data
    submitDialogVisible.value = false
    ElMessage.success(`审批申请提交成功${res.data.state === 'approved' ? '（首节点直接终结，已批准）' : '，已进入审批流程'}`)
    previewData.value = null
  } catch (e) {
    submitError.value = e
    submitDialogVisible.value = false
  } finally {
    submitting.value = false
  }
}

function confirmAndSubmit() {
  if (submitting.value || !formParsed.value.ok) return
  lastSubmitInput = {
    resource: form.resource,
    object_id: form.object_id.trim(),
    action: form.action,
    source_version: form.source_version,
    form: formParsed.value.value,
    prior_id: form.prior_id.trim() || null,
  }
  void executeSubmit()
}

function retryLastSubmit() {
  // 网络失败重试：复用完全相同的参数对象（body 不变 -> http.ts 内容寻址复用同一 Idempotency-Key）
  if (lastSubmitInput && !submitting.value) void executeSubmit()
}

function handleSubmitErrorRefresh() {
  // 412/428/原单变化：只重新预览并聚焦字段，绝不自动重放提交
  submitError.value = null
  if (formValid.value) void runPreview()
}

function goMine() {
  void router.push('/approval/mine')
}

function safeReturn() {
  if (isSafeLocalReturnPath(returnUrl.value)) void router.push(returnUrl.value)
}

function fillSampleNote() {
  form.formText = JSON.stringify({ note: '业务部门补充说明（非关键字段）', contact: '对接人分机 8001' }, null, 2)
}

const snapshotPreviewFields = computed(() => currentSpec.value?.snapshotFields || [])
</script>

<template>
  <div class="page" data-ui-code="UI-10-03" data-test="ui-10-03">
    <div class="page-header">
      <div>
        <h2>发起审批 <el-tag size="small" effect="plain" type="info">UI-10-03</el-tag></h2>
        <p class="muted">路径预览（005）与提交申请（006） · 申请人身份完全由服务端会话决定（body 不接受也不透传 applicant_id）</p>
      </div>
      <div class="header-actions">
        <el-button v-if="isSafeLocalReturnPath(returnUrl)" size="small" plain type="primary" @click="safeReturn">返回原业务模块（安全内链）</el-button>
      </div>
    </div>

    <el-alert v-if="relaunchNotice" type="success" :closable="true" show-icon class="mb12" title="已带入补正新发起草稿" :description="relaunchNotice" @close="relaunchNotice = ''" />

    <el-alert type="info" :closable="false" show-icon class="mb12"
      title="身份与数据边界说明（服务端最终判定）"
      description="申请人 = 当前登录会话账号（服务端解析 employee_id / account_id），深链或表单参数不可指定他人身份。业务快照字段由后端 snapshot_for 从业务原单读取；您填写的「补充表单 form」会存入 form_snapshot.form 供审批人参考。" />

    <el-row :gutter="14">
      <el-col :span="11" :xs="24" :md="11">
        <el-card shadow="never">
          <template #header><span>发起信息填写</span></template>
          <el-form label-position="top" @submit.prevent>
            <el-form-item label="业务资源 resource（白名单 ApprovalBindingSpec）" required>
              <el-select :model-value="form.resource" filterable style="width: 100%" data-test="launch-resource" @update:model-value="(v: string) => { form.resource = v; onResourceChange(v) }">
                <el-option-group label="可正常生成快照的 17 类资源（推荐）">
                  <el-option v-for="s in supportedSpecs" :key="s.resource" :label="s.label" :value="s.resource" />
                </el-option-group>
                <el-option-group label="后端 snapshot_for 尚未实现的 9 类资源（提交会返回 10_006_SOURCE_CHANGED，供契约验证）">
                  <el-option v-for="s in unsupportedSpecs" :key="s.resource" :label="s.label" :value="s.resource" />
                </el-option-group>
              </el-select>
            </el-form-item>

            <el-alert v-if="currentSpec && !currentSpec.snapshotSupported" type="warning" :closable="false" class="mb12"
              :title="`资源 ${currentSpec.resource} 后端快照接口暂未实现`"
              description="服务端 snapshot_for 对该资源返回 None，提交审批将被后端拒绝（422 10_006_SOURCE_CHANGED）。预览同样依赖快照，建议改用上方 17 类已支持资源。" />

            <el-form-item label="申请动作 action" required>
              <el-select v-model="form.action" filterable style="width: 100%">
                <el-option v-for="a in allowedActions" :key="a" :label="a" :value="a" />
              </el-select>
              <div class="muted small">后端会归一为 canonical 动作：<code>{{ currentSpec?.canonicalAction || form.action }}</code>；模板匹配、查重与快照校验均基于该动作。</div>
            </el-form-item>

            <el-form-item label="原业务单据 ID object_id（UUID）" required :error="form.object_id && !isUuid(form.object_id.trim()) ? '请输入合法 UUID' : ''">
              <el-input v-model="form.object_id" placeholder="业务原单主键 UUID（如 ct_version.id / svc_charge.id）" data-test="launch-object-id" clearable />
            </el-form-item>

            <el-form-item label="原单当前版本号 source_version（必须等于原单 row_version）" required>
              <div class="sv-row">
                <el-input-number v-model="form.source_version" :min="1" :step="1" step-strictly data-test="launch-source-version" />
                <span class="muted small">原单自创建后未更新时通常为 1；每次业务修改会递增</span>
              </div>
            </el-form-item>

            <el-form-item label="重提前序实例 prior_id（选填 UUID，关联前次撤回/驳回记录）">
              <el-input v-model="form.prior_id" placeholder="选填：前次审批实例 UUID" clearable />
            </el-form-item>

            <el-form-item :label="`补充表单 form（JSON 对象${snapshotPreviewFields.length ? '，服务端额外强制核对快照字段：' + snapshotPreviewFields.join('/') : ''}）`" :error="formParsed.ok ? '' : formParsed.error">
              <div style="width: 100%">
                <div class="mb4">
                  <el-button size="small" text type="primary" @click="fillSampleNote">填入说明字段示例</el-button>
                </div>
                <el-input v-model="form.formText" type="textarea" :rows="6" data-test="launch-form-json" />
              </div>
            </el-form-item>

            <el-form-item label="附件绑定 / 上传（按 B5-BLK-02 未批暂停）">
              <div class="disabled-upload">
                <el-button size="small" disabled>上传并绑定附件（暂停开放）</el-button>
                <div class="muted small mt4">依据 docs/PROGRESS.md B5-BLK-02（TBD-100/104/106 未批），前端禁用附件上传与绑定入口，提交时不传 file_ids（服务端按空数组处理）。</div>
              </div>
            </el-form-item>

            <div class="btn-group submit-bar">
              <el-button :loading="previewLoading" :disabled="previewLoading || !can('api.10.005')" data-test="btn-preview" @click="runPreview">
                {{ can('api.10.005') ? '预览审批路径（005）' : '无预览权限（api.10.005）' }}
              </el-button>
              <el-button type="primary" :disabled="!can('api.10.006')" data-test="btn-open-submit" @click="openSubmitConfirm">
                {{ can('api.10.006') ? '提交审批申请（006）' : '无提交权限（api.10.006）' }}
              </el-button>
            </div>
          </el-form>
        </el-card>
      </el-col>

      <el-col :span="13" :xs="24" :md="13">
        <el-card shadow="never" class="mb12">
          <template #header>
            <div class="card-head">
              <span>路径预览结果（API-10-005 · 只读试算不建单）</span>
              <el-tag v-if="previewStale" size="small" type="warning">表单参数已修改，预览结果非最新</el-tag>
            </div>
          </template>
          <WfErrorAlert v-if="previewError" :error="previewError" @close="previewError = null" @retry="runPreview" />
          <el-empty v-if="!previewData && !previewLoading && !previewError" description="填写 object_id 与 source_version 后点击「预览审批路径（005）」查看审批链路" :image-size="80" />
          <template v-if="previewData">
            <div class="small muted mb8">匹配版本 version_id：<code>{{ previewData.version_id || '—' }}</code></div>
            <el-alert v-if="previewWarnings.length" type="warning" :closable="false" class="mb8" title="预览提示 warnings">
              <ul class="plain-ul"><li v-for="(w, i) in previewWarnings" :key="i">{{ String(w) }}</li></ul>
            </el-alert>
            <el-timeline v-if="previewPath.length" class="mt8">
              <el-timeline-item v-for="(p, i) in previewPath" :key="i" :timestamp="`节点 ${i + 1}`" placement="top">
                <el-card shadow="never" class="path-card">
                  <div><strong>节点编码：<code>{{ p.node || p.code || p.node_code || '—' }}</code></strong></div>
                  <div class="small muted">候选角色：{{ Array.isArray(p.roles) ? (p.roles as unknown[]).map(String).join(', ') || '—' : '—' }}</div>
                  <div class="small muted">解析员工：{{ Array.isArray(p.employees) ? (p.employees as unknown[]).map(String).join(', ') || '—' : '—' }}</div>
                </el-card>
              </el-timeline-item>
            </el-timeline>
            <el-empty v-else description="预览返回路径为空（可能直接走结束节点）" :image-size="60" />
          </template>
        </el-card>

        <el-card shadow="never" data-test="submit-result-card">
          <template #header><span>提交结果（API-10-006）</span></template>
          <WfErrorAlert
            v-if="submitError"
            :error="submitError"
            context="wf_instance"
            @close="submitError = null"
            @retry="retryLastSubmit"
            @refresh="handleSubmitErrorRefresh"
            @route-mine="goMine"
          />
          <el-empty v-if="!submitResult && !submitError" description="尚未提交审批；提交成功后此处展示实例 ID、状态与单号信息" :image-size="80" />
          <template v-if="submitResult">
            <el-alert type="success" :closable="false" show-icon title="审批提交请求已被服务端受理" class="mb12" />
            <el-descriptions :column="2" border size="small">
              <el-descriptions-item label="实例 ID" :span="2"><code>{{ submitResult.instance_id || submitResult.id }}</code></el-descriptions-item>
              <el-descriptions-item label="状态">
                <WfTag :label="metaOf(WF_INSTANCE_STATE_META, submitResult.state).label" :type="metaOf(WF_INSTANCE_STATE_META, submitResult.state).type" :code="String(submitResult.state || '')" />
              </el-descriptions-item>
              <el-descriptions-item label="单号 number">{{ submitResult.number || '—（可在我的申请中按 ID 查看）' }}</el-descriptions-item>
              <el-descriptions-item label="row_version">{{ submitResult.row_version }}</el-descriptions-item>
              <el-descriptions-item label="返回字段说明">实例最新真实 row_version 以详情接口为准</el-descriptions-item>
            </el-descriptions>
            <div class="btn-group mt12">
              <el-button type="primary" plain size="small" @click="goMine">前往「我的申请与补正」查看详情</el-button>
              <el-button size="small" @click="submitResult = null">继续发起下一笔</el-button>
              <el-button v-if="isSafeLocalReturnPath(returnUrl)" size="small" text type="primary" @click="safeReturn">返回原模块</el-button>
            </div>
          </template>
        </el-card>
      </el-col>
    </el-row>

    <el-dialog v-model="submitDialogVisible" title="确认提交审批申请（API-10-006）" width="640px" :close-on-click-modal="!submitting">
      <WfErrorAlert v-if="submitError" :error="submitError" @close="submitError = null" @retry="retryLastSubmit" @refresh="handleSubmitErrorRefresh" @route-mine="goMine" />
      <el-descriptions :column="1" border size="small">
        <el-descriptions-item label="申请人（服务端会话确定）">{{ session.me?.display_name || session.me?.display_name || '当前登录员工' }}（账号 <code>{{ session.me?.account_id }}</code>）</el-descriptions-item>
        <el-descriptions-item label="业务资源 / 动作">{{ form.resource }} / <code>{{ form.action }}</code></el-descriptions-item>
        <el-descriptions-item label="原单 object_id"><code>{{ form.object_id }}</code></el-descriptions-item>
        <el-descriptions-item label="原单 source_version">{{ form.source_version }}</el-descriptions-item>
        <el-descriptions-item label="prior_id">{{ form.prior_id || '（无）' }}</el-descriptions-item>
        <el-descriptions-item label="补充表单 form"><pre class="mini-pre">{{ JSON.stringify(formParsed.value, null, 2) }}</pre></el-descriptions-item>
        <el-descriptions-item label="幂等与防重">自动生成 Idempotency-Key；网络超时手动重试复用同键同参；服务端拦截在途重复四元组（10_006_APPROVAL_DUP）</el-descriptions-item>
      </el-descriptions>
      <el-checkbox v-model="submitConfirmed" class="mt12" data-test="submit-confirm-check">本人确认上述原单与补充信息无误，提交后将进入审批流程并记录审计</el-checkbox>
      <template #footer>
        <el-button :disabled="submitting" @click="submitDialogVisible = false">取消</el-button>
        <el-button type="primary" :loading="submitting" :disabled="!submitConfirmed || submitting" data-test="confirm-submit-launch" @click="confirmAndSubmit">确认提交</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<style scoped>
.page { padding: 4px 2px 24px; }
.page-header { display: flex; justify-content: space-between; align-items: flex-start; gap: 12px; flex-wrap: wrap; margin-bottom: 14px; }
.page-header h2 { margin: 0 0 6px; display: flex; align-items: center; gap: 8px; }
.muted { color: var(--el-text-color-secondary); }
.small { font-size: 12px; }
.mb12 { margin-bottom: 12px; }
.mb8 { margin-bottom: 8px; }
.mb4 { margin-bottom: 4px; }
.mt12 { margin-top: 12px; }
.mt8 { margin-top: 8px; }
.mt4 { margin-top: 4px; }
.btn-group, .header-actions { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
.btn-group .el-button + .el-button { margin-left: 0; }
.card-head { display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px; }
.sv-row { display: flex; gap: 10px; align-items: center; flex-wrap: wrap; }
.disabled-upload { width: 100%; background: var(--el-fill-color-light); border: 1px dashed var(--el-border-color); border-radius: 6px; padding: 8px 10px; }
.submit-bar { margin-top: 12px; }
.path-card { padding: 4px; }
.plain-ul { margin: 0; padding-left: 18px; }
.mini-pre { margin: 0; font-size: 12px; white-space: pre-wrap; word-break: break-all; }
</style>
