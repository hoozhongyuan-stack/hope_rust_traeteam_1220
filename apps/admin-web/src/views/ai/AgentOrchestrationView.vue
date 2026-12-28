<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import { CHANNEL_TYPES, stateLabel } from '@/lib/aiCatalog'
import {
  availableStateTransitions, firstError, formatAiDateTime, isUuid, shortId,
  toolBindCheck, validateAgentCreate, validateAgentRename, validateChannelCreate, validateVersionCreate,
  versionConfig070, type FieldErrors,
} from '@/lib/aiRules'
import {
  closeAiAgent, closeAiChannel, createAiAgent, createAiChannel, createAiVersion,
  disableAiVersion, getAiAgent, getAiChannel, getAiKnowledge, getAiTool, getAiVersion,
  listAiAgents, listAiChannels, listAiKnowledge, listAiTools, listAiVersions, openAiAgent, openAiChannel,
  publishAiVersion, renameAiAgent, reviewAiVersion, trialAiVersion, withdrawAiVersion,
  type AiRow,
} from '@/lib/apiAi'
import AiErrorAlert from '@/components/ai/AiErrorAlert.vue'
import AiReasonDialog from '@/components/ai/AiReasonDialog.vue'
import { useAiReferenceData } from '@/composables/useAiReferenceData'
import { useAiCursorList } from '@/composables/useAiCursorList'

const route = useRoute()
const session = useSessionStore()
const can = (perm: string) => session.can(perm)
const refs = useAiReferenceData()

// ---------------- 智能体列表（050） ----------------
const agents = useAiCursorList(async (q) => listAiAgents(q))
const selectedAgentId = ref<string>('')
const selectedAgent = computed(() => agents.items.value.find((a) => String(a.id) === selectedAgentId.value) || null)

async function loadAgents() {
  if (!can('api.12.050')) return
  await agents.loadFirst({ limit: 50 })
  const queryAgent = typeof route.query.agent_id === 'string' ? route.query.agent_id : ''
  if (queryAgent && agents.items.value.some((a) => String(a.id) === queryAgent)) {
    selectedAgentId.value = queryAgent
  } else if (!selectedAgentId.value && agents.items.value.length) {
    selectedAgentId.value = String(agents.items.value[0]!.id)
  } else {
    selectedAgentId.value = ''
  }
}

// 新建智能体 002
const agentCreateOpen = ref(false)
const agentCreateBusy = ref(false)
const agentCreateError = ref<unknown | null>(null)
const agentCreateErrors = ref<FieldErrors>({})
const agentForm = reactive({ code: '', name: '', summary: '', owner_id: '' })

function openAgentCreate() {
  agentCreateError.value = null
  agentCreateErrors.value = {}
  agentForm.owner_id = session.me?.employee_id || ''
  agentCreateOpen.value = true
}

async function submitAgentCreate() {
  agentCreateError.value = null
  agentCreateErrors.value = {}
  const { body, errors } = validateAgentCreate({ ...agentForm }, session.me?.employee_id || undefined)
  if (Object.keys(errors).length) {
    agentCreateErrors.value = errors
    agentCreateError.value = { status: 0, code: 'LOCAL_VALIDATION', message: firstError(errors) }
    return
  }
  agentCreateBusy.value = true
  try {
    const res = await createAiAgent(body)
    const newId = String(res.data.agent_id ?? res.data.id ?? '')
    ElMessage.success('智能体已创建（初始未启用）')
    agentCreateOpen.value = false
    agentForm.code = ''
    agentForm.name = ''
    agentForm.summary = ''
    await loadAgents()
    if (newId) selectedAgentId.value = newId
  } catch (e) {
    agentCreateError.value = e
  } finally {
    agentCreateBusy.value = false
  }
}

// 改名 034 与启停 035/036
const renameOpen = ref(false)
const renameValue = ref('')
const renameError = ref<unknown | null>(null)
const renameBusy = ref(false)

function openRename() {
  if (!selectedAgent.value) return
  renameValue.value = String(selectedAgent.value.name || '')
  renameError.value = null
  renameOpen.value = true
}

async function submitRename() {
  if (!selectedAgent.value) return
  renameError.value = null
  renameBusy.value = true
  try {
    const name = validateAgentRename(renameValue.value)
    const aid = String(selectedAgent.value.id)
    const res = await renameAiAgent(aid, name, Number(selectedAgent.value.row_version))
    await refreshSelectedAgentRowVersion(res.data)
    renameOpen.value = false
    ElMessage.success('智能体名称已更新（034）')
    await loadAgentsKeepSelection()
  } catch (e) {
    renameError.value = e
  } finally {
    renameBusy.value = false
  }
}

const reasonDlg = reactive({
  open: false, title: '', impact: '', label: '确认执行', busy: false, error: null as unknown | null,
  run: null as null | ((reason: string) => Promise<unknown>),
  onOk: null as null | (() => Promise<void>),
})

function startReason(opts: { title: string; impact: string; label?: string; run: (reason: string) => Promise<unknown>; onOk?: () => Promise<void> }) {
  reasonDlg.title = opts.title
  reasonDlg.impact = opts.impact
  reasonDlg.label = opts.label || '确认执行'
  reasonDlg.error = null
  reasonDlg.run = opts.run
  reasonDlg.onOk = opts.onOk || null
  reasonDlg.open = true
}

async function confirmReason(reason: string) {
  if (!reasonDlg.run) return
  reasonDlg.busy = true
  reasonDlg.error = null
  try {
    await reasonDlg.run(reason)
    reasonDlg.open = false
    ElMessage.success('状态迁移完成')
    if (reasonDlg.onOk) await reasonDlg.onOk()
  } catch (e) {
    reasonDlg.error = e
  } finally {
    reasonDlg.busy = false
  }
}

function toggleAgent(row: AiRow) {
  const edges = availableStateTransitions('ai-agent', row.active === true, can)
  const edge = edges[0]
  if (!edge) return
  startReason({
    title: `${edge.label}（${edge.apiNo}）`,
    impact: `智能体「${row.name}」当前为「${row.active ? '已启用' : '未启用'}」。${edge.perm === 'api.12.036' ? '停用后关联入口将提示智能体暂不可用。' : ''}`,
    run: (reason) => (edge.perm === 'api.12.035'
      ? openAiAgent(String(row.id), reason, Number(row.row_version))
      : closeAiAgent(String(row.id), reason, Number(row.row_version))),
    onOk: async () => { await loadAgentsKeepSelection() },
  })
}

async function refreshSelectedAgentRowVersion(data: AiRow) {
  if (!selectedAgent.value) return
  if (data && data.row_version !== undefined) {
    selectedAgent.value.row_version = Number(data.row_version)
  } else if (can('api.12.068')) {
    const d = await getAiAgent(String(selectedAgent.value.id))
    selectedAgent.value.row_version = d.row.row_version
    selectedAgent.value.name = d.row.name
  }
}

async function loadAgentsKeepSelection() {
  const keep = selectedAgentId.value
  await loadAgents()
  if (keep) selectedAgentId.value = keep
}

// 智能体详情 068
const agentDetailOpen = ref(false)
const agentDetailError = ref<unknown | null>(null)
const agentDetail = ref<AiRow | null>(null)
async function openAgentDetail() {
  if (!selectedAgent.value) return
  agentDetailOpen.value = true
  agentDetailError.value = null
  agentDetail.value = null
  try {
    agentDetail.value = (await getAiAgent(String(selectedAgent.value.id))).row
  } catch (e) {
    agentDetailError.value = e
  }
}

// ---------------- 版本列表（052）与详情（070） ----------------
const versions = useAiCursorList(async (q) => listAiVersions(q))
const selectedVersionId = ref('')
const versionDetail = ref<AiRow | null>(null)
const versionDetailError = ref<unknown | null>(null)
const versionDetailLoading = ref(false)
const version070 = computed(() => (versionDetail.value ? versionConfig070(versionDetail.value) : null))

async function loadVersions() {
  selectedVersionId.value = ''
  versionDetail.value = null
  if (!selectedAgentId.value || !can('api.12.052')) return
  await versions.loadFirst({ agent_id: selectedAgentId.value, limit: 50 })
  if (versions.items.value.length) {
    await selectVersion(String(versions.items.value[0]!.id))
  }
}

async function selectVersion(id: string) {
  selectedVersionId.value = id
  versionDetail.value = null
  versionDetailError.value = null
  if (!can('api.12.070')) {
    const found = versions.items.value.find((v) => String(v.id) === id)
    if (found) versionDetail.value = found
    await Promise.all([loadBindings(), loadChannelsForVersion()])
    return
  }
  versionDetailLoading.value = true
  try {
    versionDetail.value = (await getAiVersion(id)).row
  } catch (e) {
    versionDetailError.value = e
  } finally {
    versionDetailLoading.value = false
  }
  await Promise.all([loadBindings(), loadChannelsForVersion()])
}

const versionActionError = ref<unknown | null>(null)

function runVersionEdge(edge: { apiNo: string; perm: string; label: string; actionCode: string }) {
  const v = versionDetail.value
  if (!v) return
  const vid = String(v.id)
  const ver = Number(v.row_version)
  versionActionError.value = null
  startReason({
    title: `${edge.label}（${edge.apiNo}）`,
    impact: edge.perm === 'api.12.042'
      ? '发布门禁：服务端将核对 gate_result 是否存在、instructions_hash 与当前指令 sha256 是否一致。自检未做或指令被改动将返回 422 GUARD（禁止绕过）。'
      : `版本状态迁移 ${v.state} → 目标状态（action_code=${edge.actionCode}），携带 If-Match: "${ver}"。`,
    label: edge.perm === 'api.12.042' ? '确认发布' : '确认执行',
    run: async (reason) => {
      if (edge.perm === 'api.12.039') return trialAiVersion(vid, reason, ver)
      if (edge.perm === 'api.12.040') return reviewAiVersion(vid, reason, ver)
      if (edge.perm === 'api.12.041') return withdrawAiVersion(vid, reason, ver)
      if (edge.perm === 'api.12.042') return publishAiVersion(vid, reason, ver)
      return disableAiVersion(vid, reason, ver)
    },
    onOk: async () => {
      await versions.loadFirst({ agent_id: selectedAgentId.value, limit: 50 })
      if (selectedVersionId.value) await selectVersion(selectedVersionId.value)
    },
  })
}

const versionEdges = computed(() => versionDetail.value
  ? availableStateTransitions('ai-version', versionDetail.value.state, can)
  : [])

// 新建版本 003（含知识与工具绑定、policy）
const versionCreateOpen = ref(false)
const versionCreateBusy = ref(false)
const versionCreateError = ref<unknown | null>(null)
const versionCreateErrors = ref<FieldErrors>({})
const versionForm = reactive({
  primary_id: '', fallback_id: '', instructions: '',
  knowledgeIds: [] as string[], toolIds: [] as string[], tool_limit: 10,
  require_citation: true, fallback: 'refuse',
})
const knowledgeOptions = ref<string[]>([])
const spaceIdInput = ref('')

const bindableTools = computed(() => refs.tools.value.map((t) => ({ row: t, check: toolBindCheck(t) })))

async function openVersionCreate() {
  versionCreateError.value = null
  versionCreateErrors.value = {}
  await refs.loadModels()
  if (can('api.12.056')) await refs.loadTools()
  const firstLocal = refs.models.value.find((m) => m.enabled === true) || refs.models.value[0]
  if (firstLocal) versionForm.primary_id = String(firstLocal.id)
  const querySpace = typeof route.query.space_id === 'string' ? route.query.space_id : ''
  if (querySpace && isUuid(querySpace) && !versionForm.knowledgeIds.includes(querySpace)) {
    versionForm.knowledgeIds = [...versionForm.knowledgeIds, querySpace]
    knowledgeOptions.value = Array.from(new Set([...knowledgeOptions.value, querySpace]))
  }
  versionCreateOpen.value = true
}

function addKnowledgeId() {
  const v = spaceIdInput.value.trim()
  if (!v) return
  if (!isUuid(v)) {
    versionCreateErrors.value = { ...versionCreateErrors.value, knowledge: '输入的知识空间 ID 不是有效 UUID' }
    return
  }
  versionCreateErrors.value = {}
  if (!versionForm.knowledgeIds.includes(v)) versionForm.knowledgeIds.push(v)
  if (!knowledgeOptions.value.includes(v)) knowledgeOptions.value.push(v)
  spaceIdInput.value = ''
}

async function submitVersionCreate() {
  versionCreateError.value = null
  versionCreateErrors.value = {}
  if (!selectedAgent.value) return
  const { body, errors } = validateVersionCreate({
    primary_id: versionForm.primary_id,
    fallback_id: versionForm.fallback_id || undefined,
    instructions: versionForm.instructions,
    knowledge: [...versionForm.knowledgeIds],
    tools: versionForm.toolIds.map((tool_id) => ({ tool_id, ...(refs.tools.value.find((t) => String(t.id) === tool_id) || {}) })),
    tool_limit: versionForm.tool_limit,
    policy: { require_citation: versionForm.require_citation, fallback: versionForm.fallback },
  }, refs.modelsById())
  if (Object.keys(errors).length) {
    versionCreateErrors.value = errors
    versionCreateError.value = { status: 0, code: 'LOCAL_VALIDATION', message: firstError(errors) }
    return
  }
  versionCreateBusy.value = true
  try {
    const res = await createAiVersion(String(selectedAgent.value.id), body, Number(selectedAgent.value.row_version))
    ElMessage.success(`版本草稿已创建（ID：${shortId(res.data.version_id ?? res.data.id)}），初始为草稿态`)
    versionCreateOpen.value = false
    versionForm.instructions = ''
    versionForm.knowledgeIds = []
    versionForm.toolIds = []
    await loadVersions()
    const newId = String(res.data.version_id ?? res.data.id ?? '')
    if (newId) await selectVersion(newId)
  } catch (e) {
    versionCreateError.value = e
  } finally {
    versionCreateBusy.value = false
  }
}

// 工具详情（074）
const toolDetailOpen = ref(false)
const toolDetailError = ref<unknown | null>(null)
const toolDetailRow = ref<AiRow | null>(null)
async function openToolDetail(toolId: unknown) {
  toolDetailOpen.value = true
  toolDetailError.value = null
  toolDetailRow.value = null
  try {
    toolDetailRow.value = (await getAiTool(String(toolId))).row
  } catch (e) {
    toolDetailError.value = e
  }
}

// ---------------- 知识绑定只读（054 / 072） ----------------
const bindings = useAiCursorList(async (q) => listAiKnowledge(q))
async function loadBindings() {
  if (!selectedVersionId.value || !can('api.12.054')) return
  await bindings.loadFirst({ version_id: selectedVersionId.value, limit: 50 })
}
const kbBindDetailOpen = ref(false)
const kbBindDetailRow = ref<AiRow | null>(null)
const kbBindDetailError = ref<unknown | null>(null)
async function openKbBinding(row: AiRow) {
  kbBindDetailOpen.value = true
  kbBindDetailRow.value = null
  kbBindDetailError.value = null
  try {
    kbBindDetailRow.value = (await getAiKnowledge(String(row.id))).row
  } catch (e) {
    kbBindDetailError.value = e
  }
}

// ---------------- 渠道投放（005 / 053 / 044 / 090 / 071） ----------------
const channelList = useAiCursorList(async (q) => listAiChannels(q))
async function loadChannelsForVersion() {
  if (!selectedVersionId.value || !can('api.12.053')) return
  await channelList.loadFirst({ version_id: selectedVersionId.value, limit: 50 })
}

const channelDialog = ref(false)
const channelBusy = ref(false)
const channelError = ref<unknown | null>(null)
const channelErrors = ref<FieldErrors>({})
const defaultDates = () => ({
  s: new Date(Date.now() + 5 * 60 * 1000).toISOString(),
  e: new Date(Date.now() + 30 * 86400 * 1000).toISOString(),
})
const initDates = defaultDates()
const channelForm = reactive({
  channel: 'visitor', site_id: session.me?.site_id || '', retain_days: 30,
  starts_at: initDates.s, ends_at: initDates.e, audienceText: '{}',
})

function openChannelDialog() {
  channelError.value = null
  channelErrors.value = {}
  if (!channelForm.site_id && session.me?.site_id) channelForm.site_id = session.me.site_id
  const dates = defaultDates()
  channelForm.starts_at = dates.s
  channelForm.ends_at = dates.e
  channelDialog.value = true
}

async function submitChannel() {
  channelError.value = null
  channelErrors.value = {}
  if (!selectedVersionId.value) {
    channelError.value = { status: 0, code: 'LOCAL_VALIDATION', message: '请先选择要投放的版本' }
    return
  }
  const { body, errors } = validateChannelCreate({ ...channelForm, audience: channelForm.audienceText }, new Date().toISOString())
  if (Object.keys(errors).length) {
    channelErrors.value = errors
    channelError.value = { status: 0, code: 'LOCAL_VALIDATION', message: firstError(errors) }
    return
  }
  channelBusy.value = true
  try {
    const res = await createAiChannel(selectedVersionId.value, body)
    ElMessage.success(`渠道已登记（ID：${shortId(res.data.channel_id ?? res.data.id)}）。请核对后通过「开启(044)」正式投放。`)
    channelDialog.value = false
    await loadChannelsForVersion()
  } catch (e) {
    channelError.value = e
  } finally {
    channelBusy.value = false
  }
}

function toggleChannel(row: AiRow) {
  const edges = availableStateTransitions('ai-channel', row.enabled === true, can)
  const edge = edges[0]
  if (!edge) return
  startReason({
    title: `${edge.label}（${edge.apiNo}）`,
    impact: `渠道类型 ${stateLabel('channelType', row.channel)}，row_version=${row.row_version}。开启门禁由服务端校验关联版本已发布、时间窗口有效与时段不重叠。`,
    run: (reason) => (edge.perm === 'api.12.044'
      ? openAiChannel(String(row.id), reason, Number(row.row_version))
      : closeAiChannel(String(row.id), reason, Number(row.row_version))),
    onOk: loadChannelsForVersion,
  })
}

const channelDetailOpen = ref(false)
const channelDetailRow = ref<AiRow | null>(null)
const channelDetailError = ref<unknown | null>(null)
async function openChannelDetail(row: AiRow) {
  channelDetailOpen.value = true
  channelDetailRow.value = null
  channelDetailError.value = null
  try {
    channelDetailRow.value = (await getAiChannel(String(row.id))).row
  } catch (e) {
    channelDetailError.value = e
  }
}

function channelEntryLink(row: AiRow): string {
  const kind = String(row.channel)
  const id = String(row.id)
  if (kind === 'visitor') return `/ai-assistant?channel=${id}`
  if (kind === 'portal' || kind === 'customer') return `/portal/ai-service?channel=${id}`
  return `/ai/workspace?channel_id=${id}`
}

const siteOrigin = typeof window !== 'undefined' ? window.location.origin : ''

async function copyText(text: string) {
  try {
    await navigator.clipboard.writeText(text)
    ElMessage.success('已复制到剪贴板')
  } catch {
    ElMessage.info(`请手动复制：${text}`)
  }
}

const gateResultInfo = computed(() => {
  const gr = versionDetail.value?.gate_result
  if (!gr || typeof gr !== 'object' || Array.isArray(gr)) return null
  const g = gr as Record<string, unknown>
  return {
    passed: g.passed === true,
    testedAt: g.tested_at ? String(g.tested_at) : '',
    keys: Object.keys(g).filter((k) => !['passed', 'tested_at', 'instructions_hash'].includes(k)),
    hash: g.instructions_hash ? String(g.instructions_hash) : '',
  }
})

watch(selectedAgentId, () => {
  void loadVersions()
})

onMounted(async () => {
  await Promise.all([refs.loadModels(), refs.loadTools()])
  await loadAgents()
})
</script>

<template>
  <div class="page-container ai-agents-page" data-test="ui-12-02-page">
    <h1 style="margin: 0; font-size: 24px">智能体编排与投放</h1>
    <p style="margin: 6px 0 0; color: var(--el-text-color-secondary); font-size: 13px">
      <el-tag size="small" effect="plain">UI-12-02</el-tag>
      API-12-002 / 003 / 005 / 034 / 035 / 036 / 039–044 / 050 / 052 / 053 / 054 / 068 / 070 / 071 / 072 / 090 · 知识绑定随版本 003 提交（版本不可变原则）
    </p>

    <div class="two-col">
      <!-- 左栏：智能体列表 -->
      <el-card shadow="never" data-test="agent-list-card">
        <template #header>
          <div class="card-head">
            <strong>智能体列表（050）</strong>
            <el-button v-if="can('api.12.002')" size="small" type="primary" data-test="agent-create-open" @click="openAgentCreate">新建（002）</el-button>
          </div>
        </template>
        <AiErrorAlert :error="agents.error.value" @refresh="loadAgents" @reset-cursor="loadAgents" @close="agents.error.value = null" />
        <el-table
          v-if="can('api.12.050')"
          v-loading="agents.loading.value"
          :data="agents.items.value"
          size="small"
          highlight-current-row
          :current-row-key="selectedAgentId"
          row-key="id"
          data-test="agent-table"
          @row-click="(r: AiRow) => { selectedAgentId = String(r.id) }"
        >
          <el-table-column label="名称 / 编码" min-width="150">
            <template #default="{ row }">
              <div style="font-weight: 600">{{ row.name }}</div>
              <div class="sub-text mono">{{ row.code }}</div>
            </template>
          </el-table-column>
          <el-table-column label="状态" width="80">
            <template #default="{ row }">
              <el-tag size="small" :type="row.active ? 'success' : 'info'">{{ row.active ? '已启用' : '停用' }}</el-tag>
            </template>
          </el-table-column>
          <el-table-column label="操作" width="90">
            <template #default="{ row }">
              <el-button v-if="availableStateTransitions('ai-agent', row.active === true, can).length" size="small" link type="primary" @click.stop="toggleAgent(row)">
                {{ row.active ? '停用' : '启用' }}
              </el-button>
            </template>
          </el-table-column>
        </el-table>
        <el-empty v-else :image-size="56" description="当前账号缺少 api.12.050 智能体列表权限" />

        <div v-if="selectedAgent" class="agent-selected-actions" data-test="selected-agent-bar">
          <div style="font-size: 13px; margin-bottom: 6px">
            当前：<strong>{{ selectedAgent.name }}</strong>
            <span class="mono sub-text">v{{ selectedAgent.row_version }}</span>
          </div>
          <el-button v-if="can('api.12.034')" size="small" data-test="agent-rename-open" @click="openRename">改名（034）</el-button>
          <el-button v-if="can('api.12.068')" size="small" @click="openAgentDetail">档案详情（068）</el-button>
          <el-button v-if="availableStateTransitions('ai-agent', selectedAgent.active === true, can).length" size="small" :type="selectedAgent.active ? 'warning' : 'success'" plain @click="toggleAgent(selectedAgent)">
            {{ selectedAgent.active ? '停用（036）' : '启用（035）' }}
          </el-button>
        </div>
      </el-card>

      <!-- 右栏：版本列表 + 070 直读详情 -->
      <div>
        <el-card shadow="never" style="margin-bottom: 12px" data-test="version-list-card">
          <template #header>
            <div class="card-head">
              <strong>版本列表（052）{{ selectedAgent ? `· ${selectedAgent.name}` : '' }}</strong>
              <el-button v-if="can('api.12.003') && selectedAgent" size="small" type="primary" data-test="version-create-open" @click="openVersionCreate">新建版本（003）</el-button>
            </div>
          </template>
          <AiErrorAlert :error="versions.error.value" @refresh="loadVersions" @close="versions.error.value = null" />
          <div v-if="can('api.12.052')" class="version-pills">
            <el-button
              v-for="v in versions.items.value"
              :key="String(v.id)"
              size="small"
              :type="String(v.id) === selectedVersionId ? 'primary' : 'default'"
              plain
              :data-test="`version-pill-${v.revision}`"
              @click="selectVersion(String(v.id))"
            >
              v{{ v.revision }} · {{ stateLabel('version', v.state) }}
            </el-button>
            <span v-if="!versions.items.value.length" class="sub-text">该智能体暂无版本</span>
          </div>
          <p v-else class="sub-text">当前账号缺少 api.12.052 版本列表权限</p>
        </el-card>

        <el-card shadow="never" data-test="version-070-card">
          <template #header>
            <div class="card-head">
              <strong>版本配置与状态门禁（070 直读 instructions / policy / tools）</strong>
              <el-tag v-if="versionDetail" size="small" :type="versionDetail.state === 'published' ? 'success' : 'info'">
                {{ stateLabel('version', versionDetail.state) }} · v{{ versionDetail.row_version }}
              </el-tag>
            </div>
          </template>

          <AiErrorAlert v-if="versionDetailError" :error="versionDetailError" @refresh="() => selectVersion(selectedVersionId)" @close="versionDetailError = null" />
          <AiErrorAlert v-if="versionActionError" :error="versionActionError" @close="versionActionError = null" />

          <div v-loading="versionDetailLoading">
            <el-empty v-if="!versionDetail && !versionDetailLoading" :image-size="64" description="请选择上方版本查看 070 配置详情" />
            <template v-if="versionDetail && version070">
              <!-- 状态机动作按钮：严格按当前状态 from 边 + 权限点双重过滤 -->
              <div v-if="versionEdges.length || can('api.12.043')" class="action-bar" data-test="version-state-actions">
                <el-button
                  v-for="edge in versionEdges"
                  :key="edge.actionCode"
                  size="small"
                  :type="edge.perm === 'api.12.042' ? 'success' : edge.perm === 'api.12.043' ? 'danger' : 'primary'"
                  plain
                  :data-test="`version-action-${edge.perm.split('.').pop()}`"
                  @click="runVersionEdge(edge)"
                >
                  {{ edge.label }}（{{ edge.apiNo.replace('API-12-', '') }}）
                </el-button>
              </div>

              <el-alert
                v-if="versionDetail.state === 'reviewing' && !gateResultInfo"
                type="warning"
                :closable="false"
                show-icon
                style="margin-bottom: 10px"
                title="尚未生成 gate_result 自检凭据（须先经 040 提审写入四项硬门禁自检）"
              />

              <div v-if="gateResultInfo" class="gate-box" data-test="gate-result-box">
                <div>
                  <strong>gate_result 发布门禁凭据（S13）：</strong>
                  <el-tag size="small" :type="gateResultInfo.passed ? 'success' : 'danger'">{{ gateResultInfo.passed ? '自检通过' : '自检未通过' }}</el-tag>
                  <span class="sub-text" style="margin-left: 8px">自检时间：{{ formatAiDateTime(gateResultInfo.testedAt) }}</span>
                </div>
                <div class="sub-text" style="margin-top: 4px">门禁检查项：{{ gateResultInfo.keys.join(' / ') || '由服务端记录' }}</div>
                <div class="sub-text mono">instructions_hash：{{ gateResultInfo.hash ? `${gateResultInfo.hash.slice(0, 24)}…` : '—' }}</div>
              </div>

              <h4 class="sec-title">系统指令（instructions，070 原样渲染）</h4>
              <pre class="instructions-box" data-test="version-instructions">{{ version070.instructions }}</pre>

              <h4 class="sec-title">策略（policy）</h4>
              <div data-test="version-policy">
                <el-tag size="small" effect="plain">引用强制 require_citation: {{ String(version070.policy.require_citation ?? false) }}</el-tag>
                <el-tag size="small" effect="plain" style="margin-left: 6px">降级策略 fallback: {{ version070.policy.fallback || '—' }}</el-tag>
                <span class="mono sub-text" style="margin-left: 8px">{{ JSON.stringify(version070.policy) }}</span>
              </div>

              <h4 class="sec-title">工具绑定（tools，070 原样渲染）</h4>
              <el-table :data="version070.tools" size="small" border data-test="version-tools-table">
                <el-table-column label="tool_id" min-width="150">
                  <template #default="{ row }"><span class="mono">{{ shortId(row.tool_id) }}</span></template>
                </el-table-column>
                <el-table-column label="编码 / 方法" min-width="170">
                  <template #default="{ row }">{{ row.code || row.method || '（详情查看 074）' }}</template>
                </el-table-column>
                <el-table-column label="范围 scope" min-width="110">
                  <template #default="{ row }"><span class="mono sub-text">{{ JSON.stringify(row.scope ?? {}) }}</span></template>
                </el-table-column>
                <el-table-column label="limit" width="85">
                  <template #default="{ row }">{{ row.limit ?? row.max_items ?? '—' }}</template>
                </el-table-column>
                <el-table-column label="操作" width="110">
                  <template #default="{ row }">
                    <el-button v-if="can('api.12.074')" size="small" link type="primary" @click="openToolDetail(row.tool_id)">工具详情(074)</el-button>
                  </template>
                </el-table-column>
              </el-table>
              <el-empty v-if="!version070.tools.length" :image-size="48" description="该版本未绑定工具（纯知识问答/无工具调用）" />
            </template>
          </div>
        </el-card>
      </div>
    </div>

    <!-- 下方：知识绑定（054/072）与渠道投放（005/053/044/090/071） -->
    <div class="two-col" style="margin-top: 12px">
      <el-card shadow="never" data-test="knowledge-binding-card">
        <template #header>
          <div class="card-head">
            <strong>知识绑定（054 列表 / 072 详情）</strong>
            <el-button size="small" text :disabled="!selectedVersionId || !can('api.12.054')" @click="loadBindings">刷新</el-button>
          </div>
        </template>
        <AiErrorAlert :error="bindings.error.value" @refresh="loadBindings" @close="bindings.error.value = null" />
        <template v-if="can('api.12.054')">
          <el-table v-loading="bindings.loading.value" :data="bindings.items.value" size="small" border>
            <el-table-column label="空间 space_id" min-width="150">
              <template #default="{ row }"><span class="mono">{{ shortId(row.space_id) }}</span></template>
            </el-table-column>
            <el-table-column label="目录 folder_id" min-width="120">
              <template #default="{ row }"><span class="mono">{{ row.folder_id ? shortId(row.folder_id) : '全部目录' }}</span></template>
            </el-table-column>
            <el-table-column label="条件 conditions" min-width="140">
              <template #default="{ row }"><span class="mono sub-text">{{ JSON.stringify(row.conditions ?? {}) }}</span></template>
            </el-table-column>
            <el-table-column label="操作" width="100">
              <template #default="{ row }">
                <el-button v-if="can('api.12.072')" size="small" link type="primary" @click="openKbBinding(row)">详情(072)</el-button>
              </template>
            </el-table-column>
          </el-table>
          <el-empty v-if="!bindings.loading.value && !bindings.items.value.length" :image-size="48" description="当前版本未绑定知识空间（可新建版本在 knowledge 中绑定）" />
        </template>
        <p v-else class="sub-text">当前账号无 api.12.054 权限点</p>
      </el-card>

      <el-card shadow="never" data-test="channel-card">
        <template #header>
          <div class="card-head">
            <strong>投放渠道（053 / 005 / 044 / 090 / 071）</strong>
            <el-button v-if="can('api.12.005') && selectedVersionId" size="small" type="primary" data-test="channel-create-open" @click="openChannelDialog">新增渠道（005）</el-button>
          </div>
        </template>
        <AiErrorAlert :error="channelList.error.value" @refresh="loadChannelsForVersion" @close="channelList.error.value = null" />
        <template v-if="can('api.12.053')">
          <el-table v-loading="channelList.loading.value" :data="channelList.items.value" size="small" border data-test="channel-table">
            <el-table-column label="类型" width="105">
              <template #default="{ row }">{{ stateLabel('channelType', row.channel) }}</template>
            </el-table-column>
            <el-table-column label="状态" width="80">
              <template #default="{ row }">
                <el-tag size="small" :type="row.enabled ? 'success' : 'info'">{{ row.enabled ? '开启' : '关闭' }}</el-tag>
              </template>
            </el-table-column>
            <el-table-column label="窗口（UTC+8）" min-width="175">
              <template #default="{ row }">
                <div class="sub-text">{{ formatAiDateTime(row.starts_at) }}</div>
                <div class="sub-text">{{ formatAiDateTime(row.ends_at) }}</div>
              </template>
            </el-table-column>
            <el-table-column label="入口深链" min-width="170">
              <template #default="{ row }">
                <el-button size="small" link type="primary" @click="copyText(`${siteOrigin}${channelEntryLink(row)}`)">复制入口链接</el-button>
              </template>
            </el-table-column>
            <el-table-column label="操作" width="175" fixed="right">
              <template #default="{ row }">
                <el-button v-if="can('api.12.071')" size="small" link @click="openChannelDetail(row)">071</el-button>
                <el-button
                  v-if="availableStateTransitions('ai-channel', row.enabled === true, can).length"
                  size="small"
                  link
                  :type="row.enabled ? 'danger' : 'success'"
                  :data-test="row.enabled ? 'channel-close-btn' : 'channel-open-btn'"
                  @click="toggleChannel(row)"
                >
                  {{ row.enabled ? '关闭(090)' : '开启(044)' }}
                </el-button>
              </template>
            </el-table-column>
          </el-table>
          <el-empty v-if="!channelList.loading.value && !channelList.items.value.length" :image-size="48" description="当前版本暂无投放渠道" />
        </template>
        <p v-else class="sub-text">当前账号无 api.12.053 渠道列表权限点</p>
      </el-card>
    </div>

    <!-- 新建智能体 002 -->
    <el-dialog v-model="agentCreateOpen" title="新建智能体（API-12-002）" width="600px" :close-on-click-modal="false">
      <AiErrorAlert :error="agentCreateError" @close="agentCreateError = null" />
      <el-form label-position="top" @submit.prevent>
        <el-form-item label="智能体编码 code（字母数字 _ - 不超过 48 字符）" :error="agentCreateErrors.code" required>
          <el-input v-model="agentForm.code" placeholder="例如 pre-sale-assistant" data-test="agent-form-code" />
        </el-form-item>
        <el-form-item label="名称 name（不超过 120 字符）" :error="agentCreateErrors.name" required>
          <el-input v-model="agentForm.name" data-test="agent-form-name" />
        </el-form-item>
        <el-form-item label="负责人 owner_id（员工 UUID）" :error="agentCreateErrors.owner_id" required>
          <el-input v-model="agentForm.owner_id" class="mono" data-test="agent-form-owner" />
        </el-form-item>
        <el-form-item label="简介 summary（不超过 500 字符）" :error="agentCreateErrors.summary">
          <el-input v-model="agentForm.summary" type="textarea" :rows="2" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="agentCreateBusy" @click="agentCreateOpen = false">取消</el-button>
        <el-button type="primary" :loading="agentCreateBusy" data-test="agent-form-submit" @click="submitAgentCreate">创建</el-button>
      </template>
    </el-dialog>

    <!-- 改名 034 -->
    <el-dialog v-model="renameOpen" title="修改智能体名称（API-12-034）" width="480px" :close-on-click-modal="false">
      <AiErrorAlert :error="renameError" @close="renameError = null" />
      <el-alert type="info" :closable="false" title="AgentPatch 仅允许提交 name 字段；携带 If-Match 原 row_version。若已有发布版本，服务端返回 12_034_LOCKED 锁定拒绝。" style="margin-bottom: 10px" />
      <el-input v-model="renameValue" maxlength="100" show-word-limit data-test="agent-rename-input" />
      <template #footer>
        <el-button :disabled="renameBusy" @click="renameOpen = false">取消</el-button>
        <el-button type="primary" :loading="renameBusy" data-test="agent-rename-submit" @click="submitRename">保存名称</el-button>
      </template>
    </el-dialog>

    <!-- 新建版本 003 -->
    <el-dialog v-model="versionCreateOpen" title="新建智能体版本与知识/工具绑定（API-12-003）" width="780px" :close-on-click-modal="false">
      <AiErrorAlert :error="versionCreateError" @close="versionCreateError = null" />
      <el-form label-position="top" @submit.prevent>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="主模型 primary_id（仅已启用模型）" :error="versionCreateErrors.primary_id" required>
            <el-select v-model="versionForm.primary_id" filterable placeholder="选择主模型" data-test="version-form-primary">
              <el-option
                v-for="m in refs.models.value"
                :key="String(m.id)"
                :label="`${m.code}（${m.local_only ? '本地' : '外部'}${m.enabled ? '' : ' · 未启用'})`"
                :value="String(m.id)"
                :disabled="m.enabled !== true"
              />
            </el-select>
          </el-form-item>
          <el-form-item label="备用模型 fallback_id（本地主模型不得配外部备用）" :error="versionCreateErrors.fallback_id">
            <el-select v-model="versionForm.fallback_id" clearable filterable placeholder="可不设置备用模型" data-test="version-form-fallback">
              <el-option
                v-for="m in refs.models.value"
                :key="String(m.id)"
                :label="`${m.code}（${m.local_only ? '本地' : '外部'}）`"
                :value="String(m.id)"
                :disabled="m.enabled !== true"
              />
            </el-select>
          </el-form-item>
        </div>
        <el-form-item label="系统指令 instructions（1–20000 字符；服务端保存，070 直读）" :error="versionCreateErrors.instructions" required>
          <el-input v-model="versionForm.instructions" type="textarea" :rows="4" maxlength="20000" show-word-limit placeholder="例如：你是企业软件服务顾问，仅依据已核准知识回答，引用不足时明确拒绝。" data-test="version-form-instructions" />
        </el-form-item>

        <el-form-item label="知识空间绑定 knowledge（space_id 列表；服务端 space_allowed 校验）" :error="versionCreateErrors.knowledge">
          <div style="width: 100%">
            <div style="display: flex; gap: 8px; margin-bottom: 6px">
              <el-input v-model="spaceIdInput" placeholder="输入已授权知识空间 UUID，回车添加" class="mono" data-test="version-form-space-input" @keyup.enter.prevent="addKnowledgeId" />
              <el-button data-test="version-form-space-add" @click="addKnowledgeId">添加</el-button>
            </div>
            <el-select v-model="versionForm.knowledgeIds" multiple filterable allow-create default-first-option style="width: 100%" data-test="version-form-spaces">
              <el-option v-for="sid in knowledgeOptions" :key="sid" :label="sid" :value="sid" />
            </el-select>
          </div>
        </el-form-item>

        <el-form-item label="工具绑定 tools（仅「已启用且非硬禁」工具可选，硬禁/未启用工具在界面禁用）" :error="versionCreateErrors.tools">
          <el-select v-model="versionForm.toolIds" multiple filterable style="width: 100%" data-test="version-form-tools">
            <el-option
              v-for="item in bindableTools"
              :key="String(item.row.id)"
              :label="`${item.row.code}（${item.row.mode}）${!item.check.allowed ? ` · 禁用：${item.check.reason}` : ''}`"
              :value="String(item.row.id)"
              :disabled="!item.check.allowed"
            />
          </el-select>
        </el-form-item>
        <div style="display: grid; grid-template-columns: repeat(3, 1fr); gap: 12px">
          <el-form-item label="工具条数上限 limit（1–100）" :error="versionCreateErrors.tool_limit">
            <el-input-number v-model="versionForm.tool_limit" :min="1" :max="100" style="width: 100%" />
          </el-form-item>
          <el-form-item label="require_citation（必须引用）">
            <el-switch v-model="versionForm.require_citation" />
          </el-form-item>
          <el-form-item label="fallback（降级策略）" :error="versionCreateErrors.policy">
            <el-select v-model="versionForm.fallback">
              <el-option label="refuse · 无依据拒答" value="refuse" />
              <el-option label="handoff · 建议转人工" value="handoff" />
            </el-select>
          </el-form-item>
        </div>
        <p class="sub-text">If-Match 校验目标为智能体档案 row_version（当前 {{ selectedAgent?.row_version }}），不是版本号。</p>
      </el-form>
      <template #footer>
        <el-button :disabled="versionCreateBusy" @click="versionCreateOpen = false">取消</el-button>
        <el-button type="primary" :loading="versionCreateBusy" data-test="version-form-submit" @click="submitVersionCreate">创建版本草稿</el-button>
      </template>
    </el-dialog>

    <!-- 渠道 005 -->
    <el-dialog v-model="channelDialog" title="新增投放渠道（API-12-005）" width="640px" :close-on-click-modal="false">
      <AiErrorAlert :error="channelError" @close="channelError = null" />
      <el-form label-position="top" @submit.prevent>
        <el-form-item label="渠道类型 channel（后端枚举：visitor / portal / staff）" :error="channelErrors.channel" required>
          <el-select v-model="channelForm.channel" data-test="channel-form-type">
            <el-option v-for="c in CHANNEL_TYPES" :key="c.value" :label="c.label" :value="c.value" />
          </el-select>
          <p class="sub-text">说明：PRODUCT 文稿中客户中心枚举写作 customer，后端-s3 实际接口接收值为 portal（本页按后端契约传值并标注）。</p>
        </el-form-item>
        <el-form-item label="站点 site_id（visitor / portal 必填；staff 可留空）" :error="channelErrors.site_id">
          <el-input v-model="channelForm.site_id" class="mono" placeholder="站点 UUID" data-test="channel-form-site" />
        </el-form-item>
        <el-form-item label="受众范围 audience（JSON 对象，默认 {} 表示按渠道默认受众）" :error="channelErrors.audience">
          <el-input v-model="channelForm.audienceText" type="textarea" :rows="2" class="mono" />
        </el-form-item>
        <el-form-item label="会话留存天数 retain_days（1–3650 整数）" :error="channelErrors.retain_days" required>
          <el-input-number v-model="channelForm.retain_days" :min="1" :max="3650" />
        </el-form-item>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="开始时间 starts_at" :error="channelErrors.starts_at" required>
            <el-date-picker v-model="channelForm.starts_at" type="datetime" value-format="YYYY-MM-DDTHH:mm:ssZ" style="width: 100%" />
          </el-form-item>
          <el-form-item label="结束时间 ends_at（入口必须有结束时间）" :error="channelErrors.ends_at" required>
            <el-date-picker v-model="channelForm.ends_at" type="datetime" value-format="YYYY-MM-DDTHH:mm:ssZ" style="width: 100%" data-test="channel-form-ends" />
          </el-form-item>
        </div>
      </el-form>
      <template #footer>
        <el-button :disabled="channelBusy" @click="channelDialog = false">取消</el-button>
        <el-button type="primary" :loading="channelBusy" data-test="channel-form-submit" @click="submitChannel">登记渠道</el-button>
      </template>
    </el-dialog>

    <!-- 各 071/072/068/074 详情 -->
    <el-dialog v-model="agentDetailOpen" title="智能体档案详情（API-12-068）" width="620px">
      <AiErrorAlert :error="agentDetailError" @close="agentDetailError = null" />
      <el-descriptions v-if="agentDetail" :column="1" border size="small">
        <el-descriptions-item v-for="(v, k) in agentDetail" :key="String(k)" :label="String(k)"><span class="mono ai-wrap">{{ typeof v === 'object' && v !== null ? JSON.stringify(v) : String(v ?? '—') }}</span></el-descriptions-item>
      </el-descriptions>
    </el-dialog>
    <el-dialog v-model="kbBindDetailOpen" title="知识绑定详情（API-12-072）" width="620px">
      <AiErrorAlert :error="kbBindDetailError" @close="kbBindDetailError = null" />
      <el-descriptions v-if="kbBindDetailRow" :column="1" border size="small">
        <el-descriptions-item v-for="(v, k) in kbBindDetailRow" :key="String(k)" :label="String(k)"><span class="mono ai-wrap">{{ typeof v === 'object' && v !== null ? JSON.stringify(v) : String(v ?? '—') }}</span></el-descriptions-item>
      </el-descriptions>
    </el-dialog>
    <el-dialog v-model="channelDetailOpen" title="渠道详情（API-12-071）" width="640px">
      <AiErrorAlert :error="channelDetailError" @close="channelDetailError = null" />
      <el-descriptions v-if="channelDetailRow" :column="1" border size="small">
        <el-descriptions-item v-for="(v, k) in channelDetailRow" :key="String(k)" :label="String(k)"><span class="mono ai-wrap">{{ typeof v === 'object' && v !== null ? JSON.stringify(v) : String(v ?? '—') }}</span></el-descriptions-item>
      </el-descriptions>
    </el-dialog>
    <el-dialog v-model="toolDetailOpen" title="工具详情（API-12-074）" width="680px">
      <AiErrorAlert :error="toolDetailError" @close="toolDetailError = null" />
      <el-descriptions v-if="toolDetailRow" :column="1" border size="small">
        <el-descriptions-item v-for="(v, k) in toolDetailRow" :key="String(k)" :label="String(k)"><pre v-if="k === 'input_spec'" class="mono ai-wrap" style="margin:0">{{ JSON.stringify(v, null, 2) }}</pre><span v-else class="mono ai-wrap">{{ typeof v === 'object' && v !== null ? JSON.stringify(v) : String(v ?? '—') }}</span></el-descriptions-item>
      </el-descriptions>
    </el-dialog>

    <AiReasonDialog
      v-model="reasonDlg.open"
      :title="reasonDlg.title"
      :impact-note="reasonDlg.impact"
      :confirm-label="reasonDlg.label"
      :loading="reasonDlg.busy"
      :external-error="reasonDlg.error"
      @clear-error="reasonDlg.error = null"
      @confirm="confirmReason"
    />
  </div>
</template>

<style scoped>
.two-col {
  display: grid;
  grid-template-columns: 400px minmax(0, 1fr);
  gap: 12px;
  align-items: start;
}
.two-col:last-of-type {
  grid-template-columns: 1fr 1.3fr;
}
@media (max-width: 1280px) {
  .two-col,
  .two-col:last-of-type {
    grid-template-columns: 1fr;
  }
}
.card-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.version-pills {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}
.version-pills .el-button + .el-button {
  margin-left: 0;
}
.agent-selected-actions {
  margin-top: 10px;
  border-top: 1px dashed var(--el-border-color-lighter);
  padding-top: 8px;
}
.action-bar {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-bottom: 10px;
}
.action-bar .el-button + .el-button {
  margin-left: 0;
}
.sec-title {
  margin: 12px 0 6px;
  font-size: 14px;
}
.instructions-box {
  background: var(--el-fill-color-light);
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 6px;
  padding: 10px;
  white-space: pre-wrap;
  word-break: break-word;
  font-family: inherit;
  font-size: 13px;
  margin: 0;
  max-height: 240px;
  overflow: auto;
}
.gate-box {
  background: var(--el-color-success-light-9);
  border: 1px solid var(--el-color-success-light-7);
  border-radius: 6px;
  padding: 8px 10px;
  margin-bottom: 8px;
}
.sub-text {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}
.ai-wrap {
  word-break: break-all;
}
</style>
