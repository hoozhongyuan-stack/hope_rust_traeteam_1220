<script setup lang="ts">
// UI-05-09 团队与排班：服务组树/列表（新建、修改名称与组长 PATCH、停用/恢复交接检查）、
// 右周历/班次列表与新建排班（时间异常禁存、容量/技能/备班、按组检查值守覆盖）
import { computed, onMounted, reactive, ref } from 'vue'
import type { Row } from '@/lib/b2Types'
import PageHeader from '@/components/PageHeader.vue'
import TicketFeedback from '@/components/ticket/TicketFeedback.vue'
import { createTicketContext, provideTicketContext } from '@/composables/ticketContext'
import { useTicketLookups } from '@/composables/ticketLookups'
import { listSvc, getSvc, getSvcDetails, createSvcDef, patchSvcGroup, postDefTransition } from '@/lib/apiTicket'
import {
  formatBeijing,
  nowBeijingLocalInput,
  validateGroupCreateInput,
  validateGroupPatchInput,
  validateShiftCreateInput,
  validateActionReasonInput,
} from '@/lib/ticketLogic'
import { useSessionStore } from '@/stores/session'

const session = useSessionStore()
const ctx = provideTicketContext(createTicketContext())
const lookups = useTicketLookups()

const activeFilter = ref<'' | 'true' | 'false'>('true')
const loading = ref(false)
const groups = ref<Row[]>([])
const selectedGroup = ref<Row | null>(null)

const createGroupVisible = ref(false)
const createGroupForm = reactive({ code: '', name: '', dept_id: '', lead_id: '', calendar_id: '' })
const createGroupErrors = ref<string[]>([])

const editForm = reactive({ name: '', lead_id: '' })
const editErrors = ref<string[]>([])

const toggleVisible = ref(false)
const toggleReason = ref('')
const toggleErrors = ref<string[]>([])

const shifts = ref<Row[]>([])
const shiftsLoading = ref(false)
const shiftForm = reactive({ employee_id: '', starts_at: '', ends_at: '', capacity: 5, backup: false, skills: '远程支持' })
const shiftErrors = ref<string[]>([])

const coverage = computed(() => {
  if (!selectedGroup.value) return null
  const now = Date.now()
  const covering = shifts.value.filter((s) => {
    const st = s.starts_at ? new Date(String(s.starts_at)).getTime() : NaN
    const en = s.ends_at ? new Date(String(s.ends_at)).getTime() : NaN
    return Number.isFinite(st) && Number.isFinite(en) && st <= now && en > now
  })
  return { nowText: formatBeijing(new Date(now)), count: covering.length, backupCount: covering.filter((s) => Boolean(s.backup)).length }
})

async function loadGroups(keepSelection = false) {
  loading.value = true
  const filters: Record<string, unknown> = {}
  if (activeFilter.value !== '') filters.active = activeFilter.value === 'true'
  await ctx.guardedLoad('svc-group', async () => {
    const page = await listSvc('svc-group', filters, null, 50)
    let byId: Record<string, Row> = {}
    if (ctx.canRead('API-05-060')) { byId = (await getSvcDetails('svc-group', page.items.map((r) => String(r.id)), 4)).byId }
    groups.value = page.items.map((r) => ({ ...r, ...(byId[String(r.id)] || {}) }))
    if (!keepSelection) {
      if (groups.value.length) selectGroup(groups.value[0])
      else {
        selectedGroup.value = null
        shifts.value = []
      }
    }
  })
  loading.value = false
}

async function selectGroup(row: Row) {
  try {
    selectedGroup.value = ctx.canRead('API-05-060') ? await getSvc('svc-group', String(row.id)) : { ...row }
  } catch {
    selectedGroup.value = { ...row }
  }
  editForm.name = String(selectedGroup.value.name || '')
  editForm.lead_id = String(selectedGroup.value.lead_id || '')
  editErrors.value = []
  await loadShifts()
}

async function loadShifts() {
  shifts.value = []
  if (!selectedGroup.value || !ctx.canRead('API-05-042')) return
  shiftsLoading.value = true
  try {
    const page = await listSvc('svc-shift', { group_id: String(selectedGroup.value.id), limit: 50 })
    let byId: Record<string, Row> = {}
    if (ctx.canRead('API-05-061')) { byId = (await getSvcDetails('svc-shift', page.items.map((r) => String(r.id)), 4)).byId }
    shifts.value = page.items.map((r) => ({ ...r, ...(byId[String(r.id)] || {}) }))
  } finally {
    shiftsLoading.value = false
  }
}

function openCreateGroup() {
  createGroupForm.code = `G-${Date.now().toString(36).slice(-5).toUpperCase()}`
  createGroupForm.name = ''
  createGroupForm.dept_id = session.me?.primary_dept_id || String(groups.value[0]?.dept_id || '')
  createGroupForm.lead_id = session.me?.employee_id || ''
  const std = lookups.calendars.value.find((c) => c.code === 'svc-standard') || lookups.calendars.value[0]
  createGroupForm.calendar_id = std ? String(std.id) : String(selectedGroup.value?.calendar_id || '')
  createGroupErrors.value = []
  createGroupVisible.value = true
}

async function submitCreateGroup() {
  const v = validateGroupCreateInput(createGroupForm)
  createGroupErrors.value = v.errors
  if (!v.ok) return
  await ctx.runWrite({
    ruleId: 'ticket.groupCreate',
    label: '新建服务组',
    row: null,
    send: () => createSvcDef('svc-group', v.body),
    onSuccess: async () => {
      createGroupVisible.value = false
      await loadGroups(true)
    },
  })
}

async function submitEditGroup() {
  if (!selectedGroup.value) return
  const v = validateGroupPatchInput({ name: editForm.name, lead_id: editForm.lead_id })
  editErrors.value = v.errors
  if (!v.ok) return
  await ctx.runWrite({
    ruleId: 'ticket.groupUpdate',
    label: '修改服务组基础资料',
    row: selectedGroup.value,
    localCompare: { name: v.body.name, lead_id: v.body.lead_id },
    labels: { name: '服务组名称', lead_id: '组长' },
    refetch: async () => {
      const fresh = await getSvc('svc-group', String(selectedGroup.value!.id))
      selectedGroup.value = fresh
      return fresh
    },
    send: (version) => patchSvcGroup(String(selectedGroup.value!.id), v.body, version),
    onSuccess: async () => {
      const gid = String(selectedGroup.value!.id)
      await loadGroups(true)
      // PATCH 后服务端递增 row_version，须重取选中组避免紧接着启停操作误报 412
      await selectGroup({ id: gid })
    },
  })
}

function openToggle() {
  if (!selectedGroup.value) return
  toggleReason.value = selectedGroup.value.active ? '服务组调整，停用前先交接在办工单' : '排班已就绪，恢复服务组接单'
  toggleErrors.value = []
  toggleVisible.value = true
}

async function submitToggle() {
  if (!selectedGroup.value) return
  const v = validateActionReasonInput(toggleReason.value)
  toggleErrors.value = v.errors
  if (!v.ok) return
  const isActive = Boolean(selectedGroup.value.active)
  await ctx.runWrite({
    ruleId: isActive ? 'ticket.groupDisable' : 'ticket.groupEnable',
    label: isActive ? '停用服务组' : '恢复服务组',
    row: selectedGroup.value,
    localCompare: { active: isActive },
    labels: { active: '启用状态' },
    refetch: async () => {
      const fresh = await getSvc('svc-group', String(selectedGroup.value!.id))
      selectedGroup.value = fresh
      return fresh
    },
    send: (version) =>
      postDefTransition('svc-group', String(selectedGroup.value!.id), isActive ? 'sm0501-1-a01' : 'sm0501-1-a02', { reason: v.body.reason as string }, version),
    onSuccess: async () => {
      toggleVisible.value = false
      const gid = String(selectedGroup.value!.id)
      await loadGroups(true)
      // 启停后同步刷新选中组 active 与 row_version，保证恢复按钮立即可用
      await selectGroup({ id: gid })
    },
  })
}

async function submitShift() {
  if (!selectedGroup.value) return
  const v = validateShiftCreateInput({
    ...shiftForm,
    group_id: String(selectedGroup.value.id),
  })
  shiftErrors.value = v.errors
  if (!v.ok) return
  await ctx.runWrite({
    ruleId: 'ticket.shiftCreate',
    label: '新建服务组排班',
    row: null,
    send: () => createSvcDef('svc-shift', v.body),
    onSuccess: async () => {
      shiftForm.skills = ''
      await loadShifts()
    },
  })
}

onMounted(async () => {
  void lookups.loadAll()
  await loadGroups()
})
</script>

<template>
  <div class="page-wrap" data-test="ticket-roster-page" data-ui-code="UI-05-09">
    <PageHeader
      title="团队与排班"
      ui-code="UI-05-09"
      description="左服务组、右排班与值守覆盖；修改服务组带 If-Match row_version，班次时间异常禁止保存，停组先交接在办工单"
      extra-meta="API-05-018/020/022/023/024/041/042"
    >
      <template #actions>
        <el-button @click="loadGroups(true)">刷新</el-button>
        <el-button v-if="ctx.canDo('ticket.groupCreate')" type="primary" data-test="roster-open-create-group" @click="openCreateGroup">新建服务组</el-button>
      </template>
    </PageHeader>

    <TicketFeedback />

    <el-row :gutter="12">
      <el-col :xs="24" :lg="9">
        <el-card shadow="never" v-loading="loading">
          <template #header>
            <div style="display: flex; justify-content: space-between; align-items: center; gap: 8px">
              <strong>服务组列表</strong>
              <el-select v-model="activeFilter" size="small" style="width: 120px" data-test="roster-active-filter" @change="loadGroups()">
                <el-option label="启用中" value="true" />
                <el-option label="已停用" value="false" />
                <el-option label="全部" value="" />
              </el-select>
            </div>
          </template>
          <el-table :data="groups" size="small" highlight-current-row data-test="roster-group-table" @row-click="selectGroup">
            <el-table-column prop="code" label="编码" width="90" />
            <el-table-column prop="name" label="名称" min-width="120" />
            <el-table-column label="状态" width="80">
              <template #default="{ row }">
                <el-tag size="small" :type="row.active ? 'success' : 'info'">{{ row.active ? '启用' : '停用' }}</el-tag>
              </template>
            </el-table-column>
          </el-table>
          <p v-if="!groups.length && !loading" class="muted" data-test="roster-group-empty">暂无服务组记录。</p>
          <el-alert v-if="ctx.resourceErrors['svc-group']" type="error" :closable="false" style="margin-top: 8px" :title="ctx.resourceErrors['svc-group'].title" />
        </el-card>
      </el-col>

      <el-col :xs="24" :lg="15">
        <template v-if="selectedGroup">
          <el-card shadow="never" style="margin-bottom: 12px" data-test="roster-group-detail">
            <template #header>
              <div style="display: flex; justify-content: space-between; align-items: center">
                <strong>{{ selectedGroup.name }}（{{ selectedGroup.code }}）</strong>
                <div style="display: flex; gap: 8px">
                  <el-button
                    v-if="selectedGroup.active && ctx.canDo('ticket.groupDisable')"
                    size="small"
                    type="danger"
                    plain
                    data-test="roster-disable-group"
                    @click="openToggle"
                  >停用服务组</el-button>
                  <el-button
                    v-if="!selectedGroup.active && ctx.canDo('ticket.groupEnable')"
                    size="small"
                    type="success"
                    data-test="roster-enable-group"
                    @click="openToggle"
                  >恢复服务组</el-button>
                </div>
              </div>
            </template>
            <el-row :gutter="12">
              <el-col :xs="24" :md="13">
                <el-form label-width="90px" size="small">
                  <el-form-item label="组长 lead_id">
                    <el-select v-if="lookups.employees.value.length" v-model="editForm.lead_id" filterable style="width: 100%" data-test="group-lead-select">
                      <el-option v-for="e in lookups.employees.value" :key="String(e.id)" :label="`${e.name}（${e.staff_no}）`" :value="String(e.id)" />
                    </el-select>
                    <el-input v-else v-model="editForm.lead_id" data-test="group-lead-input" />
                  </el-form-item>
                  <el-form-item label="名称 name">
                    <el-input v-model="editForm.name" maxlength="100" data-test="group-name-input" />
                  </el-form-item>
                </el-form>
                <el-alert v-if="editErrors.length" type="error" :closable="false" style="margin-bottom: 8px" data-test="group-edit-errors">
                  <div v-for="(e, i) in editErrors" :key="i">· {{ e }}</div>
                </el-alert>
                <el-button type="primary" size="small" :disabled="!ctx.canDo('ticket.groupUpdate')" :loading="ctx.busy.value" data-test="group-patch-submit" @click="submitEditGroup">
                  保存服务组资料（If-Match v{{ selectedGroup.row_version }}）
                </el-button>
                <div v-if="!ctx.canDo('ticket.groupUpdate')" class="muted" style="font-size: 12px; margin-top: 4px">{{ ctx.decisionOf('ticket.groupUpdate').reason }}</div>
              </el-col>
              <el-col :xs="24" :md="11">
                <el-descriptions :column="1" size="small" border>
                  <el-descriptions-item label="部门 dept_id"><span class="mono" style="font-size: 11px">{{ selectedGroup.dept_id || '—' }}</span></el-descriptions-item>
                  <el-descriptions-item label="日历 calendar_id"><span class="mono" style="font-size: 11px">{{ selectedGroup.calendar_id || '—' }}</span></el-descriptions-item>
                  <el-descriptions-item label="版本">v{{ selectedGroup.row_version }}</el-descriptions-item>
                </el-descriptions>
              </el-col>
            </el-row>
            <div v-if="coverage" class="muted" style="font-size: 12px; margin-top: 10px" data-test="roster-coverage">
              值守覆盖检查（{{ coverage.nowText }}）：当前时刻在班班次 <b>{{ coverage.count }}</b> 个（其中备班 {{ coverage.backupCount }} 个）。
              <span v-if="coverage.count === 0" style="color: #e6a23c">该组当前时段无在班人员，请补排班次避免客户工单无人值守。</span>
            </div>
          </el-card>

          <el-card shadow="never" style="margin-bottom: 12px">
            <template #header><strong>新建排班（API-05-020）</strong></template>
            <el-form label-position="top" size="small">
              <el-row :gutter="10">
                <el-col :span="12">
                  <el-form-item label="值班员工 employee_id" required>
                    <el-select v-if="lookups.employees.value.length" v-model="shiftForm.employee_id" filterable style="width: 100%" data-test="shift-employee-select">
                      <el-option v-for="e in lookups.employees.value" :key="String(e.id)" :label="`${e.name}`" :value="String(e.id)" />
                    </el-select>
                    <el-input v-else v-model="shiftForm.employee_id" placeholder="员工 UUID" data-test="shift-employee-input" />
                  </el-form-item>
                </el-col>
                <el-col :span="6">
                  <el-form-item label="容量 capacity" required>
                    <el-input-number v-model="shiftForm.capacity" :min="1" :max="1000" data-test="shift-capacity" />
                  </el-form-item>
                </el-col>
                <el-col :span="6">
                  <el-form-item label="备班">
                    <el-switch v-model="shiftForm.backup" data-test="shift-backup" />
                  </el-form-item>
                </el-col>
              </el-row>
              <el-row :gutter="10">
                <el-col :span="12">
                  <el-form-item label="开始时间 starts_at（北京）" required>
                    <el-input v-model="shiftForm.starts_at" placeholder="YYYY-MM-DDTHH:mm" data-test="shift-starts" />
                  </el-form-item>
                </el-col>
                <el-col :span="12">
                  <el-form-item label="结束时间 ends_at（北京）" required>
                    <el-input v-model="shiftForm.ends_at" placeholder="YYYY-MM-DDTHH:mm" data-test="shift-ends" />
                  </el-form-item>
                </el-col>
              </el-row>
              <el-form-item label="技能标签（逗号分隔）">
                <el-input v-model="shiftForm.skills" placeholder="例如：网关, 数据库, 远程支持" data-test="shift-skills" />
              </el-form-item>
            </el-form>
            <el-button size="small" data-test="shift-fill-default" link type="primary" @click="shiftForm.starts_at = nowBeijingLocalInput(new Date(Date.now() - 3600_000)); shiftForm.ends_at = nowBeijingLocalInput(new Date(Date.now() + 8 * 3600_000))">
              填入覆盖当前时段示例（前 1 小时至后 8 小时）
            </el-button>
            <el-alert v-if="shiftErrors.length" type="error" :closable="false" style="margin: 8px 0" data-test="shift-local-errors">
              <div v-for="(e, i) in shiftErrors" :key="i">· {{ e }}</div>
            </el-alert>
            <el-button type="primary" size="small" :disabled="!ctx.canDo('ticket.shiftCreate')" :loading="ctx.busy.value" data-test="shift-submit-btn" @click="submitShift">新增排班</el-button>
            <div v-if="!ctx.canDo('ticket.shiftCreate')" class="muted" style="font-size: 12px; margin-top: 4px">{{ ctx.decisionOf('ticket.shiftCreate').reason }}</div>
          </el-card>

          <el-card shadow="never" v-loading="shiftsLoading" data-test="roster-shifts-card">
            <template #header><strong>班次周历明细（{{ shifts.length }}）</strong></template>
            <el-table :data="shifts" size="small" data-test="roster-shift-table">
              <el-table-column label="员工" min-width="110">
                <template #default="{ row }">{{ lookups.employeeLabel(row.employee_id) }}</template>
              </el-table-column>
              <el-table-column label="开始（北京）" width="170">
                <template #default="{ row }">{{ formatBeijing(row.starts_at) }}</template>
              </el-table-column>
              <el-table-column label="结束（北京）" width="170">
                <template #default="{ row }">{{ formatBeijing(row.ends_at) }}</template>
              </el-table-column>
              <el-table-column label="备班/容量" width="100">
                <template #default="{ row }">{{ row.backup ? '备班' : '正班' }} / {{ row.capacity ?? '—' }}</template>
              </el-table-column>
            </el-table>
            <p v-if="!shifts.length" class="muted">该服务组暂无排班记录。</p>
          </el-card>
        </template>
      </el-col>
    </el-row>

    <el-dialog v-model="createGroupVisible" title="新建服务组（API-05-018）" width="520px" append-to-body data-test="roster-create-group-dialog">
      <el-form label-position="top" size="small">
        <el-row :gutter="10">
          <el-col :span="12"><el-form-item label="编码 code" required><el-input v-model="createGroupForm.code" data-test="cg-code" /></el-form-item></el-col>
          <el-col :span="12"><el-form-item label="名称 name" required><el-input v-model="createGroupForm.name" data-test="cg-name" /></el-form-item></el-col>
        </el-row>
        <el-form-item label="所属部门 dept_id（UUID）" required><el-input v-model="createGroupForm.dept_id" data-test="cg-dept" /></el-form-item>
        <el-form-item label="组长 lead_id（员工 UUID）" required>
          <el-select v-if="lookups.employees.value.length" v-model="createGroupForm.lead_id" filterable style="width: 100%" data-test="cg-lead-select">
            <el-option v-for="e in lookups.employees.value" :key="String(e.id)" :label="String(e.name)" :value="String(e.id)" />
          </el-select>
          <el-input v-else v-model="createGroupForm.lead_id" data-test="cg-lead" />
        </el-form-item>
        <el-form-item label="服务日历 calendar_id（UUID，建议标准日历工作日 09:00–18:00）" required>
          <el-select v-if="lookups.calendars.value.length" v-model="createGroupForm.calendar_id" filterable style="width: 100%" data-test="cg-calendar-select">
            <el-option v-for="c in lookups.calendars.value" :key="String(c.id)" :label="`${c.name || c.code}（${c.code}）`" :value="String(c.id)" />
          </el-select>
          <el-input v-else v-model="createGroupForm.calendar_id" data-test="cg-calendar" />
        </el-form-item>
      </el-form>
      <el-alert v-if="createGroupErrors.length" type="error" :closable="false" style="margin-bottom: 10px" data-test="cg-errors">
        <div v-for="(e, i) in createGroupErrors" :key="i">· {{ e }}</div>
      </el-alert>
      <template #footer>
        <el-button @click="createGroupVisible = false">取消</el-button>
        <el-button type="primary" :loading="ctx.busy.value" data-test="cg-submit" @click="submitCreateGroup">创建服务组</el-button>
      </template>
    </el-dialog>

    <el-dialog v-model="toggleVisible" :title="selectedGroup?.active ? '停用服务组' : '恢复服务组'" width="460px" append-to-body>
      <el-alert type="warning" :closable="false" style="margin-bottom: 10px" title="停组前先交接在办工单；若组内存在未交接在办单，服务端将拒绝并返回真实错误码。" />
      <el-input v-model="toggleReason" type="textarea" :rows="3" maxlength="500" placeholder="启停原因 reason" data-test="group-toggle-reason" />
      <el-alert v-if="toggleErrors.length" type="error" :closable="false" style="margin-top: 8px">
        <div v-for="(e, i) in toggleErrors" :key="i">· {{ e }}</div>
      </el-alert>
      <template #footer>
        <el-button @click="toggleVisible = false">取消</el-button>
        <el-button type="primary" :loading="ctx.busy.value" data-test="group-toggle-confirm" @click="submitToggle">确认</el-button>
      </template>
    </el-dialog>
  </div>
</template>
