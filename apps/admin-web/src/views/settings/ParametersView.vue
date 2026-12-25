<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { settingsApi, orgApi } from '@/lib/api'
import type { CmsSite, OrgDept, SettingPreviewResult, SysEntity, SysSetting } from '@/types/api'
import {
  PARAM_DESCRIPTORS,
  buildSettingValue,
  defaultParamDraft,
  findParamDescriptor,
  validateParamDraft,
} from '@/lib/settingParams'
import { maskSensitiveParamValue } from '@/lib/mask'
import { formatCompact } from '@/lib/mask'
import { formatDateTime, localInputToRfc3339, toLocalInputValue } from '@/lib/time'
import { isUuid } from '@/lib/ids'
import { useSessionStore } from '@/stores/session'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ReasonDialog from '@/components/ReasonDialog.vue'

const session = useSessionStore()

const settings = ref<SysSetting[]>([])
const entities = ref<SysEntity[]>([])
const sites = ref<CmsSite[]>([])
const depts = ref<OrgDept[]>([])
const loading = ref(false)
const error = ref<unknown>(null)

// 预览表单
const paramKey = ref('approval.node_days')
const scopeMode = ref<'instance' | 'entity' | 'site' | 'dept'>('instance')
const scopeEntityId = ref('')
const scopeSiteId = ref('')
const scopeDeptId = ref('')

const intValue = ref(3)
const ratioValue = ref('0.8')
const refValue = ref('')
const methodsValue = ref<string[]>(['password'])
const boolValue = ref(true)
const scopeValue = ref('dept')
const startsAt = ref(toLocalInputValue(new Date(Date.now() + 10 * 60 * 1000)))

const preview = ref<SettingPreviewResult | null>(null)
const previewFingerprint = ref('')
const previewing = ref(false)
const previewError = ref<unknown>(null)
const previewFieldError = ref('')

// 提交复核
const approvalId = ref('')
const submitSaving = ref(false)
const submitError = ref<unknown>(null)
const submitResult = ref<{ state: string; row_version: number; revision: number } | null>(null)

// 列表筛选与流转
const listParamFilter = ref('')
const listStateFilter = ref('')
const rowDialog = ref(false)
const rowDialogAction = ref<'sm1505-1-a01' | 'sm1505-1-a02'>('sm1505-1-a01')
const rowDialogTarget = ref<SysSetting | null>(null)

const currentDesc = computed(() => findParamDescriptor(paramKey.value) || PARAM_DESCRIPTORS[0]!)

const currentDraft = computed<unknown>(() => {
  switch (currentDesc.value.valueType) {
    case 'int':
      return intValue.value
    case 'decimal':
      return ratioValue.value
    case 'ref':
      return refValue.value
    case 'methods':
      return [...methodsValue.value]
    case 'boolean':
      return boolValue.value
    case 'scope':
      return scopeValue.value
  }
})

const scopeKey = computed(() => {
  if (scopeMode.value === 'instance') return 'instance'
  if (scopeMode.value === 'entity') return scopeEntityId.value
  if (scopeMode.value === 'site') return scopeSiteId.value
  return scopeDeptId.value
})

const currentFingerprint = computed(() =>
  JSON.stringify({
    paramKey: paramKey.value,
    scopeKey: scopeKey.value,
    value: buildSettingValue(paramKey.value, currentDraft.value),
    startsAt: startsAt.value,
  }),
)

const previewStale = computed(() => Boolean(preview.value && previewFingerprint.value !== currentFingerprint.value))
const needsApproval = computed(() => Boolean(preview.value?.approval_required ?? currentDesc.value.approvalRequired))
const approvalIdValid = computed(() => !approvalId.value.trim() || isUuid(approvalId.value.trim()))

const submitDisabledReason = computed(() => {
  if (!preview.value) return '请先在左侧生成影响预览'
  if (previewStale.value) return '参数、作用域或生效时间已修改，原预览失效，请重新生成预览'
  if (preview.value.approval_required && !approvalId.value.trim()) return '重大事项必须填写已通过的复核审批单 UUID'
  if (!approvalIdValid.value) return '复核审批单号须为合法 UUID'
  if (!preview.value.approval_required && approvalId.value.trim() && !isUuid(approvalId.value.trim())) {
    return '审批单号格式不合法'
  }
  return ''
})

const approvalHintPreview = computed(() => {
  if (!preview.value) return ''
  return `审批绑定：resource=sys_setting，object_id=${preview.value.preview_id}，action=sys_setting.submit，source_version=${preview.value.row_version}。审批单申请人须为当前账号，复核人须为另一名在职且范围覆盖该作用域的员工；一次性消费。`
})

const approvalHintForRow = computed(() => {
  const row = rowDialogTarget.value
  if (!row) return ''
  const action = rowDialogAction.value === 'sm1505-1-a01' ? 'sys_setting.submit' : 'sys_setting.cancel'
  return `审批绑定：resource=sys_setting，object_id=${row.id}，action=${action}，source_version=${row.row_version}。未生效前请勿使用已消费或其他对象的审批单。`
})

const filteredSettings = computed(() => {
  const kw = listParamFilter.value.trim().toLowerCase()
  return settings.value.filter((s) => {
    if (kw && !s.param_key.toLowerCase().includes(kw)) return false
    if (listStateFilter.value && s.state !== listStateFilter.value) return false
    return true
  })
})

function resetDraftForDesc() {
  const desc = currentDesc.value
  const def = defaultParamDraft(desc)
  intValue.value = desc.valueType === 'int' ? Number(def) : 1
  ratioValue.value = desc.valueType === 'decimal' ? String(def) : '0.8'
  refValue.value = ''
  methodsValue.value = desc.valueType === 'methods' && Array.isArray(def) ? [...def] : ['password']
  boolValue.value = typeof def === 'boolean' ? def : true
  scopeValue.value = typeof def === 'string' && desc.valueType === 'scope' ? def : 'dept'
  approvalId.value = ''
  previewFieldError.value = ''
}

watch(paramKey, resetDraftForDesc)

async function loadBase() {
  loading.value = true
  error.value = null
  try {
    settings.value = await settingsApi.settings()
  } catch (err) {
    error.value = err
    settings.value = []
  } finally {
    loading.value = false
  }
  const [e, s, d] = await Promise.allSettled([settingsApi.entities(), settingsApi.sites(), orgApi.depts()])
  entities.value = e.status === 'fulfilled' ? e.value : []
  sites.value = s.status === 'fulfilled' ? s.value : []
  depts.value = d.status === 'fulfilled' ? d.value : []
  if (!scopeEntityId.value) scopeEntityId.value = entities.value[0]?.id || ''
  if (!scopeSiteId.value) scopeSiteId.value = sites.value[0]?.id || ''
  if (!scopeDeptId.value) scopeDeptId.value = depts.value[0]?.id || ''
}

onMounted(() => {
  void loadBase()
})

async function doPreview() {
  previewError.value = null
  previewFieldError.value = ''
  submitError.value = null
  submitResult.value = null
  const validation = validateParamDraft(paramKey.value, currentDraft.value)
  if (!validation.ok) {
    previewFieldError.value = validation.message || '参数值不合法'
    return
  }
  if (!scopeKey.value.trim()) {
    previewError.value = new Error('请选择有效的作用域对象（UUID）')
    return
  }
  const startsIso = localInputToRfc3339(startsAt.value)
  if (!startsIso) {
    previewError.value = new Error('请选择预定生效时间')
    return
  }
  previewing.value = true
  try {
    const res = await settingsApi.previewSetting({
      param_key: paramKey.value,
      scope_key: scopeKey.value.trim(),
      value: buildSettingValue(paramKey.value, currentDraft.value),
      starts_at: startsIso,
    })
    preview.value = res
    previewFingerprint.value = JSON.stringify({
      paramKey: paramKey.value,
      scopeKey: scopeKey.value.trim(),
      value: buildSettingValue(paramKey.value, currentDraft.value),
      startsAt: startsAt.value,
    })
    approvalId.value = ''
    await loadBase()
    ElMessage.success('影响预览已生成，请核对下方新旧差异后提交')
  } catch (err) {
    previewError.value = err
  } finally {
    previewing.value = false
  }
}

async function submitCurrentPreview() {
  if (!preview.value || submitDisabledReason.value) return
  submitSaving.value = true
  submitError.value = null
  submitResult.value = null
  try {
    const res = await settingsApi.submitPreview(
      preview.value.preview_id,
      preview.value.row_version,
      approvalId.value.trim() || undefined,
    )
    submitResult.value = { state: res.state || 'scheduled', row_version: res.row_version, revision: res.revision }
    preview.value = null
    previewFingerprint.value = ''
    approvalId.value = ''
    await loadBase()
    ElMessage.success('参数版本已提交，进入待生效队列（Worker 到期自动流转）')
  } catch (err) {
    submitError.value = err
  } finally {
    submitSaving.value = false
  }
}

function openRowTransition(row: SysSetting, action: 'sm1505-1-a01' | 'sm1505-1-a02') {
  rowDialogTarget.value = row
  rowDialogAction.value = action
  rowDialog.value = true
}

async function doRowTransition(payload: { reason: string; approval_id?: string }) {
  const row = rowDialogTarget.value
  if (!row) return
  await settingsApi.transitionSetting(row.id, row.row_version, rowDialogAction.value, {
    reason: payload.reason,
    approval_id: payload.approval_id,
  })
}

function rowApprovalRequired(row: SysSetting): boolean {
  return Boolean(findParamDescriptor(row.param_key)?.approvalRequired)
}

function displayParamValue(row: SysSetting): string {
  return formatCompact(maskSensitiveParamValue(row.param_key, row.value_spec))
}

function displayBeforeAfter(val: unknown): string {
  if (val === null || val === undefined) return '（当前无生效版本）'
  return JSON.stringify(val, null, 2)
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="参数版本与影响预览"
      ui-code="UI-15-04"
      description="参数键白名单、影响预览、独立复核提示、定时生效与取消未生效版本"
    >
      <template #breadcrumb>系统设置 / 参数版本与影响预览</template>
      <template #actions>
        <el-button :loading="loading" @click="loadBase">刷新列表</el-button>
      </template>
    </PageHeader>

    <ErrorBanner :error="error" @close="error = null" @retry="loadBase" />

    <div class="param-layout">
      <!-- 左：作用域与配置值 -->
      <div class="panel">
        <div class="panel-title">作用域与配置值</div>
        <el-form label-position="top">
          <el-form-item label="参数键 param_key（服务端已登记参数）" required>
            <el-select v-model="paramKey" style="width: 100%" data-test="param-key-select">
              <el-option v-for="d in PARAM_DESCRIPTORS" :key="d.key" :label="`${d.label}（${d.key}）`" :value="d.key" />
            </el-select>
          </el-form-item>
          <div class="actions-row" style="margin-top: -8px; margin-bottom: 12px">
            <el-tag v-if="currentDesc.approvalRequired" size="small" type="warning">重大变更·需复核</el-tag>
            <el-tag v-if="currentDesc.sensitive" size="small" type="danger">敏感·仅凭据引用</el-tag>
            <el-tag v-else size="small" type="info">普通参数</el-tag>
          </div>
          <p class="muted" style="font-size: 12px">{{ currentDesc.help }}</p>

          <el-form-item label="作用域类型（决定 scope_key）" required>
            <el-select v-model="scopeMode" style="width: 100%">
              <el-option label="企业/实例级（scope_key=instance）" value="instance" />
              <el-option label="指定签约主体（UUID）" value="entity" />
              <el-option label="指定站点（UUID）" value="site" />
              <el-option label="指定部门（UUID）" value="dept" />
            </el-select>
          </el-form-item>
          <el-form-item v-if="scopeMode === 'entity'" label="选择主体" required>
            <el-select v-model="scopeEntityId" filterable style="width: 100%">
              <el-option v-for="e in entities" :key="e.id" :label="e.name" :value="e.id" />
            </el-select>
          </el-form-item>
          <el-form-item v-else-if="scopeMode === 'site'" label="选择站点" required>
            <el-select v-model="scopeSiteId" filterable style="width: 100%">
              <el-option v-for="s in sites" :key="s.id" :label="s.name" :value="s.id" />
            </el-select>
          </el-form-item>
          <el-form-item v-else-if="scopeMode === 'dept'" label="选择部门" required>
            <el-select v-model="scopeDeptId" filterable style="width: 100%">
              <el-option v-for="d in depts" :key="d.id" :label="d.name" :value="d.id" />
            </el-select>
          </el-form-item>
          <div class="mono muted" style="font-size: 11px; margin: -6px 0 12px">scope_key = {{ scopeKey || '（未选择）' }}</div>

          <el-form-item :label="`配置值（仅提交键 ${currentDesc.valueField}）`" :required="true">
            <el-input-number v-if="currentDesc.valueType === 'int'" v-model="intValue" :min="currentDesc.min" :max="currentDesc.max" style="width: 100%" />
            <el-input v-else-if="currentDesc.valueType === 'decimal'" v-model="ratioValue" placeholder="如 0.8" class="mono" />
            <el-input v-else-if="currentDesc.valueType === 'ref'" v-model="refValue" class="mono" type="password" show-password placeholder="仅输入凭据引用编号，禁止填密钥/卡号明文" />
            <el-select v-else-if="currentDesc.valueType === 'methods'" v-model="methodsValue" multiple style="width: 100%">
              <el-option v-for="opt in currentDesc.options || []" :key="opt.value" :label="opt.label" :value="opt.value" />
            </el-select>
            <el-switch v-else-if="currentDesc.valueType === 'boolean'" v-model="boolValue" active-text="开启（true）" inactive-text="关闭（false）" />
            <el-select v-else v-model="scopeValue" style="width: 100%">
              <el-option v-for="opt in currentDesc.options || []" :key="opt.value" :label="opt.label" :value="opt.value" />
            </el-select>
            <div v-if="previewFieldError" class="text-danger" style="font-size: 12px; margin-top: 4px">{{ previewFieldError }}</div>
          </el-form-item>

          <el-form-item label="预定生效时间 starts_at（不得早于服务端当前时间）" required>
            <el-input v-model="startsAt" type="datetime-local" />
          </el-form-item>

          <el-button v-if="session.can('API-15-003')" type="primary" style="width: 100%" :loading="previewing" data-test="preview-btn" @click="doPreview">
            {{ previewing ? '生成预览中…' : '生成影响预览（API-15-003）' }}
          </el-button>
        </el-form>
      </div>

      <!-- 中：新旧值差异 -->
      <div class="panel">
        <div class="panel-title">
          <span>新旧值差异与影响</span>
          <StatusPill v-if="previewStale" value="locked" label="预览已失效" />
          <StatusPill v-else-if="preview" value="active" label="预览有效（30 分钟）" />
        </div>

        <ErrorBanner :error="previewError" @close="previewError = null" />

        <template v-if="preview">
          <el-descriptions :column="2" border size="small" style="margin-bottom: 16px">
            <el-descriptions-item label="预览版本号">rev {{ preview.revision }}</el-descriptions-item>
            <el-descriptions-item label="作用域类型">{{ preview.scope_type }}</el-descriptions-item>
            <el-descriptions-item label="row_version">v{{ preview.row_version }}</el-descriptions-item>
            <el-descriptions-item label="需独立复核">
              <span :class="{ 'text-danger': preview.approval_required }">{{ preview.approval_required ? '是（必须审批单）' : '否' }}</span>
            </el-descriptions-item>
            <el-descriptions-item label="preview_id" :span="2">
              <span class="mono">{{ preview.preview_id }}</span>
            </el-descriptions-item>
          </el-descriptions>

          <div class="diff-grid">
            <div class="diff-box">
              <h4>变更前（当前生效值 before）</h4>
              <pre style="margin: 0; white-space: pre-wrap; font-size: 12px">{{ displayBeforeAfter(preview.before) }}</pre>
            </div>
            <div class="diff-box" style="background: #F3F9F5; border-color: #B8E5CF">
              <h4>变更后（新版本 after）</h4>
              <pre style="margin: 0; white-space: pre-wrap; font-size: 12px">{{ displayBeforeAfter(preview.after) }}</pre>
            </div>
          </div>

          <div class="muted" style="font-size: 12px; margin-top: 12px">受影响对象引用（impact_ids，{{ preview.impact_ids.length }} 项）：</div>
          <div v-if="preview.impact_ids.length" class="actions-row" style="margin-top: 6px">
            <el-tag v-for="id in preview.impact_ids" :key="id" class="mono" size="small">{{ id }}</el-tag>
          </div>
          <div v-else class="muted" style="font-size: 12px">instance 作用域未绑定具体对象 UUID</div>

          <el-alert v-if="previewStale" type="warning" :closable="false" title="您已修改左侧参数或作用域，当前预览不再对应最新输入。请重新点击「生成影响预览」后再提交。" style="margin-top: 12px" />
          <div class="muted" style="font-size: 12px; margin-top: 12px">
            敏感参数的值由服务端在预览中返回 [REDACTED]，界面不会还原或反推原凭据引用。
          </div>
        </template>
        <EmptyBlock v-else description="填写左侧参数后点击「生成影响预览」，此处并排展示当前生效值与新版本差异" />
      </div>

      <!-- 右：复核与定时生效 -->
      <div class="panel">
        <div class="panel-title">复核与提交</div>
        <ErrorBanner :error="submitError" @close="submitError = null" />

        <el-alert v-if="submitResult" type="success" :closable="true" show-icon style="margin-bottom: 16px" @close="submitResult = null">
          <template #title>已提交为待生效（{{ submitResult.state }}），rev {{ submitResult.revision }} / v{{ submitResult.row_version }}</template>
          <div style="font-size: 12px">Worker 按 starts_at 到期流转生效并结束旧版；历史版本保留，不回写已签合同或已结单据。</div>
        </el-alert>

        <el-alert v-if="needsApproval" type="warning" show-icon :closable="false" title="重大变更须另一名有权人员复核" style="margin-bottom: 12px">
          <div style="font-size: 12px; line-height: 20px; margin-top: 4px">
            申请人不得复核本人提交的申请；复核人须在职且其有效规则范围覆盖本参数作用域。B1 未包含模块 10 在线建单页面（后续批次），请输入线下/测试已批准的审批单 UUID。
          </div>
        </el-alert>

        <el-form label-position="top">
          <el-form-item :label="needsApproval ? '复核审批单 approval_id（必填）' : '复核审批单 approval_id（可选，非复核项一般不填）'">
            <el-input v-model="approvalId" class="mono" placeholder="已通过、未消费且绑定本对象的审批单 UUID" data-test="preview-approval-id" />
          </el-form-item>
        </el-form>

        <div v-if="preview" class="mono muted" style="font-size: 11px; line-height: 18px; margin-bottom: 12px">{{ approvalHintPreview }}</div>

        <el-tooltip :disabled="!submitDisabledReason" :content="submitDisabledReason" placement="top">
          <div>
            <el-button
              v-if="session.can('API-15-004')"
              type="primary"
              style="width: 100%"
              :loading="submitSaving"
              :disabled="Boolean(submitDisabledReason) || submitSaving"
              data-test="submit-preview-btn"
              @click="submitCurrentPreview"
            >
              {{ submitSaving ? '提交中…' : '提交配置版本（API-15-004）' }}
            </el-button>
          </div>
        </el-tooltip>
        <div v-if="submitDisabledReason" class="muted" style="font-size: 12px; margin-top: 8px">{{ submitDisabledReason }}</div>
      </div>
    </div>

    <!-- 版本列表 -->
    <div class="panel">
      <div class="panel-title">
        <span>参数版本列表（API-15-072）</span>
        <span class="muted" style="font-size: 12px; font-weight: 400">后端实际读取路径：GET /api/v1/staff/records/sys-setting</span>
      </div>
      <div class="query-bar">
        <el-input v-model="listParamFilter" clearable placeholder="筛选参数键" style="width: 240px" />
        <el-select v-model="listStateFilter" clearable placeholder="全部状态" style="width: 160px">
          <el-option label="草稿" value="draft" />
          <el-option label="待生效" value="scheduled" />
          <el-option label="生效中" value="active" />
          <el-option label="已取消" value="canceled" />
          <el-option label="已失效" value="expired" />
        </el-select>
      </div>

      <el-table v-if="filteredSettings.length || loading" :data="filteredSettings" v-loading="loading" row-key="id">
        <el-table-column prop="param_key" label="参数键" min-width="180" show-overflow-tooltip />
        <el-table-column label="作用域" width="150">
          <template #default="{ row }">
            <div style="font-size: 12px">{{ row.scope_type }}</div>
            <div class="mono muted" style="font-size: 11px">{{ row.scope_key === 'instance' ? 'instance' : row.scope_key.slice(0, 8) + '…' }}</div>
          </template>
        </el-table-column>
        <el-table-column prop="revision" label="rev" width="65" />
        <el-table-column label="配置值（敏感已掩码）" min-width="185">
          <template #default="{ row }"><span class="mono" style="font-size: 12px">{{ displayParamValue(row) }}</span></template>
        </el-table-column>
        <el-table-column label="生效时间" width="170">
          <template #default="{ row }">{{ formatDateTime(row.starts_at) }}</template>
        </el-table-column>
        <el-table-column label="状态" width="95">
          <template #default="{ row }"><StatusPill :value="row.state" /></template>
        </el-table-column>
        <el-table-column label="版本" width="70">
          <template #default="{ row }"><span class="mono">v{{ row.row_version }}</span></template>
        </el-table-column>
        <el-table-column label="操作" width="150" fixed="right">
          <template #default="{ row }">
            <div class="actions-row">
              <el-button
                v-if="row.state === 'draft' && session.can('API-15-046')"
                size="small"
                type="primary"
                link
                @click="openRowTransition(row, 'sm1505-1-a01')"
              >
                提交待生效
              </el-button>
              <el-button
                v-if="row.state === 'scheduled' && session.can('API-15-047')"
                size="small"
                type="danger"
                link
                @click="openRowTransition(row, 'sm1505-1-a02')"
              >
                取消待生效
              </el-button>
            </div>
          </template>
        </el-table-column>
      </el-table>
      <el-empty v-else description="当前筛选下暂无参数版本" :image-size="60" />

      <div class="muted" style="font-size: 12px; margin-top: 10px">
        状态边界：B1 后端 SM1505-1-A02 仅支持 scheduled（待生效）→ canceled；草稿（draft，预览生成但未提交的记录）只可执行 SM1505-1-A01 提交，暂无草稿作废接口（差异已登记）。到期生效、到期失效由独立 Worker 执行，不提供人工伪造流转。
      </div>
    </div>

    <ReasonDialog
      v-model="rowDialog"
      :title="rowDialogAction === 'sm1505-1-a01' ? '参数版本·提交待生效（API-15-046）' : '参数版本·取消（API-15-047）'"
      :action-label="rowDialogAction === 'sm1505-1-a01' ? '确认提交' : '确认取消'"
      :target-summary="rowDialogTarget ? `${rowDialogTarget.param_key} rev ${rowDialogTarget.revision}（v${rowDialogTarget.row_version}）` : ''"
      :impact-text="rowDialogAction === 'sm1505-1-a01' ? '提交后进入 scheduled（待生效），开始时间到达后由 Worker 生效。重大参数必须已完成独立复核。' : '取消后状态变为 canceled 并记录取消时间，不再参与生效；历史版本不删除。'"
      :danger="rowDialogAction === 'sm1505-1-a02'"
      :reason-max="500"
      :show-approval="rowDialogTarget ? rowApprovalRequired(rowDialogTarget) : false"
      :approval-required="rowDialogTarget ? rowApprovalRequired(rowDialogTarget) && rowDialogAction === 'sm1505-1-a01' : false"
      :approval-hint="approvalHintForRow"
      :submit="doRowTransition"
      @success="loadBase"
    />
  </div>
</template>

<style scoped>
.param-layout {
  display: grid;
  grid-template-columns: 330px minmax(0, 1fr) 340px;
  gap: 16px;
  align-items: start;
}

@media (max-width: 1439px) {
  .param-layout {
    grid-template-columns: 310px minmax(0, 1fr);
  }
  .param-layout > :last-child {
    grid-column: 2;
  }
}

@media (max-width: 991px) {
  .param-layout {
    grid-template-columns: minmax(0, 1fr);
  }
  .param-layout > :last-child {
    grid-column: auto;
  }
}
</style>
