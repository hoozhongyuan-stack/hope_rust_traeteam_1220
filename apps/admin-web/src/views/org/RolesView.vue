<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { orgApi, settingsApi } from '@/lib/api'
import type { IamBinding, IamRole, OrgDept, SysEntity } from '@/types/api'
import type { IamAccount } from '@/types/api'
import { paginate } from '@/lib/collection'
import { formatDateTime } from '@/lib/time'
import { transitionsFor, type TransitionSpec } from '@/lib/stateMachine'
import { useSessionStore } from '@/stores/session'
import { confirmDiscardIfDirty } from '@/lib/dialogs'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ReasonDialog from '@/components/ReasonDialog.vue'

const router = useRouter()
const session = useSessionStore()

const roles = ref<IamRole[]>([])
const bindings = ref<IamBinding[]>([])
const accounts = ref<IamAccount[]>([])
const entities = ref<SysEntity[]>([])
const depts = ref<OrgDept[]>([])
const loading = ref(false)
const error = ref<unknown>(null)

const keyword = ref('')
const realmFilter = ref('')
const activeFilter = ref('')
const page = ref(1)
const pageSize = ref(20)

const bindAccountFilter = ref('')
const bindRoleFilter = ref('')
const bindPage = ref(1)

// 建立角色
const createVisible = ref(false)
const createForm = reactive({ realm: 'staff' as 'staff' | 'customer', code: '', name: '', owner_id: '', entity_ids: [] as string[], dept_ids: [] as string[] })
const createInitial = ref('')
const createError = ref<unknown>(null)
const createSaving = ref(false)

// 编辑角色
const editVisible = ref(false)
const editTarget = ref<IamRole | null>(null)
const editForm = reactive({ name: '', entity_ids: [] as string[], dept_ids: [] as string[] })
const editError = ref<unknown>(null)
const editSaving = ref(false)

// 状态流转
const transTarget = ref<IamRole | null>(null)
const transSpec = ref<TransitionSpec | null>(null)
const transVisible = ref(false)

const accountMap = computed(() => new Map(accounts.value.map((a) => [a.id, a.login])))
const entityMap = computed(() => new Map(entities.value.map((e) => [e.id, e.name])))
const deptMap = computed(() => new Map(depts.value.map((d) => [d.id, d.name])))

const filtered = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return roles.value.filter((r) => {
    if (realmFilter.value && r.realm !== realmFilter.value) return false
    if (activeFilter.value === 'true' && !r.active) return false
    if (activeFilter.value === 'false' && r.active) return false
    if (kw && !r.code.toLowerCase().includes(kw) && !r.name.toLowerCase().includes(kw)) return false
    return true
  })
})
const pageResult = computed(() => paginate(filtered.value, page.value, pageSize.value))
watch([keyword, realmFilter, activeFilter], () => (page.value = 1))
watch(
  () => pageResult.value.page,
  (p) => (page.value = p),
)

const filteredBindings = computed(() =>
  bindings.value.filter((b) => {
    if (bindAccountFilter.value && b.account_id !== bindAccountFilter.value) return false
    if (bindRoleFilter.value && b.role_id !== bindRoleFilter.value) return false
    return true
  }),
)
const bindPageResult = computed(() => paginate(filteredBindings.value, bindPage.value, 20))
watch([bindAccountFilter, bindRoleFilter], () => (bindPage.value = 1))

function scopeSummary(r: IamRole): string {
  const eIds = r.scope?.entity_ids || []
  const dIds = r.scope?.dept_ids || []
  const parts: string[] = []
  if (eIds.length) parts.push(`主体：${eIds.map((id) => entityMap.value.get(id) || id.slice(0, 8)).join('、')}`)
  if (dIds.length) parts.push(`部门：${dIds.map((id) => deptMap.value.get(id) || id.slice(0, 8)).join('、')}`)
  return parts.length ? parts.join('；') : '未限定主体/部门（仍按授权规则范围判定）'
}

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    roles.value = await orgApi.roles()
  } catch (err) {
    error.value = err
    roles.value = []
  } finally {
    loading.value = false
  }
  const [b, a, e, d] = await Promise.allSettled([
    orgApi.bindings(),
    orgApi.accounts(),
    settingsEntities(),
    orgApi.depts(),
  ])
  bindings.value = b.status === 'fulfilled' ? b.value : []
  accounts.value = a.status === 'fulfilled' ? a.value : []
  entities.value = e.status === 'fulfilled' ? e.value : []
  depts.value = d.status === 'fulfilled' ? d.value : []
}

function settingsEntities() {
  return settingsApi.entities()
}

onMounted(() => {
  void loadAll()
})

function openCreate() {
  Object.assign(createForm, { realm: 'staff', code: '', name: '', owner_id: session.me?.account_id || '', entity_ids: [], dept_ids: [] })
  createInitial.value = JSON.stringify(createForm)
  createError.value = null
  createVisible.value = true
}

async function beforeCreateClose(done: () => void) {
  if (await confirmDiscardIfDirty(JSON.stringify(createForm) !== createInitial.value)) done()
}

async function submitCreate() {
  createError.value = null
  if (!createForm.code.trim() || !createForm.name.trim() || !createForm.owner_id) {
    createError.value = new Error('角色编码、名称与负责人账号均为必填项')
    return
  }
  createSaving.value = true
  try {
    await orgApi.createRole({
      realm: createForm.realm,
      code: createForm.code.trim(),
      name: createForm.name.trim(),
      owner_id: createForm.owner_id,
      scope: { entity_ids: [...createForm.entity_ids], dept_ids: [...createForm.dept_ids] },
    })
    createVisible.value = false
    ElMessage.success('角色已建立（初始无任何默认授权规则，请在权限矩阵页配置授权规则）')
    await loadAll()
  } catch (err) {
    createError.value = err
  } finally {
    createSaving.value = false
  }
}

function openEdit(row: IamRole) {
  editTarget.value = row
  editForm.name = row.name
  editForm.entity_ids = [...(row.scope?.entity_ids || [])]
  editForm.dept_ids = [...(row.scope?.dept_ids || [])]
  editError.value = null
  editVisible.value = true
}

async function submitEdit() {
  const target = editTarget.value
  if (!target) return
  editError.value = null
  const patch: { name?: string; scope?: { entity_ids: string[]; dept_ids: string[] } } = {}
  if (editForm.name.trim() && editForm.name.trim() !== target.name) patch.name = editForm.name.trim()
  const beforeScope = JSON.stringify({
    entity_ids: [...(target.scope?.entity_ids || [])].sort(),
    dept_ids: [...(target.scope?.dept_ids || [])].sort(),
  })
  const afterScope = JSON.stringify({
    entity_ids: [...editForm.entity_ids].sort(),
    dept_ids: [...editForm.dept_ids].sort(),
  })
  if (beforeScope !== afterScope) patch.scope = { entity_ids: [...editForm.entity_ids], dept_ids: [...editForm.dept_ids] }
  if (Object.keys(patch).length === 0) {
    editVisible.value = false
    ElMessage.warning('没有变更字段，未发起写入')
    return
  }
  editSaving.value = true
  try {
    const res = await orgApi.updateRole(target.id, target.row_version, patch)
    target.row_version = res.row_version
    editVisible.value = false
    ElMessage.success('角色资料已保存')
    await loadAll()
  } catch (err) {
    editError.value = err
  } finally {
    editSaving.value = false
  }
}

function openTransition(row: IamRole, t: TransitionSpec) {
  transTarget.value = row
  transSpec.value = t
  transVisible.value = true
}

async function doTransition(payload: { reason: string }) {
  if (!transTarget.value || !transSpec.value) return
  await orgApi.transition(
    'iam-role',
    transTarget.value.id,
    transSpec.value.code,
    transTarget.value.row_version,
    { reason: payload.reason },
  )
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="角色与限时授权"
      ui-code="UI-09-14"
      description="角色资料、主体/部门范围、启停保护与账号角色绑定明细"
    >
      <template #breadcrumb>组织架构与权限 / 角色与限时授权</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <el-button v-if="session.can('API-09-019')" type="primary" data-test="create-role-btn" @click="openCreate">建立角色</el-button>
      </template>
    </PageHeader>

    <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

    <div class="panel">
      <div class="query-bar" role="search" aria-label="角色筛选">
        <el-input v-model="keyword" clearable placeholder="搜索角色名称或编码" />
        <el-select v-model="realmFilter" clearable class="small" placeholder="全部身份域">
          <el-option label="员工域" value="staff" />
          <el-option label="客户域" value="customer" />
        </el-select>
        <el-select v-model="activeFilter" clearable class="small" placeholder="全部状态">
          <el-option label="启用" value="true" />
          <el-option label="停用" value="false" />
        </el-select>
      </div>

      <el-table v-if="pageResult.items.length || loading" :data="pageResult.items" v-loading="loading" row-key="id">
        <el-table-column prop="code" label="角色编码" width="150" fixed="left" />
        <el-table-column prop="name" label="角色名称" min-width="150" show-overflow-tooltip />
        <el-table-column label="身份域" width="90">
          <template #default="{ row }">{{ row.realm === 'staff' ? '员工' : '客户' }}</template>
        </el-table-column>
        <el-table-column label="预置" width="80">
          <template #default="{ row }"><el-tag size="small" :type="row.builtin ? 'info' : 'primary'">{{ row.builtin ? '预置' : '自定义' }}</el-tag></template>
        </el-table-column>
        <el-table-column label="主体/部门范围" min-width="240" show-overflow-tooltip>
          <template #default="{ row }">{{ scopeSummary(row) }}</template>
        </el-table-column>
        <el-table-column label="负责人" width="120">
          <template #default="{ row }">{{ row.owner_id ? accountMap.get(row.owner_id) || row.owner_id.slice(0, 8) : '—' }}</template>
        </el-table-column>
        <el-table-column label="状态" width="90">
          <template #default="{ row }"><StatusPill :value="row.active" :label="row.active ? '启用' : '停用'" /></template>
        </el-table-column>
        <el-table-column label="操作" width="210" fixed="right">
          <template #default="{ row }">
            <div class="actions-row">
              <el-button v-if="session.can('API-09-037')" size="small" type="primary" link @click="openEdit(row)">编辑</el-button>
              <el-button
                v-for="t in transitionsFor('iam_role', row).filter((x) => session.can(x.apiId))"
                :key="t.code"
                size="small"
                :type="t.danger ? 'danger' : 'success'"
                link
                @click="openTransition(row, t)"
              >
                {{ t.label }}
              </el-button>
            </div>
          </template>
        </el-table-column>
      </el-table>

      <EmptyBlock
        v-else
        :filter-empty="Boolean(keyword || realmFilter || activeFilter)"
        description="暂无角色"
        @clear="keyword = ''; realmFilter = ''; activeFilter = ''"
      />

      <div class="pager-bar">
        <el-pagination v-model:current-page="page" v-model:page-size="pageSize" :total="pageResult.total" :page-sizes="[20, 50, 100]" layout="total, sizes, prev, pager, next" />
      </div>
    </div>

    <div class="panel">
      <div class="panel-title">
        <span>账号角色绑定明细（API-09-068）</span>
        <router-link v-if="session.can('API-09-020')" to="/org/accounts">前往账号页授予角色 →</router-link>
      </div>
      <div class="query-bar">
        <el-select v-model="bindAccountFilter" clearable filterable placeholder="按账号筛选" style="width: 220px">
          <el-option v-for="a in accounts" :key="a.id" :label="a.login" :value="a.id" />
        </el-select>
        <el-select v-model="bindRoleFilter" clearable filterable placeholder="按角色筛选" style="width: 220px">
          <el-option v-for="r in roles" :key="r.id" :label="r.name" :value="r.id" />
        </el-select>
      </div>
      <el-table :data="bindPageResult.items" size="default">
        <el-table-column label="账号" width="140">
          <template #default="{ row }">{{ accountMap.get(row.account_id) || row.account_id }}</template>
        </el-table-column>
        <el-table-column label="角色" min-width="150">
          <template #default="{ row }">{{ roles.find((r) => r.id === row.role_id)?.name || row.role_id }}</template>
        </el-table-column>
        <el-table-column label="依据类型" width="150">
          <template #default="{ row }">
            {{ row.assignment_id ? '任职绑定' : row.member_id ? '成员绑定' : '账号直接绑定' }}
          </template>
        </el-table-column>
        <el-table-column label="生效时间" width="170">
          <template #default="{ row }">{{ formatDateTime(row.starts_at) }}</template>
        </el-table-column>
        <el-table-column label="截止时间" width="170">
          <template #default="{ row }">{{ row.ends_at ? formatDateTime(row.ends_at) : '长期（未设截止）' }}</template>
        </el-table-column>
        <el-table-column label="状态" width="100">
          <template #default="{ row }">
            <StatusPill :value="row.revoked_at ? 'disabled' : 'active'" :label="row.revoked_at ? '已撤销' : '有效'" />
          </template>
        </el-table-column>
        <el-table-column label="复核单" min-width="120">
          <template #default="{ row }"><span class="mono">{{ row.approval_id ? row.approval_id.slice(0, 8) + '…' : '—' }}</span></template>
        </el-table-column>
      </el-table>
      <div class="pager-bar">
        <el-pagination v-model:current-page="bindPage" :page-size="20" :total="bindPageResult.total" layout="total, prev, pager, next" />
      </div>
    </div>

    <el-drawer v-model="createVisible" title="建立角色（API-09-019）" size="560px" :before-close="beforeCreateClose" destroy-on-close>
      <ErrorBanner :error="createError" @close="createError = null" />
      <el-form label-position="top">
        <el-form-item label="身份域" required>
          <el-radio-group v-model="createForm.realm">
            <el-radio value="staff">员工域</el-radio>
            <el-radio value="customer">客户域</el-radio>
          </el-radio-group>
        </el-form-item>
        <el-form-item label="角色编码（同身份域唯一）" required>
          <el-input v-model="createForm.code" maxlength="48" placeholder="如 project_lead" />
        </el-form-item>
        <el-form-item label="角色名称" required>
          <el-input v-model="createForm.name" maxlength="100" placeholder="如 项目负责人" />
        </el-form-item>
        <el-form-item label="角色负责人账号（非停用账号 UUID）" required>
          <el-select v-model="createForm.owner_id" filterable allow-create default-first-option placeholder="选择或输入负责人账号 ID" style="width: 100%">
            <el-option v-for="a in accounts.filter((x) => x.state !== 'disabled' && x.realm === createForm.realm)" :key="a.id" :label="`${a.login}（${a.id.slice(0, 8)}…）`" :value="a.id" />
          </el-select>
        </el-form-item>
        <el-form-item label="允许主体（scope.entity_ids，可多选）">
          <el-select v-model="createForm.entity_ids" multiple filterable placeholder="选择主体" style="width: 100%">
            <el-option v-for="e in entities" :key="e.id" :label="e.name" :value="e.id" />
          </el-select>
        </el-form-item>
        <el-form-item label="允许部门（scope.dept_ids，可多选）">
          <el-select v-model="createForm.dept_ids" multiple filterable placeholder="选择部门" style="width: 100%">
            <el-option v-for="d in depts" :key="d.id" :label="d.name" :value="d.id" />
          </el-select>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="createSaving" @click="beforeCreateClose(() => (createVisible = false))">取消</el-button>
        <el-button type="primary" :loading="createSaving" @click="submitCreate">创建角色</el-button>
      </template>
    </el-drawer>

    <el-dialog v-model="editVisible" title="修改角色基础资料（API-09-037）" width="560px" :close-on-click-modal="false">
      <ErrorBanner :error="editError" @close="editError = null" />
      <el-form label-position="top">
        <el-form-item label="角色名称">
          <el-input v-model="editForm.name" maxlength="100" />
        </el-form-item>
        <el-form-item label="允许主体">
          <el-select v-model="editForm.entity_ids" multiple filterable style="width: 100%">
            <el-option v-for="e in entities" :key="e.id" :label="e.name" :value="e.id" />
          </el-select>
        </el-form-item>
        <el-form-item label="允许部门">
          <el-select v-model="editForm.dept_ids" multiple filterable style="width: 100%">
            <el-option v-for="d in depts" :key="d.id" :label="d.name" :value="d.id" />
          </el-select>
        </el-form-item>
      </el-form>
      <div class="muted" style="font-size: 12px">仅提交变更字段并携带当前版本 If-Match: "{{ editTarget?.row_version }}"。</div>
      <template #footer>
        <el-button :disabled="editSaving" @click="editVisible = false">取消</el-button>
        <el-button type="primary" :loading="editSaving" @click="submitEdit">保存修改</el-button>
      </template>
    </el-dialog>

    <ReasonDialog
      v-model="transVisible"
      :title="transSpec?.label || '角色状态流转'"
      :action-label="transSpec?.label || '确认'"
      :target-summary="transTarget ? `${transTarget.name}（${transTarget.code}）` : ''"
      :impact-text="transSpec?.danger ? '停用角色立即收回通过该角色继承的授权（独立绑定仍按自身规则判定）。若将导致最后一名有效管理员失去管理权限，服务端将以 09_053_GUARD 拒绝。' : '恢复角色前请确认其范围绑定已复核，服务端将重新计算权限。'"
      :danger="Boolean(transSpec?.danger)"
      :reason-max="500"
      :submit="doTransition"
      @success="loadAll"
    />
  </div>
</template>
