<script setup lang="ts">
// UI-05-10 工单分类模板：左分类表、右模板预览与新建；启用前须预览客户填写项确认，停用不抹除旧工单
import { computed, onMounted, reactive, ref } from 'vue'
import type { Row } from '@/lib/b2Types'
import PageHeader from '@/components/PageHeader.vue'
import TicketFeedback from '@/components/ticket/TicketFeedback.vue'
import { createTicketContext, provideTicketContext } from '@/composables/ticketContext'
import { useTicketLookups } from '@/composables/ticketLookups'
import { listSvc, getSvc, getSvcDetails, createSvcDef, postDefTransition } from '@/lib/apiTicket'
import { formatBeijing, validateCategoryCreateInput, validateActionReasonInput } from '@/lib/ticketLogic'

const ctx = provideTicketContext(createTicketContext())
const lookups = useTicketLookups()

const activeFilter = ref<'' | 'true' | 'false'>('')
const complaintFilter = ref('')
const groupFilter = ref('')
const loading = ref(false)
const items = ref<Row[]>([])
const selected = ref<Row | null>(null)

const form = reactive({
  code: '',
  name: '',
  group_id: '',
  complaint: false,
  fields: '现象\n影响范围\n复现步骤',
  required: '现象\n影响范围',
})
const formErrors = ref<string[]>([])
const createPreviewConfirmed = ref(false)

const previewFields = computed(() =>
  form.fields.split(/[\n,，]+/).map((s) => s.trim()).filter(Boolean),
)
const previewRequired = computed(() =>
  form.required.split(/[\n,，]+/).map((s) => s.trim()).filter(Boolean),
)

const toggleDialog = ref(false)
const toggleMode = ref<'enable' | 'disable'>('disable')
const toggleReason = ref('')
const togglePreviewChecked = ref(false)
const toggleErrors = ref<string[]>([])

async function loadList() {
  loading.value = true
  const filters: Record<string, unknown> = {}
  if (activeFilter.value !== '') filters.active = activeFilter.value === 'true'
  if (complaintFilter.value !== '') filters.complaint = complaintFilter.value === 'true'
  if (groupFilter.value) filters.group_id = groupFilter.value
  await ctx.guardedLoad('svc-category', async () => {
    const page = await listSvc('svc-category', filters, null, 50)
    let byId: Record<string, Row> = {}
    if (ctx.canRead('API-05-062')) { byId = (await getSvcDetails('svc-category', page.items.map((r) => String(r.id)), 4)).byId }
    items.value = page.items.map((r) => ({ ...r, ...(byId[String(r.id)] || {}) }))
    if (selected.value) {
      const found = items.value.find((r) => r.id === selected.value!.id)
      selected.value = found || null
    }
  })
  loading.value = false
}

function selectRow(row: Row) {
  selected.value = row
}

async function submitCreate() {
  const v = validateCategoryCreateInput(form)
  formErrors.value = v.errors
  if (!createPreviewConfirmed.value) formErrors.value.push('新建前请确认已预览右侧客户填写项')
  if (formErrors.value.length) return
  await ctx.runWrite({
    ruleId: 'ticket.categoryCreate',
    label: '新建工单分类',
    row: null,
    send: () => createSvcDef('svc-category', v.body),
    onSuccess: async () => {
      form.code = ''
      form.name = ''
      createPreviewConfirmed.value = false
      await loadList()
    },
  })
}

function openToggle(row: Row, mode: 'enable' | 'disable') {
  selected.value = row
  toggleMode.value = mode
  toggleReason.value = mode === 'disable' ? '分类调整停用，保留历史工单' : '分类模板核对完毕，启用开放'
  togglePreviewChecked.value = false
  toggleErrors.value = []
  toggleDialog.value = true
}

async function submitToggle() {
  if (!selected.value) return
  const v = validateActionReasonInput(toggleReason.value)
  toggleErrors.value = v.errors
  if (toggleMode.value === 'enable' && !togglePreviewChecked.value) {
    toggleErrors.value.push('启用前须勾选「已预览并确认客户填写项与分类信息」')
  }
  if (toggleErrors.value.length) return
  const code = toggleMode.value === 'disable' ? 'sm0503-1-a01' : 'sm0503-1-a02'
  await ctx.runWrite({
    ruleId: toggleMode.value === 'disable' ? 'ticket.categoryDisable' : 'ticket.categoryEnable',
    label: toggleMode.value === 'disable' ? '停用分类' : '启用分类',
    row: selected.value,
    localCompare: { active: Boolean(selected.value.active) },
    labels: { active: '启用状态' },
    refetch: async () => {
      const fresh = await getSvc('svc-category', String(selected.value!.id))
      selected.value = { ...selected.value, ...fresh }
      return selected.value
    },
    send: (version) => postDefTransition('svc-category', String(selected.value!.id), code, { reason: v.body.reason as string }, version),
    onSuccess: async () => {
      toggleDialog.value = false
      await loadList()
    },
  })
}

onMounted(async () => {
  void lookups.loadAll()
  await loadList()
})
</script>

<template>
  <div class="page-wrap" data-test="ticket-templates-page" data-ui-code="UI-05-10">
    <PageHeader
      title="工单分类模板"
      ui-code="UI-05-10"
      description="分类表与模板预览左右分栏；预览客户填写项后启用，停用不抹除旧工单；投诉分类升级主管且不自动关闭"
      extra-meta="API-05-019/025/026/043/062"
    >
      <template #actions>
        <el-button :loading="loading" data-test="tpl-refresh-btn" @click="loadList">刷新分类</el-button>
      </template>
    </PageHeader>

    <TicketFeedback />

    <el-row :gutter="12">
      <el-col :xs="24" :lg="13">
        <el-card shadow="never" v-loading="loading">
          <div class="query-bar" style="display: flex; gap: 10px; flex-wrap: wrap; margin-bottom: 10px">
            <el-select v-model="activeFilter" placeholder="启用状态" clearable style="width: 130px" data-test="tpl-active-filter" @change="loadList">
              <el-option label="启用中" value="true" />
              <el-option label="已停用" value="false" />
            </el-select>
            <el-select v-model="complaintFilter" placeholder="是否投诉" clearable style="width: 120px" data-test="tpl-complaint-filter" @change="loadList">
              <el-option label="投诉类" value="true" />
              <el-option label="非投诉类" value="false" />
            </el-select>
            <el-select v-model="groupFilter" placeholder="默认服务组" clearable style="width: 170px" data-test="tpl-group-filter" @change="loadList">
              <el-option v-for="g in lookups.groups.value" :key="String(g.id)" :label="String(g.name)" :value="String(g.id)" />
            </el-select>
          </div>
          <el-table :data="items" size="small" highlight-current-row data-test="tpl-table" @row-click="selectRow">
            <el-table-column prop="code" label="编码" width="110" />
            <el-table-column prop="name" label="名称" min-width="130" />
            <el-table-column label="默认组" min-width="120">
              <template #default="{ row }">{{ lookups.groupLabel(row.group_id) }}</template>
            </el-table-column>
            <el-table-column label="投诉" width="70">
              <template #default="{ row }">
                <el-tag v-if="row.complaint" size="small" type="danger">投诉</el-tag>
                <span v-else class="muted">—</span>
              </template>
            </el-table-column>
            <el-table-column label="状态" width="80">
              <template #default="{ row }">
                <el-tag size="small" :type="row.active ? 'success' : 'info'" :data-test="`tpl-active-tag-${row.code}`">{{ row.active ? '启用' : '停用' }}</el-tag>
              </template>
            </el-table-column>
            <el-table-column label="操作" width="100" fixed="right">
              <template #default="{ row }">
                <el-button
                  v-if="row.active && ctx.canDo('ticket.categoryDisable')"
                  size="small"
                  type="danger"
                  plain
                  :data-test="`tpl-disable-${row.code}`"
                  @click.stop="openToggle(row, 'disable')"
                >停用</el-button>
                <el-button
                  v-if="!row.active && ctx.canDo('ticket.categoryEnable')"
                  size="small"
                  type="success"
                  :data-test="`tpl-enable-${row.code}`"
                  @click.stop="openToggle(row, 'enable')"
                >启用</el-button>
              </template>
            </el-table-column>
          </el-table>
          <p v-if="!items.length && !loading" class="muted" data-test="tpl-empty">暂无符合条件的工单分类。</p>
          <el-alert v-if="ctx.resourceErrors['svc-category']" type="error" :closable="false" style="margin-top: 8px" :title="ctx.resourceErrors['svc-category'].title" />
        </el-card>
      </el-col>

      <el-col :xs="24" :lg="11">
        <el-card shadow="never" style="margin-bottom: 12px" data-test="tpl-create-card">
          <template #header><strong>新建分类与模板预览（API-05-019）</strong></template>
          <el-form label-position="top" size="small">
            <el-row :gutter="10">
              <el-col :span="12">
                <el-form-item label="分类编码 code" required>
                  <el-input v-model="form.code" placeholder="例如 BUG" data-test="tpl-form-code" />
                </el-form-item>
              </el-col>
              <el-col :span="12">
                <el-form-item label="分类名称 name" required>
                  <el-input v-model="form.name" placeholder="例如 软件故障" data-test="tpl-form-name" />
                </el-form-item>
              </el-col>
            </el-row>
            <el-form-item label="默认服务组 group_id（可选）">
              <el-select v-model="form.group_id" clearable style="width: 100%" data-test="tpl-form-group">
                <el-option v-for="g in lookups.groups.value" :key="String(g.id)" :label="String(g.name)" :value="String(g.id)" />
              </el-select>
            </el-form-item>
            <el-form-item label="投诉标志 complaint">
              <el-switch v-model="form.complaint" data-test="tpl-form-complaint" />
              <span class="muted" style="margin-left: 10px; font-size: 12px">投诉单立即升级主管，且不纳入自动关闭</span>
            </el-form-item>
            <el-form-item label="模板字段 fields（每行一个，客户填写项）" required>
              <el-input v-model="form.fields" type="textarea" :rows="3" data-test="tpl-form-fields" />
            </el-form-item>
            <el-form-item label="必填项 required（必须是 fields 子集）">
              <el-input v-model="form.required" type="textarea" :rows="2" data-test="tpl-form-required" />
            </el-form-item>
          </el-form>

          <div class="template-preview" data-test="tpl-preview-box">
            <div style="font-weight: 600; margin-bottom: 8px">客户填写项实时预览 · {{ form.name || '未命名分类' }}</div>
            <div v-for="f in previewFields" :key="f" style="margin-bottom: 8px; font-size: 13px">
              <span v-if="previewRequired.includes(f)" style="color: #f56c6c">* </span>{{ f }}
              <div style="height: 26px; border: 1px dashed #cfd8e3; border-radius: 4px; margin-top: 4px; background: #fafcff" />
            </div>
            <p v-if="!previewFields.length" class="muted" style="font-size: 12px">请至少填写一个模板字段以预览客户填写表单。</p>
          </div>

          <el-checkbox v-model="createPreviewConfirmed" style="margin-top: 10px" data-test="tpl-preview-checkbox">
            已预览上方客户填写项，确认字段与必填项合理
          </el-checkbox>

          <el-alert v-if="formErrors.length" type="error" :closable="false" style="margin: 10px 0" data-test="tpl-form-errors">
            <div v-for="(e, i) in formErrors" :key="i">· {{ e }}</div>
          </el-alert>

          <div style="margin-top: 10px">
            <el-button type="primary" :disabled="!ctx.canDo('ticket.categoryCreate')" :loading="ctx.busy.value" data-test="tpl-create-submit" @click="submitCreate">新建工单分类</el-button>
            <div v-if="!ctx.canDo('ticket.categoryCreate')" class="muted" style="font-size: 12px; margin-top: 6px">{{ ctx.decisionOf('ticket.categoryCreate').reason }}</div>
          </div>
        </el-card>

        <el-card v-if="selected" shadow="never" data-test="tpl-selected-card">
          <template #header><strong>所选分类详情（API-05-062）</strong></template>
          <el-descriptions :column="2" size="small" border>
            <el-descriptions-item label="编码">{{ selected.code }}</el-descriptions-item>
            <el-descriptions-item label="名称">{{ selected.name }}</el-descriptions-item>
            <el-descriptions-item label="状态">{{ selected.active ? '启用' : '停用' }}</el-descriptions-item>
            <el-descriptions-item label="投诉标志">{{ selected.complaint ? '是（投诉升级）' : '否' }}</el-descriptions-item>
            <el-descriptions-item label="更新时间" :span="2">{{ formatBeijing(selected.updated_at) }}</el-descriptions-item>
          </el-descriptions>
          <p class="muted" style="font-size: 12px">说明：详情接口返回分类基础元数据；模板字段结构在创建时以 template JSON 提交并由服务端校验保存。</p>
        </el-card>
      </el-col>
    </el-row>

    <el-dialog
      v-model="toggleDialog"
      :title="`${toggleMode === 'disable' ? '停用' : '启用'}分类 · ${selected?.name || ''}`"
      width="480px"
      append-to-body
      data-test="tpl-toggle-dialog"
    >
      <el-alert
        :type="toggleMode === 'disable' ? 'warning' : 'info'"
        :closable="false"
        show-icon
        style="margin-bottom: 10px"
        :title="toggleMode === 'disable' ? '停用后不再允许新工单选择该分类，历史工单与其状态轨迹不受影响。' : '启用后客户与受理台可选择该分类提交新工单。'"
      />
      <template v-if="toggleMode === 'enable'">
        <div class="template-preview" data-test="tpl-enable-preview">
          <strong>{{ selected?.code }} · {{ selected?.name }}</strong>
          <p style="font-size: 12px; margin: 6px 0">默认服务组：{{ lookups.groupLabel(selected?.group_id) }}；投诉标志：{{ selected?.complaint ? '是' : '否' }}。</p>
        </div>
        <el-checkbox v-model="togglePreviewChecked" style="margin: 10px 0" data-test="tpl-enable-preview-check">
          已预览并确认客户填写项与分类基础信息无误
        </el-checkbox>
      </template>
      <el-form label-position="top">
        <el-form-item label="启停原因 reason" required>
          <el-input v-model="toggleReason" type="textarea" :rows="2" maxlength="500" data-test="tpl-toggle-reason" />
        </el-form-item>
      </el-form>
      <el-alert v-if="toggleErrors.length" type="error" :closable="false" style="margin-bottom: 10px" data-test="tpl-toggle-errors">
        <div v-for="(e, i) in toggleErrors" :key="i">· {{ e }}</div>
      </el-alert>
      <template #footer>
        <el-button @click="toggleDialog = false">取消</el-button>
        <el-button type="primary" :loading="ctx.busy.value" data-test="tpl-toggle-confirm" @click="submitToggle">确认{{ toggleMode === 'disable' ? '停用' : '启用' }}</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<style scoped>
.template-preview {
  background: #f8fafc;
  border: 1px solid #e4e7ed;
  border-radius: 6px;
  padding: 10px 12px;
}
</style>
