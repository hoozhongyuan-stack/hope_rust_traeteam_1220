<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import {
  HARD_FORBIDDEN_SAMPLE_METHODS, REGISTERED_TOOL_METHODS, TOOL_MODES, TOOL_SPEC_FIELD_TYPES,
  stateLabel,
} from '@/lib/aiCatalog'
import {
  firstError, isHardForbiddenTool, isRegisteredSafeMethod, parseToolSpecFields, shortId,
  toolBindCheck, validateToolCreate, type FieldErrors, type InputSpecField,
} from '@/lib/aiRules'
import {
  createAiTool, disableAiTool, enableAiTool, getAiTool, getAiToolScope, listAiToolScopes, listAiTools, type AiRow,
} from '@/lib/apiAi'
import AiErrorAlert from '@/components/ai/AiErrorAlert.vue'
import AiReasonDialog from '@/components/ai/AiReasonDialog.vue'
import { useAiCursorList } from '@/composables/useAiCursorList'

const session = useSessionStore()
const can = (perm: string) => session.can(perm)

const tools = useAiCursorList(async (q) => listAiTools(q))
const filters = reactive({ keyword: '', mode: '', enabled: '' })

const filteredTools = computed(() => tools.items.value.filter((t) => {
  const kw = filters.keyword.trim().toLowerCase()
  if (kw && !`${t.code} ${t.method} ${t.permission}`.toLowerCase().includes(kw)) return false
  if (filters.mode && String(t.mode) !== filters.mode) return false
  if (filters.enabled !== '' && String(Boolean(t.enabled)) !== filters.enabled) return false
  return true
}))

function reloadTools() {
  return tools.loadFirst({ limit: 50 })
}

// ---------------- 工具登记 033 ----------------
const createOpen = ref(false)
const createBusy = ref(false)
const createError = ref<unknown | null>(null)
const createErrors = ref<FieldErrors>({})
const form = reactive({
  code: '', method: '', mode: 'confirm', permission: 'api.12.003',
  fields: [{ name: 'target_id', type: 'string', description: '目标对象标识' }] as InputSpecField[],
  required: ['target_id'] as string[],
})

const methodHardForbiddenHint = computed(() => {
  const m = form.method.trim()
  if (!m || isRegisteredSafeMethod(m)) return ''
  if (isHardForbiddenTool({ method: m })) return '该方法命中硬禁名单，系统禁止登记与调用（服务端将返回 12_033_CONSTRAINT，界面绑定亦禁用）。'
  return '该方法不在受控注册方法白名单（19 项）内，提交后服务端将返回 12_033_REFERENCE（引用未登记）。'
})

const permissionHardForbiddenHint = computed(() => {
  const p = form.permission.trim()
  if (p && isHardForbiddenTool({ permission: p })) {
    return '注意：该权限动作包含硬禁关键词，服务端 create_tool 将执行硬禁拒绝并返回 422 12_033_CONSTRAINT（保留全部已填内容）。'
  }
  return ''
})

function openCreate() {
  createError.value = null
  createErrors.value = {}
  createOpen.value = true
}

function addSpecField() {
  const idx = form.fields.length + 1
  const name = `field_${idx}`
  form.fields.push({ name, type: 'string', description: '' })
  if (!form.required.includes(name)) form.required.push(name)
}

function removeSpecField(index: number) {
  const name = form.fields[index]?.name
  form.fields.splice(index, 1)
  if (name) form.required = form.required.filter((r) => r !== name)
}

async function submitTool() {
  createError.value = null
  createErrors.value = {}
  const { body, errors } = validateToolCreate({
    code: form.code,
    method: form.method,
    mode: form.mode,
    permission: form.permission,
    input_spec: { fields: form.fields, required: form.required },
  })
  if (Object.keys(errors).length) {
    createErrors.value = errors
    createError.value = { status: 0, code: 'LOCAL_VALIDATION', message: firstError(errors) }
    return
  }
  createBusy.value = true
  try {
    const res = await createAiTool(body)
    ElMessage.success(`工具已登记（ID：${shortId(res.data.tool_id ?? res.data.id)}），初始为未启用状态，需经 045 显式启用`)
    createOpen.value = false
    form.code = ''
    await reloadTools()
  } catch (e) {
    // 保留全部已填字段与 input_spec（尤其 12_033_CONSTRAINT / 12_033_REFERENCE 失败时）
    createError.value = e
  } finally {
    createBusy.value = false
  }
}

// ---------------- 074 参数范围只读查看 ----------------
const detailOpen = ref(false)
const detailLoading = ref(false)
const detailError = ref<unknown | null>(null)
const detailRow = ref<AiRow | null>(null)
const detailSpec = computed(() => (detailRow.value ? parseToolSpecFields(detailRow.value.input_spec) : { fields: [], required: [] }))

async function openDetail(row: AiRow) {
  detailOpen.value = true
  detailLoading.value = true
  detailError.value = null
  detailRow.value = null
  try {
    detailRow.value = (await getAiTool(String(row.id))).row
  } catch (e) {
    detailError.value = e
  } finally {
    detailLoading.value = false
  }
}

// ---------------- 045/046 启停 ----------------
const reasonDlg = reactive({
  open: false, title: '', impact: '', label: '确认执行', busy: false, error: null as unknown | null,
  run: null as null | ((reason: string) => Promise<unknown>),
})
const listActionError = ref<unknown | null>(null)

function toggleTool(row: AiRow) {
  const enabling = row.enabled !== true
  if (enabling && isHardForbiddenTool(row)) {
    listActionError.value = { status: 422, code: '12_007_TOOL_FORBIDDEN', message: '硬禁工具禁止启用。' }
    return
  }
  listActionError.value = null
  reasonDlg.title = `${enabling ? '启用工具' : '停用工具'}（API-12-${enabling ? '045' : '046'}）`
  reasonDlg.impact = `工具 ${row.code}（${row.mode} · ${row.method}）当前为「${stateLabel('booleanActive', row.enabled)}」。提交将校验 If-Match（row_version=${row.row_version}）。`
  reasonDlg.run = (reason) => (enabling ? enableAiTool(String(row.id), reason, Number(row.row_version)) : disableAiTool(String(row.id), reason, Number(row.row_version)))
  reasonDlg.error = null
  reasonDlg.open = true
}

async function confirmReason(reason: string) {
  if (!reasonDlg.run) return
  reasonDlg.busy = true
  reasonDlg.error = null
  try {
    await reasonDlg.run(reason)
    reasonDlg.open = false
    ElMessage.success('工具状态已更新')
    await reloadTools()
  } catch (e) {
    reasonDlg.error = e
  } finally {
    reasonDlg.busy = false
  }
}

// ---------------- 057/075 绑定范围只读查询 ----------------
const scopeDrawer = ref(false)
const scopeTool = ref<AiRow | null>(null)
const scopeVersionFilter = ref('')
const scopes = useAiCursorList(async (q) => listAiToolScopes(q))
const filteredScopes = computed(() => scopes.items.value.filter((s) => {
  if (scopeTool.value && String(s.tool_id) !== String(scopeTool.value.id)) return false
  if (scopeVersionFilter.value.trim() && String(s.version_id) !== scopeVersionFilter.value.trim()) return false
  return true
}))

function openScopeDrawer(row: AiRow) {
  scopeTool.value = row
  scopeVersionFilter.value = ''
  scopeDrawer.value = true
  void scopes.loadFirst({ limit: 100 })
}

const scopeDetailOpen = ref(false)
const scopeDetailRow = ref<AiRow | null>(null)
const scopeDetailError = ref<unknown | null>(null)
async function openScopeDetail(row: AiRow) {
  scopeDetailOpen.value = true
  scopeDetailRow.value = null
  scopeDetailError.value = null
  try {
    scopeDetailRow.value = (await getAiToolScope(String(row.id))).row
  } catch (e) {
    scopeDetailError.value = e
  }
}

const can057 = computed(() => can('api.12.057'))

onMounted(() => {
  void reloadTools()
})
</script>

<template>
  <div class="page-container ai-tools-page" data-test="ui-12-03-page">
    <h1 style="margin: 0; font-size: 24px">工具版本与权限</h1>
    <p style="margin: 6px 0 0; font-size: 13px; color: var(--el-text-color-secondary)">
      <el-tag size="small" effect="plain">UI-12-03</el-tag>
      API-12-033 / 045 / 046 / 056 / 057 / 074 / 075 · 权限点 api.12.033、api.12.045/046、api.12.056/057/074/075
    </p>

    <el-alert type="info" :closable="false" show-icon style="margin-top: 12px" data-test="tool-forbidden-banner">
      <template #title>硬禁动作全链路禁用：界面禁用 + 服务端权威拦截（双保险）</template>
      <div>
        审批决定（approve/grant）、角色分配、转单改归属、合同/报价金额修改、收付款退款、核销冲账、提成发放、关单、删除凭证等动作属于系统硬禁。
        在版本工具绑定（UI-12-02）和操作预览（UI-12-08）中硬禁或未启用工具一律不可选；工具登记（033）若提交硬禁权限/方法将收到 <code>422 12_033_CONSTRAINT</code>，未登记权限或方法将收到 <code>422 12_033_REFERENCE</code>，且输入均完整保留。
      </div>
    </el-alert>

    <div class="filter-bar" style="margin-top: 14px">
      <el-input v-model="filters.keyword" clearable placeholder="按编码 / 方法 / 权限点搜索" style="width: 260px" />
      <el-select v-model="filters.mode" clearable placeholder="工具模式" style="width: 180px">
        <el-option v-for="m in TOOL_MODES" :key="m.value" :label="m.label" :value="m.value" />
      </el-select>
      <el-select v-model="filters.enabled" clearable placeholder="启用状态" style="width: 140px">
        <el-option label="已启用" value="true" />
        <el-option label="未启用" value="false" />
      </el-select>
      <el-button type="primary" plain data-test="tool-refresh-btn" @click="reloadTools">刷新列表（056）</el-button>
      <div style="flex: 1" />
      <el-button v-if="can('api.12.033')" type="primary" data-test="tool-create-open" @click="openCreate">登记工具（033）</el-button>
    </div>
    <p class="sub-text" style="margin: 0 0 10px">注：ai_tool 的启用列为 enabled（非 state），服务端 056 未将 enabled 列入过滤参数，筛选在当前已授权分页内执行。</p>

    <AiErrorAlert :error="listActionError" @close="listActionError = null" />
    <AiErrorAlert :error="tools.error.value" @refresh="reloadTools" @reset-cursor="reloadTools" @close="tools.error.value = null" />

    <el-table v-loading="tools.loading.value" :data="filteredTools" border stripe data-test="tool-table">
      <el-table-column prop="code" label="工具编码" min-width="150" />
      <el-table-column prop="method" label="调用方法 method" min-width="210">
        <template #default="{ row }"><span class="mono">{{ row.method }}</span></template>
      </el-table-column>
      <el-table-column label="模式" width="135">
        <template #default="{ row }">
          <el-tag size="small" effect="plain">{{ stateLabel('mode', row.mode) }}</el-tag>
        </template>
      </el-table-column>
      <el-table-column prop="permission" label="权限动作 permission" min-width="140">
        <template #default="{ row }"><span class="mono">{{ row.permission }}</span></template>
      </el-table-column>
      <el-table-column label="入参规范" width="130">
        <template #default="{ row }">{{ parseToolSpecFields(row.input_spec).fields.length }} 字段 / 必填 {{ parseToolSpecFields(row.input_spec).required.length }}</template>
      </el-table-column>
      <el-table-column label="状态" width="95">
        <template #default="{ row }">
          <el-tag size="small" :type="row.enabled ? 'success' : 'info'">{{ stateLabel('booleanActive', row.enabled) }}</el-tag>
        </template>
      </el-table-column>
      <el-table-column label="操作" width="275" fixed="right">
        <template #default="{ row }">
          <el-button v-if="can('api.12.074')" size="small" link type="primary" data-test="tool-detail-btn" @click="openDetail(row)">参数范围(074)</el-button>
          <el-button v-if="can057" size="small" link data-test="tool-scope-btn" @click="openScopeDrawer(row)">绑定范围(057)</el-button>
          <el-button
            v-if="row.enabled ? can('api.12.046') : can('api.12.045') && !isHardForbiddenTool(row)"
            size="small"
            link
            :type="row.enabled ? 'warning' : 'success'"
            :data-test="row.enabled ? 'tool-disable-btn' : 'tool-enable-btn'"
            @click="toggleTool(row)"
          >
            {{ row.enabled ? '停用(046)' : '启用(045)' }}
          </el-button>
        </template>
      </el-table-column>
    </el-table>
    <el-empty v-if="!tools.loading.value && !filteredTools.length" :image-size="64" description="当前条件下暂无工具定义" />
    <div style="display: flex; justify-content: flex-end; gap: 8px; margin-top: 10px">
      <el-button size="small" :disabled="!tools.canPrev.value || tools.loading.value" @click="tools.loadPrev">上一页</el-button>
      <el-button size="small" :disabled="!tools.hasMore.value || tools.loading.value" @click="tools.loadNext">下一页</el-button>
    </div>

    <!-- 033 工具登记 -->
    <el-dialog v-model="createOpen" title="登记受控工具（API-12-033）" width="780px" :close-on-click-modal="false" data-test="tool-create-dialog">
      <AiErrorAlert :error="createError" @close="createError = null" />
      <el-form label-position="top" @submit.prevent>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="工具编码 code（小写字母开头、snake_case，≤80）" :error="createErrors.code" required>
            <el-input v-model="form.code" placeholder="例如 crm_opp_note_writer" data-test="tool-form-code" />
          </el-form-item>
          <el-form-item label="工具模式 mode（mode 长度须 ≤16）" :error="createErrors.mode" required>
            <el-select v-model="form.mode" data-test="tool-form-mode">
              <el-option v-for="m in TOOL_MODES" :key="m.value" :label="`${m.label} — ${m.desc}`" :value="m.value" />
            </el-select>
          </el-form-item>
        </div>
        <el-form-item label="调用方法 method（下拉含 19 项受控方法；硬禁示例方法在列表中禁用）" :error="createErrors.method" required>
          <el-select v-model="form.method" filterable allow-create default-first-option placeholder="选择受控方法或输入方法字符串" style="width: 100%" data-test="tool-form-method">
            <el-option-group label="已注册受控方法（19 项）">
              <el-option v-for="m in REGISTERED_TOOL_METHODS" :key="m" :label="m" :value="m" />
            </el-option-group>
            <el-option-group label="硬禁动作方法（系统禁用，不可选择）">
              <el-option v-for="m in HARD_FORBIDDEN_SAMPLE_METHODS" :key="m" :label="`${m}（硬禁 · 禁止登记）`" :value="m" disabled />
            </el-option-group>
          </el-select>
          <p v-if="methodHardForbiddenHint" class="warn-line" data-test="method-warn-hint">{{ methodHardForbiddenHint }}</p>
        </el-form-item>
        <el-form-item label="权限动作 permission（须为权限目录已登记的 api.xxx.xxx）" :error="createErrors.permission" required>
          <el-select v-model="form.permission" filterable allow-create default-first-option style="width: 100%" data-test="tool-form-permission">
            <el-option label="api.12.003（版本创建）" value="api.12.003" />
            <el-option label="api.12.024（员工发消息）" value="api.12.024" />
            <el-option label="api.12.087（上下文会话）" value="api.12.087" />
          </el-select>
          <p v-if="permissionHardForbiddenHint" class="warn-line" data-test="permission-hard-hint">{{ permissionHardForbiddenHint }}</p>
        </el-form-item>

        <el-form-item label="输入参数规范 input_spec（fields + required）" :error="createErrors.input_spec" required>
          <div style="width: 100%" data-test="tool-input-spec-editor">
            <div v-for="(f, idx) in form.fields" :key="idx" class="spec-row">
              <el-input v-model="f.name" placeholder="字段名" style="width: 180px" class="mono" />
              <el-select v-model="f.type" style="width: 145px">
                <el-option v-for="t in TOOL_SPEC_FIELD_TYPES" :key="t.value" :label="t.label" :value="t.value" />
              </el-select>
              <el-input v-model="f.description" placeholder="字段说明（选填）" style="flex: 1; min-width: 140px" />
              <el-button size="small" type="danger" text :disabled="form.fields.length <= 1" @click="removeSpecField(idx)">移除</el-button>
            </div>
            <el-button size="small" plain @click="addSpecField">+ 添加字段</el-button>
            <div style="margin-top: 10px">
              <span class="sub-text" style="margin-right: 8px">必填字段 required：</span>
              <el-checkbox-group v-model="form.required">
                <el-checkbox v-for="f in form.fields" :key="f.name" :value="f.name">{{ f.name }}</el-checkbox>
              </el-checkbox-group>
            </div>
          </div>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="createBusy" @click="createOpen = false">取消（不提交）</el-button>
        <el-button type="primary" :loading="createBusy" data-test="tool-form-submit" @click="submitTool">提交工具登记</el-button>
      </template>
    </el-dialog>

    <!-- 074 参数范围只读详情 -->
    <el-dialog v-model="detailOpen" title="工具参数范围（只读）· API-12-074" width="740px">
      <AiErrorAlert :error="detailError" @close="detailError = null" />
      <div v-loading="detailLoading">
        <template v-if="detailRow">
          <el-descriptions :column="2" border size="small" style="margin-bottom: 12px">
            <el-descriptions-item label="工具编码">{{ detailRow.code }}</el-descriptions-item>
            <el-descriptions-item label="状态">{{ stateLabel('booleanActive', detailRow.enabled) }}</el-descriptions-item>
            <el-descriptions-item label="调用方法"><span class="mono">{{ detailRow.method }}</span></el-descriptions-item>
            <el-descriptions-item label="模式">{{ stateLabel('mode', detailRow.mode) }}</el-descriptions-item>
            <el-descriptions-item label="权限动作" :span="2"><span class="mono">{{ detailRow.permission }}</span></el-descriptions-item>
          </el-descriptions>
          <h4 style="margin: 0 0 8px">input_spec.fields 参数定义</h4>
          <el-table :data="detailSpec.fields" size="small" border>
            <el-table-column prop="name" label="字段名" min-width="150" />
            <el-table-column prop="type" label="类型" width="110" />
            <el-table-column label="必填" width="90">
              <template #default="{ row }">
                <el-tag size="small" :type="detailSpec.required.includes(row.name) ? 'danger' : 'info'" effect="plain">{{ detailSpec.required.includes(row.name) ? '必填' : '可选' }}</el-tag>
              </template>
            </el-table-column>
            <el-table-column prop="description" label="说明" min-width="180">
              <template #default="{ row }">{{ row.description || '—' }}</template>
            </el-table-column>
          </el-table>
          <pre class="mono spec-json">{{ JSON.stringify(detailRow.input_spec, null, 2) }}</pre>
        </template>
      </div>
    </el-dialog>

    <!-- 057 绑定范围抽屉 -->
    <el-drawer v-model="scopeDrawer" :title="`工具版本绑定范围（057）· ${scopeTool?.code || ''}`" size="720px">
      <div class="filter-bar">
        <el-input v-model="scopeVersionFilter" clearable placeholder="按 version_id 筛选（页内）" class="mono" style="width: 300px" />
        <el-button size="small" @click="scopes.loadFirst({ limit: 100 })">刷新（057）</el-button>
      </div>
      <AiErrorAlert :error="scopes.error.value" @close="scopes.error.value = null" />
      <el-table v-loading="scopes.loading.value" :data="filteredScopes" size="small" border>
        <el-table-column label="version_id" min-width="150">
          <template #default="{ row }"><span class="mono">{{ shortId(row.version_id) }}</span></template>
        </el-table-column>
        <el-table-column label="scope 范围" min-width="170">
          <template #default="{ row }"><span class="mono sub-text">{{ JSON.stringify(row.scope ?? {}) }}</span></template>
        </el-table-column>
        <el-table-column label="max_items" width="100" prop="max_items" />
        <el-table-column label="操作" width="100">
          <template #default="{ row }">
            <el-button v-if="can('api.12.075')" size="small" link type="primary" @click="openScopeDetail(row)">详情(075)</el-button>
          </template>
        </el-table-column>
      </el-table>
      <el-empty v-if="!scopes.loading.value && !filteredScopes.length" :image-size="56" description="该工具暂未绑定到任何版本（可在 UI-12-02 新建版本时绑定已启用工具）" />
    </el-drawer>

    <el-dialog v-model="scopeDetailOpen" title="工具绑定范围详情（API-12-075）" width="600px">
      <AiErrorAlert :error="scopeDetailError" @close="scopeDetailError = null" />
      <el-descriptions v-if="scopeDetailRow" :column="1" border size="small">
        <el-descriptions-item v-for="(v, k) in scopeDetailRow" :key="String(k)" :label="String(k)"><span class="mono ai-wrap">{{ typeof v === 'object' && v !== null ? JSON.stringify(v) : String(v ?? '—') }}</span></el-descriptions-item>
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
.filter-bar {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  margin-bottom: 8px;
}
.sub-text {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.warn-line {
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--el-color-warning-dark-2);
  line-height: 1.5;
}
.spec-row {
  display: flex;
  gap: 8px;
  align-items: center;
  margin-bottom: 6px;
  flex-wrap: wrap;
}
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}
.spec-json {
  margin-top: 10px;
  background: var(--el-fill-color-light);
  padding: 10px;
  border-radius: 6px;
  font-size: 12px;
  overflow: auto;
}
.ai-wrap {
  word-break: break-all;
}
</style>
