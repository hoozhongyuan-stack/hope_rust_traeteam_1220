<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { orgApi } from '@/lib/api'
import type {
  IamAccount,
  OrgAssignment,
  OrgDept,
  OrgEmployee,
  OrgHandover,
  OrgPosition,
  TransitionOutcome,
} from '@/types/api'
import { paginate } from '@/lib/collection'
import { formatDateTime, localInputToRfc3339, toLocalInputValue, todayInBusinessTz } from '@/lib/time'
import { transitionsFor, type TransitionSpec } from '@/lib/stateMachine'
import { useSessionStore } from '@/stores/session'
import { confirmDiscardIfDirty } from '@/lib/dialogs'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import MaskedText from '@/components/MaskedText.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ReasonDialog from '@/components/ReasonDialog.vue'

const router = useRouter()
const session = useSessionStore()

const employees = ref<OrgEmployee[]>([])
const depts = ref<OrgDept[]>([])
const positions = ref<OrgPosition[]>([])
const assignments = ref<OrgAssignment[]>([])
const accounts = ref<IamAccount[]>([])
const handovers = ref<OrgHandover[]>([])
const handoversLoaded = ref(false)

const loading = ref(false)
const error = ref<unknown>(null)

const deptFilter = ref('')
const stateFilter = ref('')
const keyword = ref('')
const page = ref(1)
const pageSize = ref(20)

const selectedId = ref('')
const drawerVisible = ref(false)
const activeTab = ref('profile')

// 员工建档
const createVisible = ref(false)
const createForm = reactive({
  staff_no: '',
  name: '',
  phone: '',
  email: '',
  hired_on: todayInBusinessTz(new Date()),
  accepts_lead: false,
  on_duty: false,
})
const createInitial = ref('')
const createSubmitting = ref(false)
const createError = ref<unknown>(null)

// 档案编辑
const editForm = reactive({ name: '', phoneNew: '', emailNew: '', accepts_lead: false, on_duty: false })
const editError = ref<unknown>(null)
const editSaving = ref(false)

// 任职
const assignVisible = ref(false)
const assignForm = reactive({
  dept_id: '',
  position_id: '',
  manager_id: '',
  primary_job: false,
  starts_at: '',
  ends_at: '',
})
const assignError = ref<unknown>(null)
const assignSaving = ref(false)

// 开通账号
const accountDialog = ref(false)
const accountTargetEmp = ref<OrgEmployee | null>(null)
const accountForm = reactive({ login: '', mfa_required: true })
const accountError = ref<unknown>(null)
const accountSaving = ref(false)
const accountCreated = ref<{ expires_at: string } | null>(null)

// 状态流转
const transEmp = ref<OrgEmployee | null>(null)
const transSpec = ref<TransitionSpec | null>(null)
const transVisible = ref(false)

const deptMap = computed(() => new Map(depts.value.map((d) => [d.id, d.name])))
const posMap = computed(() => new Map(positions.value.map((p) => [p.id, p.name])))
const empMap = computed(() => new Map(employees.value.map((e) => [e.id, e.name])))
const selectedEmp = computed(() => employees.value.find((e) => e.id === selectedId.value) || null)

const employeeDeptIds = computed(() => {
  const map = new Map<string, Set<string>>()
  for (const a of assignments.value) {
    if (!map.has(a.employee_id)) map.set(a.employee_id, new Set())
    map.get(a.employee_id)!.add(a.dept_id)
  }
  return map
})

const filtered = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return employees.value.filter((e) => {
    if (stateFilter.value && e.state !== stateFilter.value) return false
    if (deptFilter.value) {
      const ids = employeeDeptIds.value.get(e.id)
      if (!ids || !ids.has(deptFilter.value)) return false
    }
    if (kw && !e.staff_no.toLowerCase().includes(kw) && !e.name.toLowerCase().includes(kw)) return false
    return true
  })
})

const pageResult = computed(() => paginate(filtered.value, page.value, pageSize.value))
watch([keyword, deptFilter, stateFilter], () => (page.value = 1))
watch(
  () => pageResult.value.page,
  (p) => (page.value = p),
)

const selectedAssignments = computed(() =>
  selectedEmp.value ? assignments.value.filter((a) => a.employee_id === selectedEmp.value!.id) : [],
)
const selectedAccounts = computed(() =>
  selectedEmp.value ? accounts.value.filter((a) => a.employee_id === selectedEmp.value!.id) : [],
)

const openPrimaryAssignment = computed(() =>
  selectedAssignments.value.find((a) => a.primary_job && !a.ends_at) || null,
)

const hasProcessingHandover = computed(() =>
  selectedEmp.value
    ? handovers.value.some((h) => h.employee_id === selectedEmp.value!.id && h.state === 'processing')
    : false,
)

const profilePatch = computed(() => {
  const emp = selectedEmp.value
  if (!emp) return {}
  const patch: Record<string, unknown> = {}
  if (editForm.name.trim() !== emp.name && editForm.name.trim()) patch.name = editForm.name.trim()
  if (editForm.accepts_lead !== emp.accepts_lead) patch.accepts_lead = editForm.accepts_lead
  if (editForm.on_duty !== emp.on_duty) patch.on_duty = editForm.on_duty
  if (editForm.phoneNew.trim()) patch.phone = editForm.phoneNew.trim()
  if (editForm.emailNew.trim()) patch.email = editForm.emailNew.trim()
  return patch
})

const todayStr = computed(() => todayInBusinessTz(new Date()))

function transitionDisabledReason(t: TransitionSpec, emp: OrgEmployee): string {
  if (t.code === 'SM0905-1-A01') {
    if (emp.hired_on > todayStr.value) return `入职日 ${emp.hired_on} 未到，暂不可办理入职`
    if (!openPrimaryAssignment.value) return '员工尚无有效主岗任职，请先在「任职履历」登记主岗'
  }
  if (t.code === 'SM0905-1-A02' && handoversLoaded.value && !hasProcessingHandover.value) {
    return '休假前须先存在「办理中」的交接单（请先在调岗离职交接页发起交接并执行 SM0907-1-A01）'
  }
  return ''
}

const availableTransitions = computed(() => {
  const emp = selectedEmp.value
  if (!emp) return []
  return transitionsFor('org_employee', emp as unknown as Record<string, unknown>).filter((t) => session.can(t.apiId))
})

const assignConflictReason = computed(() => {
  if (!selectedEmp.value) return ''
  if (assignForm.primary_job && openPrimaryAssignment.value) {
    return '该员工已存在一段未结束主岗（B1 未提供结束任职接口，服务端将拒绝主岗重叠）。如需兼任其他岗位，请关闭主岗开关登记为兼职。'
  }
  if (!assignForm.dept_id) return '请选择任职部门'
  if (!assignForm.position_id) return '请选择岗位'
  if (assignForm.manager_id && assignForm.manager_id === selectedEmp.value.id) return '直属上级不能是员工本人'
  if (assignForm.ends_at && assignForm.ends_at <= assignForm.starts_at) return '结束时间必须晚于开始时间'
  return ''
})

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    employees.value = await orgApi.employees()
  } catch (err) {
    error.value = err
    employees.value = []
  } finally {
    loading.value = false
  }
  const [d, p, a, acc, h] = await Promise.allSettled([
    orgApi.depts(),
    orgApi.positions(),
    orgApi.assignments(),
    orgApi.accounts(),
    orgApi.handovers(),
  ])
  depts.value = d.status === 'fulfilled' ? d.value : []
  positions.value = p.status === 'fulfilled' ? p.value : []
  assignments.value = a.status === 'fulfilled' ? a.value : []
  accounts.value = acc.status === 'fulfilled' ? acc.value : []
  if (h.status === 'fulfilled') {
    handoversLoaded.value = true
    handovers.value = h.value
  } else {
    handoversLoaded.value = false
    handovers.value = []
  }
}

onMounted(() => {
  void loadAll()
})

function openEmployee(row: OrgEmployee, tab = 'profile') {
  selectedId.value = row.id
  activeTab.value = tab
  editForm.name = row.name
  editForm.phoneNew = ''
  editForm.emailNew = ''
  editForm.accepts_lead = row.accepts_lead
  editForm.on_duty = row.on_duty
  editError.value = null
  drawerVisible.value = true
}

function hasAccount(emp: OrgEmployee): boolean {
  return accounts.value.some((a) => a.employee_id === emp.id)
}

function openCreate() {
  Object.assign(createForm, {
    staff_no: '',
    name: '',
    phone: '',
    email: '',
    hired_on: todayStr.value,
    accepts_lead: false,
    on_duty: false,
  })
  createInitial.value = JSON.stringify(createForm)
  createError.value = null
  createVisible.value = true
}

async function beforeCreateClose(done: () => void) {
  if (await confirmDiscardIfDirty(JSON.stringify(createForm) !== createInitial.value)) done()
}

async function submitCreate() {
  createError.value = null
  if (!createForm.staff_no.trim() || !createForm.name.trim() || !createForm.hired_on) {
    createError.value = new Error('工号、姓名与入职日均为必填项')
    return
  }
  createSubmitting.value = true
  try {
    const body: Parameters<typeof orgApi.createEmployee>[0] = {
      staff_no: createForm.staff_no.trim(),
      name: createForm.name.trim(),
      hired_on: createForm.hired_on,
      accepts_lead: createForm.accepts_lead,
      on_duty: createForm.on_duty,
    }
    if (createForm.phone.trim()) body.phone = createForm.phone.trim()
    if (createForm.email.trim()) body.email = createForm.email.trim()
    const created = await orgApi.createEmployee(body)
    createVisible.value = false
    ElMessage.success('员工档案已建档（初始为待入职状态，可继续登记任职并办理入职）')
    await loadAll()
    selectedId.value = created.employee_id
  } catch (err) {
    createError.value = err
  } finally {
    createSubmitting.value = false
  }
}

async function submitProfile() {
  const emp = selectedEmp.value
  if (!emp) return
  editError.value = null
  if (Object.keys(profilePatch.value).length === 0) {
    ElMessage.warning('没有可提交的变更字段（掩码字段留空不会覆盖原值）')
    return
  }
  editSaving.value = true
  try {
    const res = await orgApi.updateEmployee(emp.id, emp.row_version, profilePatch.value)
    emp.row_version = res.row_version
    if (typeof profilePatch.value.name === 'string') emp.name = profilePatch.value.name
    editForm.phoneNew = ''
    editForm.emailNew = ''
    ElMessage.success(`档案已更新（版本 v${res.row_version}）；联系方式如按新值更新，详情以重新读取为准`)
    await loadAll()
  } catch (err) {
    editError.value = err
  } finally {
    editSaving.value = false
  }
}

function openAssign() {
  assignForm.dept_id = ''
  assignForm.position_id = ''
  assignForm.manager_id = ''
  assignForm.primary_job = !openPrimaryAssignment.value
  assignForm.starts_at = toLocalInputValue(new Date())
  assignForm.ends_at = ''
  assignError.value = null
  assignVisible.value = true
}

async function submitAssign() {
  const emp = selectedEmp.value
  if (!emp || assignConflictReason.value) return
  assignError.value = null
  assignSaving.value = true
  try {
    await orgApi.createAssignment(emp.id, emp.row_version, {
      dept_id: assignForm.dept_id,
      position_id: assignForm.position_id,
      manager_id: assignForm.manager_id || null,
      primary_job: assignForm.primary_job,
      starts_at: localInputToRfc3339(assignForm.starts_at),
      ends_at: assignForm.ends_at ? localInputToRfc3339(assignForm.ends_at) : null,
    })
    assignVisible.value = false
    ElMessage.success('任职已登记')
    await loadAll()
  } catch (err) {
    assignError.value = err
  } finally {
    assignSaving.value = false
  }
}

function openAccountDialog(emp: OrgEmployee) {
  accountTargetEmp.value = emp
  accountForm.login = emp.staff_no
  accountForm.mfa_required = true
  accountError.value = null
  accountCreated.value = null
  accountDialog.value = true
}

async function submitCreateAccount() {
  const emp = accountTargetEmp.value
  if (!emp) return
  accountError.value = null
  if (!accountForm.login.trim()) {
    accountError.value = new Error('请填写登录名')
    return
  }
  accountSaving.value = true
  try {
    const res = await orgApi.createAccount(emp.id, emp.row_version, {
      login: accountForm.login.trim(),
      mfa_required: accountForm.mfa_required,
    })
    accountCreated.value = { expires_at: res.expires_at }
    await loadAll()
  } catch (err) {
    accountError.value = err
  } finally {
    accountSaving.value = false
  }
}

function openTransition(emp: OrgEmployee, t: TransitionSpec) {
  if (transitionDisabledReason(t, emp)) return
  transEmp.value = emp
  transSpec.value = t
  transVisible.value = true
}

async function doTransition(payload: { reason: string }) {
  const emp = transEmp.value
  const spec = transSpec.value
  if (!emp || !spec) return
  const out: TransitionOutcome = await orgApi.transition(
    'org-employee',
    emp.id,
    spec.code,
    emp.row_version,
    { reason: payload.reason },
  )
  emp.row_version = out.row_version
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="员工档案与任职"
      ui-code="UI-09-03"
      description="先建档后任职、独立开通后台账号；工作联系方式按字段权限掩码展示"
    >
      <template #breadcrumb>组织架构与权限 / 员工档案与任职</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <el-button v-if="session.can('API-09-005')" type="primary" data-test="open-create-employee" @click="openCreate">
          员工建档
        </el-button>
      </template>
    </PageHeader>

    <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

    <div class="panel">
      <div class="query-bar" role="search" aria-label="员工筛选">
        <el-input v-model="keyword" clearable placeholder="搜索工号或姓名" aria-label="搜索工号或姓名" />
        <el-select v-model="deptFilter" clearable filterable class="small" placeholder="按部门筛选" aria-label="按部门筛选">
          <el-option v-for="d in depts" :key="d.id" :label="d.name" :value="d.id" />
        </el-select>
        <el-select v-model="stateFilter" clearable class="small" placeholder="全部人员状态" aria-label="人员状态">
          <el-option label="待入职" value="pending" />
          <el-option label="在职" value="active" />
          <el-option label="休假" value="leave" />
          <el-option label="离职" value="departed" />
        </el-select>
        <span class="muted" style="font-size: 12px">共 {{ filtered.length }} 人（默认每页 20 条）</span>
      </div>

      <el-table v-if="pageResult.items.length || loading" :data="pageResult.items" v-loading="loading" row-key="id">
        <el-table-column prop="staff_no" label="工号" width="110" fixed="left" />
        <el-table-column prop="name" label="姓名" min-width="120" />
        <el-table-column label="状态" width="100">
          <template #default="{ row }"><StatusPill :value="row.state" context="org_employee" /></template>
        </el-table-column>
        <el-table-column label="手机（按权限）" width="165">
          <template #default="{ row }"><MaskedText :value="row.phone" label="手机" /></template>
        </el-table-column>
        <el-table-column label="邮箱（按权限）" width="195">
          <template #default="{ row }"><MaskedText :value="row.email" label="邮箱" /></template>
        </el-table-column>
        <el-table-column prop="hired_on" label="入职日" width="115" />
        <el-table-column label="主岗/部门数" width="105">
          <template #default="{ row }">{{ (employeeDeptIds.get(row.id) || new Set()).size }} 个任职部门</template>
        </el-table-column>
        <el-table-column label="操作" width="210" fixed="right">
          <template #default="{ row }">
            <div class="actions-row">
              <el-button size="small" type="primary" link @click="openEmployee(row)">详情/管理</el-button>
              <el-button
                v-if="session.can('API-09-007') && !hasAccount(row) && row.state !== 'departed'"
                size="small"
                type="primary"
                plain
                @click="openAccountDialog(row)"
              >
                开通账号
              </el-button>
            </div>
          </template>
        </el-table-column>
      </el-table>

      <EmptyBlock
        v-else
        :filter-empty="Boolean(keyword || deptFilter || stateFilter)"
        description="暂无员工档案"
        :can-create="session.can('API-09-005') && !keyword && !deptFilter && !stateFilter"
        create-label="员工建档"
        @clear="keyword = ''; deptFilter = ''; stateFilter = ''"
        @create="openCreate"
      />

      <div class="pager-bar">
        <el-pagination v-model:current-page="page" v-model:page-size="pageSize" :total="pageResult.total" :page-sizes="[20, 50, 100]" layout="total, sizes, prev, pager, next" />
      </div>
    </div>

    <!-- 员工详情抽屉 -->
    <el-drawer v-model="drawerVisible" :title="selectedEmp ? `${selectedEmp.name}（${selectedEmp.staff_no}）· 员工档案` : '员工详情'" size="760px">
      <template v-if="selectedEmp">
        <div class="actions-row" style="margin-bottom: 12px">
          <StatusPill :value="selectedEmp.state" context="org_employee" />
          <span class="mono muted">row_version={{ selectedEmp.row_version }}</span>
        </div>

        <el-tabs v-model="activeTab">
          <el-tab-pane label="档案与状态" name="profile">
            <el-descriptions :column="2" border style="margin-bottom: 20px">
              <el-descriptions-item label="工号">{{ selectedEmp.staff_no }}</el-descriptions-item>
              <el-descriptions-item label="入职日">{{ selectedEmp.hired_on }}</el-descriptions-item>
              <el-descriptions-item label="手机"><MaskedText :value="selectedEmp.phone" label="手机" /></el-descriptions-item>
              <el-descriptions-item label="邮箱"><MaskedText :value="selectedEmp.email" label="邮箱" /></el-descriptions-item>
              <el-descriptions-item label="线索接收">{{ selectedEmp.accepts_lead ? '可接收' : '暂停' }}</el-descriptions-item>
              <el-descriptions-item label="工单值班">{{ selectedEmp.on_duty ? '值班中' : '非值班' }}</el-descriptions-item>
              <el-descriptions-item v-if="selectedEmp.resigned_on" label="离职日期">{{ selectedEmp.resigned_on }}</el-descriptions-item>
            </el-descriptions>

            <template v-if="session.can('API-09-036') && selectedEmp.state !== 'departed'">
              <div class="panel" style="padding: 16px; margin-bottom: 16px">
                <div style="font-weight: 600; margin-bottom: 12px">修改基础资料（仅提交变更字段）</div>
                <ErrorBanner :error="editError" @close="editError = null" />
                <el-form label-position="top" @submit.prevent="submitProfile">
                  <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
                    <el-form-item label="姓名">
                      <el-input v-model="editForm.name" maxlength="100" />
                    </el-form-item>
                    <el-form-item label="新手机号（选填，留空不改）">
                      <el-input v-model="editForm.phoneNew" maxlength="40" placeholder="输入新手机号以更换；不回填掩码值" />
                    </el-form-item>
                    <el-form-item label="新邮箱（选填，留空不改）">
                      <el-input v-model="editForm.emailNew" maxlength="254" placeholder="输入新邮箱以更换；不回填掩码值" />
                    </el-form-item>
                  </div>
                  <div class="actions-row" style="margin-bottom: 12px">
                    <el-checkbox v-model="editForm.accepts_lead">可接收线索（accepts_lead）</el-checkbox>
                    <el-checkbox v-model="editForm.on_duty">工单值班（on_duty）</el-checkbox>
                  </div>
                  <div class="muted" style="font-size: 12px; margin-bottom: 12px">
                    带 [锁] 标识的手机/邮箱为服务端字段权限掩码返回，界面不会把掩码文本当明文写回覆盖原数据。
                  </div>
                  <el-button type="primary" :loading="editSaving" data-test="save-employee-profile" @click="submitProfile">保存档案修改</el-button>
                </el-form>
              </div>
            </template>

            <div class="panel" style="padding: 16px">
              <div style="font-weight: 600; margin-bottom: 8px">人员状态流转（SM0905-1）</div>
              <div v-if="availableTransitions.length" class="actions-row">
                <div v-for="t in availableTransitions" :key="`${t.code}-${t.from}`">
                  <el-tooltip :disabled="!transitionDisabledReason(t, selectedEmp)" :content="transitionDisabledReason(t, selectedEmp)" placement="top">
                    <span>
                      <el-button
                        :type="t.danger ? 'danger' : 'primary'"
                        plain
                        :disabled="Boolean(transitionDisabledReason(t, selectedEmp))"
                        :data-test="`emp-trans-${t.code}`"
                        @click="openTransition(selectedEmp, t)"
                      >
                        {{ t.code === 'SM0905-1-A04' ? '离职' : t.label }}
                      </el-button>
                    </span>
                  </el-tooltip>
                </div>
              </div>
              <div v-else class="muted" style="font-size: 12px">当前状态或权限下无可用人工状态流转</div>
              <div class="muted" style="font-size: 12px; margin-top: 8px">
                离职停权优先：即使交接未完成，离职生效也会立即停权、撤销全部会话并结束任职。休假中的员工点击离职时服务端自动映射 SM0905-1-A05。
              </div>
            </div>
          </el-tab-pane>

          <el-tab-pane :label="`任职履历（${selectedAssignments.length}）`" name="assignments">
            <div class="actions-row" style="margin-bottom: 12px">
              <el-button v-if="session.can('API-09-006') && selectedEmp.state !== 'departed'" type="primary" plain @click="openAssign">
                登记任职
              </el-button>
            </div>
            <el-table :data="selectedAssignments" size="small">
              <el-table-column label="部门" min-width="120">
                <template #default="{ row }">{{ deptMap.get(row.dept_id) || row.dept_id }}</template>
              </el-table-column>
              <el-table-column label="岗位" min-width="120">
                <template #default="{ row }">{{ posMap.get(row.position_id) || row.position_id }}</template>
              </el-table-column>
              <el-table-column label="主/兼职" width="85">
                <template #default="{ row }"><StatusPill :value="row.primary_job ? 'active' : 'draft'" :label="row.primary_job ? '主岗' : '兼职'" /></template>
              </el-table-column>
              <el-table-column label="直属上级" min-width="100">
                <template #default="{ row }">{{ row.manager_id ? empMap.get(row.manager_id) || row.manager_id : '—' }}</template>
              </el-table-column>
              <el-table-column label="起止时间" min-width="200">
                <template #default="{ row }">
                  <div style="font-size: 12px">{{ formatDateTime(row.starts_at) }}</div>
                  <div class="muted" style="font-size: 12px">至 {{ row.ends_at ? formatDateTime(row.ends_at) : '未设终止' }}</div>
                </template>
              </el-table-column>
            </el-table>
            <el-empty v-if="!selectedAssignments.length" description="暂无任职记录" :image-size="60" />
          </el-tab-pane>

          <el-tab-pane label="后台账号" name="account">
            <template v-if="selectedAccounts.length">
              <el-table :data="selectedAccounts" size="small">
                <el-table-column prop="login" label="登录名" min-width="120" />
                <el-table-column label="状态" width="100">
                  <template #default="{ row }"><StatusPill :value="row.state" context="iam_account" /></template>
                </el-table-column>
                <el-table-column label="强制 MFA" width="90">
                  <template #default="{ row }">{{ row.mfa_required ? '是' : '否' }}</template>
                </el-table-column>
              </el-table>
              <div style="margin-top: 16px">
                <el-button type="primary" plain @click="router.push({ path: '/org/accounts', query: { account_id: selectedAccounts[0]!.id } })">
                  前往账号处置与重置
                </el-button>
              </div>
            </template>
            <div v-else>
              <p class="muted">该员工尚未开通后台账号。员工档案与登录账号相互独立，开通前请确认已有有效岗位任职。</p>
              <el-button
                v-if="session.can('API-09-007') && selectedEmp.state !== 'departed'"
                type="primary"
                @click="openAccountDialog(selectedEmp)"
              >
                开通后台账号
              </el-button>
            </div>
          </el-tab-pane>
        </el-tabs>
      </template>
    </el-drawer>

    <!-- 建档抽屉 -->
    <el-drawer v-model="createVisible" title="员工建档（API-09-005）" size="560px" :before-close="beforeCreateClose" destroy-on-close>
      <ErrorBanner :error="createError" @close="createError = null" />
      <el-form label-position="top">
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="工号（必填）" required>
            <el-input v-model="createForm.staff_no" maxlength="40" placeholder="唯一工号" />
          </el-form-item>
          <el-form-item label="姓名（必填）" required>
            <el-input v-model="createForm.name" maxlength="100" />
          </el-form-item>
          <el-form-item label="手机号（可选）">
            <el-input v-model="createForm.phone" maxlength="40" />
          </el-form-item>
          <el-form-item label="邮箱（可选）">
            <el-input v-model="createForm.email" maxlength="254" />
          </el-form-item>
        </div>
        <el-form-item label="入职日期（必填）" required>
          <el-input v-model="createForm.hired_on" type="date" />
        </el-form-item>
        <el-checkbox v-model="createForm.accepts_lead">允许接收线索</el-checkbox>
        <el-checkbox v-model="createForm.on_duty" style="margin-left: 16px">纳入工单值班</el-checkbox>
      </el-form>
      <template #footer>
        <el-button :disabled="createSubmitting" @click="beforeCreateClose(() => (createVisible = false))">取消</el-button>
        <el-button type="primary" :loading="createSubmitting" @click="submitCreate">保存员工档案</el-button>
      </template>
    </el-drawer>

    <!-- 登记任职弹窗 -->
    <el-dialog v-model="assignVisible" title="登记任职（API-09-006）" width="560px" :close-on-click-modal="false">
      <ErrorBanner :error="assignError" @close="assignError = null" />
      <el-form label-position="top">
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="任职部门（必填）" required>
            <el-select v-model="assignForm.dept_id" filterable placeholder="选择部门" style="width: 100%">
              <el-option v-for="d in depts.filter((x) => x.state === 'active')" :key="d.id" :label="d.name" :value="d.id" />
            </el-select>
          </el-form-item>
          <el-form-item label="岗位（必填）" required>
            <el-select v-model="assignForm.position_id" filterable placeholder="选择岗位" style="width: 100%">
              <el-option v-for="p in positions.filter((x) => x.active)" :key="p.id" :label="p.name" :value="p.id" />
            </el-select>
          </el-form-item>
          <el-form-item label="直属上级（可选）">
            <el-select v-model="assignForm.manager_id" clearable filterable placeholder="无直属上级" style="width: 100%">
              <el-option v-for="e in employees.filter((x) => x.id !== selectedEmp?.id)" :key="e.id" :label="e.name" :value="e.id" />
            </el-select>
          </el-form-item>
          <el-form-item label="是否主岗">
            <el-switch v-model="assignForm.primary_job" active-text="主岗" inactive-text="兼职" />
          </el-form-item>
          <el-form-item label="开始时间" required>
            <el-input v-model="assignForm.starts_at" type="datetime-local" />
          </el-form-item>
          <el-form-item label="结束时间（可选）">
            <el-input v-model="assignForm.ends_at" type="datetime-local" />
          </el-form-item>
        </div>
      </el-form>
      <div v-if="assignConflictReason" class="text-danger" style="font-size: 12px">{{ assignConflictReason }}</div>
      <div class="muted" style="font-size: 12px; margin-top: 8px">兼职不会扩大主岗“本部门”数据范围；汇报线循环由服务端拦截（09_006_MANAGER_LOOP）。</div>
      <template #footer>
        <el-button :disabled="assignSaving" @click="assignVisible = false">取消</el-button>
        <el-button type="primary" :loading="assignSaving" :disabled="Boolean(assignConflictReason)" @click="submitAssign">保存任职</el-button>
      </template>
    </el-dialog>

    <!-- 开通账号弹窗 -->
    <el-dialog v-model="accountDialog" title="开通后台账号（API-09-007）" width="560px" :close-on-click-modal="false">
      <template v-if="!accountCreated">
        <el-alert type="info" :closable="false" show-icon style="margin-bottom: 16px" title="管理员不能代设密码">
          <div style="font-size: 12px; margin-top: 4px">
            开通后系统生成 24 小时限时激活凭据并通过带外投递适配器发送给员工本人。接口响应不会返回 proof 或 challenge_id，请提示员工从本人投递渠道获取并前往「激活与密码重置」。
          </div>
        </el-alert>
        <ErrorBanner :error="accountError" @close="accountError = null" />
        <el-form label-position="top" @submit.prevent="submitCreateAccount">
          <el-form-item label="登录名（必填）" required>
            <el-input v-model="accountForm.login" maxlength="150" placeholder="员工登录名" data-test="account-login" />
          </el-form-item>
          <el-form-item label="是否强制多因素验证（MFA）">
            <el-switch v-model="accountForm.mfa_required" active-text="强制开启" inactive-text="暂不强制" />
          </el-form-item>
        </el-form>
        <div class="muted" style="font-size: 12px">本操作按员工档案版本校验 If-Match（当前员工版本 v{{ accountTargetEmp?.row_version }}）。</div>
      </template>
      <template v-else>
        <el-result icon="success" title="后台账号已开通（待激活）" sub-title="激活凭据已发送至带外投递渠道，界面与审计均不含明文口令或一次性凭据。">
          <template #extra>
            <div class="mono" style="margin-bottom: 12px">激活凭据截止时间：{{ formatDateTime(accountCreated.expires_at) }}</div>
            <el-alert type="success" :closable="false" style="margin-bottom: 12px; text-align: left">
              请通知员工本人查收带外投递的通知，在截止时间内打开「激活与密码重置」输入 challenge_id 与 proof，自行设置新密码。若员工未收到，可在「账号处置」中重新发起重置。
            </el-alert>
            <div class="actions-row" style="justify-content: center">
              <router-link to="/activate" target="_blank">
                <el-button type="primary" plain>新窗口查看员工激活入口</el-button>
              </router-link>
            </div>
          </template>
        </el-result>
      </template>
      <template #footer>
        <el-button v-if="!accountCreated" :disabled="accountSaving" @click="accountDialog = false">取消</el-button>
        <el-button v-if="!accountCreated" type="primary" :loading="accountSaving" data-test="submit-open-account" @click="submitCreateAccount">确认开通并投递激活凭据</el-button>
        <el-button v-else type="primary" @click="accountDialog = false">完成</el-button>
      </template>
    </el-dialog>

    <ReasonDialog
      v-model="transVisible"
      :title="transSpec?.label || '员工状态流转'"
      :action-label="transSpec?.label || '确认提交'"
      :target-summary="transEmp ? `${transEmp.name}（${transEmp.staff_no}）` : ''"
      :impact-text="transSpec?.code === 'SM0905-1-A04' ? '离职生效后立即停权、撤销全部会话并结束任职；历史单据与业绩归属保留，交接未完成也不推迟停权。' : '状态流转按 SM0905-1 前置条件校验，操作写入不可篡改审计。'"
      :danger="Boolean(transSpec?.danger)"
      :reason-max="500"
      :submit="doTransition"
      @success="loadAll"
    />
  </div>
</template>
