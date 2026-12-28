<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import {
  EGRESS_DATA_CLASSES, EGRESS_PURPOSES, MODEL_CAPABILITIES,
  stateLabel,
} from '@/lib/aiCatalog'
import {
  describeAiError, firstError, formatAiDateTime, isUuid, modelFeeView, shortId,
  validateEgressCreate, validateModelCreate, availableStateTransitions, type FieldErrors,
} from '@/lib/aiRules'
import {
  createAiEgress, createAiModel, disableAiModel, enableAiModel, getAiEgress, getAiModel,
  listAiEgress, listAiModels, listAiVersions, listConnections, revokeAiEgress, type AiRow,
} from '@/lib/apiAi'
import AiErrorAlert from '@/components/ai/AiErrorAlert.vue'
import AiReasonDialog from '@/components/ai/AiReasonDialog.vue'
import { useAiCursorList } from '@/composables/useAiCursorList'

const session = useSessionStore()
const can = (perm: string) => session.can(perm)
const canModels = computed(() => can('api.12.051'))
const canEgress = computed(() => can('api.12.055'))

const activeTab = ref(canModels.value ? 'models' : 'egress')
const connections = ref<AiRow[]>([])
const connectionsNote = ref('')
const connectionsLoading = ref(false)
const versionOptions = ref<AiRow[]>([])

async function loadAuxData() {
  connections.value = []
  if (can('api.12.088')) {
    connectionsLoading.value = true
    try {
      const res = await listConnections()
      connections.value = res.items
      connectionsNote.value = `已通过 API-12-088 读取 ${res.items.length} 个连接记录（连接非可启停对象，仅按授权范围引用）。`
    } catch (e) {
      connectionsNote.value = `连接清单读取未完成：${(e as Error).message}。可手动输入有效连接 UUID。`
    } finally {
      connectionsLoading.value = false
    }
  } else {
    connectionsNote.value = '当前账号无 api.12.088（连接清单）权限点；可手动填写已获授权的连接 UUID（服务端逐对象鉴权）。'
  }
  if (can('api.12.052')) {
    try {
      const v = await listAiVersions({ limit: 100 })
      versionOptions.value = v.items
    } catch {
      versionOptions.value = []
    }
  }
}

function connLabel(id: unknown): string {
  const row = connections.value.find((c) => String(c.connection_id ?? c.id) === String(id))
  if (!row) return shortId(id)
  return `${String(row.code || row.provider || 'connection')}（${row.environment || ''} · ${row.active === false ? '停用' : '在册'}）`
}

// ---------------- 模型列表（051） ----------------
const modelFilters = reactive({ enabled: '', local_only: '', connection_id: '' })
const models = useAiCursorList(async (q) => listAiModels(q))

const filteredModels = computed(() => models.items.value.filter((m) => {
  if (modelFilters.enabled !== '' && String(Boolean(m.enabled)) !== modelFilters.enabled) return false
  if (modelFilters.local_only !== '' && String(Boolean(m.local_only)) !== modelFilters.local_only) return false
  if (modelFilters.connection_id.trim() && String(m.connection_id) !== modelFilters.connection_id.trim()) return false
  return true
}))

function reloadModels() {
  return models.loadFirst({ limit: 50 })
}

// 模型登记（001）
const modelDialog = ref(false)
const modelSaving = ref(false)
const modelError = ref<unknown | null>(null)
const modelFieldErrors = ref<FieldErrors>({})
const modelForm = reactive({
  connection_id: '', code: '', capabilities: ['chat'] as string[], local_only: true,
  timeout_ms: 30000, price_currency: 'CNY', price_input: '', price_output: '',
})

function openModelDialog() {
  modelError.value = null
  modelFieldErrors.value = {}
  modelDialog.value = true
}

async function submitModel() {
  modelError.value = null
  modelFieldErrors.value = {}
  const { body, errors } = validateModelCreate({ ...modelForm, capabilities: [...modelForm.capabilities] })
  if (Object.keys(errors).length) {
    modelFieldErrors.value = errors
    modelError.value = { status: 0, code: 'LOCAL_VALIDATION', message: firstError(errors) }
    return
  }
  modelSaving.value = true
  try {
    const res = await createAiModel(body)
    ElMessage.success(`模型已登记（ID：${shortId(res.data.model_id ?? res.data.id)}），初始为未启用状态，须通过 037 显式启用`)
    modelDialog.value = false
    modelForm.code = ''
    modelForm.price_input = ''
    modelForm.price_output = ''
    if (canModels.value) await reloadModels()
  } catch (e) {
    modelError.value = e
  } finally {
    modelSaving.value = false
  }
}

// 模型详情（069）
const modelDetailVisible = ref(false)
const modelDetailLoading = ref(false)
const modelDetailError = ref<unknown | null>(null)
const modelDetail = ref<AiRow | null>(null)

async function openModelDetail(row: AiRow) {
  modelDetailVisible.value = true
  modelDetailLoading.value = true
  modelDetailError.value = null
  modelDetail.value = null
  try {
    const res = await getAiModel(String(row.id))
    modelDetail.value = res.row
  } catch (e) {
    modelDetailError.value = e
  } finally {
    modelDetailLoading.value = false
  }
}

// 通用原因弹窗
const reasonDlg = reactive({
  open: false, title: '', impact: '', label: '确认执行', busy: false,
  task: null as null | ((reason: string) => Promise<unknown>),
  afterOk: null as null | (() => Promise<void>),
  target: 'model' as 'model' | 'egress',
})
const modelListActionError = ref<unknown | null>(null)
const egressListError = ref<unknown | null>(null)

function startReasonTask(opts: { title: string; impact: string; confirmLabel?: string; target: 'model' | 'egress'; task: (reason: string) => Promise<unknown>; onSuccess?: () => Promise<void> }) {
  if (opts.target === 'model') modelListActionError.value = null
  else egressListError.value = null
  modelDialogReasonError.value = null
  reasonDlg.title = opts.title
  reasonDlg.impact = opts.impact
  reasonDlg.label = opts.confirmLabel || '确认执行'
  reasonDlg.target = opts.target
  reasonDlg.task = opts.task
  reasonDlg.afterOk = opts.onSuccess || null
  reasonDlg.open = true
}

async function onReasonConfirm(reason: string) {
  if (!reasonDlg.task) return
  reasonDlg.busy = true
  try {
    await reasonDlg.task(reason)
    reasonDlg.open = false
    ElMessage.success('操作已完成')
    if (reasonDlg.afterOk) await reasonDlg.afterOk()
  } catch (e) {
    // 弹窗内保留错误与 reason，由用户决定重试或关闭
    modelDialogReasonError.value = e
  } finally {
    reasonDlg.busy = false
  }
}
const modelDialogReasonError = ref<unknown | null>(null)

function toggleModel(row: AiRow) {
  const edges = availableStateTransitions('ai-model', row.enabled === true, can)
  const edge = edges[0]
  if (!edge) return
  const id = String(row.id)
  modelDialogReasonError.value = null
  startReasonTask({
    title: edge.label,
    impact: `模型 ${row.code} 当前为「${stateLabel('booleanActive', row.enabled)}」，目标「${stateLabel('booleanActive', edge.to === 'true')}」。提交将校验 If-Match（row_version=${row.row_version}）。`,
    target: 'model',
    task: (reason) => (edge.perm === 'api.12.037' ? enableAiModel(id, reason, Number(row.row_version)) : disableAiModel(id, reason, Number(row.row_version))),
    onSuccess: async () => { await reloadModels() },
  })
}

// ---------------- 外传许可（004/055/073/089） ----------------
const egressFilters = reactive({ connection_id: '', version_id: '', validity: '' })
const egressList = useAiCursorList(async (q) => listAiEgress(q))
const filteredEgress = computed(() => egressList.items.value.filter((r) => {
  if (egressFilters.validity && String(r.validity || '') !== egressFilters.validity) return false
  if (egressFilters.version_id.trim() && String(r.version_id) !== egressFilters.version_id.trim()) return false
  return true
}))

function reloadEgress() {
  return egressList.loadFirst(egressFilters.connection_id.trim() ? { connection_id: egressFilters.connection_id.trim(), limit: 50 } : { limit: 50 })
}

const egressDialog = ref(false)
const egressSaving = ref(false)
const egressError = ref<unknown | null>(null)
const egressFieldErrors = ref<FieldErrors>({})
const makeDefaultDates = () => ({
  s: new Date(Date.now() + 10 * 60 * 1000).toISOString(),
  e: new Date(Date.now() + 7 * 86400 * 1000).toISOString(),
})
const defDates = makeDefaultDates()
const egressForm = reactive({
  version_id: '', connection_id: '', purpose: 'inference', data_class: 'internal',
  fields: ['content'] as string[], approval_id: '',
  starts_at: defDates.s, ends_at: defDates.e, confirmScope: false,
})

function openEgressDialog() {
  egressError.value = null
  egressFieldErrors.value = {}
  egressDialog.value = true
}

async function submitEgress() {
  egressError.value = null
  egressFieldErrors.value = {}
  const versionId = String(egressForm.version_id || '').trim()
  const { body, errors } = validateEgressCreate({ ...egressForm, fields: [...egressForm.fields] }, new Date().toISOString())
  if (!isUuid(versionId)) errors.version_id = '必须选择或输入目标智能体版本 UUID（version_id，作为 URL 路径参数）'
  if (Object.keys(errors).length) {
    egressFieldErrors.value = errors
    egressError.value = { status: 0, code: 'LOCAL_VALIDATION', message: firstError(errors) }
    return
  }
  egressSaving.value = true
  try {
    const res = await createAiEgress(versionId, body)
    ElMessage.success(`外传许可已登记（ID：${shortId(res.data.grant_id ?? res.data.egress_id ?? res.data.id)}），派生状态按时间与撤销记录实时计算`)
    egressDialog.value = false
    egressForm.approval_id = ''
    egressForm.confirmScope = false
    if (canEgress.value) await reloadEgress()
  } catch (e) {
    egressError.value = e
  } finally {
    egressSaving.value = false
  }
}

const egressDetailVisible = ref(false)
const egressDetailLoading = ref(false)
const egressDetailError = ref<unknown | null>(null)
const egressDetail = ref<AiRow | null>(null)

async function openEgressDetail(row: AiRow) {
  egressDetailVisible.value = true
  egressDetailLoading.value = true
  egressDetailError.value = null
  egressDetail.value = null
  try {
    const res = await getAiEgress(String(row.id))
    egressDetail.value = res.row
  } catch (e) {
    egressDetailError.value = e
  } finally {
    egressDetailLoading.value = false
  }
}

function revokeEgress(row: AiRow) {
  const id = String(row.id)
  const validity = String(row.validity || '')
  modelDialogReasonError.value = null
  startReasonTask({
    title: '撤销外传许可（API-12-089）',
    impact: `撤销后该许可立即不再授权任何外发（不删除历史行，仅追加 revoked_at 与版本号）。当前派生状态：${stateLabel('validity', validity)}。`,
    target: 'egress',
    confirmLabel: '确认撤销',
    task: (reason) => revokeAiEgress(id, reason, Number(row.row_version), validity),
    onSuccess: async () => { await reloadEgress() },
  })
}

function pricingText(p: unknown): string {
  if (!p || typeof p !== 'object') return '—（未配置单价，非 0 报价承诺）'
  const obj = p as Record<string, unknown>
  return `${obj.currency || 'CNY'}：输入 ${obj.input ?? '—'} / 输出 ${obj.output ?? '—'}`
}

function modelFeeNoteForRow(): string {
  return modelFeeView(0, 'CNY').note
}

onMounted(async () => {
  await loadAuxData()
  await Promise.all([
    canModels.value ? reloadModels() : Promise.resolve(),
    canEgress.value ? reloadEgress() : Promise.resolve(),
  ])
})
</script>

<template>
  <div class="page-container ai-models-page" data-test="ui-12-01-page">
    <h1 style="margin: 0; font-size: 24px">模型与外传许可管理</h1>
    <p style="margin: 6px 0 0; color: var(--el-text-color-secondary); font-size: 13px">
      <el-tag size="small" effect="plain">UI-12-01</el-tag>
      API-12-001 / 004 / 037 / 038 / 051 / 055 / 069 / 073 / 088 / 089 · 权限点 api.12.001、api.12.004、api.12.037/038、api.12.051/055/069/073、api.12.089
    </p>

    <el-alert type="info" :closable="false" show-icon style="margin-top: 12px" data-test="no-external-switch-banner">
      <template #title>默认禁止外发 · 本页不提供任何「开启外发」开关</template>
      <div>
        真实模型供应商清单与密钥注入规范尚未获批，所有推理调用均走本地模型或后端桩模型通道（桩模式）。模型费用显示为 0 并注明「桩模式」，不作为真实商业计费承诺。外传许可仅按事前审批单与字段范围登记，不因页面配置自动放行真实外发。
      </div>
    </el-alert>

    <AiErrorAlert v-if="modelListActionError" :error="modelListActionError" style="margin-top: 8px" @refresh="reloadModels" @close="modelListActionError = null" />
    <AiErrorAlert v-if="egressListError" :error="egressListError" style="margin-top: 8px" @refresh="reloadEgress" @close="egressListError = null" />

    <el-tabs v-model="activeTab" style="margin-top: 12px">
      <el-tab-pane label="模型配置（051）" name="models" :disabled="!canModels">
        <template v-if="canModels">
          <div class="filter-bar">
            <el-select v-model="modelFilters.enabled" clearable placeholder="启用状态（页内筛选）" style="width: 180px" data-test="model-filter-enabled">
              <el-option label="已启用" value="true" />
              <el-option label="未启用" value="false" />
            </el-select>
            <el-select v-model="modelFilters.local_only" clearable placeholder="本地/外部（页内筛选）" style="width: 190px">
              <el-option label="仅本地内网模型" value="true" />
              <el-option label="外部模型（受外传许可约束）" value="false" />
            </el-select>
            <el-input v-model="modelFilters.connection_id" clearable placeholder="connection_id（页内筛选）" style="width: 270px" />
            <el-button type="primary" plain data-test="model-refresh-btn" @click="reloadModels">查询 / 刷新</el-button>
            <el-button text size="small" @click="modelFilters.enabled = ''; modelFilters.local_only = ''; modelFilters.connection_id = ''">重置</el-button>
            <div style="flex: 1" />
            <el-button v-if="can('api.12.001')" type="primary" data-test="model-create-open" @click="openModelDialog">登记模型（001）</el-button>
          </div>
          <p class="hint-line">说明：后端 051 未开放 state/enabled 查询参数（非结构化状态列），为保证 SQL 白名单与权限安全，启用/本地属性筛选在当前已授权分页结果内进行；换页加载不自动累加重复行。</p>

          <AiErrorAlert :error="models.error.value" @refresh="reloadModels" @reset-cursor="reloadModels" @close="models.error.value = null" />

          <el-table v-loading="models.loading.value" :data="filteredModels" border stripe style="width: 100%" data-test="model-table">
            <el-table-column prop="code" label="模型编码" min-width="160" />
            <el-table-column label="连接（connection_id）" min-width="210">
              <template #default="{ row }">
                <div>{{ connLabel(row.connection_id) }}</div>
                <div class="mono sub-text">{{ row.connection_id }}</div>
              </template>
            </el-table-column>
            <el-table-column label="边界" width="130">
              <template #default="{ row }">
                <el-tag size="small" :type="row.local_only ? 'success' : 'warning'" effect="plain">
                  {{ row.local_only ? '本地内网' : '外部模型' }}
                </el-tag>
              </template>
            </el-table-column>
            <el-table-column label="能力" min-width="150">
              <template #default="{ row }">
                <el-tag v-for="c in (Array.isArray(row.capabilities) ? row.capabilities : [])" :key="String(c)" size="small" style="margin-right: 4px">{{ c }}</el-tag>
              </template>
            </el-table-column>
            <el-table-column label="超时(ms)" width="100" prop="timeout_ms" />
            <el-table-column label="状态" width="105">
              <template #default="{ row }">
                <el-tag size="small" :type="row.enabled ? 'success' : 'info'">{{ stateLabel('booleanActive', row.enabled) }}</el-tag>
              </template>
            </el-table-column>
            <el-table-column prop="row_version" label="版本" width="75" />
            <el-table-column label="操作" width="260" fixed="right">
              <template #default="{ row }">
                <el-button v-if="can('api.12.069')" size="small" link type="primary" data-test="model-detail-btn" @click="openModelDetail(row)">详情(069)</el-button>
                <el-button
                  v-if="availableStateTransitions('ai-model', row.enabled === true, can).length"
                  size="small"
                  link
                  :type="row.enabled ? 'warning' : 'success'"
                  :data-test="row.enabled ? 'model-disable-btn' : 'model-enable-btn'"
                  @click="toggleModel(row)"
                >
                  {{ row.enabled ? '停用(038)' : '启用(037)' }}
                </el-button>
              </template>
            </el-table-column>
          </el-table>
          <el-empty v-if="!models.loading.value && !filteredModels.length" :image-size="64" description="当前筛选条件下暂无已授权可见的模型配置" />

          <div class="pager-bar">
            <el-button size="small" :disabled="!models.canPrev.value || models.loading.value" @click="models.loadPrev">上一页</el-button>
            <el-button size="small" :disabled="!models.hasMore.value || models.loading.value" data-test="model-next-page" @click="models.loadNext">下一页</el-button>
          </div>
        </template>
      </el-tab-pane>

      <el-tab-pane label="外传许可（055）" name="egress" :disabled="!canEgress">
        <template v-if="canEgress">
          <div class="filter-bar">
            <el-input v-model="egressFilters.connection_id" clearable placeholder="connection_id（服务端白名单过滤）" style="width: 280px" @keyup.enter="reloadEgress" />
            <el-select v-model="egressFilters.validity" clearable placeholder="派生状态（页内筛选）" style="width: 180px">
              <el-option label="未生效 planned" value="planned" />
              <el-option label="生效中 active" value="active" />
              <el-option label="已到期 expired" value="expired" />
              <el-option label="已撤销 revoked" value="revoked" />
            </el-select>
            <el-input v-model="egressFilters.version_id" clearable placeholder="version_id（页内筛选）" style="width: 260px" />
            <el-button type="primary" plain data-test="egress-query-btn" @click="reloadEgress">查询 / 刷新</el-button>
            <div style="flex: 1" />
            <el-button v-if="can('api.12.004')" type="primary" data-test="egress-create-open" @click="openEgressDialog">登记外传许可（004）</el-button>
          </div>

          <AiErrorAlert :error="egressList.error.value" @refresh="reloadEgress" @reset-cursor="reloadEgress" @close="egressList.error.value = null" />

          <el-table v-loading="egressList.loading.value" :data="filteredEgress" border stripe data-test="egress-table">
            <el-table-column label="版本 / 连接" min-width="210">
              <template #default="{ row }">
                <div class="mono sub-text">ver: {{ shortId(row.version_id) }}</div>
                <div class="mono sub-text">conn: {{ shortId(row.connection_id) }}</div>
              </template>
            </el-table-column>
            <el-table-column prop="purpose" label="用途" width="100" />
            <el-table-column prop="data_class" label="数据类别" min-width="140" />
            <el-table-column label="字段范围" min-width="150">
              <template #default="{ row }">{{ Array.isArray(row.fields) ? row.fields.join(', ') : '—' }}</template>
            </el-table-column>
            <el-table-column label="派生状态" width="115">
              <template #default="{ row }">
                <el-tag size="small" :type="row.validity === 'active' ? 'success' : row.validity === 'revoked' ? 'danger' : 'info'" data-test="egress-validity-tag">
                  {{ stateLabel('validity', row.validity) }}
                </el-tag>
              </template>
            </el-table-column>
            <el-table-column label="有效期" min-width="230">
              <template #default="{ row }">
                <div class="sub-text">{{ formatAiDateTime(row.starts_at) }}</div>
                <div class="sub-text">至 {{ formatAiDateTime(row.ends_at) }}</div>
              </template>
            </el-table-column>
            <el-table-column prop="row_version" label="版本" width="75" />
            <el-table-column label="操作" width="210" fixed="right">
              <template #default="{ row }">
                <el-button v-if="can('api.12.073')" size="small" link type="primary" data-test="egress-detail-btn" @click="openEgressDetail(row)">详情(073)</el-button>
                <el-button
                  v-if="(row.validity === 'planned' || row.validity === 'active') && can('api.12.089')"
                  size="small"
                  link
                  type="danger"
                  data-test="egress-revoke-btn"
                  @click="revokeEgress(row)"
                >
                  撤销(089)
                </el-button>
              </template>
            </el-table-column>
          </el-table>
          <el-empty v-if="!egressList.loading.value && !filteredEgress.length" :image-size="64" description="暂无外传许可记录（未配置时不自动创建默认许可）" />
          <div class="pager-bar">
            <el-button size="small" :disabled="!egressList.canPrev.value || egressList.loading.value" @click="egressList.loadPrev">上一页</el-button>
            <el-button size="small" :disabled="!egressList.hasMore.value || egressList.loading.value" @click="egressList.loadNext">下一页</el-button>
          </div>
        </template>
      </el-tab-pane>
    </el-tabs>

    <!-- 登记模型对话框（001） -->
    <el-dialog v-model="modelDialog" title="登记模型配置（API-12-001）" width="680px" :close-on-click-modal="false">
      <AiErrorAlert :error="modelError" @close="modelError = null" />
      <el-form label-position="top" @submit.prevent>
        <el-form-item label="连接 ID（connection_id，优先来自 088 连接清单）" :error="modelFieldErrors.connection_id" required>
          <el-select v-model="modelForm.connection_id" filterable allow-create default-first-option placeholder="选择连接或输入有效连接 UUID" data-test="model-form-connection">
            <el-option v-for="c in connections" :key="String(c.connection_id ?? c.id)" :label="connLabel(c.connection_id ?? c.id)" :value="String(c.connection_id ?? c.id)" />
          </el-select>
          <p class="hint-line">{{ connectionsNote }}</p>
        </el-form-item>
        <el-form-item label="模型编码（code，字母数字._:- 不超过 96 字符）" :error="modelFieldErrors.code" required>
          <el-input v-model="modelForm.code" placeholder="例如 stub-local-chat-v1" data-test="model-form-code" />
        </el-form-item>
        <el-form-item label="模型能力（capabilities）" :error="modelFieldErrors.capabilities" required>
          <el-checkbox-group v-model="modelForm.capabilities">
            <el-checkbox v-for="c in MODEL_CAPABILITIES" :key="c.value" :value="c.value">{{ c.label }}</el-checkbox>
          </el-checkbox-group>
        </el-form-item>
        <el-form-item label="模型边界（local_only）" :error="modelFieldErrors.local_only">
          <el-radio-group v-model="modelForm.local_only">
            <el-radio :value="true">本地内网模型（数据不出内网）</el-radio>
            <el-radio :value="false">外部模型（推理须有效外传许可覆盖）</el-radio>
          </el-radio-group>
          <p class="hint-line">此处仅定义模型自身部署边界，不是「开启外发」开关。外部模型仍受每次推理外传许可与供应方获批门禁约束。</p>
        </el-form-item>
        <el-form-item label="超时时间 timeout_ms（1–300000 整数毫秒）" :error="modelFieldErrors.timeout_ms" required>
          <el-input-number v-model="modelForm.timeout_ms" :min="1000" :max="300000" :step="1000" />
        </el-form-item>
        <el-form-item :label="`价格策略 pricing（选填；${modelFeeNoteForRow()}）`" :error="modelFieldErrors.price_input || modelFieldErrors.price_output">
          <div style="display: flex; gap: 8px; flex-wrap: wrap; width: 100%">
            <el-input v-model="modelForm.price_currency" placeholder="CNY" style="width: 90px" maxlength="3" />
            <el-input v-model="modelForm.price_input" placeholder="输入单价（十进制，可空）" style="width: 210px" />
            <el-input v-model="modelForm.price_output" placeholder="输出单价（十进制，可空）" style="width: 210px" />
          </div>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="modelSaving" @click="modelDialog = false">取消</el-button>
        <el-button type="primary" :loading="modelSaving" data-test="model-form-submit" @click="submitModel">提交登记</el-button>
      </template>
    </el-dialog>

    <!-- 登记外传许可对话框（004） -->
    <el-dialog v-model="egressDialog" title="登记外传许可（API-12-004）" width="720px" :close-on-click-modal="false">
      <AiErrorAlert :error="egressError" @close="egressError = null" />
      <el-alert type="warning" :closable="false" style="margin-bottom: 10px"
        title="事前审批强校验：approval_id 必须对应已批准、未消费、类型为 ai_egress 的工作流实例，且审批快照的连接、用途、数据类别与字段覆盖本次申请。任何失败都不会创建外发许可。" />
      <el-form label-position="top" @submit.prevent>
        <el-form-item label="目标智能体版本（version_id，URL 路径参数）" :error="egressFieldErrors.version_id" required>
          <el-select v-model="egressForm.version_id" filterable allow-create default-first-option placeholder="选择版本或输入有效版本 UUID" data-test="egress-form-version">
            <el-option v-for="v in versionOptions" :key="String(v.id)" :label="`版本 ${v.revision}（${stateLabel('version', v.state)}） · ${shortId(v.id)}`" :value="String(v.id)" />
          </el-select>
        </el-form-item>
        <el-form-item label="目标连接（connection_id）" :error="egressFieldErrors.connection_id" required>
          <el-select v-model="egressForm.connection_id" filterable allow-create default-first-option placeholder="选择或输入连接 UUID" data-test="egress-form-connection">
            <el-option v-for="c in connections" :key="String(c.connection_id ?? c.id)" :label="connLabel(c.connection_id ?? c.id)" :value="String(c.connection_id ?? c.id)" />
          </el-select>
        </el-form-item>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="外发用途 purpose" :error="egressFieldErrors.purpose" required>
            <el-select v-model="egressForm.purpose" filterable allow-create data-test="egress-form-purpose">
              <el-option v-for="p in EGRESS_PURPOSES" :key="p.value" :label="p.label" :value="p.value" />
            </el-select>
          </el-form-item>
          <el-form-item label="数据类别 data_class" :error="egressFieldErrors.data_class" required>
            <el-select v-model="egressForm.data_class" filterable allow-create data-test="egress-form-data-class">
              <el-option v-for="d in EGRESS_DATA_CLASSES" :key="d.value" :label="d.label" :value="d.value" />
            </el-select>
          </el-form-item>
        </div>
        <el-form-item label="授权字段 fields（至少 1 个）" :error="egressFieldErrors.fields" required>
          <el-select v-model="egressForm.fields" multiple filterable allow-create default-first-option data-test="egress-form-fields">
            <el-option label="content" value="content" />
            <el-option label="title" value="title" />
            <el-option label="summary" value="summary" />
            <el-option label="question" value="question" />
          </el-select>
        </el-form-item>
        <el-form-item label="事前审批实例 approval_id（已批准、未消费、ai_egress）" :error="egressFieldErrors.approval_id" required>
          <el-input v-model="egressForm.approval_id" placeholder="输入审批实例 UUID" class="mono" data-test="egress-form-approval" />
        </el-form-item>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="生效开始时间 starts_at" :error="egressFieldErrors.starts_at" required>
            <el-date-picker v-model="egressForm.starts_at" type="datetime" value-format="YYYY-MM-DDTHH:mm:ssZ" style="width: 100%" />
          </el-form-item>
          <el-form-item label="失效结束时间 ends_at（服务端强制须晚于当前时间）" :error="egressFieldErrors.ends_at" required>
            <el-date-picker v-model="egressForm.ends_at" type="datetime" value-format="YYYY-MM-DDTHH:mm:ssZ" style="width: 100%" data-test="egress-form-ends" />
          </el-form-item>
        </div>
        <el-form-item :error="egressFieldErrors.confirmScope">
          <el-checkbox v-model="egressForm.confirmScope" data-test="egress-form-confirm-scope">
            二次确认：我已核对外发目标连接、用途、数据类别与字段清单均在事前审批范围内，知晓系统默认禁止外发且不会绕过服务端校验。
          </el-checkbox>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="egressSaving" @click="egressDialog = false">取消</el-button>
        <el-button type="primary" :loading="egressSaving" data-test="egress-form-submit" @click="submitEgress">提交外传许可登记</el-button>
      </template>
    </el-dialog>

    <!-- 模型详情 069 -->
    <el-dialog v-model="modelDetailVisible" title="模型配置详情（API-12-069）" width="680px">
      <AiErrorAlert :error="modelDetailError" @close="modelDetailError = null" />
      <div v-loading="modelDetailLoading">
        <template v-if="modelDetail">
          <el-descriptions :column="1" border size="small">
            <el-descriptions-item label="ID"><span class="mono">{{ modelDetail.id }}</span></el-descriptions-item>
            <el-descriptions-item label="模型编码">{{ modelDetail.code }}</el-descriptions-item>
            <el-descriptions-item label="连接 ID"><span class="mono">{{ modelDetail.connection_id }}</span></el-descriptions-item>
            <el-descriptions-item label="能力">{{ Array.isArray(modelDetail.capabilities) ? modelDetail.capabilities.join(', ') : '—' }}</el-descriptions-item>
            <el-descriptions-item label="本地模型边界">{{ modelDetail.local_only ? '本地内网模型' : '外部模型' }}</el-descriptions-item>
            <el-descriptions-item label="超时">{{ modelDetail.timeout_ms }} ms</el-descriptions-item>
            <el-descriptions-item label="价格策略">{{ pricingText(modelDetail.pricing) }}</el-descriptions-item>
            <el-descriptions-item label="模型费用口径">{{ modelFeeView(0, 'CNY').text }}（{{ modelFeeNoteForRow() }}）</el-descriptions-item>
            <el-descriptions-item label="启用状态">{{ stateLabel('booleanActive', modelDetail.enabled) }}</el-descriptions-item>
            <el-descriptions-item label="连接在册有效">{{ modelDetail.connection_active === false ? '否（连接停用，启用模型将受门禁拦截）' : '是/未知' }}</el-descriptions-item>
            <el-descriptions-item label="row_version"><span class="mono">{{ modelDetail.row_version }}</span></el-descriptions-item>
          </el-descriptions>
        </template>
      </div>
    </el-dialog>

    <!-- 外传许可详情 073 -->
    <el-dialog v-model="egressDetailVisible" title="外传许可详情（API-12-073）" width="680px">
      <AiErrorAlert :error="egressDetailError" @close="egressDetailError = null" />
      <div v-loading="egressDetailLoading">
        <el-descriptions v-if="egressDetail" :column="1" border size="small">
          <el-descriptions-item v-for="(v, k) in egressDetail" :key="String(k)" :label="String(k)">
            <span class="mono ai-wrap">{{ String(k).endsWith('_at') ? formatAiDateTime(v) : v && typeof v === 'object' ? JSON.stringify(v) : String(v ?? '—') }}</span>
          </el-descriptions-item>
        </el-descriptions>
      </div>
    </el-dialog>

    <AiReasonDialog
      v-model="reasonDlg.open"
      :title="reasonDlg.title"
      :impact-note="reasonDlg.impact"
      :confirm-label="reasonDlg.label"
      :loading="reasonDlg.busy"
      :external-error="modelDialogReasonError"
      @confirm="onReasonConfirm"
      @clear-error="modelDialogReasonError = null"
    />
  </div>
</template>

<style scoped>
.filter-bar {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  margin-bottom: 10px;
}
.hint-line {
  margin: 4px 0 10px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.sub-text {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}
.pager-bar {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 10px;
}
.ai-wrap {
  word-break: break-all;
}
</style>
